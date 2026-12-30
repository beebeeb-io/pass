//! Attachments (task 43): 4 MiB chunks, random key per file, progress callback. Max file 100 MiB in v1.

use js_sys::Function;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use beebeeb_pass::PassError;
use beebeeb_pass::attach;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::envelope::{ItemKey, VaultKey};

use crate::session::{Client, PassSession, new_client, pe, to_js, uuid};

/// One file going up or down, on a client of its own: the session is free meanwhile.
#[wasm_bindgen]
pub struct AttachJob {
    client: Client,
    vault: Uuid,
    item: Uuid,
}

#[wasm_bindgen]
impl AttachJob {
    /// Encrypts and uploads `bytes`, saves the item with the new entry and returns it
    /// (`{id, name, mime, size, chunks, key}`). `on_progress(doneChunks, totalChunks)` runs after each chunk.
    /// The session sees the new entry at its next pull of the vault.
    pub async fn upload(
        &mut self,
        name: &str,
        mime: &str,
        bytes: &[u8],
        on_progress: Function,
    ) -> Result<JsValue, JsError> {
        let mut cb = |done: u32, total: u32| {
            let _ = on_progress.call2(&JsValue::NULL, &JsValue::from(done), &JsValue::from(total));
        };
        let entry = attach::upload(
            &mut self.client,
            &self.vault,
            &self.item,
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
    pub async fn download(&mut self, attachment_id: &str) -> Result<Vec<u8>, JsError> {
        attach::download(&mut self.client, &self.vault, &self.item, attachment_id)
            .await
            .map_err(pe)
    }
}

#[wasm_bindgen]
impl PassSession {
    /// A job for one file of this item, with only the keys and the copy it needs. No request is made here.
    #[wasm_bindgen(js_name = attachJob)]
    pub fn attach_job(&self, vault_id: &str, item_id: &str) -> Result<AttachJob, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let key = self
            .client
            .vault_key(&vid)
            .map(|k| VaultKey::from_bytes(*k.as_bytes()))
            .ok_or_else(|| pe(PassError::UnknownVault(vid)))?;
        let mut client = new_client(&self.driver, self.auth.entry_key());
        client.add_vault_key(vid, key);
        client.set_pass_state(self.client.pass_state());
        client.set_vault_rows(self.client.vault_rows().to_vec());
        // Without a copy the job reads the vault itself. So it does for a Beebeeb Pass entry: whether that one may be
        // written is found while reading it, and this copy does not say.
        let cached = self.client.cache().get_item(&vid, &iid).map_err(pe)?;
        if let Some(cached) = cached.filter(|c| !c.item.is_key_entry()) {
            let revision = self.client.cache().vault_revision(&vid).map_err(pe)?;
            let cache = client.cache_mut();
            cache.put_item(&vid, &iid, cached).map_err(pe)?;
            cache.set_vault_revision(&vid, revision).map_err(pe)?;
            if let Some(k) = self.client.item_key(&vid, &iid) {
                client.set_item_key(vid, iid, ItemKey::from_bytes(*k.as_bytes()));
            }
        }
        Ok(AttachJob {
            client,
            vault: vid,
            item: iid,
        })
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
