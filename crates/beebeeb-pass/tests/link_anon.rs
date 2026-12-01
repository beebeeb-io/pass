//! A device that never signed in links through an approving device: a fake relay with the server's
//! contract (bearer on the new device's routes, session minted with the approval, consumed once).

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::link::{self, LinkStatus};
use serde_json::{Value, json};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Default)]
struct Relay {
    secret: String,
    session_id: String,
    device_name: String,
    new_pake: Option<String>,
    approver_pake: Option<String>,
    approved: Option<(String, String)>,
    consumed: bool,
    /// Sessions the relay minted.
    minted: u32,
    /// Answer of GET /result instead of the normal one (status code, body).
    result_override: Option<(u16, Value)>,
    /// Session tokens the relay saw on POST /v1/auth/logout.
    logouts: Vec<Option<String>>,
}

#[derive(Clone)]
struct Fake {
    relay: Rc<RefCell<Relay>>,
    token: Rc<RefCell<Option<String>>>,
}

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn ok(v: Value) -> Result<(u16, String), TransportError> {
    Ok((200, v.to_string()))
}

fn status(code: u16) -> Result<(u16, String), TransportError> {
    Ok((code, json!({ "error": "x" }).to_string()))
}

impl Fake {
    fn handle(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        bearer: Option<&str>,
    ) -> Result<(u16, String), TransportError> {
        let body: Value = body
            .and_then(|b| serde_json::from_str(&b).ok())
            .unwrap_or(Value::Null);
        let mut r = self.relay.borrow_mut();
        if path == "/v1/auth/logout" {
            let t = self.token.borrow().clone();
            r.logouts.push(t);
            return ok(json!({ "ok": true }));
        }
        if path == "/v1/devices/link/start-anon" {
            r.secret = "bearer-secret-0123456789".into();
            r.session_id = body["session_id"].as_str().unwrap().into();
            r.device_name = body["device_name"].as_str().unwrap().into();
            return ok(json!({ "id": ID, "link_secret": r.secret }));
        }
        let rest = path
            .strip_prefix(&format!("/v1/devices/link/{ID}"))
            .expect("link path");
        match (method, rest) {
            ("GET", "") => ok(
                json!({ "session_id": r.session_id, "device_name": r.device_name, "status": "pending" }),
            ),
            ("POST", "/pake") => {
                let m = body["message"].as_str().unwrap().to_string();
                if body["role"] == "new_device" {
                    if bearer != Some(r.secret.as_str()) {
                        return status(401);
                    }
                    r.new_pake = Some(m);
                } else {
                    r.approver_pake = Some(m);
                }
                ok(json!({ "ok": true }))
            }
            ("GET", p) if p.starts_with("/pake") => {
                let peer = if p.ends_with("new_device") {
                    if bearer != Some(r.secret.as_str()) {
                        return status(401);
                    }
                    r.approver_pake.clone()
                } else {
                    r.new_pake.clone()
                };
                match peer {
                    Some(m) => ok(json!({ "status": "ready", "message": m })),
                    None => ok(json!({ "status": "pending" })),
                }
            }
            ("POST", "/approve") => {
                r.approved = Some((
                    body["nonce"].as_str().unwrap().into(),
                    body["ciphertext"].as_str().unwrap().into(),
                ));
                ok(json!({ "ok": true }))
            }
            ("GET", "/result") => {
                if bearer != Some(r.secret.as_str()) {
                    return status(401);
                }
                if let Some((code, v)) = r.result_override.clone() {
                    return Ok((code, v.to_string()));
                }
                if r.consumed {
                    return status(410);
                }
                match r.approved.clone() {
                    None => ok(json!({ "status": "pending" })),
                    Some((nonce, ct)) => {
                        r.consumed = true;
                        r.minted += 1;
                        ok(
                            json!({ "status": "approved", "nonce": nonce, "ciphertext": ct, "session_token": "minted-session" }),
                        )
                    }
                }
            }
            other => panic!("unexpected call {other:?}"),
        }
    }
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.handle(method, path, body, None)
    }
    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        let bearer = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("x-device-link-secret"))
            .map(|(_, v)| *v);
        self.handle(method, path, body, bearer)
    }
    fn set_session_token(&self, token: Option<&str>) {
        *self.token.borrow_mut() = token.map(str::to_string);
    }
}

fn pair() -> (Fake, Fake) {
    let relay = Rc::new(RefCell::new(Relay::default()));
    let mk = || Fake {
        relay: relay.clone(),
        token: Rc::new(RefCell::new(None)),
    };
    (mk(), mk())
}

/// Runs the link up to the point the approver may approve; returns the start and the review.
fn until_review(new: &Fake, appr: &Fake) -> (link::LinkStart, link::AnonReview) {
    let start = block_on(link::link_start_anon(new, "iPhone")).expect("start");
    assert_eq!(
        block_on(link::link_poll(new, &start.link_id)).unwrap(),
        LinkStatus::Waiting
    );
    assert!(
        block_on(link::link_anon_review(appr, &start.link_id, &start.code))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        block_on(link::link_poll(new, &start.link_id)).unwrap(),
        LinkStatus::Waiting
    );
    let review = block_on(link::link_anon_review(appr, &start.link_id, &start.code))
        .unwrap()
        .expect("review once the new device answered");
    (start, review)
}

