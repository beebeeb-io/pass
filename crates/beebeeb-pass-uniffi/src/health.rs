//! Password health. Mirrors wasm `health.rs`.

use beebeeb_pass::health as core;

use crate::session::{PassSession, json, uuid};
use crate::{PassFfiError, block_on, now_ms};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// Syncs the vaults, then JSON `{weak, reused, http, missing_2fa, old, breached}`.
    pub fn health_report(&self, vault_ids: Vec<String>) -> R<String> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        if self.g().is_local() {
            // Offline vault: no network, no breach check (`breached` stays empty).
            let mut g = self.g();
            let g = &mut *g;
            if g.local.is_none() {
                return Err(beebeeb_pass::PassError::Locked.into());
            }
            for id in &ids {
                block_on(g.client.pull(id))?;
            }
            return json(&core::local_report_from_cache(
                g.client.cache(),
                &ids,
                now_ms(),
            )?);
        }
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
