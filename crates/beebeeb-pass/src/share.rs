#![allow(clippy::too_many_arguments)]
//! Sharing vaults (roles, transfer) and single items, with sealed key wrap to the recipient
//! (core `share_flow`). The server is blind: invites carry no addresses back, so [`Member::email`] and
//! [`Invite::inviter_email`] hold what the server knows (empty / the inviter's user id).
//!
//! Invite flow: owner `invite` -> invitee `accept_invite` (pins the inviter's key in the [`PeerStore`]) -> owner
//! `approve_invite` (vault key sealed for the invitee's X25519 key) -> invitee `finish_invite` (only for an invite this
//! client accepted; opens it, stores it re-wrapped under their `pass_root`).
//! No vault key rotation on removal in v1: copied data stays copied.
//!
//! Every seal goes through [`gate`]: ONE key fetch, judged against the pin for the typed address, sealed through core
//! with `PeerKeyExpectation::Compared(fingerprint)`. First contact needs `compared = true` (the user ticked "the numbers
//! match" for the `key_fp` shown); without it the answer is `compare_required` with the digits. A pinned peer seals
//! silently; a different key or id is `peer_key_changed` and nothing is sealed (see [`crate::peers`]).
use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::FileKey;
use beebeeb_core::share_flow::member::{PeerKeyExpectation, approve_request};
use beebeeb_core::share_flow::open_member_file_key;
use beebeeb_core::share_flow::safety::{key_fingerprint, safety_number};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::api::{PassTransport, Role, b64, unb64};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::envelope::{ItemKey, VaultKey, item_aad_v2, wrap_vault_key};
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::Item;
use crate::peers::{self, PeerStore, hex, norm_email, norm_fp};
use crate::sync::SyncClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub user_id: String,
    /// Empty unless the server sent one: only the owner row gets `from_email`; other members stay blind.
    #[serde(default)]
    pub email: String,
    pub role: Role,
    /// When the member joined, as the server sent it (ISO 8601 UTC); empty when missing.
    #[serde(default)]
    pub joined_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invite {
    pub id: String,
    pub vault_id: Uuid,
    pub vault_name: Option<String>,
    pub role: Role,
    /// The inviter's user id (the server keeps no address); a host may resolve it.
    pub inviter_email: String,
    /// "pending" (awaiting accept), "accepted" (awaiting the owner's key wrap), "ready" (finish).
    pub status: String,
    /// The inviter's user id (empty in the owner's view of a vault's invites).
    #[serde(default)]
    pub inviter_id: String,
    /// The invitee's user id, once the invitee accepted (owner / manager view only; empty otherwise).
    #[serde(default)]
    pub invitee_id: String,
    /// True when THIS client accepted the invite (the pin store holds it): only these can be finished.
    #[serde(default)]
    pub accepted_here: bool,
    /// True when the inviter's key was compared (the number matched) on this client.
    #[serde(default)]
    pub inviter_compared: bool,
    /// When the server created the invite (UTC ISO 8601, e.g. `2026-11-21T09:30:00Z`); empty when the row has none.
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedItem {
    pub share_id: String,
    pub vault_id: Uuid,
    pub item_id: Uuid,
    pub role: Role,
    pub from_email: String,
    /// The sender's user id. `from_email` is the sender's address when the server sent one, else this id.
    #[serde(default)]
    pub from_id: String,
    /// True when the sender's key was compared on this client. Item shares open without it (they stay automatic):
    /// this is the mark the UI shows.
    #[serde(default)]
    pub from_compared: bool,
    /// When the server created the share (Unix seconds); 0 when the row has none (older server).
    #[serde(default)]
    pub created_at: i64,
}

/// An item share this account made (`GET /shared-items` `outgoing`), for the "shared by me" list and revoking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutgoingShare {
    pub share_id: String,
    pub vault_id: Uuid,
    pub item_id: Uuid,
    pub role: Role,
    /// "pending" (the key was not handed over yet) or "active".
    pub status: String,
    pub recipient_id: String,
    /// From the pin store; empty when this client never pinned that person.
    pub recipient_email: String,
    pub recipient_compared: bool,
    /// The manager who shared this item from a vault this account owns (a user id); empty: this account shared it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shared_by: String,
}

/// What the user compares: the 60 digits as 12 groups of 5, and the fingerprint of the exact key they were computed
/// from (lower-case hex). A seal takes this `key_fp` back, so it cannot go to another key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyInfo {
    pub digits: String,
    pub key_fp: String,
}

fn pass_err(e: impl std::fmt::Display) -> PassError {
    PassError::Format(e.to_string())
}

async fn call<D: HttpDriver>(
    auth: &AuthSession<D>,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<Value, PassError> {
    let (status, text) = auth
        .driver()
        .request(method, path, body.map(|b| b.to_string()))
        .await?;
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body: text }.into());
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(pass_err)
}

fn s(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn role_of(v: &Value) -> Result<Role, PassError> {
    serde_json::from_value(v.get("role").cloned().unwrap_or(Value::Null)).map_err(pass_err)
}

fn role_str(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Manager => "manager",
        Role::Editor => "editor",
        Role::Viewer => "viewer",
    }
}

pub async fn members<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
) -> Result<Vec<Member>, PassError> {
    let v = call(
        auth,
        "GET",
        &format!("/v1/pass/vaults/{vault_id}/members"),
        None,
    )
    .await?;
    // The server may name the vault owner's address as `from_email` (top level, or on the member row); it fills the
    // owner row's `email` when that row has none. Older servers omit it: the email stays empty.
    let from_email = s(&v, "from_email");
    v.get("members")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|m| {
            let role = role_of(m)?;
            let mut email = s(m, "email");
            if email.is_empty() {
                email = s(m, "from_email");
            }
            if email.is_empty() && role == Role::Owner {
                email = from_email.clone();
            }
            Ok(Member {
                user_id: s(m, "user_id"),
                email,
                role,
                joined_at: s(m, "joined_at"),
            })
        })
        .collect()
}

