//! Export (task 46). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = exportEncrypted)]
    pub async fn export_encrypted(&self, vault_ids: Vec<String>, file_password: &str) -> Result<Vec<u8>, JsError> {
        let _ = (vault_ids, file_password);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = exportCsv)]
    pub async fn export_csv(&self, vault_ids: Vec<String>, confirm_token: &str) -> Result<Vec<u8>, JsError> {
        let _ = (vault_ids, confirm_token);
        Err(JsError::new("not_implemented"))
    }
}
