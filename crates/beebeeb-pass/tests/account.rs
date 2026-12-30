//! Sign-up, recovery and step-up against a fake server that runs core's own OPAQUE server half.

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine;
use beebeeb_core::opaque_protocol as op;
use beebeeb_pass::TransportError;
use beebeeb_pass::account::{
    DeleteOptions, SignUp, recover_finish, recover_start, request_delete_named,
    request_delete_with, step_up_with,
};
use beebeeb_pass::http::HttpDriver;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}
fn unb64(v: &Value) -> Vec<u8> {
    b64().decode(v.as_str().unwrap()).unwrap()
}

const EMAIL: &str = "anna@example.eu";
const GOOD_CODE: &str = "12345678";
const PW: &str = "a long fresh password 4711";
const PAD: &str = "00000000000000000000000000000000001";
const BREACHED: &str = "correct horse battery staple";

struct Server {
    setup: Vec<u8>,
    token: Option<String>,
    password_file: Option<Vec<u8>>,
    recovery_check: Option<String>,
    login_state: Option<Vec<u8>>,
    reg_email: String,
    calls: Vec<String>,
    breach_prefixes: Vec<String>,
    /// The store named in a store-billing refusal of the delete request: `google` or `apple`.
    delete_store: &'static str,
}

#[derive(Clone)]
struct Fake {
    s: Rc<RefCell<Server>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            s: Rc::new(RefCell::new(Server {
                setup: op::create_server_setup(),
                token: None,
                password_file: None,
                recovery_check: None,
                login_state: None,
                reg_email: String::new(),
                calls: vec![],
                breach_prefixes: vec![],
                delete_store: "google",
            })),
        }
    }
    fn called(&self, path: &str) -> bool {
        self.s.borrow().calls.iter().any(|c| c == path)
    }
}

