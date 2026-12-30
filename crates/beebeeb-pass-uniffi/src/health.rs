//! Password health. Mirrors wasm `health.rs`.

use beebeeb_pass::health as core;

use crate::session::{PassSession, item_from, json, uuid};
use crate::{PassFfiError, block_on, now_ms};

type R<T> = Result<T, PassFfiError>;

/// One item as the host holds it (its JSON).
#[derive(uniffi::Record)]
pub struct HealthItem {
    pub vault_id: String,
    pub item_id: String,
    pub item: String,
}

/// The report JSON and what was looked up, to hand back with the next call. `known` is `None` for the offline vault.
#[derive(uniffi::Record)]
pub struct HealthDone {
    pub report: String,
    pub known: Option<String>,
}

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
        // Hold the session lock only to sync and read the cache; the classification and the (network, paced)
        // breach lookups run after it is released, so other calls (item open, load items) are never blocked.
        let (driver, items, epoch) = {
            let mut g = self.ga()?;
            let g = &mut *g;
            for id in &ids {
                block_on(g.client.pull(id))?;
            }
            (
                g.auth.driver().clone(),
                core::collect_items(g.client.cache(), &ids)?,
                core::lock_epoch(),
            )
        };
        // A lock or sign-out while the lookups run stops the report: no result, and `items` is dropped here.
        // Up to six lookups in flight; prefixes answered earlier this app session come from the cache.
        let report = core::health_report_for_items_parallel(
            &driver,
            &items,
            now_ms(),
            epoch,
            core::LOOKUPS_IN_FLIGHT,
        );
        drop(items);
        match report {
            Some(r) => json(&r),
            None => Err(beebeeb_pass::PassError::Locked.into()),
        }
    }

    /// As [`Self::health_report`], told what was looked up before: `known` is the JSON of the last [`HealthDone`]'s
    /// `known` (a `known` that is no JSON counts as empty). Answers less than 7 days old for an unchanged item are
    /// not looked up again. Returns the report and the next `known`; the offline vault keeps no `known`.
    pub fn health_report_known(&self, vault_ids: Vec<String>, known: Option<String>) -> R<HealthDone> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        if self.g().is_local() {
            let mut g = self.g();
            let g = &mut *g;
            if g.local.is_none() {
                return Err(beebeeb_pass::PassError::Locked.into());
            }
            for id in &ids {
                block_on(g.client.pull(id))?;
            }
            return Ok(HealthDone {
                report: json(&core::local_report_from_cache(
                    g.client.cache(),
                    &ids,
                    now_ms(),
                )?)?,
                known: None,
            });
        }
        let prev: Vec<core::Checked> = known
            .and_then(|s| serde_json::from_str::<Vec<core::Checked>>(&s).ok())
            .unwrap_or_default();
        let (driver, items, epoch) = {
            let mut g = self.ga()?;
            let g = &mut *g;
            for id in &ids {
                block_on(g.client.pull(id))?;
            }
            (
                g.auth.driver().clone(),
                core::collect_items(g.client.cache(), &ids)?,
                core::lock_epoch(),
            )
        };
        let done = core::health_report_with(
            &driver,
            &items,
            now_ms(),
            epoch,
            core::LOOKUPS_IN_FLIGHT,
            &prev,
        );
        drop(items);
        match done {
            Some((report, kept)) => Ok(HealthDone {
                report: json(&report)?,
                known: Some(json(&kept)?),
            }),
            None => Err(beebeeb_pass::PassError::Locked.into()),
        }
    }

    /// The report from the cache alone, at once: weak, reused, http, missing 2FA and old are complete, `breached`
    /// stays empty (no sync, no network). The host shows it while [`Self::health_report`] runs the breach lookups.
    pub fn health_report_local(&self, vault_ids: Vec<String>) -> R<String> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        let g = if self.g().is_local() {
            let g = self.g();
            if g.local.is_none() {
                return Err(beebeeb_pass::PassError::Locked.into());
            }
            g
        } else {
            self.ga()?
        };
        json(&core::local_report_from_cache(
            g.client.cache(),
            &ids,
            now_ms(),
        )?)
    }

    /// The report over items the host opened from its own copies: no pull, no cache, no breach check.
    pub fn health_report_of(&self, items: Vec<HealthItem>) -> R<String> {
        drop(self.ga()?);
        let list = items
            .iter()
            .map(|i| Ok((uuid(&i.vault_id)?, uuid(&i.item_id)?, item_from(&i.item)?)))
            .collect::<R<Vec<_>>>()?;
        json(&core::local_report(&list, now_ms()))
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
