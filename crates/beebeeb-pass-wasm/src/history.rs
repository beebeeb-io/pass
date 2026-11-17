//! Item history (task 44). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = itemHistory)]
    pub async fn item_history(&self, vault_id: &str, item_id: &str) -> Result<JsValue, JsError> {
        let _ = (vault_id, item_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = restoreRevision)]
    pub async fn restore_revision(&self, vault_id: &str, item_id: &str, revision: f64) -> Result<JsValue, JsError> {
        let _ = (vault_id, item_id, revision);
        Err(JsError::new("not_implemented"))
    }
}
