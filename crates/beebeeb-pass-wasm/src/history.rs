//! Item history (task 44).

use wasm_bindgen::prelude::*;

use beebeeb_pass::entry_guard::is_protected;
use beebeeb_pass::history;
use beebeeb_pass::model::{ItemType, key_entry_protected};

use crate::entry::item_json;
use crate::session::{PassSession, pe, to_js, uuid};

#[wasm_bindgen]
impl PassSession {
    /// Past revisions, newest first: `[{revision, created_at, item}]`.
    #[wasm_bindgen(js_name = itemHistory)]
    pub async fn item_history(
        &mut self,
        vault_id: &str,
        item_id: &str,
    ) -> Result<JsValue, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let mut revs = history::item_history(&mut self.client, &vid, &iid)
            .await
            .map_err(pe)?;
        // A revision an old client wrote without the mark is still the entry's.
        let is_entry = self.entries.borrow().contains_key(&(vid, iid));
        if is_entry || revs.iter().any(|r| is_protected(&r.item)) {
            for r in &mut revs {
                r.item.item_type = ItemType::Account;
            }
        }
        let rows = revs
            .iter()
            .map(|r| {
                Ok(serde_json::json!({
                    "revision": r.revision, "created_at": r.created_at, "item": item_json(&r.item)?,
                }))
            })
            .collect::<Result<Vec<_>, JsError>>()?;
        to_js(&rows)
    }

    /// Saves an old revision as a new one. Returns `{item, revision}`. Refused for the Beebeeb Pass entry.
    #[wasm_bindgen(js_name = restoreRevision)]
    pub async fn restore_revision(
        &mut self,
        vault_id: &str,
        item_id: &str,
        revision: f64,
    ) -> Result<JsValue, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        if self
            .current(&vid, &iid)
            .await?
            .is_some_and(|c| is_protected(&c.item))
        {
            return Err(pe(key_entry_protected()));
        }
        let saved = history::restore_revision(&mut self.client, &vid, &iid, revision as u64)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({"item": item_json(&saved.item)?, "revision": saved.revision}))
    }
}
