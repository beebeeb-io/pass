//! Passkey seal / open and the options JSON.
use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::PassError;
use beebeeb_pass::passkey::{enroll_options_json, open_master, seal_master, sign_in_finish, sign_in_options_json};

const PRF: [u8; 32] = [7u8; 32];
const CRED: &[u8] = b"credential-id-1";

#[test]
fn seal_open_round_trip() {
    let master = MasterKey::from_bytes([9u8; 32]);
    let rec = seal_master(&master, &PRF, CRED).unwrap();
    assert_eq!(rec.credential_id, CRED);
    let back = open_master(&rec, &PRF).unwrap();
    assert_eq!(back.to_bytes()[..], master.to_bytes()[..]);
}

#[test]
fn other_prf_output_or_credential_fails() {
    let master = MasterKey::from_bytes([9u8; 32]);
    let rec = seal_master(&master, &PRF, CRED).unwrap();
    assert!(matches!(open_master(&rec, &[8u8; 32]), Err(PassError::Decrypt)));
    let mut other = rec.clone();
    other.credential_id = b"credential-id-2".to_vec();
    assert!(matches!(open_master(&other, &PRF), Err(PassError::Decrypt)));
    assert!(seal_master(&master, &[1u8; 16], CRED).is_err());
}

fn b64url(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

#[test]
fn enrol_options_json_shape() {
    let answer = serde_json::json!({
        "reg_id": "r1",
        "publicKey": {
            "rp": {"id": "beebeeb.io", "name": "Beebeeb"},
            "user": {"id": b64url(b"u1"), "name": "a@b.c", "displayName": "A"},
            "challenge": b64url(b"chal"),
            "pubKeyCredParams": [{"type": "public-key", "alg": -7}],
            "excludeCredentials": [{"type": "public-key", "id": b64url(b"old")}],
            "timeout": 60000,
            "authenticatorSelection": {"residentKey": "required", "userVerification": "preferred"},
            "attestation": "none"
        }
    })
    .to_string();
    let out: serde_json::Value = serde_json::from_str(&enroll_options_json(&answer, "beebeeb.io", false).unwrap()).unwrap();
    assert_eq!(out["reg_id"], "r1");
    let p = &out["publicKey"];
    assert_eq!(p["rp"]["id"], "beebeeb.io");
    assert_eq!(p["challenge"], b64url(b"chal"));
    assert_eq!(p["user"]["id"], b64url(b"u1"));
    assert_eq!(p["pubKeyCredParams"][0]["alg"], -7);
    assert_eq!(p["excludeCredentials"][0]["id"], b64url(b"old"));
    assert_eq!(p["authenticatorSelection"]["userVerification"], "required");
    assert_eq!(p["authenticatorSelection"]["residentKey"], "required");
    // PRF eval input = "beebeeb.io/vault-wrap-key/v1" zero-padded to 32 bytes.
    let first = p["extensions"]["prf"]["eval"]["first"].as_str().unwrap();
    let mut want = b"beebeeb.io/vault-wrap-key/v1".to_vec();
    want.resize(32, 0);
    assert_eq!(first, b64url(&want));
    // The server's rp id must be ours.
    let e = enroll_options_json(&answer, "pass.beebeeb.io", false).unwrap_err();
    assert!(e.to_string().contains("passkey_rp_mismatch"));
}

#[test]
fn sign_in_options_and_finish() {
    let answer = serde_json::json!({
        "auth_state": "st", "user_id": "u",
        "publicKey": {"rpId": "beebeeb.io", "challenge": b64url(b"c"),
            "allowCredentials": [{"type": "public-key", "id": b64url(b"cid")}], "timeout": 1000}
    })
    .to_string();
    let out: serde_json::Value = serde_json::from_str(&sign_in_options_json(&answer, "beebeeb.io", false).unwrap()).unwrap();
    assert_eq!(out["auth_state"], "st");
    assert_eq!(out["publicKey"]["rpId"], "beebeeb.io");
    assert_eq!(out["publicKey"]["userVerification"], "required");
    assert!(sign_in_finish(r#"{"credential":{},"auth_state":"s","user_id":"u"}"#).is_ok());
    assert!(sign_in_finish(r#"{"credential":{}}"#).is_err());
}

#[test]
fn sha256_known_vector() {
    let h = beebeeb_pass::passkey::sha256(b"abc");
    assert_eq!(
        h.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
