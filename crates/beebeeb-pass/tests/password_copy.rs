//! Password copy (keys at stake): a fake server with a stored copy, a counter, a password and the key-proof
//! fallback (recovery check). The fake's "server" never sees a password or key in the clear.
use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::opaque::compute_recovery_check;
use beebeeb_core::opaque_protocol as op;
use beebeeb_core::password_wrap::{PasswordWrap, open_master_key, wrap_master_key};
use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::password_copy::{change_password, ensure_password_copy, open_password_copy};

const ACCOUNT: &str = "0b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d11";
const OLD: &str = "old password for the test 1";
const NEW: &str = "new password for the test 2";

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

struct Server {
    master: [u8; 32],
    setup: Vec<u8>,
    username: Vec<u8>,
    password_file: Vec<u8>,
    login_state: Option<Vec<u8>>,
    counter: i64,
    stored: Option<Vec<u8>>,
    /// The blob is released (a fresh password sign-in).
    release: bool,
    /// The last answer of change-password-finish never arrives (the password did change).
    drop_finish_answer: bool,
    issued: Vec<String>,
    used: Vec<String>,
    /// Writes seen: PUT password-wrap and change-password-finish.
    writes: Vec<String>,
    sign_out_others: Option<bool>,
    token: Option<String>,
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Server>>);

impl Fake {
    fn new(master: &MasterKey, password: &str) -> Self {
        let setup = op::create_server_setup();
        let username = b"anna@beebeeb.io".to_vec();
        let start = op::client_registration_start(password.as_bytes()).unwrap();
        let resp = op::server_registration_start(&setup, &start.message, &username).unwrap();
        let upload =
            op::client_registration_finish(&start.state, password.as_bytes(), &resp).unwrap();
        Fake(Rc::new(RefCell::new(Server {
            master: *master.to_bytes(),
            password_file: op::server_registration_finish(&upload).unwrap(),
            setup,
            username,
            login_state: None,
            counter: 0,
            stored: None,
            release: true,
            drop_finish_answer: false,
            issued: vec![],
            used: vec![],
            writes: vec![],
            sign_out_others: None,
            token: None,
        })))
    }
    fn s(&self) -> std::cell::RefMut<'_, Server> {
        self.0.borrow_mut()
    }
}

fn json(v: serde_json::Value) -> String {
    v.to_string()
}

