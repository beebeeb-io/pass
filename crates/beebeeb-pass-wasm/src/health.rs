//! Password health (task 45). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = healthReport)]
    pub async fn health_report(&self, vault_ids: Vec<String>) -> Result<JsValue, JsError> {
        let _ = (vault_ids,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = breachCheck)]
    pub async fn breach_check(&self, password: &str) -> Result<f64, JsError> {
        let _ = (password,);
        Err(JsError::new("not_implemented"))
    }
}

#[wasm_bindgen(js_name = strength)]
pub fn strength(password: &str) -> Result<JsValue, JsError> {
    let _ = (password,);
    Err(JsError::new("not_implemented"))
}
