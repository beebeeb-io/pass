//! Bitwarden `.csv` export: `folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,
//! login_password,login_totp`. The csv only carries logins and secure notes; `fields` is one
//! `name: value` per line, `login_uri` one uri per line.

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let err = |e: csv::Error| ImportError::Format("bitwarden csv", e.to_string());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let col = |n: &str| headers.iter().position(|h| h == n);
    let (Some(type_c), Some(name_c)) = (col("type"), col("name")) else {
        return Err(ImportError::Format(
            "bitwarden csv",
            "missing type/name columns".into(),
        ));
    };
    let (folder_c, fav_c, notes_c, fields_c) =
        (col("folder"), col("favorite"), col("notes"), col("fields"));
    let (uri_c, user_c, pass_c, totp_c) = (
        col("login_uri"),
        col("login_username"),
        col("login_password"),
        col("login_totp"),
    );
    let mut b = Builder::default();
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |c: Option<usize>| c.and_then(|c| rec.get(c)).unwrap_or("").trim();
        let title = get(Some(name_c));
        let label = if title.is_empty() {
            format!("row {}", i + 2)
        } else {
            title.to_string()
        };
        let ty = match get(Some(type_c)).to_lowercase().as_str() {
            "login" => ItemType::Login,
            "note" => ItemType::Note,
            other => {
                b.skip(label, format!("unsupported item type {other:?}"));
                continue;
            }
        };
        let mut item = Item::new(ty, title, now_ms);
        item.notes = get(notes_c).to_string();
        let folder = get(folder_c);
        if !folder.is_empty() {
            item.tags.push(folder.to_string());
        }
        item.favorite = matches!(get(fav_c), "1" | "true" | "TRUE" | "True");
        if ty == ItemType::Login {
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
            for u in get(uri_c).lines() {
                add_url(&mut item, u);
            }
        }
        for line in get(fields_c).lines() {
            // Bitwarden does not mark hidden fields in csv; split on the first ": ".
            match line.split_once(": ") {
                Some((n, v)) => add_field(&mut item, n.trim(), FieldKind::Text, v.trim()),
                None => add_field(&mut item, "Field", FieldKind::Text, line.trim()),
            }
        }
        b.push(item);
    }
    Ok(b.finish())
}
