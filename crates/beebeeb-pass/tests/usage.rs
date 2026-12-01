//! Last-use sync: newest per key wins across two devices; an item's own fields and revision never change.
use beebeeb_pass::TransportError;
use beebeeb_pass::api::*;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::usage::{MAX_AGE_MS, MAX_KEYS_PER_ITEM, UsageMap};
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
    async fn usage_get(&self, v: &Uuid) -> Result<UsageBlob, TransportError> {
        self.0.usage_get(v).await
    }
    async fn usage_put(&self, v: &Uuid, s: &str, ver: u64) -> Result<u64, TransportError> {
        self.0.usage_put(v, s, ver).await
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
    assert!(
        block_on(a.transport().item_history(&v, &item_id))
            .unwrap()
            .revisions
            .is_empty()
    );
}

// --- Over the HTTP mapping: a mock server that speaks the usage routes, two devices, separate state. ---

use beebeeb_pass::envelope::{ItemKey, encrypt_item_with_key};
use beebeeb_pass::http::{HttpDriver, HttpTransport};
use beebeeb_pass::usage::USAGE_BLOB_ID;
use std::sync::Mutex;

#[derive(Default)]
struct MockState {
    blob: Option<String>,
    version: u64,
    /// A foreign write that lands just before the next PUT (forces one 409).
    race: Option<String>,
    puts: u32,
}

#[derive(Clone, Default)]
struct MockServer(Arc<Mutex<MockState>>);

impl HttpDriver for MockServer {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        assert!(path.ends_with("/usage"), "unexpected {path}");
        let mut s = self.0.lock().unwrap();
        match method {
            "GET" => Ok((
                200,
                serde_json::json!({"blob": s.blob, "version": s.version}).to_string(),
            )),
            "PUT" => {
                s.puts += 1;
                if let Some(r) = s.race.take() {
                    s.blob = Some(r);
                    s.version += 1;
                }
                let b: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
                if b["expected_version"].as_u64().unwrap() != s.version {
                    let cur = s.version;
                    return Ok((
                        409,
                        serde_json::json!({"error":"version_conflict","current_version":cur})
                            .to_string(),
                    ));
                }
                s.blob = Some(b["blob"].as_str().unwrap().to_string());
                s.version += 1;
                Ok((200, serde_json::json!({"version": s.version}).to_string()))
            }
            _ => Ok((405, String::new())),
        }
    }
}

type HttpClient = SyncClient<HttpTransport<MockServer>, MemoryCache>;

fn http_device(server: &MockServer, vault: Uuid) -> HttpClient {
    let mut c = SyncClient::new(
        HttpTransport(server.clone()),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    c.add_vault_key(vault, VaultKey::from_bytes([9u8; 32]));
    c
}

#[test]
fn http_two_devices_rank_the_other_devices_use_first() {
    let server = MockServer::default();
    let vault = Uuid::new_v4();
    let (mut a, mut b) = (http_device(&server, vault), http_device(&server, vault));
    block_on(a.record_use(&vault, "item", "x.com", 5000)).unwrap();
    // B never used anything; after sync it sees A's use, and its own older use does not beat it.
    block_on(b.record_use(&vault, "item", "y.com", 1000)).unwrap();
    let lb = block_on(b.last_used(&vault)).unwrap();
    assert_eq!(lb["item"]["x.com"], 5000);
    let mut ranked: Vec<_> = lb["item"].iter().collect();
    ranked.sort_by_key(|(_, t)| std::cmp::Reverse(**t));
    assert_eq!(ranked[0].0, "x.com");
    assert_eq!(server.0.lock().unwrap().version, 2);
}

#[test]
fn http_put_conflict_gets_merges_and_retries() {
    let server = MockServer::default();
    let vault = Uuid::new_v4();
    let mut a = http_device(&server, vault);
    // Another device writes between A's get and A's put.
    let mut foreign = UsageMap::default();
    foreign.record("item", "z.com", 9000);
    let mut blob = Item::new(ItemType::Custom, "usage", 0);
    blob.notes = serde_json::to_string(&foreign).unwrap();
    let sealed = encrypt_item_with_key(
        &VaultKey::from_bytes([9u8; 32]),
        &ItemKey::generate(),
        &vault,
        &USAGE_BLOB_ID,
        &blob,
    )
    .unwrap();
    server.0.lock().unwrap().race = Some(b64(&sealed));

    block_on(a.record_use(&vault, "item", "x.com", 100)).unwrap();
    assert_eq!(server.0.lock().unwrap().puts, 2); // 409, then the retry
    let mut b = http_device(&server, vault);
    let lb = block_on(b.last_used(&vault)).unwrap();
    assert_eq!(lb["item"]["z.com"], 9000);
    assert_eq!(lb["item"]["x.com"], 100);
}

#[test]
fn unreadable_usage_blob_is_replaced_not_fatal() {
    let (mut a, _b, v) = two_devices();
    block_on(a.record_use(&v, "item", "x.com", 1000)).unwrap();
    // A device with another vault key cannot read the stored blob: it overwrites it.
    let mut c = SyncClient::new(
        a.transport().clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    c.add_vault_key(v, VaultKey::from_bytes([3u8; 32]));
    block_on(c.record_use(&v, "item", "y.com", 2000)).unwrap();
    let got = block_on(c.last_used(&v)).unwrap();
    assert_eq!(got["item"]["y.com"], 2000);
    assert!(!got["item"].contains_key("x.com"));
}
