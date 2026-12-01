//! `LocalTransport` over `MemoryBackend`, driven through the real `SyncClient`.

use std::rc::Rc;

use beebeeb_pass::api::*;
use beebeeb_pass::attach;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::history;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use beebeeb_pass::store::{ATT_PREFIX, LocalBackend, LocalTransport, MemoryBackend, STORE_FILE};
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

/// Two clients share one store the way two devices share a server.
#[derive(Clone)]
struct Shared(Rc<LocalTransport<MemoryBackend>>);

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
    async fn list_items(&self, v: &Uuid, s: u64) -> Result<ItemsResponse, TransportError> {
        self.0.list_items(v, s).await
    }
    async fn put_item(&self, v: &Uuid, i: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        self.0.put_item(v, i, b).await
    }
    async fn delete_item(&self, v: &Uuid, i: &Uuid, b: u64) -> Result<u64, TransportError> {
        self.0.delete_item(v, i, b).await
    }
    async fn item_history(&self, v: &Uuid, i: &Uuid) -> Result<HistoryResponse, TransportError> {
        self.0.item_history(v, i).await
    }
    async fn delete_vault(&self, v: &Uuid, b: u64) -> Result<(), TransportError> {
        self.0.delete_vault(v, b).await
    }
    async fn attachment_create(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        s: u64,
        c: u32,
    ) -> Result<(), TransportError> {
        self.0.attachment_create(v, i, a, s, c).await
    }
    async fn attachment_put_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        n: u32,
        f: &[u8],
    ) -> Result<(), TransportError> {
        self.0.attachment_put_chunk(v, i, a, n, f).await
    }
    async fn attachment_complete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        self.0.attachment_complete(v, i, a).await
    }
    async fn attachment_get_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        n: u32,
    ) -> Result<Vec<u8>, TransportError> {
        self.0.attachment_get_chunk(v, i, a, n).await
    }
    async fn attachment_delete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        self.0.attachment_delete(v, i, a).await
    }
}

type Client = SyncClient<Shared, MemoryCache>;

const KEY: [u8; 32] = [7u8; 32];

fn meta(name: &str) -> VaultMeta {
    VaultMeta {
        name: name.into(),
        icon: String::new(),
        color: String::new(),
    }
}

fn field(id: &str, name: &str, value: &str) -> Field {
    Field {
        id: id.into(),
        name: name.into(),
        kind: FieldKind::Text,
        value: value.into(),
        requestable: false,
    }
}

async fn setup(policy: MergePolicy) -> (Shared, Client, Client, Uuid) {
    let store = Shared(Rc::new(
        LocalTransport::open(MemoryBackend::default())
            .await
            .unwrap(),
    ));
    let vid = Uuid::new_v4();
    let mut a = SyncClient::new(store.clone(), MemoryCache::new(), policy);
    let mut b = SyncClient::new(store.clone(), MemoryCache::new(), policy);
    a.create_vault(
        vid,
        VaultKey::from_bytes(KEY),
        b"wrapped",
        &meta("Personal"),
    )
    .await
    .unwrap();
    b.add_vault_key(vid, VaultKey::from_bytes(KEY));
    (store, a, b, vid)
}

#[test]
fn save_three_items_and_reopen() {
    block_on(async {
        let (store, mut a, _b, v) = setup(MergePolicy::LastWriterWins).await;
        let mut ids = vec![];
        for t in ["Mail Secret Title", "Bank", "Wifi"] {
            let id = Uuid::new_v4();
            let mut it = Item::new(ItemType::Login, t, 100);
            it.fields.push(field("u", "Username", "me"));
            a.save_item(&v, &id, it).await.unwrap();
            ids.push(id);
        }
        let backend = store.0.backend().clone();
        // stored bytes are what was put
        let rows = store.0.list_items(&v, 0).await.unwrap();
        assert_eq!(rows.items.len(), 3);
        for r in &rows.items {
            assert_eq!(
                store.0.stored_ciphertext(&v, &r.id).unwrap(),
                unb64(r.ciphertext.as_ref().unwrap()).unwrap()
            );
        }
        // no backend value holds a title
        for name in backend.list("").await.unwrap() {
            let bytes = backend.read(&name).await.unwrap().unwrap();
            let s = String::from_utf8_lossy(&bytes);
            for t in ["Mail Secret Title", "Bank", "Wifi"] {
                assert!(!s.contains(t), "{name} leaks {t}");
            }
        }
        // reopen on the same backend: same state
        let again = LocalTransport::open(backend).await.unwrap();
        assert_eq!(again.vault_ids(), vec![v]);
        assert_eq!(again.list_items(&v, 0).await.unwrap(), rows);
        assert_eq!(
            again.list_vaults().await.unwrap(),
            store.0.list_vaults().await.unwrap()
        );
        for id in &ids {
            assert_eq!(
                again.stored_ciphertext(&v, id),
                store.0.stored_ciphertext(&v, id)
            );
        }
    });
}

