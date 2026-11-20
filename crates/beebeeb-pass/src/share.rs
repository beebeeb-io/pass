#![allow(clippy::too_many_arguments)]
//! Sharing vaults (roles, transfer) and single items, with sealed key wrap to the recipient
//! (core `share_flow`). The server is blind: invites carry no addresses back, so [`Member::email`] and
//! [`Invite::inviter_email`] hold what the server knows (empty / the inviter's user id).
//!
//! Invite flow: owner `invite` -> invitee `accept_invite` -> owner `approve_invite` (vault key sealed for the
//! invitee's X25519 key) -> invitee `finish_invite` (opens it, stores it re-wrapped under their `pass_root`).
//! No vault key rotation on removal in v1: copied data stays copied.
use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::FileKey;
use beebeeb_core::share_flow::member::{PeerKeyExpectation, approve_request};
use beebeeb_core::share_flow::{open_member_file_key, safety::safety_number};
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
use crate::sync::SyncClient;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Member {
    pub user_id: String,
    /// The server is blind to member addresses: empty unless a host fills it.
    #[serde(default)]
    pub email: String,
    pub role: Role,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedItem {
    pub share_id: String,
    pub vault_id: Uuid,
    pub item_id: Uuid,
    pub role: Role,
    pub from_email: String,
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
    let (status, text) = auth.driver().request(method, path, body.map(|b| b.to_string())).await?;
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body: text }.into());
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(pass_err)
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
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

pub async fn members<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid) -> Result<Vec<Member>, PassError> {
    let v = call(auth, "GET", &format!("/v1/pass/vaults/{vault_id}/members"), None).await?;
    v.get("members")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|m| Ok(Member { user_id: s(m, "user_id"), email: s(m, "email"), role: role_of(m)? }))
        .collect()
}

pub async fn invite<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, email: &str, role: Role) -> Result<(), PassError> {
    call(
        auth,
        "POST",
        &format!("/v1/pass/vaults/{vault_id}/invites"),
        Some(json!({"email": email.trim().to_lowercase(), "role": role_str(role)})),
    )
    .await
    .map(|_| ())
}

/// The caller's invites; the server's `approved` state reads "ready".
pub async fn invites<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<Invite>, PassError> {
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
            Ok(Invite {
                id: s(i, "id"),
                vault_id: Uuid::parse_str(&s(i, "vault_id")).map_err(pass_err)?,
                vault_name: None,
                role: role_of(i)?,
                inviter_email: s(i, "inviter_id"),
                status,
            })
        })
        .collect()
}

/// The open invites of one vault, as its owner or manager sees them (`invites` of the members answer:
/// `{id, role, status, invitee_id}`). No address comes back: `inviter_email` stays empty. Finished invites
/// are not listed; `approved` reads "ready" as in [`invites`].
pub async fn vault_invites<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid) -> Result<Vec<Invite>, PassError> {
    let v = call(auth, "GET", &format!("/v1/pass/vaults/{vault_id}/members"), None).await?;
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
            })
        })
        .collect()
}

pub async fn accept_invite<D: HttpDriver>(auth: &AuthSession<D>, invite_id: &str) -> Result<(), PassError> {
    call(auth, "POST", &format!("/v1/pass/invites/{}/accept", id(invite_id)?), None).await.map(|_| ())
}

fn id(s: &str) -> Result<Uuid, PassError> {
    Uuid::parse_str(s).map_err(pass_err)
}

/// `(user_id, public key b64)` of a user.
async fn public_key<D: HttpDriver>(auth: &AuthSession<D>, user_id: &str) -> Result<String, PassError> {
    let user_id = id(user_id)?;
    let v = call(auth, "GET", &format!("/v1/auth/public-key/{user_id}"), None).await?;
    Ok(s(&v, "public_key"))
}

async fn own_user_id<D: HttpDriver>(auth: &AuthSession<D>) -> Result<String, PassError> {
    // The API's `MeResponse` names it `user_id`; an empty id would only fail later as a vague "user id" error.
    let me = call(auth, "GET", "/v1/auth/me", None).await?;
    let id = s(&me, "user_id");
    if id.is_empty() {
        return Err(PassError::Format("auth/me carries no user_id".into()));
    }
    Ok(id)
}