fn sha1_hex(pw: &str) -> String {
    Sha1::digest(pw.as_bytes())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let mut s = self.s.borrow_mut();
        s.calls.push(path.to_string());
        let b: Value = body
            .as_deref()
            .map(|b| serde_json::from_str(b).unwrap())
            .unwrap_or(Value::Null);
        let ok = |v: Value| Ok((200, v.to_string()));
        let no = |st: u16, code: &str| Ok((st, json!({ "error": code }).to_string()));
        if let Some(prefix) = path.strip_prefix("/v1/auth/pwned-range/") {
            assert_eq!(method, "GET");
            s.breach_prefixes.push(prefix.to_string());
            let h = sha1_hex(BREACHED);
            let text = if prefix == &h[..5] {
                format!("{}:9\n{PAD}:1\n", &h[5..])
            } else {
                format!("{PAD}:1\n")
            };
            return Ok((200, text));
        }
        match path {
            "/v1/onboarding" => ok(json!({ "policy": {
                "password": { "min_length": 12, "breach_check": { "endpoint": "/api/v1/auth/pwned-range/{prefix}", "fail_open": false } },
                "recovery_phrase": { "verify_word_count": 3 },
                "email_code": { "length": 8, "ttl_seconds": 900, "resend_after_seconds": 60 },
                "terms": { "version": "2026-10" }
            }})),
            "/v1/auth/signup/email-start" => Ok((202, "{}".into())),
            "/v1/auth/signup/email-verify" => {
                if b["code"] == GOOD_CODE {
                    ok(json!({ "signup_ticket": "tkt" }))
                } else {
                    no(400, "invalid_code")
                }
            }
            "/v1/opaque/register-start" => {
                assert_eq!(b["signup_ticket"], "tkt");
                s.reg_email = b["email"].as_str().unwrap().to_string();
                let m = op::server_registration_start(
                    &s.setup,
                    &unb64(&b["client_message"]),
                    s.reg_email.as_bytes(),
                )
                .unwrap();
                ok(json!({ "server_message": b64().encode(m) }))
            }
            "/v1/opaque/register-finish" => {
                s.password_file =
                    Some(op::server_registration_finish(&unb64(&b["client_message"])).unwrap());
                s.recovery_check = Some(b["recovery_check"].as_str().unwrap().to_string());
                s.token = Some("sess-1".into());
                ok(json!({ "user_id": "u1", "session_token": "sess-1" }))
            }
            "/v1/account/terms-acceptance" => {
                assert_eq!(b["version"], "2026-10");
                ok(json!({}))
            }
            "/v1/auth/recover-with-phrase-start" => {
                if Some(b["recovery_check"].as_str().unwrap().to_string()) == s.recovery_check {
                    ok(json!({ "recovery_token": "rt" }))
                } else {
                    no(401, "invalid_recovery")
                }
            }
            "/v1/auth/recover-opaque-register" => {
                assert_eq!(b["recovery_token"], "rt");
                let m = op::server_registration_start(
                    &s.setup,
                    &unb64(&b["client_message"]),
                    EMAIL.as_bytes(),
                )
                .unwrap();
                ok(json!({ "server_message": b64().encode(m) }))
            }
            "/v1/auth/recover-with-phrase-finalize" => {
                s.password_file = Some(
                    op::server_registration_finish(&unb64(&b["opaque_registration"])).unwrap(),
                );
                s.token = Some("sess-2".into());
                ok(json!({ "session_token": "sess-2" }))
            }
            "/v1/auth/confirm-opaque-start" => {
                let file = s.password_file.clone().unwrap();
                let r = op::server_login_start(
                    &s.setup,
                    &file,
                    &unb64(&b["client_message"]),
                    EMAIL.as_bytes(),
                )
                .unwrap();
                s.login_state = Some(r.state.clone());
                ok(
                    json!({ "server_message": b64().encode(r.message), "server_state": "st", "ksf_version": 1 }),
                )
            }
            "/v1/auth/confirm-opaque-finish" => {
                let st = s.login_state.take().unwrap();
                match op::server_login_finish(&st, &unb64(&b["client_message"])) {
                    Ok(_) => ok(json!({ "confirmation_token": "confirm-xyz", "expires_at": 0 })),
                    Err(_) => no(401, "invalid_credentials"),
                }
            }
            "/v1/auth/account/delete-request" => {
                assert_eq!(method, "POST");
                if b["store_renewal_known"] == true {
                    ok(json!({ "link_expires_at": "2030-01-01T00:00:00Z" }))
                } else {
                    let err = if s.delete_store == "google" {
                        "managed_by_google"
                    } else {
                        "managed_by_apple"
                    };
                    Ok((
                        409,
                        json!({
                            "error": err,
                            "code": "delete_subscription_active",
                            "store_subscription_active": true,
                            "can_continue": true
                        })
                        .to_string(),
                    ))
                }
            }
            other => panic!("unexpected call {method} {other}"),
        }
    }
    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        assert!(headers.contains(&("X-Confirm-Token", "tok")), "{headers:?}");
        self.request(method, path, body).await
    }
    fn set_session_token(&self, token: Option<&str>) {
        self.s.borrow_mut().token = token.map(str::to_string);
    }
}

/// Email, code and terms done: the master key comes next.
async fn to_words(fake: &Fake) -> SignUp<Fake> {
    let mut su = SignUp::start(fake.clone(), EMAIL).await.unwrap();
    su.verify_email("1234 5678").await.unwrap();
    su.accept_terms();
    su
}

fn answers(su: &SignUp<Fake>, words: &[String]) -> Vec<(usize, String)> {
    su.challenge_positions()
        .into_iter()
        .map(|p| (p, words[p - 1].to_uppercase()))
        .collect()
}

async fn signed_up(fake: &Fake) -> (beebeeb_pass::auth::AuthSession<Fake>, Vec<String>) {
    let mut su = to_words(fake).await;
    let words = su.phrase();
    assert!(su.confirm_words(&answers(&su, &words)));
    su.set_password(PW).await.unwrap();
    (su.finish("Anna's laptop").await.unwrap(), words)
}

#[test]
fn signup_happy_path_signs_in_and_unlocks() {
    block_on(async {
        let fake = Fake::new();
        let (auth, words) = signed_up(&fake).await;
        assert_eq!(words.len(), 12);
        assert!(auth.is_signed_in() && auth.is_unlocked());
        assert_eq!(fake.s.borrow().token.as_deref(), Some("sess-1"));
        assert!(fake.called("/v1/account/terms-acceptance"));
        // The breach check sent a 5-hex prefix, never the password.
        let s = fake.s.borrow();
        assert_eq!(s.breach_prefixes.len(), 1);
        assert_eq!(s.breach_prefixes[0].len(), 5);
        // The master key opens the same vault root the session holds.
        let mut again = beebeeb_pass::auth::AuthSession::new(fake.clone());
        again.assume_signed_in();
        again.unlock_with_recovery_phrase(&words.join(" ")).unwrap();
        assert!(again.is_unlocked());
    });
}

