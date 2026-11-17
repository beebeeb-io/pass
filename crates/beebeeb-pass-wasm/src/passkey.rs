//! Passkeys (task 39). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = passkeySignIn)]
    pub async fn passkey_sign_in(&self, email: &str, assertion_json: &str) -> Result<String, JsError> {
        let _ = (email, assertion_json);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = passkeyEnrollOptions)]
    pub async fn passkey_enroll_options(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = passkeySeal)]
    pub fn passkey_seal(&self, prf_output: &[u8], credential_id: &str) -> Result<JsValue, JsError> {
        let _ = (prf_output, credential_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = passkeyUnlock)]
    pub async fn passkey_unlock(&self, record: JsValue, prf_output: &[u8], sealed_session: &[u8], device_id: &str) -> Result<(), JsError> {
        let _ = (record, prf_output, sealed_session, device_id);
        Err(JsError::new("not_implemented"))
    }
}
