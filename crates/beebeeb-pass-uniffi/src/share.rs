//! Vault and item sharing. Mirrors wasm `share.rs`; JSON out.

use beebeeb_pass::api::Role;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::entry_guard::is_protected;
use beebeeb_pass::peers::PeerStore;
use beebeeb_pass::share;
use beebeeb_pass::travel::{TRAVEL_MODE, refuse_travelling};
use beebeeb_pass::{PassError, TransportError};
use std::sync::MutexGuard;
use uuid::Uuid;

use crate::session::{Inner, PassSession, json, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// Leaving something that is not there any more (404) counts as done: an earlier try worked, or the other side ended it.
fn gone(r: Result<(), PassError>) -> Result<(), PassError> {
    match r {
        Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        r => r,
    }
}

/// The server's part of leaving a vault. It answers 404 too for a vault that travel mode hides, and nothing is left then: the
/// 404 counts as done only when travel mode is known to be off. Else it fails with `travel_mode`, or with why that is not known.
fn leave(g: &Inner, vault: &Uuid) -> R<()> {
    match block_on(share::leave_vault(&g.auth, vault)) {
        Err(PassError::Transport(TransportError::Http { status: 404, .. })) => {
            block_on(refuse_travelling(&g.auth, TRAVEL_MODE)).map_err(crate::key_entry::ffi_err)
        }
        r => Ok(r?),
    }
}

// The pin store of a session (crypto-review H1.4/H1.5), persisted by the host as the sealed `peers` blob
// (`peers_load` after unlock, `peers_blob` whenever `peers_dirty()`). A call works on a copy and writes it back. Each
// session has its own: a sign-out waits for the call that still runs, and must not empty the store of the next session.
// Errors that need the user (`compare_required`, `peer_key_changed`, `invite_not_accepted`) reach the host as a failed
// call whose message is `bad format: <code>:<json>`.
impl PassSession {
    fn pins(&self) -> MutexGuard<'_, PeerStore> {
        self.peers.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn peers_copy(&self) -> PeerStore {
        let mut p = self.pins().clone();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        p.set_now(now);
        p
    }

    pub(crate) fn peers_put(&self, p: PeerStore) {
        *self.pins() = p;
    }

    /// After an import: whoever an item of `changed` (vault, item) is shared with gets the copy of now. Best effort, the
    /// import itself went through. `planned` as in `push`; the lock is taken per item, so a lock in between ends it.
    pub(crate) fn refresh_shared(&self, changed: &[(Uuid, Uuid)], planned: u64) {
        if changed.is_empty() {
            return;
        }
        let store = self.peers_copy();
        let mine = {
            let g = self.g();
            if g.is_local() || g.locks != planned {
                return;
            }
            match block_on(share::my_item_shares(&g.auth, &store)) {
                Ok(m) => m,
                Err(_) => return,
            }
        };
        let mut seen = std::collections::HashSet::new();
        for (vid, iid) in changed {
            let shared = mine
                .iter()
                .any(|o| o.vault_id == *vid && o.item_id == *iid);
            if !shared || !seen.insert((*vid, *iid)) {
                continue;
            }
            let g = self.g();
            if g.locks != planned {
                return;
            }
            if matches!(g.client.cache().get_item(vid, iid), Ok(Some(c)) if !is_protected(&c.item))
            {
                let _ = block_on(share::push_item_shares_with(
                    &g.auth, &g.client, &store, vid, iid,
                ));
            }
        }
    }
}

fn role(s: &str) -> R<Role> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|_| PassFfiError::msg("role must be owner, manager, editor or viewer"))
}

#[uniffi::export]
impl PassSession {
    /// JSON `[{user_id, email, role, joined_at}]` (`joined_at`: ISO 8601 UTC, empty when the server sent none).
    pub fn members(&self, vault_id: String) -> R<String> {
        json(&block_on(share::members(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
        ))?)
    }

    /// Refused with `key_entry_protected` (nothing sent) when the vault holds the key entry.
    pub fn invite(&self, vault_id: String, email: String, role_name: String) -> R<()> {
        let g = self.ga()?;
        block_on(share::invite_guarded(
            &g.auth,
            &g.client,
            &uuid(&vault_id)?,
            &email,
            role(&role_name)?,
        ))
        .map_err(crate::key_entry::ffi_err)
    }

    /// JSON `[{id, vault_id, vault_name, role, inviter_email, status}]`.
    pub fn invites(&self) -> R<String> {
        json(&block_on(share::invites(
            &self.ga()?.auth,
            &self.peers_copy(),
        ))?)
    }

