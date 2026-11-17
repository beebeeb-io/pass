//! Attachments (task 43). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use js_sys::Function;
use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = attachUpload)]
    pub async fn attach_upload(&self, vault_id: &str, item_id: &str, name: &str, mime: &str, bytes: &[u8], on_progress: Function) -> Result<JsValue, JsError> {
        let _ = (vault_id, item_id, name, mime, bytes, on_progress);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = attachDownload)]
    pub async fn attach_download(&self, vault_id: &str, item_id: &str, attachment_id: &str) -> Result<Vec<u8>, JsError> {
        let _ = (vault_id, item_id, attachment_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = attachDelete)]
    pub async fn attach_delete(&self, vault_id: &str, item_id: &str, attachment_id: &str) -> Result<(), JsError> {
        let _ = (vault_id, item_id, attachment_id);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = usage)]
    pub async fn usage(&self) -> Result<JsValue, JsError> {
        Err(JsError::new("not_implemented"))
    }
}
