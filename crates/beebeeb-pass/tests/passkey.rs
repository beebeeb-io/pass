//! Passkey unlock: options JSON, seal from an unlocked session, unlock by platform proof.
use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::lock::{LockState, lock, lock_state};
use beebeeb_pass::passkey::{
    PasskeyRecord, enroll_options_json, open_master, passkey_seal, passkey_unlock, seal_master,
    unlock_options_json,
};
use beebeeb_pass::persist::seal_session;
use beebeeb_pass::{PassError, TransportError};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn b64url(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

const PRF: [u8; 32] = [7u8; 32];
const CRED: &[u8] = b"credential-id-1";
const DEV: &str = "dev-1";

#[derive(Clone, Default)]
struct Fake {
    status: Rc<RefCell<u16>>,
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        _m: &str,
        _p: &str,
        _b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Ok((*self.status.borrow(), "{}".into()))
    }
}

fn prf_first() -> String {
    let mut want = b"beebeeb.io/vault-wrap-key/v1".to_vec();
    want.resize(32, 0);
    b64url(&want)
}

#[test]
fn seal_open_round_trip() {
    let master = MasterKey::from_bytes([9u8; 32]);
    let rec = seal_master(&master, &PRF, CRED).unwrap();
    assert_eq!(rec.credential_id, CRED);
    assert_eq!(
        open_master(&rec, &PRF).unwrap().to_bytes()[..],
        master.to_bytes()[..]
    );
    assert!(matches!(
        open_master(&rec, &[8u8; 32]),
        Err(PassError::Decrypt)
    ));
    let mut other: PasskeyRecord = rec.clone();
    other.credential_id = b"credential-id-2".to_vec();
    assert!(matches!(open_master(&other, &PRF), Err(PassError::Decrypt)));
    assert!(seal_master(&master, &[1u8; 16], CRED).is_err());
}

#[test]
fn enrol_options_shape() {
    let v: serde_json::Value = serde_json::from_str(&enroll_options_json()).unwrap();
    let p = &v["publicKey"];
    assert!(p["rp"].get("id").is_none());
    assert_eq!(p["rp"]["name"], "Beebeeb Pass");
    assert_eq!(p["authenticatorSelection"]["userVerification"], "required");
    assert_eq!(p["authenticatorSelection"]["residentKey"], "discouraged");
    assert_eq!(p["extensions"]["prf"]["eval"]["first"], prf_first());
    let algs: Vec<i64> = p["pubKeyCredParams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["alg"].as_i64().unwrap())
        .collect();
    assert_eq!(algs, vec![-7, -257]);
    assert!(p["challenge"].as_str().is_some_and(|c| !c.is_empty()) && p["user"]["id"].is_string());
    let w: serde_json::Value = serde_json::from_str(&enroll_options_json()).unwrap();
    assert_ne!(
        w["publicKey"]["challenge"], p["challenge"],
        "fresh challenge each time"
    );
}

#[test]
fn unlock_options_shape() {
    let id = b64url(CRED);
    let v: serde_json::Value = serde_json::from_str(&unlock_options_json(&id)).unwrap();
    let p = &v["publicKey"];
    assert!(p.get("rpId").is_none());
    assert_eq!(p["allowCredentials"][0]["id"], id);
    assert_eq!(p["allowCredentials"][0]["type"], "public-key");
    assert_eq!(p["userVerification"], "required");
    assert_eq!(p["extensions"]["prf"]["eval"]["first"], prf_first());
}

#[test]
fn seal_lock_unlock() {
    let master = MasterKey::from_bytes([9u8; 32]);
    let sealed_session = seal_session(&master, DEV, "tok-1").unwrap();
    let fake = Fake::default();
    *fake.status.borrow_mut() = 200;
    let mut auth = AuthSession::new(fake.clone());
    auth.adopt_session("tok-1");

    // a locked session cannot seal
    assert!(matches!(
        passkey_seal(&auth, &PRF, CRED),
        Err(PassError::Locked)
    ));

    auth.unlock(&master).unwrap();
    let rec = passkey_seal(&auth, &PRF, CRED).unwrap();
    assert_eq!(rec.credential_id, CRED);

    lock(&mut auth);
    assert_eq!(lock_state(&auth), LockState::ScreenLocked);
    assert!(matches!(
        passkey_seal(&auth, &PRF, CRED),
        Err(PassError::Locked)
    ));

    // wrong PRF: Decrypt, still locked
    let r = block_on(passkey_unlock(
        &mut auth,
        &rec,
        &[8u8; 32],
        &sealed_session,
        DEV,
    ));
    assert!(matches!(r, Err(PassError::Decrypt)));
    assert_eq!(lock_state(&auth), LockState::ScreenLocked);
    assert!(!auth.is_unlocked());

    // right PRF: Open by platform proof
    block_on(passkey_unlock(&mut auth, &rec, &PRF, &sealed_session, DEV)).unwrap();
    assert_eq!(lock_state(&auth), LockState::Open);
    assert!(auth.is_unlocked());
    assert_eq!(auth.session_token(), Some("tok-1"));

    // 401 ends the session
    lock(&mut auth);
    *fake.status.borrow_mut() = 401;
    let r = block_on(passkey_unlock(&mut auth, &rec, &PRF, &sealed_session, DEV));
    assert!(matches!(
        r,
        Err(PassError::Transport(TransportError::Http {
            status: 401,
            ..
        }))
    ));
    assert_eq!(lock_state(&auth), LockState::VaultClosed);
    assert!(!auth.is_unlocked());
}

#[test]
fn sha256_known_vector() {
    let h = beebeeb_pass::passkey::sha256(b"abc");
    assert_eq!(
        h.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
