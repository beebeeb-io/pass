//! KeePass 2 XML export (`KeePassFile`), and the record mapping shared with the csv and kdbx importers.
//!
//! Format: <https://keepass.info/help/base/importexport.html> and the `KeePassFile` schema written by
//! KeePass 2 / KeePassXC ("KeePass XML (2.x)"). Groups become tags, custom strings become fields,
//! `otp` becomes the totp secret. Nothing here logs or prints item content.

use beebeeb_pass::model::{FieldKind, Item, ItemType};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::time::parse_rfc3339_ms;
use crate::{Builder, Import, ImportError, add_field, add_url};

/// One KeePass entry, whatever file it came from.
#[derive(Default)]
pub(crate) struct Rec {
    /// Every string of the entry, standard ones (`Title`, `UserName`, ...) included, in file order.
    pub strings: Vec<(String, String)>,
    pub tags: Vec<String>,
    /// Group names from the top (the root group itself excluded).
    pub group: Vec<String>,
    pub created: Option<i64>,
    pub updated: Option<i64>,
    /// Raw expiry time, only when the entry is set to expire.
    pub expires: Option<String>,
    pub in_recycle_bin: bool,
    /// Names of binary attachments (not imported).
    pub attachments: Vec<String>,
}

const STANDARD: [&str; 6] = ["Title", "UserName", "Password", "URL", "Notes", "otp"];

fn is_secret_name(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "pass", "secret", "pin", "key", "token", "seed", "private", "cvv", "cvc",
    ]
    .iter()
    .any(|k| n.contains(k))
}

fn otp_uri(secret: &str, period: &str, digits: &str, algo: &str) -> String {
    let mut u = format!(
        "otpauth://totp/?secret={}",
        secret.replace(' ', "").to_uppercase()
    );
    if !period.is_empty() {
        u.push_str(&format!("&period={period}"));
    }
    if !digits.is_empty() {
        u.push_str(&format!("&digits={digits}"));
    }
    if let Some(a) = algo.strip_prefix("HMAC-") {
        u.push_str(&format!("&algorithm={a}"));
    }
    u
}

/// Turn one record into an item (or a skip with a reason).
pub(crate) fn emit(b: &mut Builder, rec: Rec, now: i64, fallback_label: &str) {
    let get = |k: &str| {
        rec.strings
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    };
    let title = get("Title").to_string();
    let (user, pass, url, notes, otp) = (
        get("UserName"),
        get("Password"),
        get("URL"),
        get("Notes"),
        get("otp"),
    );
    let mut totp = otp.trim().to_string();
    if totp.is_empty() {
        // KeePass 2 native time-based OTP strings, and the common TOTP plugin keys.
        let secret = get("TimeOtp-Secret-Base32");
        let secret = if secret.is_empty() {
            get("TOTP Seed")
        } else {
            secret
        };
        if !secret.is_empty() {
            let settings = get("TOTP Settings");
            let (mut period, mut digits) = (
                get("TimeOtp-Period").to_string(),
                get("TimeOtp-Length").to_string(),
            );
            if let Some((p, d)) = settings.split_once(';') {
                period = p.trim().to_string();
                digits = d.trim().to_string();
            }
            totp = otp_uri(secret, &period, &digits, get("TimeOtp-Algorithm"));
        }
    } else if !totp.contains("://") {
        // a bare base32 secret
        totp = otp_uri(&totp, "", "", "");
    }
    let consumed = |k: &str| {
        STANDARD.contains(&k)
            || [
                "TimeOtp-Secret-Base32",
                "TimeOtp-Period",
                "TimeOtp-Length",
                "TimeOtp-Algorithm",
                "TOTP Seed",
                "TOTP Settings",
            ]
            .contains(&k)
    };
    let label = if title.is_empty() {
        fallback_label.to_string()
    } else {
        title.clone()
    };
    let custom: Vec<&(String, String)> = rec
        .strings
        .iter()
        .filter(|(k, v)| !consumed(k) && !v.is_empty())
        .collect();
    if title.is_empty()
        && user.is_empty()
        && pass.is_empty()
        && url.is_empty()
        && notes.is_empty()
        && totp.is_empty()
        && custom.is_empty()
    {
        b.skip(label, "empty entry");
        return;
    }
    let is_login = !(user.is_empty() && pass.is_empty() && url.is_empty() && totp.is_empty());
    let mut item = Item::new(
        if is_login {
            ItemType::Login
        } else {
            ItemType::Note
        },
        title,
        now,
    );
    item.notes = notes.to_string();
    item.created = rec.created.unwrap_or(now);
    item.updated = rec.updated.unwrap_or(item.created);
    if is_login {
        add_field(&mut item, "Username", FieldKind::Text, user);
        add_field(&mut item, "Password", FieldKind::Hidden, pass);
        add_url(&mut item, url);
        if !totp.is_empty() {
            item.totp = Some(totp);
        }
    }
    for (k, v) in custom {
        let kind = if is_secret_name(k) {
            FieldKind::Hidden
        } else if v.contains('\n') {
            FieldKind::Multiline
        } else {
            FieldKind::Text
        };
        add_field(&mut item, k, kind, v);
    }
    if let Some(e) = &rec.expires {
        item.expires = Some(e.clone());
    }
    let group: Vec<&str> = rec
        .group
        .iter()
        .map(String::as_str)
        .filter(|g| !g.is_empty())
        .collect();
    if !group.is_empty() {
        item.tags.push(group.join("/"));
    }
    for t in &rec.tags {
        let t = t.trim();
        if t.is_empty() {
            continue;
        }
        if matches!(
            t.to_lowercase().as_str(),
            "favorite" | "favourite" | "favorites" | "favourites"
        ) {
            item.favorite = true;
        } else if !item.tags.iter().any(|x| x == t) {
            item.tags.push(t.to_string());
        }
    }
    if rec.in_recycle_bin {
        item.trashed = Some(now);
    }
    for a in &rec.attachments {
        b.skip(label.clone(), format!("attachment \"{a}\" not imported"));
    }
    b.push(item);
}

