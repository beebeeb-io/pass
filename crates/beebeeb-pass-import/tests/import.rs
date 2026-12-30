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
    assert_eq!(
        r.preview.skipped[0].reason,
        "unsupported type software license"
    );
    let gh = &r.items[0];
    assert!(gh.totp.as_deref().unwrap().starts_with("otpauth://"));
    assert!(
        gh.fields
            .iter()
            .any(|f| f.name == "Recovery" && f.value == "rc-1")
    );
}

#[test]
fn bitwarden() {
    let r = import_bitwarden_json(&fx("bitwarden.json"), NOW).unwrap();
    assert_eq!(r.preview.counts()["login"], 1);
    assert_eq!(
        (r.preview.note, r.preview.card, r.preview.identity),
        (1, 1, 1)
    );
    assert_eq!(r.preview.skipped.len(), 1);
    let m = &r.items[0];
    assert_eq!(m.urls.len(), 1);
    assert_eq!(m.created, 1_714_566_600_000);
    assert!(m.totp.is_some());
    assert_eq!(r.items[0].item_type, ItemType::Login);
    assert!(matches!(
        import_bitwarden_json(&fx("bitwarden-encrypted.json"), NOW),
        Err(ImportError::Encrypted)
    ));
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
    z.start_file("export.data", zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(&data).unwrap();
    z.finish().unwrap();
    let r2 = import_1pux(buf.get_ref(), NOW).unwrap();
    assert_eq!(r2.preview.total(), 3);
    assert!(import_1pux(b"not a zip", NOW).is_err());
}

#[test]
fn registry_ids_unique_and_round_trip() {
    for f in Format::ALL {
        assert_eq!(Format::from_id(f.id()), Some(f));
        assert!(!f.extensions().is_empty() && !f.label().is_empty());
    }
    assert_eq!(Format::ALL.len(), 20);
}

#[test]
fn registry_import_matches_direct() {
    // The same, with the reason in plain words.
    let a = import(Format::ChromeCsv, &fx("chrome.csv"), NOW, None).unwrap();
    let mut direct = import_chrome_csv(&fx("chrome.csv"), NOW).unwrap().preview;
    assert_eq!(direct.skipped[0].reason, "empty entry");
    direct.skipped[0].reason = "Nothing in it to import".into();
    assert_eq!(a.preview, direct);
    assert!(matches!(
        import(Format::Kdbx, b"x", NOW, Some("pw")),
        Err(ImportError::Format("kdbx", _))
    ));
}

#[test]
fn guess_fixtures() {
    for (name, want) in [
        ("1password.csv", Format::OnePasswordCsv),
        ("bitwarden.json", Format::BitwardenJson),
        ("bitwarden-encrypted.json", Format::BitwardenJson),
        ("chrome.csv", Format::ChromeCsv),
        ("export.data", Format::OnePux),
    ] {
        assert_eq!(guess(name, &fx(name)), Some(want), "{name}");
    }
    assert_eq!(guess("My Vault.1pux", b"PK\x03\x04"), Some(Format::OnePux));
    assert_eq!(guess("x.kdbx", b"\x03\xd9"), Some(Format::Kdbx));
    assert_eq!(
        guess(
            "Safari Passwords.csv",
            b"Title,URL,Username,Password,Notes,OTPAuth\n"
        ),
        Some(Format::SafariCsv)
    );
    assert_eq!(
        guess(
            "a.csv",
            b"url,username,password,httpRealm,formActionOrigin\n"
        ),
        Some(Format::FirefoxCsv)
    );
    assert_eq!(
        guess(
            "lp.csv",
            b"url,username,password,totp,extra,name,grouping,fav\n"
        ),
        Some(Format::LastpassCsv)
    );
    assert_eq!(guess("random.bin", b"\x00\x01"), None);
}

#[test]
fn firefox() {
    let r = import(Format::FirefoxCsv, &fx("firefox.csv"), NOW, None).unwrap();
    assert_eq!(r.preview.login, 2);
    assert_eq!(r.preview.skipped.len(), 1);
    assert_eq!(r.items[0].title, "www.example.org");
    assert_eq!(r.items[0].created, 1_700_000_000_000);
    assert_eq!(r.items[0].updated, 1_700_000_200_000);
    assert!(
        r.items[1]
            .fields
            .iter()
            .any(|f| f.name == "HTTP realm" && f.value == "Private Area")
    );
}

#[test]
fn safari_otp_lands_in_totp() {
    let r = import(Format::SafariCsv, &fx("safari.csv"), NOW, None).unwrap();
    assert_eq!(r.preview.login, 2);
    assert_eq!(r.preview.skipped.len(), 1);
    assert!(
        r.items[0]
            .totp
            .as_deref()
            .unwrap()
            .starts_with("otpauth://totp/")
    );
    assert_eq!(r.items[0].notes, "two\nlines");
    assert!(r.items[1].totp.is_none());
}

#[test]
fn chrome_family_without_note() {
    let r = import_chrome_csv(&fx("edge.csv"), NOW).unwrap();
    assert_eq!(r.preview.login, 1);
    assert_eq!(r.items[0].urls, vec!["https://example.com"]);
}

#[test]
fn bitwarden_csv() {
    let r = import(Format::BitwardenCsv, &fx("bitwarden.csv"), NOW, None).unwrap();
    assert_eq!((r.preview.login, r.preview.note), (1, 1));
    assert_eq!(r.preview.skipped.len(), 1);
    let l = &r.items[0];
    assert_eq!(l.tags, vec!["Work/Infra"]);
    assert!(l.favorite);
    assert_eq!(l.urls.len(), 2);
    assert!(l.totp.is_some());
    assert!(
        l.fields
            .iter()
            .any(|f| f.name == "PIN" && f.value == "0000")
    );
    assert!(!r.items[1].favorite);
}
