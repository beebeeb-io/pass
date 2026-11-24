//! Vault and item sharing. Mirrors wasm `share.rs`; JSON out.

use beebeeb_pass::api::Role;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::peers::PeerStore;
use beebeeb_pass::share;
use std::sync::Mutex;

use crate::session::{json, uuid, PassSession};
use crate::{block_on, PassFfiError};

type R<T> = Result<T, PassFfiError>;

// The pin store of this process (crypto-review H1.4/H1.5), persisted by the host as the sealed `peers` blob
// (`peers_load` after unlock, `peers_blob` whenever `peers_dirty()`). A call works on a copy and writes it back.
// Errors that need the user (`compare_required`, `peer_key_changed`, `invite_not_accepted`) reach the host as a failed
// call whose message is `bad format: <code>:<json>`.
static PEERS: Mutex<Option<PeerStore>> = Mutex::new(None);

pub(crate) fn peers_copy() -> PeerStore {
    let mut p = PEERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    p.set_now(now);
    p
}

/// Drops the pin store of this process (lock, sign-out).
pub(crate) fn peers_reset() {
    *PEERS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub(crate) fn peers_put(p: PeerStore) {
    *PEERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}

fn role(s: &str) -> R<Role> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|_| PassFfiError::msg("role must be owner, manager, editor or viewer"))
}

#[uniffi::export]
impl PassSession {
    /// JSON `[{user_id, email, role}]`.
    pub fn members(&self, vault_id: String) -> R<String> {
        json(&block_on(share::members(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
        ))?)
    }

    pub fn invite(&self, vault_id: String, email: String, role_name: String) -> R<()> {
        Ok(block_on(share::invite(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
            &email,
            role(&role_name)?,
        ))?)
    }

    /// JSON `[{id, vault_id, vault_name, role, inviter_email, status}]`.
    pub fn invites(&self) -> R<String> {
        json(&block_on(share::invites(&self.ga()?.auth, &peers_copy()))?)
    }

    pub fn vault_invites(&self, vault_id: String) -> R<String> {
        json(&block_on(share::vault_invites(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
        ))?)
    }

    pub fn accept_invite(&self, id: String) -> R<()> {
        let g = self.ga()?;
        let mut store = peers_copy();
        let r = block_on(share::accept_invite(&g.auth, &mut store, &id));
        peers_put(store);
        Ok(r?)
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
        let mut store = peers_copy();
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
        peers_put(store);
        Ok(r?)
    }

    pub fn finish_invite(&self, invite_id: String) -> R<()> {
        let mut g = self.ga()?;
        let g = &mut *g;
        let mut store = peers_copy();
        let r = block_on(share::finish_invite(
            &g.auth,
            &mut g.client,
            &mut store,
            &invite_id,
        ));
        peers_put(store);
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
        let mut store = peers_copy();
        let r = block_on(share::repin(
            &g.auth, &mut store, &email, &user_id, compared, &key_fp,
        ));
        peers_put(store);
        Ok(r?)
    }

    /// Loads the sealed `peers` blob (base64); a wrong master key or damaged blob fails.
    pub fn peers_load(&self, blob: String) -> R<()> {
        let g = self.ga()?;
        let master = g.auth.master_key().ok_or(PassFfiError::msg("locked"))?;
        peers_put(PeerStore::open(master, &blob)?);
        Ok(())
    }

    /// The pin store sealed under the master key (base64) for the `peers` blob.
    pub fn peers_blob(&self) -> R<String> {
        let g = self.ga()?;
        let master = g.auth.master_key().ok_or(PassFfiError::msg("locked"))?;
        // Seals a copy: the store stays dirty until the host confirms with `peers_saved`.
        let blob = peers_copy().seal(master)?;
        Ok(blob)
    }

    /// Call after the `peers_blob` result is stored: clears the dirty mark.
    pub fn peers_saved(&self) {
        if let Some(p) = PEERS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            p.mark_saved();
        }
    }

    pub fn peers_dirty(&self) -> bool {
        PEERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(PeerStore::is_dirty)
    }

    /// JSON `[{email, user_id, key_fp, public_key, compared, pinned_at}]`.
    pub fn peers_list(&self) -> R<String> {
        json(&peers_copy().peers())
    }

    pub fn peers_clear(&self) {
        peers_reset();
    }

    pub fn peer_mark_compared(&self, user_id: String, key_fp: String) -> R<bool> {
        let mut store = peers_copy();
        let r = store.mark_compared(&user_id, &key_fp);
        peers_put(store);
        Ok(r?)
    }

    /// JSON `[{share_id, vault_id, item_id, role, status, recipient_id, recipient_email, recipient_compared}]`.
    pub fn my_item_shares(&self) -> R<String> {
        json(&block_on(share::my_item_shares(
            &self.ga()?.auth,
            &peers_copy(),
        ))?)
    }

    pub fn revoke_item_share(&self, share_id: String) -> R<()> {
        Ok(block_on(share::revoke_item_share(
            &self.ga()?.auth,
            &share_id,
        ))?)
    }

    /// The item shares I made in a vault to one member (offer to revoke them after removing the member).
    pub fn member_item_shares(&self, vault_id: String, user_id: String) -> R<String> {
        json(&block_on(share::member_item_shares(
            &self.ga()?.auth,
            &peers_copy(),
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

    pub fn transfer_ownership(&self, vault_id: String, user_id: String) -> R<()> {
        Ok(block_on(share::transfer_ownership(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
            &user_id,
        ))?)
    }

    pub fn leave_vault(&self, vault_id: String) -> R<()> {
        Ok(block_on(share::leave_vault(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
        ))?)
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
        let mut store = peers_copy();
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
        peers_put(store);
        Ok(r?)
    }

    pub fn shared_items(&self) -> R<String> {
        json(&block_on(share::shared_items(
            &self.ga()?.auth,
            &peers_copy(),
        ))?)
    }

    /// JSON `{id, item}`.
    pub fn open_shared_item(&self, share_id: String) -> R<String> {
        let (id, item) = block_on(share::open_shared_item(
            &self.ga()?.auth,
            &peers_copy(),
            &share_id,
        ))?;
        json(&serde_json::json!({"id": id, "item": item}))
    }
}