fn field(body: &serde_json::Value, f: &str) -> Vec<u8> {
    B64.decode(body[f].as_str().unwrap()).unwrap()
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.request_with_headers(method, path, body, &[]).await
    }

    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        let body: serde_json::Value = body
            .and_then(|b| serde_json::from_str(&b).ok())
            .unwrap_or_default();
        let mut s = self.s();
        // A confirm token is single use and must have been issued by a step-up.
        let mut gated = false;
        if let Some((_, t)) = headers.iter().find(|(k, _)| *k == "X-Confirm-Token") {
            gated = s.issued.iter().any(|i| i == t) && !s.used.iter().any(|u| u == t);
            s.used.push(t.to_string());
        }
        let forbidden = || {
            (
                403,
                json(serde_json::json!({ "code": "confirmation_required" })),
            )
        };
        Ok(match (method, path) {
            ("GET", "/v1/auth/me") => (
                200,
                json(serde_json::json!({ "user_id": ACCOUNT.to_uppercase() })),
            ),
            ("GET", "/v1/auth/password-wrap") => {
                let mut v = serde_json::json!({
                    "stored": s.stored.is_some(),
                    "password_counter": s.counter,
                });
                if let (Some(b), true) = (&s.stored, s.release) {
                    v["password_wrap"] = B64.encode(b).into();
                }
                (200, json(v))
            }
            ("PUT", "/v1/auth/password-wrap") if gated => {
                s.writes.push("put".into());
                if body["password_counter"].as_i64() != Some(s.counter) {
                    (
                        409,
                        json(serde_json::json!({ "code": "password_wrap_stale" })),
                    )
                } else {
                    s.stored = Some(field(&body, "password_wrap"));
                    (204, String::new())
                }
            }
            ("PUT", "/v1/auth/password-wrap") => forbidden(),
            ("POST", "/v1/auth/confirm-opaque-start") => {
                let msg = field(&body, "client_message");
                let st =
                    op::server_login_start(&s.setup, &s.password_file, &msg, &s.username).unwrap();
                s.login_state = Some(st.state);
                (
                    200,
                    json(serde_json::json!({
                        "server_message": B64.encode(&st.message), "server_state": "st", "ksf_version": 1
                    })),
                )
            }
            ("POST", "/v1/auth/confirm-opaque-finish") => {
                let fin = field(&body, "client_message");
                match op::server_login_finish(&s.login_state.take().unwrap(), &fin) {
                    Ok(_) => {
                        let t = format!("tok{}", s.issued.len());
                        s.issued.push(t.clone());
                        (
                            200,
                            json(serde_json::json!({ "confirmation_token": t, "expires_at": "x" })),
                        )
                    }
                    Err(_) => (401, json(serde_json::json!({ "error": "invalid" }))),
                }
            }
            ("POST", "/v1/auth/change-password-start") if gated => {
                let msg = field(&body, "client_message");
                let resp = op::server_registration_start(&s.setup, &msg, &s.username).unwrap();
                (
                    200,
                    json(serde_json::json!({ "server_message": B64.encode(&resp) })),
                )
            }
            ("POST", "/v1/auth/change-password-finish") if gated => {
                s.writes.push("finish".into());
                s.password_file =
                    op::server_registration_finish(&field(&body, "client_message")).unwrap();
                s.stored = Some(field(&body, "password_wrap"));
                s.counter += 1;
                s.sign_out_others = body["sign_out_others"].as_bool();
                if s.drop_finish_answer {
                    return Err(TransportError::Network("connection lost".into()));
                }
                (
                    200,
                    json(serde_json::json!({ "session_token": "new-session" })),
                )
            }
            ("POST", "/v1/auth/change-password-start" | "/v1/auth/change-password-finish") => {
                forbidden()
            }
            // The key proof is answered through the recovery-check fallback.
            ("POST", "/v1/auth/key-proof/start") => {
                (409, r#"{"code":"key_binding_missing"}"#.into())
            }
            ("POST", "/v1/auth/verify-recovery-check") => {
                let want = compute_recovery_check(&MasterKey::from_bytes(s.master));
                if field(&body, "recovery_check") == *want {
                    (200, r#"{"valid":true}"#.into())
                } else {
                    (400, r#"{"error":"invalid_recovery_phrase"}"#.into())
                }
            }
            ("GET", "/v1/onboarding") => (200, "{}".into()),
            _ => (404, "{}".into()),
        })
    }

    fn set_session_token(&self, t: Option<&str>) {
        self.s().token = t.map(String::from);
    }
}

fn unlocked(f: &Fake, master: &MasterKey) -> AuthSession<Fake> {
    let mut a = AuthSession::new(f.clone());
    a.adopt_session("tok");
    a.unlock(master).unwrap();
    a
}

fn signed_in_locked(f: &Fake) -> AuthSession<Fake> {
    let mut a = AuthSession::new(f.clone());
    a.adopt_session("tok");
    a
}

fn put_copy(f: &Fake, master: &MasterKey, password: &str) {
    f.s().stored = Some(
        wrap_master_key(master, password, ACCOUNT)
            .unwrap()
            .to_bytes(),
    );
}

#[test]
fn open_installs_only_a_copy_that_opens_and_proves() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    put_copy(&f, &master, OLD);
    // wrong password: false, nothing installed, still signed in
    let mut a = signed_in_locked(&f);
    assert!(!block_on(open_password_copy(&mut a, "not the password")).unwrap());
    assert!(!a.is_unlocked() && a.is_signed_in());
    // right password
    assert!(block_on(open_password_copy(&mut a, OLD)).unwrap());
    assert!(a.is_unlocked());
    assert_eq!(a.master_key().unwrap().to_bytes(), master.to_bytes());
}

