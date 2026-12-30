//! On-device store: a `PassTransport` on a `LocalBackend` with the server's revision, tombstone, history and
//! attachment rules, so `SyncClient` behaves the same. Only ciphertext is ever stored.
//!
//! Two processes may hold one store open (the iOS app and its AutoFill extension). Every write takes the
//! backend's cross-process lock, reads the file again when another writer changed it, applies this writer's one
//! change on top and replaces the file; every read picks up what others wrote. A put or delete made against an
//! older copy is `Conflict`, as on the server, so no writer drops another's change.
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::hash::Hasher;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::api::*;
use crate::envelope::MAX_CIPHERTEXT;
use crate::error::{PassError, TransportError};
use crate::local::ROOT_FILE;
use crate::sync::MAX_ITEMS_PER_VAULT;

#[allow(async_fn_in_trait)]
pub trait LocalBackend {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError>;
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError>; // atomic replace
    async fn remove(&self, name: &str) -> Result<(), PassError>; // absent = Ok
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError>;
    /// The lock every writer of this store holds from its read to its write, in this and any other process,
    /// until the value drops. The default is for a store that only one process opens.
    async fn lock(&self) -> Result<StoreLock, PassError> {
        Ok(StoreLock::default())
    }
    /// A cheap mark that changes with every write of the file. `None`: not known, the file is read instead.
    async fn stamp(&self, _name: &str) -> Option<String> {
        None
    }
}

/// How long a writer waits for another one. A write takes milliseconds; past this the save fails and nothing
/// is written, it never goes on without the lock.
#[cfg(not(target_arch = "wasm32"))]
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// A held store lock. The system frees it when the process that holds it dies, so a crash never leaves it taken.
#[derive(Default)]
#[must_use = "the lock is free again as soon as this drops"]
pub struct StoreLock(#[allow(dead_code)] Option<std::fs::File>);

/// The `LocalBackend::lock` of a store whose files are in `folder`: an advisory lock on `<folder>.lock`, beside
/// the folder so that listing or erasing the store never touches it. The lock file is empty and stays.
#[cfg(not(target_arch = "wasm32"))]
pub fn lock_folder(folder: &Path) -> Result<StoreLock, PassError> {
    let io = |e: std::io::Error| PassError::Cache(format!("store lock: {e}"));
    let mut name = folder.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    let path = folder.with_file_name(name);
    let open = || {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
    };
    let file = match open() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(dir) = path.parent() {
                let mut b = std::fs::DirBuilder::new();
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
                b.recursive(true).create(dir).map_err(io)?;
            }
            open().map_err(io)?
        }
        r => r.map_err(io)?,
    };
    let start = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(StoreLock(Some(file))),
            Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < LOCK_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(PassError::Cache("store lock: busy".into()));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(io(e)),
        }
    }
}

/// The `LocalBackend::stamp` of a file on disk that is always replaced, never written in place.
pub fn file_stamp(path: &Path) -> Option<String> {
    let m = std::fs::metadata(path).ok()?;
    let at = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    #[cfg(unix)]
    let id = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let id = 0u64;
    Some(format!("{id}-{}-{}", m.len(), at.as_nanos()))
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

type Vaults = BTreeMap<Uuid, StoredVault>;

/// Which file content memory was read from (or written to): its length and a hash.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Print(usize, u64);

impl Print {
    fn of(bytes: &[u8]) -> Self {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write(bytes);
        Self(bytes.len(), h.finish())
    }
}

/// The store a root file belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RootMark {
    Absent,
    Id(Uuid),
    Unreadable,
}

/// The revisions of one vault when a batch began: what the batch itself changed is what differs from these.
struct BaseVault {
    revision: u64,
    row: u64,
    usage: u64,
    items: BTreeMap<Uuid, u64>,
}

