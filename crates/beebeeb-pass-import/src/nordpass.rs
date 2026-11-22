//! NordPass csv importer. Columns: `name,url,additional_urls,username,password,note,cardholdername,
//! cardnumber,cvc,pin,expirydate,zipcode,folder,full_name,phone_number,email,address1,address2,city,
//! country,state,type,custom_fields`. `type` is `password`, `credit_card`, `note` or `identity`.

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

const FMT: &str = "nordpass csv";

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let err = |e: csv::Error| ImportError::Format(FMT, e.to_string());
    let headers: Vec<String> = rdr
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().trim_start_matches('\u{feff}').to_lowercase())
        .collect();
    let col = |n: &str| headers.iter().position(|h| h == n);
    if col("name").is_none() || col("type").is_none() {
        return Err(ImportError::Format(FMT, "missing name/type columns".into()));
    }

    let mut b = Builder::default();
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |n: &str| col(n).and_then(|c| rec.get(c)).unwrap_or("").trim();
        let raw = |n: &str| col(n).and_then(|c| rec.get(c)).unwrap_or("");
        let name = get("name");
        let label = if name.is_empty() {
            format!("row {}", i + 2)
        } else {
            name.to_string()
        };
        if rec.iter().all(|f| f.trim().is_empty()) {
            b.skip(label, "empty entry");
            continue;
        }
        let kind = get("type").to_lowercase();
        let mut item = match kind.as_str() {
            "" | "password" | "login" => {
                let mut it = Item::new(
                    ItemType::Login,
                    if name.is_empty() { get("url") } else { name },
                    now_ms,
                );
                add_field(&mut it, "Username", FieldKind::Text, get("username"));
                add_field(&mut it, "Password", FieldKind::Hidden, raw("password"));
                add_url(&mut it, get("url"));
                for u in additional_urls(get("additional_urls")) {
                    add_url(&mut it, &u);
                }
                it
            }
            "note" | "secure_note" => Item::new(ItemType::Note, name, now_ms),
            "credit_card" | "card" => {
                let mut it = Item::new(ItemType::Card, name, now_ms);
                add_field(
                    &mut it,
                    "Cardholder",
                    FieldKind::Text,
                    get("cardholdername"),
                );
                add_field(&mut it, "Number", FieldKind::Hidden, get("cardnumber"));
                add_field(
                    &mut it,
                    "Expiry",
                    FieldKind::Month,
                    &expiry(get("expirydate")),
                );
                add_field(&mut it, "CVC", FieldKind::Hidden, get("cvc"));
                add_field(&mut it, "PIN", FieldKind::Pin, get("pin"));
                add_field(&mut it, "Zip code", FieldKind::Text, get("zipcode"));
                it
            }
            "identity" => {
                let mut it = Item::new(ItemType::Identity, name, now_ms);
                add_field(&mut it, "Full name", FieldKind::Text, get("full_name"));
                add_field(&mut it, "Email", FieldKind::Email, get("email"));
                add_field(&mut it, "Phone", FieldKind::Phone, get("phone_number"));
                let city: Vec<&str> = [get("zipcode"), get("city")]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                let city = city.join(" ");
                let addr: Vec<&str> = [
                    get("address1"),
                    get("address2"),
                    &city,
                    get("state"),
                    get("country"),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
                add_field(&mut it, "Address", FieldKind::Multiline, &addr.join("\n"));
                it
            }
            other => {
                b.skip(label, format!("unsupported type {other}"));
                continue;
            }
        };
        item.notes = raw("note").trim_end().to_string();
        custom_fields(&mut item, raw("custom_fields"));
        let folder = get("folder");
        if !folder.is_empty() {
            item.tags.push(folder.to_string());
        }
        b.push(item);
    }
    Ok(b.finish())
}

/// `["https://a","https://b"]`, or a plain comma/space separated list.
fn additional_urls(s: &str) -> Vec<String> {
    if s.is_empty() {
        return Vec::new();
    }
    if let Ok(v) = serde_json::from_str::<Vec<String>>(s) {
        return v;
    }
    s.split([',', ' ', '\n'])
        .map(|u| u.trim().trim_matches('"').to_string())
        .filter(|u| !u.is_empty())
        .collect()
}

/// `2030-03`, `03/2030`, `03/30` or `2030-03-01` -> `2030-03`; anything else is kept as written.
fn expiry(s: &str) -> String {
    let s = s.trim();
    let num = |p: &str| p.trim().parse::<u32>().ok();
    if let Some((a, b)) = s.split_once(['-', '/']) {
        let b = b.split(['-', '/']).next().unwrap_or(b);
        if let (Some(an), Some(bn)) = (num(a), num(b)) {
            if an > 12 && (1..=12).contains(&bn) {
                return format!("{an:04}-{bn:02}");
            }
            if (1..=12).contains(&an) {
                let y = if b.trim().len() <= 2 { 2000 + bn } else { bn };
                return format!("{y:04}-{an:02}");
            }
        }
    }
    s.to_string()
}

/// `custom_fields` is a flat list of `name,type,value` triples. Anything that does not fit is kept
/// whole in one field rather than dropped.
fn custom_fields(item: &mut Item, s: &str) {
    let s = s.trim();
    if s.is_empty() {
        return;
    }
    let parts: Vec<&str> = s.split(',').collect();
    let known = |t: &str| {
        matches!(
            t.trim(),
            "text" | "hidden" | "email" | "date" | "phone" | "url" | "number" | "password"
        )
    };
    if parts.len().is_multiple_of(3) && parts.chunks(3).all(|c| known(c[1])) {
        for c in parts.chunks(3) {
            let kind = match c[1].trim() {
                "hidden" | "password" => FieldKind::Hidden,
                "email" => FieldKind::Email,
                "date" => FieldKind::Date,
                "phone" => FieldKind::Phone,
                "url" => FieldKind::Url,
                _ => FieldKind::Text,
            };
            add_field(item, c[0].trim(), kind, c[2].trim());
        }
    } else {
        add_field(item, "Custom fields", FieldKind::Multiline, s);
    }
}
