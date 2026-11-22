//! Proton Pass unencrypted export (`Proton Pass/Data.json`, bare or inside the export zip).
//!
//! Layout: `{"version","userId","encrypted":false,"vaults":{"<shareId>":{"name","items":[{"data":
//! {"metadata":{"name","note"},"extraFields":[…],"type","content":{…}},"state","aliasEmail","pinned",
//! "createTime","modifyTime","files"}]}}}`; times are unix seconds, `state` 2 is trash. The vault name
//! becomes a tag. Aliases: the alias address is kept in the notes, the alias itself cannot be created.

use std::io::Read;

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey, Section};
use serde_json::Value;

use crate::{Builder, Import, ImportError, add_field, add_url};

const NAME: &str = "proton json";

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn arr<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v.get(k).and_then(Value::as_array).into_iter().flatten()
}

fn secs_ms(v: &Value, k: &str) -> Option<i64> {
    v.get(k)
        .and_then(Value::as_i64)
        .filter(|n| *n > 0)
        .map(|n| n.saturating_mul(1000))
}

/// One extra field / section field: `{"fieldName","type":"text|hidden|totp|timestamp","data":{…}}`.
fn extra(f: &Value) -> Option<Field> {
    let data = f.get("data").unwrap_or(&Value::Null);
    let (kind, value) = match s(f, "type") {
        "hidden" => (FieldKind::Hidden, s(data, "content")),
        "totp" => (
            FieldKind::Otp,
            if s(data, "totpUri").is_empty() {
                s(data, "content")
            } else {
                s(data, "totpUri")
            },
        ),
        "timestamp" => (FieldKind::Date, s(data, "timestamp")),
        _ => (FieldKind::Text, s(data, "content")),
    };
    if value.is_empty() {
        return None;
    }
    let name = s(f, "fieldName");
    Some(Field::new(
        if name.is_empty() { "Field" } else { name },
        kind,
        value,
    ))
}

fn sections(item: &mut Item, list: &Value) {
    for sec in list.as_array().into_iter().flatten() {
        let fields: Vec<Field> = arr(sec, "sectionFields").filter_map(extra).collect();
        if !fields.is_empty() {
            item.sections.push(Section {
                id: uuid::Uuid::new_v4().to_string(),
                name: s(sec, "sectionName").to_string(),
                fields,
            });
        }
    }
}

fn join(parts: &[&str], sep: &str) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(sep)
}

