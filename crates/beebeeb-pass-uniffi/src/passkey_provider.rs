//! Passkey credential provider exports: thin JSON-in / JSON-out wrappers over `beebeeb_pass::passkey_provider`, as in
//! the wasm binding. The Swift extension only moves JSON between `ASPasskeyCredentialRequest` and the vault.

use beebeeb_pass::model::Passkey;
use beebeeb_pass::passkey_provider as pk;

use crate::PassFfiError;

/// `{"record": Passkey, "credential": CredentialJSON}` for a WebAuthn create request. Every host passes
/// `backed_up` true, also for an offline vault: Apple requires BE and BS (iOS 27 refuses the passkey otherwise).
#[uniffi::export]
pub fn passkey_create(
    request_json: String,
    origin: String,
    now_ms: i64,
    user_verified: bool,
    backed_up: bool,
) -> Result<String, PassFfiError> {
    let c = pk::create(&request_json, &origin, now_ms, user_verified, backed_up)?;
    serde_json::to_string(&serde_json::json!({ "record": c.record, "credential": c.credential }))
        .map_err(PassFfiError::msg)
}

/// `CredentialJSON` (assertion) signed with the stored passkey record (JSON).
#[uniffi::export]
pub fn passkey_get(
    record_json: String,
    request_json: String,
    origin: String,
    user_verified: bool,
    backed_up: bool,
) -> Result<String, PassFfiError> {
    let rec: Passkey = serde_json::from_str(&record_json)
        .map_err(|_| PassFfiError::msg("auth: passkey_malformed"))?;
    let v = pk::get(&rec, &request_json, &origin, user_verified, backed_up)?;
    serde_json::to_string(&v).map_err(PassFfiError::msg)
}

/// iOS hands the provider a ready `clientDataHash` (the system built the clientDataJSON), so the assertion signature
/// must cover that hash, not the one `passkey_get` derives from its own clientDataJSON. Returns the DER ES256
/// signature over `authenticator_data || client_data_hash` with the record's key; `authenticator_data` comes from
/// `passkey_get` (its flags stay in `beebeeb-pass`).
#[uniffi::export]
pub fn passkey_sign_assertion(
    record_json: String,
    authenticator_data: Vec<u8>,
    client_data_hash: Vec<u8>,
) -> Result<Vec<u8>, PassFfiError> {
    let rec: Passkey = serde_json::from_str(&record_json)
        .map_err(|_| PassFfiError::msg("auth: passkey_malformed"))?;
    Ok(pk::sign_assertion(
        &rec,
        &authenticator_data,
        &client_data_hash,
    )?)
}

/// Whether a page at `origin` may use `rp_id` (https or localhost, own host or parent, never a public suffix).
#[uniffi::export]
pub fn passkey_rp_id_allowed(rp_id: String, origin: String) -> bool {
    pk::rp_id_allowed(&rp_id, &origin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const ORIGIN: &str = "http://localhost:8080";

    const CHALLENGE: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc";
    const USER_ID: &str = "AQEBAQEBAQE";

    /// Byte 32 (the flags) of a base64url authenticatorData.
    fn flags_byte(b64u: &str) -> u8 {
        let val = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            _ => 63,
        };
        // byte 32 is the 3rd byte of the 4-char group at chars 40..44
        let b = b64u.as_bytes();
        ((val(b[42]) & 3) << 6) | val(b[43])
    }

    fn create_req() -> String {
        serde_json::json!({
            "challenge": CHALLENGE,
            "rp": {"id": "localhost", "name": "Test"},
            "user": {"id": USER_ID, "name": "a@beebeeb.io"},
            "pubKeyCredParams": [{"type": "public-key", "alg": -7}],
        })
        .to_string()
    }

    fn flags_of(cred: &Value) -> u8 {
        flags_byte(cred["response"]["authenticatorData"].as_str().unwrap())
    }

    #[test]
    fn create_then_get_flags_follow_backed_up() {
        for (backed_up, be, bs) in [(false, 1, 0), (true, 1, 1)] {
            let out = passkey_create(create_req(), ORIGIN.into(), 1000, true, backed_up).unwrap();
            let v: Value = serde_json::from_str(&out).unwrap();
            let f = flags_of(&v["credential"]);
            assert_eq!((f >> 3) & 1, be, "BE");
            assert_eq!((f >> 4) & 1, bs, "BS");
            assert_eq!(f & 0x40, 0x40, "AT on create");
            let rec = v["record"].to_string();
            let get_req = serde_json::json!({
                "challenge": CHALLENGE, "rpId": "localhost",
            })
            .to_string();
            let got = passkey_get(rec, get_req, ORIGIN.into(), true, backed_up).unwrap();
            let g: Value = serde_json::from_str(&got).unwrap();
            let f = flags_of(&g);
            assert_eq!((f >> 3) & 1, be);
            assert_eq!((f >> 4) & 1, bs);
            assert_eq!(f & 0x40, 0, "no AT on get");
            assert_eq!(g["id"], v["credential"]["id"]);
        }
    }

    #[test]
    fn sign_assertion_rejects_bad_hash_and_signs_for_a_good_one() {
        let out = passkey_create(create_req(), ORIGIN.into(), 1, true, false).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        let rec = v["record"].to_string();
        let r: Passkey = serde_json::from_str(&rec).unwrap();
        let auth = pk::get_with_client_data_hash(&r, "localhost", &[1; 32], true, false)
            .unwrap()
            .authenticator_data;
        assert!(passkey_sign_assertion(rec.clone(), auth.clone(), vec![1; 31]).is_err());
        // authenticatorData for another rp (or too short) is refused by core, nothing is signed.
        assert!(passkey_sign_assertion(rec.clone(), vec![0; 37], vec![1; 32]).is_err());
        assert!(passkey_sign_assertion(rec.clone(), auth[..36].to_vec(), vec![1; 32]).is_err());
        let sig = passkey_sign_assertion(rec, auth, vec![1; 32]).unwrap();
        assert!(sig.len() >= 68 && sig[0] == 0x30, "DER ECDSA signature");
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        assert!(passkey_create("{".into(), ORIGIN.into(), 0, true, false).is_err());
        assert!(passkey_get("{}".into(), "{}".into(), ORIGIN.into(), true, false).is_err());
        // rpId that the origin may not claim
        let bad = create_req().replace("\"localhost\"", "\"example.com\"");
        assert!(passkey_create(bad, ORIGIN.into(), 0, true, false).is_err());
        assert!(!passkey_rp_id_allowed("example.com".into(), ORIGIN.into()));
        assert!(passkey_rp_id_allowed("localhost".into(), ORIGIN.into()));
    }
}
