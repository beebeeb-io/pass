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
fn nordpass() {
    let r = import(Format::NordpassCsv, &fx("nordpass.csv"), NOW, None).unwrap();
    let p = &r.preview;
    assert_eq!((p.login, p.note, p.card, p.identity), (2, 1, 1, 1));
    assert_eq!(p.skipped.len(), 1);
    assert_eq!(
        p.skipped[0].reason,
        "Pass can't import this kind of item: passkey thing"
    );
    let l = &r.items[0];
    assert_eq!(
        l.urls,
        vec!["https://example.test", "https://alt.example.test"]
    );
    assert_eq!(l.notes, "line one\nline two");
    assert_eq!(l.tags, vec!["Work"]);
    assert_eq!(field(l, "Recovery"), "rc-123");
    let c = &r.items[2];
    assert_eq!(field(c, "Number"), "4111111111111111");
    assert_eq!(field(c, "Expiry"), "2030-03");
    assert_eq!(field(c, "PIN"), "4321");
    let id = &r.items[3];
    assert_eq!(
        field(id, "Address"),
        "Teststraat 1\nFlat 2\n1234 AB Utrecht\nUT\nNL"
    );
    assert_eq!(r.items[4].notes, "secret body");
}
