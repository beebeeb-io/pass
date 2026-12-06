//! Device link between two in-process sessions over a fake relay (the `/v1/devices/link/*` shapes).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::device_link::{AccountKeyMaterial, DeviceLinkQr, seal_for_new_device};
use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::PassError;
use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::link::*;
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

const MASTER: [u8; 32] = [0x5a; 32];

#[derive(Default)]
struct Row {
    session_id: String,
    public_key: String,
    device_name: String,
    status: String,
    approver_pake: Option<String>,
    new_pake: Option<String>,
    approval: Option<Value>,
}

#[derive(Default)]
struct Relay {
    rows: HashMap<String, Row>,
    n: u32,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Relay>>);

impl Fake {
    fn set_status(&self, id: &str, s: &str) {
        self.0.borrow_mut().rows.get_mut(id).unwrap().status = s.into();
    }
    /// Every stored byte string the relay holds, decoded.
    fn stored(&self) -> Vec<Vec<u8>> {
        let r = self.0.borrow();
        let mut out = vec![];
        for row in r.rows.values() {
            for s in [&row.approver_pake, &row.new_pake].into_iter().flatten() {
                out.push(STANDARD.decode(s).unwrap());
            }
            if let Some(a) = &row.approval {
                for k in ["nonce", "ciphertext", "approver_public"] {
                    if let Some(v) = a.get(k).and_then(|v| v.as_str()) {
                        out.push(STANDARD.decode(v).unwrap());
                    }
                }
            }
        }
        out
    }
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let body: Value = body
            .map(|b| serde_json::from_str(&b).unwrap())
            .unwrap_or(Value::Null);
        let mut r = self.0.borrow_mut();
        let ok = |v: Value| Ok((200, v.to_string()));
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if (method, path) == ("POST", "/v1/devices/link/start") {
            r.n += 1;
            let id = format!("lnk-{}", r.n);
            r.rows.insert(
                id.clone(),
                Row {
                    session_id: body["session_id"].as_str().unwrap().into(),
                    public_key: body["public_key"].as_str().unwrap().into(),
                    device_name: body["device_name"].as_str().unwrap().into(),
                    status: "pending".into(),
                    ..Default::default()
                },
            );
            return ok(json!({"id": id, "expires_at": "2026-11-18T10:05:00Z"}));
        }
        if (method, path) == ("GET", "/v1/devices/links/pending") {
            let links: Vec<Value> = r
                .rows
                .iter()
                .filter(|(_, w)| w.status == "pending")
                .map(|(id, w)| json!({"id": id, "session_id": w.session_id, "device_name": w.device_name,
                    "reported_by_device": true, "created_at": "2026-11-18T10:00:00Z", "expires_at": "2026-11-18T10:05:00Z"}))
                .collect();
            return ok(json!({ "links": links }));
        }
        let rest = path
            .strip_prefix("/v1/devices/link/")
            .expect("unknown path");
        let (id, action) = rest
            .split_once('/')
            .map(|(a, b)| (a, Some(b)))
            .unwrap_or((rest, None));
        let Some(row) = r.rows.get_mut(id) else {
            return Ok((404, "{}".into()));
        };
        match (method, action) {
            ("GET", None) => ok(
                json!({"id": id, "session_id": row.session_id, "public_key": row.public_key,
                "device_name": row.device_name, "reported_by_device": true, "status": row.status,
                "expires_at": "2026-11-18T10:05:00Z"}),
            ),
            ("GET", Some("result")) => {
                let mut v = json!({"status": row.status});
                if row.status == "approved" {
                    for (k, x) in row.approval.as_ref().unwrap().as_object().unwrap() {
                        v[k] = x.clone();
                    }
                }
                ok(v)
            }
            ("POST", Some("approve")) if row.status == "pending" => {
                row.status = "approved".into();
                row.approval = Some(body);
                ok(json!({"ok": true}))
            }
            ("POST", Some("deny")) => {
                row.status = "denied".into();
                ok(json!({"ok": true}))
            }
            ("POST", Some("ack")) => {
                row.status = "acked".into();
                ok(json!({"ok": true}))
            }
            ("POST", Some("pake")) => {
                let m = body["message"].as_str().unwrap().to_string();
                if body["role"] == "approver" {
                    row.approver_pake = Some(m);
                } else {
                    row.new_pake = Some(m);
                }
                ok(json!({"ok": true}))
            }
            ("GET", Some("pake")) => {
                // Like the server: `role` is the caller's own role, the answer is the other side's message.
                let m = if query.contains("role=new_device") {
                    &row.approver_pake
                } else if query.contains("role=approver") {
                    &row.new_pake
                } else {
                    return Ok((400, "{}".into()));
                };
                match m {
                    Some(m) => ok(json!({"status": "ready", "message": m})),
                    None => ok(json!({"status": "pending"})),
                }
            }
            _ => Ok((409, "{}".into())),
        }
    }
}

