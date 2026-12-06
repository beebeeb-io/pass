//! On-device store: a `PassTransport` on a `LocalBackend` with the server's revision, tombstone, history and
//! attachment rules, so `SyncClient` behaves the same. Only ciphertext is ever stored.
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::*;
use crate::envelope::MAX_CIPHERTEXT;
use crate::error::{PassError, TransportError};
use crate::sync::MAX_ITEMS_PER_VAULT;

#[allow(async_fn_in_trait)]
pub trait LocalBackend {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError>;
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError>; // atomic replace
    async fn remove(&self, name: &str) -> Result<(), PassError>; // absent = Ok
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError>;
}

pub const STORE_FILE: &str = "store.json";
pub const ATT_PREFIX: &str = "att/";
pub const HISTORY_KEEP: usize = 20;

#[derive(Clone, Default)]
pub struct MemoryBackend(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl MemoryBackend {
    fn map(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, Vec<u8>>>, PassError> {
        self.0
            .lock()
            .map_err(|_| PassError::Cache("memory backend poisoned".into()))
    }
}

impl LocalBackend for MemoryBackend {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError> {
        Ok(self.map()?.get(name).cloned())
    }
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError> {
        self.map()?.insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    async fn remove(&self, name: &str) -> Result<(), PassError> {
        self.map()?.remove(name);
        Ok(())
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
        Ok(self
            .map()?
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect())
    }
}

const STORE_V: u32 = 1;
/// Same window as the server: a frame is at most 4 MiB plus the AEAD overhead.
const MAX_CHUNK_BYTES: usize = 4 * 1024 * 1024 + 28;
const MAX_CHUNKS: u32 = 8192;

#[derive(Serialize, Deserialize)]
struct StoredItem {
    revision: u64,
    deleted: bool,
    /// Standard base64 of the sealed item; empty for a tombstone.
    #[serde(default)]
    ciphertext: String,
}

#[derive(Serialize, Deserialize)]
struct StoredVault {
    row: VaultRow,
    /// Item revision counter: rises on every write in this vault.
    revision: u64,
    items: BTreeMap<Uuid, StoredItem>,
    #[serde(default)]
    history: BTreeMap<Uuid, Vec<HistoryRow>>,
    /// Sealed last-use blob (base64), outside the item revisions and history; empty = none.
    #[serde(default)]
    usage: String,
    /// Bumps on every `usage_put`; a put with another expected version conflicts.
    #[serde(default)]
    usage_version: u64,
}

#[derive(Serialize, Deserialize)]
struct StoreFile {
    v: u32,
    vaults: Vec<StoredVault>,
}

struct State {
    vaults: BTreeMap<Uuid, StoredVault>,
    /// Bumped by every mutation; `persist` re-writes if it moved while a write was in flight.
    seq: u64,
    /// Open batches: while above zero, mutations stay in memory and `dirty` records that a flush is owed.
    batch: u32,
    dirty: bool,
    /// Set when a re-read after a failed write could not read the file: memory may differ from the disk,
    /// so every later write fails until the store is reopened.
    broken: bool,
}

/// Minimal async mutex (no runtime dependency): serialises the write-then-reload sequences.
#[derive(Default)]
struct Gate(Mutex<(bool, Vec<Waker>)>);

struct GateGuard<'a>(&'a Gate);

struct Acquire<'a>(&'a Gate);

impl<'a> Future for Acquire<'a> {
    type Output = GateGuard<'a>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut g = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 {
            g.1.push(cx.waker().clone());
            Poll::Pending
        } else {
            g.0 = true;
            Poll::Ready(GateGuard(self.0))
        }
    }
}

impl Gate {
    fn lock(&self) -> Acquire<'_> {
        Acquire(self)
    }
}

impl Drop for GateGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        g.0 = false;
        for w in g.1.drain(..) {
            w.wake();
        }
    }
}

#[derive(Serialize, Deserialize)]
struct AttMeta {
    vault: Uuid,
    item: Uuid,
    stored_size: u64,
    chunks: u32,
    complete: bool,
}

pub struct LocalTransport<B: LocalBackend> {
    backend: B,
    state: Mutex<State>,
    gate: Gate,
}

fn http(status: u16, body: &str) -> TransportError {
    TransportError::Http {
        status,
        body: body.into(),
    }
}
fn io(e: PassError) -> TransportError {
    http(500, &format!("local store: {e}"))
}
fn now_secs() -> i64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        0
    }
}
fn not_found() -> TransportError {
    http(404, "not found")
}

