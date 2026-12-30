//! Item methods of `PassSession`.

use std::collections::{HashMap, VecDeque};

use beebeeb_pass::PassError;
use beebeeb_pass::TransportError;
use beebeeb_pass::access::PassState;
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::entry_guard::{guard_write, is_protected, keep_entries_out};
use beebeeb_pass::merge::{MergePolicy, merge_items};
use beebeeb_pass::model::{Item, key_entry_protected};
use beebeeb_pass::trash::{TrashTime, TrashWatch};
use beebeeb_pass_import::{Action, Skipped, plan};
use js_sys::{Object, Reflect, Uint8Array};
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::entry::item_json;
use crate::session::{PassSession, item_from_js, now_ms, pe, to_js, uuid};
use crate::tools::{parse_import, preview_json};

/// So many refusals in a row and an import stops waiting (`beebeeb_pass::patient` ends there too).
const MAX_REFUSALS: u32 = 6;

/// Seconds the body of a 429 asks to wait: `beebeeb_pass::patient::retry_after`, which is not built for wasm (it blocks a thread).
fn retry_after(body: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("retry_after").and_then(serde_json::Value::as_u64))
        .unwrap_or(60)
        .clamp(1, 300)
}

/// An import: what is still to be written and what was done so far. It is kept in the session when the server says
/// "too many" (`importContinue`). It holds items in the clear, so it lives only there, where a lock drops it
/// (`reset_client`).
pub(crate) struct ImportJob {
    id: String,
    vault: Uuid,
    left: VecDeque<Write>,
    imported: usize,
    updated: usize,
    here: usize,
    twice: usize,
    failed: Vec<serde_json::Value>,
    preview: serde_json::Value,
    refusals: u32,
}

/// One item still to be written. Its id is fixed here, so sending it again cannot make a second one.
struct Write {
    id: Uuid,
    item: Item,
    /// The copy and the revision an update was planned from; `None`: a new item.
    from: Option<(Option<Item>, u64)>,
}

impl ImportJob {
    /// Everything still to be written is left out, for `reason`.
    fn leave(&mut self, reason: &str) {
        for w in self.left.drain(..) {
            let line = serde_json::json!({"label": w.item.title, "reason": reason});
            self.failed.push(line);
        }
    }

    fn answer(&self, wait: Option<u64>) -> Result<JsValue, JsError> {
        let mut out = serde_json::json!({
            "imported": self.imported, "updated": self.updated, "here": self.here, "twice": self.twice,
            "failed": self.failed, "preview": self.preview,
        });
        if let Some(wait) = wait {
            out["wait"] = wait.into();
            out["job"] = self.id.clone().into();
        }
        to_js(&out)
    }
}

impl PassSession {
    fn take_import(&mut self, id: &str) -> Result<ImportJob, JsError> {
        self.import_job
            .take_if(|j| j.id == id)
            .ok_or_else(|| JsError::new("import_gone"))
    }

