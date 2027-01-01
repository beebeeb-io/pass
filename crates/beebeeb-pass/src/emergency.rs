//! Emergency access: `pass_root` wrapped to the grantee; the server releases it after the wait or approval.
//!
//! Wire (`/v1/pass/emergency`, see the epic): the grantor seals `pass_root` for the grantee's X25519 key through core's
//! `approve_request` (file id = grant id; `nonce || ct`, the same bytes as core's `seal_file_key_for_member`) and posts
//! it on confirm. The number the grantor compares, the pin and the seal all come from ONE key fetch and the seal passes
//! `Compared(fingerprint)`, so core refuses any other key before a byte is sealed. The grantee can only fetch the wrap
//! from `/key` after the wait or the grantor's approval; this module never reads a vault without that answer.
use beebeeb_core::encrypt::open_raw_with_aad;
use beebeeb_core::kdf::FileKey;
use beebeeb_core::share_flow::open_member_file_key;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::api::{PassTransport, unb64};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::emergency_codes::{has_mark, hold_account_login, hold_codes};
use crate::envelope::{AAD_VAULT_KEY_V1, VERSION_V1, VaultKey, decrypt_item, open_vault_meta_raw};
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::{Item, VaultMeta};
use crate::peers::{PeerStore, hex};
use crate::share::{SafetyInfo, fetch_peer, gate, seal_for};
use crate::sync::SyncClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    pub email: String,
    /// True when this account is the grantor.
    pub mine: bool,
    pub wait_days: u32,
    /// "invited" | "accepted" | "active" | "requested" | "released" | "denied".
    pub status: String,
    pub requested_at: Option<i64>,
    /// When the wait ends (ms); None while the request mail is still pending (the wait has not started).
    #[serde(default)]
    pub release_at: Option<i64>,
    /// When the wait started (ms, the mail was accepted for delivery); None while `mail_pending`.
    #[serde(default)]
    pub wait_started_at: Option<i64>,
    /// True while the request mail to the grantor is not delivered yet: the wait does not run.
    #[serde(default)]
    pub mail_pending: bool,
    /// Whether the owner includes one-time codes. Set by [`crate::emergency_codes::list_with_codes`] for an own contact
    /// that is confirmed; `None`: not asked, or not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codes: Option<bool>,
    /// `codes` is not known because travel mode is on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub travel: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A read-only vault opened through a released grant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmergencyVault {
    pub vault_id: Uuid,
    pub name: String,
    /// Without the Beebeeb Pass entry.
    pub items: Vec<(Uuid, Item)>,
    /// Items with a one-time code that is taken out: the owner has not included codes.
    #[serde(default)]
    pub held: Vec<Uuid>,
    /// Logins for Beebeeb itself: their password, codes, passkeys, notes and other fields are taken out. Not in `held` as well.
    #[serde(default)]
    pub account: Vec<Uuid>,
    /// Live items this version can't read: they are not in `items`.
    #[serde(default)]
    pub unread: usize,
}

const BASE: &str = "/v1/pass/emergency";

pub(crate) fn bad(what: &str) -> PassError {
    PassError::Transport(TransportError::Network(format!("bad response: {what}")))
}

