//! Export: encrypted Pass file (Beebeeb export format v2) and unencrypted CSV.
//!
//! # Encrypted Pass file (`.bbpass`, container version 2)
//!
//! ```text
//! header  = "BEEBPASS" (8) || version 0x02 (1) || kdf 0x01 (1) || salt (16)
//! file    = header || nonce (12) || AES-256-GCM(key, payload, aad = header)
//! key     = HKDF-SHA256(Argon2id(password, salt), "beebeeb/pass/export-file/v2")
//! payload = entry*,  entry = name_len u32 LE || name (UTF-8) || len u64 LE || bytes
//! ```
//!
//! Every primitive is core's: Argon2id is `kdf::derive_master_key` (the vault's own parameters, 256 MiB,
//! 4 passes, 2 lanes; kdf id `0x01` names them so a later file can change them), the subkey is
//! `kdf::derive_file_subkey` and the AEAD is `encrypt::seal_raw_with_aad`. The header is the AAD, so a
//! changed version, kdf id or salt fails like a wrong password; a flipped byte anywhere fails the tag. The
//! password is used as typed (its UTF-8 bytes, no trimming or normalisation). The file is not a zip.
//!
//! Container version 1 (until 2026-12) was a zip with WinZip AES-256 entries (PBKDF2-HMAC-SHA1 x1000);
//! the importer still reads it. The entries are the same in both:
//!
//! * `beebeeb-pass.json`, always first:
//!   `{"format":"beebeeb-pass","version":1,"vaults":[{"id":"<uuid>","name":"…","icon":"…",
//!   "items":[{"id":"<uuid>","item":<Item v2 exactly as stored>}]}]}`.
//!   Vaults are in the order requested. All items are included, archived and trashed ones too (their
//!   `archived` / `trashed` stamps travel with them). `item.attachments[].key` is the key of the server
//!   blob and is obsolete in the file: an importer uploads the bytes again under a new key.
//! * `attachments/<item id>/<n>`: the plaintext bytes of `item.attachments[n]`, `n` counted from 0 in the
//!   order of that array (so no name from the data ever becomes a path); absent when the file could not be
//!   fetched; `n` never shifts.
//!
//! Item ids are unique per file; an importer should still create fresh ids. Unknown JSON keys must be
//! ignored (and `Item.extra` is kept), so later versions can add keys.
//!
//! # CSV
//!
//! Header `title,type,username,password,url,totp,notes,tags,vault`, one row per item that is not in the
//! trash, UTF-8, `\n` line ends, fields quoted when they hold `,` `"` or a line break (quotes doubled).
//! `username` and `password` are the item's fields named `Username` (else `User`, `Email`) and `Password`;
//! `url` is the first URL; `tags` are joined with `;`. Spreadsheet formula injection: a cell that starts
//! with `=`, `+`, `-`, `@`, tab or CR gets a leading `'`, except the password, which is written as it is: another
//! app would import a wrong one. The CSV is lossy by design (custom fields, passkeys and attachments are left out); the
//! encrypted file is the lossless backup. CSV is plaintext, so it needs a step-up confirm token.
use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::{FileKey, derive_file_subkey, derive_master_key};
use rand::RngCore;
use serde::Serialize;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::api::PassTransport;
use crate::attach;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::{PassError, TransportError};
use crate::health;
use crate::http::HttpDriver;
use crate::model::Item;
use crate::sync::SyncClient;
use beebeeb_core::product_keys::ProductKey;

/// Name of the JSON entry in the encrypted file.
pub const JSON_ENTRY: &str = "beebeeb-pass.json";
/// The CSV header.
pub const CSV_HEADER: [&str; 9] = [
    "title", "type", "username", "password", "url", "totp", "notes", "tags", "vault",
];
const PASSWORD_COLUMN: usize = 3;

struct ExVault {
    id: Uuid,
    name: String,
    icon: String,
    items: Vec<(Uuid, Item)>,
}

