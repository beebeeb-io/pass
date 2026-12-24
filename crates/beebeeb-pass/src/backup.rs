//! Local-store backup file (po-13): one ZIP (stored entries, no zip encryption) of `manifest.json`,
//! `root.json` (device seals stripped), `store.json` and `att/**`. Everything in it is already ciphertext;
//! it opens with the password or the phrase, like the live store.
//!
//! `backup_write`, `backup_peek` and `backup_restore` hold the whole file in memory (desktop). The `_to`, `_from`
//! and `_file` functions below stream it: one attachment frame in memory at a time. They also know the words-only
//! file (manifest version 2): no password seal, and a manifest without counts and store id.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::PassError;
use crate::local::{LocalRoot, LocalRootFile, PASSWORD_CREDENTIAL, ROOT_FILE};
use crate::store::{ATT_PREFIX, LocalBackend, STORE_FILE};

pub const BACKUP_V: u32 = 1;
pub const BACKUP_EXT: &str = "bbpass-backup";

const MANIFEST: &str = "manifest.json";
/// Zip-bomb guards, same size as beebeeb-pass-import's MAX_JSON for one entry.
const MAX_ENTRY: u64 = 512 * 1024 * 1024;
const MAX_TOTAL: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ENTRIES: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    pub created_ms: i64,
    pub store_id: Uuid,
    pub vaults: usize,
    pub items: usize,
    pub attachments: usize,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    v: u32,
    created_ms: i64,
    store_id: Uuid,
    vaults: usize,
    items: usize,
    attachments: usize,
}

fn bad(m: &str) -> PassError {
    PassError::Format(format!("backup: {m}"))
}

/// Live vault and item counts from `store.json` (tombstones do not count).
fn count_store(bytes: &[u8]) -> Result<(usize, usize), PassError> {
    let v: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| bad("damaged store"))?;
    let vaults = v
        .get("vaults")
        .and_then(|x| x.as_array())
        .ok_or_else(|| bad("damaged store"))?;
    let items = vaults
        .iter()
        .filter_map(|v| v.get("items").and_then(|i| i.as_object()))
        .flat_map(|m| m.values())
        .filter(|i| i.get("deleted").and_then(|d| d.as_bool()) != Some(true))
        .count();
    Ok((vaults.len(), items))
}

fn att_id(name: &str) -> Option<&str> {
    name.strip_prefix(ATT_PREFIX)?.split('/').next()
}

/// The attachment files a backup holds, sorted, and what they take up by their own records: no frame is read. Left out
/// is what nobody can open any more: the files of an item that was deleted for good, and of an upload that was cut off.
/// They stay on disk and would keep a vault too large. `live` is every live item, in any vault: a move leaves the old
/// vault in the record. An attachment whose record cannot be read stays in.
async fn attachments_to_write<B: LocalBackend>(
    backend: &B,
    live: &HashSet<&str>,
) -> Result<(Vec<String>, u64), PassError> {
    #[derive(Deserialize)]
    struct Meta {
        item: Uuid,
        stored_size: u64,
        complete: bool,
    }
    let mut names = backend.list(ATT_PREFIX).await?;
    names.retain(|n| name_ok(n));
    names.sort();
    let mut left_out = HashSet::new();
    let mut size = 0u64;
    for n in names.iter().filter(|n| n.ends_with("/meta")) {
        let Ok(Some(b)) = backend.read(n).await else {
            continue;
        };
        let Ok(m) = serde_json::from_slice::<Meta>(&b) else {
            continue;
        };
        if m.complete && live.contains(m.item.to_string().as_str()) {
            size = size.saturating_add(m.stored_size);
        } else {
            left_out.extend(att_id(n).map(str::to_string));
        }
    }
    names.retain(|n| att_id(n).is_none_or(|a| !left_out.contains(a)));
    Ok((names, size))
}

fn count_attachments<'a>(names: impl Iterator<Item = &'a String>) -> usize {
    names
        .filter_map(|n| att_id(n))
        .collect::<BTreeSet<_>>()
        .len()
}

/// Over a limit that every reader holds a backup to. `total` is the size of all entries together.
fn over_limit(names: &[String], store: &[u8], total: u64) -> bool {
    names.len() + 3 > MAX_ENTRIES // the manifest, the root and the store
        || store.len() as u64 > MAX_ENTRY
        || total > MAX_TOTAL
}

/// Every writer stores its entries uncompressed. A compressed one is not ours, and could grow to any size in memory.
fn is_stored<R: Read>(f: &zip::read::ZipFile<'_, R>) -> bool {
    f.compression() == zip::CompressionMethod::Stored
}

fn zip_err(_: zip::result::ZipError) -> PassError {
    bad("not a backup file")
}
fn io_err(_: std::io::Error) -> PassError {
    bad("damaged file")
}

/// ZIP (stored), ciphertext only, device seals stripped.
pub async fn backup_write<B: LocalBackend>(backend: &B, now_ms: i64) -> Result<Vec<u8>, PassError> {
    let root = LocalRootFile::load(backend)
        .await?
        .ok_or_else(|| bad("no local vault to back up"))?
        .without_device_secrets();
    let store = match backend.read(STORE_FILE).await? {
        Some(b) => b,
        None => br#"{"v":1,"vaults":[]}"#.to_vec(),
    };
    let head = store_head(&store).map_err(|_| bad("damaged store"))?;
    let live = head.live_items();
    let (names, size) = attachments_to_write(backend, &live).await?;
    let manifest = Manifest {
        v: BACKUP_V,
        created_ms: now_ms,
        store_id: root.store_id,
        vaults: head.vaults.len(),
        items: head.live_count(),
        attachments: count_attachments(names.iter()),
    };
    let manifest = serde_json::to_vec(&manifest).map_err(|e| PassError::Format(e.to_string()))?;
    let root_json = serde_json::to_vec(&root).map_err(|e| PassError::Format(e.to_string()))?;
    let known = (manifest.len() + root_json.len() + store.len()) as u64;
    if over_limit(&names, &store, size.saturating_add(known)) {
        return Err(bad("vault too large"));
    }
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    // Counted again while writing: a record can say less than its frames hold.
    let mut total = 0u64;
    let mut put = |name: &str, bytes: &[u8]| -> Result<(), PassError> {
        total += bytes.len() as u64;
        if total > MAX_TOTAL {
            return Err(bad("vault too large"));
        }
        z.start_file(name, opts).map_err(zip_err)?;
        z.write_all(bytes).map_err(io_err)
    };
    put(MANIFEST, &manifest)?;
    put(ROOT_FILE, &root_json)?;
    put(STORE_FILE, &store)?;
    for n in &names {
        let bytes = backend
            .read(n)
            .await?
            .ok_or_else(|| bad("attachment vanished while writing"))?;
        put(n, &bytes)?;
    }
    Ok(z.finish().map_err(zip_err)?.into_inner())
}

