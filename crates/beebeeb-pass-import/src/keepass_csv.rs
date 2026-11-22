//! KeePass csv export (KeePass 2: `"Account","Login Name","Password","Web Site","Comments"`; KeePassXC:
//! `Group,Title,Username,Password,URL,Notes,TOTP,Icon,Last Modified,Created`).
//!
//! Format: <https://keepass.info/help/base/importexport.html> and
//! <https://keepassxc.org/docs/KeePassXC_UserGuide#_exporting_databases>.

use crate::keepass_xml::{Rec, emit};
use crate::time::parse_rfc3339_ms;
use crate::{Builder, Import, ImportError};

fn err(msg: impl ToString) -> ImportError {
    ImportError::Format("keepass csv", msg.to_string())
}

const IGNORED: [&str; 8] = [
    "icon",
    "uuid",
    "last access",
    "last accessed",
    "expires",
    "expiry time",
    "no.",
    "attachments",
];

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let text = std::str::from_utf8(data).map_err(|_| err("not utf-8"))?;
    let text = text.trim_start_matches('\u{feff}');
    let mut rd = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rd
        .headers()
        .map_err(err)?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let find = |names: &[&str]| headers.iter().position(|h| names.contains(&h.as_str()));
    let title = find(&["title", "account", "name"]);
    let user = find(&["username", "user name", "login name"]);
    let pass = find(&["password"]);
    let url = find(&["url", "web site", "website"]);
    let notes = find(&["notes", "comments", "note"]);
    let group = find(&["group tree", "group"]);
    let totp = find(&["totp", "otp"]);
    let created = find(&["created", "creation time"]);
    let updated = find(&["last modified", "last modification time"]);
    if title.is_none() && pass.is_none() {
        return Err(err("no title or password column"));
    }
    let known = [title, user, pass, url, notes, group, totp, created, updated];
    let mut b = Builder::default();
    for (i, row) in rd.records().enumerate() {
        let row = match row {
            Ok(r) => r,
            Err(e) => {
                b.skip(format!("row {}", i + 1), format!("unreadable row: {e}"));
                continue;
            }
        };
        let cell = |c: Option<usize>| c.and_then(|c| row.get(c)).unwrap_or("").to_string();
        let mut rec = Rec::default();
        for (k, v) in [
            ("Title", cell(title)),
            ("UserName", cell(user)),
            ("Password", cell(pass)),
            ("URL", cell(url)),
            ("Notes", cell(notes)),
            ("otp", cell(totp)),
        ] {
            rec.strings.push((k.to_string(), v));
        }
        for (c, h) in headers.iter().enumerate() {
            if known.contains(&Some(c)) || IGNORED.contains(&h.as_str()) || h.is_empty() {
                continue;
            }
            rec.strings
                .push((h.clone(), row.get(c).unwrap_or("").to_string()));
        }
        let g = cell(group);
        rec.group = g
            .split('/')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        // "Group Tree" starts with the database root; the plain group column does not
        if group.is_some_and(|c| headers[c] == "group tree") && rec.group.len() > 1 {
            rec.group.remove(0);
        }
        rec.created = parse_rfc3339_ms(&cell(created));
        rec.updated = parse_rfc3339_ms(&cell(updated));
        emit(&mut b, rec, now_ms, &format!("row {}", i + 1));
    }
    Ok(b.finish())
}