/// Pulls the chosen vaults (in the order given; an unknown id is [`PassError::UnknownVault`]) and returns
/// their items, sorted by creation time then id for a stable file.
async fn collect<T: PassTransport, C: PassCache>(
    root: &ProductKey,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
) -> Result<Vec<ExVault>, PassError> {
    if vault_ids.is_empty() {
        return Err(PassError::Format("no vault chosen".into()));
    }
    let infos = client.list_vaults(root).await?;
    let mut out = Vec::with_capacity(vault_ids.len());
    for id in vault_ids {
        let info = infos
            .iter()
            .find(|v| v.id == *id)
            .ok_or(PassError::UnknownVault(*id))?;
        client.pull(id).await?;
        let mut items: Vec<(Uuid, Item)> = client
            .cache()
            .list_items(id)?
            .into_iter()
            .map(|(i, c)| (i, c.item))
            .collect();
        items.sort_by_key(|(id, item)| (item.created, *id));
        out.push(ExVault {
            id: *id,
            name: info.name.clone(),
            icon: info.icon.clone(),
            items,
        });
    }
    Ok(out)
}

/// First bytes of an encrypted Pass file.
pub const FILE_MAGIC: &[u8; 8] = b"BEEBPASS";
/// Container version this writer produces.
pub const FILE_VERSION: u8 = 2;
/// Key derivation id: core's `derive_master_key` (Argon2id, 256 MiB, 4 passes, 2 lanes).
const KDF_CORE_ARGON2ID: u8 = 1;
const SALT_LEN: usize = 16;
const HEADER_LEN: usize = FILE_MAGIC.len() + 2 + SALT_LEN;
const FILE_KEY_INFO: &[u8] = b"beebeeb/pass/export-file/v2";

/// True when `bytes` start like an encrypted Pass file of container version 2 or later (not the old zip).
pub fn is_export_file(bytes: &[u8]) -> bool {
    bytes.starts_with(FILE_MAGIC)
}

fn file_key(password: &str, salt: &[u8]) -> Result<FileKey, PassError> {
    let stretched = derive_master_key(password, salt)
        .map_err(|e| PassError::Encrypt(format!("kdf: {e}")))?
        .to_bytes();
    Ok(derive_file_subkey(
        &FileKey::from_bytes(*stretched),
        FILE_KEY_INFO,
    ))
}

/// Writes the encrypted Pass file (see the module docs). The export and the importer's round-trip test
/// share it, so the file an importer is tested against is the file the export writes.
pub struct ArchiveWriter {
    key: FileKey,
    header: [u8; HEADER_LEN],
    payload: Zeroizing<Vec<u8>>,
}

impl ArchiveWriter {
    /// Starts the file with its `beebeeb-pass.json` entry and derives the file key (Argon2id, so this
    /// takes about a second). The password is used as typed; an empty one is refused.
    pub fn new(file_password: &str, json: &[u8]) -> Result<Self, PassError> {
        if file_password.is_empty() {
            return Err(PassError::Format("empty file password".into()));
        }
        let mut salt = [0u8; SALT_LEN];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        let mut header = [0u8; HEADER_LEN];
        header[..8].copy_from_slice(FILE_MAGIC);
        header[8] = FILE_VERSION;
        header[9] = KDF_CORE_ARGON2ID;
        header[10..].copy_from_slice(&salt);
        let mut w = Self {
            key: file_key(file_password, &salt)?,
            header,
            payload: Zeroizing::new(Vec::with_capacity(json.len() + 64)),
        };
        w.entry(JSON_ENTRY, json);
        Ok(w)
    }

