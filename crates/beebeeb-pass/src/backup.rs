//! Local-store backup file (po-13): one ZIP (stored entries, no zip encryption) of `manifest.json`,
//! `root.json` (device seals stripped), `store.json` and `att/**`. Everything in it is already ciphertext;
//! it opens with the password or the phrase, like the live store.
use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::PassError;
use crate::local::{LocalRootFile, ROOT_FILE};
use crate::store::{LocalBackend, ATT_PREFIX, STORE_FILE};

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
    let (vaults, items) = count_store(&store)?;
    let mut names = backend.list(ATT_PREFIX).await?;
    names.sort();
    let mut atts = std::collections::BTreeSet::new();
    for n in &names {
        if let Some(a) = att_id(n) {
            atts.insert(a.to_string());
        }
    }
    let manifest = Manifest {
        v: BACKUP_V,
        created_ms: now_ms,
        store_id: root.store_id,
        vaults,
        items,
        attachments: atts.len(),
    };
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut put = |name: &str, bytes: &[u8]| -> Result<(), PassError> {
        z.start_file(name, opts).map_err(zip_err)?;
        z.write_all(bytes).map_err(io_err)
    };
    put(
        MANIFEST,
        &serde_json::to_vec(&manifest).map_err(|e| PassError::Format(e.to_string()))?,
    )?;
    put(
        ROOT_FILE,
        &serde_json::to_vec(&root).map_err(|e| PassError::Format(e.to_string()))?,
    )?;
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
