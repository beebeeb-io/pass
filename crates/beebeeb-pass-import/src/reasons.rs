//! The readers' reasons in the words a person reads. A reason stands behind "Title: " and behind
//! "3 skipped: ", so it starts with a capital and has no full stop at the end.

/// `reason` as every app shows it. A reason that is not known here stays as it is: the lines of our own
/// backup and those that begin with "not imported:" are such lines.
pub(crate) fn plain(reason: &str) -> String {
    let words = match reason {
        "empty entry" | "item without credentials" => "Nothing in it to import",
        "in trash" => "It was in the trash",
        "card without number" => "No card number",
        "not a csv file" => "Not a list of items",
        "not an object"
        | "malformed row: too few columns"
        | "item could not be read (unknown type or damaged)"
        | "unreadable file" => "Pass could not read it",
        "passkey without key material"
        | "passkey without rp id or credential id"
        | "passkey key is not an ES256 (P-256) private key" => {
            "Its passkey could not be read. Add a new one on the website"
        }
        "passkey not in this import" => "Its passkey did not come in. Add a new one on the website",
        "totp without secret" => "Its two-factor code could not be read",
        "attached file contents are not part of this export" => {
            "Its files are not in the export. Add them again"
        }
        _ => return by_start(reason),
    };
    words.to_string()
}

/// The reasons that carry a name or a detail after a fixed start.
fn by_start(reason: &str) -> String {
    for start in [
        "unsupported item type ",
        "unsupported category ",
        "unsupported type ",
        "unsupported section ",
    ] {
        if let Some(rest) = reason.strip_prefix(start) {
            let kind = "Pass can't import this kind of item";
            return match word(rest) {
                Some(w) => format!("{kind}: {w}"),
                None => kind.to_string(),
            };
        }
    }
    if let Some(rest) = reason.strip_prefix("csv has no columns for type ") {
        let kind = rest.split(';').next().unwrap_or(rest).trim();
        let what = if kind.is_empty() {
            String::new()
        } else {
            format!(": {}", kind.to_lowercase())
        };
        return format!("This file has no details of this kind{what}. Export as JSON instead");
    }
    if let Some(name) = reason
        .strip_prefix("attachment \"")
        .and_then(|r| r.strip_suffix("\" not imported"))
    {
        return format!("The file \"{name}\" did not come in. Add it again");
    }
    for (start, words) in [
        ("unreadable row", "Pass could not read it"),
        (
            "passkey is not exportable from Keeper",
            "Keeper does not export passkeys. Add a new one on the website",
        ),
        (
            "passkey extensions not imported",
            "The passkey came in without its extra data",
        ),
        (
            "attachments not imported",
            "Its files are not in the export. Add them again",
        ),
        (
            "email alias itself not imported",
            "The email alias stays with Proton. Its address is in the note",
        ),
    ] {
        if reason.starts_with(start) {
            return words.to_string();
        }
    }
    reason.to_string()
}

/// The name of a kind as a word: `Some("passkey_thing")` is "passkey thing"; a number or `None` is no word.
fn word(rest: &str) -> Option<String> {
    let inner = rest
        .strip_prefix("Some(")
        .and_then(|r| r.strip_suffix(')'))
        .unwrap_or(rest);
    let inner = inner.trim_matches('"');
    if inner == "None" || !inner.chars().any(char::is_alphabetic) {
        return None;
    }
    Some(inner.replace('_', " ").to_lowercase())
}
