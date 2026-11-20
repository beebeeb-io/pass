//! Product entitlements (`/v1/auth/me` `products`).

use beebeeb_pass::products as core;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js};

#[wasm_bindgen]
impl PassSession {
    /// `["drive"]` or `["drive","pass"]`; a server that does not report products counts as both.
    #[wasm_bindgen(js_name = products)]
    pub async fn products(&self) -> Result<JsValue, JsError> {
        to_js(&core::products(&self.auth).await.map_err(pe)?)
    }
}
