//! LastPass csv importer. Columns: `url,username,password,totp,extra,name,grouping,fav`.
//! A row whose url is `http://sn` is a secure note; its `extra` holds `NoteType:` and `Key:Value` lines.

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

const FMT: &str = "lastpass csv";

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
    let (Some(url_c), Some(name_c), Some(extra_c)) = (col("url"), col("name"), col("extra")) else {
        return Err(ImportError::Format(
            FMT,
            "missing url/name/extra columns".into(),
        ));
    };
    let (user_c, pass_c, totp_c, group_c, fav_c) = (
        col("username"),
        col("password"),
        col("totp"),
        col("grouping"),
        col("fav"),
    );

    let mut b = Builder::default();
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let get = |c: Option<usize>| c.and_then(|c| rec.get(c)).unwrap_or("");
        let url = get(Some(url_c)).trim();
        let name = get(Some(name_c)).trim();
        let extra = get(Some(extra_c)).replace("\r\n", "\n");
        let label = if name.is_empty() {
            format!("row {}", i + 2)
        } else {
            name.to_string()
        };
        let (user, pass, totp) = (get(user_c).trim(), get(pass_c), get(totp_c).trim());
        let group = get(group_c).trim();
        let fav = matches!(get(fav_c).trim(), "1" | "true");

        let mut item = if url == "http://sn" {
            secure_note_item(name, &extra, now_ms)
        } else {
            if url.is_empty()
                && user.is_empty()
                && pass.is_empty()
                && name.is_empty()
                && extra.trim().is_empty()
            {
                b.skip(label, "empty entry");
                continue;
            }
            let mut it = Item::new(
                ItemType::Login,
                if name.is_empty() { url } else { name },
                now_ms,
            );
            add_field(&mut it, "Username", FieldKind::Text, user);
            add_field(&mut it, "Password", FieldKind::Hidden, pass);
            add_url(&mut it, url);
            it.notes = extra.trim_end().to_string();
            it
        };
        if !totp.is_empty() && item.item_type == ItemType::Login {
            item.totp = Some(totp.to_string());
        }
        if !group.is_empty() {
            item.tags.push(group.replace('\\', "/"));
        }
        item.favorite = fav;
        b.push(item);
    }
    Ok(b.finish())
}

/// Split `extra` into ordered `(key, value)` pairs. A line starts a new pair when it looks like
/// `Key:value`; other lines continue the previous value. After `Notes` everything is the note body.
fn parse_extra(extra: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in extra.split('\n') {
        let in_notes = out.last().is_some_and(|(k, _)| k == "Notes");
        if !in_notes
            && let Some((k, v)) = line.split_once(':')
            && !k.is_empty()
            && k.len() <= 40
            && k.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '/' | '-' | '_'))
        {
            out.push((k.to_string(), v.to_string()));
        } else if let Some((_, v)) = out.last_mut() {
            v.push('\n');
            v.push_str(line);
        } else if !line.is_empty() {
            out.push((String::new(), line.to_string()));
        }
    }
    out
}

fn join(parts: &[&str], sep: &str) -> String {
    parts
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(sep)
}