fn read_entry<R: Read + std::io::Seek>(
    z: &mut zip::ZipArchive<R>,
    i: usize,
) -> Result<(String, Vec<u8>), PassError> {
    let f = z.by_index(i).map_err(zip_err)?;
    let name = f.name().map_err(zip_err)?.to_string();
    if !is_stored(&f) {
        return Err(bad("compressed entry"));
    }
    if f.size() > MAX_ENTRY {
        return Err(bad("entry too large"));
    }
    let mut buf = Vec::new();
    f.take(MAX_ENTRY + 1)
        .read_to_end(&mut buf)
        .map_err(io_err)?;
    if buf.len() as u64 > MAX_ENTRY {
        return Err(bad("entry too large"));
    }
    Ok((name, buf))
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest, PassError> {
    let m: Manifest = serde_json::from_slice(bytes).map_err(|_| bad("damaged manifest"))?;
    if m.v != BACKUP_V {
        return Err(bad(&format!("unsupported backup version {}", m.v)));
    }
    Ok(m)
}

/// Only the names a backup can hold: the three files and `att/<id>/<part>`.
fn name_ok(name: &str) -> bool {
    if matches!(name, MANIFEST | ROOT_FILE | STORE_FILE) {
        return true;
    }
    let Some(rest) = name.strip_prefix(ATT_PREFIX) else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    parts.len() == 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['\\', '\0', ':']))
}

/// Reads only the manifest.
pub fn backup_peek(bytes: &[u8]) -> Result<BackupInfo, PassError> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(zip_err)?;
    let f = z.by_name(MANIFEST).map_err(zip_err)?;
    let mut buf = Vec::new();
    f.take(1024 * 1024).read_to_end(&mut buf).map_err(io_err)?;
    let m = parse_manifest(&buf)?;
    Ok(BackupInfo {
        created_ms: m.created_ms,
        store_id: m.store_id,
        vaults: m.vaults,
        items: m.items,
        attachments: m.attachments,
    })
}

/// Refuses a non-empty backend; checks every entry before writing any.
pub async fn backup_restore<B: LocalBackend>(
    bytes: &[u8],
    into: &B,
) -> Result<LocalRootFile, PassError> {
    if into.read(ROOT_FILE).await?.is_some() || into.read(STORE_FILE).await?.is_some() {
        return Err(bad("this device already has a local vault"));
    }
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(zip_err)?;
    if z.len() > MAX_ENTRIES {
        return Err(bad("too many entries"));
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0u64;
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for i in 0..z.len() {
        let (name, buf) = read_entry(&mut z, i)?;
        if !name_ok(&name) || !seen.insert(name.clone()) {
            return Err(bad("unexpected file name"));
        }
        total += buf.len() as u64;
        if total > MAX_TOTAL {
            return Err(bad("backup too large"));
        }
        files.push((name, buf));
    }
    let take = |n: &str| files.iter().find(|(f, _)| f == n).map(|(_, b)| b);
    let manifest = parse_manifest(take(MANIFEST).ok_or_else(|| bad("no manifest"))?)?;
    let root: LocalRootFile =
        serde_json::from_slice(take(ROOT_FILE).ok_or_else(|| bad("no root"))?)
            .map_err(|_| bad("damaged root"))?;
    let store = take(STORE_FILE).ok_or_else(|| bad("no store"))?;
    count_store(store)?;
    if root.store_id != manifest.store_id {
        return Err(bad("root and manifest do not match"));
    }
    let root = root.without_device_secrets();
    for (n, b) in files.iter().filter(|(n, _)| n.starts_with(ATT_PREFIX)) {
        into.write(n, b).await?;
    }
    into.write(STORE_FILE, store).await?;
    // Last: the root marks the backend as in use, so a failed restore can be retried.
    root.save(into).await?;
    Ok(root)
}

// ---- Streaming: files on disk, one attachment frame in memory at a time ----

/// Manifest version of a words-only file. Its manifest has no counts and no store id, which a version 1 reader needs,
/// so an older app refuses it as a newer version instead of calling it damaged.
pub const BACKUP_V_WORDS: u32 = 2;
/// Version of `root.json` and `store.json` this app can open.
const INNER_V: u32 = 1;
const MAX_MANIFEST: u64 = 1024 * 1024;
/// How often a write starts over when the vault changes underneath it.
const WRITE_TRIES: usize = 3;

/// The display text is the code the hosts match on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BackupError {
    #[error("not_a_backup")]
    NotABackup,
    #[error("backup_damaged")]
    Damaged,
    #[error("backup_too_new")]
    TooNew,
    #[error("wrong_password")]
    WrongPassword,
    #[error("wrong_words")]
    WrongWords,
    #[error("password_not_in_backup")]
    PasswordNotInBackup,
    #[error("already_exists")]
    AlreadyExists,
    #[error("no_local_vault")]
    NoLocalVault,
    /// No store file, or a store without a vault: never backed up, so it cannot push out an older backup.
    #[error("empty_store")]
    EmptyStore,
    #[error("store_busy")]
    StoreBusy,
    /// The vault is over a limit that every reader holds a backup to, so its backup could never be opened.
    #[error("backup_too_large")]
    TooLarge,
    /// The disk or the host's storage failed (full, unreadable), or the live vault files cannot be read.
    #[error("io_failed")]
    Io,
}

impl From<PassError> for BackupError {
    fn from(_: PassError) -> Self {
        Self::Io
    }
}
impl From<std::io::Error> for BackupError {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

/// What a backup file says about itself. The four options are `None` for a words-only file until its words opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupFileInfo {
    pub created_ms: i64,
    pub store_id: Option<Uuid>,
    pub vaults: Option<usize>,
    pub items: Option<usize>,
    pub attachments: Option<usize>,
    /// The device model the writer gave, never the owner's name for it.
    pub device: Option<String>,
    pub password_opens: bool,
}