async fn call<D: HttpDriver>(
    auth: &AuthSession<D>,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<Value, PassError> {
    let (st, text) = auth
        .driver()
        .request(method, path, body.map(|b| b.to_string()))
        .await?;
    if !(200..300).contains(&st) {
        return Err(PassError::Transport(TransportError::Http {
            status: st,
            body: text,
        }));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|_| bad(path))
}

/// A grant id goes into paths and is the AAD of the seal: it must be a canonical lower-case UUID.
pub(crate) fn grant_id(id: &str) -> Result<&str, PassError> {
    match Uuid::parse_str(id) {
        Ok(u) if u.hyphenated().to_string() == id => Ok(id),
        _ => Err(PassError::Format("bad grant id".into())),
    }
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

struct Row {
    grant: Grant,
    grantor_id: Option<String>,
    grantee_id: Option<String>,
}

/// One row of `GET /v1/pass/emergency` (`granted` rows: this account is the grantor; `received`: the grantee).
/// `email` is the other party's address (the server's `email`; empty when it is unknown); times are unix seconds.
fn row_of(r: &Value, mine: bool) -> Result<Row, PassError> {
    let status = text(r, "status").unwrap_or_default();
    let released = r.get("released").and_then(Value::as_bool).unwrap_or(false);
    // The server's names to the screen's: confirmed = ready to request, approved or waited out = released.
    let status = match status.as_str() {
        "confirmed" => "active".to_string(),
        "approved" => "released".to_string(),
        "requested" if released => "released".to_string(),
        _ => status,
    };
    Ok(Row {
        grant: Grant {
            id: text(r, "id").ok_or_else(|| bad("id"))?,
            email: text(r, "email").unwrap_or_default(),
            mine,
            wait_days: r.get("wait_days").and_then(Value::as_u64).unwrap_or(0) as u32,
            status,
            requested_at: r
                .get("requested_at")
                .and_then(Value::as_i64)
                .map(|s| s * 1000),
            release_at: r
                .get("release_at")
                .and_then(Value::as_i64)
                .map(|s| s * 1000),
            wait_started_at: r
                .get("wait_started_at")
                .and_then(Value::as_i64)
                .map(|s| s * 1000),
            mail_pending: r
                .get("mail_pending")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            codes: None,
            travel: false,
        },
        grantor_id: text(r, "grantor_id"),
        grantee_id: text(r, "grantee_id"),
    })
}

async fn rows<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<Row>, PassError> {
    let v = call(auth, "GET", BASE, None).await?;
    let mut out = Vec::new();
    for (key, mine) in [("granted", true), ("received", false)] {
        for r in v
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| bad(key))?
        {
            out.push(row_of(r, mine)?);
        }
    }
    Ok(out)
}

pub async fn emergency_list<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<Grant>, PassError> {
    Ok(rows(auth).await?.into_iter().map(|r| r.grant).collect())
}

pub async fn emergency_invite<D: HttpDriver>(
    auth: &AuthSession<D>,
    email: &str,
    wait_days: u32,
) -> Result<(), PassError> {
    let email = email.trim();
    if !email.contains('@') || email.chars().any(char::is_whitespace) {
        return Err(PassError::Format("bad email".into()));
    }
    call(
        auth,
        "POST",
        BASE,
        Some(json!({ "email": email.to_lowercase(), "wait_days": wait_days })),
    )
    .await
    .map(|_| ())
}

fn share_err<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Auth(e.to_string())
}

/// The other party of grant `id` (the grantee for the grantor, the grantor for the grantee) as `(row, peer user id)`.
async fn peer_of<D: HttpDriver>(
    auth: &AuthSession<D>,
    id: &str,
) -> Result<(Row, String), PassError> {
    let row = rows(auth)
        .await?
        .into_iter()
        .find(|r| r.grant.id == id)
        .ok_or_else(|| bad("grant not found"))?;
    let peer = if row.grant.mine {
        row.grantee_id.clone().ok_or_else(|| bad("grantee_id"))?
    } else {
        row.grantor_id.clone().ok_or_else(|| bad("grantor_id"))?
    };
    Ok((row, peer))
}

/// The safety number (12 groups of 5 digits, all 60) and the key fingerprint it covers, for either party of grant `id`:
/// the grantor before `emergency_confirm`, the grantee before (and after) accepting. The function is symmetric, so both
/// see the same digits. One key fetch; the grantor passes the `key_fp` back to [`emergency_confirm`].
pub async fn emergency_safety_number<D: HttpDriver>(
    auth: &AuthSession<D>,
    id: &str,
) -> Result<SafetyInfo, PassError> {
    let id = grant_id(id)?;
    let (_, peer) = peer_of(auth, id).await?;
    crate::share::safety(auth, &peer).await
}

