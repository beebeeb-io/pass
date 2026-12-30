//! Password health (task 45).

use beebeeb_pass::{PassError, health as core, model::Item};
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;
use crate::session::{PassSession, now_ms, pe, to_js, uuid};

/// A health check on items already read: the lookups run beside the session.
#[wasm_bindgen]
pub struct HealthRun {
    items: Vec<(Uuid, Uuid, Item)>,
    driver: FetchDriver,
    epoch: u64,
}

#[wasm_bindgen]
impl HealthRun {
    /// `{weak[], reused[][], http[], missing_2fa[], old[], breached[]}`; each flag is `{vault_id, item_id}`. Makes no
    /// request, so `breached` is empty.
    pub fn local(&self) -> Result<JsValue, JsError> {
        to_js(&core::local_report(&self.items, now_ms()))
    }

    /// The report of `local` with the breach lookups. Only SHA-1 prefixes of passwords leave the device. `again`: the
    /// person asked for a new check. Rejects `locked` when the session locked or signed out since the start.
    pub async fn finish(&self, again: bool) -> Result<JsValue, JsError> {
        if again {
            core::lookups_again();
        }
        match core::health_report_for_items_until(&self.driver, &self.items, now_ms(), self.epoch)
            .await
        {
            Some(r) => to_js(&r),
            None => Err(pe(PassError::Locked)),
        }
    }
}

#[wasm_bindgen]
impl PassSession {
    /// Syncs the vaults and takes their items for one check; the session is free after this.
    #[wasm_bindgen(js_name = healthStart)]
    pub async fn health_start(&mut self, vault_ids: Vec<String>) -> Result<HealthRun, JsError> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        for id in &ids {
            self.client.pull(id).await.map_err(pe)?;
        }
        Ok(HealthRun {
            items: core::collect_items(self.client.cache(), &ids).map_err(pe)?,
            driver: self.driver.clone(),
            epoch: core::lock_epoch(),
        })
    }

    /// How many times the password appears in known breaches (0 = none).
    #[wasm_bindgen(js_name = breachCheck)]
    pub async fn breach_check(&self, password: &str) -> Result<f64, JsError> {
        Ok(core::breach_check(&self.auth, password).await.map_err(pe)? as f64)
    }
}

/// `{score, bits}`, score 0..=4 (zxcvbn).
#[wasm_bindgen(js_name = strength)]
pub fn strength(password: &str) -> Result<JsValue, JsError> {
    to_js(&core::strength(password))
}