#[test]
fn duplicate_vault_conflicts() {
    block_on(async {
        let (store, _a, _b, v) = setup(MergePolicy::LastWriterWins).await;
        let r = store
            .create_vault(&CreateVault {
                id: v,
                wrapped_key: "x".into(),
                encrypted_meta: "y".into(),
            })
            .await;
        assert_eq!(
            r,
            Err(TransportError::Conflict {
                current_revision: 0
            })
        );
    });
}

#[test]
fn concurrent_edit_merges_field_by_field() {
    block_on(async {
        let (_s, mut a, mut b, v) = setup(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        let mut it = Item::new(ItemType::Login, "Mail", 100);
        it.fields.push(field("u", "Username", "me"));
        it.fields.push(field("p", "Password", "pw"));
        a.save_item(&v, &id, it.clone()).await.unwrap();
        b.pull(&v).await.unwrap();

        let mut ea = it.clone();
        ea.fields[0].value = "alice".into();
        ea.updated = 200;
        a.save_item(&v, &id, ea).await.unwrap();

        let mut eb = it.clone();
        eb.fields[1].value = "newpw".into();
        eb.updated = 300;
        let saved = b.save_item(&v, &id, eb).await.unwrap();
        assert!(saved.merged);
        assert_eq!(saved.item.fields[0].value, "alice");
        assert_eq!(saved.item.fields[1].value, "newpw");
    });
}

#[test]
fn delete_then_recreate_and_stale_conflicts() {
    block_on(async {
        let (store, mut a, mut b, v) = setup(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        a.save_item(&v, &id, Item::new(ItemType::Login, "One", 1))
            .await
            .unwrap();
        b.pull(&v).await.unwrap();
        let del = a.delete_item(&v, &id).await.unwrap();
        // tombstone is listed
        let rows = store.list_items(&v, 0).await.unwrap();
        assert!(
            rows.items
                .iter()
                .any(|r| r.id == id && r.deleted && r.revision == del)
        );
        // creating at base 0 over a tombstone is a conflict at the tombstone revision
        let r = store
            .put_item(
                &v,
                &id,
                &PutItem {
                    ciphertext: b64(b"x"),
                    base_revision: 0,
                },
            )
            .await;
        assert_eq!(
            r,
            Err(TransportError::Conflict {
                current_revision: del
            })
        );
        // a client that never saw the delete recreates through the client
        b.save_item(&v, &id, Item::new(ItemType::Login, "Two", 2))
            .await
            .unwrap();
        a.pull(&v).await.unwrap();
        assert_eq!(
            a.cache().get_item(&v, &id).unwrap().unwrap().item.title,
            "Two"
        );
    });
}

#[test]
fn move_between_vaults_and_purge_trash() {
    block_on(async {
        let (store, mut a, _b, v1) = setup(MergePolicy::LastWriterWins).await;
        let v2 = Uuid::new_v4();
        a.create_vault(v2, VaultKey::from_bytes([8u8; 32]), b"w2", &meta("Work"))
            .await
            .unwrap();
        let id = Uuid::new_v4();
        a.save_item(&v1, &id, Item::new(ItemType::Login, "Mover", 1))
            .await
            .unwrap();
        a.move_item(&v1, &v2, &id).await.unwrap();
        assert!(store.0.stored_ciphertext(&v1, &id).is_none());
        assert!(store.0.stored_ciphertext(&v2, &id).is_some());

        let keep = Uuid::new_v4();
        let old = Uuid::new_v4();
        a.save_item(&v2, &keep, Item::new(ItemType::Login, "Keep", 1))
            .await
            .unwrap();
        let mut trashed = Item::new(ItemType::Login, "Old", 1);
        trashed.trashed = Some(10);
        a.save_item(&v2, &old, trashed).await.unwrap();
        let purged = a.purge_trash(&v2, 100).await.unwrap();
        assert_eq!(purged, vec![old]);
        assert!(store.0.stored_ciphertext(&v2, &old).is_none());
        assert!(store.0.stored_ciphertext(&v2, &keep).is_some());
    });
}

#[test]
fn history_and_restore() {
    block_on(async {
        let (_s, mut a, _b, v) = setup(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        let mut it = Item::new(ItemType::Login, "v1", 100);
        a.save_item(&v, &id, it.clone()).await.unwrap();
        for n in 2..=25 {
            it.title = format!("v{n}");
            it.updated = 100 + n;
            a.save_item(&v, &id, it.clone()).await.unwrap();
        }
        let revs = history::item_history(&mut a, &v, &id).await.unwrap();
        assert_eq!(revs.len(), beebeeb_pass::store::HISTORY_KEEP);
        assert_eq!(revs[0].item.title, "v24"); // newest past revision first
        assert!(revs.windows(2).all(|w| w[0].revision > w[1].revision));
        let target = revs[3].clone();
        let saved = history::restore_revision(&mut a, &v, &id, target.revision)
            .await
            .unwrap();
        assert_eq!(saved.item.title, target.item.title);
    });
}

#[test]
fn attachments_nine_mib_round_trip() {
    block_on(async {
        let (store, mut a, _b, v) = setup(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        a.save_item(&v, &id, Item::new(ItemType::Login, "Files", 1))
            .await
            .unwrap();
        let data: Vec<u8> = (0..9 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
        let att = attach::upload(
            &mut a,
            &v,
            &id,
            "f.bin",
            "application/octet-stream",
            &data,
            &mut |_, _| {},
        )
        .await
        .unwrap();
        let got = attach::download(&mut a, &v, &id, &att.id).await.unwrap();
        assert!(got == data);
        let backend = store.0.backend().clone();
        assert!(
            !backend
                .list(&format!("{ATT_PREFIX}{}/", att.id))
                .await
                .unwrap()
                .is_empty()
        );

        // server rules
        assert!(matches!(
            store.attachment_create(&v, &id, &att.id, 10, 1).await,
            Err(TransportError::Http { status: 400, .. })
        ));
        assert!(matches!(
            store.attachment_put_chunk(&v, &id, &att.id, 0, b"zz").await,
            Err(TransportError::Http { status: 400, .. })
        ));
        assert!(matches!(
            store.attachment_get_chunk(&v, &id, "nope", 0).await,
            Err(TransportError::Http { status: 404, .. })
        ));
        store
            .attachment_create(&v, &id, "half", 10, 2)
            .await
            .unwrap();
        assert!(matches!(
            store.attachment_complete(&v, &id, "half").await,
            Err(TransportError::Http { status: 400, .. })
        ));
        store.attachment_delete(&v, &id, "half").await.unwrap();
        store
            .attachment_delete(&v, &id, "never-existed")
            .await
            .unwrap();

        attach::remove(&mut a, &v, &id, &att.id).await.unwrap();
        assert!(
            backend
                .list(&format!("{ATT_PREFIX}{}/", att.id))
                .await
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn delete_vault_removes_items_and_attachments_and_wipe_keeps_root() {
    block_on(async {
        let (store, mut a, _b, v) = setup(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        a.save_item(&v, &id, Item::new(ItemType::Login, "x", 1))
            .await
            .unwrap();
        attach::upload(&mut a, &v, &id, "f", "text/plain", b"hello", &mut |_, _| {})
            .await
            .unwrap();
        let backend = store.0.backend().clone();
        backend.write("root.json", b"{}").await.unwrap();
        let row_rev = store.list_vaults().await.unwrap().vaults[0].revision;
        assert!(matches!(
            store.delete_vault(&v, row_rev + 5).await,
            Err(TransportError::Conflict { .. })
        ));
        a.delete_vault(&v, row_rev).await.unwrap();
        assert!(store.0.vault_ids().is_empty());
        assert!(backend.list(ATT_PREFIX).await.unwrap().is_empty());

        store.0.wipe().await.unwrap();
        assert!(backend.read(STORE_FILE).await.unwrap().is_none());
        assert!(backend.read("root.json").await.unwrap().is_some());
    });
}

#[test]
fn limits() {
    block_on(async {
        let (store, _a, _b, v) = setup(MergePolicy::LastWriterWins).await;
        let big = b64(&vec![0u8; beebeeb_pass::envelope::MAX_CIPHERTEXT + 1]);
        let r = store
            .put_item(
                &v,
                &Uuid::new_v4(),
                &PutItem {
                    ciphertext: big,
                    base_revision: 0,
                },
            )
            .await;
        assert!(matches!(r, Err(TransportError::Http { status: 413, .. })));
        let _ = PassError::Locked; // keep the import honest
    });
}
