//! Emergency access: `pass_root` wrapped to the grantee; the server releases it after the wait or approval.
//!
//! Wire (`/v1/pass/emergency`, see the epic): the grantor seals `pass_root` for the grantee's X25519 key with
//! core's share-key rule (`derive_share_key(ecdh, grant_id)`, `nonce || ct`, the same bytes as core's
//! `seal_file_key_for_member`) and posts it on confirm. The grantee can only fetch it from `/key` after the wait
//! or the grantor's approval; this module never reads a vault without that answer.
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::encrypt::open_raw_with_aad;
use beebeeb_core::kdf::FileKey;
use beebeeb_core::opaque::{derive_share_key, derive_x25519_private, x25519_shared_secret};
use beebeeb_core::share_flow::{open_member_file_key, wrap_key_for_share};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::api::{PassTransport, unb64};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::envelope::{
    AAD_VAULT_KEY_V1, VERSION_V1, VaultKey, decrypt_item, decrypt_vault_meta,
};
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::Item;
use crate::sync::SyncClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    pub email: String,
    /// True when this account is the grantor.
    pub mine: bool,
    pub wait_days: u32,
    /// "invited" | "accepted" | "active" | "requested" | "released".
    pub status: String,
    pub requested_at: Option<i64>,
}

/// A read-only vault opened through a released grant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmergencyVault {
    pub vault_id: Uuid,
    pub name: String,
    pub items: Vec<(Uuid, Item)>,
}

const BASE: &str = "/v1/pass/emergency";

fn bad(what: &str) -> PassError {
    PassError::Transport(TransportError::Network(format!("bad response: {what}")))
}

async fn call<D: HttpDriver>(
    auth: &AuthSession<D>,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<Value, PassError> {
    let (st, text) = auth.driver().request(method, path, body.map(|b| b.to_string())).await?;
    if !(200..300).contains(&st) {
        return Err(PassError::Transport(TransportError::Http { status: st, body: text }));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|_| bad(path))
}

/// A grant id goes into paths and is the AAD of the seal: it must be a canonical lower-case UUID.
fn grant_id(id: &str) -> Result<&str, PassError> {
    match Uuid::parse_str(id) {
        Ok(u) if u.hyphenated().to_string() == id => Ok(id),
        _ => Err(PassError::Format("bad grant id".into())),
    }
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

fn millis(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => rfc3339_millis(s),
        _ => None,
    }
}

/// `YYYY-MM-DDTHH:MM:SS[.fff](Z|+hh:mm)` to unix ms (devices.rs keeps its parser private).
fn rfc3339_millis(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, sec) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    let mut i = 19;
    let mut ms = 0i64;
    if b.get(i) == Some(&b'.') {
        let start = i + 1;
        i = start;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let frac = &s[start..i.min(start + 3)];
        ms = frac.parse::<i64>().ok()? * 10i64.pow(3 - frac.len() as u32);
    }
    let off = match b.get(i) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(c @ (b'+' | b'-')) => {
            let o = n(i + 1..i + 3)? * 3600 + n(i + 4..i + 6).unwrap_or(0) * 60;
            if *c == b'+' { o } else { -o }
        }
        _ => return None,
    };
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    Some((days * 86400 + h * 3600 + mi * 60 + sec - off) * 1000 + ms)
}

struct Row {
    grant: Grant,
    grantor_id: Option<String>,
    grantee_id: Option<String>,
}

fn row_of(r: &Value) -> Result<Row, PassError> {
    let mine = r
        .get("mine")
        .and_then(Value::as_bool)
        .or_else(|| text(r, "role").map(|x| x == "grantor"))
        .unwrap_or(false);
    let email = if mine {
        text(r, "grantee_email").or_else(|| text(r, "email"))
    } else {
        text(r, "grantor_email").or_else(|| text(r, "email"))
    };
    Ok(Row {
        grant: Grant {
            id: text(r, "id").ok_or_else(|| bad("id"))?,
            email: email.unwrap_or_default(),
            mine,
            wait_days: r.get("wait_days").and_then(Value::as_u64).unwrap_or(0) as u32,
            status: text(r, "status").unwrap_or_default(),
            requested_at: millis(r.get("requested_at")),
        },
        grantor_id: text(r, "grantor_id").or_else(|| text(r, "grantor_user_id")),
        grantee_id: text(r, "grantee_id").or_else(|| text(r, "grantee_user_id")),
    })
}

async fn rows<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<Row>, PassError> {
    let v = call(auth, "GET", BASE, None).await?;
    v.get("grants").and_then(Value::as_array).ok_or_else(|| bad("grants"))?.iter().map(row_of).collect()
}

pub async fn emergency_list<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<Grant>, PassError> {
    Ok(rows(auth).await?.into_iter().map(|r| r.grant).collect())
}

pub async fn emergency_invite<D: HttpDriver>(auth: &AuthSession<D>, email: &str, wait_days: u32) -> Result<(), PassError> {
    let email = email.trim();
    if !email.contains('@') || email.chars().any(char::is_whitespace) {
        return Err(PassError::Format("bad email".into()));
    }
    call(auth, "POST", BASE, Some(json!({ "email": email.to_lowercase(), "wait_days": wait_days }))).await.map(|_| ())
}

/// The account's X25519 public key by user id (core's `GET /auth/public-key/{id}`).
async fn public_key<D: HttpDriver>(auth: &AuthSession<D>, user_id: &str) -> Result<[u8; 32], PassError> {
    if user_id.is_empty() || !user_id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(PassError::Format("bad user id".into()));
    }
    let v = call(auth, "GET", &format!("/v1/auth/public-key/{user_id}"), None).await?;
    let raw = unb64(&text(&v, "public_key").ok_or_else(|| bad("public_key"))?)?;
    raw.try_into().map_err(|_| bad("public_key length"))
}

