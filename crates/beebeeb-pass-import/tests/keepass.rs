use beebeeb_pass::model::{FieldKind, Item, ItemType};
use beebeeb_pass_import::{Format, ImportError, guess, import};

const NOW: i64 = 1_700_000_000_000;
const MASTER: &str = "fixture-master-pw";

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn field<'a>(i: &'a Item, name: &str) -> Option<&'a str> {
    i.fields
        .iter()
        .find(|f| f.name == name)
        .map(|f| f.value.as_str())
}

fn by_title<'a>(items: &'a [Item], t: &str) -> &'a Item {
    items
        .iter()
        .find(|i| i.title == t)
        .unwrap_or_else(|| panic!("no item {t}"))
}

/// The xml and the kdbx fixture hold the same data.
fn check_shared(items: &[Item]) {
    let root = by_title(items, "Root login");
    assert_eq!(root.item_type, ItemType::Login);
    assert_eq!(field(root, "Username"), Some("alice@example.test"));
    assert_eq!(field(root, "Password"), Some("fixture-pass-1 & <more>"));
    assert_eq!(
        root.fields
            .iter()
            .find(|f| f.name == "Password")
            .unwrap()
            .kind,
        FieldKind::Hidden
    );
    assert_eq!(root.urls, ["https://example.test/login"]);
    assert_eq!(root.notes, "line one\nline two");
    assert!(
        root.totp
            .as_deref()
            .unwrap()
            .starts_with("otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP")
    );
    assert_eq!(field(root, "Recovery code"), Some("1111-2222"));
    assert!(root.favorite);
    assert_eq!(root.tags, ["work"]);
    assert!(root.trashed.is_none());
    let mail = by_title(items, "Mail");
    assert_eq!(mail.tags, ["Email"]);
    let note = by_title(items, "Wi-Fi note");
    assert_eq!(note.item_type, ItemType::Note);
    assert_eq!(note.tags, ["Email/Old"]);
    assert_eq!(note.notes, "router is in the hall");
    let del = by_title(items, "Deleted");
    assert_eq!(del.trashed, Some(NOW));
}

#[test]
fn xml_fixture() {
    let r = import(Format::KeepassXml, &fx("keepass.xml"), NOW, None).unwrap();
    check_shared(&r.items);
    assert_eq!(r.items.len(), 4); // history entry not imported, empty entry skipped
    assert_eq!(r.items.iter().filter(|i| i.title == "Old title").count(), 0);
    let root = by_title(&r.items, "Root login");
    assert_eq!(root.created, 1_709_283_600_000);
    assert_eq!(root.updated, 1_714_566_600_000);
    let mail = by_title(&r.items, "Mail");
    assert_eq!(
        mail.totp.as_deref(),
        Some("otpauth://totp/?secret=JBSWY3DPEHPK3PXP&period=30&digits=6&algorithm=SHA-1")
    );
    let reasons: Vec<_> = r
        .preview
        .skipped
        .iter()
        .map(|s| (s.label.as_str(), s.reason.as_str()))
        .collect();
    assert!(
        reasons.contains(&(
            "Root login",
            "The file \"scan.pdf\" did not come in. Add it again"
        )),
        "{reasons:?}"
    );
    assert!(
        reasons.contains(&("(untitled)", "Nothing in it to import")),
        "{reasons:?}"
    );
    assert_eq!(r.preview.login, 3);
    assert_eq!(r.preview.note, 1);
}

#[test]
fn xml_garbage_is_an_error() {
    assert!(import(Format::KeepassXml, b"<html><body/></html>", NOW, None).is_err());
    assert!(import(Format::KeepassXml, b"not xml <<", NOW, None).is_err());
}

#[test]
fn kdbx_fixture_opens_with_its_password() {
    let r = import(Format::Kdbx, &fx("keepass.kdbx"), NOW, Some(MASTER)).unwrap();
    check_shared(&r.items);
    assert_eq!(r.items.len(), 4);
    assert!(r.preview.skipped.is_empty());
}

#[test]
fn kdbx_fixture_fails_with_another_password() {
    let e = import(
        Format::Kdbx,
        &fx("keepass.kdbx"),
        NOW,
        Some("not-the-password"),
    )
    .unwrap_err();
    assert!(matches!(e, ImportError::WrongPassword), "{e}");
    assert!(import(Format::Kdbx, &fx("keepass.kdbx"), NOW, None).is_err());
    assert!(import(Format::Kdbx, &fx("keepass.kdbx"), NOW, Some("")).is_err());
    assert!(import(Format::Kdbx, b"garbage", NOW, Some(MASTER)).is_err());
}

#[test]
fn csv_keepass2() {
    let r = import(Format::KeepassCsv, &fx("keepass.csv"), NOW, None).unwrap();
    assert_eq!(r.items.len(), 2);
    let bank = by_title(&r.items, "Bank");
    assert_eq!(field(bank, "Username"), Some("carol"));
    assert_eq!(bank.notes, "first line\nsecond line");
    assert_eq!(bank.urls, ["https://bank.example.test"]);
    assert_eq!(r.preview.skipped.len(), 1);
    assert_eq!(r.preview.skipped[0].label, "row 2");
    assert_eq!(r.preview.skipped[0].reason, "Nothing in it to import");
}

#[test]
fn csv_keepassxc() {
    let r = import(Format::KeepassCsv, &fx("keepassxc.csv"), NOW, None).unwrap();
    assert_eq!(r.items.len(), 2);
    let mail = by_title(&r.items, "Mail");
    assert_eq!(mail.tags, ["Root/Email"]);
    assert!(mail.totp.as_deref().unwrap().contains("JBSWY3DPEHPK3PXP"));
    assert_eq!(mail.updated, 1_714_566_600_000);
    assert_eq!(by_title(&r.items, "").tags, ["Root"]);
    assert!(import(Format::KeepassCsv, b"a,b\n1,2\n", NOW, None).is_err());
}

#[test]
fn guess_keepass() {
    assert_eq!(
        guess("keepass.xml", &fx("keepass.xml")),
        Some(Format::KeepassXml)
    );
    assert_eq!(
        guess("keepass.csv", &fx("keepass.csv")),
        Some(Format::KeepassCsv)
    );
    assert_eq!(
        guess("keepass.kdbx", &fx("keepass.kdbx")),
        Some(Format::Kdbx)
    );
}
