//! Emergency access. Mirrors wasm `emergency.rs`.

use beebeeb_pass::emergency as core;

use crate::session::{PassSession, json};
use crate::share::{peers_copy, peers_put};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// JSON `[{id, email, mine, wait_days, status, requested_at}]`.
    pub fn emergency_list(&self) -> R<String> {
        json(&block_on(core::emergency_list(&self.ga()?.auth))?)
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
    pub fn emergency_confirm(&self, id: String, compared: bool, key_fp: String) -> R<()> {
        let g = self.ga()?;
        let mut store = peers_copy();
        let r = block_on(core::emergency_confirm(
            &g.auth, &mut store, &id, compared, &key_fp,
        ));
        peers_put(store);
        Ok(r?)
    }

    pub fn emergency_accept(&self, id: String) -> R<()> {
        let g = self.ga()?;
        let mut store = peers_copy();
        let r = block_on(core::emergency_accept(&g.auth, &mut store, &id));
        peers_put(store);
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

    /// Grantee, after release: JSON `[{vault_id, name, items: [[item_id, item]]}]`, read-only.
    pub fn emergency_open(&self, id: String) -> R<String> {
        let mut g = self.ga()?;
        let g = &mut *g;
        json(&block_on(core::emergency_open(
            &g.auth,
            &mut g.client,
            &peers_copy(),
            &id,
        ))?)
    }
}