fn secure_note_item(name: &str, extra: &str, now: i64) -> Item {
    let pairs = parse_extra(extra);
    let get = |k: &str| {
        pairs
            .iter()
            .find(|(pk, _)| pk == k)
            .map(|(_, v)| v.trim())
            .unwrap_or("")
    };
    let title = if name.is_empty() { "Secure note" } else { name };
    let note_type = get("NoteType");
    let notes = pairs
        .iter()
        .find(|(k, _)| k == "Notes")
        .map(|(_, v)| v.trim_end().to_string())
        .unwrap_or_default();

    match note_type {
        "" => {
            let mut it = Item::new(ItemType::Note, title, now);
            it.notes = extra.trim_end().to_string();
            it
        }
        "Credit Card" => {
            let mut it = Item::new(ItemType::Card, title, now);
            add_field(&mut it, "Cardholder", FieldKind::Text, get("Name on Card"));
            add_field(&mut it, "Number", FieldKind::Hidden, get("Number"));
            add_field(
                &mut it,
                "Expiry",
                FieldKind::Month,
                &month_year(get("Expiration Date")),
            );
            add_field(&mut it, "CVC", FieldKind::Hidden, get("Security Code"));
            add_field(&mut it, "Type", FieldKind::Text, get("Type"));
            add_field(
                &mut it,
                "Start date",
                FieldKind::Month,
                &month_year(get("Start Date")),
            );
            it.notes = notes;
            it
        }
        "Address" => {
            let mut it = Item::new(ItemType::Identity, title, now);
            let full = join(
                &[get("First Name"), get("Middle Name"), get("Last Name")],
                " ",
            );
            add_field(&mut it, "Full name", FieldKind::Text, &full);
            add_field(&mut it, "Email", FieldKind::Email, get("Email Address"));
            add_field(&mut it, "Phone", FieldKind::Phone, get("Phone"));
            add_field(
                &mut it,
                "Birth date",
                FieldKind::Date,
                &birthday(get("Birthday")),
            );
            let city = join(&[get("Zip / Postal Code"), get("City / Town")], " ");
            let addr = join(
                &[
                    get("Address 1"),
                    get("Address 2"),
                    get("Address 3"),
                    &city,
                    get("County"),
                    get("State"),
                    get("Country"),
                ],
                "\n",
            );
            add_field(&mut it, "Address", FieldKind::Multiline, &addr);
            add_field(&mut it, "Company", FieldKind::Text, get("Company"));
            for (label, key, kind) in [
                ("Title", "Title", FieldKind::Text),
                ("Username", "Username", FieldKind::Text),
                ("Gender", "Gender", FieldKind::Text),
                ("Timezone", "Timezone", FieldKind::Text),
                ("Evening phone", "Evening Phone", FieldKind::Phone),
                ("Mobile phone", "Mobile Phone", FieldKind::Phone),
                ("Fax", "Fax", FieldKind::Phone),
            ] {
                add_field(&mut it, label, kind, get(key));
            }
            it.notes = notes;
            it
        }
        other => {
            // Bank Account, SSH Key, Wi-Fi Password, ...: keep every pair as a field on a custom item.
            let mut it = Item::new(ItemType::Custom, title, now);
            for (k, v) in &pairs {
                if matches!(k.as_str(), "NoteType" | "Language" | "Notes" | "") {
                    continue;
                }
                let kind = if v.contains('\n') {
                    FieldKind::Multiline
                } else if matches!(
                    k.as_str(),
                    "Pin" | "PIN" | "Account Number" | "Routing Number" | "Private Key"
                ) || k.to_lowercase().contains("password")
                {
                    FieldKind::Hidden
                } else {
                    FieldKind::Text
                };
                add_field(&mut it, k, kind, v.trim());
            }
            add_field(&mut it, "Note type", FieldKind::Text, other);
            it.notes = notes;
            it
        }
    }
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn month_num(s: &str) -> Option<usize> {
    let s = s.trim().to_lowercase();
    MONTHS
        .iter()
        .position(|m| *m == s)
        .map(|i| i + 1)
        .or_else(|| s.parse().ok().filter(|n| (1..=12).contains(n)))
}

/// `March,2030` -> `2030-03`; unparseable input is kept as written.
fn month_year(s: &str) -> String {
    let s = s.trim();
    if let Some((m, y)) = s.split_once(',')
        && let (Some(m), Ok(y)) = (month_num(m), y.trim().parse::<u32>())
    {
        return format!("{y:04}-{m:02}");
    }
    s.to_string()
}

/// `January,1,1980` -> `1980-01-01`; unparseable input is kept as written.
fn birthday(s: &str) -> String {
    let parts: Vec<&str> = s.trim().split(',').collect();
    if let [m, d, y] = parts[..]
        && let (Some(m), Ok(d), Ok(y)) = (
            month_num(m),
            d.trim().parse::<u32>(),
            y.trim().parse::<u32>(),
        )
    {
        return format!("{y:04}-{m:02}-{d:02}");
    }
    s.trim().to_string()
}
