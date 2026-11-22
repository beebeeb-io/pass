//! Safari / macOS Passwords csv: `Title,URL,Username,Password,Notes,OTPAuth`.

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let err = |e: csv::Error| ImportError::Format("safari csv", e.to_string());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let col = |n: &str| headers.iter().position(|h| h == n);
    let (Some(url_c), Some(user_c), Some(pass_c)) = (col("url"), col("username"), col("password"))
    else {
        return Err(ImportError::Format(
            "safari csv",
            "missing url/username/password columns".into(),
        ));
    };
    let (title_c, notes_c, otp_c) = (col("title"), col("notes"), col("otpauth"));
    let mut b = Builder::default();
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |c: Option<usize>| c.and_then(|c| rec.get(c)).unwrap_or("").trim();
        let (url, user, pass) = (
            get(Some(url_c)),
            get(Some(user_c)),
            rec.get(pass_c).unwrap_or(""),
        );
        let mut title = get(title_c).to_string();
        if title.is_empty() {
            title = url.to_string();
        }
        let label = if title.is_empty() {
            format!("row {}", i + 2)
        } else {
            title.clone()
        };
        let otp = get(otp_c);
        if url.is_empty() && user.is_empty() && pass.is_empty() && otp.is_empty() {
            b.skip(label, "empty entry");
            continue;
        }
        let mut item = Item::new(ItemType::Login, title, now_ms);
        add_field(&mut item, "Username", FieldKind::Text, user);
        add_field(&mut item, "Password", FieldKind::Hidden, pass);
        add_url(&mut item, url);
        item.notes = get(notes_c).to_string();
        if !otp.is_empty() {
            item.totp = Some(otp.to_string());
        }
        b.push(item);
    }
    Ok(b.finish())
}
