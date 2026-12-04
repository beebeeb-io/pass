//! Passkeys through the real export and back: a login holding a passkey and an item of type passkey, each
//! with a freshly generated P-256 key (none is a real one). After the round trip the record must carry the
//! same rp id, user name, user handle, credential id and private key, and must still sign an assertion that
//! verifies against the ORIGINAL public key.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64U;
use base64::Engine;
use beebeeb_core::webauthn_cred::{verify, CredentialKey};
use beebeeb_pass::export::{cxf_document, document, ArchiveWriter};
use beebeeb_pass::model::{Item, ItemType, Passkey};
use beebeeb_pass::passkey_provider::get_with_client_data_hash;
use beebeeb_pass_import::*;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;

type Made = [(Passkey, CredentialKey); 2];

fn passkey(rp: &str, user: &str, cred: u8, handle: &[u8]) -> (Passkey, CredentialKey) {
    let key = CredentialKey::generate();
    let p = Passkey {
        id: format!("pk-{cred}"),
        rp_id: rp.into(),
        user_name: user.into(),
        user_handle: B64U.encode(handle),
        credential_id: B64U.encode([cred; 32]),
        key: key.to_pkcs8_base64().as_str().to_owned(),
        alg: -7,
        created: NOW,
    };
    (p, key)
}

/// A login that holds `a` and an item of type passkey that holds `b`, as one vault.
fn sample() -> (Vec<(Uuid, Item)>, Made) {
    let a = passkey("github.com", "octo", 3, b"handle-a");
    let b = passkey("example.org", "alice", 9, b"handle-b");
    let mut login = Item::from_template(ItemType::Login, "GitHub", 1_600_000_000_000);
    login.fields[0].value = "octo".into();
    login.fields[1].value = "pw".into();
    login.urls = vec!["https://github.com".into()];
    login.passkeys.push(a.0.clone());
    let mut lone = Item::new(ItemType::Passkey, "Example passkey", 1_600_000_100_000);
    lone.urls = vec!["https://example.org".into()];
    lone.passkeys.push(b.0.clone());
    let listed = [login, lone]
        .into_iter()
        .map(|i| (Uuid::new_v4(), i))
        .collect();
    (listed, [a, b])
}

fn check(r: &Import, want: &Made) {
    assert!(r.preview.skipped.is_empty(), "{:?}", r.preview.skipped);
    assert_eq!(r.items.len(), 2);
    let login = r.items.iter().find(|i| i.title == "GitHub").unwrap();
    let lone = r
        .items
        .iter()
        .find(|i| i.title == "Example passkey")
        .unwrap();
    assert_eq!(login.item_type, ItemType::Login);
    assert_eq!(lone.item_type, ItemType::Passkey);
    assert_eq!(r.preview.type_counts["passkey"], 1);
    assert_eq!(r.preview.login, 1);

    for (got, (want, key)) in [login, lone].into_iter().zip(want) {
        assert_eq!(got.passkeys.len(), 1, "{}", got.title);
        let g = &got.passkeys[0];
        assert_eq!(g.rp_id, want.rp_id);
        assert_eq!(g.user_name, want.user_name);
        assert_eq!(g.user_handle, want.user_handle);
        assert_eq!(g.credential_id, want.credential_id);
        assert_eq!(g.alg, -7);
        // The private key is the same key: it signs, and the ORIGINAL public key verifies it.
        let hash = [5u8; 32];
        let a = get_with_client_data_hash(g, &want.rp_id, &hash, true, true).unwrap();
        assert!(
            verify(
                &key.cose_public_key(),
                &a.authenticator_data,
                &hash,
                &a.signature
            )
            .unwrap(),
            "{}",
            got.title
        );
        assert_eq!(g.key, want.key, "{}: key bytes", got.title);
    }
}

#[test]
fn cxf_export_import_keeps_both_passkeys() {
    let (listed, want) = sample();
    let bytes = cxf_document(&[(Uuid::new_v4(), "Personal", "key", &listed)], NOW).unwrap();
    let r = import(Format::Cxf, &bytes, NOW, None).unwrap();
    check(&r, &want);
}

#[test]
fn beebeeb_export_import_keeps_both_passkeys() {
    let (listed, want) = sample();
    let json = document(&[(Uuid::new_v4(), "Personal", "key", &listed)]).unwrap();
    let file = ArchiveWriter::new("file password 1!", &json)
        .unwrap()
        .finish()
        .unwrap();
    let r = import(Format::Beebeeb, &file, NOW, Some("file password 1!")).unwrap();
    check(&r, &want);
}
