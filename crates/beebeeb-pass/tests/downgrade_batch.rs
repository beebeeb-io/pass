//! A downgrade of 300 items writes the local store once, not once per item.

use std::sync::{Arc, Mutex};

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{derive_product_key, Product};
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::downgrade;
use beebeeb_pass::envelope::{wrap_vault_key, VaultKey};
use beebeeb_pass::local::LocalRoot;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType, VaultMeta};
use beebeeb_pass::store::{LocalBackend, LocalTransport, MemoryBackend, STORE_FILE};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::PassError;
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

#[derive(Clone, Default)]
struct Counting {
    inner: MemoryBackend,
    writes: Arc<Mutex<u32>>,
}

impl LocalBackend for Counting {
    async fn read(&self, n: &str) -> Result<Option<Vec<u8>>, PassError> {
        self.inner.read(n).await
    }
    async fn write(&self, n: &str, b: &[u8]) -> Result<(), PassError> {
        if n == STORE_FILE {
            *self.writes.lock().unwrap() += 1;
        }
        self.inner.write(n, b).await
    }
    async fn remove(&self, n: &str) -> Result<(), PassError> {
        self.inner.remove(n).await
    }
    async fn list(&self, p: &str) -> Result<Vec<String>, PassError> {
        self.inner.list(p).await
    }
}

#[test]
fn downgrade_of_300_items_writes_the_store_once() {
    block_on(async {
        let account_root =
            derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
        let remote_backend = MemoryBackend::default();
        let remote_store = LocalTransport::open(remote_backend.clone()).await.unwrap();
        let mut seed = SyncClient::new(
            remote_store,
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
        let id = Uuid::new_v4();
        let key = VaultKey::generate();
        let wrapped = wrap_vault_key(&account_root, &id, &key).unwrap();
        let meta = VaultMeta {
            name: "Personal".into(),
            icon: String::new(),
            color: String::new(),
        };
        seed.create_vault(id, key, &wrapped, &meta).await.unwrap();
        for n in 0..300 {
            seed.save_item(
                &id,
                &Uuid::new_v4(),
                Item::new(ItemType::Note, format!("n{n}"), 1),
            )
            .await
            .unwrap();
        }
        let mut remote = SyncClient::new(
            LocalTransport::open(remote_backend).await.unwrap(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );

        let backend = Counting::default();
        let local = LocalTransport::open(backend.clone()).await.unwrap();
        let (new_root, _) = LocalRoot::create("Correct-Horse-9-Battery", 1).unwrap();
        let rep = downgrade::run(
            &mut remote,
            &account_root,
            &local,
            &new_root,
            &[id],
            &mut |_| {},
        )
        .await
        .unwrap();
        assert_eq!(rep.items_ok, 300);
        assert_eq!(*backend.writes.lock().unwrap(), 1);
    });
}
