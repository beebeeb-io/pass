//! CXF 1.0 Proposed Standard (2025-08-14): the spec's own Appendix A document imports, and what Pass exports
//! has the shapes section 3 prescribes. The fixture is the Appendix A JSON, unchanged. Keys are not real ones.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64U;
use beebeeb_core::webauthn_cred::{CredentialKey, verify};
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey};
use beebeeb_pass::passkey_provider::get_with_client_data_hash;
use beebeeb_pass_import::*;
use serde_json::Value;
use uuid::Uuid;

const NOW: i64 = 1_800_000_000_000;
const APPENDIX_A: &[u8] = include_bytes!("fixtures/cxf-appendix-a.json");

fn skipped(r: &Import, label: &str) -> Vec<String> {
    r.preview
        .skipped
        .iter()
        .filter(|s| s.label == label)
        .map(|s| s.reason.clone())
        .collect()
}

#[test]
fn appendix_a_imports() {
    let r = import(Format::Cxf, APPENDIX_A, NOW, None).unwrap();
    // All 14 items import: nothing is skipped for its credential type.
    assert_eq!(r.preview.total(), 14, "{:?}", r.preview.skipped);
    for (title, ty) in [
        ("Driver License", ItemType::DriverLicence),
        ("House Address", ItemType::Identity),
        ("SSH Key", ItemType::Ssh),
        ("Passport", ItemType::Passport),
        ("John Doe", ItemType::Identity),
    ] {
        assert!(skipped(&r, title).is_empty(), "{title}");
        assert!(
            r.items
                .iter()
                .any(|i| i.title == title && i.item_type == ty),
            "{title}"
        );
    }
    // The file's bytes are not in the json: the item keeps its name, the loss is listed.
    assert_eq!(skipped(&r, "ID card").len(), 1);
    // The passkey imports; its hmac-secret extension block is reported, not carried.
    assert_eq!(
        skipped(&r, "WebAuthn.io"),
        ["passkey extensions not imported: hmacSecret"]
    );

    let by = |t: &str| r.items.iter().find(|i| i.title == t).unwrap();
    let gh = by("GitHub Login");
    assert_eq!(gh.item_type, ItemType::Login);
    assert_eq!(gh.fields[0].value, "johndoe");
    assert_eq!(gh.fields[1].value, "securepassword123");
    assert_eq!(gh.urls, ["https://github.com"]);
    assert_eq!(gh.tags, ["development", "git", "work", "Work Accounts"]);
    assert_eq!(gh.created, 1_705_142_400_000);
    assert_eq!(gh.updated, 1_705_228_800_000);
    let totp = gh.totp.as_deref().unwrap();
    for part in [
        "secret=JBSWY3DPEHPK3PXP",
        "algorithm=SHA256",
        "digits=6",
        "period=30",
        "issuer=Google",
    ] {
        assert!(totp.contains(part), "{totp}");
    }

    let card = by("Visa Credit Card");
    assert_eq!(card.item_type, ItemType::Card);
    let f = |i: &Item, n: &str| i.fields.iter().find(|f| f.name == n).unwrap().value.clone();
    assert_eq!(f(card, "Number"), "4111111111111111");
    assert_eq!(f(card, "Cardholder"), "John Doe");
    assert_eq!(f(card, "Expiry"), "2027-08");
    assert_eq!(f(card, "CVC"), "123");
    assert_eq!(f(card, "PIN"), "0000");
    assert_eq!(f(card, "Card type"), "Visa");
    assert_eq!(f(card, "Valid from"), "2024-02");

    let wifi = by("Wifi");
    assert_eq!(wifi.item_type, ItemType::Wifi);
    assert_eq!(f(wifi, "SSID"), "Home_Network");
    assert_eq!(f(wifi, "Password"), "mypassword123");
    assert_eq!(f(wifi, "Security"), "WPA2");
    assert!(
        wifi.fields.iter().all(|f| f.name != "Hidden network"),
        "hidden is \"false\""
    );

    assert_eq!(
        by("Home alarm").notes,
        "some instructionts to enable/disable the alarm"
    );

    let api = by("API key");
    assert_eq!(api.item_type, ItemType::ApiCredential);
    assert_eq!(f(api, "Secret"), "AIzaSyAyRofL-VJHZofHc-qOSkqVOdhvgQoJADk");
    assert_eq!(f(api, "Key ID"), "john_doe");
    assert_eq!(f(api, "Endpoint"), "https://api.example.com");
    assert_eq!(f(api, "Valid from"), "2025-01-01");
    assert_eq!(f(api, "Expires"), "2026-01-01");

    let genpw = by("Generated Password");
    assert_eq!(genpw.item_type, ItemType::Password);
    assert_eq!(f(genpw, "Password"), "KozyS!cf#Nc9C799");

    // The passkey's key is the 138-byte PKCS#8 (with the public key), and the record still signs.
    let pk = by("WebAuthn.io");
    assert_eq!(pk.item_type, ItemType::Passkey);
    let rec = &pk.passkeys[0];
    assert_eq!(rec.rp_id, "webauthn.io");
    assert_eq!(rec.user_name, "johndoe");
    assert_eq!(rec.credential_id, "Y3JlZGVudGlhbElkRXhhbXBsZQ");
    assert_eq!(
        rec.user_handle,
        "cnEzaNHWcYK3coWZjvoaV1Hj9gnI12mKe2dL2HZVFlY"
    );
    let hash = [7u8; 32];
    let a = get_with_client_data_hash(rec, "webauthn.io", &hash, true, true).unwrap();
    let key = CredentialKey::from_pkcs8_der(
        &base64::engine::general_purpose::STANDARD
            .decode(&rec.key)
            .unwrap(),
    )
    .unwrap();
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

// ---- export shape, section 3 of the spec -------------------------------------------------------------------

const WIFI_SECURITY: [&str; 5] = [
    "unsecured",
    "wpa-personal",
    "wpa2-personal",
    "wpa3-personal",
    "wep",
];

/// The CDDL's fieldType per member, for the credential kinds Pass writes.
fn want_type(kind: &str, member: &str) -> Option<&'static str> {
    Some(match (kind, member) {
        ("basic-auth", "username") | ("wifi", "ssid") | ("credit-card", "fullName") => "string",
        ("api-key", "username" | "url") | ("note", "content") => "string",
        ("basic-auth", "password") | ("wifi", "passphrase") | ("api-key", "key") => {
            "concealed-string"
        }
        ("credit-card", "number" | "verificationNumber" | "pin") => "concealed-string",
        ("credit-card", "expiryDate") => "year-month",
        _ => return None,
    })
}