struct State {
    vaults: Vaults,
    /// Open batches: while above zero, mutations stay in memory and `dirty` records that a flush is owed.
    batch: u32,
    dirty: bool,
    base: BTreeMap<Uuid, BaseVault>,
    /// The file memory holds; `None` when there was none.
    file: Option<Print>,
    stamp: Option<String>,
    root: RootMark,
    /// A failed write could not be undone from the disk: memory may differ, so the next access reads the file again.
    resync: bool,
    /// The store was erased (here or by another process): nothing is written until it is reopened, so a session
    /// that still holds it open never brings it back.
    gone: bool,
    /// Items whose current version another writer wrote.
    foreign: BTreeSet<(Uuid, Uuid)>,
    /// Puts refused because another writer had changed the item. The merged retry keeps them in the history.
    refused: BTreeMap<(Uuid, Uuid), String>,
    /// Vaults another writer changed and this one has not listed since.
    unseen: BTreeSet<Uuid>,
    /// Per vault, revisions a batch handed out that its commit replaced: `(from, to]`.
    replaced: BTreeMap<Uuid, Vec<(u64, u64)>>,
}

impl State {
    /// Takes the store as another writer left it, and notes what that writer changed.
    fn adopt(&mut self, vaults: Vaults, file: Option<Print>, stamp: Option<String>) {
        for (vid, v) in &vaults {
            let Some(old) = self.vaults.get(vid) else {
                self.unseen.insert(*vid);
                continue;
            };
            if v.revision == old.revision {
                continue;
            }
            self.unseen.insert(*vid);
            for (id, it) in &v.items {
                if old.items.get(id).is_none_or(|o| o.revision != it.revision) {
                    self.foreign.insert((*vid, *id));
                }
            }
        }
        self.vaults = vaults;
        self.file = file;
        self.stamp = stamp;
        self.resync = false;
    }

    fn erased(&mut self) {
        self.vaults.clear();
        self.file = None;
        self.stamp = None;
        self.gone = true;
    }
}

fn parse(bytes: &[u8]) -> Result<Vaults, PassError> {
    let f: StoreFile = serde_json::from_slice(bytes)
        .map_err(|e| PassError::Format(format!("local store: {e}")))?;
    if f.v != STORE_V {
        return Err(PassError::Format(format!("local store version {}", f.v)));
    }
    Ok(f.vaults.into_iter().map(|v| (v.row.id, v)).collect())
}

