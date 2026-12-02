//! CXF coverage: every credential type maps to an item, second totp, merged identity, collections. Synthetic data only.

use beebeeb_pass::model::{FieldKind, Item, ItemType};
use beebeeb_pass_import::*;
use serde_json::{Value, json};

const NOW: i64 = 1_700_000_000_000;

fn doc(items: Vec<Value>, collections: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": {"major": 1, "minor": 0}, "exporterRpId": "example.org", "exporterDisplayName": "Test",
        "timestamp": 1_700_000_000,
        "accounts": [{"id": "AAAA", "username": "u", "email": "u@example.org", "collections": collections, "items": items}],
    }))
    .unwrap()
}

fn run(items: Vec<Value>, collections: Value) -> Import {
    import(Format::Cxf, &doc(items, collections), NOW, None).unwrap()
}

fn val(i: &Item, n: &str) -> String {
    i.fields
        .iter()
        .find(|f| f.name == n)
        .map(|f| f.value.clone())
        .unwrap_or_default()
}

fn ef(v: &str) -> Value {
    json!({"fieldType": "string", "value": v})
}

#[test]
fn a_second_totp_is_kept_as_a_field() {
    let r = run(
        vec![json!({"id": "i1", "title": "Site", "credentials": [
            {"type": "basic-auth", "username": ef("u"), "password": ef("p")},
            {"type": "totp", "secret": "JBSWY3DPEHPK3PXP", "issuer": "One"},
            {"type": "totp", "secret": "GEZDGNBVGY3TQOJQ", "issuer": "Two"}]})],
        json!([]),
    );
    assert!(r.preview.skipped.is_empty(), "{:?}", r.preview.skipped);
    let i = &r.items[0];
    assert!(
        i.totp
            .as_deref()
            .unwrap()
            .contains("secret=JBSWY3DPEHPK3PXP")
    );
    let f = i.fields.iter().find(|f| f.name == "TOTP 2 (Two)").unwrap();
    assert_eq!(f.kind, FieldKind::Otp);
    assert!(f.value.contains("secret=GEZDGNBVGY3TQOJQ"));
}

#[test]
fn a_raw_byte_totp_secret_is_reencoded_as_base32() {
    // "Hello!\xDE\xAD\xBE\xEF" as base64url: not Base32 text (lower and upper case mixed), so it is converted.
    let r = run(
        vec![json!({"title": "A", "credentials": [{"type": "totp", "secret": "SGVsbG8h3q2-7w"}]})],
        json!([]),
    );
    assert!(
        r.items[0]
            .totp
            .as_deref()
            .unwrap()
            .contains("secret=JBSWY3DPEHPK3PXP"),
        "{:?}",
        r.items[0].totp
    );
}

#[test]
fn person_name_and_identity_document_merge_into_one_identity() {
    let r = run(
        vec![json!({"title": "Me", "credentials": [
            {"type": "person-name", "given": ef("Jane"), "surnamePrefix": ef("van"), "surname": ef("Test")},
            {"type": "identity-document", "documentNumber": ef("X123"), "birthDate": ef("1990-01-02"),
             "issuingCountry": ef("NL"), "fullName": ef("Jane van Test")},
            {"type": "address", "streetAddress": ef("Main St 1"), "postalCode": ef("1000AA"), "city": ef("Town"),
             "country": ef("NL"), "telephone": ef("+31000")}]})],
        json!([]),
    );
    assert!(r.preview.skipped.is_empty());
    assert_eq!(r.items.len(), 1);
    let i = &r.items[0];
    assert_eq!(i.item_type, ItemType::Identity);
    assert_eq!(val(i, "Full name"), "Jane van Test");
    assert_eq!(val(i, "Given name"), "Jane");
    assert_eq!(val(i, "Document number"), "X123");
    assert_eq!(val(i, "Birth date"), "1990-01-02");
    assert_eq!(val(i, "Address"), "Main St 1\n1000AA Town\nNL");
    assert_eq!(val(i, "Phone"), "+31000");
    assert!(i.sections.is_empty());
}

#[test]
fn identity_document_and_person_name_alone_are_identities() {
    let r = run(
        vec![
            json!({"title": "ID", "credentials": [{"type": "identity-document", "documentNumber": ef("Z9")}]}),
            json!({"title": "", "credentials": [{"type": "person-name", "given": ef("Ann"), "surname": ef("Lee")}]}),
        ],
        json!([]),
    );
    assert!(r.preview.skipped.is_empty());
    assert_eq!(r.preview.identity, 2);
    assert_eq!(r.items[1].title, "Ann Lee");
}