fn share_err<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Auth(e.to_string())
}

/// Grantor confirms an accepted grantee: wraps `pass_root` to them.
pub async fn emergency_confirm<D: HttpDriver>(auth: &AuthSession<D>, id: &str) -> Result<(), PassError> {
    let id = grant_id(id)?;
    let row = rows(auth).await?.into_iter().find(|r| r.grant.id == id).ok_or_else(|| bad("grant not found"))?;
    if !row.grant.mine {
        return Err(PassError::Format("only the grantor confirms".into()));
    }
    let grantee = row.grantee_id.ok_or_else(|| bad("grantee_id"))?;
    let theirs = public_key(auth, &grantee).await?;
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let root = auth.pass_root()?;
    let private = derive_x25519_private(master);
    let shared = x25519_shared_secret(&private, &theirs).map_err(share_err)?;
    let wrap_key = derive_share_key(&shared, id.as_bytes());
    let wrapped = wrap_key_for_share(&wrap_key, root.as_bytes()).map_err(share_err)?;
    call(auth, "POST", &format!("{BASE}/{id}/confirm"), Some(json!({ "wrapped_root": STANDARD.encode(wrapped) })))
        .await
        .map(|_| ())
}

pub async fn emergency_request<D: HttpDriver>(auth: &AuthSession<D>, id: &str) -> Result<(), PassError> {
    let id = grant_id(id)?;
    call(auth, "POST", &format!("{BASE}/{id}/request"), None).await.map(|_| ())
}

pub async fn emergency_decide<D: HttpDriver>(auth: &AuthSession<D>, id: &str, approve: bool) -> Result<(), PassError> {
    let id = grant_id(id)?;
    call(auth, "POST", &format!("{BASE}/{id}/decide"), Some(json!({ "approve": approve }))).await.map(|_| ())
}

/// The grantor's vault key, sealed under their `pass_root` (the personal-vault wrap in `envelope`).
fn unwrap_with_root(root: &[u8; 32], vault_id: &Uuid, wrapped: &[u8]) -> Result<VaultKey, PassError> {
    if wrapped.first() != Some(&VERSION_V1) {
        return Err(PassError::Format("unknown wrapped key version".into()));
    }
    let mut aad = AAD_VAULT_KEY_V1.to_vec();
    aad.extend_from_slice(vault_id.as_bytes());
    let mut raw = open_raw_with_aad(&FileKey::from_bytes(*root), &wrapped[1..], &aad).map_err(|_| PassError::Decrypt)?;
    let arr: Result<[u8; 32], _> = raw.as_slice().try_into();
    raw.zeroize();
    arr.map(VaultKey::from_bytes).map_err(|_| PassError::Format("wrapped vault key is not 32 bytes".into()))
}

/// Grantee: opens the released grant and reads the grantor's vaults (never writes).
///
/// `GET /key` is the gate: until the server releases it (wait over or approved) it answers an error and
/// nothing else is requested. The grantor's keys live only in this call; `client` is not touched.
pub async fn emergency_open<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    _client: &mut SyncClient<T, C>,
    id: &str,
) -> Result<Vec<EmergencyVault>, PassError> {
    let id = grant_id(id)?;
    let key = call(auth, "GET", &format!("{BASE}/{id}/key"), None).await?;
    let wrapped = unb64(&text(&key, "wrapped_root").ok_or_else(|| bad("wrapped_root"))?)?;
    let grantor = match text(&key, "grantor_id") {
        Some(g) => g,
        None => rows(auth)
            .await?
            .into_iter()
            .find(|r| r.grant.id == id)
            .and_then(|r| r.grantor_id)
            .ok_or_else(|| bad("grantor_id"))?,
    };
    let grantor_pub = public_key(auth, &grantor).await?;
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let root = open_member_file_key(master, &grantor_pub, id, &wrapped).map_err(share_err)?;

    let list = call(auth, "GET", &format!("{BASE}/{id}/vaults"), None).await?;
    let mut out = Vec::new();
    for v in list.get("vaults").and_then(Value::as_array).ok_or_else(|| bad("vaults"))? {
        let vid = Uuid::parse_str(&text(v, "id").ok_or_else(|| bad("vault id"))?).map_err(|_| bad("vault id"))?;
        let vk = unwrap_with_root(root.as_bytes(), &vid, &unb64(&text(v, "wrapped_key").ok_or_else(|| bad("wrapped_key"))?)?)?;
        let meta = decrypt_vault_meta(&vk, &vid, &unb64(&text(v, "encrypted_meta").ok_or_else(|| bad("encrypted_meta"))?)?)?;
        let resp = call(auth, "GET", &format!("{BASE}/{id}/vaults/{vid}/items"), None).await?;
        let mut items = Vec::new();
        for r in resp.get("items").and_then(Value::as_array).ok_or_else(|| bad("items"))? {
            if r.get("deleted").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let iid = Uuid::parse_str(&text(r, "id").ok_or_else(|| bad("item id"))?).map_err(|_| bad("item id"))?;
            let ct = unb64(&text(r, "ciphertext").ok_or_else(|| bad("ciphertext"))?)?;
            items.push((iid, decrypt_item(&vk, &vid, &iid, &ct)?));
        }
        out.push(EmergencyVault { vault_id: vid, name: meta.name, items });
    }
    Ok(out)
}
