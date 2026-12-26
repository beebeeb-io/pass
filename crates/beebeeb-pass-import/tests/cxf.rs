//! Credential Exchange (CXF) import and the export round trip. Keys are generated here; none is a real one.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64U;
use beebeeb_core::webauthn_cred::{CredentialKey, verify};
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey};
use beebeeb_pass::passkey_provider::get_with_client_data_hash;
use beebeeb_pass_import::*;
use serde_json::{Value, json};
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;

fn login(title: &str, url: &str, user: &str, pw: &str) -> Value {
    json!({
        "id": B64U.encode(title), "creationAt": 1_600_000_000, "modifiedAt": 1_650_000_000, "title": title,
        "scope": {"urls": [url], "androidApps": []},
        "credentials": [{"type": "basic-auth",
            "username": {"fieldType": "string", "value": user},
            "password": {"fieldType": "concealed-string", "value": pw}}],
    })
}

fn document(items: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": {"major": 1, "minor": 0}, "exporterRpId": "example.org", "exporterDisplayName": "Test",
        "timestamp": 1_700_000_000,
        "accounts": [{"id": "AAAA", "username": "u", "email": "u@example.org", "collections": [], "items": items}],
    }))
    .unwrap()
}

fn passkey_cred(key: &CredentialKey, der: &[u8]) -> Value {
    let _ = key;
    json!({"type": "passkey", "credentialId": B64U.encode([9u8; 32]), "rpId": "example.org",
        "username": "alice", "userDisplayName": "Alice", "userHandle": B64U.encode(b"user-1"),
        "key": B64U.encode(der)})
}

#[test]
fn three_logins_and_a_passkey_import_and_the_passkey_signs() {
    let key = CredentialKey::generate();
    let der = key.to_pkcs8_der();
    let items = vec![
        login("Mail", "https://mail.example.org", "a@example.org", "pw-1"),
        login("Bank", "https://bank.example.org", "alice", "pw-2"),
        json!({
            "id": "Qw", "creationAt": 1_600_000_000, "title": "Chat", "tags": ["work"],
            "scope": {"urls": ["https://chat.example.org"]},
            "credentials": [
                {"type": "basic-auth", "username": {"fieldType": "string", "value": "bob"},
                 "password": {"fieldType": "concealed-string", "value": "pw-3"}},
                {"type": "totp", "secret": "JBSWY3DPEHPK3PXP", "period": 30, "digits": 6, "algorithm": "sha1",
                 "issuer": "Chat"},
                {"type": "note", "content": {"fieldType": "string", "value": "backup code 1234"}},
            ],
        }),
        json!({"id": "Rg", "creationAt": 1_600_000_000, "title": "Example passkey",
            "scope": {"urls": ["https://example.org"]},
            "credentials": [passkey_cred(&key, &der)]}),
    ];
    let r = import(Format::Cxf, &document(items), NOW, None).unwrap();
    assert_eq!(r.preview.total(), 4);
    assert!(r.preview.skipped.is_empty(), "{:?}", r.preview.skipped);
    assert_eq!(r.preview.login, 3);
    assert_eq!(r.preview.type_counts["passkey"], 1);

    let chat = r.items.iter().find(|i| i.title == "Chat").unwrap();
    assert_eq!(chat.fields[0].value, "bob");
    assert_eq!(chat.tags, ["work"]);
    assert_eq!(chat.notes, "backup code 1234");
    assert!(
        chat.totp
            .as_deref()
            .unwrap()
            .contains("secret=JBSWY3DPEHPK3PXP")
    );
    assert_eq!(chat.created, 1_600_000_000_000);

    let pk = r
        .items
        .iter()
        .find(|i| i.item_type == ItemType::Passkey)
        .unwrap();
    let rec = &pk.passkeys[0];
    assert_eq!(rec.rp_id, "example.org");
    assert_eq!(rec.user_name, "alice");
    assert_eq!(rec.user_handle, B64U.encode(b"user-1"));
    assert_eq!(rec.credential_id, B64U.encode([9u8; 32]));
    assert_eq!(rec.alg, -7);

    // The imported record signs, and the signature verifies against the original public key.
    let hash = [5u8; 32];
    let a = get_with_client_data_hash(rec, "example.org", &hash, true, true).unwrap();
    assert!(
        verify(
            &key.cose_public_key(),
            &a.authenticator_data,
            &hash,
            &a.signature
        )
        .unwrap()
    );
}

#[test]
fn passkey_with_public_key_in_the_der_imports() {
    let key = CredentialKey::generate();
    // PKCS#8 with the ECPrivateKey's public key (138 bytes), as other exporters write it.
    let mut der = vec![
        0x30, 0x81, 0x87, 0x02, 0x01, 0x00, 0x30, 0x13, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D,
        0x02, 0x01, 0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07, 0x04, 0x6D, 0x30,
        0x6B, 0x02, 0x01, 0x01, 0x04, 0x20,
    ];
    der.extend_from_slice(&key.to_secret_bytes()[..]);
    der.extend_from_slice(&[0xA1, 0x44, 0x03, 0x42, 0x00]);
    der.extend_from_slice(&key.public_key_sec1());
    assert_eq!(der.len(), 138);
    let item = json!({"title": "P", "credentials": [passkey_cred(&key, &der)]});
    let r = import(Format::Cxf, &document(vec![item]), NOW, None).unwrap();
    assert_eq!(r.preview.total(), 1, "{:?}", r.preview.skipped);
    let rec = &r.items[0].passkeys[0];
    let hash = [1u8; 32];
    let a = get_with_client_data_hash(rec, "example.org", &hash, false, false).unwrap();
    assert!(
        verify(
            &key.cose_public_key(),
            &a.authenticator_data,
            &hash,
            &a.signature
        )
        .unwrap()
    );
}

