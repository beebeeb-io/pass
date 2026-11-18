//! Emergency access. Mirrors wasm `emergency.rs`.

use beebeeb_pass::emergency as core;

use crate::session::{PassSession, json};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// JSON `[{id, email, mine, wait_days, status, requested_at}]`.
    pub fn emergency_list(&self) -> R<String> {
        json(&block_on(core::emergency_list(&self.g().auth))?)
    }

    pub fn emergency_invite(&self, email: String, wait_days: u32) -> R<()> {
        Ok(block_on(core::emergency_invite(&self.g().auth, &email, wait_days))?)
    }

    pub fn emergency_confirm(&self, id: String) -> R<()> {
        Ok(block_on(core::emergency_confirm(&self.g().auth, &id))?)
    }

    pub fn emergency_accept(&self, id: String) -> R<()> {
        Ok(block_on(core::emergency_accept(&self.g().auth, &id))?)
    }

    pub fn emergency_request(&self, id: String) -> R<()> {
        Ok(block_on(core::emergency_request(&self.g().auth, &id))?)
    }

    pub fn emergency_decide(&self, id: String, approve: bool) -> R<()> {
        Ok(block_on(core::emergency_decide(&self.g().auth, &id, approve))?)
    }

    /// Grantee, after release: JSON `[{vault_id, name, items: [[item_id, item]]}]`, read-only.
    pub fn emergency_open(&self, id: String) -> R<String> {
        let mut g = self.g();
        let g = &mut *g;
        json(&block_on(core::emergency_open(&g.auth, &mut g.client, &id))?)
    }
}