pub enum BackupSecret {
    Password(Zeroizing<String>),
    Words(Zeroizing<String>),
}

#[derive(Debug, Clone, Default)]
pub struct BackupOptions {
    pub now_ms: i64,
    pub device: Option<String>,
    /// Leaves the password seal out: only the 12 words open the file.
    pub words_only: bool,
}

#[derive(Serialize, Deserialize)]
struct FileManifest {
    v: u32,
    created_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    store_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vaults: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    items: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachments: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<String>,
    /// For readers that stop at the manifest; this one looks at the root itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    password_opens: Option<bool>,
}

#[derive(Deserialize)]
struct VersionOnly {
    v: u32,
}

/// The parts of `store.json` that are counted; the ciphertext is skipped, not copied.
#[derive(Deserialize)]
struct StoreHead {
    v: u32,
    vaults: Vec<VaultHead>,
}
#[derive(Deserialize)]
struct VaultHead {
    items: HashMap<String, ItemHead>,
}
#[derive(Deserialize)]
struct ItemHead {
    deleted: bool,
}

impl StoreHead {
    fn live(&self) -> impl Iterator<Item = &str> {
        let items = self.vaults.iter().flat_map(|v| &v.items);
        items.filter(|(_, i)| !i.deleted).map(|(id, _)| id.as_str())
    }
    fn live_items(&self) -> HashSet<&str> {
        self.live().collect()
    }
    /// Not the size of the set: after a move that was cut short, two vaults hold the same item.
    fn live_count(&self) -> usize {
        self.live().count()
    }
}

fn store_head(bytes: &[u8]) -> Result<StoreHead, BackupError> {
    let v: VersionOnly = serde_json::from_slice(bytes).map_err(|_| BackupError::Damaged)?;
    if v.v > INNER_V {
        return Err(BackupError::TooNew);
    }
    let s: StoreHead = serde_json::from_slice(bytes).map_err(|_| BackupError::Damaged)?;
    if s.v != INNER_V {
        return Err(BackupError::Damaged);
    }
    Ok(s)
}

/// Vaults and live items.
fn store_counts(bytes: &[u8]) -> Result<(usize, usize), BackupError> {
    let s = store_head(bytes)?;
    Ok((s.vaults.len(), s.live_count()))
}

fn parse_root(bytes: &[u8]) -> Result<LocalRootFile, BackupError> {
    let v: VersionOnly = serde_json::from_slice(bytes).map_err(|_| BackupError::Damaged)?;
    match v.v {
        INNER_V => serde_json::from_slice(bytes).map_err(|_| BackupError::Damaged),
        v if v > INNER_V => Err(BackupError::TooNew),
        _ => Err(BackupError::Damaged),
    }
}

fn has_password(root_json: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Seals {
        seals: HashMap<String, serde::de::IgnoredAny>,
    }
    serde_json::from_slice::<Seals>(root_json)
        .is_ok_and(|r| r.seals.contains_key(PASSWORD_CREDENTIAL))
}

/// Refuses everything after the first error. The ZIP writer finishes its archive when it is dropped, also after a full
/// disk, and trips over its own half-written entry there.
struct FailStop<W> {
    out: W,
    failed: bool,
}
impl<W> FailStop<W> {
    fn run<T>(&mut self, f: impl FnOnce(&mut W) -> std::io::Result<T>) -> std::io::Result<T> {
        if self.failed {
            return Err(std::io::Error::other("an earlier write failed"));
        }
        let r = f(&mut self.out);
        self.failed = r.is_err();
        r
    }
}
impl<W: Write> Write for FailStop<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.run(|w| w.write(b))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.run(|w| w.flush())
    }
}
impl<W: Seek> Seek for FailStop<W> {
    fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
        self.run(|w| w.seek(p))
    }
}

/// One attempt at a backup of one consistent moment, streamed to `out`. `StoreBusy` when the vault changed while it
/// was read: what `out` holds is then no backup. Prefer [`backup_write_file`], which starts over and cleans up.
pub async fn backup_write_to<B: LocalBackend, W: Write + Seek>(
    backend: &B,
    out: W,
    opts: &BackupOptions,
) -> Result<BackupFileInfo, BackupError> {
    let live_root = backend
        .read(ROOT_FILE)
        .await?
        .ok_or(BackupError::NoLocalVault)?;
    // The store before the attachment list: an attachment is written before the store names it.
    let store = backend
        .read(STORE_FILE)
        .await?
        .ok_or(BackupError::EmptyStore)?;
    let root = parse_root(&live_root).map_err(|_| BackupError::Io)?;
    let head = store_head(&store).map_err(|_| BackupError::Io)?;
    if head.vaults.is_empty() {
        return Err(BackupError::EmptyStore);
    }
    let root = if opts.words_only {
        root.without_password()
    } else {
        root.without_device_secrets()
    };
    let root_json = serde_json::to_vec(&root).map_err(|_| BackupError::Io)?;
    let live = head.live_items();
    let (names, size) = attachments_to_write(backend, &live).await?;
    let info = BackupFileInfo {
        created_ms: opts.now_ms,
        store_id: Some(root.store_id),
        vaults: Some(head.vaults.len()),
        items: Some(head.live_count()),
        attachments: Some(count_attachments(names.iter())),
        device: opts.device.clone(),
        password_opens: has_password(&root_json),
    };
    let told = |n: Option<usize>| n.filter(|_| !opts.words_only);
    let manifest = FileManifest {
        v: if opts.words_only {
            BACKUP_V_WORDS
        } else {
            BACKUP_V
        },
        created_ms: info.created_ms,
        store_id: info.store_id.filter(|_| !opts.words_only),
        vaults: told(info.vaults),
        items: told(info.items),
        attachments: told(info.attachments),
        device: info.device.clone(),
        password_opens: Some(info.password_opens),
    };
    let manifest = serde_json::to_vec(&manifest).map_err(|_| BackupError::Io)?;

    let known = (manifest.len() + root_json.len() + store.len()) as u64;
    if over_limit(&names, &store, size.saturating_add(known)) {
        return Err(BackupError::TooLarge);
    }

    let zopts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut z = zip::ZipWriter::new(FailStop { out, failed: false });
    // Counted again while writing: a record can say less than its frames hold.
    let mut total = 0u64;
    let mut put = |name: &str, bytes: &[u8]| -> Result<(), BackupError> {
        total += bytes.len() as u64;
        if total > MAX_TOTAL {
            return Err(BackupError::TooLarge);
        }
        z.start_file(name, zopts).map_err(|_| BackupError::Io)?;
        Ok(z.write_all(bytes)?)
    };
    put(MANIFEST, &manifest)?;
    put(ROOT_FILE, &root_json)?;
    put(STORE_FILE, &store)?;
    for n in &names {
        let bytes = match backend.read(n).await {
            Ok(Some(b)) => b,
            Ok(None) => return Err(BackupError::StoreBusy),
            // A host can fail on a file that went between its own check and its read: gone is busy, there is a bad disk.
            Err(_) if !backend.list(n).await?.contains(n) => return Err(BackupError::StoreBusy),
            Err(_) => return Err(BackupError::Io),
        };
        put(n, &bytes)?;
    }
    if backend.read(STORE_FILE).await?.as_ref() != Some(&store)
        || backend.read(ROOT_FILE).await?.as_ref() != Some(&live_root)
    {
        return Err(BackupError::StoreBusy);
    }
    z.finish().map_err(|_| BackupError::Io)?.flush()?;
    Ok(info)
}

