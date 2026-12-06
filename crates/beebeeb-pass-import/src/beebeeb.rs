//! Beebeeb Pass encrypted export (format `beebeeb-pass`, see `beebeeb_pass::export`). Container version 2
//! (Argon2id + AES-256-GCM, magic `BEEBPASS`) is opened with `beebeeb_pass::export::open_file`; the old
//! container version 1 (a zip with WinZip AES-256 entries) is still read, so earlier backups keep working.
//! Both hold the same `beebeeb-pass.json`. Items are v2 already; each vault name becomes a tag.
//! Attachments are listed as skipped until re-upload is wired. Fresh item ids are not needed here (the
//! importer's caller creates new items); `Item.extra` is kept.

use std::io::Read;

use beebeeb_pass::PassError;
use beebeeb_pass::export::{JSON_ENTRY, is_export_file, open_file};
use beebeeb_pass::model::Item;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{Builder, Import, ImportError};

const NAME: &str = "beebeeb";
/// Refuse an entry that inflates past this (zip bomb guard).
const MAX_JSON: u64 = 512 * 1024 * 1024;

fn err(m: &str) -> ImportError {
    ImportError::Format(NAME, m.to_string())
}

/// The `beebeeb-pass.json` bytes of a container version 2 file.
fn json_v2(data: &[u8], password: &str) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    let entries = open_file(data, password).map_err(|e| match e {
        PassError::Auth(_) => err("wrong password or damaged file"),
        PassError::Format(m) if m == "unsupported_export_version" => {
            err("this file was made by a newer Beebeeb Pass; update the app")
        }
        PassError::Encrypt(_) => err("the file could not be opened on this device"),
        _ => err("not a Beebeeb Pass file"),
    })?;
    entries
        .into_iter()
        .find(|(n, _)| n == JSON_ENTRY)
        .map(|(_, b)| b)
        .ok_or_else(|| err("not a Beebeeb Pass file"))
}

/// The `beebeeb-pass.json` bytes of an old (container version 1) zip export.
fn json_v1_zip(data: &[u8], password: &str) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data))
        .map_err(|_| err("not a Beebeeb Pass file"))?;
    let mut buf = Zeroizing::new(Vec::new());
    let f = zip
        .by_name_decrypt(JSON_ENTRY, password.as_bytes())
        .map_err(|e| match e {
            zip::result::ZipError::FileNotFound => err("not a Beebeeb Pass file"),
            _ => err("wrong password or damaged file"),
        })?;
    f.take(MAX_JSON)
        .read_to_end(&mut buf)
        .map_err(|_| err("wrong password or damaged file"))?;
    Ok(buf)
}

pub(crate) fn import(
    data: &[u8],
    _now_ms: i64,
    password: Option<&str>,
) -> Result<Import, ImportError> {
    let password = password
        .filter(|p| !p.is_empty())
        .ok_or_else(|| err("the file password is required"))?;
    let buf = if is_export_file(data) {
        json_v2(data, password)?
    } else {
        json_v1_zip(data, password)?
    };
    let root: Value = serde_json::from_slice(&buf).map_err(|_| err("damaged file"))?;
    if root.get("format").and_then(Value::as_str) != Some("beebeeb-pass") {
        return Err(err("not a Beebeeb Pass file"));
    }
    match root.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        v => {
            return Err(ImportError::Format(
                NAME,
                format!("unsupported file version {v:?}"),
            ));
        }
    }
    let mut b = Builder::default();
    for vault in root
        .get("vaults")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let vname = vault
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        for e in vault
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let raw = e.get("item").cloned().unwrap_or(Value::Null);
            let title = raw
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut item: Item = match serde_json::from_value(raw) {
                Ok(i) => i,
                Err(_) => {
                    b.skip(title, "item could not be read (unknown type or damaged)");
                    continue;
                }
            };
            item.v = 2;
            if !vname.is_empty() && !item.tags.iter().any(|t| t == vname) {
                item.tags.push(vname.to_string());
            }
            if !item.attachments.is_empty() {
                b.skip(
                    item.title.clone(),
                    format!(
                        "{} attachment(s) not imported yet (add them again)",
                        item.attachments.len()
                    ),
                );
                item.attachments.clear();
            }
            b.push(item);
        }
    }
    Ok(b.finish())
}
