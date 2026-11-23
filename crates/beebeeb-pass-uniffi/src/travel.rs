//! Travel mode. Mirrors wasm `travel.rs`.

use beebeeb_pass::travel as core;

use crate::session::{PassSession, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    pub fn travel_state(&self) -> R<bool> {
        Ok(block_on(core::travel_state(&self.ga()?.auth))?)
    }

    /// Turning it off needs `confirm_token` from `step_up`.
    pub fn travel_set(&self, on: bool, confirm_token: Option<String>) -> R<()> {
        Ok(block_on(core::travel_set(
            &self.ga()?.auth,
            on,
            confirm_token.as_deref(),
        ))?)
    }

    pub fn vault_travel_safe(&self, vault_id: String, safe: bool) -> R<()> {
        Ok(block_on(core::vault_travel_safe(
            &self.ga()?.auth,
            &uuid(&vault_id)?,
            safe,
        ))?)
    }
}
