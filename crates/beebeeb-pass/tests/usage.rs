//! Last-use sync: newest per key wins across two devices; an item's own fields and revision never change.
use beebeeb_pass::api::*;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::usage::{UsageMap, MAX_AGE_MS, MAX_KEYS_PER_ITEM};
use beebeeb_pass::TransportError;
use std::sync::Arc;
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

/// One shared "server" (an in-memory store) that both devices talk to.
#[derive(Clone)]
struct Shared(Arc<LocalTransport<MemoryBackend>>);

impl PassTransport for Shared {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        self.0.list_vaults().await
    }
    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        self.0.create_vault(b).await
    }
    async fn update_vault(&self, v: &Uuid, b: &UpdateVault) -> Result<u64, TransportError> {
        self.0.update_vault(v, b).await
    }
    async fn list_items(&self, v: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        self.0.list_items(v, since).await
    }
    async fn put_item(&self, v: &Uuid, i: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        self.0.put_item(v, i, b).await
    }
    async fn delete_item(&self, v: &Uuid, i: &Uuid, base: u64) -> Result<u64, TransportError> {
        self.0.delete_item(v, i, base).await
    }
    async fn item_history(&self, v: &Uuid, i: &Uuid) -> Result<HistoryResponse, TransportError> {
        self.0.item_history(v, i).await
    }
    async fn usage_get(&self, v: &Uuid) -> Result<Option<String>, TransportError> {
        self.0.usage_get(v).await
    }
    async fn usage_put(&self, v: &Uuid, s: &str) -> Result<(), TransportError> {
        self.0.usage_put(v, s).await
    }
}

type Client = SyncClient<Shared, MemoryCache>;

fn two_devices() -> (Client, Client, Uuid) {
    let server = Shared(Arc::new(
        block_on(LocalTransport::open(MemoryBackend::default())).unwrap(),
    ));
    let vault = Uuid::new_v4();
    let mk = || {
        let mut c = SyncClient::new(
            server.clone(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
        c.add_vault_key(vault, VaultKey::from_bytes([9u8; 32]));
        c
    };
    let (a, b) = (mk(), mk());
    block_on(server.create_vault(&CreateVault {
        id: vault,
        wrapped_key: b64(b"w"),
        encrypted_meta: b64(b"m"),
    }))
    .unwrap();
    (a, b, vault)
}

#[test]
fn maps_merge_newest_wins_per_key() {
    let mut a = UsageMap::default();
    a.record("i1", "x.com", 100);
    a.record("i1", "y.com", 500);
    let mut b = UsageMap::default();
    b.record("i1", "x.com", 300);
    b.record("i1", "y.com", 200);
    b.record("i2", "z.com", 7);
    a.merge(&b);
    assert_eq!(a.0["i1"]["x.com"], 300);
    assert_eq!(a.0["i1"]["y.com"], 500);
    assert_eq!(a.0["i2"]["z.com"], 7);
}

#[test]
fn prune_limits_keys_and_age() {
    let mut m = UsageMap::default();
    let now = 10 * MAX_AGE_MS;
    for n in 0..30 {
        m.record("i", &format!("h{n}.com"), now - n);
    }
    m.record("i", "old.com", now - MAX_AGE_MS - 1);
    m.record("gone", "old.com", 1);
    m.prune(now);
    assert_eq!(m.0["i"].len(), MAX_KEYS_PER_ITEM);
    assert!(m.0["i"].contains_key("h0.com") && !m.0["i"].contains_key("h29.com"));
    assert!(!m.0.contains_key("gone"));
}

#[test]
fn two_devices_converge_and_items_are_untouched() {
    let (mut a, mut b, v) = two_devices();
    let item_id = Uuid::new_v4();
    let item = Item::new(ItemType::Login, "Site", 1);
    let saved = block_on(a.save_item(&v, &item_id, item.clone())).unwrap();
    let id = item_id.to_string();

    block_on(a.record_use(&v, &id, "x.com", 1000)).unwrap();
    block_on(b.record_use(&v, &id, "x.com", 2000)).unwrap();
    block_on(a.record_use(&v, &id, "y.com", 3000)).unwrap();
    block_on(b.record_use(&v, &id, "x.com", 1500)).unwrap(); // older: ignored

    let la = block_on(a.last_used(&v)).unwrap();
    let lb = block_on(b.last_used(&v)).unwrap();
    assert_eq!(la, lb);
    assert_eq!(la[&id]["x.com"], 2000);
    assert_eq!(la[&id]["y.com"], 3000);

    // No item revision, no history, item fields intact.
    let rep = block_on(b.pull(&v)).unwrap();
    assert_eq!(rep.updated, vec![item_id]);
    assert_eq!(rep.revision, saved.revision);
    let got = b.cache().get_item(&v, &item_id).unwrap().unwrap();
    assert_eq!(got.item.title, "Site");
    assert_eq!(got.revision, saved.revision);
    assert!(block_on(a.transport().item_history(&v, &item_id))
        .unwrap()
        .revisions
        .is_empty());
}
