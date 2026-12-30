//! Dashlane csv importer. Accepts the export zip (one csv per type: credentials, securenotes,
//! payments, personalInfo, ids) or a single csv of one type. The type is read from the header.
//! Shared row mapping (`Row`, `build`) is also used by `dashlane_json`.

use std::io::{Cursor, Read};

use beebeeb_pass::model::{FieldKind, Item, ItemType};

use crate::{Builder, Import, ImportError, add_field, add_url};

const ZIP_ENTRY_LIMIT: u64 = 64 * 1024 * 1024;

/// One record with case- and punctuation-insensitive keys (`cc_number` == `ccNumber`). Keys that no
/// mapping consumed are kept as custom fields, so nothing is dropped.
pub(crate) struct Row {
    cells: Vec<Cell>,
}

struct Cell {
    orig: String,
    low: String,
    val: String,
    used: bool,
}

impl Row {
    pub fn new(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        let cells = pairs
            .into_iter()
            .map(|(orig, val)| Cell {
                low: orig
                    .to_lowercase()
                    .chars()
                    .filter(|c| !matches!(c, '_' | '-' | ' '))
                    .collect(),
                orig,
                val,
                used: false,
            })
            .collect();
        Row { cells }
    }

    /// First non-empty value among the alias keys; marks every cell with those keys as consumed.
    pub fn take(&mut self, keys: &[&str]) -> String {
        let mut out = String::new();
        for c in self
            .cells
            .iter_mut()
            .filter(|c| keys.contains(&c.low.as_str()))
        {
            c.used = true;
            if out.is_empty() {
                out = c.val.clone();
            }
        }
        out
    }