fn key32(b64_key: &str) -> Result<[u8; 32], PassError> {
    unb64(b64_key)?.try_into().map_err(|_| PassError::Format("public key is not 32 bytes".into()))
}

/// Seals `key` for `recipient_pub_b64` under `file_id` and returns the base64 wrap for the approve body.
fn seal_for<D: HttpDriver>(
    auth: &AuthSession<D>,
    invite_or_share_id: &str,
    file_id: &Uuid,
    recipient_pub_b64: &str,
    key: &[u8; 32],
) -> Result<String, PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let sealed = approve_request(
        invite_or_share_id,
        &file_id.to_string(),
        recipient_pub_b64,
        master,
        &FileKey::from_bytes(*key),
        PeerKeyExpectation::NotCompared,
    )
    .map_err(|e| PassError::Encrypt(e.to_string()))?;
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
    let fk = open_member_file_key(master, &key32(sender_pub_b64)?, &file_id.to_string(), &unb64(wrapped_b64)?)
        .map_err(|_| PassError::Decrypt)?;
    Ok(*fk.as_bytes())
}

/// Owner/manager: wraps the vault key for the invitee's public key and posts it.
pub async fn approve_invite<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    invite_id: &str,
) -> Result<(), PassError> {
    let iid = id(invite_id)?;
    let v = call(auth, "GET", &format!("/v1/pass/vaults/{vault_id}/members"), None).await?;
    let invitee = v
        .get("invites")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|i| s(i, "id") == iid.to_string()))
        .map(|i| s(i, "invitee_id"))
        .filter(|u| !u.is_empty())
        .ok_or_else(|| PassError::Format("invite is not accepted yet".into()))?;
    let pk = public_key(auth, &invitee).await?;
    let vk = client.vault_key(vault_id).ok_or(PassError::UnknownVault(*vault_id))?;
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

/// Invitee: opens the wrapped key and stores it re-wrapped under their own `pass_root`.
pub async fn finish_invite<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    invite_id: &str,
) -> Result<(), PassError> {
    let iid = id(invite_id)?;
    let v = call(auth, "GET", "/v1/pass/invites", None).await?;
    let inv = v
        .get("invites")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().find(|i| s(i, "id") == iid.to_string()))
        .ok_or_else(|| PassError::Format("unknown invite".into()))?;
    let wrapped = inv.get("wrapped_key").and_then(Value::as_str).filter(|w| !w.is_empty());
    let wrapped = wrapped.ok_or_else(|| PassError::Format("invite is not approved yet".into()))?;
    let vault_id = id(&s(inv, "vault_id"))?;
    let pk = public_key(auth, &s(inv, "inviter_id")).await?;
    let vk = VaultKey::from_bytes(open_from(auth, &pk, &vault_id, wrapped)?);
    let own = wrap_vault_key(auth.pass_root()?, &vault_id, &vk)?;
    call(auth, "POST", &format!("/v1/pass/invites/{iid}/finish"), Some(json!({"wrapped_key": b64(&own)})))
        .await?;
    client.add_vault_key(vault_id, vk);
    Ok(())
}

/// Safety number of both public keys (core `share_flow::safety`), 12 groups of 5 digits.
pub async fn fingerprint<D: HttpDriver>(auth: &AuthSession<D>, user_id: &str) -> Result<String, PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let own = own_user_id(auth).await?;
    let pk = key32(&public_key(auth, user_id).await?)?;
    let n = safety_number(master, &own, user_id, &pk).map_err(|e| PassError::Format(e.to_string()))?;
    Ok(n.groups().join(" "))
}

pub async fn set_role<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, user_id: &str, role: Role) -> Result<(), PassError> {
    let uid = id(user_id)?;
    call(auth, "PUT", &format!("/v1/pass/vaults/{vault_id}/members/{uid}"), Some(json!({"role": role_str(role)})))
        .await
        .map(|_| ())
}

/// Drops the member row. The vault key is not rotated in v1 ("copied data stays copied").
pub async fn remove_member<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, user_id: &str) -> Result<(), PassError> {
    let uid = id(user_id)?;
    call(auth, "DELETE", &format!("/v1/pass/vaults/{vault_id}/members/{uid}"), None).await.map(|_| ())
}