/// Grantor confirms an accepted grantee: wraps `pass_root` to them through core's `approve_request` with
/// `Compared(fingerprint)`. Needs `compared = true` with the `key_fp` of the number shown the first time (`compare_required`
/// with the digits otherwise); a key that is not the one compared is `peer_key_changed` and nothing is sealed.
pub async fn emergency_confirm<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &mut PeerStore,
    id: &str,
    compared: bool,
    key_fp: &str,
) -> Result<(), PassError> {
    let id = grant_id(id)?;
    let (row, grantee) = peer_of(auth, id).await?;
    if !row.grant.mine {
        return Err(PassError::Format("only the grantor confirms".into()));
    }
    if row.grant.email.trim().is_empty() && !compared {
        // No address to pin under: never trust a pin from an earlier call, always ask for the compare.
        let mut none = PeerStore::new();
        gate(auth, &mut none, "", &grantee, false, key_fp).await?;
        return Err(PassError::Format("compare required".into()));
    }
    let pk = gate(auth, store, &row.grant.email, &grantee, compared, key_fp).await?;
    let root = auth.pass_root()?;
    let gid = Uuid::parse_str(id).map_err(|_| PassError::Format("bad grant id".into()))?;
    let wrapped = seal_for(auth, id, &gid, &pk, root.as_bytes())?;
    call(
        auth,
        "POST",
        &format!("{BASE}/{id}/confirm"),
        Some(json!({ "wrapped_root": wrapped })),
    )
    .await
    .map(|_| ())
}

/// Grantee accepts an invite (`POST /{id}/accept`, no body). Pins the grantor's key first (compared = false until the
/// grantee compares), so `emergency_open` later notices a different key.
pub async fn emergency_accept<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &mut PeerStore,
    id: &str,
) -> Result<(), PassError> {
    let id = grant_id(id)?;
    let (row, peer) = peer_of(auth, id).await?;
    if row.grant.mine {
        return Err(PassError::Format("only the grantee accepts".into()));
    }
    let pk = fetch_peer(auth, &peer).await?;
    let fp = hex(&pk.fp);
    match store.by_user_id(&peer) {
        Some(p) if p.key_fp != fp => {
            return Err(crate::share::key_changed(
                auth,
                &peer,
                Some((p.user_id.clone(), p.public_key.clone())),
                &pk,
            )
            .await);
        }
        Some(_) => {}
        None => store.pin("", &peer, &fp, &pk.key_b64, false),
    }
    call(auth, "POST", &format!("{BASE}/{id}/accept"), None)
        .await
        .map(|_| ())
}

pub async fn emergency_request<D: HttpDriver>(
    auth: &AuthSession<D>,
    id: &str,
) -> Result<(), PassError> {
    let id = grant_id(id)?;
    call(auth, "POST", &format!("{BASE}/{id}/request"), None)
        .await
        .map(|_| ())
}

pub async fn emergency_decide<D: HttpDriver>(
    auth: &AuthSession<D>,
    id: &str,
    approve: bool,
) -> Result<(), PassError> {
    let id = grant_id(id)?;
    call(
        auth,
        "POST",
        &format!("{BASE}/{id}/decide"),
        Some(json!({ "approve": approve })),
    )
    .await
    .map(|_| ())
}

/// Ends the grant (`DELETE /{id}`), for both sides: the grantor removes a contact, the grantee declines or stops being
/// one. A grant that is already gone counts as done.
pub async fn emergency_remove<D: HttpDriver>(
    auth: &AuthSession<D>,
    id: &str,
) -> Result<(), PassError> {
    let id = grant_id(id)?;
    match call(auth, "DELETE", &format!("{BASE}/{id}"), None).await {
        Ok(_) | Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        Err(e) => Err(e),
    }
}