    pub fn has(&self, keys: &[&str]) -> bool {
        self.cells.iter().any(|c| keys.contains(&c.low.as_str()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Login,
    Note,
    Card,
    Personal,
    Id,
}

fn kind_of_header(row: &Row) -> Option<Kind> {
    Some(if row.has(&["password"]) {
        Kind::Login
    } else if row.has(&["ccnumber", "cardnumber", "creditcardnumber"]) {
        Kind::Card
    } else if row.has(&["number"])
        && row.has(&["issuedate", "expirationdate", "placeofissue", "type"])
    {
        Kind::Id
    } else if row.has(&["firstname", "lastname"]) {
        Kind::Personal
    } else if row.has(&["title"]) && row.has(&["note", "notes", "content"]) {
        Kind::Note
    } else {
        return None;
    })
}

fn join(parts: &[String], sep: &str) -> String {
    parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

/// Map one record to an item. Empty records are skipped with a reason.
pub(crate) fn build(kind: Kind, mut row: Row, label: String, now: i64, b: &mut Builder) {
    let title = row
        .take(&["title", "name", "accountname"])
        .trim()
        .to_string();
    let category = row.take(&["category"]);
    let mut item;
    match kind {
        Kind::Login => {
            let (url, website, domain) = (
                row.take(&["url"]),
                row.take(&["website"]),
                row.take(&["domain"]),
            );
            let user = row.take(&["username", "login"]);
            let email = row.take(&["email"]);
            let (u2, u3) = (
                row.take(&["username2", "secondarylogin"]),
                row.take(&["username3"]),
            );
            let pass = row.take(&["password"]);
            let note = row.take(&["note", "notes"]);
            let otp = row.take(&["otpsecret", "otpurl", "totp"]);
            if title.is_empty()
                && user.is_empty()
                && email.is_empty()
                && pass.is_empty()
                && url.is_empty()
                && website.is_empty()
                && domain.is_empty()
                && note.is_empty()
                && otp.is_empty()
            {
                return b.skip(label, "empty entry");
            }
            let first_url = [&url, &website, &domain]
                .into_iter()
                .find(|u| !u.trim().is_empty());
            let t = if title.is_empty() {
                first_url.map(|u| u.trim().to_string()).unwrap_or_default()
            } else {
                title
            };
            item = Item::new(ItemType::Login, t, now);
            for u in [&url, &website, &domain] {
                add_url(&mut item, u);
            }
            add_field(&mut item, "Username", FieldKind::Text, &user);
            add_field(&mut item, "Email", FieldKind::Email, &email);
            add_field(&mut item, "Username 2", FieldKind::Text, &u2);
            add_field(&mut item, "Username 3", FieldKind::Text, &u3);
            add_field(&mut item, "Password", FieldKind::Hidden, &pass);
            item.notes = note;
            if !otp.trim().is_empty() {
                item.totp = Some(otp.trim().to_string());
            }
        }
        Kind::Note => {
            let note = row.take(&["note", "notes", "content", "text"]);
            if title.is_empty() && note.is_empty() {
                return b.skip(label, "empty entry");
            }
            item = Item::new(ItemType::Note, title, now);
            item.notes = note;
        }
        Kind::Card => {
            let holder = row.take(&["accountholder", "owner", "cardholdername", "nameoncard"]);
            let brand = row.take(&["type", "cardtype", "bank"]);
            let number = row.take(&["ccnumber", "cardnumber", "creditcardnumber"]);
            let code = row.take(&["code", "securitycode", "cvv"]);
            let (m, y) = (
                row.take(&["expirationmonth", "expmonth"]),
                row.take(&["expirationyear", "expyear"]),
            );
            let note = row.take(&["note", "notes"]);
            if number.is_empty() && code.is_empty() {
                return b.skip(label, "card without number");
            }
            item = Item::new(ItemType::Card, title, now);
            add_field(&mut item, "Cardholder", FieldKind::Text, &holder);
            add_field(&mut item, "Brand", FieldKind::Text, &brand);
            add_field(&mut item, "Number", FieldKind::Hidden, &number);
            if !m.is_empty() || !y.is_empty() {
                add_field(&mut item, "Expiry", FieldKind::Text, &format!("{m}/{y}"));
            }
            add_field(&mut item, "Security code", FieldKind::Hidden, &code);
            item.notes = note;
        }
        Kind::Personal => {
            let name = join(
                &[
                    row.take(&["firstname"]),
                    row.take(&["middlename"]),
                    row.take(&["lastname"]),
                ],
                " ",
            );
            let email = row.take(&["email"]);
            let phone = row.take(&["phonenumber", "phone"]);
            let user = row.take(&["login", "username"]);
            let addr = join(
                &[
                    row.take(&["address", "street"]),
                    row.take(&["zip", "zipcode", "postalcode"]),
                    row.take(&["city"]),
                    row.take(&["state"]),
                    row.take(&["country"]),
                ],
                ", ",
            );
            let dob = row.take(&["dateofbirth", "birthdate"]);
            let note = row.take(&["note", "notes"]);
            let t = if title.is_empty() {
                name.clone()
            } else {
                title
            };
            item = Item::new(ItemType::Identity, t, now);
            add_field(&mut item, "Name", FieldKind::Text, &name);
            add_field(&mut item, "Email", FieldKind::Email, &email);
            add_field(&mut item, "Phone", FieldKind::Phone, &phone);
            add_field(&mut item, "Username", FieldKind::Text, &user);
            add_field(&mut item, "Address", FieldKind::Text, &addr);
            add_field(&mut item, "Date of birth", FieldKind::Date, &dob);
            item.notes = note;
        }
        Kind::Id => {
            let ty = row.take(&["type"]);
            let number = row.take(&["number", "idnumber"]);
            let name = row.take(&["fullname", "name"]);
            let item_ty = match ty.to_lowercase() {
                t if t.contains("passport") => ItemType::Passport,
                t if t.contains("driver") => ItemType::DriverLicence,
                _ => ItemType::Identity,
            };
            let issued = row.take(&["issuedate"]);
            let expires = row.take(&["expirationdate", "expirydate"]);
            let place = row.take(&["placeofissue"]);
            let state = row.take(&["state"]);
            let country = row.take(&["country"]);
            if number.is_empty() && name.is_empty() && title.is_empty() {
                return b.skip(label, "empty entry");
            }
            let t = if title.is_empty() {
                if ty.is_empty() {
                    name.clone()
                } else {
                    ty.clone()
                }
            } else {
                title
            };
            item = Item::new(item_ty, t, now);
            add_field(&mut item, "Name", FieldKind::Text, &name);
            add_field(&mut item, "Number", FieldKind::Hidden, &number);
            add_field(&mut item, "Issued", FieldKind::Date, &issued);
            add_field(&mut item, "Expires", FieldKind::Date, &expires);
            add_field(&mut item, "Place of issue", FieldKind::Text, &place);
            add_field(&mut item, "State", FieldKind::Text, &state);
            add_field(&mut item, "Country", FieldKind::Text, &country);
        }
    }
    let category = category.trim();
    if !category.is_empty() {
        item.tags.push(category.to_string());
    }
    for c in row.cells.iter().filter(|c| !c.used) {
        add_field(&mut item, &c.orig, FieldKind::Text, &c.val);
    }
    b.push(item);
}

fn csv_file(data: &[u8], now: i64, b: &mut Builder) -> Result<(), ImportError> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let err = |e: csv::Error| ImportError::Format("dashlane csv", e.to_string());
    let mut rdr = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let headers: Vec<String> = rdr
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().to_string())
        .collect();
    let probe = Row::new(headers.iter().map(|h| (h.clone(), String::new())));
    let Some(kind) = kind_of_header(&probe) else {
        return Err(ImportError::Format(
            "dashlane csv",
            "unrecognized columns".into(),
        ));
    };
    for (i, rec) in rdr.records().enumerate() {
        let rec = rec.map_err(err)?;
        let row = Row::new(
            headers
                .iter()
                .enumerate()
                .map(|(n, h)| (h.clone(), rec.get(n).unwrap_or("").to_string())),
        );
        let label = rec
            .get(
                headers
                    .iter()
                    .position(|h| h.eq_ignore_ascii_case("title"))
                    .unwrap_or(usize::MAX),
            )
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("row {}", i + 2));
        build(kind, row, label, now, b);
    }
    Ok(())
}

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let mut b = Builder::default();
    if !data.starts_with(b"PK") {
        csv_file(data, now_ms, &mut b)?;
        return Ok(b.finish());
    }
    let zerr = |e: zip::result::ZipError| ImportError::Format("dashlane csv", e.to_string());
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(zerr)?;
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(zerr)?;
        if file.is_dir() {
            continue;
        }
        let name = String::from_utf8_lossy(file.name_raw()).into_owned();
        if !name.to_lowercase().ends_with(".csv") {
            b.skip(name, "not a csv file");
            continue;
        }
        let mut buf = Vec::new();
        file.take(ZIP_ENTRY_LIMIT)
            .read_to_end(&mut buf)
            .map_err(|e| ImportError::Format("dashlane csv", e.to_string()))?;
        if csv_file(&buf, now_ms, &mut b).is_err_and(|e| matches!(e, ImportError::Format(..))) {
            b.skip(name, "unreadable file");
        }
    }
    Ok(b.finish())
}
