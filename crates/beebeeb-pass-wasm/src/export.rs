//! Export (task 46): the encrypted Pass file and the CSV, both as bytes for the page to save.

use js_sys::{Object, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;

use beebeeb_pass::entry_guard::check_export;
use beebeeb_pass::export;

use crate::session::{PassSession, code_err, pe, to_js, uuid};

impl PassSession {
    /// Checks the file password and the id list, pulls the vaults and asks for the Beebeeb Pass entry's
    /// password when it is there. The ids are ready for the export.
    async fn prepare_export(
        &mut self,
        vault_ids: Vec<String>,
        file_password: &str,
        account_password: Option<String>,
        sealed: Option<Vec<u8>>,
    ) -> Result<Vec<uuid::Uuid>, JsError> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        export::check_file_password(file_password).map_err(pe)?;
        let entry = self.pull_for_entry(&ids).await?;
        let confirmed = match (entry, account_password) {
            (Some(id), Some(pw)) => Some(self.confirm(id, &pw, sealed.as_deref()).await?),
            _ => None,
        };
        check_export(entry.is_some(), confirmed).map_err(code_err)?;
        Ok(ids)
    }
}

#[wasm_bindgen]
impl PassSession {
    /// The encrypted Pass file (`.bbpass`, Argon2id + AES-256-GCM, see `beebeeb_pass::export`) under
    /// `file_password`: `beebeeb-pass.json` + attachments. Not a zip: save it as `application/octet-stream`.
    /// A vault with the Beebeeb Pass entry also needs `account_password` (`confirm_required` without it); `sealed` as in
    /// `revealKeyEntry`.
    #[wasm_bindgen(js_name = exportEncrypted)]
    pub async fn export_encrypted(
        &mut self,
        vault_ids: Vec<String>,
        file_password: &str,
        account_password: Option<String>,
        sealed: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, JsError> {
        let ids = self
            .prepare_export(vault_ids, file_password, account_password, sealed)
            .await?;
        export::export_encrypted(&self.auth, &mut self.client, &ids, file_password)
            .await
            .map_err(pe)
    }

    /// Like `exportEncrypted`, and names the files that could not be fetched instead of stopping:
    /// `{file: Uint8Array, missing: [{vault, item, file}]}`.
    #[wasm_bindgen(js_name = exportEncryptedReport)]
    pub async fn export_encrypted_report(
        &mut self,
        vault_ids: Vec<String>,
        file_password: &str,
        account_password: Option<String>,
        sealed: Option<Vec<u8>>,
    ) -> Result<Object, JsError> {
        let ids = self
            .prepare_export(vault_ids, file_password, account_password, sealed)
            .await?;
        let rep = export::export_encrypted_report(&self.auth, &mut self.client, &ids, file_password)
            .await
            .map_err(pe)?;
        let file = Uint8Array::from(rep.file.as_slice());
        let out = Object::new();
        for (key, value) in [
            ("file", file.into()),
            ("missing", to_js(&rep.missing)?),
        ] {
            Reflect::set(&out, &key.into(), &value).map_err(|_| JsError::new("export failed"))?;
        }
        Ok(out)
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
