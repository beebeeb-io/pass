//! Vault and item sharing (tasks 41, 78): thin wrappers over `beebeeb_pass::share`.

use beebeeb_pass::api::Role;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::entry_guard::is_protected;
use beebeeb_pass::peers::{self, PeerStore};
use beebeeb_pass::share;
use beebeeb_pass::travel::{TRAVEL_MODE, refuse_travelling};
use beebeeb_pass::{PassError, TransportError};
use wasm_bindgen::prelude::*;

use crate::entry::item_json;
use crate::session::{err, now_ms, pe, to_js, uuid, PassSession};

// The pin store of a session (crypto-review H1.4/H1.5). The host persists it as the KV blob `peers`: `peersLoad` after
// unlock, `peersBlob` whenever `peersDirty()` is true. An async call works on a copy and writes it back, so calls that
// overlap in flight can lose a pin (the next seal then asks for a compare again). Each session has its own: one that is
// signed out late, after its last answer, must not empty the store of the session that came after it.
impl PassSession {
    pub(crate) fn peers_copy(&self) -> PeerStore {
        let mut p = self.peers.borrow().clone();
        p.set_now(now_ms());
        p
    }

    pub(crate) fn peers_put(&self, p: PeerStore) {
        *self.peers.borrow_mut() = p;
    }
}

/// `pe`, but `compare_required`, `peer_key_changed` and `invite_not_accepted` reach the UI as `<code>:<json>` (the
/// message starts with the code; the JSON carries `digits`/`key_fp`, or `old_digits`/`new_digits`/`new_key_fp`).
pub(crate) fn pp(e: PassError) -> JsError {
    match peers::code_of(&e) {
        Some((c, j)) => JsError::new(&format!("{c}:{j}")),
        None => pe(e),
    }
}

fn role(s: &str) -> Result<Role, JsError> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|_| err("role must be owner, manager, editor or viewer"))
}

#[wasm_bindgen]
impl PassSession {
    /// `[{user_id, email, role}]` (the server is blind to addresses: `email` may be empty).
    #[wasm_bindgen(js_name = members)]
    pub async fn members(&self, vault_id: &str) -> Result<JsValue, JsError> {
        to_js(
            &share::members(&self.auth, &uuid(vault_id)?)
                .await
                .map_err(pe)?,
        )
    }

    #[wasm_bindgen(js_name = invite)]
    pub async fn invite(
        &self,
        vault_id: &str,
        email: &str,
        role_name: &str,
    ) -> Result<(), JsError> {
        share::invite_guarded(
            &self.auth,
            &self.client,
            &uuid(vault_id)?,
            email,
            role(role_name)?,
        )
        .await
        .map_err(pe)
    }

    /// `[{id, vault_id, vault_name, role, inviter_email, status: pending|accepted|ready, inviter_id, invitee_id,
    /// accepted_here, inviter_compared}]`.
    #[wasm_bindgen(js_name = invites)]
    pub async fn invites(&self) -> Result<JsValue, JsError> {
        to_js(
            &share::invites(&self.auth, &self.peers_copy())
                .await
                .map_err(pe)?,
        )
    }

    /// The open invites of one vault (owner / manager view): same shape as `invites`, no addresses.
    #[wasm_bindgen(js_name = vaultInvites)]
    pub async fn vault_invites(&self, vault_id: &str) -> Result<JsValue, JsError> {
        to_js(
            &share::vault_invites(&self.auth, &uuid(vault_id)?)
                .await
                .map_err(pe)?,
        )
    }

    /// Invitee accepts: pins the inviter's key (compared = false) and records the invite; only such an invite can be finished.
    #[wasm_bindgen(js_name = acceptInvite)]
    pub async fn accept_invite(&self, id: &str) -> Result<(), JsError> {
        let mut store = self.peers_copy();
        let r = share::accept_invite(&self.auth, &mut store, id)
            .await
            .map_err(pp);
        self.peers_put(store);
        r
    }

    /// Invitee declines an invite (the invite is removed on the server).
    #[wasm_bindgen(js_name = declineInvite)]
    pub async fn decline_invite(&self, id: &str) -> Result<(), JsError> {
        let mut store = self.peers_copy();
        let r = share::decline_invite(&self.auth, &mut store, id)
            .await
            .map_err(pe);
        self.peers_put(store);
        r
    }