    fn entry(&mut self, name: &str, bytes: &[u8]) {
        let need = self.payload.len() + 12 + name.len() + bytes.len();
        if need > self.payload.capacity() {
            // Grow by hand so the old buffer (plaintext) is wiped rather than left behind by a realloc.
            let mut bigger =
                Zeroizing::new(Vec::with_capacity(need.max(self.payload.capacity() * 2)));
            bigger.extend_from_slice(&self.payload);
            self.payload = bigger;
        }
        self.payload
            .extend_from_slice(&(name.len() as u32).to_le_bytes());
        self.payload.extend_from_slice(name.as_bytes());
        self.payload
            .extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        self.payload.extend_from_slice(bytes);
    }

    /// Adds `attachments/<item id>/<n>`.
    pub fn attachment(&mut self, item_id: &Uuid, n: usize, bytes: &[u8]) -> Result<(), PassError> {
        self.entry(&format!("attachments/{item_id}/{n}"), bytes);
        Ok(())
    }

    /// Seals the payload: `header || nonce || AES-256-GCM(key, payload, aad = header)`.
    pub fn finish(self) -> Result<Vec<u8>, PassError> {
        let sealed = seal_raw_with_aad(&self.key, &self.payload, &self.header)
            .map_err(|e| PassError::Encrypt(e.to_string()))?;
        let mut out = Vec::with_capacity(HEADER_LEN + sealed.len());
        out.extend_from_slice(&self.header);
        out.extend_from_slice(&sealed);
        Ok(out)
    }
}

fn take<'a>(rest: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    if rest.len() < n {
        return None;
    }
    let (a, b) = rest.split_at(n);
    *rest = b;
    Some(a)
}

/// One entry of an opened file: its name and plaintext bytes (wiped on drop).
pub type FileEntry = (String, Zeroizing<Vec<u8>>);

/// Opens an encrypted Pass file of container version 2 and returns its entries in file order.
///
/// Not this format (no magic): `PassError::Format("not_export_file")`; an unknown version or kdf id:
/// `PassError::Format("unsupported_export_version")`; wrong password or any changed byte:
/// `PassError::Auth("wrong_password_or_damaged")` (AES-GCM cannot tell them apart).
pub fn open_file(file: &[u8], file_password: &str) -> Result<Vec<FileEntry>, PassError> {
    if !is_export_file(file) || file.len() < HEADER_LEN {
        return Err(PassError::Format("not_export_file".into()));
    }
    let (header, sealed) = file.split_at(HEADER_LEN);
    if header[8] != FILE_VERSION || header[9] != KDF_CORE_ARGON2ID {
        return Err(PassError::Format("unsupported_export_version".into()));
    }
    let wrong = || PassError::Auth("wrong_password_or_damaged".into());
    if file_password.is_empty() {
        return Err(wrong());
    }
    let key = file_key(file_password, &header[10..])?;
    let payload = Zeroizing::new(open_raw_with_aad(&key, sealed, header).map_err(|_| wrong())?);
    // Authenticated, so a bad layout here is a writer bug, not an attack; still refuse it cleanly.
    let bad = || PassError::Format("damaged export file".into());
    let mut rest: &[u8] = &payload;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let n = take(&mut rest, 4).ok_or_else(bad)?;
        let n = u32::from_le_bytes(n.try_into().map_err(|_| bad())?) as usize;
        let name = take(&mut rest, n).ok_or_else(bad)?;
        let name = String::from_utf8(name.to_vec()).map_err(|_| bad())?;
        let len = take(&mut rest, 8).ok_or_else(bad)?;
        let len = usize::try_from(u64::from_le_bytes(len.try_into().map_err(|_| bad())?))
            .map_err(|_| bad())?;
        let bytes = take(&mut rest, len).ok_or_else(bad)?;
        out.push((name, Zeroizing::new(bytes.to_vec())));
    }
    if out.first().map(|(n, _)| n.as_str()) != Some(JSON_ENTRY) {
        return Err(bad());
    }
    Ok(out)
}

/// One vault as `(id, name, icon, items)`.
pub type VaultDoc<'a> = (Uuid, &'a str, &'a str, &'a [(Uuid, Item)]);

