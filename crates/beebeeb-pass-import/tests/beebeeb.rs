use beebeeb_pass::model::ItemType;
use beebeeb_pass_import::*;
use std::io::Write;

const NOW: i64 = 1_700_000_000_000;

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Packs the fixture the way `beebeeb_pass::export::export_encrypted` does (AES-256 zip entries).
fn pack(password: &str, json: &[u8]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut buf);
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .with_aes_encryption(zip::AesMode::Aes256, password);
    z.start_file("beebeeb-pass.json", o).unwrap();
    z.write_all(json).unwrap();
    z.start_file("attachments/00000000-0000-4000-8000-0000000000a2/0", o).unwrap();
    z.write_all(b"pdf").unwrap();
    z.finish().unwrap();
    buf.into_inner()
}

#[test]
fn own_export_round_trip() {
    let file = pack("fixture-pass", &fx("beebeeb-pass.json"));
    let r = import(Format::Beebeeb, &file, NOW, Some("fixture-pass")).unwrap();
    let p = &r.preview;
    // login, document (trashed), card imported; the unknown type is skipped; one attachment listed.
    assert_eq!((p.login, p.card), (1, 1));
    assert_eq!(p.type_counts["document"], 1);
    assert_eq!(r.items.len(), 3);
    assert_eq!(p.skipped.len(), 2);
    assert!(p.skipped.iter().any(|s| s.label == "Contract" && s.reason.contains("attachment")));
    assert!(p.skipped.iter().any(|s| s.label == "From the future"));

    let l = &r.items[0];
    assert_eq!(l.item_type, ItemType::Login);
    assert_eq!(l.tags, ["bank", "Personal"]);
    assert!(l.favorite);
    assert_eq!((l.created, l.updated), (1_700_000_000_000, 1_700_000_100_000));
    assert_eq!(l.passkeys.len(), 1);
    assert_eq!(l.fields[1].value, "pw-fixture");
    assert_eq!(l.extra.get("custom_future").and_then(|v| v.as_str()), Some("kept"));
    let d = &r.items[1];
    assert_eq!(d.trashed, Some(1_700_000_200_000));
    assert_eq!(d.sections[0].fields[0].value, "R-1");
    assert!(d.attachments.is_empty());
    assert_eq!(r.items[2].tags, ["Work"]);
    assert_eq!(r.items[2].expires.as_deref(), Some("2030-05"));
}

#[test]
fn own_export_password_errors() {
    let file = pack("fixture-pass", &fx("beebeeb-pass.json"));
    assert!(import(Format::Beebeeb, &file, NOW, None).is_err());
    assert!(import(Format::Beebeeb, &file, NOW, Some("wrong")).is_err());
    assert!(import(Format::Beebeeb, b"not a zip", NOW, Some("x")).is_err());
    let other = pack("p", br#"{"format":"other","version":1,"vaults":[]}"#);
    assert!(import(Format::Beebeeb, &other, NOW, Some("p")).is_err());
}
