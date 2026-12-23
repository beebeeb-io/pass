//! Forgot password with the 12 words: every ending leaves the person signed in, or with an error that says whether
//! the password changed. The fake server runs core's own OPAQUE server half and can lose a request or its answer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use beebeeb_core::opaque_protocol as op;
use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

const EMAIL: &str = "anna@example.eu";
const OLD_PW: &str = "a long fresh password 4711";
const NEW_PW: &str = "another fresh password 9";
/// SHA-1 98A16... is in the fake's breach list.
const BREACHED: &str = "password123456";
const BREACHED_SHA1: (&str, &str) = ("98A16", "C09B0759E63EF7DF53592724E8EEDDB953A");
const CODE: &str = "123456";
const START: &str = "/v1/auth/recover-with-phrase-start";
const REGISTER: &str = "/v1/auth/recover-opaque-register";
const FINALIZE: &str = "/v1/auth/recover-with-phrase-finalize";

/// One recovery runs at a time in the process, so the tests take turns.
fn turn() -> MutexGuard<'static, ()> {
    static T: Mutex<()> = Mutex::new(());
    T.lock().unwrap_or_else(|e| e.into_inner())
}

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

fn unb64(v: &Value) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    } as u32;
    let s = v.as_str().unwrap().trim_end_matches('=').as_bytes();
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

#[derive(Clone, Copy)]
enum Fault {
    /// The request never arrives.
    Lost,
    /// The server does the work, its answer never arrives.
    NoAnswer,
    /// The server refuses with this status and does nothing.
    Refuse(u16),
}

struct Server {
    setup: Vec<u8>,
    file: Vec<u8>,
    recovery_check: String,
    second_factor: bool,
    login_state: Option<Vec<u8>>,
    /// The live recovery token, one use.
    recovery: Option<String>,
    /// Session token, and whether it proved the account key.
    session: Option<(String, bool)>,
    minted: u32,
    /// How often the password was changed.
    changed: u32,
    faults: Vec<(&'static str, Fault)>,
    offline: bool,
    calls: Vec<String>,
}

#[derive(Clone)]
struct Host(Arc<Mutex<Server>>);

impl Host {
    /// An account with `OLD_PW`; returns its 12 words too.
    fn new(second_factor: bool) -> (Self, String) {
        let (phrase, master) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        let setup = op::create_server_setup();
        let start = op::client_registration_start(OLD_PW.as_bytes()).unwrap();
        let resp = op::server_registration_start(&setup, &start.message, EMAIL.as_bytes()).unwrap();
        let up = op::client_registration_finish(&start.state, OLD_PW.as_bytes(), &resp).unwrap();
        let check = beebeeb_core::opaque::compute_recovery_check(&master);
        let s = Server {
            setup,
            file: op::server_registration_finish(&up).unwrap(),
            recovery_check: b64(&*check),
            second_factor,
            login_state: None,
            recovery: None,
            session: None,
            minted: 0,
            changed: 0,
            faults: vec![],
            offline: false,
            calls: vec![],
        };
        (Self(Arc::new(Mutex::new(s))), phrase)
    }
    fn s(&self) -> MutexGuard<'_, Server> {
        self.0.lock().unwrap()
    }
    fn fetch(&self) -> Arc<dyn HttpFetch> {
        Arc::new(self.clone())
    }
    fn fault(&self, path: &'static str, f: Fault) {
        self.s().faults.push((path, f));
    }
    fn count(&self, path: &str) -> usize {
        self.s().calls.iter().filter(|c| *c == path).count()
    }
    fn start(&self, phrase: &str) {
        recover_start(self.fetch(), EMAIL.into(), phrase.into()).unwrap();
    }
    /// A fresh app signs in with `pw`: what the person can do after a force-quit.
    fn signs_in(&self, pw: &str) -> bool {
        PassSession::signed_out(self.fetch())
            .sign_in(EMAIL.into(), pw.into())
            .is_ok()
    }
}

impl Server {
    fn mint(&mut self) -> String {
        self.minted += 1;
        let t = format!("sess-{}", self.minted);
        self.session = Some((t.clone(), false));
        t
    }

