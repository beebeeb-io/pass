//! "Turn on sync" sign-in on a local session: the local vault stays unlocked and unchanged, 2FA needs a
//! second call, a wrong password changes nothing. The fake server runs core's own OPAQUE server half.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use beebeeb_core::opaque_protocol as op;
use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

const EMAIL: &str = "anna@example.eu";
const ACCOUNT_PW: &str = "a long fresh password 4711";
const LOCAL_PW: &str = "correct horse battery staple";
const CODE: &str = "123456";

fn b64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, v)| n | (*v as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unb64(s: &str) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    } as u32;
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::new();
    for c in s.chunks(4) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, v)| n | val(*v) << (18 - 6 * i));
        for i in 0..c.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    out
}

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

impl LocalStorage for Mem {
    fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError> {
        Ok(self.0.lock().unwrap().get(&name).cloned())
    }
    fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError> {
        self.0.lock().unwrap().insert(name, bytes);
        Ok(())
    }
    fn remove(&self, name: String) -> Result<(), PassFfiError> {
        self.0.lock().unwrap().remove(&name);
        Ok(())
    }
    fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect())
    }
    fn folder(&self) -> Option<String> {
        None
    }
}

struct Host {
    setup: Vec<u8>,
    file: Vec<u8>,
    second_factor: bool,
    login_state: Mutex<Option<Vec<u8>>>,
}

impl Host {
    fn new(second_factor: bool) -> Arc<Self> {
        let setup = op::create_server_setup();
        let start = op::client_registration_start(ACCOUNT_PW.as_bytes()).unwrap();
        let resp = op::server_registration_start(&setup, &start.message, EMAIL.as_bytes()).unwrap();
        let up =
            op::client_registration_finish(&start.state, ACCOUNT_PW.as_bytes(), &resp).unwrap();
        Arc::new(Self {
            setup,
            file: op::server_registration_finish(&up).unwrap(),
            second_factor,
            login_state: Mutex::new(None),
        })
    }

    fn handle(&self, path: &str, body: Option<String>) -> (u16, String) {
        let b: Value = body
            .map(|b| serde_json::from_str(&b).unwrap())
            .unwrap_or(Value::Null);
        let ok = |v: Value| (200, v.to_string());
        match path {
            "/v1/opaque/login-start" => {
                let r = op::server_login_start(
                    &self.setup,
                    &self.file,
                    &unb64(b["client_message"].as_str().unwrap()),
                    EMAIL.as_bytes(),
                )
                .unwrap();
                *self.login_state.lock().unwrap() = Some(r.state);
                ok(
                    json!({"server_message": b64(&r.message), "server_state": "st", "ksf_version": 1}),
                )
            }
            "/v1/opaque/login-finish" => {
                let st = self.login_state.lock().unwrap().take().unwrap();
                if op::server_login_finish(&st, &unb64(b["client_message"].as_str().unwrap()))
                    .is_err()
                {
                    return (401, json!({"error": "invalid_credentials"}).to_string());
                }
                if self.second_factor {
                    ok(json!({"requires_2fa": true, "partial_token": "partial"}))
                } else {
                    ok(json!({"session_token": "sess-1"}))
                }
            }
            "/v1/auth/2fa/verify" => {
                if b["partial_token"] == "partial" && b["code"] == CODE {
                    ok(json!({"session_token": "sess-1"}))
                } else {
                    (401, json!({"error": "invalid_code"}).to_string())
                }
            }
            other => panic!("unexpected call {other}"),
        }
    }
}

struct Fetch(Arc<Host>);

impl HttpFetch for Fetch {
    fn request(
        &self,
        _m: String,
        p: String,
        b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        let (status, body) = self.0.handle(&p, b);
        Ok(HttpReply { status, body })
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
        p: String,
        _b: Option<Vec<u8>>,
        _t: Option<String>,
        _c: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Err(FetchError::Network {
            message: format!("unexpected bytes call {p}"),
        })
    }
}

fn local(second_factor: bool) -> (Arc<PassSession>, Arc<Mem>) {
    let st = Arc::new(Mem::default());
    let s = PassSession::local_create(
        st.clone(),
        Arc::new(Fetch(Host::new(second_factor))),
        LOCAL_PW.into(),
        1,
    )
    .unwrap();
    (s, st)
}

fn snapshot(st: &Mem) -> BTreeMap<String, Vec<u8>> {
    st.0.lock().unwrap().clone()
}

#[test]
fn local_session_signs_in_and_stays_unlocked() {
    let (s, st) = local(false);
    let vaults = s.list_vaults().unwrap();
    let before = snapshot(&st);
    assert!(!s.is_signed_in());
    assert_eq!(
        s.upgrade_sign_in(EMAIL.into(), ACCOUNT_PW.into()).unwrap(),
        SignInResult::SignedIn
    );
    assert!(s.is_signed_in() && s.is_unlocked());
    assert_eq!(s.list_vaults().unwrap(), vaults);
    assert_eq!(snapshot(&st), before);
}

#[test]
fn second_factor_needs_the_second_call() {
    let (s, _st) = local(true);
    assert_eq!(
        s.upgrade_sign_in(EMAIL.into(), ACCOUNT_PW.into()).unwrap(),
        SignInResult::SecondFactor
    );
    assert!(!s.is_signed_in() && s.is_unlocked());
    assert!(s.upgrade_verify_second_factor("000000".into()).is_err());
    assert!(!s.is_signed_in() && s.is_unlocked());
    assert_eq!(
        s.upgrade_verify_second_factor(CODE.into()).unwrap(),
        SignInResult::SignedIn
    );
    assert!(s.is_signed_in() && s.is_unlocked());
}

#[test]
fn wrong_password_leaves_the_local_vault_open_and_unchanged() {
    let (s, st) = local(false);
    let vaults = s.list_vaults().unwrap();
    let before = snapshot(&st);
    assert!(
        s.upgrade_sign_in(EMAIL.into(), "not the password at all".into())
            .is_err()
    );
    assert!(!s.is_signed_in() && s.is_unlocked());
    assert_eq!(s.list_vaults().unwrap(), vaults);
    assert_eq!(snapshot(&st), before);
}

#[test]
fn account_session_refuses_upgrade_sign_in() {
    let s = PassSession::signed_out(Arc::new(Fetch(Host::new(false))));
    assert_eq!(
        s.upgrade_sign_in(EMAIL.into(), ACCOUNT_PW.into())
            .unwrap_err()
            .to_string(),
        "not_local"
    );
}