#[test]
fn unknown_kinds_are_counted_as_skipped() {
    let items = vec![
        login("Ok", "https://ok.example.org", "u", "p"),
        json!({"title": "Doc", "credentials": [{"type": "hologram", "x": "1"}]}),
        json!({"title": "Mixed", "credentials": [
            {"type": "basic-auth", "username": "u", "password": "p"},
            {"type": "hologram", "x": 1}]}),
        json!({"title": "Bad key", "credentials": [
            {"type": "passkey", "credentialId": "AA", "rpId": "x.org", "key": "AAAA"}]}),
        json!({"title": "Empty", "credentials": []}),
    ];
    let r = import(Format::Cxf, &document(items), NOW, None).unwrap();
    // Ok, Doc and Mixed import (an unknown type becomes a section); Bad key and Empty are listed.
    assert_eq!(r.preview.total(), 3);
    let why = |label: &str| {
        r.preview
            .skipped
            .iter()
            .filter(|s| s.label == label)
            .map(|s| s.reason.clone())
            .collect::<Vec<_>>()
    };
    let doc = r.items.iter().find(|i| i.title == "Doc").unwrap();
    assert_eq!(doc.sections[0].name, "hologram");
    assert_eq!(doc.sections[0].fields[0].value, "1");
    assert!(why("Mixed").is_empty());
    assert_eq!(why("Empty"), ["item without credentials"]);
    assert_eq!(why("Bad key").len(), 1);
    // Neither came in, so neither line is a part of an item.
    assert!(r.preview.skipped.iter().all(|s| !s.kept));
}

#[test]
fn rejects_non_cxf() {
    assert!(import(Format::Cxf, b"{\"nope\": 1}", NOW, None).is_err());
    assert!(import(Format::Cxf, b"not json", NOW, None).is_err());
    let v2 = br#"{"version":{"major":2,"minor":0},"accounts":[]}"#;
    assert!(import(Format::Cxf, v2, NOW, None).is_err());
}

/// What an import must keep of an item: everything but ids.
fn norm(mut i: Item) -> Item {
    for f in &mut i.fields {
        f.id.clear();
    }
    for p in &mut i.passkeys {
        p.id.clear();
        p.created = 0;
    }
    // What the import writes about itself (source id, marker, imported tags) is not item content.
    i.extra.remove(beebeeb_pass_import::SOURCE_ID);
    i.extra.remove(beebeeb_pass_import::IMPORTED_FROM);
    i.extra.remove(beebeeb_pass_import::SOURCE_TAGS);
    i
}

#[test]
fn export_then_import_round_trips() {
    let key = CredentialKey::generate();
    let mut login = Item::from_template(ItemType::Login, "GitHub", 1_600_000_000_000);
    login.updated = 1_650_000_000_000;
    login.fields[0].value = "octo".into();
    login.fields[1].value = "pw=with,odd\"chars".into();
    login
        .fields
        .push(Field::new("Recovery", FieldKind::Hidden, "r-1"));
    login
        .fields
        .push(Field::new("Work email", FieldKind::Email, "o@example.org"));
    login.urls = vec![
        "https://github.com".into(),
        "https://gist.github.com".into(),
    ];
    login.totp = Some(
        "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&algorithm=SHA256&digits=8&period=45&issuer=GitHub".into(),
    );
    login.notes = "line one\nline two".into();
    login.tags = vec!["dev".into(), "work".into()];
    login.passkeys.push(Passkey {
        id: "p".into(),
        rp_id: "github.com".into(),
        user_name: "octo".into(),
        user_handle: B64U.encode(b"handle"),
        credential_id: B64U.encode([3u8; 32]),
        key: key.to_pkcs8_base64().as_str().to_owned(),
        alg: -7,
        created: 0,
    });

    let mut card = Item::from_template(ItemType::Card, "Visa", 1_600_000_100_000);
    card.updated = card.created;
    card.fields[0].value = "A Person".into();
    card.fields[1].value = "4111111111111111".into();
    card.fields[2].value = "2030-05".into();
    card.fields[3].value = "123".into();

    let mut note = Item::new(ItemType::Note, "Safe code", 1_600_000_200_000);
    note.notes = "left 12, right 34".into();

    let mut wifi = Item::from_template(ItemType::Wifi, "Home", 1_600_000_300_000);
    wifi.fields[0].value = "HomeNet".into();
    wifi.fields[1].value = "wpa-secret".into();
    wifi.fields[2].value = "wpa3-personal".into();

    let mut trashed = Item::new(ItemType::Note, "Gone", 1_600_000_400_000);
    trashed.notes = "x".into();
    trashed.trashed = Some(1_600_000_500_000);

    let all = vec![login, card, note, wifi];
    let mut listed: Vec<(Uuid, Item)> = all.iter().cloned().map(|i| (Uuid::new_v4(), i)).collect();
    listed.push((Uuid::new_v4(), trashed));
    let bytes =
        beebeeb_pass::export::cxf_document(&[(Uuid::new_v4(), "Personal", "key", &listed)], NOW)
            .unwrap();

    let r = import(Format::Cxf, &bytes, NOW, None).unwrap();
    assert!(r.preview.skipped.is_empty(), "{:?}", r.preview.skipped);
    assert_eq!(r.items.len(), 4, "the trashed item is not exported");
    for mut want in all {
        want.tags.push("Personal".into()); // the vault comes back as a collection tag
        let got = r.items.iter().find(|i| i.title == want.title).unwrap();
        assert_eq!(norm(got.clone()), norm(want), "{}", got.title);
    }
}
