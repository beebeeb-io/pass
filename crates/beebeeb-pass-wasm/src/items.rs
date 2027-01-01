//! Item methods of `PassSession`.

use std::collections::{HashMap, VecDeque};

use beebeeb_pass::PassError;
use beebeeb_pass::TransportError;
use beebeeb_pass::access::PassState;
use beebeeb_pass::api::{BULK_MAX_BYTES, BULK_MAX_ITEMS, BulkRequest, PassTransport, Role};
use beebeeb_pass::cache::PassCache;
use beebeeb_pass::entry_guard::{guard_write, is_protected, keep_entries_out};
use beebeeb_pass::merge::{MergePolicy, merge_items};
use beebeeb_pass::model::{Item, key_entry_protected};
use beebeeb_pass::sync::RemoteItem;
use beebeeb_pass::trash::{TrashTime, TrashWatch};
use beebeeb_pass_import::{Action, Existing, Matcher, Skipped};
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

/// Another vault of the account gave no answer: the network dropped or the server failed (5xx). Matching
/// without it could add an item twice, so the import stops before writing anything.
fn no_answer(e: &PassError) -> bool {
    match e {
        PassError::Transport(TransportError::Network(_)) => true,
        PassError::Transport(TransportError::Http { status, .. }) => *status >= 500,
        _ => false,
    }
}

/// An import: what is still to be written and what was done so far. It is kept in the session when the server says
/// "too many" (`importContinue`). It holds items in the clear, so it lives only there, where a lock drops it
/// (`reset_client`).
pub(crate) struct ImportJob {
    id: String,
    /// The vault the import was aimed at (for the Beebeeb Pass entry check). A write carries its own vault: an
    /// item that sits in another own vault is updated there.
    vault: Uuid,
    left: VecDeque<Write>,
    imported: usize,
    updated: usize,
    here: usize,
    twice: usize,
    failed: Vec<serde_json::Value>,
    preview: serde_json::Value,
    refusals: u32,
    /// False once the server says it has no bulk route (404/405/501): the rest goes one by one.
    bulk: bool,
    /// The items this import updated, or found already the same (vault, item), since the last answer: the host refreshes
    /// their shared copies afterwards.
    updated_items: Vec<(Uuid, Uuid)>,
}

/// One item still to be written. Its id is fixed here, so sending it again cannot make a second one.
struct Write {
    vault: Uuid,
    id: Uuid,
    item: Item,
    /// The copy and the revision an update was planned from; `None`: a new item.
    from: Option<(Option<Item>, u64)>,
    /// True once a bulk answer refused it or did not line up: it goes one by one from then on.
    single: bool,
}

impl ImportJob {
    /// Everything still to be written is left out, for `reason`.
    fn leave(&mut self, reason: &str) {
        for w in self.left.drain(..) {
            let line = serde_json::json!({"label": w.item.title, "reason": reason});
            self.failed.push(line);
        }
    }