#[test]
fn wrong_verify_code_is_refused() {
    block_on(async {
        let fake = Fake::new();
        let mut su = SignUp::start(fake.clone(), EMAIL).await.unwrap();
        let e = su.verify_email("00000000").await.unwrap_err();
        assert_eq!(e.to_string(), "auth: wrong_code");
        // A malformed code never reaches the server.
        let before = fake.s.borrow().calls.len();
        assert!(su.verify_email("12").await.is_err());
        assert_eq!(fake.s.borrow().calls.len(), before);
        // The password step stays closed without a verified email.
        su.accept_terms();
        assert!(su.set_password(PW).await.is_err());
        su.verify_email(GOOD_CODE).await.unwrap();
        su.resend_code().await.unwrap();
    });
}

#[test]
fn breached_and_short_passwords_are_refused() {
    block_on(async {
        let fake = Fake::new();
        let mut su = to_words(&fake).await;
        let words = su.phrase();
        assert!(su.confirm_words(&answers(&su, &words)));
        assert_eq!(
            su.set_password(BREACHED).await.unwrap_err().to_string(),
            "auth: password_breached"
        );
        let short = su.set_password("short").await.unwrap_err().to_string();
        assert!(short.starts_with("auth: password_too_short"), "{short}");
        su.set_password(PW).await.unwrap();
    });
}

#[test]
fn password_needs_the_terms() {
    block_on(async {
        let fake = Fake::new();
        let mut su = SignUp::start(fake.clone(), EMAIL).await.unwrap();
        su.verify_email(GOOD_CODE).await.unwrap();
        // No words before the terms are accepted either.
        assert!(su.phrase().is_empty());
        assert_eq!(
            su.set_password(PW).await.unwrap_err().to_string(),
            "auth: terms_not_accepted"
        );
    });
}

#[test]
fn password_before_the_words_are_confirmed_is_refused() {
    block_on(async {
        let fake = Fake::new();
        let mut su = to_words(&fake).await;
        assert_eq!(su.phrase().len(), 12);
        assert_eq!(
            su.set_password(PW).await.unwrap_err().to_string(),
            "auth: master_key_first"
        );
        // Wrong words do not open it either.
        let wrong: Vec<(usize, String)> = su
            .challenge_positions()
            .into_iter()
            .map(|p| (p, "zebra".into()))
            .collect();
        assert!(!su.confirm_words(&wrong));
        assert_eq!(
            su.set_password(PW).await.unwrap_err().to_string(),
            "auth: master_key_first"
        );
        assert!(fake.s.borrow().breach_prefixes.is_empty());
    });
}

#[test]
fn wrong_confirm_words_block_the_account() {
    block_on(async {
        let fake = Fake::new();
        let mut su = to_words(&fake).await;
        let words = su.phrase();
        assert_eq!(su.challenge_positions().len(), 3);
        let wrong: Vec<(usize, String)> = su
            .challenge_positions()
            .into_iter()
            .map(|p| (p, "zebra".into()))
            .collect();
        assert!(!su.confirm_words(&wrong));
        // A missing position is wrong too.
        assert!(!su.confirm_words(&answers(&su, &words)[..2]));
        // Finishing without the words must not create an account.
        assert!(su.finish("laptop").await.is_err());
        assert!(!fake.called("/v1/opaque/register-start"));
    });
}

#[test]
fn wrong_confirm_words_can_be_retried() {
    block_on(async {
        let fake = Fake::new();
        let mut su = to_words(&fake).await;
        let words = su.phrase();
        let wrong: Vec<(usize, String)> = su
            .challenge_positions()
            .into_iter()
            .map(|p| (p, "zebra".into()))
            .collect();
        assert!(!su.confirm_words(&wrong));
        assert!(su.confirm_words(&answers(&su, &words)));
        su.set_password(PW).await.unwrap();
        su.finish("laptop").await.unwrap();
    });
}

