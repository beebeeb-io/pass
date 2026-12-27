use beebeeb_pass::model::ItemType;
use beebeeb_pass_import::*;
use std::io::Write;

const NOW: i64 = 1_700_000_000_000;

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Packs the fixture the way the old export (container v1, before 2026-12) did: AES-256 zip entries. Files
/// people saved then must keep importing.
fn pack(password: &str, json: &[u8]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut buf);
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .with_aes_encryption(zip::AesMode::Aes256, password);
    z.start_file("beebeeb-pass.json", o).unwrap();
    z.write_all(json).unwrap();
    z.start_file("attachments/00000000-0000-4000-8000-0000000000a2/0", o)
        .unwrap();
    z.write_all(b"pdf").unwrap();
    z.finish().unwrap();
    buf.into_inner()
}

#[test]
fn own_export_round_trip() {
    let file = pack("fixture-pass", &fx("beebeeb-pass.json"));
    let r = import(Format::Beebeeb, &file, NOW, Some("fixture-pass")).unwrap();
    let p = &r.preview;
    // login, document (trashed), card and the unknown type are imported (core keeps a type this build does
    // not know, with its wire name in `extra`, so nothing is lost); one attachment is listed as a part.
    assert_eq!((p.login, p.card), (1, 1));
    assert_eq!(p.type_counts["document"], 1);
    assert_eq!(r.items.len(), 4);
    assert_eq!(p.skipped.len(), 1);
    assert!(p.skipped.iter().any(|s| s.label == "Contract"
        && s.kept
        && s.reason == "1 file was not imported. Add it to the item again."));
    // Its bytes come along, one entry per item.
    assert_eq!(r.item_files.len(), r.items.len());
    assert_eq!(r.item_files[1].len(), 1);
    assert_eq!(r.item_files[1][0].name, "c.pdf");
    assert_eq!(r.item_files[1][0].mime, "application/pdf");
    assert_eq!(r.item_files[1][0].bytes.as_slice(), b"pdf");
    let u = &r.items[3];
    assert_eq!(u.title, "From the future");
    assert_eq!(u.item_type, ItemType::Unknown);

    let l = &r.items[0];
    assert_eq!(l.item_type, ItemType::Login);
    assert_eq!(l.tags, ["bank", "Personal"]);
    assert!(l.favorite);
    assert_eq!(
        (l.created, l.updated),
        (1_700_000_000_000, 1_700_000_100_000)
    );
    assert_eq!(l.passkeys.len(), 1);
    assert_eq!(l.fields[1].value, "pw-fixture");
    assert_eq!(
        l.extra.get("custom_future").and_then(|v| v.as_str()),
        Some("kept")
    );
    let d = &r.items[1];
    assert_eq!(d.trashed, Some(1_700_000_200_000));
    assert_eq!(d.sections[0].fields[0].value, "R-1");
    assert!(d.attachments.is_empty());
    assert_eq!(r.items[2].tags, ["Work"]);
    assert_eq!(r.items[2].expires.as_deref(), Some("2030-05"));
}