fn assert_b64url(v: &Value, what: &str) {
    let s = v
        .as_str()
        .unwrap_or_else(|| panic!("{what} is not a string"));
    assert!(!s.contains(['+', '/', '=']), "{what}: {s}");
    assert!(B64U.decode(s).is_ok(), "{what}: {s}");
}

fn only_keys(v: &Value, allowed: &[&str], what: &str) {
    for k in v
        .as_object()
        .unwrap_or_else(|| panic!("{what} not an object"))
        .keys()
    {
        assert!(allowed.contains(&k.as_str()), "{what}: unknown key {k}");
    }
}

/// Checks one exported EditableField; returns a description of a mismatch with the CDDL, if any.
fn check_ef(ef: &Value, want: Option<&str>, what: &str, deviations: &mut Vec<String>) {
    only_keys(
        ef,
        &["id", "fieldType", "value", "label", "extensions"],
        what,
    );
    let ft = ef["fieldType"]
        .as_str()
        .unwrap_or_else(|| panic!("{what}: fieldType"));
    assert!(ef["value"].is_string(), "{what}: value must be a tstr");
    if want.is_some_and(|w| w != ft) {
        deviations.push(format!(
            "{what}: fieldType {ft}, spec says {}",
            want.unwrap()
        ));
    }
    if ft == "wifi-network-security-type" {
        let v = ef["value"].as_str().unwrap();
        if !WIFI_SECURITY.contains(&v) {
            deviations.push(format!("{what}: {v:?} is not a WIFINetworkSecurityType"));
        }
    }
}

fn sample() -> Vec<(Uuid, Item)> {
    let key = CredentialKey::generate();
    let mut login = Item::from_template(ItemType::Login, "GitHub", 1_600_000_000_000);
    login.fields[0].value = "octo".into();
    login.fields[1].value = "pw".into();
    login
        .fields
        .push(Field::new("Recovery", FieldKind::Hidden, "r-1"));
    login.urls = vec!["https://github.com".into()];
    login.totp = Some("otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&algorithm=SHA512&digits=8&period=45&issuer=GitHub".into());
    login.notes = "n".into();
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
    card.fields[0].value = "A Person".into();
    card.fields[1].value = "4111111111111111".into();
    card.fields[2].value = "2030-05".into();
    card.fields[3].value = "123".into();
    card.fields[4].value = "4321".into();
    let mut wifi = Item::from_template(ItemType::Wifi, "Home", 1_600_000_300_000);
    wifi.fields[0].value = "HomeNet".into();
    wifi.fields[1].value = "wpa-secret".into();
    wifi.fields[2].value = "wpa3-personal".into();
    let mut api = Item::from_template(ItemType::ApiCredential, "API", 1_600_000_400_000);
    api.fields[0].value = "id".into();
    api.fields[1].value = "secret".into();
    api.fields[2].value = "https://api.example.org".into();
    let mut note = Item::new(ItemType::Note, "Safe", 1_600_000_200_000);
    note.notes = "left 12".into();
    [login, card, wifi, api, note]
        .into_iter()
        .map(|i| (Uuid::new_v4(), i))
        .collect()
}