pub async fn transfer_ownership<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid, user_id: &str) -> Result<(), PassError> {
    let uid = id(user_id)?;
    call(auth, "POST", &format!("/v1/pass/vaults/{vault_id}/transfer"), Some(json!({"user_id": uid})))
        .await
        .map(|_| ())
}

pub async fn leave_vault<D: HttpDriver>(auth: &AuthSession<D>, vault_id: &Uuid) -> Result<(), PassError> {
    call(auth, "POST", &format!("/v1/pass/vaults/{vault_id}/leave"), None).await.map(|_| ())
}

/// The item body (no vault-key wrap) sealed under the item key alone, so the recipient needs only that key.
fn seal_item_copy(ik: &ItemKey, vault_id: &Uuid, item_id: &Uuid, item: &Item) -> Result<Vec<u8>, PassError> {
    let json = serde_json::to_vec(item).map_err(pass_err)?;
    seal_raw_with_aad(&FileKey::from_bytes(*ik.as_bytes()), &json, &item_aad_v2(vault_id, item_id))
        .map_err(|e| PassError::Encrypt(e.to_string()))
}

/// Shares one item (wraps its item key for the recipient). The item must have been opened or saved by this
/// client (so its key is known). Wire shape (server task 78): `POST .../shares {email, role, ciphertext}`
/// answers `{share_id, recipient_id?}`; when the recipient is known the key goes over at once with
/// `POST /v1/pass/shared-items/{share_id}/approve {wrapped_key}`.
pub async fn share_item<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
    email: &str,
    role: Role,
) -> Result<(), PassError> {
    let ik = client.item_key(vault_id, item_id).ok_or_else(|| PassError::Format("item key unknown: open the item first".into()))?;
    let item = client.cache().get_item(vault_id, item_id)?.ok_or_else(|| PassError::Format("item not cached".into()))?.item;
    let ciphertext = seal_item_copy(ik, vault_id, item_id, &item)?;
    let v = call(
        auth,
        "POST",
        &format!("/v1/pass/vaults/{vault_id}/items/{item_id}/shares"),
        Some(json!({"email": email.trim().to_lowercase(), "role": role_str(role), "ciphertext": b64(&ciphertext)})),
    )
    .await?;
    let (share_id, recipient) = (s(&v, "share_id"), s(&v, "recipient_id"));
    if !share_id.is_empty() && !recipient.is_empty() {
        let pk = public_key(auth, &recipient).await?;
        let wrapped = seal_for(auth, &share_id, item_id, &pk, ik.as_bytes())?;
        call(auth, "POST", &format!("/v1/pass/shared-items/{share_id}/approve"), Some(json!({"wrapped_key": wrapped})))
            .await?;
    }
    Ok(())
}

