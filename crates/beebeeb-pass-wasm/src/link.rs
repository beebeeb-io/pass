//! Device link (task 37). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = linkStart)]
    pub async fn link_start(&self, device_name: &str) -> Result<JsValue, JsError> {
        let _ = (device_name,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = linkPoll)]
    pub async fn link_poll(&self, link_id: &str) -> Result<String, JsError> {
        let _ = (link_id,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = linkFinish)]
    pub async fn link_finish(&self, link_id: &str, password: &str) -> Result<Vec<u8>, JsError> {
        let _ = (link_id, password);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = linkPending)]
    pub async fn link_pending(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = linkApproveTyped)]
    pub async fn link_approve_typed(&self, link_id: &str, code: &str) -> Result<(), JsError> {
        let _ = (link_id, code);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = linkDeny)]
    pub async fn link_deny(&self, link_id: &str) -> Result<(), JsError> {
        let _ = (link_id,);
        Err(JsError::new("not_implemented"))
    }
}
