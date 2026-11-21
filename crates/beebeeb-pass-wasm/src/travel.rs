//! Travel mode (task 48).

use beebeeb_pass::travel as core;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, uuid};

#[wasm_bindgen]
impl PassSession {
    /// Whether travel mode is on.
    #[wasm_bindgen(js_name = travelState)]
    pub async fn travel_state(&self) -> Result<bool, JsError> {
        core::travel_state(&self.auth).await.map_err(pe)
    }

    /// Turning it off needs `confirm_token` from a step-up.
    #[wasm_bindgen(js_name = travelSet)]
    pub async fn travel_set(&self, on: bool, confirm_token: Option<String>) -> Result<(), JsError> {
        core::travel_set(&self.auth, on, confirm_token.as_deref())
            .await
            .map_err(pe)
    }

    #[wasm_bindgen(js_name = vaultTravelSafe)]
    pub async fn vault_travel_safe(&self, vault_id: &str, safe: bool) -> Result<(), JsError> {
        core::vault_travel_safe(&self.auth, &uuid(vault_id)?, safe)
            .await
            .map_err(pe)
    }
}