/// Owner side, after saving an item: pushes the refreshed copy to every open share of it
/// (`PUT /v1/pass/shared-items/{share_id} {ciphertext, base_revision}`). The server checks the sharer's `base_revision`
/// against the copy's own revision (a recipient editor's newer write must win a race), so a stale base answers 409 with the
/// current revision; [`put_share_copy`] retries once on that. The caller must have pulled the vault so the saved item and its key are cached.
/// Returns how many shares were refreshed; one share failing does not stop the rest (first error returned after).
pub async fn push_item_shares<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    vault_id: &Uuid,
    item_id: &Uuid,
) -> Result<usize, PassError> {
    let list = call(auth, "GET", "/v1/pass/shared-items", None).await?;
    let ids: Vec<String> = list
        .get("outgoing")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter(|o| s(o, "vault_id") == vault_id.to_string() && s(o, "item_id") == item_id.to_string())
        .map(|o| s(o, "share_id"))
        .filter(|x| !x.is_empty())
        .collect();
    if ids.is_empty() {
        return Ok(0);
    }
    let ik = client.item_key(vault_id, item_id).ok_or_else(|| PassError::Format("item key unknown".into()))?;
    let item = client.cache().get_item(vault_id, item_id)?.ok_or_else(|| PassError::Format("item not cached".into()))?.item;
    let ciphertext = b64(&seal_item_copy(ik, vault_id, item_id, &item)?);
    let (mut done, mut first_err) = (0, None);
    for share_id in ids {
        match put_share_copy(auth, &share_id, &ciphertext).await {
            Ok(()) => done += 1,
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    first_err.map_or(Ok(done), Err)
}

/// One `PUT /shared-items/{share_id}`. The copy has its own revision counter that this client does not track, so it sends 0
/// and, on the server's 409 `{current_revision}`, sends again with that revision. Only one retry: a second 409 means the
/// copy changed again in between, which is surfaced and left for the next save.
async fn put_share_copy<D: HttpDriver>(auth: &AuthSession<D>, share_id: &str, ciphertext: &str) -> Result<(), PassError> {
    let path = format!("/v1/pass/shared-items/{}", id(share_id)?);
    let mut base = 0u64;
    for attempt in 0..2 {
        match call(auth, "PUT", &path, Some(json!({"ciphertext": ciphertext, "base_revision": base}))).await {
            Ok(_) => return Ok(()),
            Err(PassError::Transport(TransportError::Http { status: 409, body })) if attempt == 0 => {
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

pub async fn shared_items<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<SharedItem>, PassError> {
    let v = call(auth, "GET", "/v1/pass/shared-items", None).await?;
    v.get("items")
        .or_else(|| v.get("shares"))
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .map(|i| {
            Ok(SharedItem {
                share_id: s(i, "share_id"),
                vault_id: id(&s(i, "vault_id"))?,
                item_id: id(&s(i, "item_id"))?,
                role: role_of(i)?,
                from_email: s(i, "from_id"),
            })
        })
        .collect()
}

/// Recipient: opens one shared item with the item key sealed for them. Opens only that item.
/// `GET /v1/pass/shared-items/{share_id}` -> `{vault_id, item_id, from_id, wrapped_key, ciphertext}`.
pub async fn open_shared_item<D: HttpDriver>(auth: &AuthSession<D>, share_id: &str) -> Result<(Uuid, Item), PassError> {
    let v = call(auth, "GET", &format!("/v1/pass/shared-items/{}", id(share_id)?), None).await?;
    let (vault_id, item_id) = (id(&s(&v, "vault_id"))?, id(&s(&v, "item_id"))?);
    let pk = public_key(auth, &s(&v, "from_id")).await?;
    let ik = ItemKey::from_bytes(open_from(auth, &pk, &item_id, &s(&v, "wrapped_key"))?);
    let json = open_raw_with_aad(
        &FileKey::from_bytes(*ik.as_bytes()),
        &unb64(&s(&v, "ciphertext"))?,
        &item_aad_v2(&vault_id, &item_id),
    )
    .map_err(|_| PassError::Decrypt)?;
    Ok((item_id, serde_json::from_slice(&json).map_err(pass_err)?))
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
        async fn request(&self, _m: &str, _p: &str, b: Option<String>) -> Result<(u16, String), TransportError> {
            let base = serde_json::from_str::<Value>(&b.unwrap()).unwrap()["base_revision"].as_u64().unwrap();
            self.puts.borrow_mut().push(base);
            if base != self.current || self.always_conflict {
                let body = format!(r#"{{"current_revision":{},"error":"revision_conflict","message":"the revision is out of date"}}"#, self.current);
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
        let c = Copy { current: 2, puts: Rc::default(), always_conflict: false };
        run(&c).unwrap();
        assert_eq!(*c.puts.borrow(), vec![0, 2]);
    }

    #[test]
    fn owner_push_on_a_fresh_copy_is_one_request() {
        let c = Copy { current: 0, puts: Rc::default(), always_conflict: false };
        run(&c).unwrap();
        assert_eq!(*c.puts.borrow(), vec![0]);
    }

    #[test]
    fn a_second_conflict_is_surfaced_not_looped() {
        let c = Copy { current: 5, puts: Rc::default(), always_conflict: true };
        assert!(matches!(run(&c), Err(PassError::Transport(TransportError::Http { status: 409, .. }))));
        assert_eq!(c.puts.borrow().len(), 2);
    }
}