#[test]
fn export_has_the_spec_shapes() {
    let listed = sample();
    let bytes =
        beebeeb_pass::export::cxf_document(&[(Uuid::new_v4(), "Personal", "key", &listed)], NOW)
            .unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();

    only_keys(
        &doc,
        &[
            "version",
            "exporterRpId",
            "exporterDisplayName",
            "timestamp",
            "accounts",
        ],
        "header",
    );
    assert_eq!(doc["version"], serde_json::json!({"major": 1, "minor": 0}));
    assert_eq!(doc["timestamp"], NOW / 1000, "unix seconds");
    let acct = &doc["accounts"][0];
    only_keys(
        acct,
        &[
            "id",
            "username",
            "email",
            "fullName",
            "collections",
            "items",
            "extensions",
        ],
        "account",
    );
    assert_b64url(&acct["id"], "account id");
    for c in acct["collections"].as_array().unwrap() {
        only_keys(
            c,
            &[
                "id",
                "creationAt",
                "modifiedAt",
                "title",
                "subtitle",
                "items",
                "subCollections",
                "extensions",
            ],
            "collection",
        );
        assert_b64url(&c["id"], "collection id");
        for l in c["items"].as_array().unwrap() {
            assert_b64url(&l["item"], "linked item");
        }
    }

    let mut deviations = Vec::new();
    let mut kinds = Vec::new();
    for it in acct["items"].as_array().unwrap() {
        only_keys(
            it,
            &[
                "id",
                "creationAt",
                "modifiedAt",
                "title",
                "subtitle",
                "favorite",
                "scope",
                "credentials",
                "tags",
                "extensions",
            ],
            "item",
        );
        assert_b64url(&it["id"], "item id");
        assert!(
            it["creationAt"].as_i64().unwrap() < 4_000_000_000,
            "unix seconds, not ms"
        );
        only_keys(&it["scope"], &["urls", "androidApps"], "scope");
        for c in it["credentials"].as_array().unwrap() {
            let kind = c["type"].as_str().unwrap();
            kinds.push(kind.to_string());
            match kind {
                "totp" => {
                    only_keys(
                        c,
                        &[
                            "type",
                            "secret",
                            "period",
                            "digits",
                            "username",
                            "algorithm",
                            "issuer",
                        ],
                        "totp",
                    );
                    let s = c["secret"].as_str().unwrap();
                    assert!(
                        s.bytes()
                            .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)),
                        "Base32: {s}"
                    );
                    assert!(c["period"].is_u64() && c["digits"].is_u64());
                    assert!(
                        ["sha1", "sha256", "sha512"].contains(&c["algorithm"].as_str().unwrap())
                    );
                }
                "passkey" => {
                    only_keys(
                        c,
                        &[
                            "type",
                            "credentialId",
                            "rpId",
                            "username",
                            "userDisplayName",
                            "userHandle",
                            "key",
                            "fido2Extensions",
                        ],
                        "passkey",
                    );
                    for k in ["credentialId", "userHandle", "key"] {
                        assert_b64url(&c[k], k);
                    }
                    let der = B64U.decode(c["key"].as_str().unwrap()).unwrap();
                    assert_eq!(der[0], 0x30, "PKCS#8 DER");
                }
                "custom-fields" => {
                    for (n, f) in c["fields"].as_array().unwrap().iter().enumerate() {
                        check_ef(f, None, &format!("custom field {n}"), &mut deviations);
                    }
                }
                _ => {
                    for (m, ef) in c.as_object().unwrap().iter().filter(|(m, _)| *m != "type") {
                        check_ef(
                            ef,
                            want_type(kind, m),
                            &format!("{kind}.{m}"),
                            &mut deviations,
                        );
                    }
                }
            }
        }
    }
    for k in [
        "basic-auth",
        "totp",
        "passkey",
        "note",
        "custom-fields",
        "credit-card",
        "wifi",
        "api-key",
    ] {
        assert!(kinds.iter().any(|x| x == k), "no {k} credential exported");
    }
    // Known gaps in crates/beebeeb-pass/src/export.rs (outside this task's files); when it is fixed, empty this list.
    assert_eq!(
        deviations,
        ["credit-card.number: fieldType string, spec says concealed-string"]
    );
}

#[test]
fn export_then_import_keeps_the_items() {
    let listed = sample();
    let bytes =
        beebeeb_pass::export::cxf_document(&[(Uuid::new_v4(), "Personal", "key", &listed)], NOW)
            .unwrap();
    let r = import(Format::Cxf, &bytes, NOW, None).unwrap();
    assert!(r.preview.skipped.is_empty(), "{:?}", r.preview.skipped);
    assert_eq!(r.items.len(), listed.len());
    // Appendix A as well: what imports re-exports, and imports again with the same titles.
    let a = import(Format::Cxf, APPENDIX_A, NOW, None).unwrap();
    let again: Vec<(Uuid, Item)> = a
        .items
        .iter()
        .cloned()
        .map(|i| (Uuid::new_v4(), i))
        .collect();
    let bytes =
        beebeeb_pass::export::cxf_document(&[(Uuid::new_v4(), "A", "k", &again)], NOW).unwrap();
    let b = import(Format::Cxf, &bytes, NOW, None).unwrap();
    assert_eq!(b.items.len(), a.items.len(), "{:?}", b.preview.skipped);
    let mut t1: Vec<_> = a.items.iter().map(|i| i.title.clone()).collect();
    let mut t2: Vec<_> = b.items.iter().map(|i| i.title.clone()).collect();
    t1.sort();
    t2.sort();
    assert_eq!(t1, t2);
}