/// Removes the unfinished file on every way out; after the rename there is nothing left to remove.
struct Unfinished(PathBuf);
impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes a backup to `path`: into a temporary file beside it, synced, read back whole and compared, then renamed.
/// An existing `path` is refused (`AlreadyExists`), never replaced. An error leaves no file.
pub async fn backup_write_file<B: LocalBackend>(
    backend: &B,
    path: &Path,
    opts: &BackupOptions,
) -> Result<BackupFileInfo, BackupError> {
    write_file_via(backend, path, opts, BufWriter::new).await
}

async fn write_file_via<B: LocalBackend, W: Write + Seek>(
    backend: &B,
    path: &Path,
    opts: &BackupOptions,
    wrap: impl Fn(File) -> W,
) -> Result<BackupFileInfo, BackupError> {
    let taken = || path.symlink_metadata().is_ok();
    if taken() {
        return Err(BackupError::AlreadyExists);
    }
    let tmp = Unfinished(path.with_file_name(format!(".{}.part", Uuid::new_v4())));
    let mut f = File::options().write(true).create_new(true).open(&tmp.0)?;
    let mut tries = 1;
    let info = loop {
        match backup_write_to(backend, wrap(f.try_clone()?), opts).await {
            Err(BackupError::StoreBusy) if tries < WRITE_TRIES => tries += 1,
            r => break r?,
        }
        f.set_len(0)?;
        f.seek(SeekFrom::Start(0))?;
    };
    f.sync_all()?;
    drop(f);
    let back = check(BufReader::new(File::open(&tmp.0)?)).map_err(|_| BackupError::Io)?;
    if back.info != info {
        return Err(BackupError::Io);
    }
    drop(back);
    if taken() {
        return Err(BackupError::AlreadyExists);
    }
    std::fs::rename(&tmp.0, path)?;
    // Best effort: makes the new name survive a power cut where a folder can be synced.
    if let Some(Ok(dir)) = path.parent().map(File::open) {
        let _ = dir.sync_all();
    }
    Ok(info)
}

/// A backup file whose every entry was read and found whole.
struct Checked<R> {
    z: zip::ZipArchive<R>,
    /// Complete, also for a words-only file; [`Checked::shown`] is what may leave before it is opened.
    info: BackupFileInfo,
    words_only: bool,
    root: LocalRootFile,
    store: Vec<u8>,
    atts: Vec<(usize, String)>,
}

impl<R> Checked<R> {
    fn shown(&self) -> BackupFileInfo {
        let mut i = self.info.clone();
        if self.words_only {
            (i.store_id, i.vaults, i.items, i.attachments) = (None, None, None, None);
        }
        i
    }

    fn prove(&self, secret: &BackupSecret) -> Result<(), BackupError> {
        match secret {
            BackupSecret::Password(_) if !self.info.password_opens => {
                Err(BackupError::PasswordNotInBackup)
            }
            BackupSecret::Password(p) => match LocalRoot::open_password(&self.root, p) {
                Ok(_) => Ok(()),
                Err(PassError::Auth(c)) if c == "wrong_password" => Err(BackupError::WrongPassword),
                Err(_) => Err(BackupError::Damaged),
            },
            BackupSecret::Words(w) => {
                LocalRoot::check_master_key(&self.root, w).map_err(|_| BackupError::WrongWords)
            }
        }
    }
}

/// Reads entry `i` to its end into `to`; the archive reader compares the CRC there.
fn copy_entry<R: Read + Seek>(
    z: &mut zip::ZipArchive<R>,
    i: usize,
    max: u64,
    to: &mut impl Write,
) -> Result<u64, BackupError> {
    let f = z.by_index(i).map_err(|_| BackupError::Damaged)?;
    if f.size() > max {
        return Err(BackupError::Damaged);
    }
    let n = std::io::copy(&mut f.take(max + 1), to).map_err(|_| BackupError::Damaged)?;
    if n > max {
        return Err(BackupError::Damaged);
    }
    Ok(n)
}