    fn answer(&mut self, wait: Option<u64>) -> Result<JsValue, JsError> {
        // Each answer names only what is new since the last one.
        let updated = std::mem::take(&mut self.updated_items);
        let mut out = serde_json::json!({
            "imported": self.imported, "updated": self.updated, "here": self.here, "twice": self.twice,
            "failed": self.failed, "preview": self.preview,
            "updated_items": updated.iter()
                .map(|(vault, id)| serde_json::json!([vault.to_string(), id.to_string()]))
                .collect::<Vec<_>>(),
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

    /// Whether a write may join a bulk batch: never the Beebeeb Pass entry, and an update only while the
    /// cached revision is the one it was planned from.
    fn can_bulk(&self, w: &Write) -> bool {
        if w.single || is_protected(&w.item) {
            return false;
        }
        match &w.from {
            None => true,
            Some((_, rev)) => matches!(
                self.client.cache().get_item(&w.vault, &w.id),
                Ok(Some(c)) if c.revision == *rev
            ),
        }
    }

    /// Before an update is written: the item's own key, learned from the server as the iPhone learns it before a save.
    /// A session that only listed, or came from a copy that did not say which rows hold their own key, does not have
    /// it yet; writing without it would give the item a new key, and the people it is shared with could not open the
    /// next copy.
    async fn learn_update_key(
        &mut self,
        vault: &Uuid,
        item: &Uuid,
        base: u64,
    ) -> Result<(), PassError> {
        if self.client.item_key(vault, item).is_some() {
            return Ok(());
        }
        if base > 0 {
            return self.client.learn_key(vault, item, base).await;
        }
        let held = self.client.cache().vault_revision(vault)?;
        self.client.cache_mut().set_vault_revision(vault, 0)?;
        match self.client.pull(vault).await {
            // No answer: the write would not get one either.
            Err(e @ PassError::Transport(_)) => {
                self.client.cache_mut().set_vault_revision(vault, held)?;
                Err(e)
            }
            // Another item of the vault that does not open is no reason to refuse this save.
            _ => Ok(()),
        }
    }

    /// The answer of a list, without the items this version can't read and with their number.
    pub(crate) fn list_to_js(
        &self,
        vault: &Uuid,
        revision: u64,
        mut rows: Vec<RemoteItem>,
    ) -> Result<JsValue, JsError> {
        rows.retain(|r| !r.is_unread());
        let items = self.rows_to_js(vault, &rows)?;
        let mut answer = serde_json::json!({"revision": revision, "items": items});
        let unread = self.client.unread(vault);
        if unread > 0 {
            answer["unread"] = unread.into();
        }
        to_js(&answer)
    }

    /// Writes what is left of `job`. At the server's write limit the job stays in the session and the answer says how
    /// long to wait. A refused write leaves nothing in the cache, only the new item's key, which the next try uses.
    /// Writes going to one vault go in bulk batches when the server has the route; the rest one by one as before.
    async fn run_import(&mut self, mut job: ImportJob) -> Result<JsValue, JsError> {
        // Learn the item's own key for every update before anything is written.
        let updates: Vec<(Uuid, Uuid, u64)> = job
            .left
            .iter()
            .filter_map(|w| match &w.from {
                Some((_, rev)) if self.client.item_key(&w.vault, &w.id).is_none() => {
                    Some((w.vault, w.id, *rev))
                }
                _ => None,
            })
            .collect();
        // Many updates of one vault: one full listing teaches all their keys.
        let mut per_vault: HashMap<Uuid, usize> = HashMap::new();
        for (v, _, _) in &updates {
            *per_vault.entry(*v).or_default() += 1;
        }
        let mut listed: Vec<Uuid> = Vec::new();
        for (v, n) in per_vault {
            if n <= 3 {
                continue;
            }
            let held = self.client.cache().vault_revision(&v).map_err(pe)?;
            let cache = self.client.cache_mut();
            cache.set_vault_revision(&v, 0).map_err(pe)?;
            match self.client.pull(&v).await {
                Ok(_) => listed.push(v),
                // Not listed: the loop below asks per item, and says why when that fails too.
                Err(_) => {
                    let cache = self.client.cache_mut();
                    cache.set_vault_revision(&v, held).map_err(pe)?;
                }
            }
        }
        let mut unkeyed: Vec<((Uuid, Uuid), String)> = Vec::new();
        for (vault, id, rev) in updates {
            if listed.contains(&vault) {
                continue;
            }
            let Err(e) = self.learn_update_key(&vault, &id, rev).await else {
                continue;
            };
            // The server's write limit or a lost session: the same answers as for a write below.
            if let PassError::Transport(TransportError::Http { status: 429, body }) = &e {
                job.refusals += 1;
                if job.refusals < MAX_REFUSALS {
                    let answer = job.answer(Some(retry_after(body)));
                    self.import_job = Some(job);
                    return answer;
                }
                job.leave(&e.to_string());
                return job.answer(None);
            }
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
                job.leave(&e.to_string());
                return job.answer(None);
            }
            unkeyed.push(((vault, id), e.to_string()));
        }
        if !unkeyed.is_empty() {
            let mut left = VecDeque::new();
            for w in job.left.drain(..) {
                match unkeyed.iter().find(|((v, i), _)| *v == w.vault && *i == w.id) {
                    Some((_, why)) => job
                        .failed
                        .push(serde_json::json!({"label": w.item.title, "reason": why})),
                    None => left.push_back(w),
                }
            }
            job.left = left;
        }
        let mut force_single = 0usize;
        while !job.left.is_empty() {
            let take_bulk = job.bulk
                && force_single == 0
                && job.left.front().is_some_and(|w| self.can_bulk(w));
            if take_bulk {
                let batch_vault = job.left.front().map(|w| w.vault).unwrap();
                let mut entries = Vec::new();
                let mut batch: Vec<Write> = Vec::new();
                let mut size = 16usize;
                while batch.len() < BULK_MAX_ITEMS {
                    let fits = job
                        .left
                        .front()
                        .is_some_and(|w| w.vault == batch_vault && self.can_bulk(w));
                    if !fits {
                        break;
                    }
                    let w = job.left.pop_front().unwrap();
                    match self.client.bulk_entry(&w.vault, &w.id, &w.item) {
                        Ok(entry) => {
                            let n = entry.ciphertext.len() + 96;
                            if !batch.is_empty() && size + n > BULK_MAX_BYTES {
                                job.left.push_front(w);
                                break;
                            }
                            size += n;
                            entries.push(entry);
                            batch.push(w);
                        }
                        Err(e) => {
                            let line =
                                serde_json::json!({"label": w.item.title, "reason": e.to_string()});
                            job.failed.push(line);
                        }
                    }
                }
                if batch.is_empty() {
                    continue;
                }
                let reply = self
                    .client
                    .transport()
                    .put_items_bulk(&batch_vault, &BulkRequest { items: entries })
                    .await;
                match reply {
                    Ok(resp) => {
                        let mut results = resp.results.into_iter();
                        let mut redo: Vec<Write> = Vec::new();
                        let mut misaligned = false;
                        for w in batch {
                            if misaligned {
                                redo.push(w);
                                continue;
                            }
                            match results.next() {
                                Some(x) if x.id == w.id => {
                                    if matches!(
                                        x.status.as_str(),
                                        "created" | "updated" | "unchanged"
                                    ) {
                                        match self.client.bulk_saved(
                                            &w.vault,
                                            &w.id,
                                            w.item.clone(),
                                            x.revision.unwrap_or(0),
                                        ) {
                                            Ok(()) => {
                                                job.refusals = 0;
                                                match w.from {
                                                    None => job.imported += 1,
                                                    Some(_) => {
                                                        job.updated += 1;
                                                        job.updated_items.push((w.vault, w.id));
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let line = serde_json::json!({
                                                    "label": w.item.title, "reason": e.to_string(),
                                                });
                                                job.failed.push(line);
                                            }
                                        }
                                    } else if x.error.as_deref() == Some("revision_conflict") {
                                        redo.push(w);
                                    } else if x.error.as_deref() == Some("limit_reached") {
                                        let line = serde_json::json!({
                                            "label": w.item.title,
                                            "reason": "limit exceeded: this vault is full",
                                        });
                                        job.failed.push(line);
                                    } else {
                                        let why = x.error.unwrap_or(x.status);
                                        let line = serde_json::json!({
                                            "label": w.item.title,
                                            "reason": format!("not imported: {why}"),
                                        });
                                        job.failed.push(line);
                                    }
                                }
                                _ => {
                                    misaligned = true;
                                    redo.push(w);
                                }
                            }
                        }
                        if !redo.is_empty() {
                            force_single = redo.len();
                            for mut w in redo.into_iter().rev() {
                                w.single = true;
                                job.left.push_front(w);
                            }
                        }
                    }
                    Err(TransportError::Http { status: 429, body }) => {
                        job.refusals += 1;
                        let again = job.refusals < MAX_REFUSALS;
                        for w in batch.into_iter().rev() {
                            job.left.push_front(w);
                        }
                        if again {
                            let answer = job.answer(Some(retry_after(&body)));
                            self.import_job = Some(job);
                            return answer;
                        }
                        job.leave(&format!("http 429: {body}"));
                        break;
                    }
                    Err(TransportError::Http { status: 401, body }) => {
                        return Err(pe(PassError::Transport(TransportError::Http {
                            status: 401,
                            body,
                        })));
                    }
                    Err(TransportError::Http { status: 404, body }) => {
                        let listed = match self.auth.pass_root() {
                            Ok(root) => self
                                .client
                                .list_vaults(root)
                                .await
                                .ok()
                                .map(|vs| vs.iter().any(|v| v.id == batch_vault)),
                            Err(_) => None,
                        };
                        for w in batch.into_iter().rev() {
                            job.left.push_front(w);
                        }
                        match listed {
                            Some(false) => {
                                job.leave(&format!("http 404: {body}"));
                                break;
                            }
                            // An older server has no bulk route; the vault is there (or could not be checked).
                            Some(true) | None => job.bulk = false,
                        }
                    }
                    Err(TransportError::Http { status: 403, body }) => {
                        for w in batch.into_iter().rev() {
                            job.left.push_front(w);
                        }
                        job.leave(&format!("http 403: {body}"));
                        break;
                    }
                    Err(TransportError::Http {
                        status: 405 | 501, ..
                    }) => {
                        job.bulk = false;
                        for w in batch.into_iter().rev() {
                            job.left.push_front(w);
                        }
                    }
                    Err(_) => {
                        // A 5xx, a dropped connection or anything else: some entries may have landed. Send
                        // these one by one; a landed one comes back as a conflict and joins.
                        force_single = batch.len();
                        for mut w in batch.into_iter().rev() {
                            w.single = true;
                            job.left.push_front(w);
                        }
                    }
                }
                continue;
            }
            let Some(w) = job.left.pop_front() else {
                break;
            };
            if force_single > 0 {
                force_single -= 1;
            }
            let saved = match &w.from {
                None => {
                    let item = w.item.clone();
                    self.client.save_item(&w.vault, &w.id, item).await
                }
                // Against the copy it was planned from: what another device saves during the import is joined, not undone.
                Some((base, revision)) => {
                    let (item, base) = (w.item.clone(), base.clone());
                    let policy = MergePolicy::LastWriterWins;
                    self.client
                        .save_item_from(&w.vault, &w.id, item, base, *revision, policy)
                        .await
                }
            };
            let e = match saved {
                Ok(_) => {
                    job.refusals = 0;
                    match w.from {
                        None => job.imported += 1,
                        Some(_) => {
                            job.updated += 1;
                            job.updated_items.push((w.vault, w.id));
                        }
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
    /// Stateless pull since `since`. Returns `{revision, items: [{id, revision, deleted, item?}], unread?}`: `unread` is how
    /// many live items of the vault this version can't read, and is not there when there are none.
    /// The session cache is untouched (shared borrow only, so it can run beside an upload); `cacheFetched` mirrors a full
    /// answer into it for the offline snapshot, and `syncVault` is the cached, incremental pull.
    /// The Beebeeb Pass entry comes withheld and with type `account`; so does every other item answer of this session.
    #[wasm_bindgen(js_name = pullItems)]
    pub async fn pull_items(&self, vault_id: &str, since: f64) -> Result<JsValue, JsError> {
        let vid = uuid(vault_id)?;
        let (revision, mut items) = self
            .client
            .fetch_since(&vid, since as u64)
            .await
            .map_err(pe)?;
        if since == 0.0 && items.iter().any(RemoteItem::is_unread) {
            items.extend(self.client.held_unread(&vid).map_err(pe)?);
        }
        self.list_to_js(&vid, revision, items)
    }

    /// Cached pull since `since`: the session cache keeps what it reads (a later pull only fetches changes), and the
    /// JSON is the same as `pullItems`. Offline it gives what is held here.
    #[wasm_bindgen(js_name = pullRows)]
    pub async fn pull_rows(&mut self, vault_id: &str, since: f64) -> Result<JsValue, JsError> {
        let vid = uuid(vault_id)?;
        let (revision, items) = self
            .client
            .pull_rows(&vid, since as u64)
            .await
            .map_err(pe)?;
        self.list_to_js(&vid, revision, items)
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
                Ok(RemoteItem {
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
        &mut self,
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
            .put_kept(&vid, &iid, item.clone(), base)
            .await
            .map_err(pe)?;
        self.keep_entry(&vid, &iid, rev, &item);
        Ok(rev as f64)
    }

    /// Deletes an item for good. The Beebeeb Pass entry is refused (`key_entry_protected`).
    #[wasm_bindgen(js_name = deleteItem)]
    pub async fn delete_item(
        &mut self,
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
        self.client.deleted(&vid, &iid, rev).map_err(pe)?;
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
    /// The items of the account's other own vaults are matched too: an item an earlier import put in another vault is
    /// updated there, never added again.
    /// Returns `{imported, updated, here, twice, failed: [{label, reason}], preview}`: added, updated, there already,
    /// and left out because the file holds them twice. One failing item does not stop the rest.
    /// The Beebeeb Pass entry of a Beebeeb backup stays out, as a `failed` line, while travel mode is on, in a shared vault, when the
    /// account has one already, or when its words are for another account.
    /// `password` (optional) is the file password of a format with `needsPassword`.
    /// When another own vault cannot be read (network or 5xx), rejects with `other_vault_unread` and writes nothing.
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
        let root = self.auth.pass_root().map_err(pe)?;
        let entries: Vec<Item> = import.key_entries().cloned().collect();
        if !entries.is_empty() {
            let auth = Some(&self.auth);
            let why = keep_entries_out(auth, &mut self.client, root, &vid, &entries).await;
            let left = import.leave_key_entries(&why);
            let line = |s: Skipped| serde_json::json!({"label": s.label, "reason": s.reason, "kept": s.kept});
            failed.extend(left.into_iter().map(line));
        }
        let listed = match self.client.list_vaults(root).await {
            Ok(l) => l,
            Err(e) => {
                if no_answer(&e) {
                    return Err(JsError::new("other_vault_unread"));
                }
                return Err(pe(e));
            }
        };
        let mut vaults: Vec<Uuid> = vec![vid];
        for v in listed.iter().filter(|v| v.role == Role::Owner) {
            if !vaults.contains(&v.id) {
                vaults.push(v.id);
            }
        }
        let mut pool: Vec<Existing> = Vec::new();
        let mut revisions: HashMap<(Uuid, Uuid), u64> = HashMap::new();
        let mut bases: HashMap<(Uuid, Uuid), Item> = HashMap::new();
        for v in vaults {
            match self.client.pull(&v).await {
                Ok(_) => {}
                Err(e) => {
                    if v == vid {
                        return Err(pe(e));
                    }
                    if no_answer(&e) {
                        return Err(JsError::new("other_vault_unread"));
                    }
                    if matches!(
                        &e,
                        PassError::Transport(TransportError::Http {
                            status: 401 | 429,
                            ..
                        })
                    ) {
                        return Err(pe(e));
                    }
                    // A vault that does not open here (no key, gone, no access) is left out.
                    continue;
                }
            }
            let mut rows: Vec<(Uuid, Item)> = self
                .client
                .cache()
                .list_items(&v)
                .map_err(pe)?
                .into_iter()
                // What is held of an item this version can't read takes no update: the import makes a new one.
                .filter(|(id, c)| !is_protected(&c.item) && !self.client.is_unread(&v, id))
                .map(|(id, c)| {
                    revisions.insert((v, id), c.revision);
                    (id, c.item)
                })
                .collect();
            rows.sort_by_key(|(id, i)| (i.created, *id));
            for (id, item) in rows {
                bases.insert((v, id), item.clone());
                pool.push((v, id, item));
            }
        }
        // Oldest first, across every vault: "the first match" is the first in the pool.
        pool.sort_by_key(|(v, id, item)| (item.created, *id, *v));
        // A Beebeeb Pass entry that may come in is never matched with another item: it is added as it is.
        let (entries, items): (Vec<Item>, Vec<Item>) = std::mem::take(&mut import.items)
            .into_iter()
            .partition(is_protected);
        import.items = items;
        let mut matcher = Matcher::new(pool);
        let plan = matcher.plan(&vid, &import.items, true, stamp);
        let mut left = VecDeque::new();
        let mut updated_items: Vec<(Uuid, Uuid)> = Vec::new();
        for action in entries.into_iter().map(Action::Add).chain(plan.actions) {
            left.push_back(match action {
                Action::Add(mut item) => {
                    item.created = stamp;
                    item.updated = stamp;
                    let id = Uuid::new_v4();
                    Write {
                        vault: vid,
                        id,
                        item,
                        from: None,
                        single: false,
                    }
                }
                Action::Update { id, item } => {
                    let vault = matcher.vault_of(&id).unwrap_or(vid);
                    let base = bases.get(&(vault, id)).cloned();
                    let revision = revisions.get(&(vault, id)).copied().unwrap_or(0);
                    let from = Some((base, revision));
                    Write {
                        vault,
                        id,
                        item,
                        from,
                        single: false,
                    }
                }
                // An import that a lock cut off may have written it without refreshing its shared copies.
                Action::Unchanged(id) => {
                    updated_items.push((matcher.vault_of(&id).unwrap_or(vid), id));
                    continue;
                }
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
            bulk: true,
            updated_items,
        };
        self.run_import(job).await
    }

    /// The rest of an import that the server's write limit stopped, after the `wait` of its answer. The same shape, with
    /// the counts of the whole import. Rejects `import_gone` when the job is not there any more (another import).
    #[wasm_bindgen(js_name = importContinue)]
    pub async fn import_continue(&mut self, job: &str) -> Result<JsValue, JsError> {
        let mut job = self.take_import(job)?;
        // What another device deleted or moved during the wait stays that way: an update of it is left out. Without an
        // answer nobody knows, and the writes below say why. Every vault that still has writes is pulled.
        let mut vaults: Vec<Uuid> = Vec::new();
        for w in &job.left {
            if !vaults.contains(&w.vault) {
                vaults.push(w.vault);
            }
        }
        let mut pulled: Vec<Uuid> = Vec::new();
        for v in vaults {
            if self.client.pull(&v).await.is_ok() {
                pulled.push(v);
            }
        }
        if !pulled.is_empty() {
            let mut left = VecDeque::new();
            for w in job.left.drain(..) {
                let there = self.client.cache().get_item(&w.vault, &w.id);
                if w.from.is_some() && pulled.contains(&w.vault) && matches!(there, Ok(None)) {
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