    fn handle(&mut self, path: &str, body: Option<String>, token: Option<String>) -> (u16, String) {
        let b: Value = body
            .map(|b| serde_json::from_str(&b).unwrap())
            .unwrap_or(Value::Null);
        let ok = |v: Value| (200, v.to_string());
        let no = |s: u16, e: &str| (s, json!({ "error": e }).to_string());
        let authed = token.is_some() && token.as_ref() == self.session.as_ref().map(|s| &s.0);
        if let Some(p) = path.strip_prefix("/v1/auth/pwned-range/") {
            let hit = if p == BREACHED_SHA1.0 {
                format!("{}:9\n", BREACHED_SHA1.1)
            } else {
                String::new()
            };
            return (200, format!("{hit}00000000000000000000000000000000001:1\n"));
        }
        match path {
            "/v1/onboarding" => ok(json!({ "policy": {
                "password": { "min_length": 12, "breach_check": { "endpoint": "/api/v1/auth/pwned-range/{prefix}", "fail_open": false } },
                "recovery_phrase": { "verify_word_count": 3 },
                "email_code": { "length": 8, "ttl_seconds": 900, "resend_after_seconds": 60 },
                "terms": { "version": "2026-10" }
            }})),
            START => {
                if b["recovery_check"] != self.recovery_check.as_str() {
                    return no(400, "invalid_recovery_phrase");
                }
                let t = format!("rt-{}", self.calls.len());
                self.recovery = Some(t.clone());
                ok(json!({ "recovery_token": t }))
            }
            REGISTER => {
                if b["recovery_token"].as_str() != self.recovery.as_deref() {
                    return no(400, "invalid or expired recovery token");
                }
                let m = op::server_registration_start(
                    &self.setup,
                    &unb64(&b["client_message"]),
                    EMAIL.as_bytes(),
                )
                .unwrap();
                ok(json!({ "server_message": b64(&m) }))
            }
            FINALIZE => {
                if b["recovery_token"].as_str() != self.recovery.as_deref() {
                    return no(400, "invalid or expired recovery token");
                }
                self.recovery = None;
                self.changed += 1;
                self.file =
                    op::server_registration_finish(&unb64(&b["opaque_registration"])).unwrap();
                self.session = None;
                if self.second_factor {
                    return no(409, "password_set_sign_in_required");
                }
                ok(json!({ "session_token": self.mint() }))
            }
            "/v1/opaque/login-start" => {
                let r = op::server_login_start(
                    &self.setup,
                    &self.file,
                    &unb64(&b["client_message"]),
                    EMAIL.as_bytes(),
                )
                .unwrap();
                self.login_state = Some(r.state.clone());
                ok(
                    json!({ "server_message": b64(&r.message), "server_state": "st", "ksf_version": 1 }),
                )
            }
            "/v1/opaque/login-finish" => {
                let st = self.login_state.take().unwrap();
                if op::server_login_finish(&st, &unb64(&b["client_message"])).is_err() {
                    return no(401, "invalid_credentials");
                }
                if self.second_factor {
                    ok(json!({ "requires_2fa": true, "partial_token": "partial" }))
                } else {
                    ok(json!({ "session_token": self.mint() }))
                }
            }
            "/v1/auth/2fa/verify" => {
                if b["partial_token"] == "partial" && b["code"] == CODE {
                    ok(json!({ "session_token": self.mint() }))
                } else {
                    no(401, "invalid_code")
                }
            }
            "/v1/auth/key-proof/start" => no(409, "key_binding_missing"),
            "/v1/auth/verify-recovery-check" if authed => {
                if b["recovery_check"] != self.recovery_check.as_str() {
                    return no(400, "invalid_recovery_phrase");
                }
                self.session.as_mut().unwrap().1 = true;
                ok(json!({ "valid": true }))
            }
            // As a server that asks for the key proof: a session that did not prove the key reads nothing.
            "/v1/pass/vaults" if authed && self.session.as_ref().unwrap().1 => {
                ok(json!({ "vaults": [] }))
            }
            other => no(403, &format!("refused {other}")),
        }
    }
}

