//! Emergency access (task 48). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = emergencyList)]
    pub async fn emergency_list(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = emergencyInvite)]
    pub async fn emergency_invite(&self, email: &str, wait_days: u32) -> Result<(), JsError> {
        let _ = (email, wait_days);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = emergencyConfirm)]
    pub async fn emergency_confirm(&self, id: &str) -> Result<(), JsError> {
        let _ = (id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = emergencyRequest)]
    pub async fn emergency_request(&self, id: &str) -> Result<(), JsError> {
        let _ = (id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = emergencyDecide)]
    pub async fn emergency_decide(&self, id: &str, approve: bool) -> Result<(), JsError> {
        let _ = (id, approve);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = emergencyOpen)]
    pub async fn emergency_open(&self, id: &str) -> Result<JsValue, JsError> {
        let _ = (id,);
        Err(JsError::new("not_implemented"))
    }
}
