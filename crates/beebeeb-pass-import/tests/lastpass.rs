use beebeeb_pass::model::ItemType;
use beebeeb_pass_import::*;

const NOW: i64 = 1_700_000_000_000;

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn field<'a>(it: &'a beebeeb_pass::model::Item, n: &str) -> &'a str {
    it.fields
        .iter()
        .find(|f| f.name == n)
        .map(|f| f.value.as_str())
        .unwrap_or("")
}

#[test]
fn lastpass() {
    let r = import(Format::LastpassCsv, &fx("lastpass.csv"), NOW, None).unwrap();
    let p = &r.preview;
    assert_eq!((p.login, p.note, p.card, p.identity), (2, 1, 1, 1));
    assert_eq!(p.type_counts["custom"], 1);
    assert_eq!(p.skipped.len(), 1);
    assert_eq!(p.skipped[0].reason, "Nothing in it to import");
    let l = &r.items[0];
    assert_eq!(l.tags, vec!["Work/Email"]);
    assert!(l.favorite);
    assert_eq!(l.totp.as_deref(), Some("JBSWY3DPEHPK3PXP"));
    assert_eq!(field(l, "Password"), "pw-one-fake");
    let card = &r.items[2];
    assert_eq!(card.item_type, ItemType::Card);
    assert_eq!(field(card, "Number"), "4111111111111111");
    assert_eq!(field(card, "Expiry"), "2030-03");
    assert_eq!(card.notes, "card line one\ncard line two");
    let id = &r.items[3];
    assert_eq!(field(id, "Full name"), "Alice Example");
    assert_eq!(field(id, "Birth date"), "1980-01-02");
    assert_eq!(
        field(id, "Address"),
        "Teststraat 1\n1234 AB Utrecht\nUT\nNL"
    );
    assert_eq!(field(&r.items[4], "Account Number"), "000111222");
    let n = &r.items[5];
    assert_eq!(
        (n.item_type, n.notes.as_str(), n.favorite),
        (ItemType::Note, "just a plain note body", true)
    );
}
