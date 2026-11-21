use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

/// Chrome / Edge / Brave / Opera / Vivaldi password export: `name,url,username,password[,note]`
/// (Edge and Opera omit `note`; header names are matched case-insensitively, `origin`/`website`
/// are accepted as aliases of `url`).
pub fn import_chrome_csv(data: &[u8], now_ms: i64) -> Result<Import, ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let err = |e: csv::Error| ImportError::Format("chrome csv", e.to_string());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let col = |n: &str| headers.iter().position(|h| h == n);
    let url_alias = col("url")
        .or_else(|| col("origin"))
        .or_else(|| col("website"));
    let (Some(url_c), Some(user_c), Some(pass_c)) = (url_alias, col("username"), col("password"))
    else {
        return Err(ImportError::Format(
            "chrome csv",
            "missing url/username/password columns".into(),
        ));
    };
    let (name_c, note_c) = (col("name"), col("note").or_else(|| col("notes")));
    let now = now_ms;
    let mut b = Builder::default();
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |c: Option<usize>| c.and_then(|c| rec.get(c)).unwrap_or("").trim();
        let (url, user, pass) = (
            get(Some(url_c)),
            get(Some(user_c)),
            rec.get(pass_c).unwrap_or(""),
        );
        let mut title = get(name_c).to_string();
        if title.is_empty() {
            title = url.to_string();
        }
        let label = if title.is_empty() {
            format!("row {}", i + 2)
        } else {
            title.clone()
        };
        if user.is_empty() && pass.is_empty() && url.is_empty() {
            b.skip(label, "empty entry");
            continue;
        }
        let mut item = Item::new(ItemType::Login, title, now);
        add_field(&mut item, "Username", FieldKind::Text, user);
        add_field(&mut item, "Password", FieldKind::Hidden, pass);
        add_url(&mut item, url);
        item.notes = get(note_c).to_string();
        b.push(item);
    }
    Ok(b.finish())
}