fn gone() -> TransportError {
    http(410, "local store: erased, reopen")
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
        // Marks before content: a write in between shows as a change at the next access.
        let root = read_root(&backend).await?;
        let stamp = backend.stamp(STORE_FILE).await;
        let (vaults, file) = match backend.read(STORE_FILE).await? {
            None => (BTreeMap::new(), None),
            Some(bytes) => (parse(&bytes)?, Some(Print::of(&bytes))),
        };
        Ok(Self {
            backend,
            state: Mutex::new(State {
                vaults,
                batch: 0,
                dirty: false,
                base: BTreeMap::new(),
                file,
                stamp,
                root,
                resync: false,
                gone: false,
                foreign: BTreeSet::new(),
                refused: BTreeMap::new(),
                unseen: BTreeSet::new(),
                replaced: BTreeMap::new(),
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

    /// The file as it is now, for a writer that holds the store lock. Fails when the store was erased, or belongs to
    /// another root by now. Memory is left as it is.
    async fn current(&self) -> Result<Option<Vec<u8>>, TransportError> {
        let now = read_root(&self.backend).await.map_err(io)?;
        let bytes = self.backend.read(STORE_FILE).await.map_err(io)?;
        let mut st = self.st()?;
        let other_root = match (st.root, now) {
            (RootMark::Id(was), RootMark::Id(is)) => was != is,
            (RootMark::Id(_), RootMark::Absent) => true,
            _ => false,
        };
        if st.gone || other_root || (st.file.is_some() && bytes.is_none()) {
            st.erased();
            return Err(gone());
        }
        if let RootMark::Id(_) = now {
            st.root = now;
        }
        Ok(bytes)
    }

    /// Takes what other writers wrote since this store was last in step with the file. The caller holds the store
    /// lock. A damaged file is an error: memory stays, and nothing may be written over the file.
    async fn catch_up(&self) -> Result<(), TransportError> {
        let stamp = self.backend.stamp(STORE_FILE).await;
        let bytes = self.current().await?;
        let print = bytes.as_deref().map(Print::of);
        let mut st = self.st()?;
        if st.resync || st.file != print {
            let vaults = bytes.as_deref().map_or(Ok(BTreeMap::new()), parse);
            st.adopt(vaults.map_err(io)?, print, stamp);
        }
        Ok(())
    }

    /// Before a read: takes a newer file. The file is replaced in one step, so no store lock is needed. A file that
    /// cannot be read or is damaged leaves the last good copy in memory.
    async fn refresh(&self) {
        let _gate = self.gate.lock().await;
        let stamp = self.backend.stamp(STORE_FILE).await;
        let had = {
            let Ok(st) = self.st() else { return };
            if st.batch > 0 || st.gone || (!st.resync && stamp.is_some() && st.stamp == stamp) {
                return;
            }
            st.file.is_some()
        };
        match self.backend.read(STORE_FILE).await {
            Ok(Some(bytes)) => {
                let print = Some(Print::of(&bytes));
                let Ok(mut st) = self.st() else { return };
                if !st.resync && st.file == print {
                    st.stamp = stamp;
                } else if let Ok(v) = parse(&bytes) {
                    st.adopt(v, print, stamp);
                }
            }
            // Gone: asked again under the lock, so a half-done erase is waited for.
            Ok(None) if had => {
                if let Ok(_lock) = self.backend.lock().await {
                    let _ = self.current().await;
                }
            }
            _ => {}
        }
    }

    /// Writes memory to the file. The caller holds the gate and the store lock, and memory is in step but for its own
    /// change. On failure memory goes back to the disk state.
    async fn persist(&self) -> Result<(), TransportError> {
        let bytes = {
            let st = self.st()?;
            serde_json::to_vec(&StoreFile {
                v: STORE_V,
                vaults: st.vaults.values().map(clone_vault).collect(),
            })
        };
        let r = match bytes {
            Ok(bytes) => match self.backend.write(STORE_FILE, &bytes).await {
                Ok(()) => {
                    let stamp = self.backend.stamp(STORE_FILE).await;
                    let mut st = self.st()?;
                    st.file = Some(Print::of(&bytes));
                    st.stamp = stamp;
                    return Ok(());
                }
                Err(e) => io(e),
            },
            Err(e) => http(500, &e.to_string()),
        };
        self.roll_back().await;
        Err(r)
    }

    /// Memory back to what the disk holds; when that cannot be read, the next access tries again. The caller holds
    /// the store lock.
    async fn roll_back(&self) {
        if let Ok(mut st) = self.st() {
            st.resync = true;
        }
        let _ = self.catch_up().await;
    }

    /// Applies `f` to the store as it is on disk now, and writes it. Everything between the read and the write is
    /// under the store lock. A failed write restores the on-disk state.
    async fn write<T>(
        &self,
        f: impl FnOnce(&mut State) -> Result<T, TransportError>,
    ) -> Result<T, TransportError> {
        let _gate = self.gate.lock().await;
        {
            let mut st = self.st()?;
            if st.batch > 0 {
                let out = f(&mut st)?;
                st.dirty = true;
                return Ok(out);
            }
        }
        let _lock = self.backend.lock().await.map_err(io)?;
        self.catch_up().await?;
        let out = f(&mut *self.st()?)?;
        self.persist().await?;
        Ok(out)
    }

    /// The gate and the store lock, with memory in step (except inside a batch): for writes beside the store file.
    async fn hold(&self) -> Result<(GateGuard<'_>, StoreLock), TransportError> {
        let gate = self.gate.lock().await;
        let lock = self.backend.lock().await.map_err(io)?;
        if self.st()?.batch == 0 {
            self.catch_up().await?;
        }
        Ok((gate, lock))
    }

    /// Starts a batch: writes are applied in memory and the store is written once by `commit_batch`.
    /// Nests; only the outermost commit writes. Until then the disk keeps the previous store, so a crash
    /// mid-batch loses the batch and nothing else.
    /// What other writers change meanwhile is merged at the commit.
    pub fn begin_batch(&self) -> Result<(), TransportError> {
        let mut st = self.st()?;
        st.batch += 1;
        if st.batch == 1 {
            st.base = st
                .vaults
                .iter()
                .map(|(id, v)| {
                    let b = BaseVault {
                        revision: v.revision,
                        row: v.row.revision,
                        usage: v.usage_version,
                        items: v.items.iter().map(|(i, it)| (*i, it.revision)).collect(),
                    };
                    (*id, b)
                })
                .collect();
        }
        Ok(())
    }

    /// Ends a batch; the outermost call writes the store once (atomic replace) if anything changed.
    /// A failed write rolls memory back to the disk state.
    pub async fn commit_batch(&self) -> Result<(), TransportError> {
        let _gate = self.gate.lock().await;
        let owed = {
            let mut st = self.st()?;
            st.batch = st.batch.saturating_sub(1);
            st.batch == 0 && std::mem::take(&mut st.dirty)
        };
        if !owed {
            return Ok(());
        }
        let _lock = self.backend.lock().await.map_err(io);
        let ready = match &_lock {
            Ok(_) => self.merge_batch().await,
            Err(e) => Err(e.clone()),
        };
        match ready {
            Ok(()) => self.persist().await,
            Err(e) => {
                self.roll_back().await;
                Err(e)
            }
        }
    }

    /// Puts the batch's own changes on top of the file when another writer changed it since the batch began.
    async fn merge_batch(&self) -> Result<(), TransportError> {
        let bytes = self.current().await?;
        let print = bytes.as_deref().map(Print::of);
        let mut st = self.st()?;
        if st.file == print {
            return Ok(());
        }
        let theirs = bytes.as_deref().map_or(Ok(BTreeMap::new()), parse);
        let mut theirs = theirs.map_err(io)?;
        let mine = std::mem::take(&mut st.vaults);
        let base = std::mem::take(&mut st.base);
        for (id, b) in &base {
            // Deleted in the batch: only while nobody else changed it.
            if !mine.contains_key(id) && theirs.get(id).is_some_and(|t| t.revision == b.revision) {
                theirs.remove(id);
            }
        }
        for (id, m) in mine {
            match (base.get(&id), theirs.get_mut(&id)) {
                (None, None) => {
                    theirs.insert(id, m);
                }
                (Some(b), Some(t)) => merge_vault(&mut st, b, m, t)?,
                // Deleted by the other writer: the batch cannot land there, and says so.
                (Some(b), None) if m.revision == b.revision => {}
                (Some(_), None) => return Err(not_found()),
                (None, Some(_)) => {
                    return Err(TransportError::Conflict {
                        current_revision: 0,
                    });
                }
            }
        }
        st.vaults = theirs;
        Ok(())
    }

    /// Drops every open batch and restores the on-disk state.
    pub async fn abort_batch(&self) {
        let _gate = self.gate.lock().await;
        if let Ok(mut st) = self.st() {
            st.batch = 0;
            st.dirty = false;
            st.resync = true;
        }
        if let Ok(_lock) = self.backend.lock().await {
            self.roll_back().await;
        }
    }

    /// Removes the store and `att/*`, never `root.json`.
    pub async fn wipe(&self) -> Result<(), PassError> {
        let _gate = self.gate.lock().await;
        let _lock = self.backend.lock().await?;
        self.remove_all(&[]).await
    }

    /// Wipes the store and the files in `first` (removed before it), but only while `copied` says yes for every live
    /// item the file holds now: (vault, item, base64 ciphertext). `false`: another writer added something that was not
    /// copied, or `may_erase` (the host's last word, asked under the store lock) said no, and nothing was removed.
    pub async fn retire(
        &self,
        first: &[&str],
        copied: impl Fn(&Uuid, &Uuid, &str) -> bool,
        may_erase: impl Fn() -> bool,
    ) -> Result<bool, PassError> {
        let _gate = self.gate.lock().await;
        let _lock = self.backend.lock().await?;
        if let Some(bytes) = self.backend.read(STORE_FILE).await? {
            let all = parse(&bytes)?.iter().all(|(vid, v)| {
                v.items
                    .iter()
                    .all(|(id, it)| it.deleted || copied(vid, id, &it.ciphertext))
            });
            if !all {
                return Ok(false);
            }
        }
        if !may_erase() {
            return Ok(false);
        }
        self.remove_all(first).await?;
        Ok(true)
    }

    async fn remove_all(&self, first: &[&str]) -> Result<(), PassError> {
        self.state
            .lock()
            .map_err(|_| PassError::Cache("local store poisoned".into()))?
            .erased();
        for name in first {
            self.backend.remove(name).await?;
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

    /// Removes the files of every attachment `of` picks. The caller holds the store lock.
    async fn remove_files(&self, of: impl Fn(&AttMeta) -> bool) -> Result<(), TransportError> {
        for name in self.backend.list(ATT_PREFIX).await.map_err(io)? {
            let Some(aid) = name
                .strip_prefix(ATT_PREFIX)
                .and_then(|n| n.strip_suffix("/meta"))
            else {
                continue;
            };
            let Some(bytes) = self.backend.read(&name).await.map_err(io)? else {
                continue;
            };
            if serde_json::from_slice::<AttMeta>(&bytes).is_ok_and(|m| of(&m)) {
                self.remove_att(aid).await?;
            }
        }
        Ok(())
    }

    /// Removes the files of a deleted item. Not inside a batch (it may still be undone), and not when the item is
    /// back by now.
    async fn remove_item_files(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
    ) -> Result<(), TransportError> {
        let _hold = self.hold().await?;
        {
            let st = self.st()?;
            let live = st
                .vaults
                .get(vault_id)
                .and_then(|v| v.items.get(item_id))
                .is_some_and(|i| !i.deleted);
            if st.batch > 0 || live {
                return Ok(());
            }
        }
        self.remove_files(|m| m.vault == *vault_id && m.item == *item_id)
            .await
    }
}

/// The store id in the root file; a store without a root (tests, a copy in progress) has none.
async fn read_root<B: LocalBackend>(b: &B) -> Result<RootMark, PassError> {
    #[derive(Deserialize)]
    struct RootId {
        store_id: Uuid,
    }
    Ok(match b.read(ROOT_FILE).await? {
        None => RootMark::Absent,
        Some(bytes) => serde_json::from_slice::<RootId>(&bytes)
            .map_or(RootMark::Unreadable, |r| RootMark::Id(r.store_id)),
    })
}

/// One vault of a batch over the other writer's `t`: the batch's items go on top with fresh revisions. The other
/// writer's version of an item the batch also wrote goes into its history, and an item the batch deleted but the
/// other writer edited stays, with a fresh revision too: the client that ran the batch holds the batch's tombstone.
fn merge_vault(
    st: &mut State,
    b: &BaseVault,
    m: StoredVault,
    t: &mut StoredVault,
) -> Result<(), TransportError> {
    let vid = m.row.id;
    let mut history = m.history;
    if t.revision == b.revision {
        // Untouched by the other writer, except perhaps its last-use blob.
        let theirs = (t.usage_version != b.usage).then(|| (t.usage.clone(), t.usage_version));
        *t = StoredVault { history, ..m };
        if let Some((usage, version)) = theirs {
            (t.usage, t.usage_version) = (usage, version);
        }
        return Ok(());
    }
    st.unseen.insert(vid);
    for (id, it) in &t.items {
        if b.items.get(id) != Some(&it.revision) {
            st.foreign.insert((vid, *id));
        }
    }
    if t.usage_version == b.usage {
        (t.usage, t.usage_version) = (m.usage, m.usage_version);
    }
    if m.revision == b.revision {
        return Ok(());
    }
    let mut next = m.revision.max(t.revision);
    if m.row.revision != b.row {
        t.row.revision = m.row.revision.max(t.row.revision) + 1;
        t.row.encrypted_meta = m.row.encrypted_meta;
    }
    for (id, it) in m.items {
        let was = b.items.get(&id);
        if was == Some(&it.revision) {
            continue;
        }
        let now = t.items.get(&id);
        if now.map(|n| &n.revision) != was {
            if it.deleted && now.is_some_and(|n| !n.deleted) {
                next += 1;
                if let Some(kept) = t.items.get_mut(&id) {
                    kept.revision = next;
                }
                continue;
            }
            record_current(t, &id);
            st.foreign.remove(&(vid, id));
        } else if let Some(h) = history.remove(&id) {
            t.history.insert(id, h);
        }
        next += 1;
        t.items.insert(
            id,
            StoredItem {
                revision: next,
                ..it
            },
        );
    }
    t.revision = next;
    if t.items.values().filter(|i| !i.deleted).count() > MAX_ITEMS_PER_VAULT {
        return Err(http(400, "item limit reached"));
    }
    st.replaced
        .entry(vid)
        .or_default()
        .push((b.revision, m.revision));
    Ok(())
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

/// Copies the live item's ciphertext into history (newest first, `HISTORY_KEEP` kept). The first version always stays: it
/// is the one Go offline copied, by which Turn on sync sees that only this device changed the item.
fn record_current(v: &mut StoredVault, item_id: &Uuid) {
    let Some(cur) = v.items.get(item_id).filter(|i| !i.deleted) else {
        return;
    };
    let (revision, ciphertext) = (cur.revision, cur.ciphertext.clone());
    push_history(v, item_id, revision, ciphertext);
}

fn push_history(v: &mut StoredVault, item_id: &Uuid, revision: u64, ciphertext: String) {
    let h = v.history.entry(*item_id).or_default();
    if h.iter().any(|r| r.revision == revision) {
        return;
    }
    h.insert(
        0,
        HistoryRow {
            revision,
            ciphertext,
            created_at: now_secs(),
        },
    );
    while h.len() > HISTORY_KEEP {
        h.remove(h.len() - 2);
    }
}

impl<B: LocalBackend> PassTransport for LocalTransport<B> {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        self.refresh().await;
        let st = self.st()?;
        Ok(VaultList {
            vaults: st.vaults.values().map(|v| v.row.clone()).collect(),
        })
    }

    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        let b = b.clone();
        self.write(move |st| {
            let m = &mut st.vaults;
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
                        created_at: None,
                        travel_safe: None,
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
        self.refresh().await;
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
        self.write(|st| {
            let v = vault_mut(&mut st.vaults, vault_id)?;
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
        self.write(|st| {
            let v = vault_mut(&mut st.vaults, id)?;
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
        self.refresh().await;
        let mut st = self.st()?;
        st.unseen.remove(vault_id);
        // A revision from a batch that was merged stands for other items on disk: go back to where the batch began.
        let since = st
            .replaced
            .get(vault_id)
            .and_then(|r| r.iter().find(|(from, to)| since > *from && since <= *to))
            .map_or(since, |(from, _)| *from);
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
        self.write(|st| {
            let v = vault_mut(&mut st.vaults, vault_id)?;
            let key = (*vault_id, *item_id);
            match v.items.get(item_id) {
                Some(cur) if !cur.deleted => {
                    if body.base_revision != cur.revision {
                        if st.foreign.contains(&key) {
                            st.refused.insert(key, body.ciphertext.clone());
                        }
                        return Err(TransportError::Conflict {
                            current_revision: cur.revision,
                        });
                    }
                    record_current(v, item_id);
                    if let Some(ciphertext) = st.refused.remove(&key) {
                        // Both writers changed the item and this put is the merge: the merge may have dropped a
                        // value of ours, so our own version goes into the history beside theirs.
                        v.revision += 1;
                        push_history(v, item_id, v.revision, ciphertext);
                    }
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
            let next = v.revision + 1;
            v.items.insert(
                *item_id,
                StoredItem {
                    revision: next,
                    deleted: false,
                    ciphertext: body.ciphertext.clone(),
                },
            );
            v.revision = next;
            st.foreign.remove(&key);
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
        let next = self
            .write(|st| {
                let v = vault_mut(&mut st.vaults, vault_id)?;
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
            .await?;
        // The files go with their item. A failure leaves orphan frames, never an item without its files.
        let _ = self.remove_item_files(vault_id, item_id).await;
        Ok(next)
    }

    async fn item_history(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
    ) -> Result<HistoryResponse, TransportError> {
        self.refresh().await;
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
        self.write(|st| {
            let v = st.vaults.get(vault_id).ok_or_else(not_found)?;
            // Not while it holds something another writer put there and this one has not listed yet.
            if base_revision != v.row.revision || st.unseen.contains(vault_id) {
                return Err(TransportError::Conflict {
                    current_revision: v.row.revision,
                });
            }
            st.vaults.remove(vault_id);
            Ok(())
        })
        .await?;
        let _lock = self.backend.lock().await.map_err(io)?;
        // After the store no longer lists the vault: a failure leaves orphan frames, never a dangling item.
        self.remove_files(|m| m.vault == *vault_id).await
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
        let _hold = self.hold().await?;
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
        let _hold = self.hold().await?;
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
        let _hold = self.hold().await?;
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
        let _hold = self.hold().await?;
        match self.att_meta(vault_id, item_id, attachment_id).await {
            Ok(_) => self.remove_att(attachment_id).await,
            Err(TransportError::Http { status: 404, .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
