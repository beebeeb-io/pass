//! Beebeeb Pass encrypted export (format `beebeeb-pass`, see `beebeeb_pass::export`). Container version 2
//! (Argon2id + AES-256-GCM, magic `BEEBPASS`) is opened with `beebeeb_pass::export::open_file`; the old
//! container version 1 (a zip with WinZip AES-256 entries) is still read, so earlier backups keep working.
//! Both hold the same `beebeeb-pass.json`. Items are v2 already; each vault name becomes a tag.
//! The attachments come along as [`crate::Import::item_files`], for a host that uploads them once the item is saved; the
//! preview names them as a part that stayed out, for the hosts that do not. Fresh item ids are not needed here (the
//! importer's caller creates new items); `Item.extra` is kept.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use beebeeb_pass::PassError;
use beebeeb_pass::export::{JSON_ENTRY, is_export_file, open_file};
use beebeeb_pass::model::Item;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{Builder, Import, ImportError, ImportFile, limits};

const NAME: &str = "beebeeb";
/// Refuse an entry that inflates past this (zip bomb guard).
const MAX_JSON: u64 = 512 * 1024 * 1024;
/// What the attachments of an old zip may inflate to together; a file past it counts as one that can't be read.
const MAX_FILES: u64 = 512 * 1024 * 1024;

fn err(m: &str) -> ImportError {
    ImportError::Format(NAME, m.to_string())
}

/// The attachment entries of an opened file, by name (`attachments/<item id>/<n>`).
enum Files<'a> {
    V2(HashMap<String, Zeroizing<Vec<u8>>>),
    Zip {
        zip: zip::ZipArchive<Cursor<&'a [u8]>>,
        password: &'a str,
        left: u64,
    },
}

impl Files<'_> {
    /// The bytes of attachment `n` of item `item_id`; `None` when the entry is missing or can't be read.
    fn take(&mut self, item_id: &str, n: usize) -> Option<Zeroizing<Vec<u8>>> {
        let name = format!("attachments/{item_id}/{n}");
        match self {
            Files::V2(entries) => entries.remove(&name),
            Files::Zip {
                zip,
                password,
                left,
            } => {
                let f = zip.by_name_decrypt(&name, password.as_bytes()).ok()?;
                let bytes = Zeroizing::new(limits::read_capped(f, *left).ok()?);
                *left = left.saturating_sub(bytes.len() as u64);
                Some(bytes)
            }
        }
    }
}

/// The `beebeeb-pass.json` bytes of a container version 2 file, and its other entries.
fn open_v2(
    data: &[u8],
    password: &str,
) -> Result<(Zeroizing<Vec<u8>>, Files<'static>), ImportError> {
    let entries = open_file(data, password).map_err(|e| match e {
        PassError::Auth(_) => err("wrong password or damaged file"),
        PassError::Format(m) if m == "unsupported_export_version" => {
            err("this file was made by a newer Beebeeb Pass; update the app")
        }
        PassError::Encrypt(_) => err("the file could not be opened on this device"),
        _ => err("not a Beebeeb Pass file"),
    })?;
    let mut entries: HashMap<_, _> = entries.into_iter().collect();
    let json = entries
        .remove(JSON_ENTRY)
        .ok_or_else(|| err("not a Beebeeb Pass file"))?;
    Ok((json, Files::V2(entries)))
}

/// The `beebeeb-pass.json` bytes of an old (container version 1) zip export, and its other entries.
fn open_v1_zip<'a>(
    data: &'a [u8],
    password: &'a str,
) -> Result<(Zeroizing<Vec<u8>>, Files<'a>), ImportError> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(data)).map_err(|_| err("not a Beebeeb Pass file"))?;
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
    let files = Files::Zip {
        zip,
        password,
        left: MAX_FILES,
    };
    Ok((buf, files))
}

pub(crate) fn import(
    data: &[u8],
    _now_ms: i64,
    password: Option<&str>,
) -> Result<Import, ImportError> {
    let password = password
        .filter(|p| !p.is_empty())
        .ok_or_else(|| err("the file password is required"))?;
    let (buf, mut files) = if is_export_file(data) {
        open_v2(data, password)?
    } else {
        open_v1_zip(data, password)?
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
            // The line counts every file: a host that uploads none shows it as it is.
            match item.attachments.len() {
                0 => {}
                1 => b.part(
                    item.title.clone(),
                    "1 file was not imported. Add it to the item again.",
                ),
                n => b.part(
                    item.title.clone(),
                    format!("{n} files were not imported. Add them to the item again."),
                ),
            }
            let id = e.get("id").and_then(Value::as_str).unwrap_or("");
            // Out of the item: the id of an imported item is made from its content.
            let item_files = std::mem::take(&mut item.attachments)
                .into_iter()
                .enumerate()
                .filter_map(|(n, a)| {
                    Some(ImportFile {
                        bytes: files.take(id, n)?,
                        name: a.name,
                        mime: a.mime,
                    })
                })
                .collect();
            b.push_with_files(item, item_files);
        }
    }
    Ok(b.finish())
}