pub async fn invite<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
    email: &str,
    role: Role,
) -> Result<(), PassError> {
    call(
        auth,
        "POST",
        &format!("/v1/pass/vaults/{vault_id}/invites"),
        Some(json!({"email": email.trim().to_lowercase(), "role": role_str(role)})),
    )
    .await
    .map(|_| ())
}

/// [`invite`], refused (`key_entry_protected`, nothing sent) when the vault holds the key entry: a member would
/// read the 12 words.
pub async fn invite_guarded<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    vault_id: &Uuid,
    email: &str,
    role: Role,
) -> Result<(), PassError> {
    if crate::upgrade::holds_key_entry(client, vault_id).await? {
        return Err(crate::model::key_entry_protected());
    }
    invite(auth, vault_id, email, role).await
}

/// Whether anyone besides the owner is in `vault_id` or invited to it (one `GET .../members`): the key entry is
/// never put in such a vault.
pub async fn has_others<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
) -> Result<bool, PassError> {
    let v = call(
        auth,
        "GET",
        &format!("/v1/pass/vaults/{vault_id}/members"),
        None,
    )
    .await?;
    let list = |k: &str| {
        v.get(k)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let others = list("members")
        .iter()
        .any(|m| !matches!(role_of(m), Ok(Role::Owner)));
    Ok(others || !list("invites").is_empty())
}

/// The caller's invites; the server's `approved` state reads "ready". `store` marks which of them this client accepted
/// and whether the inviter's key was compared.
pub async fn invites<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &PeerStore,
) -> Result<Vec<Invite>, PassError> {
    let v = call(auth, "GET", "/v1/pass/invites", None).await?;
    v.get("invites")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|i| {
            let status = match s(i, "status").as_str() {
                "approved" => "ready".to_string(),
                o => o.to_string(),
            };
            let (iid, inviter) = (s(i, "id"), s(i, "inviter_id"));
            let pinned = store
                .accepted_invite(&iid)
                .filter(|a| a.inviter_id == inviter);
            // The pinned address first (this client's own record), else the row's, else the id the server keeps.
            let shown = store
                .by_user_id(&inviter)
                .map(|p| p.email.clone())
                .filter(|e| !e.is_empty())
                .or_else(|| Some(s(i, "inviter_email")).filter(|e| !e.is_empty()))
                .unwrap_or_else(|| inviter.clone());
            Ok(Invite {
                id: iid,
                vault_id: Uuid::parse_str(&s(i, "vault_id")).map_err(pass_err)?,
                vault_name: None,
                role: role_of(i)?,
                inviter_email: shown,
                status,
                inviter_compared: pinned.is_some()
                    && store.by_user_id(&inviter).is_some_and(|p| p.compared),
                accepted_here: pinned.is_some(),
                inviter_id: inviter,
                invitee_id: String::new(),
                created_at: s(i, "created_at"),
            })
        })
        .collect()
}

/// The open invites of one vault, as its owner or manager sees them (`invites` of the members answer:
/// `{id, role, status, invitee_id}`). No address comes back: `inviter_email` stays empty; `invitee_id` is what the
/// owner's number is computed for ([`safety`]). Finished invites are not listed; `approved` reads "ready".
pub async fn vault_invites<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
) -> Result<Vec<Invite>, PassError> {
    let v = call(
        auth,
        "GET",
        &format!("/v1/pass/vaults/{vault_id}/members"),
        None,
    )
    .await?;
    v.get("invites")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|i| {
            let status = match s(i, "status").as_str() {
                "approved" => "ready".to_string(),
                o => o.to_string(),
            };
            Ok(Invite {
                id: s(i, "id"),
                vault_id: *vault_id,
                vault_name: None,
                role: role_of(i)?,
                inviter_email: String::new(),
                status,
                inviter_id: String::new(),
                invitee_id: s(i, "invitee_id"),
                accepted_here: false,
                inviter_compared: false,
                created_at: s(i, "created_at"),
            })
        })
        .collect()
}

/// Invitee accepts: first fetches the inviter's key and records `{invite id, inviter id, key fingerprint}` in the pin
/// store (compared = false until the user compares), then posts the accept. `finish_invite` completes only an invite
/// recorded here, so a vault the server plants in the list is never opened.
pub async fn accept_invite<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &mut PeerStore,
    invite_id: &str,
) -> Result<(), PassError> {
    let iid = id(invite_id)?.to_string();
    let v = call(auth, "GET", "/v1/pass/invites", None).await?;
    let inv = v
        .get("invites")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|i| s(i, "id") == iid))
        .ok_or_else(|| PassError::Format("unknown invite".into()))?;
    let inviter = s(inv, "inviter_id");
    id(&inviter)?;
    let inviter_email = norm_email(&s(inv, "inviter_email"));
    let pk = fetch_peer(auth, &inviter).await?;
    // A pin for this inviter that holds another key is a change, not something to overwrite silently.
    match store.by_user_id(&inviter) {
        Some(p) if p.key_fp != hex(&pk.fp) => {
            return Err(key_changed(
                auth,
                &inviter,
                Some((p.user_id.clone(), p.public_key.clone())),
                &pk,
            )
            .await);
        }
        Some(_) => {}
        // The address comes from the invite row (empty only when the server did not send one).
        None => {
            // An address already pinned to ANOTHER user id is never replaced by an address match (that pin may be
            // compared): pin this inviter by id alone.
            let taken = store
                .by_email(&inviter_email)
                .is_some_and(|p| p.user_id != inviter);
            let addr = if taken { "" } else { inviter_email.as_str() };
            store.pin(addr, &inviter, &hex(&pk.fp), &pk.key_b64, false)
        }
    }
    call(
        auth,
        "POST",
        &format!("/v1/pass/invites/{iid}/accept"),
        None,
    )
    .await?;
    store.record_accepted(&iid, &inviter, &hex(&pk.fp));
    Ok(())
}