fn master() -> MasterKey {
    MasterKey::from_bytes(MASTER)
}

fn signed_in(relay: &Fake) -> AuthSession<Fake> {
    let mut a = AuthSession::new(relay.clone());
    a.assume_signed_in();
    a
}

fn no_key_on_relay(relay: &Fake) {
    for blob in relay.stored() {
        assert!(
            !blob.windows(32).any(|w| w == MASTER),
            "plaintext master key on the relay"
        );
    }
}

/// QR path: the approver (a scanning device) seals to the QR's key with the typed code.
fn approve_qr(relay: &Fake, link: &LinkStart, scanned: &str, code: &str) {
    let qr = DeviceLinkQr::parse(scanned).expect("QR payload parses");
    let detail: Value = serde_json::from_str(
        &block_on(relay.request("GET", &format!("/v1/devices/link/{}", link.link_id), None))
            .unwrap()
            .1,
    )
    .unwrap();
    let pk: [u8; 32] = STANDARD
        .decode(detail["public_key"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let sealed = seal_for_new_device(
        &qr,
        &pk,
        detail["device_name"].as_str().unwrap(),
        code,
        AccountKeyMaterial::from_master_key(master()),
    )
    .unwrap();
    let body = json!({"approver_public": STANDARD.encode(sealed.approver_public()),
        "nonce": STANDARD.encode(sealed.nonce()), "ciphertext": STANDARD.encode(sealed.ciphertext())});
    block_on(relay.request(
        "POST",
        &format!("/v1/devices/link/{}/approve", link.link_id),
        Some(body.to_string()),
    ))
    .unwrap();
}

fn open_sealed(sealed: &[u8], password: &str) -> Option<[u8; 32]> {
    let (salt, blob) = sealed.split_at(16);
    let kek = beebeeb_core::kdf::derive_master_key(password, salt).ok()?;
    let plain = beebeeb_core::blob::decrypt_blob(&kek.to_bytes(), blob).ok()?;
    plain.try_into().ok()
}

fn finish_and_check(relay: &Fake, link: &LinkStart) {
    let mut auth = signed_in(relay);
    assert!(!auth.is_unlocked());
    let sealed = block_on(link_finish(&mut auth, &link.link_id, "correct horse")).unwrap();
    assert!(auth.is_unlocked());
    assert_eq!(open_sealed(&sealed, "correct horse"), Some(MASTER));
    assert_eq!(open_sealed(&sealed, "wrong"), None);
    block_on(link_ack(relay, &link.link_id)).unwrap();
}

#[test]
fn lookup_returns_what_the_approver_sees() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Firefox on Linux")).unwrap();
    let info = block_on(link_lookup(&relay, &link.link_id)).unwrap();
    assert_eq!(info.link_id, link.link_id);
    assert_eq!(info.device_name, "Firefox on Linux");
    assert_eq!(info.status, "pending");
    assert_eq!(info.created_at, 0, "the fake sends no created_at");
    assert_eq!(info.expires_at, 1_794_996_300);
    assert_eq!(info.country, None);
    assert!(block_on(link_lookup(&relay, "lnk-nope")).is_err());
    assert!(block_on(link_lookup(&relay, "../x")).is_err());
}

#[test]
fn qr_path_hands_over_the_key() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Firefox on Linux")).unwrap();
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Waiting
    );
    assert!(link.qr_svg_path.starts_with('M') && !link.qr_svg_path.contains('<'));
    let payload = link_qr_payload(&link.link_id).unwrap();
    assert!(payload.starts_with("beebeeb-link:v2:"));
    let w = qrcode::QrCode::new(payload.as_bytes()).unwrap().width() as u32;
    assert_eq!(link.size, w + 8);
    assert_eq!(
        block_on(link_pending(&relay)).unwrap()[0].device_name,
        "Firefox on Linux"
    );
    assert_eq!(
        block_on(link_pending(&relay)).unwrap()[0].created_at,
        1_794_996_000
    );
    // Finish before approval is refused.
    assert!(block_on(link_finish(&mut signed_in(&relay), &link.link_id, "pw")).is_err());

    approve_qr(&relay, &link, &payload, &link.code);
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Approved
    );
    no_key_on_relay(&relay);
    finish_and_check(&relay, &link);
}