fn meta_name(aid: &str) -> String {
    format!("{ATT_PREFIX}{aid}/meta")
}
fn frame_name(aid: &str, index: u32) -> String {
    format!("{ATT_PREFIX}{aid}/{index}")
}
fn valid_aid(aid: &str) -> Result<(), TransportError> {
    if aid.is_empty() || aid.contains(['/', '\\', '.']) {
        return Err(http(400, "bad attachment id"));
    }
    Ok(())
}

impl<B: LocalBackend> LocalTransport<B> {
    pub async fn open(backend: B) -> Result<Self, PassError> {
        let vaults = match backend.read(STORE_FILE).await? {
            None => BTreeMap::new(),
            Some(bytes) => {
                let f: StoreFile = serde_json::from_slice(&bytes)
                    .map_err(|e| PassError::Format(format!("local store: {e}")))?;
                if f.v != STORE_V {
                    return Err(PassError::Format(format!("local store version {}", f.v)));
                }
                f.vaults.into_iter().map(|v| (v.row.id, v)).collect()
            }
        };
        Ok(Self {
            backend,
            state: Mutex::new(State {
                vaults,
                seq: 0,
                batch: 0,
                dirty: false,
                broken: false,
            }),
            gate: Gate::default(),
        })
    }
    pub fn backend(&self) -> &B {
        &self.backend
    }

    fn st(&self) -> Result<std::sync::MutexGuard<'_, State>, TransportError> {
        self.state
            .lock()
            .map_err(|_| http(500, "local store poisoned"))
    }

    pub fn stored_ciphertext(&self, vault_id: &Uuid, item_id: &Uuid) -> Option<Vec<u8>> {
        let st = self.state.lock().ok()?;
        let it = st.vaults.get(vault_id)?.items.get(item_id)?;
        if it.deleted {
            return None;
        }
        unb64(&it.ciphertext).ok()
    }
    pub fn vault_ids(&self) -> Vec<Uuid> {
        self.state
            .lock()
            .map(|s| s.vaults.keys().copied().collect())
            .unwrap_or_default()
    }

    /// Writes the current state through the backend. The lock is never held across the await; if another
    /// mutation landed meanwhile the newest state is written again, so an older write never wins.
    /// Persist, and on failure restore the disk state, all under one gate hold so no other write can
    /// land between the failed write and the re-read.
    async fn persist_or_reload(&self) -> Result<(), TransportError> {
        let _gate = self.gate.lock().await;
        if let Err(e) = self.persist_locked().await {
            self.reload().await;
            return Err(e);
        }
        Ok(())
    }

    async fn persist_locked(&self) -> Result<(), TransportError> {
        loop {
            let (bytes, g) = {
                let st = self.st()?;
                if st.broken {
                    return Err(http(
                        500,
                        "local store: unreadable after a failed write, reopen",
                    ));
                }
                let f = StoreFile {
                    v: STORE_V,
                    vaults: st.vaults.values().map(clone_vault).collect(),
                };
                (
                    serde_json::to_vec(&f).map_err(|e| http(500, &e.to_string()))?,
                    st.seq,
                )
            };
            self.backend.write(STORE_FILE, &bytes).await.map_err(io)?;
            if self.st()?.seq == g {
                return Ok(());
            }
        }
    }

    /// Re-reads the store after a failed write so memory never runs ahead of the disk.
    async fn reload(&self) {
        match self.backend.read(STORE_FILE).await {
            Ok(Some(bytes)) => match serde_json::from_slice::<StoreFile>(&bytes) {
                Ok(f) => {
                    if let Ok(mut st) = self.st() {
                        st.vaults = f.vaults.into_iter().map(|v| (v.row.id, v)).collect();
                        st.seq += 1;
                    }
                }
                Err(_) => self.mark_broken(),
            },
            // The file is gone: the disk holds nothing.
            Ok(None) => {
                if let Ok(mut st) = self.st() {
                    st.vaults.clear();
                    st.seq += 1;
                }
            }
            // Unreadable: keep memory (the disk file is intact), refuse writes until reopened.
            Err(_) => self.mark_broken(),
        }
    }

    fn mark_broken(&self) {
        if let Ok(mut st) = self.st() {
            st.broken = true;
        }
    }

    /// Applies `f` under the lock, then persists. A failed write restores the on-disk state.
    async fn write<T>(
        &self,
        f: impl FnOnce(&mut BTreeMap<Uuid, StoredVault>) -> Result<T, TransportError>,
    ) -> Result<T, TransportError> {
        let (out, deferred) = {
            let mut st = self.st()?;
            if st.broken {
                return Err(http(
                    500,
                    "local store: unreadable after a failed write, reopen",
                ));
            }
            let out = f(&mut st.vaults)?;
            st.seq += 1;
            let deferred = st.batch > 0;
            if deferred {
                st.dirty = true;
            }
            (out, deferred)
        };
        if deferred {
            return Ok(out);
        }
        self.persist_or_reload().await?;
        Ok(out)
    }

    /// Starts a batch: writes are applied in memory and the store is written once by `commit_batch`.
    /// Nests; only the outermost commit writes. Until then the disk keeps the previous store, so a crash
    /// mid-batch loses the batch and nothing else.
    pub fn begin_batch(&self) -> Result<(), TransportError> {
        self.st()?.batch += 1;
        Ok(())
    }

    /// Ends a batch; the outermost call writes the store once (atomic replace) if anything changed.
    /// A failed write rolls memory back to the disk state.
    pub async fn commit_batch(&self) -> Result<(), TransportError> {
        let owed = {
            let mut st = self.st()?;
            st.batch = st.batch.saturating_sub(1);
            st.batch == 0 && std::mem::take(&mut st.dirty)
        };
        if owed {
            self.persist_or_reload().await?;
        }
        Ok(())
    }

    /// Drops every open batch and restores the on-disk state.
    pub async fn abort_batch(&self) {
        if let Ok(mut st) = self.st() {
            st.batch = 0;
            st.dirty = false;
        }
        let _gate = self.gate.lock().await;
        self.reload().await;
    }

    /// Removes the store and `att/*`, never `root.json`.
    pub async fn wipe(&self) -> Result<(), PassError> {
        {
            let mut st = self
                .state
                .lock()
                .map_err(|_| PassError::Cache("local store poisoned".into()))?;
            st.vaults.clear();
            st.seq += 1;
        }
        self.backend.remove(STORE_FILE).await?;
        for name in self.backend.list(ATT_PREFIX).await? {
            self.backend.remove(&name).await?;
        }
        Ok(())
    }

    async fn att_meta(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        aid: &str,
    ) -> Result<AttMeta, TransportError> {
        valid_aid(aid).map_err(|_| not_found())?;
        let bytes = self
            .backend
            .read(&meta_name(aid))
            .await
            .map_err(io)?
            .ok_or_else(not_found)?;
        let m: AttMeta = serde_json::from_slice(&bytes).map_err(|e| http(500, &e.to_string()))?;
        if m.vault != *vault_id || m.item != *item_id {
            return Err(not_found());
        }
        Ok(m)
    }

    async fn remove_att(&self, aid: &str) -> Result<(), TransportError> {
        for name in self
            .backend
            .list(&format!("{ATT_PREFIX}{aid}/"))
            .await
            .map_err(io)?
        {
            self.backend.remove(&name).await.map_err(io)?;
        }
        Ok(())
    }
}

