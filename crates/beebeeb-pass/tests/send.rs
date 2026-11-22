//! Send links against a fake server: round trip, wrong key, password, 410, and the link key never on the wire.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::api::*;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{CachedItem, MemoryCache, PassCache};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Attachment, Field, FieldKind, Item, ItemType};
use beebeeb_pass::send::*;
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::{PassError, TransportError};
use uuid::Uuid;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

struct NoTransport;
impl PassTransport for NoTransport {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        unreachable!()
    }
    async fn create_vault(&self, _: &CreateVault) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn list_items(&self, _: &Uuid, _: u64) -> Result<ItemsResponse, TransportError> {
        unreachable!()
    }
    async fn put_item(&self, _: &Uuid, _: &Uuid, _: &PutItem) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        unreachable!()
    }
}

#[derive(Default)]
struct Server {
    /// (id, ciphertext, password, views_left)
    sends: Vec<(String, String, Option<String>, Option<u32>)>,
    /// method, path, body, public
    log: Vec<(String, String, String, bool)>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Server>>);

impl Fake {
    fn handle(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        public: bool,
    ) -> (u16, String) {
        let body = body.unwrap_or_default();
        let mut s = self.0.borrow_mut();
        s.log
            .push((method.into(), path.into(), body.clone(), public));
        let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        match (method, path) {
            ("POST", "/v1/pass/send") => {
                assert!(!public);
                let max = v["max_views"].as_u64().map(|m| m as u32);
                s.sends.push((
                    v["id"].as_str().unwrap().into(),
                    v["ciphertext"].as_str().unwrap().into(),
                    v["password"].as_str().map(String::from),
                    max,
                ));
                (201, "{}".into())
            }
            ("GET", "/v1/pass/send") => {
                let rows: Vec<_> = s
                    .sends
                    .iter()
                    .map(|(id, _, p, m)| serde_json::json!({"id": id, "created_at": "2026-11-18T10:00:00Z", "expires_at": "2026-11-19T10:00:00Z", "max_views": m, "views": 0, "has_password": p.is_some(), "status": "active"}))
                    .collect();
                (200, serde_json::json!({"links": rows}).to_string())
            }
            ("DELETE", p) if p.starts_with("/v1/pass/send/") => {
                assert!(!public);
                let id = &p["/v1/pass/send/".len()..];
                s.sends.retain(|r| r.0 != id);
                (204, String::new())
            }
            (m, p) if p.starts_with("/v1/pass/send/") => {
                assert!(public);
                let rest = &p["/v1/pass/send/".len()..];
                let (id, open) = rest
                    .strip_suffix("/open")
                    .map(|i| (i, true))
                    .unwrap_or((rest, false));
                let Some(i) = s.sends.iter().position(|r| r.0 == id) else {
                    return (410, "gone".into());
                };
                let row = &mut s.sends[i];
                if open != row.2.is_some() || (m == "POST") != open {
                    return (401, "password".into());
                }
                if open && v["password"].as_str() != row.2.as_deref() {
                    return (403, "wrong".into());
                }
                if let Some(left) = row.3.as_mut() {
                    if *left == 0 {
                        return (410, "gone".into());
                    }
                    *left -= 1;
                }
                (200, serde_json::json!({"ciphertext": row.1}).to_string())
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
        Ok(self.handle(m, p, b, false))
    }
    async fn request_public(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Ok(self.handle(m, p, b, true))
    }
}

struct Setup {
    fake: Fake,
    auth: AuthSession<Fake>,
    client: SyncClient<NoTransport, MemoryCache>,
    vault: Uuid,
    item: Uuid,
}

fn setup() -> Setup {
    let fake = Fake::default();
    let mut auth = AuthSession::new(fake.clone());
    auth.adopt_session("tok");
    auth.unlock(&MasterKey::from_bytes([3u8; 32])).unwrap();
    let mut cache = MemoryCache::new();
    let (vault, item) = (Uuid::new_v4(), Uuid::new_v4());
    let mut it = Item::new(ItemType::Login, "Netflix", 1);
    it.fields
        .push(Field::new("password", FieldKind::Hidden, "hunter2-secret"));
    it.attachments.push(Attachment {
        id: "a1".into(),
        name: "scan.pdf".into(),
        mime: "application/pdf".into(),
        size: 3,
        chunks: 1,
        key: "QQ==".into(),
    });
    cache
        .put_item(
            &vault,
            &item,
            CachedItem {
                revision: 1,
                item: it,
            },
        )
        .unwrap();
    Setup {
        fake,
        auth,
        client: SyncClient::new(NoTransport, cache, MergePolicy::LastWriterWins),
        vault,
        item,
    }
}

fn key_of(url: &str) -> &str {
    url.split_once('#').unwrap().1
}

#[test]
fn round_trip_wrong_key_and_key_never_sent() {
    let mut s = setup();
    let c = block_on(send_create(
        &s.auth,
        &mut s.client,
        &s.vault,
        &s.item,
        3600,
        None,
        None,
    ))
    .unwrap();
    assert!(
        c.url
            .starts_with(&format!("https://pass.beebeeb.io/s/{}#", c.id))
    );
    let key = key_of(&c.url).to_string();

    let item = block_on(send_open(&s.fake, &c.id, &key, None)).unwrap();
    assert_eq!(item.title, "Netflix");
    assert_eq!(item.fields[0].value, "hunter2-secret");
    assert!(
        item.attachments.is_empty(),
        "attachments never travel in a Send"
    );

    // wrong key (same length) and malformed key
    let wrong = "A".repeat(key.len());
    assert!(matches!(
        block_on(send_open(&s.fake, &c.id, &wrong, None)),
        Err(PassError::Decrypt)
    ));
    assert!(matches!(
        block_on(send_open(&s.fake, &c.id, "short", None)),
        Err(PassError::Format(_))
    ));

    // the server holds ciphertext only, and nothing sent contains the key or the plaintext
    block_on(send_list(&s.auth)).unwrap();
    for (m, p, b, _) in &s.fake.0.borrow().log {
        for hay in [p, b] {
            assert!(!hay.contains(&key), "{m} {p} leaked the link key");
            assert!(!hay.contains("hunter2-secret") && !hay.contains("Netflix"));
        }
    }
    // an open for the wrong id fails the AAD
    let other = Uuid::new_v4().to_string();
    {
        let mut srv = s.fake.0.borrow_mut();
        let ct = srv.sends[0].1.clone();
        srv.sends.push((other.clone(), ct, None, None));
    }
    assert!(matches!(
        block_on(send_open(&s.fake, &other, &key, None)),
        Err(PassError::Decrypt)
    ));
}

#[test]
fn password_410_list_and_revoke() {
    let mut s = setup();
    let c = block_on(send_create(
        &s.auth,
        &mut s.client,
        &s.vault,
        &s.item,
        7200,
        Some(1),
        Some("pw"),
    ))
    .unwrap();
    let key = key_of(&c.url).to_string();

    let list = block_on(send_list(&s.auth)).unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].has_password && list[0].max_views == Some(1));

