use std::io::Read;

use beebeeb_pass::model::{FieldKind, Item, ItemType};
use serde_json::Value;

use crate::{Builder, Import, ImportError, add_field, add_url};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// 1Password `.1pux` archive (a zip holding `export.data`).
pub fn import_1pux(data: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    let err = |e: String| ImportError::Format("1pux", e);
    let mut zip =
        zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| err(e.to_string()))?;
    let f = zip.by_name("export.data").map_err(|e| err(e.to_string()))?;
    let mut buf = Vec::new();
    f.take(256 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| err(e.to_string()))?;
    import_1pux_data(&buf, now_ms)
}

/// The `export.data` JSON of a 1pux archive.
pub fn import_1pux_data(data: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    let root: Value =
        serde_json::from_slice(data).map_err(|e| ImportError::Format("1pux", e.to_string()))?;
    let accounts = root
        .get("accounts")
        .and_then(Value::as_array)
        .ok_or_else(|| ImportError::Format("1pux", "no accounts".into()))?;
    let now = now_ms;
    let mut b = Builder::default();
    for vault in accounts.iter().flat_map(|a| {
        a.get("vaults")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    }) {
        for e in vault
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let item = e.get("item").unwrap_or(e);
            let overview = item.get("overview").cloned().unwrap_or(Value::Null);
            let details = item.get("details").cloned().unwrap_or(Value::Null);
            let title = s(&overview, "title");
            if item.get("trashed").and_then(Value::as_bool) == Some(true) {
                b.skip(title, "in trash");
                continue;
            }
            let ty = match s(item, "categoryUuid") {
                "001" | "005" => ItemType::Login, // login, password
                "002" => ItemType::Card,
                "003" => ItemType::Note,
                "004" => ItemType::Identity,
                other => {
                    b.skip(title, format!("unsupported category {other}"));
                    continue;
                }
            };
            let mut out = Item::new(ty, title, now);
            if let Some(t) = item
                .get("createdAt")
                .and_then(Value::as_i64)
                .filter(|t| *t > 0)
            {
                out.created = t * 1000;
                out.updated = out.created;
            }
            if let Some(t) = item
                .get("updatedAt")
                .and_then(Value::as_i64)
                .filter(|t| *t > 0)
            {
                out.updated = t * 1000;
            }
            out.notes = s(&details, "notesPlain").to_string();
            add_url(&mut out, s(&overview, "url"));
            for u in overview
                .get("urls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                add_url(&mut out, s(u, "url"));
            }
            for lf in details
                .get("loginFields")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (name, val) = (s(lf, "name"), s(lf, "value"));
                match s(lf, "designation") {
                    "username" => add_field(&mut out, "Username", FieldKind::Text, val),
                    "password" => add_field(&mut out, "Password", FieldKind::Hidden, val),
                    _ if !name.is_empty() => {
                        let k = if s(lf, "fieldType") == "P" {
                            FieldKind::Hidden
                        } else {
                            FieldKind::Text
                        };
                        add_field(&mut out, name, k, val);
                    }
                    _ => {}
                }
            }
            if ty == ItemType::Login && !out.fields.iter().any(|f| f.name == "Password") {
                add_field(
                    &mut out,
                    "Password",
                    FieldKind::Hidden,
                    s(&details, "password"),
                );
            }
            for sec in details
                .get("sections")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                for f in sec
                    .get("fields")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some((kind, val)) = f.get("value").and_then(typed_value) else {
                        continue;
                    };
                    if kind == FieldKind::Otp && !val.trim().is_empty() && out.totp.is_none() {
                        out.totp = Some(val);
                        continue;
                    }
                    if kind == FieldKind::Otp {
                        let name = s(f, "title");
                        let name = if name.is_empty() { "One-time code" } else { name };
                        add_field(&mut out, name, kind, &val);
                        continue;
                    }
                    let name = if s(f, "title").is_empty() {
                        s(f, "id")
                    } else {
                        s(f, "title")
                    };
                    add_field(&mut out, name, kind, &val);
                }
            }
            b.push(out);
        }
    }
    Ok(b.finish())
}

