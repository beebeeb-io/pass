//! Export (task 46): the encrypted Pass file and the CSV, both as bytes for the page to save.

use wasm_bindgen::prelude::*;

use beebeeb_pass::export;

use crate::session::{PassSession, pe, uuid};

#[wasm_bindgen]
impl PassSession {
    /// The encrypted Pass file (`.bbpass`, Argon2id + AES-256-GCM, see `beebeeb_pass::export`) under
    /// `file_password`: `beebeeb-pass.json` + attachments. Not a zip: save it as `application/octet-stream`.
    #[wasm_bindgen(js_name = exportEncrypted)]
    pub async fn export_encrypted(
        &mut self,
        vault_ids: Vec<String>,
        file_password: &str,
    ) -> Result<Vec<u8>, JsError> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        export::export_encrypted(&self.auth, &mut self.client, &ids, file_password)
            .await
            .map_err(pe)
    }

    /// Unencrypted CSV; `confirm_token` comes from `stepUp(password)`.
    #[wasm_bindgen(js_name = exportCsv)]
    pub async fn export_csv(
        &mut self,
        vault_ids: Vec<String>,
        confirm_token: &str,
    ) -> Result<Vec<u8>, JsError> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        export::export_csv(&self.auth, &mut self.client, &ids, confirm_token)
            .await
            .map_err(pe)
    }
}