    /// Owner/manager cancels a pending invite of the vault.
    #[wasm_bindgen(js_name = cancelInvite)]
    pub async fn cancel_invite(&self, vault_id: &str, invite_id: &str) -> Result<(), JsError> {
        let vid = uuid(vault_id)?;
        share::cancel_invite(&self.auth, &vid, invite_id)
            .await
            .map_err(pe)
    }

    /// This account's own user id (for the "You" row of a member list).
    #[wasm_bindgen(js_name = ownUserId)]
    pub async fn own_user_id(&self) -> Result<String, JsError> {
        share::own_user_id(&self.auth).await.map_err(pe)
    }

    /// The user id behind an address this page already knows (a pinned peer), else null: the server offers no address
    /// lookup, so an unknown address is only found out when sharing (`unknown_recipient:{}`).
    #[wasm_bindgen(js_name = lookupEmail)]
    pub fn lookup_email(&self, email: &str) -> Option<String> {
        share::lookup_pinned(&self.peers.borrow(), email)
    }

    /// Owner: seals the vault key to the invitee. `email` is the address the invite was typed for (may be empty);
    /// `compared` is the user's "the numbers match" for the digits of `key_fp` (from `safety(inviteeId)`). First contact
    /// without it throws `compare_required:{digits,key_fp}`; a different key or id throws `peer_key_changed:{...}`.
    #[wasm_bindgen(js_name = approveInvite)]
    pub async fn approve_invite(
        &mut self,
        vault_id: &str,
        invite_id: &str,
        email: &str,
        compared: bool,
        key_fp: &str,
    ) -> Result<(), JsError> {
        let mut store = self.peers_copy();
        let r = share::approve_invite(
            &self.auth,
            &mut self.client,
            &mut store,
            &uuid(vault_id)?,
            invite_id,
            email,
            compared,
            key_fp,
        )
        .await
        .map_err(pp);
        self.peers_put(store);
        r
    }

    /// Invitee, once the invite reads `ready`: opens the vault key and stores it under this account. Throws
    /// `invite_not_accepted:{}` for an invite this client did not accept, `peer_key_changed:{...}` for a changed inviter key.
    #[wasm_bindgen(js_name = finishInvite)]
    pub async fn finish_invite(&mut self, invite_id: &str) -> Result<(), JsError> {
        let mut store = self.peers_copy();
        let r = share::finish_invite(&self.auth, &mut self.client, &mut store, invite_id)
            .await
            .map_err(pp);
        self.peers_put(store);
        r
    }

    /// Safety number (12 groups of 5 digits), the same on both sides.
    #[wasm_bindgen(js_name = fingerprint)]
    pub async fn fingerprint(&self, user_id: &str) -> Result<String, JsError> {
        share::fingerprint(&self.auth, user_id).await.map_err(pe)
    }

    /// `{digits, key_fp}` for a person, from one key fetch: the number to compare (works for the receiving side too) and
    /// the fingerprint of the key it covers, which the seal calls take back.
    #[wasm_bindgen(js_name = safety)]
    pub async fn safety(&self, user_id: &str) -> Result<JsValue, JsError> {
        to_js(&share::safety(&self.auth, user_id).await.map_err(pe)?)
    }

    /// After `peer_key_changed` (or for a sender known only by id, `email` empty): pins the key of `key_fp` once the user
    /// compared its number (`compared` must be true, else `compare_required`). Seals nothing.
    #[wasm_bindgen(js_name = peerRepin)]
    pub async fn peer_repin(
        &self,
        email: &str,
        user_id: &str,
        compared: bool,
        key_fp: &str,
    ) -> Result<(), JsError> {
        let mut store = self.peers_copy();
        let r = share::repin(&self.auth, &mut store, email, user_id, compared, key_fp)
            .await
            .map_err(pp);
        self.peers_put(store);
        r
    }

    /// Loads the sealed KV `peers` blob (base64) into this session; a wrong master key or a damaged blob throws.
    #[wasm_bindgen(js_name = peersLoad)]
    pub fn peers_load(&self, blob: &str) -> Result<(), JsError> {
        let master = self
            .auth
            .master_key()
            .ok_or_else(|| pe(PassError::Locked))?;
        self.peers_put(PeerStore::open(master, blob).map_err(pe)?);
        Ok(())
    }