/// The `beebeeb-pass.json` document for vaults given as `(id, name, icon, items)`.
pub fn document(vaults: &[VaultDoc<'_>]) -> Result<Vec<u8>, PassError> {
    let json = serde_json::json!({
        "format": "beebeeb-pass",
        "version": 1,
        "vaults": vaults.iter().map(|(id, name, icon, items)| serde_json::json!({
            "id": id,
            "name": name,
            "icon": icon,
            "items": items.iter().map(|(id, item)| serde_json::json!({"id": id, "item": item})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    });
    serde_json::to_vec(&json).map_err(|e| PassError::Format(e.to_string()))
}

/// Lowest [`health::strength`] score (0-4) accepted as an export file password: "strong".
///
/// The file key comes from Argon2id, but a backup file can be attacked offline forever, so the password must
/// carry real strength too. The generated 5-word passphrase the export screen offers passes.
pub const MIN_FILE_PASSWORD_SCORE: u8 = 4;

/// Refuses an empty or weak export file password (same estimator as the health report and generator).
pub fn check_file_password(file_password: &str) -> Result<(), PassError> {
    if file_password.is_empty() {
        return Err(PassError::Format("empty file password".into()));
    }
    if health::strength(file_password).score < MIN_FILE_PASSWORD_SCORE {
        return Err(PassError::Format("file password too weak".into()));
    }
    Ok(())
}

/// One attachment that could not be fetched for an export: vault name, item title, file name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingFile {
    pub vault: String,
    pub item: String,
    pub file: String,
}

/// The encrypted Pass file with the files that could not be fetched named.
#[derive(Debug)]
pub struct ExportReport {
    pub file: Vec<u8>,
    pub missing: Vec<MissingFile>,
}

/// What an export that goes on lost, and how many silent failures came in a row.
#[derive(Default)]
pub(crate) struct Lost {
    pub(crate) missing: Vec<MissingFile>,
    pub(crate) short: Vec<Uuid>,
    silent: u8,
}

impl Lost {
    pub(crate) fn came(&mut self) {
        self.silent = 0;
    }

    /// A file that failed. Some errors end the whole export, some are named and the export goes on.
    pub(crate) fn note(&mut self, e: PassError, file: MissingFile) -> Result<(), PassError> {
        if e.plan_refusal().is_some()
            || matches!(e, PassError::Transport(TransportError::Http { status: 401, .. }))
        {
            return Err(e);
        }
        match &e {
            PassError::Transport(
                TransportError::Network(_)
                | TransportError::Http {
                    status: 429 | 500..=599,
                    ..
                },
            ) => {
                self.silent = self.silent.saturating_add(1);
                if self.silent >= 3 {
                    return Err(e);
                }
                self.missing.push(file);
            }
            PassError::Transport(_) | PassError::Decrypt | PassError::Limit(_) => {
                self.silent = 0;
                self.missing.push(file);
            }
            _ => return Err(e),
        }
        Ok(())
    }
}

/// The encrypted Pass file (see the module docs) for `vault_ids`, protected by `file_password`.
pub async fn export_encrypted<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
) -> Result<Vec<u8>, PassError> {
    export_encrypted_inner(auth, client, vault_ids, file_password, None).await
}

/// Like [`export_encrypted`], naming the files that could not be fetched instead of stopping.
pub async fn export_encrypted_report<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
) -> Result<ExportReport, PassError> {
    let mut lost = Lost::default();
    let file = export_encrypted_inner(auth, client, vault_ids, file_password, Some(&mut lost)).await?;
    Ok(ExportReport {
        file,
        missing: lost.missing,
    })
}

async fn export_encrypted_inner<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
    mut lost: Option<&mut Lost>,
) -> Result<Vec<u8>, PassError> {
    check_file_password(file_password)?;
    let vaults = collect(auth.pass_root()?, client, vault_ids).await?;
    let mut out = archive(&vaults, file_password)?;
    for v in &vaults {
        for (item_id, item) in &v.items {
            for (n, att) in item.attachments.iter().enumerate() {
                let got = attach::attach_download(auth, client, &v.id, item_id, &att.id).await;
                match got {
                    Ok(bytes) => {
                        if let Some(l) = lost.as_deref_mut() {
                            l.came();
                        }
                        out.attachment(item_id, n, &bytes)?;
                    }
                    Err(e) => match lost.as_deref_mut() {
                        None => return Err(e),
                        Some(l) => l.note(
                            e,
                            MissingFile {
                                vault: v.name.clone(),
                                item: item.title.clone(),
                                file: att.name.clone(),
                            },
                        )?,
                    },
                }
            }
        }
    }
    out.finish()
}

fn archive(vaults: &[ExVault], file_password: &str) -> Result<ArchiveWriter, PassError> {
    let doc: Vec<VaultDoc<'_>> = vaults
        .iter()
        .map(|v| (v.id, v.name.as_str(), v.icon.as_str(), v.items.as_slice()))
        .collect();
    ArchiveWriter::new(file_password, &document(&doc)?)
}

/// [`export_encrypted`] for a local (offline) vault set: `root` is the local root, there is no account and
/// no network. Attachment blobs are read through the client's (local) transport and included: a backup
/// that dropped them would lose data.
pub async fn export_encrypted_local<T: PassTransport, C: PassCache>(
    root: &ProductKey,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
) -> Result<Vec<u8>, PassError> {
    export_encrypted_local_inner(root, client, vault_ids, file_password, None).await
}

/// [`export_encrypted_report`] for a local (offline) vault set.
pub async fn export_encrypted_local_report<T: PassTransport, C: PassCache>(
    root: &ProductKey,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
) -> Result<ExportReport, PassError> {
    let mut lost = Lost::default();
    let file =
        export_encrypted_local_inner(root, client, vault_ids, file_password, Some(&mut lost)).await?;
    Ok(ExportReport {
        file,
        missing: lost.missing,
    })
}

async fn export_encrypted_local_inner<T: PassTransport, C: PassCache>(
    root: &ProductKey,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
    mut lost: Option<&mut Lost>,
) -> Result<Vec<u8>, PassError> {
    check_file_password(file_password)?;
    let vaults = collect(root, client, vault_ids).await?;
    let mut out = archive(&vaults, file_password)?;
    for v in &vaults {
        for (item_id, item) in &v.items {
            for (n, att) in item.attachments.iter().enumerate() {
                let got = attach::download(client, &v.id, item_id, &att.id).await;
                match got {
                    Ok(bytes) => {
                        if let Some(l) = lost.as_deref_mut() {
                            l.came();
                        }
                        out.attachment(item_id, n, &bytes)?;
                    }
                    Err(e) => match lost.as_deref_mut() {
                        None => return Err(e),
                        Some(l) => l.note(
                            e,
                            MissingFile {
                                vault: v.name.clone(),
                                item: item.title.clone(),
                                file: att.name.clone(),
                            },
                        )?,
                    },
                }
            }
        }
    }
    out.finish()
}

/// Neutralises spreadsheet formulas: a leading `=`, `+`, `-`, `@`, tab or CR gets a `'` in front.
fn defuse(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

fn field<'a>(item: &'a Item, names: &[&str]) -> &'a str {
    names
        .iter()
        .find_map(|n| {
            item.fields
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case(n) && !f.value.is_empty())
        })
        .map(|f| f.value.as_str())
        .unwrap_or("")
}

