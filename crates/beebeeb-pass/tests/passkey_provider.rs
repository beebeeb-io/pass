//! Passkey provider: create -> get against core's verifier, the fixed vector, refusals.
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use beebeeb_core::webauthn_cred::{self, CredentialKey};
use beebeeb_pass::PassError;
use beebeeb_pass::model::Passkey;
use beebeeb_pass::passkey_provider::{
    AAGUID, create, get, get_with_client_data_hash, rp_id_allowed, sign_assertion,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ORIGIN: &str = "https://login.example.com";
const CHALLENGE: &str = "AAECAwQFBgcICQoLDA0ODw"; // base64url of 0..16

fn u(s: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(s).unwrap()
}
fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    path.iter().fold(v, |v, k| &v[*k]).as_str().unwrap()
}
fn create_req(rp_id: Option<&str>, algs: &[i64]) -> String {
    let params: Vec<_> = algs
        .iter()
        .map(|a| json!({"type": "public-key", "alg": a}))
        .collect();
    json!({"challenge": CHALLENGE, "rp": {"id": rp_id, "name": "Example"},
        "user": {"id": "dXNlci0x", "name": "ann@example.com"}, "pubKeyCredParams": params})
    .to_string()
}
fn code<T>(r: Result<T, PassError>) -> String {
    match r {
        Err(PassError::Auth(c)) => c,
        Err(e) => panic!("expected Auth error, got {e}"),
        Ok(_) => panic!("expected an error"),
    }
}

#[test]
fn create_then_get_verifies() {
    let c = create(
        &create_req(Some("example.com"), &[-7, -257]),
        ORIGIN,
        1_700_000_000_000,
        true,
        true,
    )
    .unwrap();
    assert_eq!(c.record.rp_id, "example.com");
    assert_eq!(c.record.alg, -7);
    assert_eq!(c.record.created, 1_700_000_000_000);
    assert_eq!(c.record.user_handle, "dXNlci0x");
    assert_eq!(u(&c.record.credential_id).len(), 32);
    let r = &c.credential["response"];
    assert_eq!(c.credential["authenticatorAttachment"], "platform");
    assert_eq!(r["publicKeyAlgorithm"], -7);

    let auth = u(s(&c.credential, &["response", "authenticatorData"]));
    assert_eq!(auth[..32], Sha256::digest(b"example.com")[..]);
    assert_eq!(auth[32], 0x01 | 0x04 | 0x08 | 0x10 | 0x40, "UP|UV|BE|BS|AT");
    assert_eq!(auth[33..37], [0, 0, 0, 0], "signCount 0");
    assert_eq!(auth[37..53], AAGUID);
    assert_eq!(auth[53..55], [0, 32]);
    assert_eq!(auth[55..87], u(&c.record.credential_id)[..]);
    let cose = &auth[87..];
    assert_eq!(cose.len(), webauthn_cred::COSE_KEY_LEN);

    // attestationObject = {fmt: none, attStmt: {}, authData}
    let att = u(s(&c.credential, &["response", "attestationObject"]));
    let mut want = vec![0xa3, 0x63];
    want.extend_from_slice(b"fmt");
    want.extend_from_slice(&[0x64]);
    want.extend_from_slice(b"none");
    want.push(0x67);
    want.extend_from_slice(b"attStmt");
    want.push(0xa0);
    want.push(0x68);
    want.extend_from_slice(b"authData");
    want.extend_from_slice(&[0x58, auth.len() as u8]);
    want.extend_from_slice(&auth);
    assert_eq!(att, want);

    // SPKI = header | 04 | x | y, matching the COSE key
    let spki = u(s(&c.credential, &["response", "publicKey"]));
    assert_eq!(spki.len(), 26 + 65);
    assert_eq!(
        spki[26..],
        webauthn_cred::parse_cose_public_key(cose).unwrap()[..]
    );

    let cd = u(s(&c.credential, &["response", "clientDataJSON"]));
    assert_eq!(
        String::from_utf8(cd).unwrap(),
        format!(
            "{{\"type\":\"webauthn.create\",\"challenge\":\"{CHALLENGE}\",\"origin\":\"{ORIGIN}\",\"crossOrigin\":false}}"
        )
    );

    let get_req = json!({"challenge": CHALLENGE, "rpId": "example.com",
        "allowCredentials": [{"id": c.record.credential_id}]})
    .to_string();
    let a = get(&c.record, &get_req, ORIGIN, true, true).unwrap();
    let ad = u(s(&a, &["response", "authenticatorData"]));
    assert_eq!(ad.len(), 37);
    assert_eq!(ad[32], 0x01 | 0x04 | 0x08 | 0x10);
    assert_eq!(ad[33..], [0, 0, 0, 0]);
    let cd = u(s(&a, &["response", "clientDataJSON"]));
    assert!(
        String::from_utf8(cd.clone())
            .unwrap()
            .starts_with("{\"type\":\"webauthn.get\",\"challenge\":")
    );
    let hash: [u8; 32] = Sha256::digest(&cd).into();
    let sig = u(s(&a, &["response", "signature"]));
    assert!(webauthn_cred::verify(cose, &ad, &hash, &sig).unwrap());
    let mut bad = hash;
    bad[0] ^= 1;
    assert!(!webauthn_cred::verify(cose, &ad, &bad, &sig).unwrap());
    assert_eq!(a["response"]["userHandle"], "dXNlci0x");
    assert_eq!(a["id"], c.record.credential_id.as_str());
}

