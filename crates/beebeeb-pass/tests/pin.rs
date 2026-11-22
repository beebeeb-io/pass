//! PIN set/unlock against a fake server that behaves like the epic's `/v1/pass/pin` routes.

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::kdf::{MasterKey, derive_master_key};
use beebeeb_pass::TransportError;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::pin::{PinFailure, PinRecord, pin_remove, pin_set, pin_unlock, pin_valid};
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

const DEV: &str = "11111111-2222-4333-8444-555555555555";

#[derive(Default)]
struct Server {
    /// device_id -> (sha256(verifier), share, failures)
    rows: Vec<(String, Vec<u8>, Vec<u8>, u8)>,
    /// (method, path, public, body)
    log: Vec<(String, String, bool, String)>,
    next_share: u8,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Server>>);

impl Fake {
    fn handle(
        &self,
        method: &str,
        path: &str,
        public: bool,
        body: Option<String>,
    ) -> (u16, String) {
        let mut s = self.0.borrow_mut();
        let body = body.unwrap_or_default();
        s.log
            .push((method.into(), path.into(), public, body.clone()));
        let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let dev = v["device_id"].as_str().unwrap_or_default().to_string();
        let ver = STANDARD
            .decode(v["verifier"].as_str().unwrap_or_default())
            .unwrap_or_default();
        match (method, path) {
            ("POST", "/v1/pass/pin") => {
                s.next_share += 1;
                let share = vec![s.next_share; 32];
                s.rows.retain(|r| r.0 != dev);
                s.rows
                    .push((dev, Sha256::digest(&ver).to_vec(), share.clone(), 0));
                (
                    200,
                    format!(r#"{{"server_share":"{}"}}"#, STANDARD.encode(share)),
                )
            }
            ("POST", "/v1/pass/pin/unlock") => {
                assert!(public, "unlock must be unauthenticated");
                let Some(i) = s.rows.iter().position(|r| r.0 == dev) else {
                    return (410, String::new());
                };
                if s.rows[i].1 == Sha256::digest(&ver).to_vec() {
                    s.rows[i].3 = 0;
                    return (
                        200,
                        format!(r#"{{"server_share":"{}"}}"#, STANDARD.encode(&s.rows[i].2)),
                    );
                }
                s.rows[i].3 += 1;
                if s.rows[i].3 >= 3 {
                    s.rows.remove(i);
                    (410, String::new())
                } else {
                    (401, format!(r#"{{"attempts_left":{}}}"#, 3 - s.rows[i].3))
                }
            }
            ("DELETE", p) if p == format!("/v1/pass/pin/{DEV}") => {
                s.rows.retain(|r| r.0 != DEV);
                (204, String::new())
            }
            _ => (404, String::new()),
        }
    }
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Ok(self.handle(m, p, false, b))
    }
    async fn request_public(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Ok(self.handle(m, p, true, b))
    }
}

fn master() -> MasterKey {
    MasterKey::from_bytes([7u8; 32])
}

fn setup(pin: &str) -> (Fake, PinRecord) {
    let f = Fake::default();
    let rec = block_on(pin_set(&f, &master(), pin, DEV)).unwrap();
    (f, rec)
}

#[test]
fn validates_six_digits() {
    assert!(pin_valid("012345"));
    for bad in [
        "",
        "12345",
        "1234567",
        "12345a",
        "１２３４５６",
        "12 456",
        "-12345",
    ] {
        assert!(!pin_valid(bad), "{bad}");
    }
    let f = Fake::default();
    assert!(block_on(pin_set(&f, &master(), "12345", DEV)).is_err());
    assert!(f.0.borrow().log.is_empty());
}

#[test]
fn set_then_unlock_round_trip() {
    let (f, rec) = setup("123456");
    assert_eq!(rec.v, 1);
    assert_eq!(rec.salt.len(), 16);
    let mk = block_on(pin_unlock(&f, &rec, "123456", DEV))
        .unwrap()
        .unwrap();
    assert_eq!(mk.to_bytes()[..], [7u8; 32]);
}

#[test]
fn wrong_pin_reports_attempts_left_then_410() {
    let (f, rec) = setup("123456");
    let r = |pin| block_on(pin_unlock(&f, &rec, pin, DEV)).unwrap().err();
    assert_eq!(r("000000"), Some(PinFailure::Wrong { attempts_left: 2 }));
    assert_eq!(r("000001"), Some(PinFailure::Wrong { attempts_left: 1 }));
    assert_eq!(r("000002"), Some(PinFailure::Exhausted));
    // The row is gone: even the right PIN gets 410 now.
    assert_eq!(r("123456"), Some(PinFailure::Exhausted));
}

#[test]
fn verifier_is_not_the_pin_key() {
    let (f, rec) = setup("654321");
    let a = derive_master_key("654321", &rec.salt).unwrap().to_bytes();
    let log = f.0.borrow().log.clone();
    let body = &log[0].3;
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    let verifier = STANDARD.decode(v["verifier"].as_str().unwrap()).unwrap();
    assert_eq!(verifier.len(), 32);
    assert_ne!(verifier[..], a[..]);
    assert!(!verifier.windows(32).any(|w| w == &a[..]));
    // Nothing on the wire carries the PIN or `a`, raw or encoded.
    for (_, path, _, b) in &log {
        assert!(!b.contains("654321") && !path.contains("654321"));
        assert!(!b.contains(&STANDARD.encode(&a[..])));
    }
    // The blob is not decryptable from the verifier or from `a` alone (the share is missing).
    assert!(beebeeb_core::blob::decrypt_blob(&a, &rec.blob).is_err());
    let vk: [u8; 32] = verifier.try_into().unwrap();
    assert!(beebeeb_core::blob::decrypt_blob(&vk, &rec.blob).is_err());
}

#[test]
fn blob_from_another_device_or_share_fails() {
    let (f, rec) = setup("123456");
    // Another device id: the server has no such row (410), and nothing opens.
    let other = "99999999-2222-4333-8444-555555555555";
    assert_eq!(
        block_on(pin_unlock(&f, &rec, "123456", other))
            .unwrap()
            .err(),
        Some(PinFailure::Exhausted)
    );

    // Another device with its own PIN and share: the first record's blob stays closed under its share.
    let f2 = Fake::default();
    f2.0.borrow_mut().next_share = 50;
    let rec2 = block_on(pin_set(&f2, &master(), "123456", DEV)).unwrap();
    assert!(
        block_on(pin_unlock(&f2, &rec2, "123456", DEV))
            .unwrap()
            .is_ok()
    );
    // Same PIN, same salt, different server share (as after a re-set on the server): the blob fails.
    let swapped = PinRecord {
        v: 1,
        salt: rec2.salt.clone(),
        blob: rec.blob.clone(),
    };
    assert!(matches!(
        block_on(pin_unlock(&f2, &swapped, "123456", DEV)),
        Err(beebeeb_pass::PassError::Decrypt)
    ));
    // Another salt, same share: the verifier no longer matches (401), not a key.
    let mut rec3 = rec.clone();
    rec3.salt[0] ^= 1;
    assert_eq!(
        block_on(pin_unlock(&f, &rec3, "123456", DEV))
            .unwrap()
            .err(),
        Some(PinFailure::Wrong { attempts_left: 2 })
    );
}

#[test]
fn remove_deletes_the_row() {
    let (f, rec) = setup("123456");
    block_on(pin_remove(&f, DEV)).unwrap();
    assert_eq!(
        block_on(pin_unlock(&f, &rec, "123456", DEV)).unwrap().err(),
        Some(PinFailure::Exhausted)
    );
    assert!(block_on(pin_remove(&f, "../x")).is_err());
}