/// Header `title,type,username,password,url,totp,notes,tags,vault`; needs a step-up token.
///
/// The token is the result of the password step-up (`account::step_up_with`). It is not checked against the
/// server here (the export reads only data this device already holds); an empty one is refused so the UI
/// cannot skip the step. This is a speed bump for the person at the keyboard, not a barrier: the same unlocked
/// session already returns every item in plaintext to the page, and `exportEncrypted` takes a file password with
/// no step-up at all.
pub async fn export_csv<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    confirm_token: &str,
) -> Result<Vec<u8>, PassError> {
    if confirm_token.trim().is_empty() {
        return Err(PassError::Auth("step_up_required".into()));
    }
    let vaults = collect(auth.pass_root()?, client, vault_ids).await?;
    csv_of(&vaults)
}

/// [`export_csv`] for a local (offline) vault set; the same empty-token speed bump applies.
pub async fn export_csv_local<T: PassTransport, C: PassCache>(
    root: &ProductKey,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    confirm_token: &str,
) -> Result<Vec<u8>, PassError> {
    if confirm_token.trim().is_empty() {
        return Err(PassError::Auth("step_up_required".into()));
    }
    let vaults = collect(root, client, vault_ids).await?;
    csv_of(&vaults)
}

fn csv_of(vaults: &[ExVault]) -> Result<Vec<u8>, PassError> {
    let mut w = csv::WriterBuilder::new().from_writer(Vec::new());
    let fail = |e: csv::Error| PassError::Format(e.to_string());
    w.write_record(CSV_HEADER).map_err(fail)?;
    for v in vaults {
        // Plaintext: the key entry (the 12 words) stays out; the encrypted export keeps it.
        for (_, item) in v
            .items
            .iter()
            .filter(|(_, i)| i.trashed.is_none() && !i.is_key_entry())
        {
            let row = [
                item.title.clone(),
                item.item_type.name(),
                field(item, &["Username", "User", "Email"]).to_string(),
                field(item, &["Password"]).to_string(),
                item.urls.first().cloned().unwrap_or_default(),
                item.totp.clone().unwrap_or_default(),
                item.notes.clone(),
                item.tags.join(";"),
                v.name.clone(),
            ];
            let cells = row.iter().enumerate().map(|(n, c)| {
                if n == PASSWORD_COLUMN {
                    c.clone()
                } else {
                    defuse(c)
                }
            });
            w.write_record(cells).map_err(fail)?;
        }
    }
    w.into_inner().map_err(|e| PassError::Format(e.to_string()))
}

