use beebeeb_pass::model::{FieldKind, ItemType};
use beebeeb_pass_import::*;
use std::io::Write;

const NOW: i64 = 1_700_000_000_000;

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn run(f: Format, n: &str) -> Import {
    import(f, &fx(n), NOW, None).unwrap()
}

fn dashlane_zip() -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for n in [
        "credentials",
        "securenotes",
        "payments",
        "personalInfo",
        "ids",
    ] {
        z.start_file(format!("{n}.csv"), o).unwrap();
        z.write_all(&fx(&format!("dashlane/{n}.csv"))).unwrap();
    }
    z.start_file("readme.txt", o).unwrap();
    z.write_all(b"hi").unwrap();
    z.finish().unwrap().into_inner()
}

fn field<'a>(i: &'a beebeeb_pass::model::Item, n: &str) -> Option<&'a str> {
    i.fields
        .iter()
        .find(|f| f.name == n)
        .map(|f| f.value.as_str())
}

#[test]
fn dashlane_zip_counts_totp_custom() {
    let r = import(Format::DashlaneCsv, &dashlane_zip(), NOW, None).unwrap();
    assert_eq!(r.preview.login, 2);
    assert_eq!(r.preview.note, 2);
    assert_eq!(r.preview.card, 1);
    assert_eq!(r.preview.identity, 1);
    assert_eq!(r.preview.type_counts["passport"], 1);
    // empty credential row, bank row, readme.txt
    assert_eq!(r.preview.skipped.len(), 3);
    let shop = r.items.iter().find(|i| i.title == "Example Shop").unwrap();
    assert_eq!(shop.totp.as_deref(), Some("JBSWY3DPEHPK3PXP"));
    assert_eq!(field(shop, "Username 2"), Some("alice.alt"));
    assert_eq!(shop.tags, vec!["Shopping"]);
    assert_eq!(shop.notes, "line one\nline two");
    assert_eq!(
        shop.fields
            .iter()
            .find(|f| f.name == "Password")
            .unwrap()
            .kind,
        FieldKind::Hidden
    );
}

#[test]
fn dashlane_single_csv() {
    let r = import(
        Format::DashlaneCsv,
        &fx("dashlane/credentials.csv"),
        NOW,
        None,
    )
    .unwrap();
    assert_eq!((r.preview.login, r.preview.skipped.len()), (2, 1));
    assert!(import(Format::DashlaneCsv, b"a,b\n1,2\n", NOW, None).is_err());
}

#[test]
fn dashlane_json() {
    let r = run(Format::DashlaneJson, "dashlane.json");
    assert_eq!(
        (
            r.preview.login,
            r.preview.note,
            r.preview.card,
            r.preview.identity
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(r.preview.type_counts["passport"], 1);
    assert_eq!(r.preview.skipped.len(), 2); // empty login, SETTINGS section
    let shop = r.items.iter().find(|i| i.title == "Example Shop").unwrap();
    assert!(shop.totp.is_some());
    assert_eq!(field(shop, "Customer number"), Some("C-42"));
    assert_eq!(shop.urls, vec!["https://shop.example.test"]);
    let card = r
        .items
        .iter()
        .find(|i| i.item_type == ItemType::Card)
        .unwrap();
    assert_eq!(field(card, "Expiry"), Some("08/2030"));
}

#[test]
fn keeper_csv() {
    let r = run(Format::KeeperCsv, "keeper.csv");
    assert_eq!(r.preview.login, 2);
    assert_eq!(r.preview.skipped.len(), 2); // empty row, short row
    let shop = &r.items[0];
    assert!(shop.totp.as_deref().unwrap().starts_with("otpauth://"));
    assert_eq!(field(shop, "Customer number"), Some("C-42"));
    assert_eq!(shop.tags, vec!["Personal/Work", "Team Vault"]);
    assert_eq!(shop.notes, "line one\nline two");
}

#[test]
fn keeper_json() {
    let r = run(Format::KeeperJson, "keeper.json");
    assert_eq!(
        (
            r.preview.login,
            r.preview.note,
            r.preview.card,
            r.preview.identity
        ),
        (2, 1, 1, 1)
    );
    // empty record, passkey note
    assert_eq!(r.preview.skipped.len(), 2);
    let shop = &r.items[0];
    assert!(shop.totp.as_deref().unwrap().starts_with("otpauth://"));
    assert_eq!(field(shop, "Customer number"), Some("C-42"));
    assert_eq!(field(shop, "Recovery"), Some("rc-1"));
    assert_eq!(
        shop.fields
            .iter()
            .find(|f| f.name == "Recovery")
            .unwrap()
            .kind,
        FieldKind::Hidden
    );
    assert_eq!(shop.tags, vec!["Personal/Work", "Team Vault"]);
    assert_eq!(shop.created, 1_700_000_000_000);
    let card = r
        .items
        .iter()
        .find(|i| i.item_type == ItemType::Card)
        .unwrap();
    assert_eq!(field(card, "cardNumber"), Some("4111111111111111"));
    assert_eq!(field(card, "cardholderName"), Some("A. Example"));
}
