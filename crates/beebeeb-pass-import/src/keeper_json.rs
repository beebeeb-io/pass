//! Keeper json importer: `{"shared_folders": [...], "records": [...]}`. A record has `title`, `login`,
//! `password`, `login_url`, `notes`, `$type`, `folders` (`folder` / `shared_folder` -> tags) and
//! `custom_fields`. Typed custom fields are keyed `$type:label:n` (`$oneTimeCode::1` is the TOTP).

use beebeeb_pass::model::{FieldKind, Item, ItemType};
use serde_json::Value;

use crate::keeper_csv::{add_tag, folder_tag};
use crate::{Builder, Import, ImportError, add_field, add_url};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn item_type(t: &str) -> ItemType {
    match t {
        "" | "login" | "general" | "serverCredentials" | "databaseCredentials" | "membership" => {
            ItemType::Login
        }
        "bankCard" => ItemType::Card,
        "encryptedNotes" => ItemType::Note,
        "address" | "contact" | "birthCertificate" | "healthInsurance" | "ssnCard" => {
            ItemType::Identity
        }
        "passport" => ItemType::Passport,
        "driverLicense" => ItemType::DriverLicence,
        "sshKeys" => ItemType::Ssh,
        _ => ItemType::Custom,
    }
}

fn kind_of(ty: &str, sub: &str) -> FieldKind {
    match ty {
        "secret" | "pinCode" | "password" => FieldKind::Hidden,
        "email" => FieldKind::Email,
        "phone" => FieldKind::Phone,
        "url" => FieldKind::Url,
        "date" | "birthDate" | "expirationDate" => FieldKind::Date,
        "multiline" => FieldKind::Multiline,
        _ => match sub.to_lowercase().as_str() {
            "cardnumber" | "cardsecuritycode" | "pin" | "pincode" | "password" | "secret"
            | "accountnumber" | "routingnumber" | "ssn" => FieldKind::Hidden,
            _ => FieldKind::Text,
        },
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(_) | Value::Bool(_) => v.to_string(),
        _ => String::new(),
    }
}

/// Keep one custom field (recursing into the object / array shapes typed fields use).
fn custom(item: &mut Item, ty: &str, name: &str, sub: &str, v: &Value) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                let n = if name.is_empty() {
                    k.clone()
                } else {
                    format!("{name} {k}")
                };
                custom(item, ty, &n, k, v);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| custom(item, ty, name, sub, v)),
        _ => {
            let val = scalar(v);
            if ty == "oneTimeCode" {
                if item.totp.is_none() && !val.trim().is_empty() {
                    item.totp = Some(val.trim().to_string());
                }
            } else {
                let name = if name.is_empty() { ty } else { name };
                add_field(item, name, kind_of(ty, sub), &val);
            }
        }
    }
}

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let root: Value = serde_json::from_slice(data)
        .map_err(|e| ImportError::Format("keeper json", e.to_string()))?;
    let records = root
        .get("records")
        .and_then(Value::as_array)
        .ok_or_else(|| ImportError::Format("keeper json", "no records array".into()))?;
    let mut b = Builder::default();
    for (i, r) in records.iter().enumerate() {
        let title = s(r, "title").trim();
        let label = if title.is_empty() {
            format!("record {}", i + 1)
        } else {
            title.to_string()
        };
        let ty = s(r, "$type");
        let (login, pass, url, notes) = (
            s(r, "login"),
            s(r, "password"),
            s(r, "login_url"),
            s(r, "notes"),
        );
        let cf = r.get("custom_fields").and_then(Value::as_object);
        if title.is_empty()
            && login.is_empty()
            && pass.is_empty()
            && url.is_empty()
            && notes.is_empty()
            && cf.is_none_or(|m| m.is_empty())
        {
            b.skip(label, "empty entry");
            continue;
        }
        let t = if title.is_empty() { url } else { title };
        let mut item = Item::new(item_type(ty), t, now_ms);
        if let Some(lm) = r
            .get("last_modified")
            .and_then(Value::as_i64)
            .filter(|n| *n > 0)
        {
            let ms = if lm < 100_000_000_000 { lm * 1000 } else { lm };
            item.created = ms;
            item.updated = ms;
        }
        add_field(&mut item, "Username", FieldKind::Text, login);
        add_field(&mut item, "Password", FieldKind::Hidden, pass);
        add_url(&mut item, url);
        item.notes = notes.to_string();
        for f in r
            .get("folders")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            add_tag(&mut item, folder_tag(s(f, "folder")));
            add_tag(&mut item, folder_tag(s(f, "shared_folder")));
        }
        let mut passkey = false;
        for (key, v) in cf.into_iter().flatten() {
            if let Some(rest) = key.strip_prefix('$') {
                let mut p = rest.splitn(3, ':');
                let (fty, label) = (p.next().unwrap_or(""), p.next().unwrap_or(""));
                if fty.to_lowercase().starts_with("passkey") {
                    passkey = true;
                    continue;
                }
                custom(&mut item, fty, label, "", v);
            } else {
                custom(&mut item, "", key, "", v);
            }
        }
        if passkey {
            b.skip(
                label,
                "passkey is not exportable from Keeper; the rest of the record was imported",
            );
        }
        b.push(item);
    }
    Ok(b.finish())
}