/// Proton Pass `.json` export, or the `.zip` holding it. `password` is not used.
pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let err = |m: String| ImportError::Format(NAME, m);
    let json: Vec<u8> = if data.starts_with(b"PK") {
        let mut zip =
            zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| err(e.to_string()))?;
        let name = (0..zip.len())
            .filter_map(|i| {
                zip.name_for_index(i)
                    .and_then(|r| r.ok())
                    .map(|c| c.into_owned())
            })
            .find(|n| n.to_lowercase().ends_with("data.json"))
            .ok_or_else(|| err("no Data.json in the zip".into()))?;
        let mut f = zip.by_name(&name).map_err(|e| err(e.to_string()))?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).map_err(|e| err(e.to_string()))?;
        buf
    } else {
        data.to_vec()
    };
    let root: Value = serde_json::from_slice(&json).map_err(|e| err(e.to_string()))?;
    if root.get("encrypted").and_then(Value::as_bool) == Some(true) {
        return Err(ImportError::Encrypted);
    }
    let vaults = root
        .get("vaults")
        .and_then(Value::as_object)
        .ok_or_else(|| err("no vaults object".into()))?;
    let mut b = Builder::default();
    for vault in vaults.values() {
        let vault_name = s(vault, "name").trim();
        for e in arr(vault, "items") {
            let d = e.get("data").unwrap_or(&Value::Null);
            let meta = d.get("metadata").unwrap_or(&Value::Null);
            let title = s(meta, "name");
            let content = d.get("content").unwrap_or(&Value::Null);
            let kind = s(d, "type");
            let ty = match kind {
                "login" => ItemType::Login,
                "alias" | "note" => ItemType::Note,
                "creditCard" => ItemType::Card,
                "identity" => ItemType::Identity,
                "custom" => ItemType::Custom,
                other => {
                    b.skip(title, format!("unsupported item type {other}"));
                    continue;
                }
            };
            let mut item = Item::new(ty, title, now_ms);
            item.notes = s(meta, "note").to_string();
            item.created = secs_ms(e, "createTime").unwrap_or(now_ms);
            item.updated = secs_ms(e, "modifyTime").unwrap_or(item.created);
            item.pinned = e.get("pinned").and_then(Value::as_bool).unwrap_or(false);
            if e.get("state").and_then(Value::as_i64) == Some(2) {
                item.trashed = Some(item.updated);
            }
            if !vault_name.is_empty() {
                item.tags.push(vault_name.to_string());
            }
            match kind {
                "login" => {
                    let (user, mail) = (s(content, "itemUsername"), s(content, "itemEmail"));
                    add_field(
                        &mut item,
                        "Username",
                        FieldKind::Text,
                        if user.is_empty() { mail } else { user },
                    );
                    if !user.is_empty() && mail != user {
                        add_field(&mut item, "Email", FieldKind::Email, mail);
                    }
                    add_field(
                        &mut item,
                        "Password",
                        FieldKind::Hidden,
                        s(content, "password"),
                    );
                    let totp = s(content, "totpUri");
                    if !totp.is_empty() {
                        item.totp = Some(totp.to_string());
                    }
                    for u in arr(content, "urls") {
                        add_url(&mut item, u.as_str().unwrap_or(""));
                    }
                    for p in arr(content, "passkeys") {
                        let key = s(p, "content");
                        if key.is_empty() {
                            b.skip(title, "passkey without key material");
                            continue;
                        }
                        let first = |a: &str, c: &str| {
                            if s(p, a).is_empty() {
                                s(p, c).to_string()
                            } else {
                                s(p, a).to_string()
                            }
                        };
                        item.passkeys.push(Passkey {
                            id: uuid::Uuid::new_v4().to_string(),
                            rp_id: first("rpId", "domain"),
                            user_name: s(p, "userName").to_string(),
                            user_handle: first("userHandle", "userId"),
                            credential_id: first("credentialId", "keyId"),
                            key: key.to_string(),
                            alg: -7,
                            created: secs_ms(p, "createTime").unwrap_or(item.created),
                        });
                    }
                }
                "alias" => {
                    // The address is kept; the alias itself needs mail infrastructure we do not have.
                    let alias = s(e, "aliasEmail");
                    if !alias.is_empty() {
                        let line = format!("Proton alias: {alias}");
                        item.notes = if item.notes.is_empty() {
                            line
                        } else {
                            format!("{line}\n{}", item.notes)
                        };
                    }
                    b.skip(
                        title,
                        "email alias itself not imported (address kept in the note)",
                    );
                }
                "creditCard" => {
                    add_field(
                        &mut item,
                        "Cardholder",
                        FieldKind::Text,
                        s(content, "cardholderName"),
                    );
                    add_field(&mut item, "Number", FieldKind::Hidden, s(content, "number"));
                    let exp = s(content, "expirationDate");
                    add_field(&mut item, "Expiry", FieldKind::Month, exp);
                    if !exp.is_empty() {
                        item.expires = Some(exp.to_string());
                    }
                    add_field(
                        &mut item,
                        "CVC",
                        FieldKind::Hidden,
                        s(content, "verificationNumber"),
                    );
                    add_field(&mut item, "PIN", FieldKind::Pin, s(content, "pin"));
                }
                "identity" => {
                    let name = if s(content, "fullName").is_empty() {
                        join(
                            &[
                                s(content, "firstName"),
                                s(content, "middleName"),
                                s(content, "lastName"),
                            ],
                            " ",
                        )
                    } else {
                        s(content, "fullName").to_string()
                    };
                    add_field(&mut item, "Full name", FieldKind::Text, &name);
                    add_field(&mut item, "Email", FieldKind::Email, s(content, "email"));
                    add_field(
                        &mut item,
                        "Phone",
                        FieldKind::Phone,
                        s(content, "phoneNumber"),
                    );
                    add_field(
                        &mut item,
                        "Birth date",
                        FieldKind::Date,
                        s(content, "birthdate"),
                    );
                    let addr = join(
                        &[
                            s(content, "streetAddress"),
                            s(content, "floor"),
                            s(content, "zipOrPostalCode"),
                            s(content, "city"),
                            s(content, "county"),
                            s(content, "stateOrProvince"),
                            s(content, "countryOrRegion"),
                        ],
                        ", ",
                    );
                    add_field(&mut item, "Address", FieldKind::Multiline, &addr);
                    add_field(
                        &mut item,
                        "Company",
                        FieldKind::Text,
                        s(content, "organization"),
                    );
                    add_field(&mut item, "Gender", FieldKind::Text, s(content, "gender"));
                    add_field(
                        &mut item,
                        "SSN",
                        FieldKind::Hidden,
                        s(content, "socialSecurityNumber"),
                    );
                    add_field(
                        &mut item,
                        "Passport",
                        FieldKind::Hidden,
                        s(content, "passportNumber"),
                    );
                    add_field(
                        &mut item,
                        "License",
                        FieldKind::Hidden,
                        s(content, "licenseNumber"),
                    );
                    add_field(&mut item, "Website", FieldKind::Url, s(content, "website"));
                    sections(
                        &mut item,
                        content.get("extraSections").unwrap_or(&Value::Null),
                    );
                }
                "custom" => sections(&mut item, content.get("sections").unwrap_or(&Value::Null)),
                _ => {}
            }
            item.fields.extend(arr(d, "extraFields").filter_map(extra));
            if e.get("files")
                .and_then(Value::as_array)
                .is_some_and(|f| !f.is_empty())
            {
                b.skip(
                    title,
                    "attachments not imported (add them again after the import)",
                );
            }
            if kind == "login" {
                let alias = s(e, "aliasEmail");
                if !alias.is_empty() {
                    let line = format!("Proton alias: {alias}");
                    item.notes = if item.notes.is_empty() {
                        line
                    } else {
                        format!("{}\n{line}", item.notes)
                    };
                }
            }
            b.push(item);
        }
    }
    Ok(b.finish())
}
