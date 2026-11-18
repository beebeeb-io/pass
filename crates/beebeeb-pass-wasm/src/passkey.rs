//! Passkeys (task 39). The server-calling exports stay stubs until `AuthSession` exposes its driver and master
//! key (see `beebeeb-pass/src/passkey.rs`); the option builders are free functions and work now.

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

/// `register-start`'s answer -> creation options JSON (`{reg_id, publicKey}`, PRF requested, binary fields base64url).
#[wasm_bindgen(js_name = passkeyEnrollOptionsFromAnswer)]
pub fn passkey_enroll_options_from_answer(answer: &str, expected_rp_id: &str, allow_localhost: bool) -> Result<String, JsError> {
    beebeeb_pass::passkey::enroll_options_json(answer, expected_rp_id, allow_localhost).map_err(|e| JsError::new(&e.to_string()))
}

/// `login-start`'s answer -> request options JSON (`{auth_state, user_id, publicKey}`, PRF requested).
#[wasm_bindgen(js_name = passkeySignInOptions)]
pub fn passkey_sign_in_options(answer: &str, expected_rp_id: &str, allow_localhost: bool) -> Result<String, JsError> {
    beebeeb_pass::passkey::sign_in_options_json(answer, expected_rp_id, allow_localhost).map_err(|e| JsError::new(&e.to_string()))
}

/// SHA-256 of `data`.
#[wasm_bindgen(js_name = passkeySha256)]
pub fn passkey_sha256(data: &[u8]) -> Vec<u8> {
    beebeeb_pass::passkey::sha256(data).to_vec()
}
