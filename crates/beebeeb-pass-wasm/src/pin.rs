//! Device PIN (task 35). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = pinSet)]
    pub async fn pin_set(&self, pin: &str, device_id: &str) -> Result<JsValue, JsError> {
        let _ = (pin, device_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = pinUnlock)]
    pub async fn pin_unlock(&self, pin_record: JsValue, pin: &str, device_id: &str, sealed_session: &[u8]) -> Result<(), JsError> {
        let _ = (pin_record, pin, device_id, sealed_session);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = pinRemove)]
    pub async fn pin_remove(&self, device_id: &str) -> Result<(), JsError> {
        let _ = (device_id,);
        Err(JsError::new("not_implemented"))
    }
}

#[wasm_bindgen(js_name = pinValid)]
pub fn pin_valid(pin: &str) -> Result<bool, JsError> {
    let _ = (pin,);
    Err(JsError::new("not_implemented"))
}