// ---------------------------------------------------------------------------------------------------------
// FIDO Credential Exchange (CXF) export
// ---------------------------------------------------------------------------------------------------------

/// Credential Exchange Format header version this writer produces.
pub const CXF_VERSION: (u32, u32) = (1, 0);

fn b64u(bytes: &[u8]) -> String {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    URL_SAFE_NO_PAD.encode(bytes)
}

/// `{"fieldType": kind, "value": v}`, the CXF EditableField.
fn cxf_ef(kind: &str, v: &str) -> serde_json::Value {
    serde_json::json!({"fieldType": kind, "value": v})
}

fn cxf_kind(k: crate::model::FieldKind) -> &'static str {
    use crate::model::FieldKind::*;
    match k {
        Hidden | Pin | SshPrivate | Otp => "concealed-string",
        Email => "email",
        Date => "date",
        Month => "year-month",
        Text | Url | Phone | Multiline | SshPublic => "string",
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        if let Some(v) = hex {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The CXF `totp` credential for an item's `totp` (an `otpauth://` URI or a bare base32 secret).
fn cxf_totp(totp: &str, username: &str) -> Option<serde_json::Value> {
    let totp = totp.trim();
    if totp.is_empty() {
        return None;
    }
    let (mut secret, mut issuer, mut alg, mut digits, mut period) = (
        totp.to_string(),
        String::new(),
        "sha1".to_string(),
        6u64,
        30u64,
    );
    if totp.to_ascii_lowercase().starts_with("otpauth://") {
        secret.clear();
        let query = totp.split_once('?').map(|(_, q)| q).unwrap_or("");
        for kv in query.split('&') {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            let v = pct_decode(v);
            match k.to_ascii_lowercase().as_str() {
                "secret" => secret = v,
                "issuer" => issuer = v,
                "algorithm" => alg = v.to_ascii_lowercase(),
                "digits" => digits = v.parse().unwrap_or(6),
                "period" => period = v.parse().unwrap_or(30),
                _ => {}
            }
        }
    }
    let secret: String = secret.chars().filter(|c| !c.is_whitespace()).collect();
    if secret.is_empty() {
        return None;
    }
    Some(serde_json::json!({
        "type": "totp", "secret": secret, "period": period, "digits": digits,
        "username": username, "algorithm": alg, "issuer": issuer,
    }))
}

/// One Pass item as a CXF item (see [`cxf_document`]).
fn cxf_item(id: &Uuid, item: &Item) -> serde_json::Value {
    use crate::model::ItemType as T;
    use std::collections::HashSet;
    let mut creds: Vec<serde_json::Value> = Vec::new();
    let mut used: HashSet<&str> = HashSet::new();
    let mut take = |names: &[&'static str]| -> String {
        for n in names {
            if let Some(f) = item
                .fields
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case(n) && !f.value.is_empty())
            {
                used.insert(*n);
                return f.value.clone();
            }
        }
        String::new()
    };
    let put = |c: &mut Vec<serde_json::Value>, kind: &str, parts: Vec<(&str, &str, String)>| {
        let mut o = serde_json::Map::new();
        o.insert("type".into(), kind.into());
        for (k, ft, v) in parts {
            if !v.is_empty() {
                o.insert(k.into(), cxf_ef(ft, &v));
            }
        }
        if o.len() > 1 {
            c.push(o.into());
        }
    };
    let mut username = String::new();
    match item.item_type {
        T::Card => {
            let parts = vec![
                ("number", "string", take(&["Number"])),
                ("fullName", "string", take(&["Cardholder"])),
                ("verificationNumber", "concealed-string", take(&["CVC"])),
                ("pin", "concealed-string", take(&["PIN"])),
                ("expiryDate", "year-month", take(&["Expiry"])),
            ];
            put(&mut creds, "credit-card", parts);
        }
        T::Wifi => {
            let parts = vec![
                ("ssid", "string", take(&["SSID"])),
                ("passphrase", "concealed-string", take(&["Password"])),
                (
                    "networkSecurityType",
                    "wifi-network-security-type",
                    take(&["Security"]),
                ),
            ];
            put(&mut creds, "wifi", parts);
        }
        T::ApiCredential => {
            let parts = vec![
                ("username", "string", take(&["Key ID"])),
                ("key", "concealed-string", take(&["Secret"])),
                ("url", "string", take(&["Endpoint"])),
            ];
            put(&mut creds, "api-key", parts);
        }
        T::Login | T::Password => {
            username = take(&["Username", "User", "Email"]);
            let parts = vec![
                ("username", "string", username.clone()),
                ("password", "concealed-string", take(&["Password"])),
            ];
            put(&mut creds, "basic-auth", parts);
        }
        _ => {}
    }
    if let Some(t) = item.totp.as_deref().and_then(|t| cxf_totp(t, &username)) {
        creds.push(t);
    }
    for p in &item.passkeys {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;
        let Ok(der) = STANDARD.decode(&p.key) else {
            continue;
        };
        creds.push(serde_json::json!({
            "type": "passkey", "credentialId": p.credential_id, "rpId": p.rp_id, "username": p.user_name,
            "userDisplayName": p.user_name, "userHandle": p.user_handle, "key": b64u(&der),
        }));
    }
    if !item.notes.is_empty() {
        creds.push(serde_json::json!({"type": "note", "content": cxf_ef("string", &item.notes)}));
    }
    // Everything not consumed above (and section fields) travels as custom fields; empty values are dropped.
    let mut custom: Vec<serde_json::Value> = Vec::new();
    for f in &item.fields {
        if f.value.is_empty() || used.iter().any(|n| f.name.eq_ignore_ascii_case(n)) {
            continue;
        }
        let mut v = cxf_ef(cxf_kind(f.kind), &f.value);
        v["label"] = f.name.clone().into();
        custom.push(v);
    }
    for s in &item.sections {
        for f in s.fields.iter().filter(|f| !f.value.is_empty()) {
            let mut v = cxf_ef(cxf_kind(f.kind), &f.value);
            v["label"] = format!("{}: {}", s.name, f.name).into();
            custom.push(v);
        }
    }
    if !custom.is_empty() {
        creds.push(serde_json::json!({"type": "custom-fields", "fields": custom}));
    }
    serde_json::json!({
        "id": b64u(id.as_bytes()),
        "creationAt": item.created / 1000,
        "modifiedAt": item.updated / 1000,
        "title": item.title,
        "favorite": item.favorite,
        "scope": {"urls": item.urls, "androidApps": []},
        "tags": item.tags,
        "credentials": creds,
    })
}

/// The Credential Exchange Format (FIDO Alliance, Proposed Standard) document for the vaults: one account
/// holding every item that is not in the trash, one collection per vault. Passkeys carry their private key
/// (PKCS#8, base64url), so the bytes are plaintext secrets: the caller must not store them. Attachments are
/// not part of it. Timestamps are unix seconds; `now_ms` stamps the header.
pub fn cxf_document(vaults: &[VaultDoc<'_>], now_ms: i64) -> Result<Vec<u8>, PassError> {
    let mut items = Vec::new();
    let mut collections = Vec::new();
    for (vid, name, _icon, list) in vaults {
        let mut linked = Vec::new();
        // Plaintext: the key entry (the 12 words) stays out.
        for (id, item) in list
            .iter()
            .filter(|(_, i)| i.trashed.is_none() && !i.is_key_entry())
        {
            linked.push(serde_json::json!({"item": b64u(id.as_bytes())}));
            items.push(cxf_item(id, item));
        }
        collections.push(serde_json::json!({
            "id": b64u(vid.as_bytes()), "title": name, "subtitle": "", "items": linked, "subCollections": [],
        }));
    }
    let json = serde_json::json!({
        "version": {"major": CXF_VERSION.0, "minor": CXF_VERSION.1},
        "exporterRpId": "pass.beebeeb.io",
        "exporterDisplayName": "Beebeeb Pass",
        "timestamp": now_ms / 1000,
        "accounts": [{
            "id": b64u(Uuid::nil().as_bytes()),
            "username": "", "email": "", "fullName": "",
            "collections": collections,
            "items": items,
        }],
    });
    serde_json::to_vec(&json).map_err(|e| PassError::Format(e.to_string()))
}

/// Credential Exchange (CXF) JSON for `vault_ids`; see [`cxf_document`]. Plaintext: the caller (iOS, behind
/// the system's own confirmation) hands it straight to the system and keeps no copy.
pub async fn export_cxf<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    now_ms: i64,
) -> Result<Vec<u8>, PassError> {
    cxf_from(auth.pass_root()?, client, vault_ids, now_ms).await
}

/// [`export_cxf`] for a local (offline) vault set: `root` is the local root, no account.
pub async fn export_cxf_local<T: PassTransport, C: PassCache>(
    root: &ProductKey,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    now_ms: i64,
) -> Result<Vec<u8>, PassError> {
    cxf_from(root, client, vault_ids, now_ms).await
}

async fn cxf_from<T: PassTransport, C: PassCache>(
    root: &ProductKey,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    now_ms: i64,
) -> Result<Vec<u8>, PassError> {
    let vaults = collect(root, client, vault_ids).await?;
    let doc: Vec<VaultDoc<'_>> = vaults
        .iter()
        .map(|v| (v.id, v.name.as_str(), v.icon.as_str(), v.items.as_slice()))
        .collect();
    cxf_document(&doc, now_ms)
}
