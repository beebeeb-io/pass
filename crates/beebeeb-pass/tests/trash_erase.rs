//! Task 71: soft delete (trash and restore), erase from the device without the words, and the bulk
//! deletes that leave the Beebeeb Pass entry alone. `LocalTransport` over `MemoryBackend`, driven
//! through the real `SyncClient`; two clients share one store the way two devices share a server.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_pass::PassError;
use beebeeb_pass::TransportError;
use beebeeb_pass::api::*;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use beebeeb_pass::store::{LocalBackend, LocalTransport, MemoryBackend};
use beebeeb_pass::sync::{KEY_ENTRY_PROTECTED, PROTECTED, SyncClient};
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

/// One store for both clients, plus the bulk delete route the server has (one delete per id at its
/// current revision), recording every id that reached it.
#[derive(Clone)]
struct Shared(Rc<LocalTransport<MemoryBackend>>, Rc<RefCell<Vec<Uuid>>>);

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
    async fn delete_items_bulk(
        &self,
        v: &Uuid,
        body: &BulkDeleteRequest,
    ) -> Result<BulkDeleteResponse, TransportError> {
        let mut results = Vec::new();
        let mut revision = 0;
        for id in &body.ids {
            self.1.borrow_mut().push(*id);
            let cur = self.0.list_items(v, 0).await?;
            match cur.items.iter().find(|r| r.id == *id && !r.deleted) {
                Some(r) => {
                    revision = self.0.delete_item(v, id, r.revision).await?;
                    results.push(BulkDeleteResult {
                        id: *id,
                        status: "deleted".into(),
                        revision: Some(revision),
                    });
                }
                None => results.push(BulkDeleteResult {
                    id: *id,
                    status: "not_found".into(),
                    revision: None,
                }),
            }
        }
        Ok(BulkDeleteResponse { revision, results })
    }
}

type Client = SyncClient<Shared, MemoryCache>;

const KEY: [u8; 32] = [42u8; 32];

