//! Sessions, devices, activity and the revoke secret against a fake driver.

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::devices;
use beebeeb_pass::http::HttpDriver;
use sha2::{Digest, Sha256};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

type Call = (String, String, Option<String>, bool); // method, path, body, public

#[derive(Clone, Default)]
struct Fake {
    calls: Rc<RefCell<Vec<Call>>>,
    answer: Rc<RefCell<(u16, String)>>,
}

impl Fake {
    fn answering(status: u16, body: &str) -> Self {
        let f = Fake::default();
        *f.answer.borrow_mut() = (status, body.to_string());
        f
    }
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.calls.borrow_mut().push((m.into(), p.into(), b, false));
        Ok(self.answer.borrow().clone())
    }
    async fn request_public(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.calls.borrow_mut().push((m.into(), p.into(), b, true));
        Ok(self.answer.borrow().clone())
    }
}

fn auth(f: &Fake) -> AuthSession<Fake> {
    let mut a = AuthSession::new(f.clone());
    a.assume_signed_in();
    a
}

const SESSIONS: &str = r#"{"sessions":[
 {"id":"s1","device_name":"Firefox on Linux","device_kind":"pass-web","country_code":"NL",
  "last_active_at":"2026-11-18T10:20:30.5+01:00","created_at":"1970-01-01T00:00:01Z","is_current":true},
 {"id":"s2","device_name":"Unknown device","device_kind":"web","country_code":null,
  "last_active_at":null,"created_at":"2026-11-01T00:00:00Z","is_current":false}]}"#;

#[test]
fn parses_sessions_with_current_flag() {
    let f = Fake::answering(200, SESSIONS);
    let s = block_on(devices::sessions(&auth(&f))).unwrap();
    assert_eq!(s.len(), 2);
    assert!(s[0].current && !s[1].current);
    assert_eq!(s[0].device_name, "Firefox on Linux");
    assert_eq!(s[0].client, "pass-web");
    assert_eq!(s[0].last_seen_at, 1_794_993_630_500);
    assert_eq!(s[0].created_at, 1000);
    assert_eq!(s[1].last_seen_at, 0);
    assert_eq!(f.calls.borrow()[0].1, "/v1/account/sessions");
}

#[test]
fn parses_devices_and_activity() {
    let f = Fake::answering(
        200,
        r#"{"devices":[{"id":"d1","name":"Laptop","kind":"desktop","last_active_at":"2026-11-18T09:00:00Z","is_current":true,"sessions_count":2}]}"#,
    );
    let d = block_on(devices::devices(&auth(&f))).unwrap();
    assert_eq!(
        (
            d[0].device_name.as_str(),
            d[0].client.as_str(),
            d[0].current
        ),
        ("Laptop", "desktop", true)
    );
    assert_eq!(f.calls.borrow()[0].1, "/v1/account/devices");

    let f = Fake::answering(
        200,
        r#"{"events":[{"id":"e1","type":"auth.signin","device":"Firefox","country_code":"NL","created_at":"2026-11-18T09:00:00Z"}],"next":"c2","summary":{}}"#,
    );
    let p = block_on(devices::activity(&auth(&f), Some("a b"))).unwrap();
    assert_eq!(p.entries[0].kind, "auth.signin");
    assert_eq!(p.entries[0].ip_region.as_deref(), Some("NL"));
    assert_eq!(p.next.as_deref(), Some("c2"));
    assert_eq!(f.calls.borrow()[0].1, "/v1/account/activity?cursor=a%20b");
}

#[test]
fn revoke_calls_and_errors() {
    let f = Fake::answering(200, "{}");
    let a = auth(&f);
    block_on(devices::revoke_session(&a, "s2")).unwrap();
    block_on(devices::revoke_others(&a)).unwrap();
    block_on(devices::revoke_all(&a)).unwrap();
    let c = f.calls.borrow();
    assert_eq!(
        (c[0].0.as_str(), c[0].1.as_str()),
        ("DELETE", "/v1/account/sessions/s2")
    );
    assert_eq!(c[1].1, "/v1/account/sessions/revoke-all-others");
    assert_eq!(c[2].1, "/v1/auth/logout-all");
    drop(c);
    assert!(block_on(devices::revoke_session(&a, "../x")).is_err());
    let f = Fake::answering(404, "nope");
    assert!(block_on(devices::revoke_session(&auth(&f), "s9")).is_err());
}

#[test]
fn register_sends_only_the_hash_of_a_32_byte_secret() {
    let f = Fake::answering(200, "{}");
    let secret = block_on(devices::register_device(&auth(&f), "dev-1")).unwrap();
    assert_eq!(secret.len(), 32);
    let other = block_on(devices::register_device(&auth(&f), "dev-1")).unwrap();
    assert_ne!(secret, other);
    let c = f.calls.borrow();
    assert_eq!(
        (c[0].0.as_str(), c[0].1.as_str()),
        ("POST", "/v1/pass/devices")
    );
    let body = c[0].2.clone().unwrap();
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["device_id"], "dev-1");
    assert_eq!(v["revoke_hash"], STANDARD.encode(Sha256::digest(&secret)));
    // the secret itself never goes out
    assert!(!body.contains(&STANDARD.encode(&secret)));
    assert_eq!(v.as_object().unwrap().len(), 2);
}

#[test]
fn revoke_with_secret_is_public() {
    let f = Fake::answering(200, "{}");
    block_on(devices::revoke_with_secret(&f, "dev-1", &[7u8; 32])).unwrap();
    let c = f.calls.borrow();
    assert_eq!(c[0].1, "/v1/pass/devices/dev-1/revoke");
    assert!(c[0].3, "must use the unauthenticated call");
    let v: serde_json::Value = serde_json::from_str(c[0].2.as_ref().unwrap()).unwrap();
    assert_eq!(v["secret"], STANDARD.encode([7u8; 32]));
}
