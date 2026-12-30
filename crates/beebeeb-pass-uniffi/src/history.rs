//! Item history. Mirrors wasm `history.rs`.

use beebeeb_pass::PassError;
use beebeeb_pass::history;

use crate::session::{PassSession, json, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// Past revisions, newest first: JSON `[{revision, created_at, item}]`.
    /// Runs beside the session: the lock is held only to take a client of its own, never across the request.
    pub fn item_history(&self, vault_id: String, item_id: String) -> R<String> {
        let (vault, item) = (uuid(&vault_id)?, uuid(&item_id)?);
        let (client, locks) = {
            let g = self.g();
            (g.beside(&vault, &item), g.locks)
        };
        let revs = match client {
            Some(mut client) => block_on(history::item_history(&mut client, &vault, &item))?,
            None => {
                let mut g = self.g();
                block_on(history::item_history(&mut g.client, &vault, &item))?
            }
        };
        if self.g().locks != locks {
            return Err(PassError::Locked.into());
        }
        let rows: Vec<_> = revs
            .iter()
            .map(|r| serde_json::json!({"revision": r.revision, "created_at": r.created_at, "item": r.item}))
            .collect();
        json(&rows)
    }

    /// Saves an old revision as a new one. The Beebeeb Pass entry is refused (`key_entry_protected`). JSON `{item, revision}`.
    pub fn restore_revision(&self, vault_id: String, item_id: String, revision: u64) -> R<String> {
        let mut g = self.g();
        let saved = block_on(history::restore_revision(
            &mut g.client,
            &uuid(&vault_id)?,
            &uuid(&item_id)?,
            revision,
        ))
        .map_err(crate::key_entry::ffi_err)?;
        json(&serde_json::json!({"item": saved.item, "revision": saved.revision}))
    }
}
