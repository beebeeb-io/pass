use super::*;
use crate::model::{ItemType, Passkey, Section};

const CODE: &str = "otpauth://totp/x?secret=GEZDGNBV";

fn login(url: &str) -> Item {
    let mut it = Item::new(ItemType::Login, "A login", 1);
    it.urls.push(url.into());
    it.fields = vec![
        Field::new("Username", FieldKind::Text, "me@beebeeb.io"),
        Field::new("password", FieldKind::Text, "typed"),
        Field::new("Secret", FieldKind::Hidden, "hidden"),
    ];
    it
}

fn passkey(rp: &str) -> Passkey {
    let s = String::new;
    Passkey {
        id: s(),
        rp_id: rp.into(),
        user_name: s(),
        user_handle: s(),
        credential_id: s(),
        key: "key".into(),
        alg: -7,
        created: 1,
    }
}

#[test]
fn hold_codes_empties_every_place_a_code_can_stand() {
    let mut it = login("https://example.com");
    let before = it.clone();
    assert!(!hold_codes(&mut it));
    assert_eq!(it, before);
    it.fields
        .push(Field::new("Old", FieldKind::Otp, "GEZDGNBV"));
    it.sections.push(Section {
        id: "s".into(),
        name: "More".into(),
        fields: vec![Field::new("Code", FieldKind::Text, " OTPAUTH://totp/x")],
    });
    assert!(hold_codes(&mut it));
    assert!(it.fields[3].value.is_empty() && it.sections[0].fields[0].value.is_empty());
    assert_eq!(it.fields[2].value, "hidden");
    it.totp = Some(CODE.into());
    assert!(hold_codes(&mut it));
    assert!(it.totp.is_none() && !hold_codes(&mut it));
}

#[test]
fn a_login_for_beebeeb_is_known_by_its_host() {
    for url in [
        "https://beebeeb.io",
        "beebeeb.io/login?next=https://example.com",
        " HTTPS://App.Beebeeb.IO.:443/x ",
        "https://me:pw@pass.beebeeb.io#a",
        "https:beebeeb.io",
        "//beebeeb.io",
    ] {
        let mut it = login(url);
        it.totp = Some(CODE.into());
        it.passkeys = vec![passkey("beebeeb.io"), passkey("example.com")];
        assert!(hold_account_login(&mut it), "{url}");
        let values: Vec<_> = it.fields.iter().map(|f| f.value.as_str()).collect();
        assert_eq!(values, ["me@beebeeb.io", "", ""]);
        assert!(it.totp.is_none());
        assert_eq!(it.passkeys, [passkey("example.com")]);
    }
    for url in [
        "https://notbeebeeb.io",
        "https://beebeeb.io.example.com",
        "https://beebeeb.io@example.com",
        "https://example.com/beebeeb.io",
        "example.com/?to=https://beebeeb.io",
        "",
    ] {
        let mut it = login(url);
        assert!(!hold_account_login(&mut it), "{url}");
        assert_eq!(it.fields[2].value, "hidden");
    }
}

#[test]
fn a_beebeeb_login_shows_only_who_and_where() {
    let mut it = login("https://beebeeb.io");
    it.notes = "Ask me when the bill comes.".into();
    let more = [
        Field::new("Email", FieldKind::Email, "me@beebeeb.io"),
        Field::new("Endpoint", FieldKind::Url, "https://api.beebeeb.io"),
        Field::new("Wachtwoord", FieldKind::Text, "typed"),
        Field::new("Username", FieldKind::Hidden, "typed"),
        Field::new("More", FieldKind::Multiline, "typed"),
        Field::new("PIN", FieldKind::Pin, "1234"),
    ];
    it.fields.extend(more);
    it.sections.push(Section {
        id: "s".into(),
        name: "Words".into(),
        fields: vec![
            Field::new("1", FieldKind::Text, "legal"),
            Field::new("Website", FieldKind::Text, "beebeeb.io"),
        ],
    });
    assert!(hold_account_login(&mut it));
    let left: Vec<_> = all_fields(&mut it)
        .filter(|f| !f.value.is_empty())
        .map(|f| f.name.clone())
        .collect();
    assert_eq!(left, ["Username", "Email", "Endpoint", "Website"]);
    assert!(it.notes.is_empty());
}

#[test]
fn a_link_field_or_a_passkey_of_beebeeb_counts_and_the_entry_does_not() {
    let mut it = login("https://example.com");
    let link = Field::new("Endpoint", FieldKind::Url, "https://api.beebeeb.io");
    it.fields.push(link);
    assert!(hold_account_login(&mut it));
    let mut it = login("https://example.com");
    it.passkeys.push(passkey("beebeeb.io"));
    assert!(hold_account_login(&mut it) && it.passkeys.is_empty());
    let mut it = login("https://beebeeb.io");
    it.item_type = ItemType::Account;
    assert!(!hold_account_login(&mut it));
}

#[test]
fn the_mark_keeps_the_other_data_and_drops_ids_that_are_gone() {
    let own: BTreeSet<String> = ["a".into(), "b".into()].into();
    let mut meta = Map::new();
    meta.insert("name".into(), "Personal".into());
    meta.insert(META_CODES.into(), serde_json::json!(["gone", "b"]));
    assert!(change_mark(&mut meta, "a", &own, true));
    assert_eq!(meta[META_CODES], serde_json::json!(["a", "b"]));
    assert!(!change_mark(&mut meta, "a", &own, true));
    assert!(change_mark(&mut meta, "b", &own, false));
    assert!(change_mark(&mut meta, "a", &own, false));
    assert!(!meta.contains_key(META_CODES) && meta["name"] == "Personal");
}