/// 1Password field values are single-key objects: `{"concealed": "..."}`, `{"totp": "..."}`, ...
fn typed_value(v: &Value) -> Option<(FieldKind, String)> {
    let (key, val) = v.as_object()?.iter().next()?;
    let text = match val {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let kind = match key.as_str() {
        "concealed" | "creditCardNumber" => FieldKind::Hidden,
        "totp" => FieldKind::Otp,
        "email" => FieldKind::Email,
        "url" => FieldKind::Url,
        "phone" => FieldKind::Phone,
        "date" | "monthYear" => FieldKind::Date,
        _ => FieldKind::Text,
    };
    Some((kind, text))
}

/// 1Password csv export. Columns are matched by header name (case-insensitive); unknown
/// non-empty columns become text fields.
pub fn import_1password_csv(data: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    let err = |e: csv::Error| ImportError::Format("1password csv", e.to_string());
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let headers: Vec<String> = rdr
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().to_string())
        .collect();
    let find = |names: &[&str]| {
        headers
            .iter()
            .position(|h| names.iter().any(|n| h.eq_ignore_ascii_case(n)))
    };
    let title_c = find(&["title", "name"]);
    let url_c = find(&["url", "website", "urls"]);
    let user_c = find(&["username", "login username"]);
    let pass_c = find(&["password", "login password"]);
    let notes_c = find(&["notes", "notesplain"]);
    let type_c = find(&["type", "category"]);
    let totp_c = find(&["otpauth", "one-time password", "totp"]);
    if title_c.is_none() || (pass_c.is_none() && notes_c.is_none()) {
        return Err(ImportError::Format(
            "1password csv",
            "missing title/password columns".into(),
        ));
    }
    let known: Vec<usize> = [title_c, url_c, user_c, pass_c, notes_c, type_c, totp_c]
        .into_iter()
        .flatten()
        .collect();
    let now = now_ms;
    let mut b = Builder::default();
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |c: Option<usize>| c.and_then(|c| rec.get(c)).unwrap_or("").trim();
        let title = get(title_c);
        let label = if title.is_empty() {
            format!("row {}", i + 2)
        } else {
            title.to_string()
        };
        let ty = match get(type_c).to_lowercase().as_str() {
            "" | "login" | "password" => ItemType::Login,
            "secure note" | "note" => ItemType::Note,
            "credit card" => ItemType::Card,
            "identity" => ItemType::Identity,
            other => {
                b.skip(label, format!("unsupported type {other}"));
                continue;
            }
        };
        if title.is_empty() && get(pass_c).is_empty() && get(notes_c).is_empty() {
            b.skip(label, "empty entry");
            continue;
        }
        let mut item = Item::new(ty, title, now);
        item.notes = get(notes_c).to_string();
        add_url(&mut item, get(url_c));
        add_field(&mut item, "Username", FieldKind::Text, get(user_c));
        add_field(
            &mut item,
            "Password",
            FieldKind::Hidden,
            rec.get(pass_c.unwrap_or(usize::MAX)).unwrap_or(""),
        );
        let totp = get(totp_c);
        if !totp.is_empty() {
            item.totp = Some(totp.to_string());
        }
        for (c, h) in headers.iter().enumerate() {
            if !known.contains(&c) {
                add_field(
                    &mut item,
                    h,
                    FieldKind::Text,
                    rec.get(c).unwrap_or("").trim(),
                );
            }
        }
        b.push(item);
    }
    Ok(b.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::model::FieldKind;

    #[test]
    fn first_code_stays_totp_and_the_others_become_code_fields() {
        let data = br#"{"accounts":[{"vaults":[{"items":[{"item":{
            "uuid":"1","categoryUuid":"001","overview":{"title":"Site"},
            "details":{"sections":[{"fields":[
                {"title":"one-time password","id":"t1","value":{"totp":"otpauth://totp/s?secret=A"}},
                {"title":"Backup code","id":"t2","value":{"totp":"otpauth://totp/s?secret=B"}},
                {"title":"","id":"t3","value":{"totp":"otpauth://totp/s?secret=C"}}
            ]}]}
        }}]}]}]}"#;
        let r = import_1pux_data(data, 1).unwrap();
        let item = &r.items[0];
        assert_eq!(item.totp.as_deref(), Some("otpauth://totp/s?secret=A"));
        let otp: Vec<(&str, &str)> = item
            .fields
            .iter()
            .filter(|f| f.kind == FieldKind::Otp)
            .map(|f| (f.name.as_str(), f.value.as_str()))
            .collect();
        assert_eq!(
            otp,
            vec![
                ("Backup code", "otpauth://totp/s?secret=B"),
                ("One-time code", "otpauth://totp/s?secret=C")
            ]
        );
    }
}
