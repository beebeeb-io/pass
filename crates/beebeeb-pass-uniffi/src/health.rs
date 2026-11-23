//! Password health. Mirrors wasm `health.rs`.

use beebeeb_pass::health as core;

use crate::session::{json, uuid, PassSession};
use crate::{block_on, now_ms, PassFfiError};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// Syncs the vaults, then JSON `{weak, reused, http, missing_2fa, old, breached}`.
    pub fn health_report(&self, vault_ids: Vec<String>) -> R<String> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        let mut g = self.ga()?;
        let g = &mut *g;
        for id in &ids {
            block_on(g.client.pull(id))?;
        }
        json(&block_on(core::health_report(
            &g.auth,
            &mut g.client,
            &ids,
            now_ms(),
        ))?)
    }

    /// How many times the password appears in known breaches (0 = none).
    pub fn breach_check(&self, password: String) -> R<u32> {
        Ok(block_on(core::breach_check(&self.ga()?.auth, &password))?)
    }
}

/// JSON `{score, bits}`, score 0..=4.
#[uniffi::export]
pub fn strength(password: String) -> R<String> {
    json(&core::strength(&password))
}