impl HttpFetch for Host {
    fn request(
        &self,
        _m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        let lost = || FetchError::Network {
            message: "The Internet connection appears to be offline.".into(),
        };
        let mut s = self.s();
        s.calls.push(p.clone());
        if s.offline {
            return Err(lost());
        }
        let fault = s.faults.iter().position(|(q, _)| *q == p);
        let fault = fault.map(|i| s.faults.remove(i).1);
        match fault {
            Some(Fault::Lost) => return Err(lost()),
            Some(Fault::Refuse(status)) => {
                return Ok(HttpReply {
                    status,
                    body: "{}".into(),
                });
            }
            _ => {}
        }
        let (status, body) = s.handle(&p, b, t);
        if matches!(fault, Some(Fault::NoAnswer)) {
            return Err(lost());
        }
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
        _c: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Err(FetchError::Network {
            message: format!("unexpected bytes call {p}"),
        })
    }
}

/// The session is whole: it can be sealed for this device, and the vault answers.
fn opens(s: &PassSession) {
    assert!(s.is_signed_in() && s.is_unlocked());
    let session = s.seal_session("dev-1".into()).unwrap();
    assert!(!session.is_empty());
    s.list_vaults().unwrap();
}

fn finish_err(pw: &str) -> String {
    match recover_finish(pw.into()) {
        Ok(_) => panic!("recover_finish succeeded"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn the_new_password_signs_in_and_the_session_can_be_saved() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    let s = recover_finish(NEW_PW.into()).unwrap();
    opens(&s);
    s.seal_master_key(NEW_PW.into()).unwrap();
    assert!(host.signs_in(NEW_PW));
    assert!(!host.signs_in(OLD_PW));
}

#[test]
fn start_and_finish_may_come_from_different_threads() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    let h = host.clone();
    std::thread::spawn(move || h.start(&phrase)).join().unwrap();
    let s = std::thread::spawn(|| recover_finish(NEW_PW.into()))
        .join()
        .unwrap()
        .unwrap();
    opens(&s);
}

#[test]
fn a_breached_or_short_password_is_refused_and_the_next_one_works() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    assert!(finish_err(BREACHED).contains("password_breached"));
    assert!(finish_err("short").contains("password_too_short"));
    assert_eq!(host.s().changed, 0);
    opens(&recover_finish(NEW_PW.into()).unwrap());
    assert_eq!(host.count(START), 1, "a retry is not a new recovery");
}

#[test]
fn offline_at_set_password_then_a_retry_works() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    // No connection at all: the breach check is the first request to fail.
    host.s().offline = true;
    assert!(finish_err(NEW_PW).starts_with("network"));
    host.s().offline = false;
    // The connection drops one request later.
    host.fault(REGISTER, Fault::Lost);
    assert!(finish_err(NEW_PW).starts_with("network"));
    assert_eq!(host.s().changed, 0);
    opens(&recover_finish(NEW_PW.into()).unwrap());
    assert_eq!(host.count(START), 1, "a retry is not a new recovery");
}

#[test]
fn the_new_password_never_arrived_so_a_retry_sets_it() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    host.fault(FINALIZE, Fault::Lost);
    assert!(finish_err(NEW_PW).starts_with("network"));
    assert_eq!(host.s().changed, 0);
    opens(&recover_finish(NEW_PW.into()).unwrap());
}

#[test]
fn the_password_changed_but_the_answer_was_lost() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    host.fault(FINALIZE, Fault::NoAnswer);
    // The connection is back at once: the same call finds the password changed and signs in with it.
    opens(&recover_finish(NEW_PW.into()).unwrap());
    assert_eq!(host.count(FINALIZE), 1);
}

#[test]
fn the_answer_was_lost_and_the_phone_stays_offline() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    host.fault(FINALIZE, Fault::NoAnswer);
    host.fault("/v1/opaque/login-start", Fault::Lost);
    assert_eq!(
        finish_err(NEW_PW),
        "recovery_unsure",
        "never says nothing changed"
    );
    opens(&recover_finish(NEW_PW.into()).unwrap());
    assert_eq!(host.count(FINALIZE), 1);
}