/// Invitee declines an invite (`DELETE /v1/pass/invites/{id}`, allowed for the invitee) and forgets what this client
/// recorded for it. The inviter's pin stays: it is the key of a person, not of the invite.
/// An invite that is already gone (404: taken back, or an earlier try worked) counts as declined.
pub async fn decline_invite<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &mut PeerStore,
    invite_id: &str,
) -> Result<(), PassError> {
    let iid = id(invite_id)?.to_string();
    match call(auth, "DELETE", &format!("/v1/pass/invites/{iid}"), None).await {
        Ok(_) | Err(PassError::Transport(TransportError::Http { status: 404, .. })) => {}
        Err(e) => return Err(e),
    }
    store.finish_accepted(&iid);
    Ok(())
}

/// Owner or manager cancels a pending invite of `vault_id` (`DELETE /v1/pass/invites/{id}`; the server allows the
/// invitee or someone who may manage the invite's role, else 403 = Forbidden). Refuses an id that is not an open invite
/// of that vault, so a wrong pair never deletes anything.
pub async fn cancel_invite<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
    invite_id: &str,
) -> Result<(), PassError> {
    let iid = id(invite_id)?.to_string();
    if !vault_invites(auth, vault_id)
        .await?
        .iter()
        .any(|i| i.id == iid)
    {
        return Err(PassError::Format("unknown invite".into()));
    }
    call(auth, "DELETE", &format!("/v1/pass/invites/{iid}"), None).await?;
    Ok(())
}

/// The user id of a person this client already knows by address (a pinned peer), or None. The server offers no address
/// lookup (it is blind to who has an account), so an unknown address is not "found" here.
pub fn lookup_pinned(store: &PeerStore, email: &str) -> Option<String> {
    store
        .by_email(&norm_email(email))
        .map(|p| p.user_id.clone())
}

fn id(s: &str) -> Result<Uuid, PassError> {
    Uuid::parse_str(s).map_err(pass_err)
}

/// The server's public key of a user (`GET /auth/public-key/{id}`), base64.
async fn public_key<D: HttpDriver>(
    auth: &AuthSession<D>,
    user_id: &str,
) -> Result<String, PassError> {
    let user_id = id(user_id)?;
    let v = call(auth, "GET", &format!("/v1/auth/public-key/{user_id}"), None).await?;
    Ok(s(&v, "public_key"))
}

/// `(user_id, email)` of the signed-in account from `GET /v1/auth/me`; either may be empty on an older server.
pub async fn own_identity<D: HttpDriver>(
    auth: &AuthSession<D>,
) -> Result<(String, String), PassError> {
    let me = call(auth, "GET", "/v1/auth/me", None).await?;
    Ok((s(&me, "user_id"), s(&me, "email")))
}

pub async fn own_user_id<D: HttpDriver>(auth: &AuthSession<D>) -> Result<String, PassError> {
    // The API's `MeResponse` names it `user_id`; an empty id would only fail later as a vague "user id" error.
    let me = call(auth, "GET", "/v1/auth/me", None).await?;
    let id = s(&me, "user_id");
    if id.is_empty() {
        return Err(PassError::Format("auth/me carries no user_id".into()));
    }
    Ok(id)
}

fn key32(b64_key: &str) -> Result<[u8; 32], PassError> {
    unb64(b64_key)?
        .try_into()
        .map_err(|_| PassError::Format("public key is not 32 bytes".into()))
}

/// One key the server named for a user, validated by core (`key_fingerprint`: 32 bytes, canonical, not small-order).
pub(crate) struct PeerKey {
    pub key_b64: String,
    pub key: [u8; 32],
    pub fp: [u8; 32],
}

/// The single fetch of a peer's key. Everything derived from it (the digits, the pin, the seal) uses these bytes.
pub(crate) async fn fetch_peer<D: HttpDriver>(
    auth: &AuthSession<D>,
    user_id: &str,
) -> Result<PeerKey, PassError> {
    let key_b64 = public_key(auth, user_id).await?;
    let key = key32(&key_b64)?;
    let fp = key_fingerprint(&key).map_err(|e| PassError::Format(e.to_string()))?;
    Ok(PeerKey { key_b64, key, fp })
}

async fn digits_of<D: HttpDriver>(
    auth: &AuthSession<D>,
    user_id: &str,
    key: &[u8],
) -> Result<String, PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let own = own_user_id(auth).await?;
    let n =
        safety_number(master, &own, user_id, key).map_err(|e| PassError::Format(e.to_string()))?;
    Ok(n.groups().join(" "))
}

/// The number to compare with a peer and the fingerprint of the key it covers, from ONE key fetch. The function is
/// symmetric (both sides compute the same 60 digits), so an invitee, grantee or item recipient calls it with the
/// inviter's / grantor's / sender's id before anything is sealed for them.
pub async fn safety<D: HttpDriver>(
    auth: &AuthSession<D>,
    user_id: &str,
) -> Result<SafetyInfo, PassError> {
    let user_id = id(user_id)?.to_string();
    let pk = fetch_peer(auth, &user_id).await?;
    Ok(SafetyInfo {
        digits: digits_of(auth, &user_id, &pk.key).await?,
        key_fp: hex(&pk.fp),
    })
}

/// Safety number of both public keys (core `share_flow::safety`), 12 groups of 5 digits.
pub async fn fingerprint<D: HttpDriver>(
    auth: &AuthSession<D>,
    user_id: &str,
) -> Result<String, PassError> {
    Ok(safety(auth, user_id).await?.digits)
}

