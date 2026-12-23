//! A refused session token: what the host learns about it, what it can still open from its own copies, and how a new
//! sign-in takes over the sealed master key the device kept.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::opaque_protocol as op;
use beebeeb_pass::api::{b64, unb64};
use beebeeb_pass::persist;
use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

/// Every request is answered with this status and body.
struct Fixed(u16, &'static str);

impl HttpFetch for Fixed {
    fn request(
        &self,
        _m: String,
        _p: String,
        _b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        Ok(HttpReply {
            status: self.0,
            body: self.1.into(),
        })
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _h: HashMap<String, String>,
    ) -> Result<HttpReply, FetchError> {
        self.request(m, p, b, t)
    }
    fn request_bytes(
        &self,
        _m: String,
        _p: String,
        _b: Option<Vec<u8>>,
        _c: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Err(FetchError::Network {
            message: "unused".into(),
        })
    }
}

/// The host tells "the session ended" from "this device was revoked" by the server's code, so it must arrive.
#[test]
fn a_refused_unlock_carries_the_servers_code() {
    let master = MasterKey::from_bytes([7; 32]);
    let sealed = persist::seal_master_secret(&[3; 32], &master).unwrap();
    let session = persist::seal_session(&master, "dev-1", "token-1").unwrap();
    let s = PassSession::signed_out(Arc::new(Fixed(401, r#"{"error":"device_revoked"}"#)));
    let e = s
        .unlock_secret(sealed, vec![3; 32], session, "dev-1".into())
        .unwrap_err();
    assert_eq!(s.lock_state(), "vault_closed");
    assert!(!s.is_unlocked());
    assert!(e.to_string().contains("device_revoked"), "{e}");
}

const EMAIL: &str = "anna@example.eu";
const ACCOUNT_PW: &str = "a long fresh password 4711";

/// One account over core's own OPAQUE server half, one vault, and a network that can go away.
struct Account {
    setup: Vec<u8>,
    file: Vec<u8>,
    login: Mutex<Option<Vec<u8>>>,
    /// False: the account's key proof refuses the key.
    key_is_right: bool,
    down: AtomicBool,
    vaults: Mutex<Vec<Value>>,
}

impl Account {
    fn new(key_is_right: bool) -> Arc<Self> {
        let setup = op::create_server_setup();
        let start = op::client_registration_start(ACCOUNT_PW.as_bytes()).unwrap();
        let resp = op::server_registration_start(&setup, &start.message, EMAIL.as_bytes()).unwrap();
        let up =
            op::client_registration_finish(&start.state, ACCOUNT_PW.as_bytes(), &resp).unwrap();
        Arc::new(Self {
            setup,
            file: op::server_registration_finish(&up).unwrap(),
            login: Mutex::new(None),
            key_is_right,
            down: AtomicBool::new(false),
            vaults: Mutex::new(Vec::new()),
        })
    }

    fn answer(&self, method: &str, path: &str, b: &Value) -> (u16, Value) {
        let text = |k: &str| b[k].as_str().unwrap().to_string();
        match (method, path) {
            (_, "/v1/opaque/login-start") => {
                let msg = unb64(&text("client_message")).unwrap();
                let r = op::server_login_start(&self.setup, &self.file, &msg, EMAIL.as_bytes())
                    .unwrap();
                *self.login.lock().unwrap() = Some(r.state);
                (
                    200,
                    json!({"server_message": b64(&r.message), "server_state": "st", "ksf_version": 1}),
                )
            }
            (_, "/v1/opaque/login-finish") => (200, json!({"session_token": "token-2"})),
            (_, "/v1/auth/key-proof/start") => {
                let mut point = [0u8; 32];
                point[0] = 9;
                let id = "00000000-0000-4000-8000-000000000001";
                (
                    200,
                    json!({"session_id": id, "account_id": id, "nonce": b64(&[5; 32]), "server_public_key": b64(&point)}),
                )
            }
            (_, "/v1/auth/key-proof/finish") if self.key_is_right => (200, json!({})),
            (_, "/v1/auth/key-proof/finish") => (401, json!({"error": "unauthorized"})),
            ("GET", "/v1/pass/vaults") => {
                (200, json!({"vaults": self.vaults.lock().unwrap().clone()}))
            }
            ("POST", "/v1/pass/vaults") => {
                self.vaults.lock().unwrap().push(json!({
                    "id": b["id"], "role": "owner", "wrapped_key": b["wrapped_key"],
                    "encrypted_meta": b["encrypted_meta"], "revision": 1,
                }));
                (200, json!({"revision": 1}))
            }
            other => panic!("unexpected call {other:?}"),
        }
    }
}

struct Fetch(Arc<Account>);

impl HttpFetch for Fetch {
    fn request(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        if self.0.down.load(Ordering::SeqCst) {
            return Err(FetchError::Network {
                message: "offline".into(),
            });
        }
        let b = b.map_or(Value::Null, |b| serde_json::from_str(&b).unwrap());
        let (status, body) = self.0.answer(&m, &p, &b);
        Ok(HttpReply {
            status,
            body: body.to_string(),
        })
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _h: HashMap<String, String>,
    ) -> Result<HttpReply, FetchError> {
        self.request(m, p, b, t)
    }
    fn request_bytes(
        &self,
        _m: String,
        _p: String,
        _b: Option<Vec<u8>>,
        _c: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Err(FetchError::Network {
            message: "unused".into(),
        })
    }
}

/// The kept rows open the vault list with no network, hold no name in clear, and are never re-exported from the copy.
#[test]
fn kept_vault_rows_list_the_vaults_offline() {
    let acct = Account::new(true);
    let s = PassSession::with_master_key(Arc::new(Fetch(acct.clone())), vec![7; 32]).unwrap();
    assert!(
        s.vault_rows_export().unwrap().is_none(),
        "nothing listed yet"
    );
    let v = s
        .create_vault("Zebra family".into(), "home".into())
        .unwrap();
    let online = s.list_vaults().unwrap();
    let kept = s.vault_rows_export().unwrap().expect("listed online");
    let text = String::from_utf8(kept.clone()).unwrap();
    assert!(
        text.contains(&v.id) && !text.contains("Zebra"),
        "names stay sealed"
    );

    acct.down.store(true, Ordering::SeqCst);
    let fresh = PassSession::with_master_key(Arc::new(Fetch(acct.clone())), vec![7; 32]).unwrap();
    assert!(fresh.list_vaults().is_err(), "nothing to answer with");
    fresh.vault_rows_load(kept.clone()).unwrap();
    assert_eq!(fresh.list_vaults().unwrap(), online);
    assert!(
        fresh.vault_rows_export().unwrap().is_none(),
        "not the server's answer"
    );
    // A vault this device never pulled is not shown as an empty one.
    let e = fresh.pull_items(v.id.clone(), 0).unwrap_err();
    assert!(e.to_string().contains("network"), "{e}");
    assert!(
        fresh
            .pull_items(v.id, 4)
            .unwrap()
            .contains(r#""revision":4"#)
    );

    let other = PassSession::with_master_key(Arc::new(Fetch(acct)), vec![8; 32]).unwrap();
    assert!(
        other.vault_rows_load(kept).is_err(),
        "another account's rows"
    );
    assert!(other.list_vaults().is_err());
}

/// The session ended; the person signs in again with the password: the key the device kept opens, no 12 words.
#[test]
fn a_new_sign_in_takes_the_kept_key() {
    let master = MasterKey::from_bytes([7; 32]);
    let sealed = persist::seal_master(ACCOUNT_PW, &master).unwrap();
    let old = persist::seal_master("the password before", &master).unwrap();
    let by_secret = persist::seal_master_secret(&[3; 32], &master).unwrap();
    let signed_in = |right: bool| {
        let s = PassSession::signed_out(Arc::new(Fetch(Account::new(right))));
        assert!(
            s.unlock_sealed(sealed.clone(), ACCOUNT_PW.into(), true)
                .is_err(),
            "not signed in"
        );
        let r = s.sign_in(EMAIL.into(), ACCOUNT_PW.into()).unwrap();
        assert_eq!(r, SignInResult::SignedIn);
        s
    };

    let s = signed_in(true);
    let e = s.unlock_sealed(old, ACCOUNT_PW.into(), true).unwrap_err();
    assert_eq!(
        e.to_string(),
        "wrong_password",
        "changed elsewhere: the old blob does not open"
    );
    s.unlock_sealed(sealed.clone(), ACCOUNT_PW.into(), true)
        .unwrap();
    assert!(s.is_unlocked());
    let token = persist::open_session(&master, "dev-1", &s.seal_session("dev-1".into()).unwrap());
    assert_eq!(
        token.unwrap(),
        "token-2",
        "the new session, not the ended one"
    );

    let s = signed_in(true);
    s.unlock_sealed_secret(by_secret.clone(), vec![3; 32], true)
        .unwrap();
    assert!(s.is_unlocked());

    // The account does not know this key: nothing opens, so nothing is ever written under it.
    let s = signed_in(false);
    let e = s
        .unlock_sealed_secret(by_secret, vec![3; 32], true)
        .unwrap_err();
    assert_eq!(e.to_string(), "wrong_words");
    assert!(!s.is_unlocked());
}
