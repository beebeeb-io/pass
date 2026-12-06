//! Proton Pass `.csv` export. Header `type,name,url,email,username,password,note,totp,createTime,
//! modifyTime,vault`. Only logins, notes and aliases have columns; other types are skipped. The `vault` column
//! becomes a tag and the item's source vault (`Import::item_vaults`).

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::time::parse_rfc3339_ms;
use crate::{Builder, Import, ImportError, add_field, add_url};

const NAME: &str = "proton csv";

fn stamp(s: &str) -> Option<i64> {
    let s = s.trim();
    match s.parse::<i64>() {
        Ok(n) if n > 0 => Some(if n < 100_000_000_000 { n * 1000 } else { n }),
        _ => parse_rfc3339_ms(s),
    }
}

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let text = String::from_utf8_lossy(data);
    let text = text.trim_start_matches('\u{feff}');
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| ImportError::Format(NAME, e.to_string()))?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    if !(headers.iter().any(|h| h == "type") && headers.iter().any(|h| h == "name")) {
        return Err(ImportError::Format(
            NAME,
            "missing type/name columns".into(),
        ));
    }
    let mut b = Builder::default();
    for (n, rec) in rdr.records().enumerate() {
        let rec = match rec {
            Ok(r) => r,
            Err(_) => {
                b.skip(format!("row {}", n + 1), "unreadable row");
                continue;
            }
        };
        let col = |name: &str| -> &str {
            headers
                .iter()
                .position(|h| h == name)
                .and_then(|i| rec.get(i))
                .unwrap_or("")
        };
        let title = col("name");
        let label = if title.is_empty() {
            format!("row {}", n + 1)
        } else {
            title.to_string()
        };
        let ty = match col("type").trim().to_lowercase().as_str() {
            "login" => ItemType::Login,
            "note" => ItemType::Note,
            "alias" => ItemType::Note,
            other => {
                b.skip(
                    label,
                    format!("csv has no columns for type {other}; use the json export"),
                );
                continue;
            }
        };
        let mut item = Item::new(ty, title, now_ms);
        item.notes = col("note").to_string();
        item.created = stamp(col("createtime")).unwrap_or(now_ms);
        item.updated = stamp(col("modifytime")).unwrap_or(item.created);
        let vault = col("vault").trim().to_string();
        if !vault.is_empty() {
            item.tags.push(vault.clone());
        }
        if col("type").trim().eq_ignore_ascii_case("alias") {
            let addr = if col("email").is_empty() {
                col("username")
            } else {
                col("email")
            };
            if !addr.is_empty() {
                let line = format!("Proton alias: {addr}");
                item.notes = if item.notes.is_empty() {
                    line
                } else {
                    format!("{line}\n{}", item.notes)
                };
            }
            b.skip(
                label,
                "email alias itself not imported (address kept in the note)",
            );
        } else {
            let (user, mail) = (col("username"), col("email"));
            add_field(
                &mut item,
                "Username",
                FieldKind::Text,
                if user.is_empty() { mail } else { user },
            );
            if !user.is_empty() && mail != user {
                add_field(&mut item, "Email", FieldKind::Email, mail);
            }
            add_field(&mut item, "Password", FieldKind::Hidden, col("password"));
            if !col("totp").is_empty() {
                item.totp = Some(col("totp").to_string());
            }
            for u in col("url").split(['\n', ' ', ',']) {
                add_url(&mut item, u);
            }
        }
        b.push_in_vault(item, &vault);
    }
    Ok(b.finish())
}