    /// Writes what is left of `job`. At the server's write limit the job stays in the session and the answer says how
    /// long to wait. A refused write leaves nothing in the cache, only the new item's key, which the next try uses.
    async fn run_import(&mut self, mut job: ImportJob) -> Result<JsValue, JsError> {
        while let Some(w) = job.left.pop_front() {
            let saved = match &w.from {
                None => {
                    let item = w.item.clone();
                    self.client.save_item(&job.vault, &w.id, item).await
                }
                // Against the copy it was planned from: what another device saves during the import is joined, not undone.
                Some((base, revision)) => {
                    let (item, base) = (w.item.clone(), base.clone());
                    let policy = MergePolicy::LastWriterWins;
                    self.client
                        .save_item_from(&job.vault, &w.id, item, base, *revision, policy)
                        .await
                }
            };
            let e = match saved {
                Ok(_) => {
                    job.refusals = 0;
                    match w.from {
                        None => job.imported += 1,
                        Some(_) => job.updated += 1,
                    }
                    continue;
                }
                Err(e) => e,
            };
            if let PassError::Transport(TransportError::Http { status: 429, body }) = &e {
                job.refusals += 1;
                let again = job.refusals < MAX_REFUSALS;
                job.left.push_front(w);
                if again {
                    let answer = job.answer(Some(retry_after(body)));
                    self.import_job = Some(job);
                    return answer;
                }
                job.leave(&e.to_string());
                break;
            }
            // The session was ended elsewhere: nothing after this item can come in, and the page has to hear it as a 401.
            if matches!(
                &e,
                PassError::Transport(TransportError::Http { status: 401, .. })
            ) {
                return Err(pe(e));
            }
            // The vault, the access to it or the plan is gone: every item after this one gets the same answer.
            if matches!(
                &e,
                PassError::UnknownVault(_)
                    | PassError::Transport(TransportError::Http {
                        status: 403 | 404,
                        ..
                    })
            ) {
                job.left.push_front(w);
                job.leave(&e.to_string());
                break;
            }
            let line = serde_json::json!({"label": w.item.title, "reason": e.to_string()});
            job.failed.push(line);
        }
        job.answer(None)
    }
}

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

    /// Writes an import into `vault_id`. Pulls first, so the vault limit holds and the items that are there are known:
    /// `beebeeb_pass_import::plan` matches the file with them. A new item gets a fresh id, one that is there gets what is
    /// new in the file (nothing is taken away), one that is the same is left alone. So a second run adds nothing twice.
    /// Returns `{imported, updated, here, twice, failed: [{label, reason}], preview}`: added, updated, there already,
    /// and left out because the file holds them twice. One failing item does not stop the rest.
    /// The Beebeeb Pass entry of a Beebeeb backup stays out, as a `failed` line, while travel mode is on, in a shared vault, when the
    /// account has one already, or when its words are for another account.
    /// `password` (optional) is the file password of a format with `needsPassword`.
    /// When the server says "too many", the answer so far also has `wait` (seconds) and `job`: call `importContinue(job)`
    /// after the wait, or `importCancel(job)`. A new import drops an earlier job.
    #[wasm_bindgen(js_name = importCommit)]
    pub async fn import_commit(
        &mut self,
        vault_id: &str,
        format: &str,
        data: &[u8],
        password: Option<String>,
    ) -> Result<JsValue, JsError> {
        self.import_job = None;
        let vid = uuid(vault_id)?;
        let stamp = now_ms();
        let mut import = parse_import(format, data, stamp, password.as_deref())?;
        let mut failed = Vec::new();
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
        let mut revisions: HashMap<Uuid, u64> = HashMap::new();
        let mut existing: Vec<(Uuid, Item)> = self
            .client
            .cache()
            .list_items(&vid)
            .map_err(pe)?
            .into_iter()
            .filter(|(_, c)| !is_protected(&c.item))
            .map(|(id, c)| {
                revisions.insert(id, c.revision);
                (id, c.item)
            })
            .collect();
        existing.sort_by_key(|(id, i)| (i.created, *id));
        // A Beebeeb Pass entry that may come in is never matched with another item: it is added as it is.
        let (entries, items): (Vec<Item>, Vec<Item>) = std::mem::take(&mut import.items)
            .into_iter()
            .partition(is_protected);
        import.items = items;
        let plan = plan(&existing, &import, true, stamp);
        let mut left = VecDeque::new();
        for action in entries.into_iter().map(Action::Add).chain(plan.actions) {
            left.push_back(match action {
                Action::Add(mut item) => {
                    item.created = stamp;
                    item.updated = stamp;
                    let id = Uuid::new_v4();
                    Write {
                        id,
                        item,
                        from: None,
                    }
                }
                Action::Update { id, item } => {
                    let base = existing.iter().find(|(e, _)| *e == id);
                    let base = base.map(|(_, i)| i.clone());
                    let revision = revisions.get(&id).copied().unwrap_or(0);
                    let from = Some((base, revision));
                    Write { id, item, from }
                }
                Action::Unchanged(_) => continue,
            });
        }
        let job = ImportJob {
            id: Uuid::new_v4().to_string(),
            vault: vid,
            left,
            imported: 0,
            updated: 0,
            here: plan.unchanged,
            twice: plan.identical_in_file,
            failed,
            preview: preview_json(&import),
            refusals: 0,
        };
        self.run_import(job).await
    }

    /// The rest of an import that the server's write limit stopped, after the `wait` of its answer. The same shape, with
    /// the counts of the whole import. Rejects `import_gone` when the job is not there any more (another import).
    #[wasm_bindgen(js_name = importContinue)]
    pub async fn import_continue(&mut self, job: &str) -> Result<JsValue, JsError> {
        let mut job = self.take_import(job)?;
        // What another device deleted or moved during the wait stays that way: an update of it is left out. Without an
        // answer nobody knows, and the writes below say why.
        if self.client.pull(&job.vault).await.is_ok() {
            let mut left = VecDeque::new();
            for w in job.left.drain(..) {
                let there = self.client.cache().get_item(&job.vault, &w.id);
                if w.from.is_some() && matches!(there, Ok(None)) {
                    job.failed.push(serde_json::json!({
                        "label": w.item.title,
                        "reason": "not imported: the item was deleted or moved on another device",
                    }));
                } else {
                    left.push_back(w);
                }
            }
            job.left = left;
        }
        // The vault may be shared, or an entry added, since the wait began: a Beebeeb Pass entry is looked at again.
        let (entries, rest): (Vec<Write>, Vec<Write>) =
            job.left.drain(..).partition(|w| is_protected(&w.item));
        job.left = rest.into();
        if !entries.is_empty() {
            let items: Vec<Item> = entries.iter().map(|w| w.item.clone()).collect();
            let root = self.auth.pass_root().map_err(pe)?;
            let auth = Some(&self.auth);
            let whys = keep_entries_out(auth, &mut self.client, root, &job.vault, &items).await;
            for (w, why) in entries.into_iter().zip(whys).rev() {
                match why {
                    None => job.left.push_front(w),
                    Some(why) => job.failed.push(serde_json::json!({
                        "label": w.item.title, "reason": format!("not imported: {why}"),
                    })),
                }
            }
        }
        self.run_import(job).await
    }

    /// Ends a waiting import. The final shape, with each item that did not come in as a `failed` line.
    #[wasm_bindgen(js_name = importCancel)]
    pub async fn import_cancel(&mut self, job: &str) -> Result<JsValue, JsError> {
        let mut job = self.take_import(job)?;
        job.leave("not imported: you stopped the import");
        job.answer(None)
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
