//! Lock state, password unlock and attempt counter (task 36). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = lockState)]
    pub fn lock_state(&self) -> Result<String, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = unlockPassword)]
    pub async fn unlock_password(&self, sealed: &[u8], password: &str, sealed_session: &[u8], device_id: &str) -> Result<(), JsError> {
        let _ = (sealed, password, sealed_session, device_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = attemptState)]
    pub fn attempt_state(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }
}
