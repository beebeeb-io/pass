//! Health categories on a fixture vault; the breach lookup sends only the 5-hex SHA-1 prefix.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_pass::api::*;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{CachedItem, MemoryCache, PassCache};
use beebeeb_pass::health::{self, Flag};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::TransportError;
use sha1::{Digest, Sha1};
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

/// Health reads the cache only: the transport is never called.
struct NoNet;
impl PassTransport for NoNet {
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

fn sha1_hex(s: &str) -> String {
    Sha1::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect()
}

#[derive(Clone)]
struct Fake {
    paths: Rc<RefCell<Vec<String>>>,
    /// Full SHA-1 hex of the passwords the corpus "knows".
    known: Rc<Vec<String>>,
}
impl HttpDriver for Fake {
    async fn request(
        &self,
        m: &str,
        p: &str,
        b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        assert_eq!(m, "GET");
        assert!(b.is_none());
        self.paths.borrow_mut().push(p.to_string());
        let prefix = p.strip_prefix("/v1/pass/breach/").expect("breach path");
        assert_eq!(prefix.len(), 5, "only the 5-char prefix may be sent");
        let mut body = String::from("0000000000000000000000000000000000A:0\r\n"); // padding row
        for h in self.known.iter().filter(|h| h.starts_with(prefix)) {
            body += &format!("{}:7\r\n", &h[5..]);
        }
        Ok((200, body))
    }
}

const NOW: i64 = 1_800_000_000_000;
const YEAR: i64 = 365 * 24 * 3600 * 1000;

fn login(title: &str, url: &str, pw: &str, updated: i64) -> Item {
    let mut i = Item::new(ItemType::Login, title, updated);
    i.fields.push(Field::new("Username", FieldKind::Text, "me"));
    i.fields.push(Field::new("Password", FieldKind::Hidden, pw));
    if !url.is_empty() {
        i.urls.push(url.into());
    }
    i.updated = updated;
    i
}

fn flag(v: Uuid, i: Uuid) -> Flag {
    Flag {
        vault_id: v,
        item_id: i,
    }
}

#[test]
fn every_category_on_a_fixture_vault_and_only_the_prefix_leaves() {
    let strong = |n: u8| format!("k9#Vq!2mZr$Lw8@xPt5&Nb-{n}");
    let leaked = "Tr0ub4dor&3xylophone-Quartz"; // strong but in the "corpus"
    let v = Uuid::new_v4();
    let ids: Vec<Uuid> = (0..9).map(|_| Uuid::new_v4()).collect();

    let mut with_totp = login("github", "https://github.com", &strong(1), NOW);
    with_totp.totp = Some("JBSWY3DPEHPK3PXP".into());
    let mut trashed = login("gone", "http://old.example", "password", NOW);
    trashed.trashed = Some(NOW);
    let items = vec![
        login("weak", "https://example.org", "password1", NOW), // 0 weak
        login("reuse-a", "https://a.example", "shared-Pass-9283-zq", NOW), // 1 reused
        login("reuse-b", "https://b.example", "shared-Pass-9283-zq", NOW), // 2 reused
        login("plain", "http://insecure.example/login", &strong(2), NOW), // 3 http
        login("no2fa", "https://www.github.com/login", &strong(3), NOW), // 4 missing 2fa
        with_totp,                                              // 5 has totp
        login("old", "https://old.example", &strong(4), NOW - YEAR - 1000), // 6 old
        login("leaked", "https://leak.example", leaked, NOW),   // 7 breached
        trashed,                                                // 8 ignored
    ];
    let mut cache = MemoryCache::new();
    for (id, item) in ids.iter().zip(items) {
        cache
            .put_item(&v, id, CachedItem { revision: 1, item })
            .unwrap();
    }
    let mut client = SyncClient::new(NoNet, cache, MergePolicy::LastWriterWins);

    let drv = Fake {
        paths: Default::default(),
        known: Rc::new(vec![sha1_hex(leaked)]),
    };
    let mut auth = AuthSession::new(drv.clone());
    auth.assume_signed_in();

    let r = block_on(health::health_report(&auth, &mut client, &[v], NOW)).unwrap();

    assert_eq!(r.weak, vec![flag(v, ids[0])]);
    // Item ids are random and the cache lists by id, so the order inside a group is not fixed.
    let mut reused = r.reused.clone();
    let mut want = vec![flag(v, ids[1]), flag(v, ids[2])];
    reused.iter_mut().for_each(|g| g.sort_by_key(|f| f.item_id));
    want.sort_by_key(|f| f.item_id);
    assert_eq!(reused, vec![want]);
    assert_eq!(r.http, vec![flag(v, ids[3])]);
    assert_eq!(r.missing_2fa, vec![flag(v, ids[4])]);
    assert_eq!(r.old, vec![flag(v, ids[6])]);
    assert_eq!(r.breached, vec![flag(v, ids[7])]);

    // JS shape.
    let j = serde_json::to_value(&r).unwrap();
    assert!(j.get("missing2fa").is_some());

    // One lookup per distinct password (7), each carrying exactly the 5-char prefix and nothing else.
    let paths = drv.paths.borrow();
    assert_eq!(paths.len(), 7);
    for p in paths.iter() {
        let prefix = p.strip_prefix("/v1/pass/breach/").unwrap();
        assert_eq!(prefix.len(), 5);
        assert!(prefix.chars().all(|c| c.is_ascii_hexdigit()));
    }
    assert!(paths.contains(&format!("/v1/pass/breach/{}", &sha1_hex(leaked)[..5])));
}

#[test]
fn breach_check_compares_the_suffix_locally() {
    let drv = Fake {
        paths: Default::default(),
        known: Rc::new(vec![sha1_hex("hunter2")]),
    };
    let mut auth = AuthSession::new(drv.clone());
    auth.assume_signed_in();
    assert_eq!(block_on(health::breach_check(&auth, "hunter2")).unwrap(), 7);
    assert_eq!(
        block_on(health::breach_check(&auth, "an-unlisted-Passphrase-77")).unwrap(),
        0
    );
    assert!(!drv.paths.borrow().iter().any(|p| p.contains("hunter2")));
}

#[test]
fn local_report_has_every_category_but_breached_and_no_network() {
    let (v, a, b) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let now = 2_000_000_000_000;
    let items = vec![
        (v, a, login("a", "http://x.example", "password1", now)),
        (
            v,
            b,
            login(
                "b",
                "https://y.example",
                "password1",
                now - 400 * 24 * 3600 * 1000,
            ),
        ),
    ];
    let r = health::local_report(&items, now);
    assert_eq!(r.weak.len(), 2);
    assert_eq!(r.reused, vec![vec![flag(v, a), flag(v, b)]]);
    assert_eq!(r.http, vec![flag(v, a)]);
    assert_eq!(r.old, vec![flag(v, b)]);
    assert!(r.breached.is_empty());
}

#[test]
fn strength_scores() {
    assert!(health::strength("password").score < 3);
    assert!(health::strength("k9#Vq!2mZr$Lw8@xPt5&Nb").score >= 3);
    assert!(health::strength("k9#Vq!2mZr$Lw8@xPt5&Nb").bits > health::strength("abc").bits);
}

/// A node without a loaded corpus answers 503: the report stays fail-open (not breached), like the old 404.
#[derive(Clone)]
struct Down(u16, &'static str);
impl HttpDriver for Down {
    async fn request(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Ok((self.0, self.1.into()))
    }
}

#[test]
fn breach_check_is_fail_open_on_503_but_not_on_other_errors() {
    let mut auth = AuthSession::new(Down(503, r#"{"error":"no_corpus"}"#));
    auth.assume_signed_in();
    assert_eq!(block_on(health::breach_check(&auth, "hunter2")).unwrap(), 0);
    let mut auth = AuthSession::new(Down(500, "boom"));
    auth.assume_signed_in();
    assert!(block_on(health::breach_check(&auth, "hunter2")).is_err());
}