#[test]
fn qr_path_wrong_code_fails_the_new_device() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Firefox")).unwrap();
    let payload = link_qr_payload(&link.link_id).unwrap();
    let wrong = if link.code.starts_with('A') {
        "BBBBBBBB"
    } else {
        "AAAAAAAA"
    };
    approve_qr(&relay, &link, &payload, wrong);
    assert!(block_on(link_poll(&relay, &link.link_id)).is_err());
    // The attempt is over: nothing to finish.
    assert!(block_on(link_finish(&mut signed_in(&relay), &link.link_id, "pw")).is_err());
}

#[test]
fn typed_path_hands_over_the_key() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Chrome")).unwrap();
    let m = master();
    let waiting =
        |r: Result<(), PassError>| matches!(r, Err(PassError::Auth(c)) if c == LINK_WAITING);
    // Approver speaks first; the new device has not answered.
    assert!(waiting(block_on(link_approve_typed_with_master(
        &relay,
        &m,
        &link.link_id,
        &link.code
    ))));
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Waiting
    );
    block_on(link_approve_typed_with_master(
        &relay,
        &m,
        &link.link_id,
        &link.code,
    ))
    .unwrap();
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Approved
    );
    no_key_on_relay(&relay);
    finish_and_check(&relay, &link);
}

#[test]
fn typed_path_wrong_code_fails_both_sides() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Chrome")).unwrap();
    let m = master();
    let wrong = if link.code.starts_with('A') {
        "BBBBBBBB"
    } else {
        "AAAAAAAA"
    };
    let _ = block_on(link_approve_typed_with_master(
        &relay,
        &m,
        &link.link_id,
        wrong,
    ));
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Waiting
    );
    // Approver: confirmation fails, nothing sealed.
    let e = block_on(link_approve_typed_with_master(
        &relay,
        &m,
        &link.link_id,
        wrong,
    ))
    .unwrap_err();
    assert!(matches!(e, PassError::Auth(c) if c == "confirmation_failed"));
    assert!(relay.0.borrow().rows[&link.link_id].approval.is_none());
    // New device: sees the link end.
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Denied
    );
}

#[test]
fn expired_and_denied_links_error() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Edge")).unwrap();
    relay.set_status(&link.link_id, "expired");
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Expired
    );
    assert!(block_on(link_poll(&relay, &link.link_id)).is_err());
    assert!(block_on(link_finish(&mut signed_in(&relay), &link.link_id, "pw")).is_err());
    // Approver on an expired link.
    let e = block_on(link_approve_typed_with_master(
        &relay,
        &master(),
        &link.link_id,
        &link.code,
    ));
    assert!(e.is_err());

    let link = block_on(link_start(&relay, "Edge")).unwrap();
    block_on(link_deny(&relay, &link.link_id)).unwrap();
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Denied
    );
}

#[test]
fn qr_path_stays_inside_its_box() {
    let (path, size) = {
        let relay = Fake::default();
        let l = block_on(link_start(&relay, "X")).unwrap();
        (l.qr_svg_path, l.size)
    };
    // Every command stays inside the box.
    for seg in path.split('M').skip(1) {
        let (xy, rest) = seg.split_once('h').unwrap();
        let (x, y) = xy.split_once(' ').unwrap();
        let run: u32 = rest.split('v').next().unwrap().parse().unwrap();
        assert!(x.parse::<u32>().unwrap() + run <= size && y.parse::<u32>().unwrap() < size);
    }
}

#[test]
fn link_cancel_drops_an_approved_key() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Firefox on Linux")).unwrap();
    let payload = link_qr_payload(&link.link_id).unwrap();
    approve_qr(&relay, &link, &payload, &link.code);
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Approved
    );
    link_cancel(&link.link_id);
    // The approved master key is gone: finishing is refused as an unknown link.
    assert!(block_on(link_finish(&mut signed_in(&relay), &link.link_id, "pw")).is_err());
    assert!(block_on(link_poll(&relay, &link.link_id)).is_err());
    link_cancel(&link.link_id); // idempotent
}

#[test]
fn link_clear_all_drops_an_approved_key() {
    let relay = Fake::default();
    let link = block_on(link_start(&relay, "Firefox on Linux")).unwrap();
    let payload = link_qr_payload(&link.link_id).unwrap();
    approve_qr(&relay, &link, &payload, &link.code);
    assert_eq!(
        block_on(link_poll(&relay, &link.link_id)).unwrap(),
        LinkStatus::Approved
    );
    link_clear_all(); // what lock and sign-out call
    assert!(block_on(link_finish(&mut signed_in(&relay), &link.link_id, "pw")).is_err());
    assert!(link_qr_payload(&link.link_id).is_none());
}