    /// The pin store sealed under the master key, base64, for the KV `peers` blob.
    #[wasm_bindgen(js_name = peersBlob)]
    pub fn peers_blob(&self) -> Result<String, JsError> {
        let master = self
            .auth
            .master_key()
            .ok_or_else(|| pe(PassError::Locked))?;
        // Seals a copy: the store stays dirty until the host confirms with `peersSaved`.
        self.peers.borrow().clone().seal(master).map_err(pe)
    }

    /// Call after the `peersBlob` result is stored: clears the dirty mark.
    #[wasm_bindgen(js_name = peersSaved)]
    pub fn peers_saved(&self) {
        self.peers.borrow_mut().mark_saved();
    }

    /// True when the pin store changed since `peersLoad` / the last `peersSaved`: persist it.
    #[wasm_bindgen(js_name = peersDirty)]
    pub fn peers_dirty(&self) -> bool {
        self.peers.borrow().is_dirty()
    }

    /// Drops the pin store of this session (sign-out, lock).
    #[wasm_bindgen(js_name = peersClear)]
    pub fn peers_clear(&self) {
        self.peers.borrow_mut().clear();
    }

    /// `[{email, user_id, key_fp, public_key, compared, pinned_at}]`.
    #[wasm_bindgen(js_name = peersList)]
    pub fn peers_list(&self) -> Result<JsValue, JsError> {
        to_js(&self.peers.borrow().peers())
    }

    /// Marks the pinned peer with this id and fingerprint as compared; false when no such pin exists.
    #[wasm_bindgen(js_name = peerMarkCompared)]
    pub fn peer_mark_compared(&self, user_id: &str, key_fp: &str) -> Result<bool, JsError> {
        self.peers
            .borrow_mut()
            .mark_compared(user_id, key_fp)
            .map_err(pe)
    }

    #[wasm_bindgen(js_name = setRole)]
    pub async fn set_role(
        &self,
        vault_id: &str,
        user_id: &str,
        role_name: &str,
    ) -> Result<(), JsError> {
        share::set_role(&self.auth, &uuid(vault_id)?, user_id, role(role_name)?)
            .await
            .map_err(pe)
    }

    /// Removes the member and returns the item shares I made to them in this vault (`[{share_id, item_id, ...}]`, see
    /// `myItemShares`) so the UI can offer to revoke them. Nothing is revoked here.
    #[wasm_bindgen(js_name = removeMember)]
    pub async fn remove_member(&self, vault_id: &str, user_id: &str) -> Result<JsValue, JsError> {
        let vid = uuid(vault_id)?;
        let shares = share::member_item_shares(&self.auth, &self.peers_copy(), &vid, user_id)
            .await
            .unwrap_or_default();
        share::remove_member(&self.auth, &vid, user_id)
            .await
            .map_err(pe)?;
        to_js(&shares)
    }

    /// The vault with the Beebeeb Pass entry is refused (`key_entry_protected`).
    #[wasm_bindgen(js_name = transferOwnership)]
    pub async fn transfer_ownership(&self, vault_id: &str, user_id: &str) -> Result<(), JsError> {
        share::transfer_guarded(&self.auth, &self.client, &uuid(vault_id)?, user_id)
            .await
            .map_err(pe)
    }

    #[wasm_bindgen(js_name = leaveVault)]
    pub async fn leave_vault(&mut self, vault_id: &str) -> Result<(), JsError> {
        let vid = uuid(vault_id)?;
        match share::leave_vault(&self.auth, &vid).await {
            Ok(()) => {}
            // 404: no member any more (an earlier try worked, or the owner took this person out), or travel mode hides the vault and
            // nothing is left then. So it counts as left only when travel mode is known to be off.
            Err(PassError::Transport(TransportError::Http { status: 404, .. })) => {
                refuse_travelling(&self.auth, TRAVEL_MODE)
                    .await
                    .map_err(pe)?;
            }
            Err(e) => return Err(pe(e)),
        }
        self.entries.get_mut().retain(|(v, _), _| *v != vid);
        self.client.drop_vault(&vid).map_err(pe)
    }

