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
use beebeeb_core::product_keys::ProductKey;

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
    let vaults = collect(auth.pass_root()?, client, vault_ids).await?;
    let mut out = archive(&vaults, file_password)?;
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
    check_file_password(file_password)?;
    let vaults = collect(root, client, vault_ids).await?;
    let mut out = archive(&vaults, file_password)?;
    for v in &vaults {
        for (item_id, item) in &v.items {
            for (n, att) in item.attachments.iter().enumerate() {
                let bytes = attach::download(client, &v.id, item_id, &att.id).await?;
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

// ---------------------------------------------------------------------------------------------------------
// FIDO Credential Exchange (CXF) export
// ---------------------------------------------------------------------------------------------------------

/// Credential Exchange Format header version this writer produces.
pub const CXF_VERSION: (u32, u32) = (1, 0);

fn b64u(bytes: &[u8]) -> String {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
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
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine;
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
        for (id, item) in list.iter().filter(|(_, i)| i.trashed.is_none()) {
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
