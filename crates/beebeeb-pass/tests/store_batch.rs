//! Batch persist: N writes cost one store write, and a crash before the flush leaves the old store.

use std::sync::{Arc, Mutex};

use beebeeb_pass::api::*;
use beebeeb_pass::store::{LocalBackend, LocalTransport, MemoryBackend, STORE_FILE};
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

impl Counting {
    fn writes(&self) -> u32 {
        *self.writes.lock().unwrap()
    }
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

fn item(t: &LocalTransport<Counting>, v: Uuid) -> impl std::future::Future<Output = ()> + '_ {
    async move {
        t.put_item(
            &v,
            &Uuid::new_v4(),
            &PutItem {
                ciphertext: "AAAA".into(),
                base_revision: 0,
            },
        )
        .await
        .unwrap();
    }
}

async fn setup(b: Counting) -> (LocalTransport<Counting>, Uuid) {
    let t = LocalTransport::open(b).await.unwrap();
    let v = Uuid::new_v4();
    t.create_vault(&CreateVault {
        id: v,
        wrapped_key: "AAAA".into(),
        encrypted_meta: "AAAA".into(),
    })
    .await
    .unwrap();
    (t, v)
}

#[test]
fn thousand_items_one_store_write() {
    block_on(async {
        let b = Counting::default();
        let (t, v) = setup(b.clone()).await;
        let before = b.writes();
        t.begin_batch().unwrap();
        for _ in 0..1000 {
            item(&t, v).await;
        }
        assert_eq!(b.writes(), before, "nothing written mid-batch");
        t.commit_batch().await.unwrap();
        assert_eq!(b.writes(), before + 1);
        let t2 = LocalTransport::open(b.clone()).await.unwrap();
        assert_eq!(t2.list_items(&v, 0).await.unwrap().items.len(), 1000);
        // single edits still persist immediately
        item(&t, v).await;
        assert_eq!(b.writes(), before + 2);
    });
}

#[test]
fn crash_before_flush_keeps_old_store() {
    block_on(async {
        let b = Counting::default();
        let (t, v) = setup(b.clone()).await;
        item(&t, v).await;
        t.begin_batch().unwrap();
        for _ in 0..50 {
            item(&t, v).await;
        }
        // crash: the transport is dropped without commit
        drop(t);
        let t2 = LocalTransport::open(b.clone()).await.unwrap();
        assert_eq!(t2.list_items(&v, 0).await.unwrap().items.len(), 1);
    });
}

#[test]
fn abort_restores_disk_state() {
    block_on(async {
        let b = Counting::default();
        let (t, v) = setup(b.clone()).await;
        t.begin_batch().unwrap();
        item(&t, v).await;
        t.abort_batch().await;
        assert_eq!(t.list_items(&v, 0).await.unwrap().items.len(), 0);
        item(&t, v).await; // not deferred any more
        assert_eq!(t.list_items(&v, 0).await.unwrap().items.len(), 1);
    });
}