    pub fn vault_invites(&self, vault_id: String) -> R<String> {
        json(&block_on(share::vault_invites(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
        ))?)
    }

    pub fn accept_invite(&self, id: String) -> R<()> {
        let g = self.ga()?;
        let mut store = self.peers_copy();
        let r = block_on(share::accept_invite(&g.auth, &mut store, &id));
        self.peers_put(store);
        Ok(r?)
    }

    /// Invitee declines: the invite is removed on the server and the record this client kept for it is dropped.
    pub fn decline_invite(&self, id: String) -> R<()> {
        let g = self.ga()?;
        let mut store = self.peers_copy();
        let r = block_on(share::decline_invite(&g.auth, &mut store, &id));
        self.peers_put(store);
        Ok(r?)
    }

    /// Owner/manager cancels a pending invite of the vault.
    pub fn cancel_invite(&self, vault_id: String, invite_id: String) -> R<()> {
        let g = self.ga()?;
        Ok(block_on(share::cancel_invite(
            &g.auth,
            &uuid(&vault_id)?,
            &invite_id,
        ))?)
    }

    /// `email`: the address the invite was typed for (may be empty); `compared` + `key_fp`: the user's "numbers match" for
    /// the digits of `safety(invitee_id)`.
    pub fn approve_invite(
        &self,
        vault_id: String,
        invite_id: String,
        email: String,
        compared: bool,
        key_fp: String,
    ) -> R<()> {
        let mut g = self.ga()?;
        let g = &mut *g;
        let mut store = self.peers_copy();
        let r = block_on(share::approve_invite(
            &g.auth,
            &mut g.client,
            &mut store,
            &uuid(&vault_id)?,
            &invite_id,
            &email,
            compared,
            &key_fp,
        ));
        self.peers_put(store);
        r.map_err(crate::key_entry::ffi_err)
    }

    pub fn finish_invite(&self, invite_id: String) -> R<()> {
        let mut g = self.ga()?;
        let g = &mut *g;
        let mut store = self.peers_copy();
        let r = block_on(share::finish_invite(
            &g.auth,
            &mut g.client,
            &mut store,
            &invite_id,
        ));
        self.peers_put(store);
        Ok(r?)
    }

    /// JSON `{digits, key_fp}` for a person from one key fetch (also the receiving side's number).
    pub fn safety(&self, user_id: String) -> R<String> {
        json(&block_on(share::safety(&self.ga()?.auth, &user_id))?)
    }

    /// Pins a key after a compare (after `peer_key_changed`, or for a sender known only by id: empty `email`).
    pub fn peer_repin(
        &self,
        email: String,
        user_id: String,
        compared: bool,
        key_fp: String,
    ) -> R<()> {
        let g = self.ga()?;
        let mut store = self.peers_copy();
        let r = block_on(share::repin(
            &g.auth, &mut store, &email, &user_id, compared, &key_fp,
        ));
        self.peers_put(store);
        Ok(r?)
    }

    /// Loads the sealed `peers` blob (base64); a wrong master key or damaged blob fails.
    pub fn peers_load(&self, blob: String) -> R<()> {
        let g = self.ga()?;
        let master = g.auth.master_key().ok_or(PassFfiError::msg("locked"))?;
        self.peers_put(PeerStore::open(master, &blob)?);
        Ok(())
    }

    /// The pin store sealed under the master key (base64) for the `peers` blob.
    pub fn peers_blob(&self) -> R<String> {
        let g = self.ga()?;
        let master = g.auth.master_key().ok_or(PassFfiError::msg("locked"))?;
        // Seals a copy: the store stays dirty until the host confirms with `peers_saved`.
        let blob = self.peers_copy().seal(master)?;
        Ok(blob)
    }

    /// Call after the `peers_blob` result is stored: clears the dirty mark.
    pub fn peers_saved(&self) {
        self.pins().mark_saved();
    }

    pub fn peers_dirty(&self) -> bool {
        self.pins().is_dirty()
    }

    /// JSON `[{email, user_id, key_fp, public_key, compared, pinned_at}]`.
    pub fn peers_list(&self) -> R<String> {
        json(&self.peers_copy().peers())
    }

    pub fn peers_clear(&self) {
        self.pins().clear();
    }

    pub fn peer_mark_compared(&self, user_id: String, key_fp: String) -> R<bool> {
        let mut store = self.peers_copy();
        let r = store.mark_compared(&user_id, &key_fp);
        self.peers_put(store);
        Ok(r?)
    }

