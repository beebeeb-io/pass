//! Item history (task 44).

use wasm_bindgen::prelude::*;

use beebeeb_pass::history;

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
        let revs = history::item_history(&mut self.client, &uuid(vault_id)?, &uuid(item_id)?)
            .await
            .map_err(pe)?;
        let rows: Vec<_> = revs
            .iter()
            .map(|r| serde_json::json!({"revision": r.revision, "created_at": r.created_at, "item": r.item}))
            .collect();
        to_js(&rows)
    }

    /// Saves an old revision as a new one. Returns `{item, revision}`.
    #[wasm_bindgen(js_name = restoreRevision)]
    pub async fn restore_revision(
        &mut self,
        vault_id: &str,
        item_id: &str,
        revision: f64,
    ) -> Result<JsValue, JsError> {
        let saved = history::restore_revision(
            &mut self.client,
            &uuid(vault_id)?,
            &uuid(item_id)?,
            revision as u64,
        )
        .await
        .map_err(pe)?;
        to_js(&serde_json::json!({"item": saved.item, "revision": saved.revision}))
    }
}
