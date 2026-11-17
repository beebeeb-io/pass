//! Send links (task 42). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use js_sys::Function;
use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = sendCreate)]
    pub async fn send_create(&self, vault_id: &str, item_id: &str, expires_secs: f64, max_views: Option<u32>, password: Option<String>) -> Result<JsValue, JsError> {
        let _ = (vault_id, item_id, expires_secs, max_views, password);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = sendList)]
    pub async fn send_list(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = sendRevoke)]
    pub async fn send_revoke(&self, id: &str) -> Result<(), JsError> {
        let _ = (id,);
        Err(JsError::new("not_implemented"))
    }
}

#[wasm_bindgen(js_name = sendOpen)]
pub async fn send_open(fetch: Function, id: &str, key_b64url: &str, password: Option<String>) -> Result<JsValue, JsError> {
    let _ = (fetch, id, key_b64url, password);
    Err(JsError::new("not_implemented"))
}