#[test]
fn the_other_types_map_to_native_items() {
    let r = run(
        vec![
            json!({"title": "P", "credentials": [{"type": "passport", "passportNumber": ef("N1"), "issuingCountry": ef("NL"),
                "fullName": ef("A B"), "nationality": ef("Dutch")}]}),
            json!({"title": "D", "credentials": [{"type": "drivers-license", "licenseNumber": ef("L1"), "licenseClass": ef("B")}]}),
            json!({"title": "S", "credentials": [{"type": "ssh-key", "keyType": "ed25519", "privateKey": "AQID", "keyComment": "me"}]}),
            json!({"title": "Mixed", "credentials": [
                {"type": "basic-auth", "username": ef("u"), "password": ef("p1")},
                {"type": "basic-auth", "username": ef("u2"), "password": ef("p2")},
                {"type": "credit-card", "number": ef("4111111111111111")}]}),
            json!({"title": "Ref", "credentials": [{"type": "item-reference", "reference": {"item": "Pid"}}]}),
            json!({"id": "Pid", "title": "Target", "credentials": [{"type": "note", "content": ef("n")}]}),
        ],
        json!([]),
    );
    assert!(r.preview.skipped.is_empty(), "{:?}", r.preview.skipped);
    let by = |t: &str| r.items.iter().find(|i| i.title == t).unwrap();
    assert_eq!(by("P").item_type, ItemType::Passport);
    assert_eq!(val(by("P"), "Number"), "N1");
    assert_eq!(val(by("P"), "Nationality"), "Dutch");
    assert_eq!(by("D").item_type, ItemType::DriverLicence);
    assert_eq!(val(by("D"), "Licence class"), "B");
    let s = by("S");
    assert_eq!(s.item_type, ItemType::Ssh);
    assert!(val(s, "Private key").starts_with("-----BEGIN PRIVATE KEY-----\nAQID\n"));
    assert_eq!(val(s, "Comment"), "me");
    // The card is the main kind; both logins are kept (the first as a Login section is not needed: card wins).
    let m = by("Mixed");
    assert_eq!(m.item_type, ItemType::Card);
    assert_eq!(m.sections.len(), 2);
    assert_eq!(m.sections[1].name, "Login 2");
    assert_eq!(m.sections[1].fields[1].value, "p2");
    assert_eq!(by("Ref").item_type, ItemType::Note);
    assert_eq!(val(by("Ref"), "Linked item"), "Target");
}

#[test]
fn nested_collections_become_path_tags() {
    let r = run(
        vec![
            json!({"id": "a", "title": "In child", "favorite": true, "tags": ["own"],
                "credentials": [{"type": "note", "content": ef("x")}]}),
            json!({"id": "b", "title": "In root", "credentials": [{"type": "note", "content": ef("y")}]}),
            json!({"id": "c", "title": "Loose", "credentials": [{"type": "note", "content": ef("z")}]}),
        ],
        json!([{"id": "W", "title": "Work", "items": [{"item": "b"}],
            "subCollections": [{"id": "C", "title": "Clients", "items": [{"item": "a"}]}]}]),
    );
    let by = |t: &str| r.items.iter().find(|i| i.title == t).unwrap();
    assert_eq!(by("In child").tags, ["own", "Work", "Work/Clients"]);
    assert!(by("In child").favorite);
    assert_eq!(by("In root").tags, ["Work"]);
    assert!(by("Loose").tags.is_empty());
    assert_eq!(
        r.preview.collections,
        [("Work".to_string(), 1), ("Work/Clients".to_string(), 1)]
    );
}

#[test]
fn a_child_collection_given_by_reference_is_resolved_once() {
    let r = run(
        vec![
            json!({"id": "a", "title": "T", "credentials": [{"type": "note", "content": ef("x")}]}),
        ],
        json!([
            {"id": "W", "title": "Vault", "items": [], "subCollections": [{"id": "C"}]},
            {"id": "C", "title": "Sub", "items": [{"item": "a"}]}]),
    );
    assert_eq!(r.items[0].tags, ["Vault", "Vault/Sub"]);
    assert_eq!(r.preview.collections, [("Vault/Sub".to_string(), 1)]);
}

#[test]
fn seven_vaults_all_survive_with_their_counts() {
    // Shape of a real Proton export: 7 top-level collections, every item in exactly one.
    let sizes = [
        ("ASML", 5),
        ("Devidee", 198),
        ("GlobalOps", 9),
        ("Lifeline", 6),
        ("Personal", 738),
        ("Reset", 7),
        ("Wiwi", 11),
    ];
    let (mut items, mut cols) = (vec![], vec![]);
    for (v, n) in sizes {
        let mut links = vec![];
        for k in 0..n {
            let id = format!("{v}-{k}");
            items.push(json!({"id": id, "title": format!("{v} item {k}"),
                "credentials": [{"type": "basic-auth", "username": ef("u"), "password": ef("p")}]}));
            links.push(json!({"item": id}));
        }
        cols.push(json!({"id": v, "title": v, "items": links}));
    }
    let r = run(items, json!(cols));
    assert_eq!(r.preview.total(), 974);
    assert!(r.preview.skipped.is_empty());
    let want: Vec<(String, usize)> = sizes.iter().map(|(v, n)| (v.to_string(), *n)).collect();
    assert_eq!(r.preview.collections, want);
    for (v, n) in sizes {
        assert_eq!(r.items.iter().filter(|i| i.tags == [v]).count(), n);
    }
}
