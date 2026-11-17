//! Sessions, devices, activity (task 40). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use js_sys::Function;
use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = sessions)]
    pub async fn sessions(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = revokeSession)]
    pub async fn revoke_session(&self, id: &str) -> Result<(), JsError> {
        let _ = (id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = revokeOthers)]
    pub async fn revoke_others(&self) -> Result<(), JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = devices)]
    pub async fn devices(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = activity)]
    pub async fn activity(&self, cursor: Option<String>) -> Result<JsValue, JsError> {
        let _ = (cursor,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = registerDevice)]
    pub async fn register_device(&self, device_id: &str) -> Result<Vec<u8>, JsError> {
        let _ = (device_id,);
        Err(JsError::new("not_implemented"))
    }
}

#[wasm_bindgen(js_name = revokeWithSecret)]
pub async fn revoke_with_secret(fetch: Function, device_id: &str, secret: &[u8]) -> Result<(), JsError> {
    let _ = (fetch, device_id, secret);
    Err(JsError::new("not_implemented"))
}
