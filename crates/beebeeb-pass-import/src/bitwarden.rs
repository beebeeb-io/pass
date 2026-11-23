use beebeeb_pass::model::{FieldKind, Item, ItemType};
use serde_json::Value;

use crate::time::parse_rfc3339_ms;
use crate::{Builder, Import, ImportError, add_field, add_url};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Bitwarden unencrypted `.json` export.
pub fn import_bitwarden_json(data: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    let root: Value = serde_json::from_slice(data)
        .map_err(|e| ImportError::Format("bitwarden json", e.to_string()))?;
    if root.get("encrypted").and_then(Value::as_bool) == Some(true) {
        return Err(ImportError::Encrypted);
    }
    let entries = root
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| ImportError::Format("bitwarden json", "no items array".into()))?;
    let now = now_ms;
    let mut b = Builder::default();
    for e in entries {
        let title = s(e, "name");
        let ty = match e.get("type").and_then(Value::as_i64) {
            Some(1) => ItemType::Login,
            Some(2) => ItemType::Note,
            Some(3) => ItemType::Card,
            Some(4) => ItemType::Identity,
            other => {
                b.skip(title, format!("unsupported item type {other:?}"));
                continue;
            }
        };
        let mut item = Item::new(ty, title, now);
        item.notes = s(e, "notes").to_string();
        item.created = parse_rfc3339_ms(s(e, "creationDate")).unwrap_or(now);
        item.updated = parse_rfc3339_ms(s(e, "revisionDate")).unwrap_or(item.created);
        match ty {
            ItemType::Login => {
                let l = e.get("login").cloned().unwrap_or(Value::Null);
                add_field(&mut item, "Username", FieldKind::Text, s(&l, "username"));
                add_field(&mut item, "Password", FieldKind::Hidden, s(&l, "password"));
                let totp = s(&l, "totp");
                if !totp.is_empty() {
                    item.totp = Some(totp.to_string());
                }
                for u in l
                    .get("uris")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    add_url(&mut item, s(u, "uri"));
                }
            }
            ItemType::Card => {
                let c = e.get("card").cloned().unwrap_or(Value::Null);
                add_field(
                    &mut item,
                    "Cardholder",
                    FieldKind::Text,
                    s(&c, "cardholderName"),
                );
                add_field(&mut item, "Brand", FieldKind::Text, s(&c, "brand"));
                add_field(&mut item, "Number", FieldKind::Hidden, s(&c, "number"));
                let (m, y) = (s(&c, "expMonth"), s(&c, "expYear"));
                if !m.is_empty() || !y.is_empty() {
                    add_field(&mut item, "Expiry", FieldKind::Text, &format!("{m}/{y}"));
                }
                add_field(&mut item, "Security code", FieldKind::Hidden, s(&c, "code"));
            }
            ItemType::Identity => {
                let i = e.get("identity").cloned().unwrap_or(Value::Null);
                let name = ["title", "firstName", "middleName", "lastName"]
                    .iter()
                    .map(|k| s(&i, k))
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                add_field(&mut item, "Name", FieldKind::Text, &name);
                add_field(&mut item, "Email", FieldKind::Email, s(&i, "email"));
                add_field(&mut item, "Phone", FieldKind::Phone, s(&i, "phone"));
                add_field(&mut item, "Username", FieldKind::Text, s(&i, "username"));
                add_field(&mut item, "Company", FieldKind::Text, s(&i, "company"));
                let addr = [
                    "address1",
                    "address2",
                    "address3",
                    "postalCode",
                    "city",
                    "state",
                    "country",
                ]
                .iter()
                .map(|k| s(&i, k))
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
                add_field(&mut item, "Address", FieldKind::Text, &addr);
                add_field(&mut item, "SSN", FieldKind::Hidden, s(&i, "ssn"));
                add_field(
                    &mut item,
                    "Passport",
                    FieldKind::Hidden,
                    s(&i, "passportNumber"),
                );
                add_field(
                    &mut item,
                    "License",
                    FieldKind::Hidden,
                    s(&i, "licenseNumber"),
                );
            }
            ItemType::Note => {}
            _ => {}
        }
        for f in e
            .get("fields")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = match f.get("type").and_then(Value::as_i64) {
                Some(1) => FieldKind::Hidden,
                _ => FieldKind::Text,
            };
            add_field(&mut item, s(f, "name"), kind, s(f, "value"));
        }
        b.push(item);
    }
    Ok(b.finish())
}
