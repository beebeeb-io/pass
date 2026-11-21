//! Password health (task 45).

use beebeeb_pass::health as core;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, now_ms, pe, to_js, uuid};

#[wasm_bindgen]
impl PassSession {
    /// Syncs the vaults, then `{weak[], reused[][], http[], missing_2fa[], old[], breached[]}`; each flag is
    /// `{vault_id, item_id}`. Only SHA-1 prefixes of passwords leave the device.
    #[wasm_bindgen(js_name = healthReport)]
    pub async fn health_report(&mut self, vault_ids: Vec<String>) -> Result<JsValue, JsError> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        for id in &ids {
            self.client.pull(id).await.map_err(pe)?;
        }
        let r = core::health_report(&self.auth, &mut self.client, &ids, now_ms())
            .await
            .map_err(pe)?;
        to_js(&r)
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
