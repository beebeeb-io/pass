//! Resume share against a fake server that behaves like the `/v1/pass/resume` routes.
use std::cell::RefCell;
use std::rc::Rc;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::resume::{export_resume, open_resume, share_get, share_remove, share_set};
use beebeeb_pass::TransportError;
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

/// (device_id, sha256(verifier), share)
type Row = (String, Vec<u8>, Vec<u8>);

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<Row>>>);

impl Fake {
    fn handle(&self, m: &str, p: &str, public: bool, b: Option<String>) -> (u16, String) {
        let mut rows = self.0.borrow_mut();
        let v: serde_json::Value = serde_json::from_str(&b.unwrap_or_default()).unwrap_or_default();
        let dev = v["device_id"].as_str().unwrap_or_default().to_string();
        let ver = STANDARD
            .decode(v["verifier"].as_str().unwrap_or_default())
            .unwrap_or_default();
        match (m, p) {
            ("POST", "/v1/pass/resume") => {
                assert!(!public);
                let share = vec![rows.len() as u8 + 1; 32];
                rows.retain(|r| r.0 != dev);
                rows.push((dev, Sha256::digest(&ver).to_vec(), share.clone()));
                (
                    200,
                    format!(r#"{{"server_share":"{}"}}"#, STANDARD.encode(share)),
                )
            }
            ("POST", "/v1/pass/resume/unlock") => {
                assert!(public, "unlock is public: the session is locked");
                match rows
                    .iter()
                    .find(|r| r.0 == dev && r.1 == Sha256::digest(&ver).to_vec())
                {
                    Some(r) => (
                        200,
                        format!(r#"{{"server_share":"{}"}}"#, STANDARD.encode(&r.2)),
                    ),
                    None => (410, String::new()),
                }
            }
            ("DELETE", p) if p == format!("/v1/pass/resume/{DEV}") => {
                rows.retain(|r| r.0 != DEV);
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

#[test]
fn a_revoked_share_kills_the_record() {
    let f = Fake::default();
    let r = [3u8; 32];
    let master = MasterKey::from_bytes([7u8; 32]);
    let share = block_on(share_set(&f, &r, DEV, Some(15))).unwrap();
    let blob = export_resume(&master, &r, Some(&share)).unwrap();

    // Later, locked: the share comes back and the blob opens.
    let again = block_on(share_get(&f, &r, DEV)).unwrap().expect("held");
    assert_eq!(
        open_resume(&blob, &r, Some(&again)).unwrap().to_bytes()[..],
        [7u8; 32]
    );
    // A wrong r gets nothing from the server.
    assert!(block_on(share_get(&f, &[4u8; 32], DEV)).unwrap().is_none());

    // The server forgets it (sign-out elsewhere, device removed): the profile copy is dead.
    block_on(share_remove(&f, DEV)).unwrap();
    assert!(block_on(share_get(&f, &r, DEV)).unwrap().is_none());
}

#[test]
fn a_server_without_the_route_is_an_error_not_a_share() {
    struct Old;
    impl HttpDriver for Old {
        async fn request(
            &self,
            _: &str,
            _: &str,
            _: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            Ok((404, String::new()))
        }
    }
    assert!(block_on(share_set(&Old, &[1u8; 32], DEV, None)).is_err());
}