#[test]
fn no_copy_or_an_older_server_answers_false() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    let mut a = signed_in_locked(&f);
    assert!(!block_on(open_password_copy(&mut a, OLD)).unwrap());
    // blob not released (not a fresh sign-in)
    put_copy(&f, &master, OLD);
    f.s().release = false;
    assert!(!block_on(open_password_copy(&mut a, OLD)).unwrap());
    assert!(!a.is_unlocked());
    // older server: every route 404s
    struct Old;
    impl HttpDriver for Old {
        async fn request(
            &self,
            _: &str,
            _: &str,
            _: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            Ok((404, "{}".into()))
        }
    }
    let mut b = AuthSession::new(Old);
    b.adopt_session("tok");
    assert!(!block_on(open_password_copy(&mut b, OLD)).unwrap());
    assert!(!b.is_unlocked());
}

#[test]
fn a_copy_of_another_accounts_key_is_refused() {
    let account_key = MasterKey::from_bytes([7; 32]);
    let other_key = MasterKey::from_bytes([8; 32]);
    let f = Fake::new(&account_key, OLD);
    // Sealed correctly under the right password and account id, but it holds a key that is not the account's.
    put_copy(&f, &other_key, OLD);
    let mut a = signed_in_locked(&f);
    assert!(!block_on(open_password_copy(&mut a, OLD)).unwrap());
    assert!(!a.is_unlocked());
    assert!(a.master_key().is_none());
    assert!(f.s().writes.is_empty());
}

#[test]
fn ensure_with_a_password_that_is_not_the_accounts_writes_nothing() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    let a = unlocked(&f, &master);
    // A local unlock may have used an old password: the step-up refuses it, so nothing is sealed or sent.
    assert!(block_on(ensure_password_copy(&a, "an old local password")).is_err());
    assert!(f.s().writes.is_empty());
    assert!(f.s().stored.is_none());
}

#[test]
fn ensure_puts_a_copy_that_opens_with_the_account_password() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    let a = unlocked(&f, &master);
    block_on(ensure_password_copy(&a, OLD)).unwrap();
    let blob = f.s().stored.clone().expect("a copy was put");
    let wrap = PasswordWrap::from_bytes(&blob).unwrap();
    assert_eq!(
        open_master_key(&wrap, OLD, ACCOUNT).unwrap().to_bytes(),
        master.to_bytes()
    );
    assert!(open_master_key(&wrap, NEW, ACCOUNT).is_err());
    // A second call finds a current copy and does nothing.
    let puts = f.s().writes.len();
    block_on(ensure_password_copy(&a, OLD)).unwrap();
    assert_eq!(f.s().writes.len(), puts);
}

#[test]
fn ensure_takes_a_409_as_not_an_error() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    let a = unlocked(&f, &master);
    // The counter moves between the read and the write: the fake answers 409 password_wrap_stale.
    struct Race(Fake);
    impl HttpDriver for Race {
        async fn request(
            &self,
            m: &str,
            p: &str,
            b: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            let out = self.0.request(m, p, b).await;
            if p == "/v1/auth/password-wrap" && m == "GET" {
                self.0.s().counter += 1;
            }
            out
        }
        async fn request_with_headers(
            &self,
            m: &str,
            p: &str,
            b: Option<String>,
            h: &[(&str, &str)],
        ) -> Result<(u16, String), TransportError> {
            self.0.request_with_headers(m, p, b, h).await
        }
    }
    let mut r = AuthSession::new(Race(f.clone()));
    r.adopt_session("tok");
    r.unlock(&master).unwrap();
    drop(a);
    block_on(ensure_password_copy(&r, OLD)).unwrap();
    assert!(f.s().stored.is_none());
}

