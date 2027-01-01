//! Travel mode. Mirrors wasm `travel.rs`.

use beebeeb_pass::PassError;
use beebeeb_pass::travel as core;

use crate::session::{PassSession, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// Asks without the session's lock, so a lock and the next unlock never wait for the answer. A lock that comes
    /// meanwhile ends it ("locked"): the answer can be of another account by then.
    pub fn travel_state(&self) -> R<bool> {
        let (driver, locks) = {
            let g = self.ga()?;
            (g.driver.until(g.over.clone()), g.locks)
        };
        let on = block_on(core::travel_state_with(&driver))?;
        if self.g().locks != locks {
            return Err(PassError::Locked.into());
        }
        Ok(on)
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
