//! master-key-naming-28: first sign-in with the 12 words proves the key against the account before any
//! key is installed. Fake server; the words are the public BIP39 test vector, the account's key is random.
use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use beebeeb_core::opaque::compute_recovery_check;
use beebeeb_core::recovery::generate_recovery_phrase;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::{PassError, TransportError};

const FAKE: &str =
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Key binding present; the key-proof finish is refused (401).
    ProofRefuses,
    /// Old account: no key binding; the stored recovery check decides.
    NoBinding,
    /// The first key-proof finish is refused (expired challenge / dead session), the next one accepted.
    ExpiredOnce,
}

#[derive(Clone)]
struct Fake {
    mode: Mode,
    stored_check: [u8; 32],
    calls: Rc<RefCell<Vec<(String, String)>>>,
}

impl Fake {
    fn new(mode: Mode, real: &beebeeb_core::kdf::MasterKey) -> Self {
        Fake {
            mode,
            stored_check: *compute_recovery_check(real),
            calls: Default::default(),
        }
    }
    fn count(&self, path: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|(_, p)| p == path)
            .count()
    }
    fn writes_other_than_proof(&self) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|(m, p)| m != "GET" && !p.starts_with("/v1/auth/"))
            .count()
    }
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.calls.borrow_mut().push((method.into(), path.into()));
        let enc = |b: [u8; 32]| base64::engine::general_purpose::STANDARD_NO_PAD.encode(b);
        Ok(match (self.mode, path) {
            (Mode::ProofRefuses, "/v1/auth/key-proof/start") => (
                200,
                serde_json::json!({
                    "session_id": uuid::Uuid::from_u128(1).to_string(),
                    "account_id": uuid::Uuid::from_u128(2).to_string(),
                    "nonce": enc([3; 32]),
                    "server_public_key": enc([9; 32]),
                })
                .to_string(),
            ),
            (Mode::ProofRefuses, "/v1/auth/key-proof/finish") => (401, "{}".into()),
            (Mode::ExpiredOnce, "/v1/auth/key-proof/start") => (
                200,
                serde_json::json!({
                    "session_id": uuid::Uuid::from_u128(1).to_string(),
                    "account_id": uuid::Uuid::from_u128(2).to_string(),
                    // a fresh challenge per start
                    "nonce": enc([self.count("/v1/auth/key-proof/start") as u8; 32]),
                    "server_public_key": enc([9; 32]),
                })
                .to_string(),
            ),
            (Mode::ExpiredOnce, "/v1/auth/key-proof/finish") => {
                if self.count("/v1/auth/key-proof/finish") == 1 {
                    (401, "{}".into())
                } else {
                    (200, "{}".into())
                }
            }
            (Mode::NoBinding, "/v1/auth/key-proof/start") => (
                409,
                r#"{"code":"key_binding_missing","message":"no key binding"}"#.into(),
            ),
            (_, "/v1/auth/verify-recovery-check") => {
                let b: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
                let got = base64::engine::general_purpose::STANDARD
                    .decode(b["recovery_check"].as_str().unwrap())
                    .unwrap();
                if got == self.stored_check {
                    (200, r#"{"valid":true}"#.into())
                } else {
                    (400, r#"{"error":"invalid_recovery_phrase"}"#.into())
                }
            }
            (_, "/v1/auth/recover-with-phrase-start") => {
                let b: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
                assert_eq!(b["email"], "a@b.nl");
                let got = base64::engine::general_purpose::STANDARD
                    .decode(b["recovery_check"].as_str().unwrap())
                    .unwrap();
                if got == self.stored_check {
                    (200, r#"{"recovery_token":"t"}"#.into())
                } else {
                    (400, r#"{"error":"invalid_recovery_phrase"}"#.into())
                }
            }
            _ => (404, "{}".into()),
        })
    }
}

fn session(f: &Fake) -> AuthSession<Fake> {
    let mut a = AuthSession::new(f.clone());
    a.adopt_session("tok");
    a
}

fn assert_refused_and_empty(f: &Fake, a: &AuthSession<Fake>, r: Result<(), PassError>) {
    assert_refused_with(f, a, r, "wrong_words");
}

fn assert_refused_with(f: &Fake, a: &AuthSession<Fake>, r: Result<(), PassError>, code: &str) {
    assert!(
        matches!(&r, Err(PassError::Auth(c)) if c == code),
        "not refused as {code}: {r:?}"
    );
    assert!(!a.is_unlocked(), "a key was installed");
    assert!(a.master_key().is_none());
    assert!(a.pass_root().is_err());
    assert_eq!(f.writes_other_than_proof(), 0, "something was written");
}

#[test]
fn fake_phrase_refused_when_the_key_proof_refuses() {
    let (_p, real) = generate_recovery_phrase().unwrap();
    let f = Fake::new(Mode::ProofRefuses, &real);
    let mut a = session(&f);
    let r = block_on(a.unlock_with_phrase_proved(FAKE));
    assert_refused_and_empty(&f, &a, r);
}

#[test]
fn fake_phrase_refused_for_an_account_without_key_binding() {
    let (_p, real) = generate_recovery_phrase().unwrap();
    let f = Fake::new(Mode::NoBinding, &real);
    let mut a = session(&f);
    let r = block_on(a.unlock_with_phrase_proved(FAKE));
    // No binding and no way to tell: a distinct code, never wrong_words.
    assert_refused_with(&f, &a, r, "key_binding_missing");
}

#[test]
fn right_phrase_unlocks_for_an_account_without_key_binding() {
    let (phrase, real) = generate_recovery_phrase().unwrap();
    let f = Fake::new(Mode::NoBinding, &real);
    let mut a = session(&f);
    block_on(a.unlock_with_phrase_proved(&phrase)).unwrap();
    assert!(a.is_unlocked());
    assert_eq!(a.master_key().unwrap().to_bytes(), real.to_bytes());
    assert_eq!(f.writes_other_than_proof(), 0);
}

#[test]
fn a_server_error_installs_nothing() {
    let (phrase, real) = generate_recovery_phrase().unwrap();
    let _ = real;
    struct Down;
    impl HttpDriver for Down {
        async fn request(
            &self,
            _: &str,
            _: &str,
            _: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            Err(TransportError::Network("offline".into()))
        }
    }
    let mut a = AuthSession::new(Down);
    a.adopt_session("tok");
    assert!(block_on(a.unlock_with_phrase_proved(&phrase)).is_err());
    assert!(!a.is_unlocked());
}

/// Item 8: a 401 on finish can be an expired challenge or a dead session; the proof retries once with a
/// fresh challenge, and a right phrase then unlocks.
#[test]
fn a_401_on_finish_retries_once_with_a_fresh_challenge_and_then_unlocks() {
    let (phrase, real) = generate_recovery_phrase().unwrap();
    let f = Fake::new(Mode::ExpiredOnce, &real);
    let mut a = session(&f);
    block_on(a.unlock_with_phrase_proved(&phrase)).unwrap();
    assert!(a.is_unlocked());
    assert_eq!(
        f.count("/v1/auth/key-proof/start"),
        2,
        "a fresh challenge was not requested"
    );
    assert_eq!(f.count("/v1/auth/key-proof/finish"), 2);
    assert_eq!(f.count("/v1/auth/verify-recovery-check"), 0);
    assert_eq!(f.writes_other_than_proof(), 0);
}

/// The retry is once only: a second 401 is the wrong key.
#[test]
fn a_second_401_is_refused_after_exactly_one_retry() {
    let (_p, real) = generate_recovery_phrase().unwrap();
    let f = Fake::new(Mode::ProofRefuses, &real);
    let mut a = session(&f);
    let r = block_on(a.unlock_with_phrase_proved(FAKE));
    assert_refused_and_empty(&f, &a, r);
    assert_eq!(f.count("/v1/auth/key-proof/start"), 2);
    assert_eq!(f.count("/v1/auth/key-proof/finish"), 2);
}

/// Documents the bug the proof closes: the unproved unlock installs a fake phrase's key.
#[test]
fn unproved_unlock_installs_a_fake_key_which_is_why_first_sign_in_must_not_use_it() {
    let (_p, real) = generate_recovery_phrase().unwrap();
    let f = Fake::new(Mode::ProofRefuses, &real);
    let mut a = session(&f);
    a.unlock_with_recovery_phrase(FAKE).unwrap();
    assert!(a.is_unlocked());
}

/// c3: the proof without a session (restore paths): fake words are refused, right words pass, and
/// nothing but the check is sent.
#[test]
fn prove_phrase_for_email_refuses_fake_words_and_accepts_the_real_ones() {
    use beebeeb_pass::auth::prove_phrase_for_email;
    let (phrase, real) = generate_recovery_phrase().unwrap();
    let f = Fake::new(Mode::NoBinding, &real);
    let r = block_on(prove_phrase_for_email(&f, " A@B.nl ", FAKE));
    assert!(matches!(r, Err(PassError::Auth(c)) if c == "wrong_words"));
    block_on(prove_phrase_for_email(&f, "a@b.nl", &phrase)).unwrap();
    assert!(
        f.calls
            .borrow()
            .iter()
            .all(|(m, p)| m == "POST" && p == "/v1/auth/recover-with-phrase-start")
    );
}
