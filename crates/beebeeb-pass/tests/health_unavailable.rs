//! A node without a breach corpus (503): one request, then the breach lookup stops; the other lists stay.

use std::cell::Cell;

use beebeeb_pass::api::*;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::cache::{CachedItem, MemoryCache, PassCache};
use beebeeb_pass::health;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::TransportError;
use std::rc::Rc;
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

fn login(title: &str, pw: &str, updated: i64) -> Item {
    let mut i = Item::new(ItemType::Login, title, updated);
    i.fields.push(Field::new("Password", FieldKind::Hidden, pw));
    i
}

struct Down(Rc<Cell<usize>>);
impl HttpDriver for Down {
    async fn request(
        &self,
        _: &str,
        _: &str,
        _: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.set(self.0.get() + 1);
        Ok((503, r#"{"error":"unavailable"}"#.into()))
    }
}

#[test]
fn a_503_stops_the_breach_lookup_after_one_request_and_keeps_the_rest() {
    let v = Uuid::new_v4();
    // Distinct strong passwords, so 20 distinct prefixes would be 20 requests.
    let mut cache2 = MemoryCache::new();
    for n in 0..20 {
        let item = login(
            &format!("i{n}"),
            &format!("k9#Vq!2mZr$Lw8@xPt5&Nb-{n}"),
            1_000_000,
        );
        cache2
            .put_item(&v, &Uuid::new_v4(), CachedItem { revision: 1, item })
            .unwrap();
    }
    cache2
        .put_item(
            &v,
            &Uuid::new_v4(),
            CachedItem {
                revision: 1,
                item: login("weak", "password1", 1_000_000),
            },
        )
        .unwrap();
    let mut client = SyncClient::new(NoNet, cache2, MergePolicy::LastWriterWins);
    let calls = Rc::new(Cell::new(0));
    let mut auth = AuthSession::new(Down(calls.clone()));
    auth.assume_signed_in();
    let r = block_on(health::health_report(&auth, &mut client, &[v], 1_000_000)).unwrap();
    assert_eq!(calls.get(), 1);
    assert!(r.breach_unavailable);
    assert!(r.breached.is_empty());
    assert_eq!(r.weak.len(), 1);
    // A second run inside the cooldown makes no request at all.
    block_on(health::health_report(&auth, &mut client, &[v], 1_000_500)).unwrap();
    assert_eq!(calls.get(), 1);
}