fn clone_vault(v: &StoredVault) -> StoredVault {
    StoredVault {
        row: v.row.clone(),
        revision: v.revision,
        items: v
            .items
            .iter()
            .map(|(k, i)| {
                (
                    *k,
                    StoredItem {
                        revision: i.revision,
                        deleted: i.deleted,
                        ciphertext: i.ciphertext.clone(),
                    },
                )
            })
            .collect(),
        history: v.history.clone(),
        usage: v.usage.clone(),
        usage_version: v.usage_version,
    }
}

fn vault_mut<'a>(
    m: &'a mut BTreeMap<Uuid, StoredVault>,
    id: &Uuid,
) -> Result<&'a mut StoredVault, TransportError> {
    m.get_mut(id).ok_or_else(not_found)
}

/// Copies the live item's ciphertext into history (newest first, `HISTORY_KEEP` kept).
fn record_current(v: &mut StoredVault, item_id: &Uuid) {
    let Some(cur) = v.items.get(item_id).filter(|i| !i.deleted) else {
        return;
    };
    let row = HistoryRow {
        revision: cur.revision,
        ciphertext: cur.ciphertext.clone(),
        created_at: now_secs(),
    };
    let h = v.history.entry(*item_id).or_default();
    if h.iter().any(|r| r.revision == row.revision) {
        return;
    }
    h.insert(0, row);
    h.truncate(HISTORY_KEEP);
}