/// `peer_key_changed` for a key that is not the pinned one: old digits (from the pinned `(user id, key)`, empty when
/// none was pinned) and new digits, plus the new fingerprint the user must compare before [`repin`].
pub(crate) async fn key_changed<D: HttpDriver>(
    auth: &AuthSession<D>,
    user_id: &str,
    old: Option<(String, String)>,
    new: &PeerKey,
) -> PassError {
    let new_digits = match digits_of(auth, user_id, &new.key).await {
        Ok(d) => d,
        Err(e) => return e,
    };
    let old_digits = match old.and_then(|(uid, k)| unb64(&k).ok().map(|k| (uid, k))) {
        Some((uid, k)) => digits_of(auth, &uid, &k).await.unwrap_or_default(),
        None => String::new(),
    };
    peers::peer_key_changed(user_id, &old_digits, &new_digits, &hex(&new.fp))
}

/// The check in front of every seal to a person (H1.4). Fetches the peer's key ONCE, then:
/// - a pin for this address (or id) exists: the id and key fingerprint must equal it, else `peer_key_changed` (nothing
///   sealed, the pin untouched); the seal needs `pin.compared` or `compared`;
/// - no pin: `compared` must be true for the `key_fp` the user saw, else `compare_required` with the digits; then the key
///   is pinned as compared.
///
/// `key_fp` is the fingerprint of the digits the user compared (hex; may be empty for a peer already compared). A
/// fetched key whose fingerprint differs from a given `key_fp` is `peer_key_changed`: the user never saw it.
///
/// Returns the key to seal to; the caller seals through core with `Compared(fp)`.
pub(crate) async fn gate<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &mut PeerStore,
    email: &str,
    user_id: &str,
    compared: bool,
    key_fp: &str,
) -> Result<PeerKey, PassError> {
    let user_id = id(user_id)?.to_string();
    let email = norm_email(email);
    let given = if key_fp.trim().is_empty() {
        None
    } else {
        Some(norm_fp(key_fp)?)
    };
    if compared && given.is_none() {
        return Err(PassError::Format("key_fp is required with compared".into()));
    }
    let pk = fetch_peer(auth, &user_id).await?;
    let fp = hex(&pk.fp);
    let unseen = given.as_ref().is_some_and(|g| *g != fp);
    let pinned = store.find(&email, &user_id).cloned();
    match pinned {
        Some(p) if p.user_id != user_id || p.key_fp != fp => Err(key_changed(
            auth,
            &user_id,
            Some((p.user_id.clone(), p.public_key.clone())),
            &pk,
        )
        .await),
        Some(p) => {
            if unseen {
                return Err(key_changed(auth, &user_id, None, &pk).await);
            }
            if !(p.compared || compared) {
                return Err(peers::compare_required(
                    &digits_of(auth, &user_id, &pk.key).await?,
                    &fp,
                ));
            }
            store.pin(&email, &user_id, &fp, &pk.key_b64, true);
            Ok(pk)
        }
        None => {
            if !compared {
                return Err(peers::compare_required(
                    &digits_of(auth, &user_id, &pk.key).await?,
                    &fp,
                ));
            }
            if unseen {
                return Err(key_changed(auth, &user_id, None, &pk).await);
            }
            store.pin(&email, &user_id, &fp, &pk.key_b64, true);
            Ok(pk)
        }
    }
}

/// After a `peer_key_changed`, or for a person known only by id (an item share's sender, with `email` empty): pins the
/// key, but only after a compare. `key_fp` is the `new_key_fp` of the
/// error; the key is fetched again and must still have that fingerprint (a third key is `peer_key_changed` again).
/// `compared` must be true, else `compare_required` with the digits. Seals nothing: call the seal again afterwards.
pub async fn repin<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &mut PeerStore,
    email: &str,
    user_id: &str,
    compared: bool,
    key_fp: &str,
) -> Result<(), PassError> {
    let user_id = id(user_id)?.to_string();
    let email = norm_email(email);
    let given = norm_fp(key_fp)?;
    let pk = fetch_peer(auth, &user_id).await?;
    let fp = hex(&pk.fp);
    if !compared {
        return Err(peers::compare_required(
            &digits_of(auth, &user_id, &pk.key).await?,
            &fp,
        ));
    }
    if given != fp {
        return Err(key_changed(auth, &user_id, None, &pk).await);
    }
    store.pin(&email, &user_id, &fp, &pk.key_b64, true);
    Ok(())
}

/// Seals `key` for `peer` under `file_id` through core, which refuses any key but the one with fingerprint `peer.fp`
/// before a byte is sealed, and returns the base64 wrap for the approve body.
pub(crate) fn seal_for<D: HttpDriver>(
    auth: &AuthSession<D>,
    invite_or_share_id: &str,
    file_id: &Uuid,
    peer: &PeerKey,
    key: &[u8; 32],
) -> Result<String, PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let sealed = approve_request(
        invite_or_share_id,
        &file_id.to_string(),
        &peer.key_b64,
        master,
        &FileKey::from_bytes(*key),
        PeerKeyExpectation::Compared(peer.fp),
    )
    .map_err(|e| match e {
        beebeeb_core::share_flow::ShareFlowError::PeerKeyChanged => {
            peers::coded(peers::PEER_KEY_CHANGED, serde_json::json!({}))
        }
        e => PassError::Encrypt(e.to_string()),
    })?;
    sealed
        .request
        .body
        .as_ref()
        .and_then(|b| b.get("encrypted_file_key"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| PassError::Encrypt("no sealed key".into()))
}

fn open_from<D: HttpDriver>(
    auth: &AuthSession<D>,
    sender_pub_b64: &str,
    file_id: &Uuid,
    wrapped_b64: &str,
) -> Result<[u8; 32], PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let fk = open_member_file_key(
        master,
        &key32(sender_pub_b64)?,
        &file_id.to_string(),
        &unb64(wrapped_b64)?,
    )
    .map_err(|_| PassError::Decrypt)?;
    Ok(*fk.as_bytes())
}

