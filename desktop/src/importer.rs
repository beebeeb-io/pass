//! Import screen logic: read an export from disk, parse it with `beebeeb-pass-import`, hold the preview.

pub use beebeeb_pass_import::{Format, Import};
use beebeeb_pass_import::{ImportError, guess};
use std::collections::HashMap;

/// Every source the crate reads, in the crate's order, minus cxf (the desktop has no cxf entry yet).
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

/// The Windows file dialog (open or save), asked of PowerShell's .NET forms so no dependency is added. `None`
/// when cancelled, or on a system without it (the path field still works).
pub fn pick_file(save: bool, name: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let kind = if save {
            "SaveFileDialog"
        } else {
            "OpenFileDialog"
        };
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.{kind}; \
             $d.FileName = '{}'; if ($d.ShowDialog() -eq 'OK') {{ [Console]::Out.Write($d.FileName) }}",
            name.replace('\'', "")
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .creation_flags(0x0800_0000)
            .output()
            .ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!path.is_empty()).then_some(path)
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
        use objc2_foundation::NSString;
        let mtm = MainThreadMarker::new()?;
        let url = if save {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setNameFieldStringValue(&NSString::from_str(name));
            panel.setCanCreateDirectories(true);
            (panel.runModal() == NSModalResponseOK)
                .then(|| panel.URL())
                .flatten()
        } else {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(false);
            panel.setAllowsMultipleSelection(false);
            (panel.runModal() == NSModalResponseOK)
                .then(|| panel.URL())
                .flatten()
        }?;
        url.path().map(|p| p.to_string())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (save, name);
        None
    }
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
    fn every_source_is_listed_once() {
        for (i, f) in FORMATS.iter().enumerate() {
            assert!(!FORMATS[..i].contains(f));
        }
        assert_eq!(detect("/definitely/not/here.json"), None);
    }
}
