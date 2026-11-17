const NOW: i64 = 1_700_000_000_000;
use beebeeb_pass::model::{FieldKind, ItemType};
use beebeeb_pass_import::*;
use std::io::Write;

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn chrome() {
    let r = import_chrome_csv(&fx("chrome.csv"), NOW).unwrap();
    assert_eq!(r.preview.login, 2);
    assert_eq!(r.preview.skipped.len(), 1);
    assert_eq!(r.items[0].notes, "first line\nsecond line");
    assert_eq!(r.items[1].title, "https://nameless.test");
    assert_eq!(r.items[0].fields[1].kind, FieldKind::Hidden);
}

#[test]
fn onepassword_csv() {
    let r = import_1password_csv(&fx("1password.csv"), NOW).unwrap();
    assert_eq!((r.preview.login, r.preview.note, r.preview.card), (1, 1, 1));
    assert_eq!(r.preview.skipped[0].reason, "unsupported type software license");
    let gh = &r.items[0];
    assert!(gh.totp.as_deref().unwrap().starts_with("otpauth://"));
    assert!(gh.fields.iter().any(|f| f.name == "Recovery" && f.value == "rc-1"));
}

#[test]
fn bitwarden() {
    let r = import_bitwarden_json(&fx("bitwarden.json"), NOW).unwrap();
    assert_eq!(r.preview.counts()["login"], 1);
    assert_eq!((r.preview.note, r.preview.card, r.preview.identity), (1, 1, 1));
    assert_eq!(r.preview.skipped.len(), 1);
    let m = &r.items[0];
    assert_eq!(m.urls.len(), 1);
    assert_eq!(m.created, 1_714_566_600_000);
    assert!(m.totp.is_some());
    assert_eq!(r.items[0].item_type, ItemType::Login);
    assert!(matches!(import_bitwarden_json(&fx("bitwarden-encrypted.json"), NOW), Err(ImportError::Encrypted)));
}

#[test]
fn onepux() {
    let data = fx("export.data");
    let r = import_1pux_data(&data, NOW).unwrap();
    assert_eq!((r.preview.login, r.preview.note, r.preview.card), (1, 1, 1));
    assert_eq!(r.preview.skipped.len(), 2);
    let b = &r.items[0];
    assert_eq!(b.urls.len(), 2);
    assert_eq!(b.created, 1_700_000_000_000);
    assert_eq!(b.totp.as_deref(), Some("otpauth://totp/b?secret=ABC"));
    assert!(b.fields.iter().any(|f| f.kind == FieldKind::Email));
    assert!(!b.fields.iter().any(|f| f.name == "empty"));

    let mut buf = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut buf);
    z.start_file("export.data", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(&data).unwrap();
    z.finish().unwrap();
    let r2 = import_1pux(buf.get_ref(), NOW).unwrap();
    assert_eq!(r2.preview.total(), 3);
    assert!(import_1pux(b"not a zip", NOW).is_err());
}