/// Owner/manager: wraps the vault key for the invitee's public key and posts it. First contact needs
/// `compared = true` with the `key_fp` of the number shown ([`safety`] of the invite's `invitee_id`); `email` is the
/// address the invite was typed for. Empty (typed on another device): `compared = true` is required, else `compare_required`, even for an already-compared id.
pub async fn approve_invite<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    store: &mut PeerStore,
    vault_id: &Uuid,
    invite_id: &str,
    email: &str,
    compared: bool,
    key_fp: &str,
) -> Result<(), PassError> {
    let iid = id(invite_id)?;
    let v = call(
        auth,
        "GET",
        &format!("/v1/pass/vaults/{vault_id}/members"),
        None,
    )
    .await?;
    let invitee = v
        .get("invites")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|i| s(i, "id") == iid.to_string()))
        .map(|i| s(i, "invitee_id"))
        .filter(|u| !u.is_empty())
        .ok_or_else(|| PassError::Format("invite is not accepted yet".into()))?;
    // The invite was refused for a vault with the key entry; this catches an entry put there since (the cache, as
    // this client last pulled the vault).
    if client
        .cache()
        .list_items(vault_id)?
        .iter()
        .any(|(_, c)| c.item.is_key_entry())
    {
        return Err(crate::model::key_entry_protected());
    }
    let vk = client
        .vault_key(vault_id)
        .ok_or(PassError::UnknownVault(*vault_id))?;
    // No address to check the id against (invite typed on another device): never a silent path, always a compare.
    if email.trim().is_empty() && !compared {
        let pk = fetch_peer(auth, &invitee).await?;
        return Err(peers::compare_required(
            &digits_of(auth, &invitee, &pk.key).await?,
            &hex(&pk.fp),
        ));
    }
    let pk = gate(auth, store, email, &invitee, compared, key_fp).await?;
    let wrapped = seal_for(auth, invite_id, vault_id, &pk, vk.as_bytes())?;
    call(
        auth,
        "POST",
        &format!("/v1/pass/vaults/{vault_id}/invites/{iid}/approve"),
        Some(json!({"wrapped_key": wrapped})),
    )
    .await
    .map(|_| ())
}

/// Invitee: opens the wrapped key and stores it re-wrapped under their own `pass_root`. Only for an invite this
/// client accepted ([`accept_invite`]) with the inviter the server still names and the key pinned then; anything else
/// is `invite_not_accepted` or `peer_key_changed` and the wrap is not opened.
pub async fn finish_invite<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    store: &mut PeerStore,
    invite_id: &str,
) -> Result<(), PassError> {
    let iid = id(invite_id)?;
    let accepted = store
        .accepted_invite(&iid.to_string())
        .cloned()
        .ok_or_else(|| peers::coded(peers::INVITE_NOT_ACCEPTED, json!({})))?;
    let v = call(auth, "GET", "/v1/pass/invites", None).await?;
    let inv = v
        .get("invites")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|i| s(i, "id") == iid.to_string()))
        .ok_or_else(|| PassError::Format("unknown invite".into()))?;
    let wrapped = inv
        .get("wrapped_key")
        .and_then(Value::as_str)
        .filter(|w| !w.is_empty());
    let wrapped = wrapped.ok_or_else(|| PassError::Format("invite is not approved yet".into()))?;
    let vault_id = id(&s(inv, "vault_id"))?;
    let inviter = s(inv, "inviter_id");
    let pk = fetch_peer(auth, &inviter).await?;
    if inviter != accepted.inviter_id || hex(&pk.fp) != accepted.key_fp {
        let old = store
            .by_user_id(&accepted.inviter_id)
            .map(|p| (p.user_id.clone(), p.public_key.clone()));
        return Err(key_changed(auth, &inviter, old, &pk).await);
    }
    let vk = VaultKey::from_bytes(open_from(auth, &pk.key_b64, &vault_id, wrapped)?);
    let own = wrap_vault_key(auth.pass_root()?, &vault_id, &vk)?;
    call(
        auth,
        "POST",
        &format!("/v1/pass/invites/{iid}/finish"),
        Some(json!({"wrapped_key": b64(&own)})),
    )
    .await?;
    client.add_vault_key(vault_id, vk);
    store.finish_accepted(&iid.to_string());
    Ok(())
}

pub async fn set_role<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
    user_id: &str,
    role: Role,
) -> Result<(), PassError> {
    let uid = id(user_id)?;
    call(
        auth,
        "PUT",
        &format!("/v1/pass/vaults/{vault_id}/members/{uid}"),
        Some(json!({"role": role_str(role)})),
    )
    .await
    .map(|_| ())
}

/// Drops the member row. The vault key is not rotated in v1 ("copied data stays copied").
pub async fn remove_member<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
    user_id: &str,
) -> Result<(), PassError> {
    let uid = id(user_id)?;
    call(
        auth,
        "DELETE",
        &format!("/v1/pass/vaults/{vault_id}/members/{uid}"),
        None,
    )
    .await
    .map(|_| ())
}

/// [`transfer_ownership`], refused (`key_entry_protected`, nothing sent) when the vault holds the key entry: it would be in
/// somebody else's vault, where its own account can't write it any more.
pub async fn transfer_guarded<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    vault_id: &Uuid,
    user_id: &str,
) -> Result<(), PassError> {
    if crate::upgrade::holds_key_entry(client, vault_id).await? {
        return Err(crate::model::key_entry_protected());
    }
    transfer_ownership(auth, vault_id, user_id).await
}

pub async fn transfer_ownership<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
    user_id: &str,
) -> Result<(), PassError> {
    let uid = id(user_id)?;
    call(
        auth,
        "POST",
        &format!("/v1/pass/vaults/{vault_id}/transfer"),
        Some(json!({"user_id": uid})),
    )
    .await
    .map(|_| ())
}

pub async fn leave_vault<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
) -> Result<(), PassError> {
    call(
        auth,
        "POST",
        &format!("/v1/pass/vaults/{vault_id}/leave"),
        None,
    )
    .await
    .map(|_| ())
}

