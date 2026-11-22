//! Export: encrypted Pass file (ZIP, AES-256 entries, 7-Zip compatible) and unencrypted CSV.
//!
//! # Encrypted Pass file (format `beebeeb`, version 1; task 60 imports it)
//!
//! A ZIP archive. Every entry is deflated and encrypted with WinZip AES-256 (AE-2) under the password the
//! user typed for the export (the zip crate derives the key with PBKDF2-HMAC-SHA1 and a random salt per
//! entry, as 7-Zip and WinZip do). A wrong password fails the entry's password check on read. Entries:
//!
//! * `beebeeb-pass.json`, always first:
//!   `{"format":"beebeeb-pass","version":1,"vaults":[{"id":"<uuid>","name":"…","icon":"…",
//!   "items":[{"id":"<uuid>","item":<Item v2 exactly as stored>}]}]}`.
//!   Vaults are in the order requested. All items are included, archived and trashed ones too (their
//!   `archived` / `trashed` stamps travel with them). `item.attachments[].key` is the key of the server
//!   blob and is obsolete in the file: an importer uploads the bytes again under a new key.
//! * `attachments/<item id>/<n>`: the plaintext bytes of `item.attachments[n]`, `n` counted from 0 in the
//!   order of that array (so no name from the data ever becomes a path).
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
//! with `=`, `+`, `-`, `@`, tab or CR gets a leading `'`, so a password that starts with `-` is changed in
//! the CSV. The CSV is lossy by design (custom fields, passkeys and attachments are left out); the
//! encrypted file is the lossless backup. CSV is plaintext, so it needs a step-up confirm token.
use std::io::{Cursor, Write};

use uuid::Uuid;
use zip::{AesMode, CompressionMethod, ZipWriter};

use crate::api::PassTransport;
use crate::attach;
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::error::PassError;
use crate::health;
use crate::http::HttpDriver;
use crate::model::Item;
use crate::sync::SyncClient;

/// Name of the JSON entry in the encrypted file.
pub const JSON_ENTRY: &str = "beebeeb-pass.json";
/// The CSV header.
pub const CSV_HEADER: [&str; 9] = [
    "title", "type", "username", "password", "url", "totp", "notes", "tags", "vault",
];

struct ExVault {
    id: Uuid,
    name: String,
    icon: String,
    items: Vec<(Uuid, Item)>,
}

/// Pulls the chosen vaults (in the order given; an unknown id is [`PassError::UnknownVault`]) and returns
/// their items, sorted by creation time then id for a stable file.
async fn collect<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
) -> Result<Vec<ExVault>, PassError> {
    if vault_ids.is_empty() {
        return Err(PassError::Format("no vault chosen".into()));
    }
    let infos = client.list_vaults(auth.pass_root()?).await?;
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

fn zip_err<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Encrypt(format!("zip: {e}"))
}

/// Writes the encrypted Pass file (see the module docs). The export and the importer's round-trip test
/// share it, so the file an importer is tested against is the file the export writes.
pub struct ArchiveWriter {
    zip: ZipWriter<Cursor<Vec<u8>>>,
    password: String,
}

fn entry_opts(password: &str) -> zip::write::FileOptions<'_, 'static, ()> {
    zip::write::FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .with_aes_encryption(AesMode::Aes256, password)
}

impl ArchiveWriter {
    /// Starts the file with its `beebeeb-pass.json` entry. The password is used as typed (its UTF-8
    /// bytes, no trimming or normalisation); an empty one is refused.
    pub fn new(file_password: &str, json: &[u8]) -> Result<Self, PassError> {
        if file_password.is_empty() {
            return Err(PassError::Format("empty file password".into()));
        }
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(JSON_ENTRY, entry_opts(file_password))
            .map_err(zip_err)?;
        zip.write_all(json).map_err(zip_err)?;
        Ok(Self {
            zip,
            password: file_password.to_string(),
        })
    }

    /// Adds `attachments/<item id>/<n>`.
    pub fn attachment(&mut self, item_id: &Uuid, n: usize, bytes: &[u8]) -> Result<(), PassError> {
        self.zip
            .start_file(
                format!("attachments/{item_id}/{n}"),
                entry_opts(&self.password),
            )
            .map_err(zip_err)?;
        self.zip.write_all(bytes).map_err(zip_err)
    }

    pub fn finish(self) -> Result<Vec<u8>, PassError> {
        Ok(self.zip.finish().map_err(zip_err)?.into_inner())
    }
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
/// WinZip AES derives its key with PBKDF2-HMAC-SHA1 x1000, which is cheap to brute-force, so the password
/// itself must carry the strength. The generated 5-word passphrase the export screen offers passes.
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

/// The encrypted Pass file (see the module docs) for `vault_ids`, protected by `file_password`.
pub async fn export_encrypted<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    vault_ids: &[Uuid],
    file_password: &str,
) -> Result<Vec<u8>, PassError> {
    check_file_password(file_password)?;
    let vaults = collect(auth, client, vault_ids).await?;
    let doc: Vec<VaultDoc<'_>> = vaults
        .iter()
        .map(|v| (v.id, v.name.as_str(), v.icon.as_str(), v.items.as_slice()))
        .collect();
    let mut out = ArchiveWriter::new(file_password, &document(&doc)?)?;
    for v in &vaults {
        for (item_id, item) in &v.items {
            for (n, att) in item.attachments.iter().enumerate() {
                let bytes = attach::attach_download(auth, client, &v.id, item_id, &att.id).await?;
                out.attachment(item_id, n, &bytes)?;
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
    let vaults = collect(auth, client, vault_ids).await?;
    let mut w = csv::WriterBuilder::new().from_writer(Vec::new());
    let fail = |e: csv::Error| PassError::Format(e.to_string());
    w.write_record(CSV_HEADER).map_err(fail)?;
    for v in &vaults {
        for (_, item) in v.items.iter().filter(|(_, i)| i.trashed.is_none()) {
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
            w.write_record(row.iter().map(|c| defuse(c)))
                .map_err(fail)?;
        }
    }
    w.into_inner().map_err(|e| PassError::Format(e.to_string()))
}