    #[wasm_bindgen(js_name = shareItem)]
    pub async fn share_item(
        &mut self,
        vault_id: &str,
        item_id: &str,
        email: &str,
        role_name: &str,
        compared: bool,
        key_fp: &str,
    ) -> Result<(), JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        // The item list is a stateless fetch (it learns no item keys and fills no cache), so the key is
        // usually unknown here. Re-pull the vault from revision 0 through the stateful client to learn it.
        if self.client.item_key(&vid, &iid).is_none() {
            self.client
                .cache_mut()
                .set_vault_revision(&vid, 0)
                .map_err(pe)?;
            self.client.pull(&vid).await.map_err(pe)?;
        }
        let mut store = self.peers_copy();
        let r = share::share_item(
            &self.auth,
            &mut self.client,
            &mut store,
            &vid,
            &iid,
            email,
            role(role_name)?,
            compared,
            key_fp,
        )
        .await
        .map_err(pp);
        self.peers_put(store);
        r
    }

    /// Every item share this account may see: its own and those a manager shared from a vault it owns (rows carry
    /// `shared_by`): `[{share_id, vault_id, item_id, role, status: pending|active, recipient_id, recipient_email,
    /// recipient_compared, shared_by?}]` (the address comes from the pin store).
    #[wasm_bindgen(js_name = myItemShares)]
    pub async fn my_item_shares(&self) -> Result<JsValue, JsError> {
        to_js(
            &share::all_item_shares(&self.auth, &self.peers_copy())
                .await
                .map_err(pe)?,
        )
    }

    /// Revokes one item share I made.
    #[wasm_bindgen(js_name = revokeItemShare)]
    pub async fn revoke_item_share(&self, share_id: &str) -> Result<(), JsError> {
        share::revoke_item_share(&self.auth, share_id)
            .await
            .map_err(pe)
    }

    /// The item shares I made in a vault to one member (the list `removeMember` returns), without removing anyone.
    #[wasm_bindgen(js_name = memberItemShares)]
    pub async fn member_item_shares(
        &self,
        vault_id: &str,
        user_id: &str,
    ) -> Result<JsValue, JsError> {
        to_js(
            &share::member_item_shares(&self.auth, &self.peers_copy(), &uuid(vault_id)?, user_id)
                .await
                .map_err(pe)?,
        )
    }

    /// After the owner saved an item: refreshes the copy of every share of it. Returns the count refreshed.
    #[wasm_bindgen(js_name = pushItemShares)]
    pub async fn push_item_shares(
        &mut self,
        vault_id: &str,
        item_id: &str,
    ) -> Result<f64, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        // The key and the saved body are in the cache after a save; pull only when either is missing.
        let known = self.client.item_key(&vid, &iid).is_some()
            && self.client.cache().get_item(&vid, &iid).map_err(pe)?.is_some();
        if !known {
            self.client
                .cache_mut()
                .set_vault_revision(&vid, 0)
                .map_err(pe)?;
            self.client.pull(&vid).await.map_err(pe)?;
        }
        // The Beebeeb Pass entry never leaves through a share, not even one an old client made.
        if let Some(c) = self.client.cache().get_item(&vid, &iid).map_err(pe)?
            && is_protected(&c.item)
        {
            return Ok(0.0);
        }
        let n = share::push_item_shares_with(
            &self.auth,
            &self.client,
            &self.peers_copy(),
            &vid,
            &iid,
        )
        .await
        .map_err(pe)?;
        Ok(n as f64)
    }

    /// `[{share_id, vault_id, item_id, role, from_email, from_id, from_compared, created_at}]`.
    #[wasm_bindgen(js_name = sharedItems)]
    pub async fn shared_items(&self) -> Result<JsValue, JsError> {
        to_js(
            &share::shared_items(&self.auth, &self.peers_copy())
                .await
                .map_err(pe)?,
        )
    }

    /// Opens one item shared with this account: `{id, item}`.
    #[wasm_bindgen(js_name = openSharedItem)]
    pub async fn open_shared_item(&self, share_id: &str) -> Result<JsValue, JsError> {
        let (id, item) = share::open_shared_item(&self.auth, &self.peers_copy(), share_id)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({"id": id, "item": item_json(&item)?}))
    }
}