/// The grantor's vault key, sealed under their `pass_root` (the personal-vault wrap in `envelope`).
fn unwrap_with_root(
    root: &[u8; 32],
    vault_id: &Uuid,
    wrapped: &[u8],
) -> Result<VaultKey, PassError> {
    if wrapped.first() != Some(&VERSION_V1) {
        return Err(PassError::Format("unknown wrapped key version".into()));
    }
    let mut aad = AAD_VAULT_KEY_V1.to_vec();
    aad.extend_from_slice(vault_id.as_bytes());
    let mut raw = open_raw_with_aad(&FileKey::from_bytes(*root), &wrapped[1..], &aad)
        .map_err(|_| PassError::Decrypt)?;
    let arr: Result<[u8; 32], _> = raw.as_slice().try_into();
    raw.zeroize();
    arr.map(VaultKey::from_bytes)
        .map_err(|_| PassError::Format("wrapped vault key is not 32 bytes".into()))
}

/// Grantee: opens the released grant and reads the grantor's vaults (never writes).
///
/// `GET /key` is the gate: until the server releases it (wait over or approved) it answers an error and
/// nothing else is requested. The grantor's keys live only in this call; `client` is not touched.
///
/// The Beebeeb Pass entry is left out, a login for Beebeeb itself comes without its secrets, and one-time codes come only
/// with the owner's mark (`emergency_codes`): the data of all vaults is read before the first item.
pub async fn emergency_open<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    _client: &mut SyncClient<T, C>,
    store: &PeerStore,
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
    let grantor_pub = fetch_peer(auth, &grantor).await?;
    // A grantor key that is not the one pinned at accept (or compared) is refused before anything is opened.
    if let Some(p) = store.by_user_id(&grantor)
        && p.key_fp != hex(&grantor_pub.fp)
    {
        return Err(crate::share::key_changed(
            auth,
            &grantor,
            Some((p.user_id.clone(), p.public_key.clone())),
            &grantor_pub,
        )
        .await);
    }
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let root = open_member_file_key(master, &grantor_pub.key, id, &wrapped).map_err(share_err)?;

    let list = call(auth, "GET", &format!("{BASE}/{id}/vaults"), None).await?;
    let mut opened = Vec::new();
    let mut codes = false;
    for v in list
        .get("vaults")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("vaults"))?
    {
        let vid = Uuid::parse_str(&text(v, "id").ok_or_else(|| bad("vault id"))?)
            .map_err(|_| bad("vault id"))?;
        let vk = unwrap_with_root(
            root.as_bytes(),
            &vid,
            &unb64(&text(v, "wrapped_key").ok_or_else(|| bad("wrapped_key"))?)?,
        )?;
        let meta = open_vault_meta_raw(
            &vk,
            &vid,
            &unb64(&text(v, "encrypted_meta").ok_or_else(|| bad("encrypted_meta"))?)?,
        )?;
        codes |= has_mark(&meta, id);
        let meta: VaultMeta =
            serde_json::from_value(Value::Object(meta)).map_err(|e| crate::error::json_err(&e))?;
        opened.push((vid, vk, meta.name));
    }

    let mut out = Vec::with_capacity(opened.len());
    for (vid, vk, name) in opened {
        let resp = call(
            auth,
            "GET",
            &format!("{BASE}/{id}/vaults/{vid}/items"),
            None,
        )
        .await?;
        let (mut items, mut held, mut account) = (Vec::new(), Vec::new(), Vec::new());
        let mut unread = 0usize;
        for r in resp
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("items"))?
        {
            if r.get("deleted").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let iid = Uuid::parse_str(&text(r, "id").ok_or_else(|| bad("item id"))?)
                .map_err(|_| bad("item id"))?;
            let ct = unb64(&text(r, "ciphertext").ok_or_else(|| bad("ciphertext"))?)?;
            let mut item = match decrypt_item(&vk, &vid, &iid, &ct) {
                Ok(item) => item,
                // Of a later version: left out and counted, as in a vault of one's own.
                Err(PassError::Format(_)) => {
                    unread += 1;
                    continue;
                }
                Err(e) => return Err(e),
            };
            if item.is_key_entry() {
                continue;
            }
            if hold_account_login(&mut item) {
                account.push(iid);
            } else if !codes && hold_codes(&mut item) {
                held.push(iid);
            }
            items.push((iid, item));
        }
        out.push(EmergencyVault {
            vault_id: vid,
            name,
            items,
            held,
            account,
            unread,
        });
    }
    Ok(out)
}
