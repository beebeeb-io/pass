//! Import screen logic: read an export from disk, parse it with `beebeeb-pass-import`, hold the preview.

pub use beebeeb_pass_import::{Format, Import, SOURCES, Source};
use beebeeb_pass_import::{ImportError, guess};
use std::collections::HashMap;

/// Every source the crate reads, in the crate's order, minus cxf (the desktop has no cxf entry yet).
#[cfg(test)]
pub const FORMATS: [Format; 19] = {
    let mut out = [Format::Beebeeb; 19];
    let mut i = 0;
    while i < 19 {
        out[i] = Format::ALL[i];
        i += 1;
    }
    out
};

/// Parse `data` as `format`. The error is a sentence for the person; nothing from the file is echoed.
pub fn parse(
    format: Format,
    data: &[u8],
    now_ms: i64,
    password: Option<&str>,
) -> Result<Import, &'static str> {
    let password = password.filter(|p| !p.is_empty());
    if format.needs_password() && password.is_none() {
        return Err("This file is protected. Enter its password.");
    }
    let read = beebeeb_pass_import::import(format, data, now_ms, password);
    read.map(files_come_along).map_err(|e| match e {
        ImportError::Encrypted => "That export is encrypted. Export it unencrypted and try again.",
        ImportError::Format(..) if format.needs_password() => {
            "That isn't a valid file, or the password is wrong."
        }
        ImportError::PasswordRequired => "This file is protected. Enter its password.",
        ImportError::WrongPassword => "That isn't a valid file, or the password is wrong.",
        ImportError::Format(..) | ImportError::UnknownFormat => {
            "That file isn't a valid export in the chosen format."
        }
    })
}

/// The desktop uploads the files that are in our own export (`item_files`), so the lines that say a file stayed out go. A
/// file that was missing in the export keeps its line. A line counts all files of an item, `item_files` has those that
/// were there; they are matched by title, because a line names no more than that.
fn files_come_along(mut read: Import) -> Import {
    let mut came: HashMap<String, usize> = HashMap::new();
    for (item, files) in read.items.iter().zip(&read.item_files) {
        *came.entry(item.title.clone()).or_default() += files.len();
    }
    read.preview.skipped.retain_mut(|line| {
        let Some(here) = came.get_mut(&line.label).filter(|n| line.kept && **n > 0) else {
            return true;
        };
        let count = line.reason.split(' ').next().map(str::parse::<usize>);
        let Some(Ok(all)) = count else { return true };
        let found = all.min(*here);
        *here -= found;
        match all - found {
            0 => return false,
            1 => line.reason = "1 file was not imported. Add it to the item again.".into(),
            n => {
                line.reason = format!("{n} files were not imported. Add them to the item again.");
            }
        }
        true
    });
    read
}

fn clean(path: &str) -> &str {
    path.trim().trim_matches('"')
}

pub fn read_and_parse(
    format: Format,
    path: &str,
    password: Option<&str>,
) -> Result<Import, &'static str> {
    let data = std::fs::read(clean(path)).map_err(|_| "Couldn't read that file.")?;
    parse(format, &data, now_ms(), password)
}

/// The format a file looks like, from its name and first bytes; `None` when nothing matches.
pub fn detect(path: &str) -> Option<Format> {
    use std::io::Read;
    let path = clean(path);
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(8192)
        .read_to_end(&mut head)
        .ok()?;
    guess(path, &head)
}

/// The manager that lists `f` among its formats.
pub fn source_owning(f: Format) -> Option<&'static Source> {
    SOURCES.iter().find(|s| s.formats.contains(&f))
}

/// The format to read `path` as for `source`, and the name of another manager when the file is sure of one:
/// `detect` when it belongs to the source or is sure of another manager's format; else the first format of
/// the source whose ending the file has; else the source's first format.
pub fn format_for(source: &Source, path: &str) -> (Format, Option<&'static str>) {
    format_for_detected(source, path, detect(path))
}

fn format_for_detected(
    source: &Source,
    path: &str,
    detected: Option<Format>,
) -> (Format, Option<&'static str>) {
    if let Some(f) = detected {
        if source.formats.contains(&f) {
            return (f, None);
        }
        if let Some(owner) = source_owning(f)
            && owner.id != source.id
        {
            return (f, Some(owner.name));
        }
    }
    let name = clean(path).to_ascii_lowercase();
    if let Some(f) = source
        .formats
        .iter()
        .find(|f| f.extensions().iter().any(|e| name.ends_with(&format!(".{e}"))))
    {
        return (*f, None);
    }
    (source.formats[0], None)
}