async fn setup() -> (Shared, Client, Client, Uuid) {
    let store = Shared(
        Rc::new(
            LocalTransport::open(MemoryBackend::default())
                .await
                .unwrap(),
        ),
        Rc::default(),
    );
    let vid = Uuid::new_v4();
    let mut a = SyncClient::new(
        store.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    let mut b = SyncClient::new(
        store.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    let meta = VaultMeta {
        name: "Personal".into(),
        icon: String::new(),
        color: String::new(),
    };
    a.create_vault(vid, VaultKey::from_bytes(KEY), b"wrapped", &meta)
        .await
        .unwrap();
    b.add_vault_key(vid, VaultKey::from_bytes(KEY));
    (store, a, b, vid)
}

fn login(title: &str) -> Item {
    let mut it = Item::new(ItemType::Login, title, 100);
    it.urls = vec!["https://example.org".into()];
    it.notes = "a note".into();
    it.favorite = true;
    it.fields
        .push(Field::new("password", FieldKind::Hidden, "hunter2"));
    it
}

fn cached(c: &Client, v: &Uuid, id: &Uuid) -> (u64, Item) {
    let ci = c.cache().get_item(v, id).unwrap().expect("cached");
    (ci.revision, ci.item)
}

#[test]
fn trash_then_restore_gives_the_item_back_unchanged() {
    block_on(async {
        let (_s, mut a, _b, v) = setup().await;
        let id = Uuid::new_v4();
        let orig = login("Bank");
        let rev = a.save_item(&v, &id, orig.clone()).await.unwrap().revision;

        let t = a.trash_item(&v, &id, rev, 5_000).await.unwrap();
        assert!(t > rev);
        let (_, trashed) = cached(&a, &v, &id);
        assert_eq!(trashed.trashed, Some(5_000));
        assert_eq!(
            Item {
                trashed: None,
                ..trashed
            },
            orig,
            "only the mark changes"
        );
        // Trashing it again writes nothing.
        assert_eq!(a.trash_item(&v, &id, t, 6_000).await.unwrap(), t);

        let r = a.restore_item(&v, &id, t).await.unwrap();
        assert!(r > t);
        assert_eq!(cached(&a, &v, &id).1, orig);
        // A fresh read from the store opens the same item.
        let (_, rows) = a.fetch_since(&v, 0).await.unwrap();
        assert_eq!(rows[0].item.as_ref(), Some(&orig));
        assert_eq!(a.restore_item(&v, &id, r).await.unwrap(), r);
    });
}

#[test]
fn a_trashed_item_survives_a_sync_round_trip_and_comes_back_with_restore() {
    block_on(async {
        let (_s, mut a, mut b, v) = setup().await;
        let id = Uuid::new_v4();
        let orig = login("Mail");
        let rev = a.save_item(&v, &id, orig.clone()).await.unwrap().revision;
        a.trash_item(&v, &id, rev, 7_000).await.unwrap();

        // The other device: never had it cached, sees it in the trash.
        b.pull(&v).await.unwrap();
        let (brev, bitem) = cached(&b, &v, &id);
        assert_eq!(bitem.trashed, Some(7_000));
        b.restore_item(&v, &id, brev).await.unwrap();

        a.pull(&v).await.unwrap();
        assert_eq!(cached(&a, &v, &id).1, orig);
    });
}

#[test]
fn a_stateless_trash_keeps_the_item_key_and_a_stale_base_is_a_conflict() {
    block_on(async {
        let (s, mut a, mut b, v) = setup().await;
        let id = Uuid::new_v4();
        let rev = a.save_item(&v, &id, login("Shop")).await.unwrap().revision;
        let before = a.item_key(&v, &id).unwrap().as_bytes().to_vec();
        // b has not pulled: the item is read at `rev` from the store.
        let t = b.trash_item(&v, &id, rev, 1).await.unwrap();
        assert_eq!(b.item_key(&v, &id).unwrap().as_bytes().to_vec(), before);
        // a still holds `rev`: nothing is written, the current revision comes back.
        let stored = s.0.stored_ciphertext(&v, &id);
        match a.trash_item(&v, &id, rev, 2).await {
            Err(PassError::Transport(TransportError::Conflict { current_revision })) => {
                assert_eq!(current_revision, t)
            }
            other => panic!("expected a conflict, got {other:?}"),
        }
        assert_eq!(s.0.stored_ciphertext(&v, &id), stored);
        // An item deleted for good cannot be trashed.
        let d = b.delete_item(&v, &id).await.unwrap();
        assert!(matches!(
            a.restore_item(&v, &id, d).await,
            Err(PassError::Format(_))
        ));
    });
}

#[test]
fn move_to_vault_refuses_the_entry_and_moves_a_login() {
    block_on(async {
        let (s, mut a, _b, v) = setup().await;
        let v2 = Uuid::new_v4();
        let meta = VaultMeta {
            name: "Shared".into(),
            icon: String::new(),
            color: String::new(),
        };
        a.create_vault(v2, VaultKey::from_bytes([8u8; 32]), b"w2", &meta)
            .await
            .unwrap();
        let entry = Uuid::new_v4();
        let plain = Uuid::new_v4();
        a.save_item(&v, &entry, Item::new(ItemType::Account, "Beebeeb Pass", 1))
            .await
            .unwrap();
        a.save_item(&v, &plain, login("x")).await.unwrap();
        match a.move_item(&v, &v2, &entry).await {
            Err(PassError::Auth(m)) => assert_eq!(m, KEY_ENTRY_PROTECTED),
            other => panic!("expected key_entry_protected, got {other:?}"),
        }
        assert!(s.0.stored_ciphertext(&v, &entry).is_some());
        assert!(s.0.stored_ciphertext(&v2, &entry).is_none());
        a.move_item(&v, &v2, &plain).await.unwrap();
        assert!(s.0.stored_ciphertext(&v2, &plain).is_some());
    });
}

#[test]
fn bulk_delete_purge_and_trash_leave_the_entry() {
    block_on(async {
        let (s, mut a, _b, v) = setup().await;
        let entry = Uuid::new_v4();
        let (x, y) = (Uuid::new_v4(), Uuid::new_v4());
        let erev = a
            .save_item(&v, &entry, Item::new(ItemType::Account, "Beebeeb Pass", 1))
            .await
            .unwrap()
            .revision;
        a.save_item(&v, &x, login("x")).await.unwrap();
        a.save_item(&v, &y, login("y")).await.unwrap();

        // Trashing the entry is refused, nothing written.
        match a.trash_item(&v, &entry, erev, 1).await {
            Err(PassError::Format(m)) => assert_eq!(m, KEY_ENTRY_PROTECTED),
            other => panic!("expected key_entry_protected, got {other:?}"),
        }

        let resp = a.delete_items_bulk(&v, &[x, entry, y]).await.unwrap();
        assert_eq!(
            resp.results
                .iter()
                .map(|r| (r.id, r.status.as_str()))
                .collect::<Vec<_>>(),
            vec![(x, "deleted"), (entry, PROTECTED), (y, "deleted")],
            "results stay in request order"
        );
        assert!(
            !s.1.borrow().contains(&entry),
            "the entry never reached the server"
        );
        assert!(s.0.stored_ciphertext(&v, &entry).is_some());
        assert!(s.0.stored_ciphertext(&v, &x).is_none());
        assert!(s.0.stored_ciphertext(&v, &y).is_none());

        // Only the entry asked: nothing is sent at all.
        let sent = s.1.borrow().len();
        let resp = a.delete_items_bulk(&v, &[entry]).await.unwrap();
        assert_eq!(resp.results[0].status, PROTECTED);
        assert_eq!(s.1.borrow().len(), sent);

        // An entry an older client put in the trash is never purged; it can be restored.
        let mut old = a.cache().get_item(&v, &entry).unwrap().unwrap().item;
        old.trashed = Some(10);
        let trev = a.save_item(&v, &entry, old).await.unwrap().revision;
        let z = Uuid::new_v4();
        let mut gone = login("z");
        gone.trashed = Some(10);
        a.save_item(&v, &z, gone).await.unwrap();
        assert_eq!(a.purge_trash(&v, 100).await.unwrap(), vec![z]);
        assert!(s.0.stored_ciphertext(&v, &entry).is_some());
        a.restore_item(&v, &entry, trev).await.unwrap();
        assert_eq!(cached(&a, &v, &entry).1.trashed, None);
    });
}

#[test]
fn erase_from_device_leaves_no_file_and_needs_no_words() {
    let b = MemoryBackend::default();
    let (root, mut file) = LocalRoot::create("Correct-Horse-9-Battery", 1).unwrap();
    root.add_secret(&mut file, "face-id", &[7u8; 32]).unwrap();
    block_on(async {
        file.save(&b).await.unwrap();
        b.write("store.json", b"s").await.unwrap();
        b.write("att/a1", b"x").await.unwrap();
        b.write("snapshot.bin", b"y").await.unwrap();
        LocalRoot::erase_from_device(&b).await.unwrap();
        assert!(b.list("").await.unwrap().is_empty());
        assert!(LocalRootFile::load(&b).await.unwrap().is_none());

        // A root file that does not even parse is erased too.
        b.write("root.json", b"not json").await.unwrap();
        b.write("store.json", b"s").await.unwrap();
        LocalRoot::erase_from_device(&b).await.unwrap();
        assert!(b.list("").await.unwrap().is_empty());
        // Nothing left: erasing again is fine.
        LocalRoot::erase_from_device(&b).await.unwrap();
    });
}