    /// JSON `[{share_id, vault_id, item_id, role, status, recipient_id, recipient_email, recipient_compared}]`.
    pub fn my_item_shares(&self) -> R<String> {
        json(&block_on(share::my_item_shares(
            &self.ga()?.auth,
            &self.peers_copy(),
        ))?)
    }

    /// Every item share this account may see: its own and those a manager shared from a vault it owns (rows carry
    /// `shared_by`). Same JSON as `my_item_shares`.
    pub fn all_item_shares(&self) -> R<String> {
        json(&block_on(share::all_item_shares(
            &self.ga()?.auth,
            &self.peers_copy(),
        ))?)
    }

    pub fn revoke_item_share(&self, share_id: String) -> R<()> {
        Ok(block_on(share::revoke_item_share(
            &self.ga()?.auth,
            &share_id,
        ))?)
    }

    /// Recipient: leaves an item that was shared with me (`DELETE /v1/pass/shared-items/{id}`; the server lets sharer or
    /// recipient do it). Same call as `revoke_item_share`, under the recipient's name. Nothing is cached locally.
    /// Already gone counts as left.
    pub fn leave_item_share(&self, share_id: String) -> R<()> {
        Ok(gone(block_on(share::revoke_item_share(
            &self.ga()?.auth,
            &share_id,
        )))?)
    }

    /// The vaults shared with me (every listed vault whose role is not owner). JSON
    /// `[{vault_id, name, icon, color, role, from_id, from_email, from_compared, joined_at}]`.
    /// `joined_at`: my member row's `joined_at` (ISO 8601 UTC, empty when missing). `from_id`: the owner's user id.
    /// `from_email` / `from_compared` come from the pin store: `from_email` is empty when this client never pinned the
    /// owner. A failed members call for one vault keeps its row with empty `joined_at` / `from_*`. No shared vault
    /// gives `[]` without asking who I am. The item count is not here (the host pulls each vault).
    pub fn shared_vaults(&self) -> R<String> {
        let mut g = self.g();
        let g = &mut *g;
        let root = g.auth.pass_root()?;
        let shared: Vec<_> = block_on(g.client.list_vaults(root))?
            .into_iter()
            .filter(|v| v.role != Role::Owner)
            .collect();
        if shared.is_empty() {
            return Ok("[]".to_string());
        }
        let me = block_on(share::own_user_id(&g.auth)).unwrap_or_default();
        let store = self.peers_copy();
        let rows: Vec<serde_json::Value> = shared
            .iter()
            .map(|v| {
                let members = block_on(share::members(&g.auth, &v.id)).unwrap_or_default();
                let joined_at = members
                    .iter()
                    .find(|m| !me.is_empty() && m.user_id == me)
                    .map(|m| m.joined_at.clone())
                    .unwrap_or_default();
                let from_id = members
                    .iter()
                    .find(|m| m.role == Role::Owner)
                    .map(|m| m.user_id.clone())
                    .unwrap_or_default();
                let peer = store.by_user_id(&from_id).filter(|_| !from_id.is_empty());
                serde_json::json!({
                    "vault_id": v.id,
                    "name": v.name,
                    "icon": v.icon,
                    "color": v.color,
                    "role": v.role,
                    "from_id": from_id,
                    "from_email": members
                        .iter()
                        .find(|m| m.role == Role::Owner && !m.email.is_empty())
                        .map(|m| m.email.clone())
                        .or_else(|| peer.map(|p| p.email.clone()))
                        .unwrap_or_default(),
                    "from_compared": peer.is_some_and(|p| p.compared),
                    "joined_at": joined_at,
                })
            })
            .collect();
        json(&rows)
    }

    /// Leaves a vault shared with me (`POST /v1/pass/vaults/{id}/leave`; the owner is refused), then drops that vault's
    /// cached items so they are gone from this device. The vault key stays in memory until lock (a `SyncClient`
    /// change, not done here); a refused leave keeps the cache.
    pub fn leave_shared_vault(&self, vault_id: String) -> R<()> {
        let vid = uuid(&vault_id)?;
        let mut g = self.g();
        let g = &mut *g;
        leave(g, &vid)?;
        // Forget the key and cached items at once; a later join starts from revision 0.
        g.client.drop_vault(&vid)?;
        g.client.cache_mut().set_vault_revision(&vid, 0)?;
        Ok(())
    }