/// The item body (no vault-key wrap) sealed under the item key alone, so the recipient needs only that key.
fn seal_item_copy(
    ik: &ItemKey,
    vault_id: &Uuid,
    item_id: &Uuid,
    item: &Item,
) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(item).map_err(pass_err)?;
    seal_raw_with_aad(
        &FileKey::from_bytes(*ik.as_bytes()),
        &json,
        &item_aad_v2(vault_id, item_id),
    )
    .map_err(|e| PassError::Encrypt(e.to_string()))
}

/// Shares one item (wraps its item key for the recipient). The item must have been opened or saved by this
/// client (so its key is known). Wire shape (server task 78): `POST .../shares {email, role, ciphertext}`
/// answers `{share_id, recipient_id?}`; when the recipient is known the key goes over at once with
/// `POST /v1/pass/shared-items/{share_id}/approve {wrapped_key}`, after [`gate`]: the FIRST share to an address needs
/// `compared = true` with the `key_fp` of the number shown (`compare_required` otherwise); a refused seal leaves the
/// share pending on the server (no key was handed over; the retry refreshes the same row). An empty `email` always
/// needs `compared = true`, else `compare_required`, even for an already-compared id.
pub async fn share_item<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    store: &mut PeerStore,
    vault_id: &Uuid,
    item_id: &Uuid,
    email: &str,
    role: Role,
    compared: bool,
    key_fp: &str,
) -> Result<(), PassError> {
    let ik = client
        .item_key(vault_id, item_id)
        .ok_or_else(|| PassError::Format("item key unknown: open the item first".into()))?;
    let item = client
        .cache()
        .get_item(vault_id, item_id)?
        .ok_or_else(|| PassError::Format("item not cached".into()))?
        .item;
    // What is held of it here is an older version: nobody gets that.
    if client.is_unread(vault_id, item_id) {
        return Err(PassError::Format("this item needs a newer version of the app".into()));
    }
    if item.is_key_entry() {
        return Err(crate::model::key_entry_protected());
    }
    let ciphertext = seal_item_copy(ik, vault_id, item_id, &item)?;
    let v = call(
        auth,
        "POST",
        &format!("/v1/pass/vaults/{vault_id}/items/{item_id}/shares"),
        Some(json!({"email": norm_email(email), "role": role_str(role), "ciphertext": b64(&ciphertext)})),
    )
    .await?;
    let (share_id, recipient) = (s(&v, "share_id"), s(&v, "recipient_id"));
    if recipient.is_empty() {
        // No account behind the address: the server parked a pending share. Take it back so none is created.
        if !share_id.is_empty() {
            let _ = call(
                auth,
                "DELETE",
                &format!("/v1/pass/shared-items/{}", id(&share_id)?),
                None,
            )
            .await;
        }
        return Err(peers::coded(peers::UNKNOWN_RECIPIENT, json!({})));
    }
    if !share_id.is_empty() {
        // No address to check the id against: never a silent path, always a compare (as in `approve_invite`).
        if email.trim().is_empty() && !compared {
            let pk = fetch_peer(auth, &recipient).await?;
            return Err(peers::compare_required(
                &digits_of(auth, &recipient, &pk.key).await?,
                &hex(&pk.fp),
            ));
        }
        let pk = gate(auth, store, email, &recipient, compared, key_fp).await?;
        let wrapped = seal_for(auth, &share_id, item_id, &pk, ik.as_bytes())?;
        call(
            auth,
            "POST",
            &format!("/v1/pass/shared-items/{share_id}/approve"),
            Some(json!({"wrapped_key": wrapped})),
        )
        .await?;
    }
    Ok(())
}

/// Owner side, after saving an item: pushes the refreshed copy to every open share of it
/// (`PUT /v1/pass/shared-items/{share_id} {ciphertext, base_revision}`). The server checks the sharer's `base_revision`
/// against the copy's own revision (a recipient editor's newer write must win a race), so a stale base answers 409 with the
/// current revision; [`put_share_copy`] retries once on that. The caller must have pulled the vault so the saved item and its key are cached.
/// A copy that has another item key than the item has now is left as it is (`share_key_changed`): the recipient holds only the
/// key of that copy, and could not open a new one.
/// Returns how many shares were refreshed; one share failing does not stop the rest (first error returned after).
pub async fn push_item_shares<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
) -> Result<usize, PassError> {
    push_shares(auth, client, None, vault_id, item_id).await
}

/// As [`push_item_shares`], and a copy that got another item key is not left behind: the current key is handed over to
/// the recipient (`POST /v1/pass/shared-items/{share_id}/approve`) when `store` holds that recipient as compared and
/// their fetched key still has the pinned fingerprint, then the copy is written. Anything else stays `share_key_changed`.
pub async fn push_item_shares_with<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    store: &PeerStore,
    vault_id: &Uuid,
    item_id: &Uuid,
) -> Result<usize, PassError> {
    push_shares(auth, client, Some(store), vault_id, item_id).await
}