impl<B: LocalBackend> PassTransport for LocalTransport<B> {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        let st = self.st()?;
        Ok(VaultList {
            vaults: st.vaults.values().map(|v| v.row.clone()).collect(),
        })
    }

    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        let b = b.clone();
        self.write(move |m| {
            if m.contains_key(&b.id) {
                return Err(TransportError::Conflict {
                    current_revision: 0,
                });
            }
            m.insert(
                b.id,
                StoredVault {
                    row: VaultRow {
                        id: b.id,
                        role: Role::Owner,
                        wrapped_key: b.wrapped_key,
                        encrypted_meta: b.encrypted_meta,
                        revision: 1,
                    },
                    revision: 1,
                    items: BTreeMap::new(),
                    history: BTreeMap::new(),
                    usage: String::new(),
                    usage_version: 0,
                },
            );
            Ok(1)
        })
        .await
    }

    async fn usage_get(&self, vault_id: &Uuid) -> Result<UsageBlob, TransportError> {
        let st = self.st()?;
        let v = st.vaults.get(vault_id).ok_or_else(not_found)?;
        Ok(UsageBlob {
            blob: (!v.usage.is_empty()).then(|| v.usage.clone()),
            version: v.usage_version,
        })
    }

    async fn usage_put(
        &self,
        vault_id: &Uuid,
        sealed_b64: &str,
        expected_version: u64,
    ) -> Result<u64, TransportError> {
        self.write(|m| {
            let v = vault_mut(m, vault_id)?;
            if v.usage_version != expected_version {
                return Err(TransportError::Conflict {
                    current_revision: v.usage_version,
                });
            }
            v.usage = sealed_b64.to_string();
            v.usage_version += 1;
            Ok(v.usage_version)
        })
        .await
    }

    async fn update_vault(&self, id: &Uuid, b: &UpdateVault) -> Result<u64, TransportError> {
        self.write(|m| {
            let v = vault_mut(m, id)?;
            if b.base_revision != v.row.revision {
                return Err(TransportError::Conflict {
                    current_revision: v.row.revision,
                });
            }
            v.row.revision += 1;
            v.row.encrypted_meta = b.encrypted_meta.clone();
            v.revision += 1;
            Ok(v.row.revision)
        })
        .await
    }

    async fn list_items(
        &self,
        vault_id: &Uuid,
        since: u64,
    ) -> Result<ItemsResponse, TransportError> {
        let st = self.st()?;
        let v = st.vaults.get(vault_id).ok_or_else(not_found)?;
        Ok(ItemsResponse {
            items: v
                .items
                .iter()
                .filter(|(_, i)| i.revision > since)
                .map(|(id, i)| ItemRow {
                    id: *id,
                    revision: i.revision,
                    deleted: i.deleted,
                    ciphertext: (!i.deleted).then(|| i.ciphertext.clone()),
                })
                .collect(),
            revision: v.revision,
        })
    }

    async fn put_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        body: &PutItem,
    ) -> Result<u64, TransportError> {
        let len = unb64(&body.ciphertext)
            .map_err(|_| http(400, "bad ciphertext"))?
            .len();
        if len > MAX_CIPHERTEXT {
            return Err(http(413, "ciphertext too large"));
        }
        self.write(|m| {
            let v = vault_mut(m, vault_id)?;
            let next = v.revision + 1;
            match v.items.get(item_id) {
                Some(cur) if !cur.deleted => {
                    if body.base_revision != cur.revision {
                        return Err(TransportError::Conflict {
                            current_revision: cur.revision,
                        });
                    }
                    record_current(v, item_id);
                }
                other => {
                    let expected = other.map(|t| t.revision).unwrap_or(0);
                    if body.base_revision != expected {
                        return Err(TransportError::Conflict {
                            current_revision: expected,
                        });
                    }
                    let live = v.items.values().filter(|i| !i.deleted).count();
                    if live >= MAX_ITEMS_PER_VAULT {
                        return Err(http(400, "item limit reached"));
                    }
                }
            }
            v.items.insert(
                *item_id,
                StoredItem {
                    revision: next,
                    deleted: false,
                    ciphertext: body.ciphertext.clone(),
                },
            );
            v.revision = next;
            Ok(next)
        })
        .await
    }

    async fn delete_item(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<u64, TransportError> {
        self.write(|m| {
            let v = vault_mut(m, vault_id)?;
            let cur = v
                .items
                .get(item_id)
                .filter(|i| !i.deleted)
                .map(|i| i.revision)
                .ok_or_else(not_found)?;
            if base_revision != cur {
                return Err(TransportError::Conflict {
                    current_revision: cur,
                });
            }
            record_current(v, item_id);
            let next = v.revision + 1;
            v.items.insert(
                *item_id,
                StoredItem {
                    revision: next,
                    deleted: true,
                    ciphertext: String::new(),
                },
            );
            v.revision = next;
            Ok(next)
        })
        .await
    }

    async fn item_history(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
    ) -> Result<HistoryResponse, TransportError> {
        let st = self.st()?;
        let v = st.vaults.get(vault_id).ok_or_else(not_found)?;
        Ok(HistoryResponse {
            revisions: v.history.get(item_id).cloned().unwrap_or_default(),
        })
    }

    async fn delete_vault(
        &self,
        vault_id: &Uuid,
        base_revision: u64,
    ) -> Result<(), TransportError> {
        self.write(|m| {
            let v = m.get(vault_id).ok_or_else(not_found)?;
            if base_revision != v.row.revision {
                return Err(TransportError::Conflict {
                    current_revision: v.row.revision,
                });
            }
            m.remove(vault_id);
            Ok(())
        })
        .await?;
        // After the store no longer lists the vault: a failure leaves orphan frames, never a dangling item.
        for name in self.backend.list(ATT_PREFIX).await.map_err(io)? {
            if !name.ends_with("/meta") {
                continue;
            }
            let Some(bytes) = self.backend.read(&name).await.map_err(io)? else {
                continue;
            };
            if let Ok(m) = serde_json::from_slice::<AttMeta>(&bytes)
                && m.vault == *vault_id
            {
                let aid = name[ATT_PREFIX.len()..name.len() - "/meta".len()].to_string();
                self.remove_att(&aid).await?;
            }
        }
        Ok(())
    }

    async fn attachment_create(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
        stored_size: u64,
        chunks: u32,
    ) -> Result<(), TransportError> {
        valid_aid(attachment_id)?;
        if !self.st()?.vaults.contains_key(vault_id) {
            return Err(not_found());
        }
        if !(1..=MAX_CHUNKS).contains(&chunks) || stored_size < 1 {
            return Err(http(400, "size and chunks do not agree"));
        }
        if self
            .backend
            .read(&meta_name(attachment_id))
            .await
            .map_err(io)?
            .is_some()
        {
            return Err(http(400, "attachment id already exists"));
        }
        let m = AttMeta {
            vault: *vault_id,
            item: *item_id,
            stored_size,
            chunks,
            complete: false,
        };
        let bytes = serde_json::to_vec(&m).map_err(|e| http(500, &e.to_string()))?;
        self.backend
            .write(&meta_name(attachment_id), &bytes)
            .await
            .map_err(io)
    }

    async fn attachment_put_chunk(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
        index: u32,
        frame: &[u8],
    ) -> Result<(), TransportError> {
        let m = self.att_meta(vault_id, item_id, attachment_id).await?;
        if m.complete {
            return Err(http(400, "attachment is already complete"));
        }
        if index >= m.chunks {
            return Err(http(400, "chunk index out of range"));
        }
        if frame.is_empty() {
            return Err(http(400, "empty chunk"));
        }
        if frame.len() > MAX_CHUNK_BYTES {
            return Err(http(413, "chunk too large"));
        }
        self.backend
            .write(&frame_name(attachment_id, index), frame)
            .await
            .map_err(io)
    }

    async fn attachment_complete(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
    ) -> Result<(), TransportError> {
        let mut m = self.att_meta(vault_id, item_id, attachment_id).await?;
        if m.complete {
            return Ok(());
        }
        let have = self
            .backend
            .list(&format!("{ATT_PREFIX}{attachment_id}/"))
            .await
            .map_err(io)?;
        for n in 0..m.chunks {
            if !have.contains(&frame_name(attachment_id, n)) {
                return Err(http(400, "a chunk is missing"));
            }
        }
        m.complete = true;
        let bytes = serde_json::to_vec(&m).map_err(|e| http(500, &e.to_string()))?;
        self.backend
            .write(&meta_name(attachment_id), &bytes)
            .await
            .map_err(io)
    }

    async fn attachment_get_chunk(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
        index: u32,
    ) -> Result<Vec<u8>, TransportError> {
        let m = self.att_meta(vault_id, item_id, attachment_id).await?;
        if index >= m.chunks {
            return Err(not_found());
        }
        self.backend
            .read(&frame_name(attachment_id, index))
            .await
            .map_err(io)?
            .ok_or_else(not_found)
    }

    async fn attachment_delete(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        attachment_id: &str,
    ) -> Result<(), TransportError> {
        match self.att_meta(vault_id, item_id, attachment_id).await {
            Ok(_) => self.remove_att(attachment_id).await,
            Err(TransportError::Http { status: 404, .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