/// The files of an item come along with their bytes; one that is not in the file stays out, and the line counts it.
#[test]
fn files_come_along() {
    use beebeeb_pass::export::{ArchiveWriter, document};
    use beebeeb_pass::model::{Attachment, Item};
    use uuid::Uuid;

    let file = |name: &str, mime: &str| Attachment {
        id: Uuid::new_v4().to_string(),
        name: name.into(),
        mime: mime.into(),
        size: 3,
        chunks: 1,
        key: "b2Jz".into(),
    };
    let ids = [Uuid::new_v4(), Uuid::new_v4()];
    let mut with = Item::new(ItemType::Login, "With files", NOW);
    with.attachments = vec![
        file("a.pdf", "application/pdf"),
        file("b.txt", "text/plain"),
    ];
    let items = [
        (ids[0], Item::new(ItemType::Note, "Without", NOW)),
        (ids[1], with),
    ];
    let json = document(&[(Uuid::new_v4(), "Personal", "key", &items)]).unwrap();
    let open = |files: &[(usize, &[u8])]| {
        let mut w = ArchiveWriter::new("pw", &json).unwrap();
        for (n, bytes) in files {
            w.attachment(&ids[1], *n, bytes).unwrap();
        }
        import(Format::Beebeeb, &w.finish().unwrap(), NOW, Some("pw")).unwrap()
    };

    let r = open(&[(0, b"one"), (1, b"two")]);
    assert_eq!(r.items.len(), 2);
    assert!(r.items[1].attachments.is_empty());
    assert!(r.item_files[0].is_empty());
    let got: Vec<_> = r.item_files[1]
        .iter()
        .map(|f| (f.name.as_str(), f.mime.as_str(), f.bytes.as_slice()))
        .collect();
    assert_eq!(
        got,
        [
            ("a.pdf", "application/pdf", b"one".as_slice()),
            ("b.txt", "text/plain", b"two".as_slice()),
        ]
    );
    assert_eq!(r.preview.skipped.len(), 1);
    let line = &r.preview.skipped[0];
    assert!(line.kept);
    assert_eq!(line.label, "With files");
    let why = "2 files were not imported. Add them to the item again.";
    assert_eq!(line.reason, why);

    // The first file was not in the export: the second keeps its own name and bytes.
    let r = open(&[(1, b"two")]);
    assert_eq!(r.item_files[1].len(), 1);
    assert_eq!(r.item_files[1][0].name, "b.txt");
    assert_eq!(r.item_files[1][0].bytes.as_slice(), b"two");
    assert_eq!(r.preview.skipped[0].reason, why);
}

/// An old (v1 zip) export is still recognised by its content and imports with its password.
#[test]
fn old_zip_export_still_imports() {
    let file = pack("fixture-pass", &fx("beebeeb-pass.json"));
    assert_eq!(
        guess("beebeeb-pass-export.zip", &file[..file.len().min(4096)]),
        Some(Format::Beebeeb)
    );
    let r = import(Format::Beebeeb, &file, NOW, Some("fixture-pass")).unwrap();
    assert_eq!(r.items.len(), 4);
    assert!(import(Format::Beebeeb, &file, NOW, Some("fixture-pas")).is_err());
}

