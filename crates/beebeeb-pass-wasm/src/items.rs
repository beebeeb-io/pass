//! Item methods of `PassSession`.

use beebeeb_pass::PassError;
use beebeeb_pass::access::PassState;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::entry_guard::{guard_write, is_protected, keep_entries_out};
use beebeeb_pass::merge::{MergePolicy, merge_items};
use beebeeb_pass::model::{Item, key_entry_protected};
use beebeeb_pass::trash::{TrashTime, TrashWatch};
use beebeeb_pass_import::Skipped;
use js_sys::{Object, Reflect, Uint8Array};
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::entry::item_json;
use crate::session::{PassSession, item_from_js, now_ms, pe, to_js, uuid};
use crate::tools::{parse_import, preview_json};

#[wasm_bindgen]
impl PassSession {
    /// Stateless pull since `since`. Returns `{revision, items: [{id, revision, deleted, item?}]}`.
    /// The session cache is untouched (shared borrow only, so it can run beside an upload); `cacheFetched` mirrors a full
    /// answer into it for the offline snapshot, and `syncVault` is the cached, incremental pull.
    /// The Beebeeb Pass entry comes withheld and with type `account`; so does every other item answer of this session.
    #[wasm_bindgen(js_name = pullItems)]
    pub async fn pull_items(&self, vault_id: &str, since: f64) -> Result<JsValue, JsError> {
        let vid = uuid(vault_id)?;
        let (revision, items) = self
            .client
            .fetch_since(&vid, since as u64)
            .await
            .map_err(pe)?;
        let items = self.rows_to_js(&vid, &items)?;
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
        let vid = uuid(vault_id)?;
        let rows = a
            .items
            .into_iter()
            .map(|r| {
                Ok(beebeeb_pass::sync::RemoteItem {
                    id: r.id,
                    revision: r.revision,
                    deleted: r.deleted,
                    item: r
                        .item
                        .map(|item| self.put_back(&vid, &r.id, r.revision, item))
                        .transpose()?,
                })
            })
            .collect::<Result<Vec<_>, JsError>>()?;
        self.client
            .record_full_fetch(&vid, a.revision, &rows)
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
    /// Of the Beebeeb Pass entry only the flags and tags are written (see `entry_guard::guard_write`).
    #[wasm_bindgen(js_name = saveItem)]
    pub async fn save_item(
        &self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let (vid, iid, base) = (uuid(vault_id)?, uuid(item_id)?, base_revision as u64);
        let stored = self.stored_at(&vid, &iid, base).await?;
        let item = guard_write(stored.as_ref(), item_from_js(&item)?).map_err(pe)?;
        let rev = self
            .client
            .put_at(&vid, &iid, &item, base)
            .await
            .map_err(pe)?;
        self.keep_entry(&vid, &iid, rev, &item);
        Ok(rev as f64)
    }

    /// Deletes an item for good. The Beebeeb Pass entry is refused (`key_entry_protected`).
    #[wasm_bindgen(js_name = deleteItem)]
    pub async fn delete_item(
        &self,
        vault_id: &str,
        item_id: &str,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let (vid, iid, base) = (uuid(vault_id)?, uuid(item_id)?, base_revision as u64);
        let kept = self.entries.borrow().get(&(vid, iid)).cloned();
        let cached = self.client.cache().get_item(&vid, &iid).map_err(pe)?;
        let item = match kept.or(cached) {
            Some(c) => Some(c.item),
            None => self.stored_at(&vid, &iid, base).await?,
        };
        if item.as_ref().is_some_and(is_protected) {
            return Err(pe(key_entry_protected()));
        }
        let rev = self.client.delete_at(&vid, &iid, base).await.map_err(pe)?;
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
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let stored = self.current(&vid, &iid).await?.map(|c| c.item);
        let item = guard_write(stored.as_ref(), item_from_js(&item)?).map_err(pe)?;
        let saved = self.client.save_item(&vid, &iid, item).await.map_err(pe)?;
        self.keep_entry(&vid, &iid, saved.revision, &saved.item);
        to_js(&serde_json::json!({
            "item": item_json(&saved.item)?, "revision": saved.revision, "merged": saved.merged,
        }))
    }

    /// The editor's save: `base` is the copy the edit started from, at `base_revision`. When another device saved in
    /// between, both edits are merged field by field; a field both changed rejects with `conflict:0`, nothing written.
    #[wasm_bindgen(js_name = saveItemFrom)]
    pub async fn save_item_from(
        &mut self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
        base: JsValue,
        base_revision: f64,
    ) -> Result<f64, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let item = guard_write(None, item_from_js(&item)?).map_err(pe)?;
        let base = item_from_js(&base)?;
        let saved = self
            .client
            .save_item_from(
                &vid,
                &iid,
                item,
                Some(base),
                base_revision as u64,
                MergePolicy::Surface,
            )
            .await
            .map_err(|e| match e {
                PassError::Conflict { .. } => JsError::new("conflict:0"),
                e => pe(e),
            })?;
        self.keep_entry(&vid, &iid, saved.revision, &saved.item);
        Ok(saved.revision as f64)
    }