/// The manager a file dropped on the first step belongs to: the one that owns its detected format, else the
/// first one with a format whose ending the file has.
pub fn source_for_file(path: &str) -> Option<&'static Source> {
    if let Some(f) = detect(path)
        && let Some(owner) = source_owning(f)
    {
        return Some(owner);
    }
    let name = clean(path).to_ascii_lowercase();
    SOURCES.iter().find(|s| {
        s.formats
            .iter()
            .any(|f| f.extensions().iter().any(|e| name.ends_with(&format!(".{e}"))))
    })
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BW: &str = r#"{"encrypted":false,"folders":[],"items":[
        {"type":1,"name":"Mail","login":{"username":"a","password":"b","uris":[{"uri":"https://m.example"}]}},
        {"type":2,"name":"Note","notes":"hi"}]}"#;

    #[test]
    fn preview_counts_and_bad_files() {
        let i = parse(Format::BitwardenJson, BW.as_bytes(), 0, None).unwrap();
        assert_eq!((i.preview.login, i.preview.note, i.items.len()), (1, 1, 2));
        assert!(parse(Format::BitwardenJson, b"nope", 0, None).is_err());
        assert!(read_and_parse(Format::BitwardenJson, "/definitely/not/here.json", None).is_err());
    }

    #[test]
    fn a_line_goes_when_its_files_come_along_and_counts_what_is_missing() {
        use beebeeb_pass::model::{Item, ItemType};
        use beebeeb_pass_import::{ImportFile, Skipped};
        let file = |name: &str| ImportFile {
            name: name.into(),
            mime: String::new(),
            bytes: b"x".to_vec().into(),
        };
        let line = |label: &str, reason: &str, kept| Skipped {
            label: label.into(),
            reason: reason.into(),
            kept,
        };
        let mut read = parse(Format::BitwardenJson, BW.as_bytes(), 0, None).unwrap();
        read.items = ["Whole", "Half", "None"]
            .map(|t| Item::new(ItemType::Note, t, 0))
            .to_vec();
        read.item_files = vec![vec![file("a"), file("b")], vec![file("c")], vec![]];
        read.preview.skipped = vec![
            line(
                "Whole",
                "2 files were not imported. Add them to the item again.",
                true,
            ),
            line(
                "Half",
                "2 files were not imported. Add them to the item again.",
                true,
            ),
            line(
                "None",
                "1 file was not imported. Add it to the item again.",
                true,
            ),
            line("Whole", "item could not be read", false),
        ];
        assert_eq!(
            files_come_along(read).preview.skipped,
            [
                line(
                    "Half",
                    "1 file was not imported. Add it to the item again.",
                    true
                ),
                line(
                    "None",
                    "1 file was not imported. Add it to the item again.",
                    true
                ),
                line("Whole", "item could not be read", false),
            ]
        );
    }

    #[test]
    fn protected_formats_ask_for_a_password_first() {
        assert!(Format::Kdbx.needs_password());
        assert_eq!(
            parse(Format::Kdbx, b"x", 0, None).unwrap_err(),
            "This file is protected. Enter its password."
        );
        assert_eq!(
            parse(Format::Beebeeb, b"x", 0, Some("")).unwrap_err(),
            "This file is protected. Enter its password."
        );
    }

    #[test]
    fn every_format_stands_under_a_source() {
        for (i, f) in FORMATS.iter().enumerate() {
            assert!(!FORMATS[..i].contains(f));
            assert!(source_owning(*f).is_some(), "{f:?} has no source");
        }
        for s in SOURCES {
            assert!(!s.formats.is_empty(), "{} has no format", s.id);
            for f in s.formats {
                let owner = source_owning(*f).expect("a source");
                assert!(owner.formats.contains(f), "{f:?} of {}", s.id);
            }
        }
        assert_eq!(detect("/definitely/not/here.json"), None);
    }

    #[test]
    fn a_file_is_read_as_its_source_or_as_the_one_it_is_sure_of() {
        let src = |id: &str| SOURCES.iter().find(|s| s.id == id).expect("source");
        // Nothing at this path: `detect` is None and the ending picks the format.
        let (f, other) = format_for(src("chrome"), "/nowhere/export.csv");
        assert_eq!((f, other), (Format::ChromeCsv, None));
        let (f, other) = format_for(src("1password"), "/nowhere/export.1pux");
        assert_eq!((f, other), (Format::OnePux, None));
        let (f, other) = format_for(src("1password"), "/nowhere/export.csv");
        assert_eq!((f, other), (Format::OnePasswordCsv, None));
        let (f, other) = format_for(src("keepass"), "/nowhere/export.kdbx");
        assert_eq!((f, other), (Format::Kdbx, None));
        // No ending to go by: the source's first format.
        let (f, other) = format_for(src("keepass"), "/nowhere/export");
        assert_eq!((f, other), (Format::Kdbx, None));
        // A format of the source wins over the ending.
        let (f, other) = format_for_detected(src("bitwarden"), "x.csv", Some(Format::BitwardenJson));
        assert_eq!((f, other), (Format::BitwardenJson, None));
        // Sure of another manager's file: read as that, and say whose it is.
        let (f, other) = format_for_detected(src("bitwarden"), "x.csv", Some(Format::ProtonJson));
        assert_eq!((f, other), (Format::ProtonJson, Some("Proton Pass")));
    }

    #[test]
    fn a_dropped_file_finds_its_manager_by_content_or_ending() {
        assert_eq!(
            source_for_file("/definitely/not/here.csv").map(|s| s.id),
            Some("chrome")
        );
        assert_eq!(source_for_file("/definitely/not/here"), None);
    }
}
