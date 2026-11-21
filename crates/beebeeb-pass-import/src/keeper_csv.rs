//! Keeper csv importer. The export has no header row: `Folder, Title, Login, Password, Website Address,
//! Notes, Shared Folder`, then custom fields as repeated `name, value` pairs. The TOTP secret is the
//! custom field named `TFC:Keeper...`. Folders and shared folders become tags.

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

/// Folder path (`a\b`) as a tag (`a/b`).
pub(crate) fn folder_tag(path: &str) -> Option<String> {
    let t = path
        .split('\\')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    (!t.is_empty()).then_some(t)
}

pub(crate) fn add_tag(item: &mut Item, tag: Option<String>) {
    if let Some(t) = tag
        && !item.tags.contains(&t)
    {
        item.tags.push(t);
    }
}

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let err = |e: csv::Error| ImportError::Format("keeper csv", e.to_string());
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(data);
    let mut b = Builder::default();
    let mut rows = 0;
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |n: usize| rec.get(n).unwrap_or("");
        if i == 0 && get(0).eq_ignore_ascii_case("folder") && get(1).eq_ignore_ascii_case("title") {
            continue; // header row, in case a copy has one
        }
        rows += 1;
        let (title, login, pass, url, notes) = (get(1).trim(), get(2), get(3), get(4), get(5));
        let label = if title.is_empty() {
            format!("row {}", i + 1)
        } else {
            title.to_string()
        };
        if rec.len() < 5 {
            b.skip(label, "malformed row: too few columns");
            continue;
        }
        let custom: Vec<(&str, &str)> = (7..rec.len())
            .step_by(2)
            .map(|n| (get(n).trim(), get(n + 1)))
            .filter(|(k, v)| !k.is_empty() && !v.is_empty())
            .collect();
        if title.is_empty()
            && login.is_empty()
            && pass.is_empty()
            && url.trim().is_empty()
            && notes.is_empty()
            && custom.is_empty()
        {
            b.skip(label, "empty entry");
            continue;
        }
        let t = if title.is_empty() { url.trim() } else { title };
        let mut item = Item::new(ItemType::Login, t, now_ms);
        add_field(&mut item, "Username", FieldKind::Text, login);
        add_field(&mut item, "Password", FieldKind::Hidden, pass);
        add_url(&mut item, url);
        item.notes = notes.to_string();
        add_tag(&mut item, folder_tag(get(0)));
        add_tag(&mut item, folder_tag(get(6)));
        for (k, v) in custom {
            if k.to_uppercase().starts_with("TFC:") {
                if item.totp.is_none() {
                    item.totp = Some(v.trim().to_string());
                }
            } else {
                add_field(&mut item, k, FieldKind::Text, v);
            }
        }
        b.push(item);
    }
    if rows == 0 {
        return Err(ImportError::Format("keeper csv", "no rows".into()));
    }
    Ok(b.finish())
}