    let err = block_on(send_open(&s.fake, &c.id, &key, None)).unwrap_err();
    assert!(matches!(
        err,
        PassError::Transport(TransportError::Http { status: 401, .. })
    ));
    let err = block_on(send_open(&s.fake, &c.id, &key, Some("nope"))).unwrap_err();
    assert!(matches!(
        err,
        PassError::Transport(TransportError::Http { status: 403, .. })
    ));
    assert_eq!(
        block_on(send_open(&s.fake, &c.id, &key, Some("pw")))
            .unwrap()
            .title,
        "Netflix"
    );
    // one view only: used up
    let err = block_on(send_open(&s.fake, &c.id, &key, Some("pw"))).unwrap_err();
    assert!(matches!(
        err,
        PassError::Transport(TransportError::Http { status: 410, .. })
    ));

    block_on(send_revoke(&s.auth, &c.id)).unwrap();
    assert!(block_on(send_list(&s.auth)).unwrap().is_empty());
    for (_, p, b, _) in &s.fake.0.borrow().log {
        assert!(!p.contains(&key) && !b.contains(&key));
    }
}

#[test]
fn bounds_and_locked() {
    let mut s = setup();
    assert!(matches!(
        block_on(send_create(
            &s.auth,
            &mut s.client,
            &s.vault,
            &s.item,
            10,
            None,
            None
        )),
        Err(PassError::Limit(_))
    ));
    assert!(matches!(
        block_on(send_create(
            &s.auth,
            &mut s.client,
            &s.vault,
            &s.item,
            3600,
            Some(0),
            None
        )),
        Err(PassError::Limit(_))
    ));
    assert!(matches!(
        block_on(send_revoke(&s.auth, "../x")),
        Err(PassError::Format(_))
    ));
    s.auth.lock();
    assert!(matches!(
        block_on(send_create(
            &s.auth,
            &mut s.client,
            &s.vault,
            &s.item,
            3600,
            None,
            None
        )),
        Err(PassError::Locked)
    ));
}

#[test]
fn requires_password_body_is_typed_error() {
    struct Pw;
    impl HttpDriver for Pw {
        async fn request(
            &self,
            _: &str,
            _: &str,
            _: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            unreachable!()
        }
        async fn request_public(
            &self,
            _: &str,
            _: &str,
            _: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            Ok((200, r#"{"requires_password":true}"#.into()))
        }
    }
    let key = "A".repeat(43);
    match block_on(send_open(&Pw, "abc", &key, None)) {
        Err(PassError::Auth(c)) => assert_eq!(c, "password_required"),
        other => panic!("{other:?}"),
    }
}