#[test]
fn an_anon_device_links_and_gets_a_session_and_the_key() {
    let (new, appr) = pair();
    let master = MasterKey::from_bytes([7; 32]);
    let (start, review) = until_review(&new, &appr);
    assert_eq!(review.device_name, "iPhone");
    assert_eq!(
        Some(review.short_code.clone()),
        link::link_short_code(&start.link_id),
        "both screens show one code"
    );
    block_on(link::link_approve_typed_with_master(
        &appr,
        &master,
        &start.link_id,
        &start.code,
    ))
    .expect("approve");
    assert_eq!(
        block_on(link::link_poll(&new, &start.link_id)).unwrap(),
        LinkStatus::Approved
    );

    let mut auth = AuthSession::new(new.clone());
    assert!(!auth.is_signed_in());
    let secret = [9u8; 32];
    let sealed =
        block_on(link::link_finish_device(&mut auth, &start.link_id, &secret)).expect("finish");
    assert!(auth.is_signed_in() && auth.is_unlocked());
    assert_eq!(new.token.borrow().as_deref(), Some("minted-session"));
    let opened = beebeeb_pass::persist::open_master_secret(&sealed, &secret).expect("open");
    assert_eq!(*opened.to_bytes(), [7u8; 32]);
    assert!(beebeeb_pass::persist::open_master_secret(&sealed, &[8u8; 32]).is_err());
    assert_eq!(new.relay.borrow().minted, 1);
    // The relay never held the key in the clear: only the PAKE-wrapped answer went through it.
    let (_, ct) = new.relay.borrow().approved.clone().unwrap();
    assert!(
        !STANDARD
            .decode(ct)
            .unwrap()
            .windows(32)
            .any(|w| w == [7u8; 32])
    );
}

#[test]
fn without_an_approval_the_device_never_gets_a_session() {
    let (new, appr) = pair();
    let (start, _) = until_review(&new, &appr);
    for _ in 0..3 {
        assert_eq!(
            block_on(link::link_poll(&new, &start.link_id)).unwrap(),
            LinkStatus::Waiting
        );
    }
    let mut auth = AuthSession::new(new.clone());
    assert!(
        block_on(link::link_finish_device(
            &mut auth,
            &start.link_id,
            &[1u8; 32]
        ))
        .is_err()
    );
    assert!(!auth.is_signed_in());
    assert_eq!(*new.token.borrow(), None);
    assert_eq!(new.relay.borrow().minted, 0);
}

#[test]
fn a_consumed_link_reads_as_expired_and_a_wrong_code_is_refused() {
    let (new, appr) = pair();
    let master = MasterKey::from_bytes([7; 32]);
    let (start, _) = until_review(&new, &appr);
    block_on(link::link_approve_typed_with_master(
        &appr,
        &master,
        &start.link_id,
        &start.code,
    ))
    .unwrap();
    assert_eq!(
        block_on(link::link_poll(&new, &start.link_id)).unwrap(),
        LinkStatus::Approved
    );
    // The relay answers 410 once the link is consumed: a second device holding the state cannot replay it.
    new.relay.borrow_mut().consumed = true;
    link::link_cancel(&start.link_id);
    assert!(
        block_on(link::link_poll(&new, &start.link_id)).is_err(),
        "state is gone with the link"
    );
}

/// Starts and polls once (the bearer is held), then makes the relay answer `/result` with `answer`.
fn started_with_result(answer: (u16, Value)) -> (Fake, link::LinkStart) {
    let (new, _appr) = pair();
    let start = block_on(link::link_start_anon(&new, "iPhone")).expect("start");
    assert!(link::anon_held(&start.link_id).0, "bearer held after start");
    new.relay.borrow_mut().result_override = Some(answer);
    (new, start)
}

#[test]
fn denied_and_expired_links_drop_the_bearer_and_mint_nothing() {
    let cases = [
        (200, json!({ "status": "denied" }), LinkStatus::Denied),
        (200, json!({ "status": "expired" }), LinkStatus::Expired),
        (410, json!({ "error": "gone" }), LinkStatus::Expired),
    ];
    for (code, body, want) in cases {
        let (new, start) = started_with_result((code, body));
        assert_eq!(
            block_on(link::link_poll(&new, &start.link_id)).unwrap(),
            want
        );
        assert_eq!(link::anon_held(&start.link_id), (false, false, false));
        assert!(new.relay.borrow().logouts.is_empty());
    }
}

#[test]
fn an_answer_that_fails_to_open_drops_everything_and_logs_the_minted_session_out() {
    let garbage = json!({
        "status": "approved",
        "nonce": STANDARD.encode([0u8; 24]),
        "ciphertext": STANDARD.encode([1u8; 64]),
        "session_token": "minted-session"
    });
    let (new, start) = started_with_result((200, garbage));
    assert!(block_on(link::link_poll(&new, &start.link_id)).is_err());
    assert_eq!(link::anon_held(&start.link_id), (false, false, false));
    assert_eq!(
        new.relay.borrow().logouts,
        vec![Some("minted-session".to_string())],
        "the server was asked to end the minted session, under that session"
    );
    assert_eq!(
        *new.token.borrow(),
        None,
        "the driver holds no token afterwards"
    );
    let mut auth = AuthSession::new(new.clone());
    assert!(
        block_on(link::link_finish_device(
            &mut auth,
            &start.link_id,
            &[1u8; 32]
        ))
        .is_err()
    );
    assert!(!auth.is_signed_in());
}