async fn push_shares<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    store: Option<&PeerStore>,
    vault_id: &Uuid,
    item_id: &Uuid,
) -> Result<usize, PassError> {
    let list = call(auth, "GET", "/v1/pass/shared-items", None).await?;
    let shares: Vec<(String, String, bool)> = list
        .get("outgoing")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter(|o| {
            s(o, "vault_id") == vault_id.to_string() && s(o, "item_id") == item_id.to_string()
        })
        // Pending: no key was handed over yet, so there is nothing to keep readable.
        .map(|o| (s(o, "share_id"), s(o, "recipient_id"), s(o, "status") == "pending"))
        .filter(|(x, _, _)| !x.is_empty())
        .collect();
    if shares.is_empty() {
        return Ok(0);
    }
    // The device that can read it brings the copies up itself.
    if client.is_unread(vault_id, item_id) {
        return Ok(0);
    }
    let ik = client
        .item_key(vault_id, item_id)
        .ok_or_else(|| PassError::Format("item key unknown".into()))?;
    let item = client
        .cache()
        .get_item(vault_id, item_id)?
        .ok_or_else(|| PassError::Format("item not cached".into()))?
        .item;
    let ciphertext = b64(&seal_item_copy(ik, vault_id, item_id, &item)?);
    let (mut done, mut first_err) = (0, None);
    for (share_id, recipient_id, pending) in shares {
        let opens = if pending {
            Ok(true)
        } else {
            copy_opens(auth, &share_id, ik, vault_id, item_id).await
        };
        let sent = match opens {
            Ok(true) => put_share_copy(auth, &share_id, &ciphertext).await,
            Ok(false) => match store {
                Some(store) => {
                    hand_key_and_put(auth, store, &share_id, &recipient_id, ik, item_id, &ciphertext)
                        .await
                }
                None => Err(PassError::Format("share_key_changed".into())),
            },
            Err(e) => Err(e),
        };
        match sent {
            Ok(()) => done += 1,
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    first_err.map_or(Ok(done), Err)
}

/// The recipient has a copy under another item key: seals the current key for the pinned, compared recipient and posts
/// it, then writes the new copy. No compared pin, or a key that differs from it, stays `share_key_changed`.
async fn hand_key_and_put<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &PeerStore,
    share_id: &str,
    recipient_id: &str,
    ik: &ItemKey,
    item_id: &Uuid,
    ciphertext: &str,
) -> Result<(), PassError> {
    let Some(pin) = store.by_user_id(recipient_id) else {
        return Err(PassError::Format("share_key_changed".into()));
    };
    if !pin.compared {
        return Err(PassError::Format("share_key_changed".into()));
    }
    let peer = fetch_peer(auth, recipient_id).await?;
    if hex(&peer.fp) != pin.key_fp {
        return Err(PassError::Format("share_key_changed".into()));
    }
    let wrapped = seal_for(auth, share_id, item_id, &peer, ik.as_bytes())?;
    call(
        auth,
        "POST",
        &format!("/v1/pass/shared-items/{}/approve", id(share_id)?),
        Some(json!({"wrapped_key": wrapped})),
    )
    .await?;
    put_share_copy(auth, share_id, ciphertext).await
}

/// Whether the copy a recipient has opens with `ik`: then they can open a new copy sealed with it too.
async fn copy_opens<D: HttpDriver>(
    auth: &AuthSession<D>,
    share_id: &str,
    ik: &ItemKey,
    vault_id: &Uuid,
    item_id: &Uuid,
) -> Result<bool, PassError> {
    let path = format!("/v1/pass/shared-items/{}", id(share_id)?);
    let v = call(auth, "GET", &path, None).await?;
    let copy = unb64(&s(&v, "ciphertext"))?;
    let key = FileKey::from_bytes(*ik.as_bytes());
    Ok(open_raw_with_aad(&key, &copy, &item_aad_v2(vault_id, item_id)).is_ok())
}

/// One `PUT /shared-items/{share_id}`. The copy has its own revision counter that this client does not track, so it sends 0
/// and, on the server's 409 `{current_revision}`, sends again with that revision. Only one retry: a second 409 means the
/// copy changed again in between, which is surfaced and left for the next save.
async fn put_share_copy<D: HttpDriver>(
    auth: &AuthSession<D>,
    share_id: &str,
    ciphertext: &str,
) -> Result<(), PassError> {
    let path = format!("/v1/pass/shared-items/{}", id(share_id)?);
    let mut base = 0u64;
    for attempt in 0..2 {
        match call(
            auth,
            "PUT",
            &path,
            Some(json!({"ciphertext": ciphertext, "base_revision": base})),
        )
        .await
        {
            Ok(_) => return Ok(()),
            Err(PassError::Transport(TransportError::Http { status: 409, body }))
                if attempt == 0 =>
            {
                base = serde_json::from_str::<Value>(&body)
                    .ok()
                    .and_then(|v| v.get("current_revision").and_then(Value::as_u64))
                    .ok_or_else(|| PassError::Format("409 without current_revision".into()))?;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!("the second attempt always returns")
}

/// Item shares received. Opening stays automatic (decision d); `from_compared` is the mark whether the sender's key was
/// compared on this client, for the UI to show.
pub async fn shared_items<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &PeerStore,
) -> Result<Vec<SharedItem>, PassError> {
    let v = call(auth, "GET", "/v1/pass/shared-items", None).await?;
    v.get("items")
        .or_else(|| v.get("shares"))
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|i| {
            let from = s(i, "from_id");
            Ok(SharedItem {
                share_id: s(i, "share_id"),
                vault_id: id(&s(i, "vault_id"))?,
                item_id: id(&s(i, "item_id"))?,
                role: role_of(i)?,
                from_compared: store.by_user_id(&from).is_some_and(|p| p.compared),
                from_email: i
                    .get("from_email")
                    .and_then(Value::as_str)
                    .filter(|e| !e.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| from.clone()),
                from_id: from,
                created_at: i.get("created_at").and_then(Value::as_i64).unwrap_or(0),
            })
        })
        .collect()
}

/// The rows of one share array in the answer, with the recipient's address from the pin store.
fn share_rows(list: &Value, key: &str, store: &PeerStore) -> Result<Vec<OutgoingShare>, PassError> {
    list.get(key)
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|o| {
            let to = s(o, "recipient_id");
            let pin = store.by_user_id(&to);
            Ok(OutgoingShare {
                share_id: s(o, "share_id"),
                vault_id: id(&s(o, "vault_id"))?,
                item_id: id(&s(o, "item_id"))?,
                role: role_of(o)?,
                status: s(o, "status"),
                recipient_email: pin.map(|p| p.email.clone()).unwrap_or_default(),
                recipient_compared: pin.is_some_and(|p| p.compared),
                recipient_id: to,
                shared_by: s(o, "shared_by"),
            })
        })
        .collect()
}

/// The item shares this account made (`outgoing`), with the recipient's address from the pin store.
pub async fn my_item_shares<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &PeerStore,
) -> Result<Vec<OutgoingShare>, PassError> {
    let v = call(auth, "GET", "/v1/pass/shared-items", None).await?;
    share_rows(&v, "outgoing", store)
}

