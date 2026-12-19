//! Send links: one item snapshot sealed under a random link key that never reaches the server.
//!
//! URL `https://pass.beebeeb.io/s/<send_id>#<b64url(link_key)>`; `AEAD(link_key, json(item), aad = "beebeeb/pass/send/v1" || send_id)`.
//! The link key lives only in the returned URL fragment: no request this module makes carries it.
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::FileKey;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::api::{PassTransport, b64, unb64};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::Item;
use crate::sync::SyncClient;

const AAD_SEND_V1: &[u8] = b"beebeeb/pass/send/v1";
/// Where the viewer lives; the fragment (`#key`) is appended client-side.
pub const SEND_URL_BASE: &str = "https://pass.beebeeb.io/s/";
const MIN_EXPIRES: u64 = 3600;
const MAX_EXPIRES: u64 = 2_592_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendCreated {
    pub id: String,
    /// The full link including the `#key` fragment.
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendInfo {
    pub id: String,
    /// ISO-8601 UTC, as the server sends it.
    #[serde(default)]
    pub created_at: String,
    pub expires_at: String,
    pub max_views: Option<u32>,
    pub views: u32,
    pub has_password: bool,
    /// `active|expired|used_up|revoked`.
    #[serde(default)]
    pub status: String,
}

#[derive(Serialize)]
struct CreateBody<'a> {
    id: &'a str,
    ciphertext: String,
    expires_in_secs: u64,
    max_views: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<&'a str>,
}

#[derive(Deserialize)]
struct Opened {
    ciphertext: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ListBody {
    Plain(Vec<SendInfo>),
    Links { links: Vec<SendInfo> },
    Wrapped { sends: Vec<SendInfo> },
}

fn aad(send_id: &str) -> Vec<u8> {
    let mut a = AAD_SEND_V1.to_vec();
    a.extend_from_slice(send_id.as_bytes());
    a
}

fn check(status: u16, body: &str) -> Result<(), PassError> {
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(TransportError::Http {
            status,
            body: body.to_string(),
        }
        .into())
    }
}

fn parse<R: serde::de::DeserializeOwned>(status: u16, body: &str) -> Result<R, PassError> {
    check(status, body)?;
    serde_json::from_str(body)
        .map_err(|e| TransportError::Network(format!("bad response: {e}")).into())
}

/// `expires_secs` 3600..=2_592_000, `max_views` 1..=100.
pub async fn send_create<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    expires_secs: u64,
    max_views: Option<u32>,
    password: Option<&str>,
) -> Result<SendCreated, PassError> {
    if !(MIN_EXPIRES..=MAX_EXPIRES).contains(&expires_secs) {
        return Err(PassError::Limit(format!(
            "expiry must be {MIN_EXPIRES}..={MAX_EXPIRES} seconds"
        )));
    }
    if matches!(max_views, Some(v) if !(1..=100).contains(&v)) {
        return Err(PassError::Limit("max views must be 1..=100".into()));
    }
    auth.pass_root()?;
    let mut cached = client.cache().get_item(vault_id, item_id)?;
    if cached.is_none() {
        client.pull(vault_id).await?;
        cached = client.cache().get_item(vault_id, item_id)?;
    }
    let mut snapshot = cached
        .ok_or_else(|| PassError::Format("item not found".into()))?
        .item;
    // The key entry holds the 12 words: never in a link.
    if snapshot.is_key_entry() {
        return Err(crate::model::key_entry_protected());
    }
    // A Send carries the item only: attachments stay behind, so do the item key and history.
    snapshot.attachments.clear();
    let json = serde_json::to_vec(&snapshot).map_err(|e| crate::error::json_err(&e))?;

    let id = Uuid::new_v4().to_string();
    let mut key = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut key);
    let sealed = seal_raw_with_aad(&FileKey::from_bytes(key), &json, &aad(&id))
        .map_err(|e| PassError::Encrypt(e.to_string()));
    let fragment = URL_SAFE_NO_PAD.encode(key);
    key.zeroize();
    let body = CreateBody {
        id: &id,
        ciphertext: b64(&sealed?),
        expires_in_secs: expires_secs,
        max_views,
        password,
    };
    let body = serde_json::to_string(&body).map_err(|e| crate::error::json_err(&e))?;
    let (status, text) = auth
        .driver()
        .request("POST", "/v1/pass/send", Some(body))
        .await?;
    check(status, &text)?;
    Ok(SendCreated {
        url: format!("{SEND_URL_BASE}{id}#{fragment}"),
        id,
    })
}

pub async fn send_list<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SendInfo>, PassError> {
    let (status, text) = auth.driver().request("GET", "/v1/pass/send", None).await?;
    Ok(match parse::<ListBody>(status, &text)? {
        ListBody::Plain(v) | ListBody::Links { links: v } | ListBody::Wrapped { sends: v } => v,
    })
}

pub async fn send_revoke<D: HttpDriver>(auth: &AuthSession<D>, id: &str) -> Result<(), PassError> {
    let (status, text) = auth
        .driver()
        .request("DELETE", &format!("/v1/pass/send/{}", enc(id)?), None)
        .await?;
    check(status, &text)
}

/// Ids are UUIDs: refuse anything that could change the path.
fn enc(id: &str) -> Result<&str, PassError> {
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        Ok(id)
    } else {
        Err(PassError::Format("bad send id".into()))
    }
}

/// Recipient, no sign-in: fetches (public routes) and opens a Send; `key_b64url` is the URL fragment.
/// Without a password the fetch is `GET /v1/pass/send/{id}` (counts a view); with one it is
/// `POST /v1/pass/send/{id}/open {password}`. Neither carries the key. 410 = used up or expired.
pub async fn send_open<D: HttpDriver>(
    driver: &D,
    id: &str,
    key_b64url: &str,
    password: Option<&str>,
) -> Result<Item, PassError> {
    let key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(key_b64url.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| PassError::Format("bad link key".into()))?;
    let path = format!("/v1/pass/send/{}", enc(id)?);
    let (status, text) = match password {
        None => driver.request_public("GET", &path, None).await?,
        Some(p) => {
            let body = serde_json::json!({ "password": p }).to_string();
            driver
                .request_public("POST", &format!("{path}/open"), Some(body))
                .await?
        }
    };
    check(status, &text)?;
    // A password link answers a bare GET with 200 {"requires_password":true}: no ciphertext, nothing to decrypt.
    if password.is_none()
        && serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v["requires_password"].as_bool())
            == Some(true)
    {
        return Err(PassError::Auth("password_required".into()));
    }
    let opened: Opened = parse(status, &text)?;
    let sealed = unb64(&opened.ciphertext)?;
    let json = open_raw_with_aad(&FileKey::from_bytes(key), &sealed, &aad(id))
        .map_err(|_| PassError::Decrypt)?;
    serde_json::from_slice(&json).map_err(|e| crate::error::json_err(&e))
}