#[test]
fn ensure_does_nothing_when_the_server_has_a_current_copy() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    put_copy(&f, &master, OLD);
    let a = unlocked(&f, &master);
    block_on(ensure_password_copy(&a, OLD)).unwrap();
    assert!(f.s().writes.is_empty());
}

#[test]
fn change_with_a_wrong_current_password_changes_nothing() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    put_copy(&f, &master, OLD);
    let before = f.s().stored.clone();
    let mut a = unlocked(&f, &master);
    assert!(
        block_on(change_password(
            &mut a,
            "wrong current password",
            NEW,
            false
        ))
        .is_err()
    );
    assert!(f.s().writes.is_empty());
    assert_eq!(f.s().stored, before);
    assert_eq!(f.s().counter, 0);
    assert_eq!(f.s().token.as_deref(), Some("tok"));
    assert_eq!(a.session_token(), Some("tok"));
}

#[test]
fn after_a_change_the_blob_and_the_server_copy_open_with_the_new_password_only() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    put_copy(&f, &master, OLD);
    let mut a = unlocked(&f, &master);
    let (blob, others_ended) = block_on(change_password(&mut a, OLD, NEW, true)).unwrap();
    // The fake server does not say whether the other sessions ended.
    assert_eq!(others_ended, None);
    // This device's own blob: the `sealed` form that unlock_sealed opens, not the server's wrap.
    assert!(PasswordWrap::from_bytes(&blob).is_err());
    assert_eq!(
        beebeeb_pass::persist::open_master(&blob, NEW)
            .unwrap()
            .to_bytes(),
        master.to_bytes()
    );
    assert!(beebeeb_pass::persist::open_master(&blob, OLD).is_err());
    let sealed = beebeeb_pass::password_copy::seal_unlocked(&a, NEW).unwrap();
    assert_eq!(
        beebeeb_pass::persist::open_master(&sealed, NEW)
            .unwrap()
            .to_bytes(),
        master.to_bytes()
    );
    // The server's copy, from the same request.
    let server = PasswordWrap::from_bytes(&f.s().stored.clone().unwrap()).unwrap();
    assert_eq!(
        open_master_key(&server, NEW, ACCOUNT).unwrap().to_bytes(),
        master.to_bytes()
    );
    assert!(open_master_key(&server, OLD, ACCOUNT).is_err());
    assert_eq!(f.s().sign_out_others, Some(true));
    // The new session token is adopted inside; the host got only the blob.
    assert_eq!(a.session_token(), Some("new-session"));
    assert_eq!(f.s().token.as_deref(), Some("new-session"));
    // A new device signing in with the new password opens the vault through the copy.
    let mut b = signed_in_locked(&f);
    assert!(!block_on(open_password_copy(&mut b, OLD)).unwrap());
    assert!(block_on(open_password_copy(&mut b, NEW)).unwrap());
    assert_eq!(b.master_key().unwrap().to_bytes(), master.to_bytes());
}

#[test]
fn a_last_answer_that_never_arrives_leaves_the_new_password_opening_through_the_server_copy() {
    let master = MasterKey::from_bytes([7; 32]);
    let f = Fake::new(&master, OLD);
    put_copy(&f, &master, OLD);
    f.s().drop_finish_answer = true;
    let mut a = unlocked(&f, &master);
    // The server applied the change, the device never heard back: an error, the old token stays.
    assert!(block_on(change_password(&mut a, OLD, NEW, false)).is_err());
    assert_eq!(a.session_token(), Some("tok"));
    // The device (or another) opens with the new password through the server copy, not with the old one.
    let mut b = signed_in_locked(&f);
    assert!(!block_on(open_password_copy(&mut b, OLD)).unwrap());
    assert!(block_on(open_password_copy(&mut b, NEW)).unwrap());
    assert_eq!(b.master_key().unwrap().to_bytes(), master.to_bytes());
}