#[test]
fn sealed_blob_from_before_the_dedupe_still_opens() {
    // The old copies' format: salt(16) || blob(kek = derive_master_key(password, salt)).
    let salt = [9u8; 16];
    let kek = beebeeb_core::kdf::derive_master_key("old pw", &salt).unwrap();
    let blob = beebeeb_core::blob::encrypt_blob(&kek.to_bytes(), &MASTER).unwrap();
    let mut old = salt.to_vec();
    old.extend_from_slice(&blob);
    let m = beebeeb_pass::persist::open_master(&old, "old pw").unwrap();
    assert_eq!(m.to_bytes()[..], MASTER[..]);
    let fresh = beebeeb_pass::persist::seal_master("old pw", &m).unwrap();
    assert_eq!(open_sealed(&fresh, "old pw"), Some(MASTER));
}

/// Records each request and answers from a fixed script (the relay's lookup-by-* shapes).
struct Lookup {
    seen: RefCell<Vec<(String, Value)>>,
    status: u16,
}

impl HttpDriver for Lookup {
    async fn request(
        &self,
        _method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let body: Value = body
            .map(|b| serde_json::from_str(&b).unwrap())
            .unwrap_or(Value::Null);
        self.seen.borrow_mut().push((path.into(), body));
        // The real start-anon route also returns the per-link bearer secret (server c7/c9b); lookups do not.
        let mut view = json!({"id": "lnk-9", "session_id": "x", "public_key": "x", "device_name": "iPhone (new)",
            "device_kind": "ios", "status": "pending", "created_at": "2026-11-18T10:00:00Z",
            "expires_at": "2026-11-18T10:10:00Z", "pairing_code": "ABCDE-FGHJK"});
        if path.ends_with("/link/start-anon") {
            view["link_secret"] = json!("bearer-secret");
        }
        Ok((
            self.status,
            if self.status == 200 {
                view.to_string()
            } else {
                "{}".into()
            },
        ))
    }
}

#[test]
fn lookup_by_session_takes_the_qr_text_and_keeps_v2() {
    let relay = Lookup {
        seen: RefCell::new(vec![]),
        status: 200,
    };
    let link = block_on(link_start_anon(&relay, "iPhone (new)")).unwrap();
    assert_eq!(link.pairing_code, "ABCDE-FGHJK");
    let qr = link_qr_payload(&link.link_id).unwrap();
    assert!(qr.starts_with("beebeeb-link:v2:"), "the QR stays v2");
    let sid = STANDARD.encode(DeviceLinkQr::parse(&qr).unwrap().session_id());
    relay.seen.borrow_mut().clear();
    let info = block_on(link_lookup_by_session(&relay, &qr)).unwrap();
    assert_eq!(info.link_id, "lnk-9");
    assert_eq!(info.device_name, "iPhone (new)");
    assert_eq!(
        relay.seen.borrow()[0].0,
        "/v1/devices/link/lookup-by-session"
    );
    assert_eq!(relay.seen.borrow()[0].1["session_id"], sid.as_str());
    block_on(link_lookup_by_session(&relay, &sid)).unwrap();
    let n = relay.seen.borrow().len();
    assert!(block_on(link_lookup_by_session(&relay, "nope")).is_err());
    assert!(block_on(link_lookup_by_session(&relay, "beebeeb-link:v1:AAAA")).is_err());
    assert_eq!(
        relay.seen.borrow().len(),
        n,
        "bad input never reaches the relay"
    );
    link_cancel(&link.link_id);
}

#[test]
fn lookup_by_code_normalises_and_a_miss_is_an_error() {
    let relay = Lookup {
        seen: RefCell::new(vec![]),
        status: 200,
    };
    let info = block_on(link_lookup_by_code(&relay, " abcde-fghjk ")).unwrap();
    assert_eq!(info.link_id, "lnk-9");
    assert_eq!(relay.seen.borrow()[0].0, "/v1/devices/link/lookup-by-code");
    assert_eq!(relay.seen.borrow()[0].1["code"], "ABCDEFGHJK");
    block_on(link_lookup_by_code(&relay, "oOiIl-00000")).unwrap();
    assert_eq!(relay.seen.borrow()[1].1["code"], "0011100000");
    assert!(block_on(link_lookup_by_code(&relay, "ABCDE")).is_err());
    assert!(block_on(link_lookup_by_code(&relay, "ABCDE-FGHJU")).is_err());
    assert_eq!(relay.seen.borrow().len(), 2);
    let miss = Lookup {
        seen: RefCell::new(vec![]),
        status: 404,
    };
    assert!(block_on(link_lookup_by_code(&miss, "ABCDE-FGHJK")).is_err());
}
