//! Attachments. Mirrors wasm `attach.rs`.

use std::sync::Arc;

use beebeeb_pass::attach;

use crate::key_entry::settle;
use crate::session::{Inner, PassSession, json, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// Upload progress, called on the calling thread after each chunk.
#[uniffi::export(with_foreign)]
pub trait AttachProgress: Send + Sync {
    fn on_progress(&self, done_chunks: u32, total_chunks: u32);
}

/// Before a file goes on or off an item: a Beebeeb Pass entry that was not looked at yet is written in its own envelope first,
/// else the save after the upload would be refused.
fn ready(g: &mut Inner, vault_id: &str, item_id: &str) -> R<()> {
    let (vault, item) = (uuid(vault_id)?, uuid(item_id)?);
    block_on(g.client.pull(&vault))?;
    settle(g, &vault, &item)?;
    Ok(())
}

#[uniffi::export]
impl PassSession {
    /// Encrypts and uploads `bytes`, saves the item with the new entry; JSON `{id, name, mime, size, chunks, key}`.
    pub fn attach_upload(
        &self,
        vault_id: String,
        item_id: String,
        name: String,
        mime: String,
        bytes: Vec<u8>,
        progress: Arc<dyn AttachProgress>,
    ) -> R<String> {
        let mut cb = |done: u32, total: u32| progress.on_progress(done, total);
        let mut g = self.g();
        let g = &mut *g;
        ready(g, &vault_id, &item_id)?;
        let entry = if g.is_local() {
            block_on(attach::upload(
                &mut g.client,
                &uuid(&vault_id)?,
                &uuid(&item_id)?,
                &name,
                &mime,
                &bytes,
                &mut cb,
            ))?
        } else {
            block_on(attach::attach_upload(
                &g.auth,
                &mut g.client,
                &uuid(&vault_id)?,
                &uuid(&item_id)?,
                &name,
                &mime,
                &bytes,
                &mut cb,
            ))?
        };
        json(&entry)
    }

    pub fn attach_download(
        &self,
        vault_id: String,
        item_id: String,
        attachment_id: String,
    ) -> R<Vec<u8>> {
        let mut g = self.g();
        let g = &mut *g;
        if g.is_local() {
            return Ok(block_on(attach::download(
                &mut g.client,
                &uuid(&vault_id)?,
                &uuid(&item_id)?,
                &attachment_id,
            ))?);
        }
        Ok(block_on(attach::attach_download(
            &g.auth,
            &mut g.client,
            &uuid(&vault_id)?,
            &uuid(&item_id)?,
            &attachment_id,
        ))?)
    }

    pub fn attach_delete(&self, vault_id: String, item_id: String, attachment_id: String) -> R<()> {
        let mut g = self.g();
        let g = &mut *g;
        ready(g, &vault_id, &item_id)?;
        if g.is_local() {
            return Ok(block_on(attach::remove(
                &mut g.client,
                &uuid(&vault_id)?,
                &uuid(&item_id)?,
                &attachment_id,
            ))?);
        }
        Ok(block_on(attach::attach_delete(
            &g.auth,
            &mut g.client,
            &uuid(&vault_id)?,
            &uuid(&item_id)?,
            &attachment_id,
        ))?)
    }

    /// JSON `{used, quota}` in bytes.
    pub fn usage(&self) -> R<String> {
        let (used, quota) = block_on(attach::usage(&self.ga()?.auth))?;
        json(&serde_json::json!({"used": used, "quota": quota}))
    }
}