/// Reads the whole file: names, limits, CRCs, versions and counts. Keeps the root and the store, never an attachment.
fn check<R: Read + Seek>(mut r: R) -> Result<Checked<R>, BackupError> {
    // A file cut short has no archive index left; that it was a backup still shows in its first entry.
    r.seek(SeekFrom::Start(0))?;
    let mut head = Vec::new();
    r.by_ref()
        .take(30 + MANIFEST.len() as u64)
        .read_to_end(&mut head)?;
    let ours = head.starts_with(b"PK\x03\x04") && head.get(30..) == Some(MANIFEST.as_bytes());
    let unreadable = if ours {
        BackupError::Damaged
    } else {
        BackupError::NotABackup
    };

    let mut z = zip::ZipArchive::new(r).map_err(|_| unreadable)?;
    // The version first: a newer file may hold names this version does not know.
    let at = z.index_for_name(MANIFEST).ok_or(unreadable)?;
    let mut manifest = Vec::new();
    copy_entry(&mut z, at, MAX_MANIFEST, &mut manifest)?;
    let v: VersionOnly = serde_json::from_slice(&manifest).map_err(|_| BackupError::NotABackup)?;
    if v.v > BACKUP_V_WORDS {
        return Err(BackupError::TooNew);
    }
    let m: FileManifest = serde_json::from_slice(&manifest).map_err(|_| BackupError::Damaged)?;

    if z.len() > MAX_ENTRIES {
        return Err(BackupError::Damaged);
    }
    let (mut root, mut store) = (None, None);
    let mut atts = Vec::new();
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for i in 0..z.len() {
        let name = {
            let f = z.by_index(i).map_err(|_| BackupError::Damaged)?;
            // Not for the manifest read above: a newer version may compress, and is then too new, not damaged.
            if !is_stored(&f) {
                return Err(BackupError::Damaged);
            }
            f.name().map_err(|_| BackupError::Damaged)?.to_string()
        };
        if !name_ok(&name) || !seen.insert(name.clone()) {
            return Err(BackupError::Damaged);
        }
        total += match name.as_str() {
            ROOT_FILE => copy_entry(&mut z, i, MAX_ENTRY, root.insert(Vec::new()))?,
            STORE_FILE => copy_entry(&mut z, i, MAX_ENTRY, store.insert(Vec::new()))?,
            _ => copy_entry(&mut z, i, MAX_ENTRY, &mut std::io::sink())?,
        };
        if total > MAX_TOTAL {
            return Err(BackupError::Damaged);
        }
        if name.starts_with(ATT_PREFIX) {
            atts.push((i, name));
        }
    }
    let root_json = root.ok_or(BackupError::Damaged)?;
    let store = store.ok_or(BackupError::Damaged)?;
    let root = parse_root(&root_json)?;
    let (vaults, items) = store_counts(&store)?;
    let attachments = count_attachments(atts.iter().map(|(_, n)| n));
    let info = BackupFileInfo {
        created_ms: m.created_ms,
        store_id: Some(root.store_id),
        vaults: Some(vaults),
        items: Some(items),
        attachments: Some(attachments),
        device: m.device,
        password_opens: has_password(&root_json),
    };
    let words_only = m.v == BACKUP_V_WORDS;
    let told = (m.store_id, m.vaults, m.items, m.attachments);
    let found = (info.store_id, info.vaults, info.items, info.attachments);
    if m.v == 0 || (!words_only && told != found) {
        return Err(BackupError::Damaged);
    }
    Ok(Checked {
        z,
        info,
        words_only,
        root,
        store,
        atts,
    })
}

/// Reads the whole file and checks every entry. A words-only file does not tell its counts and store id here.
pub fn backup_peek_from<R: Read + Seek>(r: R) -> Result<BackupFileInfo, BackupError> {
    Ok(check(r)?.shown())
}

/// The peek, and the secret opens it. Writes nothing.
pub fn backup_check_from<R: Read + Seek>(
    r: R,
    secret: &BackupSecret,
) -> Result<BackupFileInfo, BackupError> {
    let c = check(r)?;
    c.prove(secret)?;
    Ok(c.info)
}

/// Restores into an empty storage (any file in it: `AlreadyExists`). The whole file is checked and the secret proved
/// before the first write; the root goes last, and a failed write removes everything it wrote.
pub async fn backup_restore_from<R: Read + Seek, B: LocalBackend>(
    r: R,
    into: &B,
    secret: &BackupSecret,
) -> Result<BackupFileInfo, BackupError> {
    if !into.list("").await?.is_empty() {
        return Err(BackupError::AlreadyExists);
    }
    let mut c = check(r)?;
    c.prove(secret)?;
    let mut written = Vec::new();
    if let Err(e) = restore_into(&mut c, into, &mut written).await {
        // Newest first, so the root is never what stays.
        for name in written.iter().rev() {
            let _ = into.remove(name).await;
        }
        return Err(e);
    }
    Ok(c.info)
}

async fn restore_into<R: Read + Seek, B: LocalBackend>(
    c: &mut Checked<R>,
    into: &B,
    written: &mut Vec<String>,
) -> Result<(), BackupError> {
    for (i, name) in &c.atts {
        let mut bytes = Vec::new();
        copy_entry(&mut c.z, *i, MAX_ENTRY, &mut bytes)?;
        written.push(name.clone());
        into.write(name, &bytes).await?;
    }
    written.push(STORE_FILE.to_string());
    into.write(STORE_FILE, &c.store).await?;
    written.push(ROOT_FILE.to_string());
    Ok(c.root.without_device_secrets().save(into).await?)
}

/// Changes when the vault changes: SHA-256 (hex) over the store without its last-use data and the root without its
/// device seals. `None` when there is nothing a backup could hold (no root, no store, no vault).
pub async fn store_fingerprint<B: LocalBackend>(
    backend: &B,
) -> Result<Option<String>, BackupError> {
    let (Some(root), Some(store)) = (
        backend.read(ROOT_FILE).await?,
        backend.read(STORE_FILE).await?,
    ) else {
        return Ok(None);
    };
    if store_counts(&store)?.0 == 0 {
        return Ok(None);
    }
    let root = serde_json::to_vec(&parse_root(&root)?.without_device_secrets())
        .map_err(|_| BackupError::Io)?;
    let store = without_last_use(&store)?;
    let mut h = Sha256::new();
    h.update((root.len() as u64).to_be_bytes());
    h.update(&root);
    h.update(&store);
    Ok(Some(
        h.finalize().iter().map(|b| format!("{b:02x}")).collect(),
    ))
}