fn fixed_record() -> Passkey {
    let scalar: [u8; 32] = std::array::from_fn(|i| i as u8 + 1);
    let mut der = hex("3041020100301306072a8648ce3d020106082a8648ce3d030107042730250201010420");
    der.extend_from_slice(&scalar);
    Passkey {
        id: "rec".into(),
        rp_id: "example.com".into(),
        user_name: "ann".into(),
        user_handle: "dXNlci0x".into(),
        credential_id: "Y3JlZA".into(),
        key: STANDARD.encode(der),
        alg: -7,
        created: 1,
    }
}
fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn fixed_key_vector() {
    let rec = fixed_record();
    let req = json!({"challenge": CHALLENGE, "rpId": "example.com"}).to_string();
    let a = get(&rec, &req, ORIGIN, true, true).unwrap();
    let ad = u(s(&a, &["response", "authenticatorData"]));
    assert_eq!(
        ad,
        [
            Sha256::digest(b"example.com").to_vec(),
            vec![0x1d, 0, 0, 0, 0]
        ]
        .concat(),
        "authData bytes"
    );
    let sig = u(s(&a, &["response", "signature"]));
    // RFC 6979: same key and message, same bytes, every time.
    assert_eq!(a, get(&rec, &req, ORIGIN, true, true).unwrap());
    let scalar: [u8; 32] = std::array::from_fn(|i| i as u8 + 1);
    let key = CredentialKey::from_secret_bytes(&scalar).unwrap();
    let cd = u(s(&a, &["response", "clientDataJSON"]));
    let hash: [u8; 32] = Sha256::digest(&cd).into();
    assert_eq!(
        sig,
        key.sign(&ad, &hash),
        "provider signs exactly what core's ES256 signs"
    );
    assert_eq!(hex_of(&sig), SIG_VECTOR, "pinned signature bytes");
}
fn hex_of(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
const SIG_VECTOR: &str = "304402204330d2e4824b1ea6affacdab1146377b83da14c44d62b24797d0101896aa5b7f0220108f02c100360c347ba732054931cfe913f6c8f554bda88c4c98b7faf9ee3831";

#[test]
fn rp_id_rules() {
    let ok = rp_id_allowed;
    assert!(ok("example.com", "https://example.com"));
    assert!(ok("example.com", "https://login.example.com"));
    assert!(ok("login.example.com", "https://a.login.example.com"));
    assert!(ok("localhost", "http://localhost:3000"));
    assert!(ok("127.0.0.1", "http://127.0.0.1:3000"));
    assert!(!ok("co.uk", "https://example.co.uk"));
    assert!(!ok("co.uk", "https://co.uk"));
    assert!(!ok("github.io", "https://ann.github.io"));
    assert!(!ok("com", "https://example.com"));
    assert!(!ok("other.com", "https://example.com"));
    assert!(!ok("example.com", "https://notexample.com"));
    assert!(!ok("example.com", "http://example.com"));
    assert!(!ok("example.com", "https://example.com.evil.org"));
    assert!(!ok("2.3.4", "https://1.2.3.4"), "never an IP parent");
    assert!(!ok("example.com", "javascript:alert(1)"));
}

#[test]
fn refusals() {
    assert_eq!(
        code(create(
            &create_req(Some("co.uk"), &[-7]),
            "https://example.co.uk",
            0,
            true,
            true
        )),
        "passkey_rp_mismatch"
    );
    assert_eq!(
        code(create(
            &create_req(Some("github.io"), &[-7]),
            "https://ann.github.io",
            0,
            true,
            true
        )),
        "passkey_rp_mismatch"
    );
    assert_eq!(
        code(create(
            &create_req(Some("other.com"), &[-7]),
            ORIGIN,
            0,
            true,
            true
        )),
        "passkey_rp_mismatch"
    );
    assert_eq!(
        code(create(
            &create_req(None, &[-7]),
            "http://example.com",
            0,
            true,
            true
        )),
        "passkey_rp_mismatch"
    );
    assert_eq!(
        code(create(
            &create_req(Some("example.com"), &[-257]),
            ORIGIN,
            0,
            true,
            true
        )),
        "passkey_alg_unsupported"
    );
    assert_eq!(
        code(create("{nope", ORIGIN, 0, true, true)),
        "passkey_malformed"
    );
    // rp.id absent -> the page's host
    let c = create(&create_req(None, &[-7]), ORIGIN, 0, true, true).unwrap();
    assert_eq!(c.record.rp_id, "login.example.com");
    // a record for another rp cannot sign here
    let mut rec = fixed_record();
    rec.rp_id = "other.com".into();
    let req = json!({"challenge": CHALLENGE, "rpId": "example.com"}).to_string();
    assert_eq!(
        code(get(&rec, &req, ORIGIN, true, true)),
        "passkey_rp_mismatch"
    );
    // a damaged key is malformed, not a panic
    let mut rec = fixed_record();
    rec.key = "AAAA".into();
    assert_eq!(
        code(get(&rec, &req, ORIGIN, true, true)),
        "passkey_malformed"
    );
}

#[test]
fn uv_flag_follows_the_caller() {
    let rec = fixed_record();
    let req = json!({"challenge": CHALLENGE, "rpId": "example.com"}).to_string();
    let flags = |v: &Value| u(s(v, &["response", "authenticatorData"]))[32];
    assert_eq!(flags(&get(&rec, &req, ORIGIN, true, true).unwrap()), 0x1d);
    assert_eq!(flags(&get(&rec, &req, ORIGIN, false, true).unwrap()), 0x19);
    let create_flags = |uv, bs| {
        flags(
            &create(&create_req(None, &[-7]), ORIGIN, 0, uv, bs)
                .unwrap()
                .credential,
        )
    };
    assert_eq!(create_flags(true, true), 0x5d);
    assert_eq!(create_flags(false, true), 0x59);
}

#[test]
fn bs_flag_follows_backed_up_be_always() {
    let rec = fixed_record();
    let req = json!({"challenge": CHALLENGE, "rpId": "example.com"}).to_string();
    let flags = |v: &Value| u(s(v, &["response", "authenticatorData"]))[32];
    for bs in [false, true] {
        let f = flags(&get(&rec, &req, ORIGIN, true, bs).unwrap());
        assert_eq!(f & 0x08, 0x08);
        assert_eq!(f & 0x10, if bs { 0x10 } else { 0 });
        let c = create(&create_req(None, &[-7]), ORIGIN, 0, true, bs).unwrap();
        let f = flags(&c.credential);
        assert_eq!(f & 0x08, 0x08);
        assert_eq!(f & 0x10, if bs { 0x10 } else { 0 });
    }
}

fn made() -> (Passkey, Vec<u8>) {
    let c = create(
        &create_req(Some("example.com"), &[-7]),
        ORIGIN,
        1,
        true,
        true,
    )
    .unwrap();
    let auth = u(s(&c.credential, &["response", "authenticatorData"]));
    let cose = auth[87..].to_vec();
    (c.record, cose)
}

#[test]
fn get_with_client_data_hash_builds_and_signs() {
    let (rec, cose) = made();
    let hash = [7u8; 32];
    let a = get_with_client_data_hash(&rec, "example.com", &hash, true, false).unwrap();
    assert_eq!(a.authenticator_data.len(), 37);
    assert_eq!(
        a.authenticator_data[..32],
        Sha256::digest(b"example.com")[..]
    );
    assert_eq!(a.authenticator_data[32], 0x01 | 0x04 | 0x08, "UP|UV|BE");
    assert!(webauthn_cred::verify(&cose, &a.authenticator_data, &hash, &a.signature).unwrap());
    assert_eq!(
        code(get_with_client_data_hash(
            &rec, "evil.com", &hash, true, false
        )),
        "passkey_rp_mismatch"
    );
    assert_eq!(
        code(get_with_client_data_hash(
            &rec,
            "example.com",
            &[1; 31],
            true,
            false
        )),
        "passkey_malformed"
    );
}

#[test]
fn sign_assertion_checks_rp_hash_and_lengths() {
    let (rec, cose) = made();
    let mut ad = Sha256::digest(b"example.com").to_vec();
    ad.extend_from_slice(&[0x01, 0, 0, 0, 0]);
    let sig = sign_assertion(&rec, &ad, &[3; 32]).unwrap();
    assert!(webauthn_cred::verify(&cose, &ad, &[3; 32], &sig).unwrap());
    let mut other = Sha256::digest(b"evil.com").to_vec();
    other.extend_from_slice(&[0x01, 0, 0, 0, 0]);
    assert_eq!(
        code(sign_assertion(&rec, &other, &[3; 32])),
        "passkey_rp_mismatch"
    );
    assert_eq!(
        code(sign_assertion(&rec, &ad[..36], &[3; 32])),
        "passkey_malformed"
    );
    assert_eq!(
        code(sign_assertion(&rec, &ad, &[3; 33])),
        "passkey_malformed"
    );
}