#[test]
fn a_recovery_that_expired_while_the_password_was_typed_starts_again_by_itself() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    host.s().recovery = None;
    opens(&recover_finish(NEW_PW.into()).unwrap());
    assert_eq!(host.count(START), 2);
}

#[test]
fn killed_before_the_phone_saved_anything_the_new_password_signs_in() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    drop(recover_finish(NEW_PW.into()).unwrap());
    let s = PassSession::signed_out(host.fetch());
    s.sign_in(EMAIL.into(), NEW_PW.into()).unwrap();
    s.unlock_with_recovery_phrase(phrase).unwrap();
    opens(&s);
}

#[test]
fn wrong_words_are_refused_and_change_nothing() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    let (other, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
    let e = recover_start(host.fetch(), EMAIL.into(), other).unwrap_err();
    assert!(e.to_string().contains("phrase_not_accepted"));
    assert!(finish_err(NEW_PW).contains("wrong_state"));
    assert_eq!(host.count(FINALIZE), 0);
    assert_eq!(host.s().changed, 0);
    // A typo in one word: the word is named.
    let mut words: Vec<&str> = phrase.split(' ').collect();
    words[2] = "quiett";
    let e = recover_start(host.fetch(), EMAIL.into(), words.join(" ")).unwrap_err();
    assert_eq!(e.to_string(), "wrong_words:3");
}

#[test]
fn a_two_step_account_asks_for_its_code_after_the_password_changed() {
    let _t = turn();
    let (host, phrase) = Host::new(true);
    host.start(&phrase);
    assert_eq!(finish_err(NEW_PW), "second_factor_required");
    assert_eq!(host.s().changed, 1);
}

#[test]
fn a_two_step_account_ends_signed_in_with_the_vault_open() {
    let _t = turn();
    let (host, phrase) = Host::new(true);
    host.start(&phrase);
    assert_eq!(finish_err(NEW_PW), "second_factor_required");
    assert!(recover_second_factor("000000".into()).is_err());
    host.fault("/v1/auth/2fa/verify", Fault::Lost);
    assert!(
        recover_second_factor(CODE.into())
            .err()
            .unwrap()
            .to_string()
            .starts_with("network")
    );
    // The code was right, the key proof got lost: the next try does not need another code.
    host.fault("/v1/auth/key-proof/start", Fault::Lost);
    assert!(recover_second_factor(CODE.into()).is_err());
    opens(&recover_second_factor(CODE.into()).unwrap());
    assert_eq!(host.count("/v1/auth/2fa/verify"), 3);
}

#[test]
fn a_changed_password_that_cannot_open_the_vault_says_so() {
    let _t = turn();
    let (host, phrase) = Host::new(true);
    host.start(&phrase);
    host.fault("/v1/opaque/login-start", Fault::Lost);
    assert_eq!(finish_err(NEW_PW), "password_changed");

    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    host.fault("/v1/auth/key-proof/start", Fault::Refuse(503));
    host.fault("/v1/auth/key-proof/start", Fault::Refuse(503));
    assert_eq!(finish_err(NEW_PW), "password_changed");
    assert_eq!(host.s().changed, 1);
}

#[test]
fn too_many_recoveries_is_not_called_wrong_words_after_they_were_right() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    host.fault(FINALIZE, Fault::Refuse(429));
    assert!(finish_err(NEW_PW).contains("rate_limited"));
    host.fault(START, Fault::Refuse(400));
    assert_eq!(finish_err(NEW_PW), "rate_limited");
    opens(&recover_finish(NEW_PW.into()).unwrap());
}

#[test]
fn cancel_forgets_the_recovery() {
    let _t = turn();
    let (host, phrase) = Host::new(false);
    host.start(&phrase);
    recover_cancel();
    assert_eq!(finish_err(NEW_PW), "wrong_state");
    assert_eq!(host.s().changed, 0);
}
