//! The plan state of Pass and the refusal the server sends (the browser reads refusals itself).

use beebeeb_pass::access as core;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, pe, to_js};

#[wasm_bindgen]
impl PassSession {
    /// `GET /v1/account/plan`: the Pass part of the plan. `null` on an older server.
    #[wasm_bindgen(js_name = passAccess)]
    pub async fn pass_access(&self) -> Result<JsValue, JsError> {
        let access = core::pass_access(self.auth.driver()).await.map_err(pe)?;
        to_js(&access)
    }

    /// What the account may do with Pass, as last told. `undefined` clears it.
    #[wasm_bindgen(js_name = setPassState)]
    pub fn set_pass_state(&mut self, state: Option<String>) {
        let state = state.as_deref().map(core::PassState::parse);
        self.client.set_pass_state(state);
    }

    /// What the account may do with Pass, as last told: `"full"`, `"read_only"` or `"offline"`.
    #[wasm_bindgen(js_name = passState)]
    pub fn pass_state(&self) -> Option<String> {
        self.client
            .pass_state()
            .map(|s| s.as_str().to_string())
    }

    /// `POST /v1/pass/export`: opens reads for a while on a read-only account. Returns `open_until`.
    #[wasm_bindgen(js_name = openExport)]
    pub async fn open_export(&self, confirm_token: &str) -> Result<String, JsError> {
        core::open_export(self.auth.driver(), confirm_token)
            .await
            .map_err(pe)
    }

    /// True when the last vault listing came from the server.
    #[wasm_bindgen(js_name = vaultRowsLive)]
    pub fn vault_rows_live(&self) -> bool {
        self.client.vault_rows_live()
    }
}
