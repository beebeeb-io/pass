//! Sign-up, recovery, step-up, account deletion (task 38). Stubs: every export throws `not_implemented`.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

/// Sign-up in progress; the steps run in order (verifyEmail, acceptTerms, setPassword, phrase,
/// confirmWords, finish).
#[wasm_bindgen]
pub struct PassSignUp {
    _private: (),
}

#[wasm_bindgen]
impl PassSignUp {
    #[wasm_bindgen(js_name = verifyEmail)]
    pub async fn verify_email(&mut self, code: &str) -> Result<(), JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = acceptTerms)]
    pub async fn accept_terms(&mut self) -> Result<(), JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = setPassword)]
    pub async fn set_password(&mut self, password: &str) -> Result<(), JsError> {
        Err(JsError::new("not_implemented"))
    }

    pub fn phrase(&self) -> Result<String, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = confirmWords)]
    pub fn confirm_words(&mut self, words: Vec<String>) -> Result<(), JsError> {
        Err(JsError::new("not_implemented"))
    }

    pub async fn finish(&mut self, device_name: &str) -> Result<(), JsError> {
        Err(JsError::new("not_implemented"))
    }
}

#[wasm_bindgen(js_name = signUpStart)]
pub async fn sign_up_start(email: &str) -> Result<PassSignUp, JsError> {
    Err(JsError::new("not_implemented"))
}

#[wasm_bindgen(js_name = recoverStart)]
pub async fn recover_start(email: &str, phrase: &str) -> Result<(), JsError> {
    Err(JsError::new("not_implemented"))
}

#[wasm_bindgen(js_name = recoverFinish)]
pub async fn recover_finish(new_password: &str) -> Result<(), JsError> {
    Err(JsError::new("not_implemented"))
}

#[wasm_bindgen]
impl PassSession {
    /// Re-checks the password; resolves a confirm token for destructive calls.
    #[wasm_bindgen(js_name = stepUp)]
    pub async fn step_up(&self, password: &str) -> Result<String, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = deleteAccount)]
    pub async fn delete_account(&self, confirm_token: &str) -> Result<(), JsError> {
        Err(JsError::new("not_implemented"))
    }
}