/// The v2 file (Argon2id + AES-256-GCM): wrong password and any flipped byte are refused with a clear
/// message, and the file is not a zip.
#[test]
fn new_export_refuses_wrong_password_and_tampering() {
    use beebeeb_pass::export::ArchiveWriter;
    const PW: &str = "tulip-gravel-ocean-fabric-hazard";
    let mut w = ArchiveWriter::new(PW, &fx("beebeeb-pass.json")).unwrap();
    w.attachment(
        &"00000000-0000-4000-8000-0000000000a2".parse().unwrap(),
        0,
        b"pdf",
    )
    .unwrap();
    let file = w.finish().unwrap();
    assert!(file.starts_with(b"BEEBPASS"));
    assert!(zip::ZipArchive::new(std::io::Cursor::new(&file[..])).is_err());
    // Recognised by content even under a neutral name.
    assert_eq!(guess("backup.bin", &file[..64]), Some(Format::Beebeeb));

    let r = import(Format::Beebeeb, &file, NOW, Some(PW)).unwrap();
    assert_eq!(r.items.len(), 4);
    assert_eq!(r.items[0].fields[1].value, "pw-fixture");

    assert!(matches!(
        import(Format::Beebeeb, &file, NOW, Some("wrong")),
        Err(ImportError::WrongPassword)
    ));
    let mut bad = file.clone();
    let mid = bad.len() / 2;
    bad[mid] ^= 0x80;
    assert!(matches!(
        import(Format::Beebeeb, &bad, NOW, Some(PW)),
        Err(ImportError::WrongPassword)
    ));
    let mut newer = file.clone();
    newer[8] = 3;
    assert!(matches!(
        import(Format::Beebeeb, &newer, NOW, Some(PW)),
        Err(ImportError::Format(_, m)) if m.contains("newer")
    ));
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

/// The file the export really writes (`beebeeb_pass::export`), opened by the importer with the same
/// password: every item comes back. This is the e2e case "encrypted export re-imports with the same item
/// count (66)", password and count included.
#[test]
fn real_export_re_imports_with_the_same_item_count() {
    use beebeeb_pass::export::{ArchiveWriter, document};
    use beebeeb_pass::model::Item;
    use uuid::Uuid;

    const PW: &str = "export file password 99!";
    let root: serde_json::Value = serde_json::from_slice(&fx("beebeeb-pass.json")).unwrap();
    let login: Item =
        serde_json::from_value(root["vaults"][0]["items"][0]["item"].clone()).unwrap();
    let items = |n: usize, tag: &str| -> Vec<(Uuid, Item)> {
        (0..n)
            .map(|i| {
                (
                    Uuid::new_v4(),
                    Item {
                        title: format!("{tag} {i}"),
                        ..login.clone()
                    },
                )
            })
            .collect()
    };
    let (a, b) = (items(60, "Personal item"), items(6, "Work item"));
    let json = document(&[
        (Uuid::new_v4(), "Personal", "key", a.as_slice()),
        (Uuid::new_v4(), "Work", "briefcase", b.as_slice()),
    ])
    .unwrap();
    let mut w = ArchiveWriter::new(PW, &json).unwrap();
    w.attachment(&a[0].0, 0, b"attachment bytes").unwrap();
    let file = w.finish().unwrap();

    assert_eq!(
        guess("beebeeb-pass-export.zip", &file[..file.len().min(4096)]),
        Some(Format::Beebeeb)
    );
    let r = import(Format::Beebeeb, &file, NOW, Some(PW)).unwrap();
    assert_eq!(r.items.len(), 66);
    assert_eq!(r.preview.total(), 66);
    assert_eq!(r.items[0].title, "Personal item 0");
    assert_eq!(r.items[0].fields[1].value, "pw-fixture");
    assert_eq!(r.items[65].title, "Work item 5");

    // Without the password (what the wasm binding passed before the fix), or with another one, it fails.
    assert!(import(Format::Beebeeb, &file, NOW, None).is_err());
    assert!(import(Format::Beebeeb, &file, NOW, Some("export file password 99")).is_err());
    // A non-ASCII password round-trips too (bytes as typed on both sides).
    let file = ArchiveWriter::new("wächtwoord 🐝", &json)
        .unwrap()
        .finish()
        .unwrap();
    assert_eq!(
        import(Format::Beebeeb, &file, NOW, Some("wächtwoord 🐝"))
            .unwrap()
            .items
            .len(),
        66
    );
}

/// One item of EVERY type (fields, section, urls, TOTP, notes) through the real export and back:
/// identical items, and the preview total equals the item count (L2-08, L2-09).
#[test]
fn every_item_type_round_trips() {
    use beebeeb_pass::export::{ArchiveWriter, document};
    use beebeeb_pass::model::{Field, FieldKind, Item, Section};
    use uuid::Uuid;

    let mut items: Vec<(Uuid, Item)> = Vec::new();
    for t in ItemType::ALL {
        let mut it = Item::new(t, format!("{} item", t.name()), NOW);
        it.fields.push(Field {
            id: "f1".into(),
            name: "Secret".into(),
            kind: FieldKind::Hidden,
            value: format!("s-{}", t.name()),
            requestable: false,
        });
        it.sections.push(Section {
            id: "s1".into(),
            name: "More".into(),
            fields: vec![Field {
                id: "f2".into(),
                name: "Extra".into(),
                kind: FieldKind::Text,
                value: "x".into(),
                requestable: false,
            }],
        });
        it.urls.push("https://example.test/a".into());
        it.totp = Some("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into());
        it.notes = format!("note for {}", t.name());
        it.tags.push("Personal".into());
        items.push((Uuid::new_v4(), it));
    }
    let json = document(&[(Uuid::new_v4(), "Personal", "key", items.as_slice())]).unwrap();
    let file = ArchiveWriter::new("pw", &json).unwrap().finish().unwrap();
    let r = import(Format::Beebeeb, &file, NOW, Some("pw")).unwrap();
    assert_eq!(r.items.len(), ItemType::ALL.len());
    assert_eq!(r.preview.total(), ItemType::ALL.len());
    assert!(r.preview.skipped.is_empty());
    for ((_, want), got) in items.iter().zip(&r.items) {
        // The import's own bookkeeping (what wrote the item) is the only difference.
        let mut got = got.clone();
        assert!(
            got.extra
                .remove(beebeeb_pass_import::IMPORTED_FROM)
                .is_some()
        );
        got.extra.remove(beebeeb_pass_import::SOURCE_TAGS);
        assert_eq!(want, &got, "{}", want.title);
    }
    assert_eq!(r.preview.counts()["wifi"], 1);
}