/// The store without what filling a password writes: that is no change worth a new backup. A backup does hold it.
fn without_last_use(store: &[u8]) -> Result<Vec<u8>, BackupError> {
    let mut v: serde_json::Value =
        serde_json::from_slice(store).map_err(|_| BackupError::Damaged)?;
    let vaults = v.get_mut("vaults").and_then(|x| x.as_array_mut());
    for vault in vaults.into_iter().flatten() {
        if let Some(vault) = vault.as_object_mut() {
            vault.remove("usage");
            vault.remove("usage_version");
        }
    }
    serde_json::to_vec(&v).map_err(|_| BackupError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{CreateVault, PassTransport, PutItem};
    use crate::store::{LocalTransport, MemoryBackend};
    use base64::Engine;
    use std::io::Cursor;
    use std::sync::Mutex;
    use std::sync::OnceLock;

    const PW: &str = "Correct-Horse-9-Battery";
    const FRAME: &[u8] = b"sealed frame 0123456789 sealed frame 0123456789";

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut f = std::pin::pin!(f);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    /// One root for every test (its Argon2 runs once), with a Face ID seal on it, and its 12 words.
    fn root() -> &'static (LocalRoot, LocalRootFile, String) {
        static ROOT: OnceLock<(LocalRoot, LocalRootFile, String)> = OnceLock::new();
        ROOT.get_or_init(|| {
            let (root, mut file) = LocalRoot::create(PW, 5).unwrap();
            root.add_secret(&mut file, "face-id", &[7; 32]).unwrap();
            let words = root.phrase(&file).unwrap().to_string();
            (root, file, words)
        })
    }

    fn put(b: &MemoryBackend, vault: Uuid, base: u64, item: Uuid, text: &str) {
        let body = PutItem {
            ciphertext: base64::engine::general_purpose::STANDARD.encode(text),
            base_revision: base,
        };
        block_on(async {
            let t = LocalTransport::open(b.clone()).await.unwrap();
            t.put_item(&vault, &item, &body).await.unwrap();
        });
    }

    struct Vault {
        b: MemoryBackend,
        vault: Uuid,
    }

    /// One vault: two live items, one deleted, one attachment of two frames on the first.
    fn vault() -> Vault {
        let b = MemoryBackend::default();
        let vault = Uuid::new_v4();
        block_on(async {
            root().1.save(&b).await.unwrap();
            let t = LocalTransport::open(b.clone()).await.unwrap();
            t.create_vault(&CreateVault {
                id: vault,
                wrapped_key: "dw==".into(),
                encrypted_meta: "bQ==".into(),
            })
            .await
            .unwrap();
        });
        let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
        for id in ids {
            put(&b, vault, 0, id, "item");
        }
        block_on(async {
            let t = LocalTransport::open(b.clone()).await.unwrap();
            t.delete_item(&vault, &ids[2], 4).await.unwrap();
            let size = 2 * FRAME.len() as u64;
            t.attachment_create(&vault, &ids[0], "a1", size, 2)
                .await
                .unwrap();
            for i in 0..2 {
                t.attachment_put_chunk(&vault, &ids[0], "a1", i, FRAME)
                    .await
                    .unwrap();
            }
            t.attachment_complete(&vault, &ids[0], "a1").await.unwrap();
        });
        Vault { b, vault }
    }

    /// Its own folder, gone at the end of the test.
    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!("bbpass-core-backup-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn file(&self) -> PathBuf {
            self.0.join("x.bbpass-backup")
        }
        fn count(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn opts(words_only: bool) -> BackupOptions {
        BackupOptions {
            now_ms: 99,
            device: Some("iPhone 17".into()),
            words_only,
        }
    }
    fn bytes_of(b: &MemoryBackend, words_only: bool) -> Vec<u8> {
        let mut c = Cursor::new(Vec::new());
        block_on(backup_write_to(b, &mut c, &opts(words_only))).unwrap();
        c.into_inner()
    }
    fn words() -> BackupSecret {
        BackupSecret::Words(Zeroizing::new(root().2.clone()))
    }
    fn password() -> BackupSecret {
        BackupSecret::Password(Zeroizing::new(PW.into()))
    }
    fn entry(zip: &[u8], name: &str) -> Vec<u8> {
        let mut z = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
        let i = z.index_for_name(name).unwrap();
        read_entry(&mut z, i).unwrap().1
    }
    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (n, b) in entries {
            z.start_file(*n, o).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap().into_inner()
    }
    fn all(b: &MemoryBackend) -> Vec<(String, Vec<u8>)> {
        block_on(async {
            let mut v = Vec::new();
            for n in b.list("").await.unwrap() {
                v.push((n.clone(), b.read(&n).await.unwrap().unwrap()));
            }
            v
        })
    }
    /// The restore fails with `want` and not one byte reaches the storage.
    fn refused(zip: &[u8], secret: &BackupSecret, want: BackupError, what: &str) {
        let into = MemoryBackend::default();
        let r = block_on(backup_restore_from(Cursor::new(zip), &into, secret));
        assert_eq!(r.unwrap_err(), want, "{what}");
        assert!(all(&into).is_empty(), "{what}: wrote something");
    }

    /// Runs `hook(read name, reads so far, the vault)` after every read.
    struct Hooked<F: Fn(&str, usize, &MemoryBackend)>(MemoryBackend, F, Mutex<usize>);
    impl<F: Fn(&str, usize, &MemoryBackend)> LocalBackend for Hooked<F> {
        async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError> {
            let r = self.0.read(name).await;
            let n = {
                let mut n = self.2.lock().unwrap();
                *n += 1;
                *n
            };
            (self.1)(name, n, &self.0);
            r
        }
        async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError> {
            self.0.write(name, bytes).await
        }
        async fn remove(&self, name: &str) -> Result<(), PassError> {
            self.0.remove(name).await
        }
        async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
            self.0.list(prefix).await
        }
    }

    #[test]
    fn f1_words_only_file_opens_with_the_words_alone() {
        let v = vault();
        let zip = bytes_of(&v.b, true);

        let seals = entry(&zip, ROOT_FILE);
        let json: serde_json::Value = serde_json::from_slice(&seals).unwrap();
        assert_eq!(json["seals"], serde_json::json!({}));
        assert_eq!(json["password_salt"], "");
        let file = parse_root(&seals).unwrap();
        assert!(LocalRoot::open_password(&file, PW).is_err());
        assert!(LocalRoot::open_secret(&file, "face-id", &[7; 32]).is_err());
        let opened = LocalRoot::open_phrase(&file, &root().2).unwrap();
        assert_eq!(
            opened.pass_root().as_bytes(),
            root().0.pass_root().as_bytes()
        );

        refused(
            &zip,
            &password(),
            BackupError::PasswordNotInBackup,
            "password",
        );
        let other = crate::local::LocalCreate::begin().unwrap().words();
        let other = other
            .iter()
            .map(|w| w.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        for bad in [other.as_str(), "not twelve words", ""] {
            let bad = BackupSecret::Words(Zeroizing::new(bad.into()));
            refused(&zip, &bad, BackupError::WrongWords, "words");
        }
    }

    #[test]
    fn words_only_manifest_tells_nothing_until_the_words_open_it() {
        let v = vault();
        let zip = bytes_of(&v.b, true);
        let m: serde_json::Value = serde_json::from_slice(&entry(&zip, MANIFEST)).unwrap();
        assert_eq!(
            m,
            serde_json::json!({"v": 2, "created_ms": 99, "device": "iPhone 17", "password_opens": false})
        );
        let closed = backup_peek_from(Cursor::new(&zip)).unwrap();
        assert_eq!(
            closed,
            BackupFileInfo {
                created_ms: 99,
                store_id: None,
                vaults: None,
                items: None,
                attachments: None,
                device: Some("iPhone 17".into()),
                password_opens: false,
            }
        );
        let open = backup_check_from(Cursor::new(&zip), &words()).unwrap();
        assert_eq!(
            (open.store_id, open.vaults, open.items, open.attachments),
            (Some(root().1.store_id), Some(1), Some(2), Some(1))
        );
    }

    #[test]
    fn normal_and_older_files_restore_with_password_or_words() {
        let v = vault();
        let new = bytes_of(&v.b, false);
        // What desktop writes today: no device, no flag.
        let old = block_on(backup_write(&v.b, 99)).unwrap();
        for (zip, device) in [(&new, Some("iPhone 17".to_string())), (&old, None)] {
            let i = backup_peek_from(Cursor::new(zip)).unwrap();
            assert_eq!((i.items, i.device.clone()), (Some(2), device));
            assert!(i.password_opens);
            let into = MemoryBackend::default();
            let r = block_on(backup_restore_from(Cursor::new(zip), &into, &words())).unwrap();
            assert_eq!(r, i);
            let mut want = all(&v.b);
            for (n, b) in &mut want {
                if n == ROOT_FILE {
                    *b = serde_json::to_vec(&root().1.without_device_secrets()).unwrap();
                }
            }
            assert_eq!(all(&into), want, "every file, byte for byte");
            let again = block_on(backup_restore_from(Cursor::new(zip), &into, &words()));
            assert_eq!(again.unwrap_err(), BackupError::AlreadyExists);
            assert_eq!(all(&into), want);
        }
        // The desktop functions read the new normal file.
        assert_eq!(backup_peek(&new).unwrap().items, 2);
        let into = MemoryBackend::default();
        block_on(backup_restore(&new, &into)).unwrap();
        assert!(backup_check_from(Cursor::new(&new), &password()).is_ok());
        let wrong = BackupSecret::Password(Zeroizing::new("Wrong-Horse-9-Battery".into()));
        refused(&new, &wrong, BackupError::WrongPassword, "wrong password");
    }

    #[test]
    fn f2_damaged_cut_foreign_and_newer_files_are_refused_unwritten() {
        let v = vault();
        for words_only in [false, true] {
            let zip = bytes_of(&v.b, words_only);
            for name in [ROOT_FILE, STORE_FILE, "att/a1/0", "att/a1/1", "att/a1/meta"] {
                let data = entry(&zip, name);
                let mut z = zip::ZipArchive::new(Cursor::new(&zip)).unwrap();
                let at = z.by_name(name).unwrap().data_start().unwrap() as usize;
                assert_eq!(&zip[at..at + data.len()], data);
                for off in [0, data.len() / 2, data.len() - 1] {
                    let mut bad = zip.clone();
                    bad[at + off] ^= 1;
                    refused(&bad, &words(), BackupError::Damaged, name);
                }
            }
            for keep in [zip.len() - 1, zip.len() / 2, 100, 43] {
                refused(&zip[..keep], &words(), BackupError::Damaged, "cut short");
            }
            // Any single flipped byte anywhere: a code or a whole file, never a panic.
            for i in 0..zip.len() {
                let mut bad = zip.clone();
                bad[i] ^= 0x10;
                let _ = backup_peek_from(Cursor::new(&bad));
            }
        }
        for foreign in [
            b"".to_vec(),
            b"not a zip".to_vec(),
            zip_of(&[("photo.jpg", b"x")]),
            zip_of(&[(MANIFEST, br#"{"name":"an extension"}"#)]),
        ] {
            refused(&foreign, &words(), BackupError::NotABackup, "foreign");
        }

        let zip = bytes_of(&v.b, false);
        let (m, r, s) = (
            entry(&zip, MANIFEST),
            entry(&zip, ROOT_FILE),
            entry(&zip, STORE_FILE),
        );
        let bump = |b: &[u8], v: u32| {
            let mut j: serde_json::Value = serde_json::from_slice(b).unwrap();
            j["v"] = v.into();
            serde_json::to_vec(&j).unwrap()
        };
        let newer = zip_of(&[(MANIFEST, br#"{"v":3}"#), ("future.bin", b"x")]);
        refused(&newer, &words(), BackupError::TooNew, "manifest");
        for (r, s) in [(bump(&r, 2), s.clone()), (r.clone(), bump(&s, 2))] {
            let z = zip_of(&[(MANIFEST, &m), (ROOT_FILE, &r), (STORE_FILE, &s)]);
            refused(&z, &words(), BackupError::TooNew, "root or store");
        }
        // Whole entries, but not the ones the manifest counted: the attachment is missing.
        let z = zip_of(&[(MANIFEST, &m), (ROOT_FILE, &r), (STORE_FILE, &s)]);
        refused(&z, &words(), BackupError::Damaged, "attachment missing");
        for name in [
            "../x",
            "/abs",
            "att/../x",
            "att/a/../../x",
            "other",
            "att/a",
        ] {
            let z = zip_of(&[
                (MANIFEST, &m),
                (ROOT_FILE, &r),
                (STORE_FILE, &s),
                (name, b"x"),
            ]);
            refused(&z, &words(), BackupError::Damaged, name);
        }
    }

    #[test]
    fn f3_a_change_while_writing_gives_one_moment_or_store_busy() {
        // A login saved while the first attempt copies the attachment: the file holds the later moment.
        let v = vault();
        let (id, vid) = (Uuid::new_v4(), v.vault);
        let once = Hooked(
            v.b.clone(),
            move |n: &str, reads: usize, b: &MemoryBackend| {
                if n == "att/a1/0" && reads < 8 {
                    put(b, vid, 0, id, "late");
                }
            },
            Mutex::new(0),
        );
        let d = Dir::new();
        let info = block_on(backup_write_file(&once, &d.file(), &opts(false))).unwrap();
        assert_eq!((info.items, d.count()), (Some(3), 1));
        let zip = std::fs::read(d.file()).unwrap();
        assert_eq!(
            Some(entry(&zip, STORE_FILE)),
            block_on(v.b.read(STORE_FILE)).unwrap()
        );

        // An attachment removed after the list was made: the next attempt has a list without it.
        let v = vault();
        let gone = Hooked(
            v.b.clone(),
            |n: &str, _: usize, b: &MemoryBackend| {
                if n == "att/a1/0" {
                    for n in ["att/a1/0", "att/a1/1", "att/a1/meta"] {
                        block_on(b.remove(n)).unwrap();
                    }
                }
            },
            Mutex::new(0),
        );
        let d = Dir::new();
        let info = block_on(backup_write_file(&gone, &d.file(), &opts(true))).unwrap();
        assert_eq!(info.attachments, Some(0));

        // It never stops changing: the store, then the root.
        for file in [STORE_FILE, ROOT_FILE] {
            let v = vault();
            let always = Hooked(
                v.b.clone(),
                move |n: &str, reads: usize, b: &MemoryBackend| {
                    if n == "att/a1/0" {
                        let mut x = block_on(b.read(file)).unwrap().unwrap();
                        x.extend(std::iter::repeat_n(b' ', reads));
                        block_on(b.write(file, &x)).unwrap();
                    }
                },
                Mutex::new(0),
            );
            let d = Dir::new();
            let r = block_on(backup_write_file(&always, &d.file(), &opts(false)));
            assert_eq!(r.unwrap_err(), BackupError::StoreBusy, "{file}");
            assert_eq!(d.count(), 0, "no file, no temporary file");
        }
    }

    #[test]
    fn f4_no_vault_is_never_backed_up() {
        let d = Dir::new();
        let v = vault();
        let earlier = d.0.join("earlier.bbpass-backup");
        block_on(backup_write_file(&v.b, &earlier, &opts(true))).unwrap();
        let before = std::fs::read(&earlier).unwrap();

        let none = MemoryBackend::default();
        let root_only = MemoryBackend::default();
        block_on(root().1.save(&root_only)).unwrap();
        let no_vaults = MemoryBackend::default();
        block_on(root().1.save(&no_vaults)).unwrap();
        block_on(no_vaults.write(STORE_FILE, br#"{"v":1,"vaults":[]}"#)).unwrap();
        for (b, want) in [
            (&none, BackupError::NoLocalVault),
            (&root_only, BackupError::EmptyStore),
            (&no_vaults, BackupError::EmptyStore),
        ] {
            let r = block_on(backup_write_file(b, &d.file(), &opts(true)));
            assert_eq!(r.unwrap_err(), want);
            assert_eq!(block_on(store_fingerprint(b)).unwrap(), None);
        }
        // The name of an earlier backup is not free either.
        let r = block_on(backup_write_file(&v.b, &earlier, &opts(true)));
        assert_eq!(r.unwrap_err(), BackupError::AlreadyExists);
        assert_eq!(d.count(), 1);
        assert_eq!(std::fs::read(&earlier).unwrap(), before);

        // A vault whose items are all deleted is still a vault.
        block_on(async {
            let t = LocalTransport::open(v.b.clone()).await.unwrap();
            for i in t.list_items(&v.vault, 0).await.unwrap().items {
                if !i.deleted {
                    t.delete_item(&v.vault, &i.id, i.revision).await.unwrap();
                }
            }
        });
        let info = block_on(backup_write_file(&v.b, &d.file(), &opts(true))).unwrap();
        assert_eq!((info.vaults, info.items), (Some(1), Some(0)));
    }

    /// A disk that is full after `left` bytes.
    struct Full(File, usize);
    impl Write for Full {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let n = b.len().min(self.1);
            if n == 0 && !b.is_empty() {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            self.1 -= n;
            self.0.write(&b[..n])
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
    impl Seek for Full {
        fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(p)
        }
    }

    #[test]
    fn f5_a_failed_write_leaves_no_file() {
        let v = vault();
        let d = Dir::new();
        let whole = bytes_of(&v.b, false).len();
        for left in (0..whole).step_by(97) {
            let r = block_on(write_file_via(&v.b, &d.file(), &opts(false), |f| {
                Full(f, left)
            }));
            assert_eq!(r.unwrap_err(), BackupError::Io, "{left}");
            assert_eq!(d.count(), 0, "{left}");
        }
        block_on(backup_write_file(&v.b, &d.file(), &opts(false))).unwrap();
        assert_eq!(d.count(), 1);
    }

    /// Fails write number `.1` after half of it reached the disk.
    struct FailAt(MemoryBackend, Mutex<usize>);
    impl LocalBackend for FailAt {
        async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError> {
            self.0.read(name).await
        }
        async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError> {
            let now = {
                let mut left = self.1.lock().unwrap();
                *left = left.wrapping_sub(1);
                *left == usize::MAX
            };
            if now {
                self.0.write(name, &bytes[..bytes.len() / 2]).await?;
                return Err(PassError::Cache("disk full".into()));
            }
            self.0.write(name, bytes).await
        }
        async fn remove(&self, name: &str) -> Result<(), PassError> {
            self.0.remove(name).await
        }
        async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
            self.0.list(prefix).await
        }
    }

    #[test]
    fn f5_a_failed_restore_leaves_nothing_and_a_retry_works() {
        let v = vault();
        let zip = bytes_of(&v.b, true);
        // Three attachment files, the store, the root.
        for at in 0..5 {
            let into = FailAt(MemoryBackend::default(), Mutex::new(at));
            let r = block_on(backup_restore_from(Cursor::new(&zip), &into, &words()));
            assert_eq!(r.unwrap_err(), BackupError::Io, "write {at}");
            assert!(all(&into.0).is_empty(), "write {at}");
            block_on(backup_restore_from(Cursor::new(&zip), &into, &words())).unwrap();
            assert_eq!(all(&into.0).len(), 5);
        }
    }

    #[test]
    fn fingerprint_follows_the_vault_not_the_device_seals() {
        let v = vault();
        let print = |b: &MemoryBackend| block_on(store_fingerprint(b)).unwrap().unwrap();
        let first = print(&v.b);
        assert_eq!(first.len(), 64);
        let mut file = root().1.clone();
        file.remove_secret("face-id");
        block_on(file.save(&v.b)).unwrap();
        assert_eq!(print(&v.b), first, "Face ID off is no change");
        file.phrase_saved = true;
        block_on(file.save(&v.b)).unwrap();
        let second = print(&v.b);
        assert_ne!(second, first);
        put(&v.b, v.vault, 0, Uuid::new_v4(), "new");
        assert_ne!(print(&v.b), second);
    }
}