/// Every item share this account may see: what it made (`outgoing`), then what a manager shared from a vault it owns
/// (`from_my_vaults`, with `shared_by`). One request; an older server without that list gives the first only.
pub async fn all_item_shares<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &PeerStore,
) -> Result<Vec<OutgoingShare>, PassError> {
    let v = call(auth, "GET", "/v1/pass/shared-items", None).await?;
    let mut rows = share_rows(&v, "outgoing", store)?;
    rows.extend(share_rows(&v, "from_my_vaults", store)?);
    Ok(rows)
}

/// The item shares this account made in `vault_id` to one member, for the UI to offer after removing that member
/// (nothing is revoked automatically: copied data stays copied).
pub async fn member_item_shares<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &PeerStore,
    vault_id: &Uuid,
    user_id: &str,
) -> Result<Vec<OutgoingShare>, PassError> {
    Ok(all_item_shares(auth, store)
        .await?
        .into_iter()
        .filter(|o| o.vault_id == *vault_id && o.recipient_id == user_id)
        .collect())
}

/// Revokes one item share I made (`DELETE /v1/pass/shared-items/{share_id}`): the recipient can no longer open it.
pub async fn revoke_item_share<D: HttpDriver>(
    auth: &AuthSession<D>,
    share_id: &str,
) -> Result<(), PassError> {
    call(
        auth,
        "DELETE",
        &format!("/v1/pass/shared-items/{}", id(share_id)?),
        None,
    )
    .await
    .map(|_| ())
}

/// Recipient: opens one shared item with the item key sealed for them. Opens only that item.
/// `GET /v1/pass/shared-items/{share_id}` -> `{vault_id, item_id, from_id, wrapped_key, ciphertext}`.
///
/// A sender with a pin must still have the pinned key (else `peer_key_changed`, nothing opened); an unpinned sender
/// opens automatically (decision d).
pub async fn open_shared_item<D: HttpDriver>(
    auth: &AuthSession<D>,
    store: &PeerStore,
    share_id: &str,
) -> Result<(Uuid, Item), PassError> {
    let v = call(
        auth,
        "GET",
        &format!("/v1/pass/shared-items/{}", id(share_id)?),
        None,
    )
    .await?;
    let (vault_id, item_id) = (id(&s(&v, "vault_id"))?, id(&s(&v, "item_id"))?);
    let from = s(&v, "from_id");
    let pk = fetch_peer(auth, &from).await?;
    if let Some(p) = store.by_user_id(&from)
        && p.key_fp != hex(&pk.fp)
    {
        return Err(key_changed(
            auth,
            &from,
            Some((p.user_id.clone(), p.public_key.clone())),
            &pk,
        )
        .await);
    }
    let ik = ItemKey::from_bytes(open_from(
        auth,
        &pk.key_b64,
        &item_id,
        &s(&v, "wrapped_key"),
    )?);
    let json = open_raw_with_aad(
        &FileKey::from_bytes(*ik.as_bytes()),
        &unb64(&s(&v, "ciphertext"))?,
        &item_aad_v2(&vault_id, &item_id),
    )
    .map_err(|_| PassError::Decrypt)?;
    Ok((
        item_id,
        serde_json::from_slice(&json).map_err(|e| crate::error::json_err(&e))?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut f = std::pin::pin!(f);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    /// Mirrors the server: the copy sits at `current`; a PUT whose `base_revision` differs is a 409 with the current revision.
    #[derive(Clone)]
    struct Copy {
        current: u64,
        puts: Rc<RefCell<Vec<u64>>>,
        always_conflict: bool,
    }

    impl HttpDriver for Copy {
        async fn request(
            &self,
            _m: &str,
            _p: &str,
            b: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            let base = serde_json::from_str::<Value>(&b.unwrap()).unwrap()["base_revision"]
                .as_u64()
                .unwrap();
            self.puts.borrow_mut().push(base);
            if base != self.current || self.always_conflict {
                let body = format!(
                    r#"{{"current_revision":{},"error":"revision_conflict","message":"the revision is out of date"}}"#,
                    self.current
                );
                return Ok((409, body));
            }
            Ok((200, format!(r#"{{"revision":{}}}"#, self.current + 1)))
        }
    }

    const SHARE: &str = "4b912cbf-10b7-45db-a462-54eba69f8640";

    fn run(copy: &Copy) -> Result<(), PassError> {
        let mut auth = AuthSession::new(copy.clone());
        auth.assume_signed_in();
        block_on(put_share_copy(&auth, SHARE, "Y3Q"))
    }

    #[test]
    fn owner_push_retries_once_with_the_copys_current_revision() {
        let c = Copy {
            current: 2,
            puts: Rc::default(),
            always_conflict: false,
        };
        run(&c).unwrap();
        assert_eq!(*c.puts.borrow(), vec![0, 2]);
    }

    #[test]
    fn owner_push_on_a_fresh_copy_is_one_request() {
        let c = Copy {
            current: 0,
            puts: Rc::default(),
            always_conflict: false,
        };
        run(&c).unwrap();
        assert_eq!(*c.puts.borrow(), vec![0]);
    }

    #[test]
    fn a_second_conflict_is_surfaced_not_looped() {
        let c = Copy {
            current: 5,
            puts: Rc::default(),
            always_conflict: true,
        };
        assert!(matches!(
            run(&c),
            Err(PassError::Transport(TransportError::Http {
                status: 409,
                ..
            }))
        ));
        assert_eq!(c.puts.borrow().len(), 2);
    }
}