    /// The item shares I made in a vault to one member (offer to revoke them after removing the member).
    pub fn member_item_shares(&self, vault_id: String, user_id: String) -> R<String> {
        json(&block_on(share::member_item_shares(
            &self.ga()?.auth,
            &self.peers_copy(),
            &uuid(&vault_id)?,
            &user_id,
        ))?)
    }

    /// Safety number, the same on both sides.
    pub fn fingerprint(&self, user_id: String) -> R<String> {
        Ok(block_on(share::fingerprint(&self.ga()?.auth, &user_id))?)
    }

    pub fn set_role(&self, vault_id: String, user_id: String, role_name: String) -> R<()> {
        Ok(block_on(share::set_role(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
            &user_id,
            role(&role_name)?,
        ))?)
    }

    pub fn remove_member(&self, vault_id: String, user_id: String) -> R<()> {
        Ok(block_on(share::remove_member(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
            &user_id,
        ))?)
    }

    /// The vault with the Beebeeb Pass entry is refused (`key_entry_protected`).
    pub fn transfer_ownership(&self, vault_id: String, user_id: String) -> R<()> {
        let g = self.ga()?;
        block_on(share::transfer_guarded(
            &g.auth,
            &g.client,
            &uuid(&vault_id)?,
            &user_id,
        ))
        .map_err(crate::key_entry::ffi_err)
    }

    pub fn leave_vault(&self, vault_id: String) -> R<()> {
        let vid = uuid(&vault_id)?;
        let mut g = self.ga()?;
        let g = &mut *g;
        leave(g, &vid)?;
        g.client.drop_vault(&vid)?;
        Ok(())
    }

    pub fn share_item(
        &self,
        vault_id: String,
        item_id: String,
        email: String,
        role_name: String,
        compared: bool,
        key_fp: String,
    ) -> R<()> {
        let (vid, iid) = (uuid(&vault_id)?, uuid(&item_id)?);
        let role = role(&role_name)?;
        let mut g = self.ga()?;
        let g = &mut *g;
        // Same as wasm: re-pull the vault from revision 0. Always, not only when the key is unknown: an edit saved
        // through `save_item` (no cache write) or an item opened without a pull leaves the cache empty or stale,
        // and the share would fail with "item not cached" or seal an old copy.
        g.client.cache_mut().set_vault_revision(&vid, 0)?;
        block_on(g.client.pull(&vid))?;
        let mut store = self.peers_copy();
        let r = block_on(share::share_item(
            &g.auth,
            &mut g.client,
            &mut store,
            &vid,
            &iid,
            &email,
            role,
            compared,
            &key_fp,
        ));
        self.peers_put(store);
        r.map_err(crate::key_entry::ffi_err)
    }

    /// After the owner saved an item: refreshes the copy of every share of it. Returns how many. An item that is not shared
    /// costs one request. A copy with another item key goes with the item's key of now when that person was compared on this
    /// device and still has the same key. Else it is not sent (`share_key_changed`), and the recipient keeps the one they have.
    pub fn push_item_shares(&self, vault_id: String, item_id: String) -> R<u64> {
        let (vid, iid) = (uuid(&vault_id)?, uuid(&item_id)?);
        let mut g = self.ga()?;
        let g = &mut *g;
        let mut mine = block_on(share::my_item_shares(&g.auth, &self.peers_copy()))?;
        mine.retain(|o| o.vault_id == vid && o.item_id == iid);
        if mine.is_empty() {
            return Ok(0);
        }
        // As `share_item`: the whole vault, so the saved item and its key are the server's.
        g.client.cache_mut().set_vault_revision(&vid, 0)?;
        block_on(g.client.pull(&vid))?;
        // The Beebeeb Pass entry never leaves through a share, not even one an old client made.
        if let Some(c) = g.client.cache().get_item(&vid, &iid)?
            && is_protected(&c.item)
        {
            return Ok(0);
        }
        let store = self.peers_copy();
        let n = block_on(share::push_item_shares_with(
            &g.auth, &g.client, &store, &vid, &iid,
        ))?;
        Ok(n as u64)
    }

    pub fn shared_items(&self) -> R<String> {
        json(&block_on(share::shared_items(
            &self.ga()?.auth,
            &self.peers_copy(),
        ))?)
    }

    /// JSON `{id, item}`.
    pub fn open_shared_item(&self, share_id: String) -> R<String> {
        let (id, item) = block_on(share::open_shared_item(
            &self.ga()?.auth,
            &self.peers_copy(),
            &share_id,
        ))?;
        json(&serde_json::json!({"id": id, "item": item}))
    }
}
