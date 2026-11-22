use beebeeb_pass::model::{FieldKind, ItemType};
use beebeeb_pass_import::*;
use std::io::Write;

const NOW: i64 = 1_700_000_000_000;

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn check_json(r: &Import) {
    let p = &r.preview;
    // 2 logins, 1 note + 1 alias-note, 1 card, 1 identity, 1 custom; the hologram is skipped.
    assert_eq!((p.login, p.note, p.card, p.identity), (2, 2, 1, 1));
    assert_eq!(p.type_counts["custom"], 1);
    assert_eq!(r.items.len(), 7);
    let reasons: Vec<_> = p
        .skipped
        .iter()
        .map(|s| (s.label.as_str(), s.reason.as_str()))
        .collect();
    assert_eq!(p.skipped.len(), 2, "{reasons:?}");
    assert!(
        p.skipped
            .iter()
            .any(|s| s.label == "Future thing" && s.reason.contains("hologram"))
    );
    assert!(
        p.skipped
            .iter()
            .any(|s| s.label == "Shop alias" && s.reason.contains("alias"))
    );

    let l = r.items.iter().find(|i| i.title == "Example login").unwrap();
    assert_eq!(l.tags, ["Personal"]);
    assert!(l.pinned);
    assert_eq!(l.created, 1_700_000_000_000);
    assert_eq!(l.updated, 1_700_000_100_000);
    assert_eq!(l.urls.len(), 2);
    assert_eq!(l.totp.as_deref(), Some("otpauth://totp/x?secret=ABC"));
    assert_eq!(l.passkeys.len(), 1);
    assert_eq!(l.passkeys[0].rp_id, "example.test");
    let get = |n: &str| {
        l.fields
            .iter()
            .find(|f| f.name == n)
            .map(|f| (f.value.as_str(), f.kind))
    };
    assert_eq!(get("Username"), Some(("meuser", FieldKind::Text)));
    assert_eq!(get("Email"), Some(("me@example.test", FieldKind::Email)));
    assert_eq!(get("Password"), Some(("pw-fixture", FieldKind::Hidden)));
    assert_eq!(get("Recovery"), Some(("rc-1", FieldKind::Hidden)));

    let a = r.items.iter().find(|i| i.title == "Alias login").unwrap();
    assert!(a.notes.contains("x.alias@proton.test"));
    let n = r.items.iter().find(|i| i.title == "Plain note").unwrap();
    assert!(n.trashed.is_some());
    assert_eq!(n.notes, "secret text");
    let al = r.items.iter().find(|i| i.title == "Shop alias").unwrap();
    assert_eq!(al.item_type, ItemType::Note);
    assert!(al.notes.contains("shop.alias@proton.test") && al.notes.contains("for shopping"));
    let c = r.items.iter().find(|i| i.title == "Company card").unwrap();
    assert_eq!(c.tags, ["Work"]);
    assert_eq!(c.expires.as_deref(), Some("2030-05"));
    let id = r.items.iter().find(|i| i.title == "Me").unwrap();
    assert_eq!(id.sections[0].fields[0].value, "B-7");
    assert!(
        id.fields
            .iter()
            .any(|f| f.name == "Address" && f.value == "Main St 1, Amsterdam, NL")
    );
    let cu = r.items.iter().find(|i| i.title == "Wifi office").unwrap();
    assert_eq!(cu.item_type, ItemType::Custom);
    assert_eq!(cu.sections[0].fields[1].kind, FieldKind::Hidden);
}

#[test]
fn proton_json_counts() {
    let r = import(Format::ProtonJson, &fx("proton.json"), NOW, None).unwrap();
    check_json(&r);
    // The preview total is every item that will be created, whatever its type.
    assert_eq!(r.preview.total(), r.items.len());
}

#[test]
fn proton_json_in_zip() {
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut buf);
    z.start_file(
        "Proton Pass/Data.json",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    z.write_all(&fx("proton.json")).unwrap();
    z.finish().unwrap();
    let r = import(Format::ProtonJson, &buf.into_inner(), NOW, None).unwrap();
    check_json(&r);
}

#[test]
fn proton_json_encrypted_and_garbage() {
    let enc = br#"{"version":"1","encrypted":true,"encrypted_data":"x"}"#;
    assert!(matches!(
        import(Format::ProtonJson, enc, NOW, None),
        Err(ImportError::Encrypted)
    ));
    assert!(import(Format::ProtonJson, b"nope", NOW, None).is_err());
}

#[test]
fn proton_csv_counts() {
    let r = import(Format::ProtonCsv, &fx("proton.csv"), NOW, None).unwrap();
    let p = &r.preview;
    assert_eq!((p.login, p.note, p.card), (2, 2, 0));
    assert_eq!(p.skipped.len(), 2);
    assert!(
        p.skipped
            .iter()
            .any(|s| s.label == "Company card" && s.reason.contains("creditcard"))
    );
    assert!(p.skipped.iter().any(|s| s.label == "Shop alias"));
    let l = &r.items[0];
    assert_eq!(l.tags, ["Personal"]);
    assert_eq!(l.created, 1_700_000_000_000);
    assert_eq!(l.urls, ["https://example.test"]);
    assert!(l.totp.is_some());
    let m = &r.items[1];
    assert_eq!(m.fields[0].value, "only@example.test");
    assert!(r.items[3].notes.contains("shop.alias@proton.test"));
}
