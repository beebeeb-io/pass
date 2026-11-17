//! Travel mode (task 48). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = travelState)]
    pub async fn travel_state(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = travelSet)]
    pub async fn travel_set(&self, on: bool, confirm_token: Option<String>) -> Result<(), JsError> {
        let _ = (on, confirm_token);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = vaultTravelSafe)]
    pub async fn vault_travel_safe(&self, vault_id: &str, safe: bool) -> Result<(), JsError> {
        let _ = (vault_id, safe);
        Err(JsError::new("not_implemented"))
    }
}