pub(crate) fn split_tags(s: &str) -> Vec<String> {
    s.split([';', ','])
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

struct Frame {
    name: String,
    uuid: String,
    in_bin: bool,
}

fn err(msg: impl ToString) -> ImportError {
    ImportError::Format("keepass xml", msg.to_string())
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => return None,
    })
}

pub(crate) fn import(
    data: &[u8],
    now_ms: i64,
    _password: Option<&str>,
) -> Result<Import, ImportError> {
    let mut rd = Reader::from_reader(data);
    let mut buf = Vec::new();
    let mut path: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut groups: Vec<Frame> = Vec::new();
    let mut bin_uuid = String::new();
    let mut rec: Option<Rec> = None;
    let mut entry_uuid = String::new();
    let (mut skey, mut sval, mut sprotected) = (String::new(), String::new(), false);
    let mut bkey = String::new();
    let mut expires_flag = false;
    let mut expiry = String::new();
    let mut seen_root = false;
    let mut b = Builder::default();

    loop {
        let ev = rd.read_event_into(&mut buf).map_err(err)?;
        match ev {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                text.clear();
                let in_history = path.iter().any(|p| p == "History");
                if name == "KeePassFile" || name == "Root" {
                    seen_root = true;
                }
                if name == "Group" && !in_history {
                    groups.push(Frame {
                        name: String::new(),
                        uuid: String::new(),
                        in_bin: false,
                    });
                } else if name == "Entry" && !in_history {
                    rec = Some(Rec::default());
                    entry_uuid.clear();
                    expires_flag = false;
                    expiry.clear();
                } else if name == "String" && rec.is_some() && !in_history {
                    skey.clear();
                    sval.clear();
                    sprotected = false;
                } else if name == "Value" && rec.is_some() && !in_history {
                    sprotected = e.attributes().flatten().any(|a| {
                        a.key.as_ref() == b"Protected"
                            && a.value.as_ref().eq_ignore_ascii_case(b"True")
                    });
                }
                path.push(name);
            }
            Event::Empty(_) => text.clear(),
            Event::Text(t) => text.push_str(&t.decode().map_err(err)?),
            Event::CData(t) => text.push_str(&t.decode().map_err(err)?),
            Event::GeneralRef(r) => {
                if let Some(c) = r.resolve_char_ref().map_err(err)? {
                    text.push(c);
                } else if let Some(c) = entity(&r.decode().map_err(err)?) {
                    text.push(c);
                }
            }
            Event::End(_) => {
                let name = path.pop().unwrap_or_default();
                let parent = path.last().map(String::as_str).unwrap_or("");
                let in_history = path.iter().any(|p| p == "History");
                let t = std::mem::take(&mut text);
                match (name.as_str(), parent) {
                    ("RecycleBinUUID", "Meta") => bin_uuid = t,
                    ("Name", "Group") if !in_history => {
                        if let Some(g) = groups.last_mut() {
                            g.name = t;
                        }
                    }
                    ("UUID", "Group") if !in_history => {
                        if let Some(g) = groups.last_mut() {
                            g.in_bin = !bin_uuid.is_empty() && t == bin_uuid;
                            g.uuid = t;
                        }
                    }
                    ("UUID", "Entry") if !in_history => entry_uuid = t,
                    ("Key", "String") if !in_history => skey = t,
                    ("Value", "String") if !in_history => {
                        if sprotected && !t.is_empty() {
                            return Err(err(
                                "values are encrypted inside this file; export as KeePass XML (2.x) or open the .kdbx instead",
                            ));
                        }
                        sval = t;
                    }
                    ("String", "Entry") if !in_history => {
                        if let Some(r) = rec.as_mut() {
                            r.strings
                                .push((std::mem::take(&mut skey), std::mem::take(&mut sval)));
                        }
                    }
                    ("Key", "Binary") if !in_history => bkey = t,
                    ("Binary", "Entry") if !in_history => {
                        if let Some(r) = rec.as_mut() {
                            r.attachments.push(std::mem::take(&mut bkey));
                        }
                    }
                    ("Tags", "Entry") if !in_history => {
                        if let Some(r) = rec.as_mut() {
                            r.tags = split_tags(&t);
                        }
                    }
                    ("CreationTime", "Times") if !in_history => {
                        if let Some(r) = rec.as_mut() {
                            r.created = parse_rfc3339_ms(&t);
                        }
                    }
                    ("LastModificationTime", "Times") if !in_history => {
                        if let Some(r) = rec.as_mut() {
                            r.updated = parse_rfc3339_ms(&t);
                        }
                    }
                    ("Expires", "Times") if !in_history => {
                        expires_flag = t.trim().eq_ignore_ascii_case("true")
                    }
                    ("ExpiryTime", "Times") if !in_history => expiry = t,
                    ("Entry", _) if !in_history => {
                        if let Some(mut r) = rec.take() {
                            // names of the groups above this entry, root group excluded
                            r.group = groups.iter().skip(1).map(|g| g.name.clone()).collect();
                            r.in_recycle_bin = groups.iter().any(|g| g.in_bin);
                            if expires_flag && !expiry.is_empty() {
                                r.expires = Some(expiry.clone());
                            }
                            let _ = &entry_uuid;
                            emit(&mut b, r, now_ms, "(untitled)");
                        }
                    }
                    ("Group", _) if !in_history => {
                        groups.pop();
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    if !seen_root {
        return Err(err("no KeePassFile element"));
    }
    Ok(b.finish())
}