#[test]
fn recovery_with_a_wrong_phrase_changes_nothing() {
    block_on(async {
        let fake = Fake::new();
        let (_auth, words) = signed_up(&fake).await;
        let (other, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        let e = recover_start(&fake, EMAIL, &other).await.unwrap_err();
        assert_eq!(e.to_string(), "auth: phrase_not_accepted");
        // Nothing to finish.
        assert!(recover_finish(&fake, PW).await.is_err());
        assert!(!fake.called("/v1/auth/recover-opaque-register"));
        // Not 12 words never reaches the server.
        let _ = words;
        assert!(recover_start(&fake, EMAIL, "one two three").await.is_err());
        let calls = fake
            .s
            .borrow()
            .calls
            .iter()
            .filter(|c| c.ends_with("recover-with-phrase-start"))
            .count();
        assert_eq!(calls, 1);
    });
}

#[test]
fn recovery_with_the_phrase_sets_a_new_password_and_signs_in() {
    block_on(async {
        let fake = Fake::new();
        let (_auth, words) = signed_up(&fake).await;
        fake.s.borrow_mut().token = None;
        recover_start(&fake, EMAIL, &words.join(" ")).await.unwrap();
        // A breached new password is refused and the recovery stays open for a retry.
        let e = recover_finish(&fake, BREACHED).await.unwrap_err();
        assert_eq!(e.to_string(), "auth: password_breached");
        let new_pw = "another fresh password 9";
        recover_finish(&fake, new_pw).await.unwrap();
        assert_eq!(fake.s.borrow().token.as_deref(), Some("sess-2"));
        // The host adopts the driver's token (wasm `recoverFinish`): the session is then sealable.
        let token = fake.s.borrow().token.clone().unwrap();
        let mut again = beebeeb_pass::auth::AuthSession::new(fake.clone());
        again.adopt_session(&token);
        again.unlock_with_recovery_phrase(&words.join(" ")).unwrap();
        assert_eq!(again.session_token(), Some("sess-2"));
        let sealed = beebeeb_pass::persist::seal_session(
            again.master_key().unwrap(),
            "dev-1",
            again.session_token().unwrap(),
        )
        .unwrap();
        assert_eq!(
            beebeeb_pass::persist::open_session(again.master_key().unwrap(), "dev-1", &sealed)
                .unwrap(),
            "sess-2"
        );
        // The new password now answers a step-up; the old one does not.
        assert_eq!(step_up_with(&fake, new_pw).await.unwrap(), "confirm-xyz");
        assert!(step_up_with(&fake, PW).await.is_err());
    });
}

#[test]
fn a_google_plan_refusal_is_named_in_the_new_call_and_stays_as_it_was_in_the_old_one() {
    block_on(async {
        let fake = Fake::new();
        let opts = DeleteOptions {
            code: None,
            store_renewal_known: false,
        };
        // The old call keeps the code the desktop and the iPhone match on.
        let old = request_delete_with(&fake, "tok", opts).await.unwrap_err();
        assert!(
            matches!(&old, beebeeb_pass::PassError::Auth(c) if c.as_str() == "store_renewal_unconfirmed"),
            "{old}"
        );
        // The new call says Google Play bills the plan.
        let named = request_delete_named(&fake, "tok", opts).await.unwrap_err();
        assert!(
            matches!(&named, beebeeb_pass::PassError::Auth(c) if c.as_str() == "store_renewal_unconfirmed_google"),
            "{named}"
        );
        // After "I know, go on" the same token goes on and the link is sent.
        let known = DeleteOptions {
            code: None,
            store_renewal_known: true,
        };
        assert!(request_delete_named(&fake, "tok", known).await.is_ok());
        // An Apple plan keeps the old code in the new call too.
        fake.s.borrow_mut().delete_store = "apple";
        let apple = request_delete_named(&fake, "tok", opts).await.unwrap_err();
        assert!(
            matches!(&apple, beebeeb_pass::PassError::Auth(c) if c.as_str() == "store_renewal_unconfirmed"),
            "{apple}"
        );
    });
}

#[test]
fn step_up_wrong_password_is_refused() {
    block_on(async {
        let fake = Fake::new();
        let _ = signed_up(&fake).await;
        let e = step_up_with(&fake, "not my password at all")
            .await
            .unwrap_err();
        assert!(
            e.to_string().starts_with("auth: invalid_credentials"),
            "{e}"
        );
        assert!(step_up_with(&fake, "").await.is_err());
        assert_eq!(step_up_with(&fake, PW).await.unwrap(), "confirm-xyz");
    });
}