    /// What an editor shows after a refused save: `latest` with everything typed (`draft` against `base`) on top, so a
    /// field both changed keeps the typed value. Nothing is written.
    /// Returns `{item, clash}`; `clash` says the typed copy now covers something the other device changed.
    #[wasm_bindgen(js_name = rebaseItem)]
    pub fn rebase_item(
        &self,
        draft: JsValue,
        base: JsValue,
        latest: JsValue,
    ) -> Result<JsValue, JsError> {
        let mut draft = item_from_js(&draft)?;
        let (base, latest) = (item_from_js(&base)?, item_from_js(&latest)?);
        let clash = merge_items(Some(&base), &draft, &latest, MergePolicy::Surface).is_err()
            || (base.trashed.is_none() && latest.trashed.is_some());
        // Last writer wins, and the typed copy is the last one whatever the other device's clock says.
        draft.updated = draft.updated.max(latest.updated.saturating_add(1));
        let merged = merge_items(Some(&base), &draft, &latest, MergePolicy::LastWriterWins)
            .map_err(|_| JsError::new("conflict:0"))?;
        to_js(&serde_json::json!({ "item": item_json(&merged)?, "clash": clash }))
    }

    /// Writes an import into `vault_id` as new items (fresh ids). Pulls first so the vault limit holds.
    /// Returns `{imported, failed: [{label, reason}], preview}`; one failing item does not stop the rest.
    /// The Beebeeb Pass entry of a Beebeeb backup stays out, as a `failed` line, while travel mode is on, in a shared vault, when the
    /// account has one already, or when its words are for another account.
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
        let mut import = parse_import(format, data, stamp, password.as_deref())?;
        let (mut imported, mut failed) = (0usize, Vec::new());
        let entries: Vec<Item> = import.key_entries().cloned().collect();
        if !entries.is_empty() {
            let root = self.auth.pass_root().map_err(pe)?;
            let auth = Some(&self.auth);
            let why = keep_entries_out(auth, &mut self.client, root, &vid, &entries).await;
            let left = import.leave_key_entries(&why);
            let line = |s: Skipped| serde_json::json!({"label": s.label, "reason": s.reason, "kept": s.kept});
            failed.extend(left.into_iter().map(line));
        }
        self.client.pull(&vid).await.map_err(pe)?;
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

    /// Seals `item` (JSON) to envelope bytes under a vault key held by this session. Refuses the Beebeeb Pass entry.
    #[wasm_bindgen(js_name = sealItem)]
    pub fn seal_item(
        &self,
        vault_id: &str,
        item_id: &str,
        item: JsValue,
    ) -> Result<Vec<u8>, JsError> {
        let item = guard_write(None, item_from_js(&item)?).map_err(pe)?;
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
        to_js(&item_json(&item)?)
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

    /// Deletes for good what has been in the trash for 30 days, by the shared rule (`beebeeb_pass::trash`; read when
    /// not to call it there). Lists the vaults first, then pulls each. `watch` is what the last call gave back for this
    /// account, `deviceMs` is `Date.now()`, `serverMs` the server's time when known, `keep` the ids of items that must
    /// stay (open in an editor, with an unsent change or a conflict).
    /// Returns `{watch: Uint8Array, erased: [{vaultId, itemId}]}`; save `watch` every time. At most 50 items go per call.
    /// Rejects, with nothing erased, when the vaults could not be listed.
    #[wasm_bindgen(js_name = emptyOldTrash)]
    pub async fn empty_old_trash(
        &mut self,
        watch: Option<Vec<u8>>,
        #[wasm_bindgen(js_name = deviceMs)] device_ms: f64,
        #[wasm_bindgen(js_name = serverMs)] server_ms: Option<f64>,
        keep: Vec<String>,
    ) -> Result<Object, JsError> {
        let keep = keep
            .iter()
            .map(|k| uuid(k))
            .collect::<Result<Vec<_>, _>>()?;
        let time = TrashTime {
            device_ms: device_ms as i64,
            // A date that did not parse is no date: the rule would count from it.
            server_ms: server_ms
                .filter(|s| s.is_finite() && *s > 0.0)
                .map(|s| s as i64),
        };
        if self
            .client
            .pass_state()
            .is_some_and(|s| s != PassState::Full)
        {
            let mut watch = TrashWatch::from_bytes(watch.as_deref());
            watch.pause();
            let watch = Uint8Array::from(watch.to_bytes().map_err(pe)?.as_slice());
            let erased: Vec<serde_json::Value> = Vec::new();
            let out = Object::new();
            for (key, value) in [("watch", watch.into()), ("erased", to_js(&erased)?)] {
                Reflect::set(&out, &key.into(), &value).map_err(|_| JsError::new("trash failed"))?;
            }
            return Ok(out);
        }
        let root = self.auth.pass_root().map_err(pe)?;
        self.client.list_vaults(root).await.map_err(pe)?;
        let mut watch = TrashWatch::from_bytes(watch.as_deref());
        let erased = self.client.empty_old_trash(&mut watch, time, &keep).await;
        let erased: Vec<_> = erased
            .iter()
            .map(|(v, i)| serde_json::json!({"vaultId": v, "itemId": i}))
            .collect();
        let watch = Uint8Array::from(watch.to_bytes().map_err(pe)?.as_slice());
        let out = Object::new();
        for (key, value) in [("watch", watch.into()), ("erased", to_js(&erased)?)] {
            Reflect::set(&out, &key.into(), &value).map_err(|_| JsError::new("trash failed"))?;
        }
        Ok(out)
    }
}
