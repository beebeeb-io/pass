//! Attachments (task 43): 4 MiB chunks, random key per file, progress callback. Max file 100 MiB in v1.

use js_sys::Function;
use wasm_bindgen::prelude::*;

use beebeeb_pass::attach;

use crate::session::{PassSession, pe, to_js, uuid};

#[wasm_bindgen]
impl PassSession {
    /// Encrypts and uploads `bytes`, saves the item with the new entry and returns it
    /// (`{id, name, mime, size, chunks, key}`). `on_progress(doneChunks, totalChunks)` runs after each chunk.
    #[wasm_bindgen(js_name = attachUpload)]
    pub async fn attach_upload(
        &mut self,
        vault_id: &str,
        item_id: &str,
        name: &str,
        mime: &str,
        bytes: &[u8],
        on_progress: Function,
    ) -> Result<JsValue, JsError> {
        let mut cb = |done: u32, total: u32| {
            let _ = on_progress.call2(&JsValue::NULL, &JsValue::from(done), &JsValue::from(total));
        };
        let entry = attach::attach_upload(
            &self.auth,
            &mut self.client,
            &uuid(vault_id)?,
            &uuid(item_id)?,
            name,
            mime,
            bytes,
            &mut cb,
        )
        .await
        .map_err(pe)?;
        to_js(&entry)
    }

    /// Downloads, verifies (position-bound AEAD, exact size) and decrypts one attachment.
    #[wasm_bindgen(js_name = attachDownload)]
    pub async fn attach_download(
        &mut self,
        vault_id: &str,
        item_id: &str,
        attachment_id: &str,
    ) -> Result<Vec<u8>, JsError> {
        attach::attach_download(
            &self.auth,
            &mut self.client,
            &uuid(vault_id)?,
            &uuid(item_id)?,
            attachment_id,
        )
        .await
        .map_err(pe)
    }

    /// Removes the entry from the item and the blob from the server.
    #[wasm_bindgen(js_name = attachDelete)]
    pub async fn attach_delete(
        &mut self,
        vault_id: &str,
        item_id: &str,
        attachment_id: &str,
    ) -> Result<(), JsError> {
        attach::attach_delete(
            &self.auth,
            &mut self.client,
            &uuid(vault_id)?,
            &uuid(item_id)?,
            attachment_id,
        )
        .await
        .map_err(pe)
    }

    /// `{used, quota}` in bytes.
    #[wasm_bindgen(js_name = usage)]
    pub async fn usage(&self) -> Result<JsValue, JsError> {
        let (used, quota) = attach::usage(&self.auth).await.map_err(pe)?;
        to_js(&serde_json::json!({"used": used, "quota": quota}))
    }
}
