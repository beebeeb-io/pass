//! Offline snapshot (task 49). Stubs: every export throws `not_implemented` until its task lands.

#![allow(unused_variables)]

use wasm_bindgen::prelude::*;

use crate::session::PassSession;

#[wasm_bindgen]
impl PassSession {
    #[wasm_bindgen(js_name = snapshotExport)]
    pub fn snapshot_export(&self) -> Result<Vec<u8>, JsError> {
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = snapshotLoad)]
    pub fn snapshot_load(&self, bytes: &[u8]) -> Result<(), JsError> {
        let _ = (bytes,);
        Err(JsError::new("not_implemented"))
    }

    #[wasm_bindgen(js_name = lastSynced)]
    pub fn last_synced(&self) -> Result<f64, JsError> {
        Err(JsError::new("not_implemented"))
    }
}
