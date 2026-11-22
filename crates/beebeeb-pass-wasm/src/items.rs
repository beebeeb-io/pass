//! Item methods of `PassSession`.

use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, item_from_js, now_ms, pe, to_js, uuid};
use crate::tools::{parse_import, preview_json};

#[wasm_bindgen]
impl PassSession {
    /// Stateless pull since `since`. Returns `{revision, items: [{id, revision, deleted, item?}]}`.
    /// The session cache is untouched (shared borrow only, so it can run beside an upload); `cacheFetched` mirrors a full
    /// answer into it for the offline snapshot, and `syncVault` is the cached, incremental pull.
    #[wasm_bindgen(js_name = pullItems)]
    pub async fn pull_items(&self, vault_id: &str, since: f64) -> Result<JsValue, JsError> {
        let (revision, items) = self
            .client
            .fetch_since(&uuid(vault_id)?, since as u64)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({"revision": revision, "items": items}))
    }

    /// Mirrors a full `pullItems` answer (JSON text) into the session cache, so the offline snapshot has the items.
    /// Synchronous on purpose: no borrow is held across an await, so it never collides with a running upload.
    #[wasm_bindgen(js_name = cacheFetched)]
    pub fn cache_fetched(&mut self, vault_id: &str, answer_json: &str) -> Result<(), JsError> {
        #[derive(serde::Deserialize)]
        struct Row {
            id: Uuid,
            revision: u64,
            deleted: bool,
            item: Option<beebeeb_pass::model::Item>,
        }
        #[derive(serde::Deserialize)]
        struct Answer {
            revision: u64,
            items: Vec<Row>,
        }
        let a: Answer =
            serde_json::from_str(answer_json).map_err(|e| JsError::new(&e.to_string()))?;
        let rows: Vec<_> = a
            .items
            .into_iter()
            .map(|r| beebeeb_pass::sync::RemoteItem {
                id: r.id,
                revision: r.revision,
                deleted: r.deleted,
                item: r.item,
            })
            .collect();
        self.client
            .record_full_fetch(&uuid(vault_id)?, a.revision, &rows)
            .map_err(pe)
    }

    /// Drops one item from the session cache (after a stateless save/delete), so the next use pulls it fresh.
    #[wasm_bindgen(js_name = forgetCached)]
    pub fn forget_cached(&mut self, vault_id: &str, item_id: &str) -> Result<(), JsError> {
        self.client
            .forget_cached(&uuid(vault_id)?, &uuid(item_id)?)
            .map_err(pe)
    }

    /// Seals and PUTs an item (`item` is the item JSON). `base_revision` 0 creates. Returns the new revision.
    /// A stale revision rejects with `conflict:<current_revision>` (no merge; see `saveItemMerged`).
    #[wasm_bindgen(js_name = saveItem)]
    pub async fn save_item(
        &self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let item = item_from_js(&item)?;
        let rev = self
            .client
            .put_at(
                &uuid(vault_id)?,
                &uuid(item_id)?,
                &item,
                base_revision as u64,
            )
            .await
            .map_err(pe)?;
        Ok(rev as f64)
    }

    #[wasm_bindgen(js_name = deleteItem)]
    pub async fn delete_item(
        &self,
        vault_id: &str,
        item_id: &str,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let rev = self
            .client
            .delete_at(&uuid(vault_id)?, &uuid(item_id)?, base_revision as u64)
            .await
            .map_err(pe)?;
        Ok(rev as f64)
    }

    /// Cached incremental pull. Returns `{revision, updated: [id], deleted: [id]}`.
    #[wasm_bindgen(js_name = syncVault)]
    pub async fn sync_vault(&mut self, vault_id: &str) -> Result<JsValue, JsError> {
        let r = self.client.pull(&uuid(vault_id)?).await.map_err(pe)?;
        to_js(&serde_json::json!({
            "revision": r.revision, "updated": r.updated, "deleted": r.deleted,
        }))
    }

    /// Saves through the shared merge: on a stale revision it pulls, merges field by field and retries.
    /// Returns `{item, revision, merged}`.
    #[wasm_bindgen(js_name = saveItemMerged)]
    pub async fn save_item_merged(
        &mut self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
    ) -> Result<JsValue, JsError> {
        let item = item_from_js(&item)?;
        let saved = self
            .client
            .save_item(&uuid(vault_id)?, &uuid(item_id)?, item)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({
            "item": saved.item, "revision": saved.revision, "merged": saved.merged,
        }))
    }

    /// Writes an import into `vault_id` as new items (fresh ids). Pulls first so the vault limit holds.
    /// Returns `{imported, failed: [{label, reason}], preview}`; one failing item does not stop the rest.
    /// `password` (optional) is the file password of a format with `needsPassword`.
    #[wasm_bindgen(js_name = importCommit)]
    pub async fn import_commit(
        &mut self,
        vault_id: &str,
        format: &str,
        data: &[u8],
        password: Option<String>,
    ) -> Result<JsValue, JsError> {
        let vid = uuid(vault_id)?;
        let stamp = now_ms();
        let import = parse_import(format, data, stamp, password.as_deref())?;
        self.client.pull(&vid).await.map_err(pe)?;
        let (mut imported, mut failed) = (0usize, Vec::new());
        for mut item in import.items.iter().cloned() {
            item.created = stamp;
            item.updated = stamp;
            let label = item.title.clone();
            match self.client.save_item(&vid, &Uuid::new_v4(), item).await {
                Ok(_) => imported += 1,
                Err(e) => failed.push(serde_json::json!({"label": label, "reason": e.to_string()})),
            }
        }
        to_js(&serde_json::json!({
            "imported": imported, "failed": failed, "preview": preview_json(&import),
        }))
    }

    // ---- Pure envelope helpers (no network), used by tests and offline code ----

    /// Seals `item` (JSON) to envelope bytes under a vault key held by this session.
    #[wasm_bindgen(js_name = sealItem)]
    pub fn seal_item(
        &self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
    ) -> Result<Vec<u8>, JsError> {
        let item = item_from_js(&item)?;
        self.client
            .seal_item(&uuid(vault_id)?, &uuid(item_id)?, &item)
            .map_err(pe)
    }

    #[wasm_bindgen(js_name = openItem)]
    pub fn open_item(
        &self,
        vault_id: &str,
        item_id: &str,
        envelope_bytes: &[u8],
    ) -> Result<JsValue, JsError> {
        let item = self
            .client
            .open_item(&uuid(vault_id)?, &uuid(item_id)?, envelope_bytes)
            .map_err(pe)?;
        to_js(&item)
    }

    /// Moves an item to another vault (item key re-wrapped under the target vault key, source deleted).
    /// Returns the revision in the target vault.
    #[wasm_bindgen(js_name = moveItem)]
    pub async fn move_item(
        &mut self,
        from: &str,
        to: &str,
        item_id: &str,
    ) -> Result<JsValue, JsError> {
        let rev = self
            .client
            .move_item(&uuid(from)?, &uuid(to)?, &uuid(item_id)?)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({"revision": rev}))
    }

    /// Deletes items trashed more than `older_than_ms` ago (30 days = 2592000000). Returns `{purged: [id]}`.
    #[wasm_bindgen(js_name = purgeTrash)]
    pub async fn purge_trash(
        &mut self,
        vault_id: &str,
        older_than_ms: f64,
    ) -> Result<JsValue, JsError> {
        let cutoff = now_ms().saturating_sub(older_than_ms as i64);
        let purged = self
            .client
            .purge_trash(&uuid(vault_id)?, cutoff)
            .await
            .map_err(pe)?;
        to_js(&serde_json::json!({"purged": purged}))
    }
}
