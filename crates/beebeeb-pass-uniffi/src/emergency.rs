//! Emergency access. Mirrors wasm `emergency.rs`.

use beebeeb_pass::{emergency as core, emergency_codes as codes};

use crate::session::{PassSession, json};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// JSON `[{id, email, mine, wait_days, status, requested_at, codes?, travel?}]`. `codes`: whether an own confirmed
    /// contact may use the one-time codes; left out when it is not known, with `travel: true` when that is because of
    /// travel mode.
    pub fn emergency_list(&self) -> R<String> {
        let g = self.ga()?;
        json(&block_on(codes::list_with_codes(&g.auth, &g.client))?)
    }

    pub fn emergency_invite(&self, email: String, wait_days: u32) -> R<()> {
        Ok(block_on(core::emergency_invite(
            &self.ga()?.auth,
            &email,
            wait_days,
        ))?)
    }

    /// JSON `{digits, key_fp}` for grant `id` (either party; the same digits on both sides).
    pub fn emergency_safety(&self, id: String) -> R<String> {
        json(&block_on(core::emergency_safety_number(
            &self.ga()?.auth,
            &id,
        ))?)
    }

    /// Grantor: seals `pass_root` to the grantee through core with `Compared(key_fp)`; first contact needs `compared`.
    /// First it locks the own Beebeeb Pass entries; `key_entry_open` or the error itself when one is left. Answers whether
    /// one-time codes are included.
    pub fn emergency_confirm(&self, id: String, compared: bool, key_fp: String) -> R<bool> {
        let mut g = self.ga()?;
        let g = &mut *g;
        let mut store = self.peers_copy();
        let r = block_on(codes::confirm_with_codes(
            &g.auth,
            &mut g.client,
            &mut store,
            &id,
            compared,
            &key_fp,
        ));
        self.peers_put(store);
        Ok(r?)
    }

    /// Grantor: includes the one-time codes for confirmed contact `id`, or leaves them out again.
    pub fn emergency_codes(&self, id: String, allow: bool) -> R<()> {
        let g = self.ga()?;
        Ok(block_on(codes::set_codes(&g.auth, &g.client, &id, allow))?)
    }

    pub fn emergency_accept(&self, id: String) -> R<()> {
        let g = self.ga()?;
        let mut store = self.peers_copy();
        let r = block_on(core::emergency_accept(&g.auth, &mut store, &id));
        self.peers_put(store);
        Ok(r?)
    }

    pub fn emergency_request(&self, id: String) -> R<()> {
        Ok(block_on(core::emergency_request(&self.ga()?.auth, &id))?)
    }

    pub fn emergency_decide(&self, id: String, approve: bool) -> R<()> {
        Ok(block_on(core::emergency_decide(
            &self.ga()?.auth,
            &id,
            approve,
        ))?)
    }

    /// Either side: ends the grant (remove a contact, decline, stop being one). Already gone counts as done.
    pub fn emergency_remove(&self, id: String) -> R<()> {
        Ok(block_on(core::emergency_remove(&self.ga()?.auth, &id))?)
    }

    /// Grantee, after release: JSON `[{vault_id, name, items: [[item_id, item]], held: [item_id], account: [item_id]}]`,
    /// read-only and without the Beebeeb Pass entry. `held`: a one-time code is taken out. `account`: a login for Beebeeb
    /// itself, without its password and codes.
    pub fn emergency_open(&self, id: String) -> R<String> {
        let mut g = self.ga()?;
        let g = &mut *g;
        json(&block_on(core::emergency_open(
            &g.auth,
            &mut g.client,
            &self.peers_copy(),
            &id,
        ))?)
    }
}
