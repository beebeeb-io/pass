//! Downgrade: owned account vaults are copied byte for byte into a new local root; shared ones are skipped;
//! the remote is only ever read.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, derive_product_key};
use beebeeb_pass::TransportError;
use beebeeb_pass::api::*;
use beebeeb_pass::attach::{self, CHUNK_SIZE};
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::downgrade;
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::envelope::{VaultKey, wrap_vault_key};
use beebeeb_pass::local::{LocalRoot, LocalRootFile};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey, VaultMeta};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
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

/// A fake server: an in-memory store that counts every PUT, POST and DELETE and reports chosen vaults as shared.
#[derive(Clone)]
struct Fake {
    inner: Rc<LocalTransport<MemoryBackend>>,
    writes: Rc<Cell<u32>>,
    history: Rc<Cell<u32>>,
    viewer: Rc<std::cell::RefCell<Vec<Uuid>>>,
}

impl Fake {
    fn w(&self) {
        self.writes.set(self.writes.get() + 1);
    }
}

impl PassTransport for Fake {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        let mut l = self.inner.list_vaults().await?;
        for v in &mut l.vaults {
            if self.viewer.borrow().contains(&v.id) {
                v.role = Role::Viewer;
            }
        }
        Ok(l)
    }
    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        self.w();
        self.inner.create_vault(b).await
    }
    async fn update_vault(&self, v: &Uuid, b: &UpdateVault) -> Result<u64, TransportError> {
        self.w();
        self.inner.update_vault(v, b).await
    }
    async fn list_items(&self, v: &Uuid, s: u64) -> Result<ItemsResponse, TransportError> {
        self.inner.list_items(v, s).await
    }
    async fn put_item(&self, v: &Uuid, i: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        self.w();
        self.inner.put_item(v, i, b).await
    }
    async fn delete_item(&self, v: &Uuid, i: &Uuid, b: u64) -> Result<u64, TransportError> {
        self.w();
        self.inner.delete_item(v, i, b).await
    }
    async fn item_history(&self, v: &Uuid, i: &Uuid) -> Result<HistoryResponse, TransportError> {
        self.history.set(self.history.get() + 1);
        self.inner.item_history(v, i).await
    }
    async fn delete_vault(&self, v: &Uuid, b: u64) -> Result<(), TransportError> {
        self.w();
        self.inner.delete_vault(v, b).await
    }
    async fn attachment_create(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        s: u64,
        c: u32,
    ) -> Result<(), TransportError> {
        self.w();
        self.inner.attachment_create(v, i, a, s, c).await
    }
    async fn attachment_put_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        n: u32,
        f: &[u8],
    ) -> Result<(), TransportError> {
        self.w();
        self.inner.attachment_put_chunk(v, i, a, n, f).await
    }
    async fn attachment_complete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        self.w();
        self.inner.attachment_complete(v, i, a).await
    }
    async fn attachment_get_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        n: u32,
    ) -> Result<Vec<u8>, TransportError> {
        self.inner.attachment_get_chunk(v, i, a, n).await
    }
    async fn attachment_delete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        self.w();
        self.inner.attachment_delete(v, i, a).await
    }
}

fn meta(name: &str) -> VaultMeta {
    VaultMeta {
        name: name.into(),
        icon: String::new(),
        color: String::new(),
    }
}

const PW: &str = "Correct-Horse-9-Battery";

#[test]
fn owned_vaults_copy_byte_for_byte_and_shared_is_skipped() {
    block_on(async {
        let account_root =
            derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
        let entry_key = EntryKeySlot::of(&MasterKey::from_bytes([7; 32]));
        let fake = Fake {
            inner: Rc::new(
                LocalTransport::open(MemoryBackend::default())
                    .await
                    .unwrap(),
            ),
            writes: Rc::new(Cell::new(0)),
            history: Rc::new(Cell::new(0)),
            viewer: Default::default(),
        };
        let mut seed = SyncClient::new(
            fake.clone(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        )
        .with_entry_key(entry_key.clone());

        // seed: 3 vaults, the third shared
        let mut ids = vec![];
        for name in ["Personal", "Work", "Family"] {
            let id = Uuid::new_v4();
            let key = VaultKey::generate();
            let wrapped = wrap_vault_key(&account_root, &id, &key).unwrap();
            seed.create_vault(id, key, &wrapped, &meta(name))
                .await
                .unwrap();
            ids.push(id);
        }
        fake.viewer.borrow_mut().push(ids[2]);
        let mut want: BTreeMap<Uuid, Item> = BTreeMap::new();
        for (n, t) in ItemType::ALL.iter().enumerate() {
            let id = Uuid::new_v4();
            let mut it = Item::from_template(*t, format!("item {n}"), 10 + n as i64);
            it.notes = format!("note {n}");
            if n == 0 {
                it.totp = Some("JBSWY3DPEHPK3PXP".into());
            }
            if it.is_key_entry() {
                // Sealed under the account's master key there, and under the new one here.
                it.fields
                    .push(Field::new("Master key", FieldKind::Hidden, "twelve words"));
            }
            if *t == ItemType::Passkey {
                it.passkeys.push(Passkey {
                    id: "pk1".into(),
                    rp_id: "example.com".into(),
                    user_name: "u".into(),
                    user_handle: "h".into(),
                    credential_id: "c".into(),
                    key: "a2V5".into(),
                    alg: -7,
                    created: 5,
                });
            }
            let v = if n % 2 == 0 { ids[0] } else { ids[1] };
            let saved = seed.save_item(&v, &id, it).await.unwrap();
            want.insert(id, saved.item);
        }
        // a trashed-by-delete item must not travel
        let gone = Uuid::new_v4();
        seed.save_item(&ids[0], &gone, Item::new(ItemType::Note, "gone", 1))
            .await
            .unwrap();
        seed.delete_item(&ids[0], &gone).await.unwrap();
        // shared vault item
        seed.save_item(
            &ids[2],
            &Uuid::new_v4(),
            Item::new(ItemType::Note, "shared", 1),
        )
        .await
        .unwrap();
        // 3-chunk attachment on a Personal item
        let att_item = Uuid::new_v4();
        seed.save_item(&ids[0], &att_item, Item::new(ItemType::Document, "doc", 3))
            .await
            .unwrap();
        let data: Vec<u8> = (0..(2 * CHUNK_SIZE + 12345) as u32)
            .map(|i| (i % 251) as u8)
            .collect();
        let att = attach::upload(
            &mut seed,
            &ids[0],
            &att_item,
            "f.bin",
            "application/octet-stream",
            &data,
            &mut |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(att.chunks, 3);
        let (_, rows) = seed.fetch_since(&ids[0], 0).await.unwrap();
        let att_plain = rows
            .into_iter()
            .find(|r| r.id == att_item)
            .unwrap()
            .item
            .unwrap();
        want.insert(att_item, att_plain);
        // The Beebeeb Pass entry is copied too but is no item of the person's, so plan() and the report count it out.
        let counted = want.values().filter(|i| !i.is_key_entry()).count();

        // remote client for the downgrade (fresh: knows nothing)
        let mut remote = SyncClient::new(
            fake.clone(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        )
        .with_entry_key(entry_key);
        fake.writes.set(0);

        let plan = downgrade::plan(&mut remote, &account_root).await.unwrap();
        assert_eq!(plan.vaults.len(), 2);
        assert_eq!(plan.skipped_shared.len(), 1);
        assert_eq!(plan.skipped_shared[0], (ids[2], "Family".to_string()));
        assert_eq!(
            plan.vaults.iter().map(|v| v.items).sum::<usize>(),
            counted
        );
        assert_eq!(plan.vaults.iter().map(|v| v.passkeys).sum::<usize>(), 1);
        assert_eq!(plan.vaults.iter().map(|v| v.attachments).sum::<usize>(), 1);
        // po-90: the plan makes no item_history request and reports none dropped.
        assert_eq!(fake.history.get(), 0, "plan asked for item history");
        assert!(plan.vaults.iter().all(|v| v.history_dropped == 0));

        let backend = MemoryBackend::default();
        let local = LocalTransport::open(backend.clone()).await.unwrap();
        let (new_root, file) = LocalRoot::create(PW, 1).unwrap();
        file.save(&backend).await.unwrap();

        // a shared vault is refused, nothing written locally
        let refused = downgrade::run(
            &mut remote,
            &account_root,
            &local,
            &new_root,
            &[ids[0], ids[2]],
            &mut |_| {},
        )
        .await;
        assert!(refused.is_err());
        assert!(local.vault_ids().is_empty());

        let mut last = 0;
        let (rep, revs) = downgrade::run_with_revisions(
            &mut remote,
            &account_root,
            &local,
            &new_root,
            &[ids[0], ids[1]],
            &mut |p| last = p.done,
        )
        .await
        .unwrap();
        // po-90: each copied vault's revision comes back, the one the account listed.
        assert_eq!(revs.len(), 2);
        for r in &revs {
            let row = remote.vault_rows().iter().find(|x| x.id == r.id).unwrap();
            assert_eq!(r.vault, row.revision);
            let now = fake.inner.list_items(&r.id, 0).await.unwrap();
            assert_eq!(r.items, now.revision);
        }
        // A change after the copy moves the items revision, so the desktop can tell and not delete.
        seed.save_item(
            &ids[0],
            &Uuid::new_v4(),
            Item::new(ItemType::Note, "late", 9),
        )
        .await
        .unwrap();
        fake.writes.set(0);
        let old = revs.iter().find(|r| r.id == ids[0]).unwrap();
        let now = fake.inner.list_items(&ids[0], 0).await.unwrap();
        assert_ne!(old.items, now.revision);
        assert_eq!(rep.items_total, counted);
        assert_eq!(rep.items_ok, counted);
        assert_eq!((rep.attachments_ok, rep.attachments_total), (1, 1));
        assert!(rep.mismatches.is_empty());
        assert_eq!(last as usize, counted + 1);
        assert_eq!(fake.writes.get(), 0, "remote saw a write");

        // reopen on the same backend with the password
        drop(local);
        let reopened = LocalTransport::open(backend.clone()).await.unwrap();
        let file2 = LocalRootFile::load(&backend).await.unwrap().unwrap();
        let root2 = LocalRoot::open_password(&file2, PW).unwrap();
        let mut lc = SyncClient::new(reopened, MemoryCache::new(), MergePolicy::LastWriterWins)
            .with_entry_key(root2.entry_key());
        let vs = lc.list_vaults(root2.pass_root()).await.unwrap();
        assert_eq!(vs.len(), 2);
        assert!(vs.iter().all(|v| v.id != ids[2]));
        let mut got: BTreeMap<Uuid, Item> = BTreeMap::new();
        for v in &vs {
            let (_, rows) = lc.fetch_since(&v.id, 0).await.unwrap();
            for r in rows {
                assert!(!r.deleted);
                assert!(r.revision >= 1);
                got.insert(r.id, r.item.unwrap());
            }
        }
        assert_eq!(got, want);
        let back = attach::download(&mut lc, &ids[0], &att_item, &att.id)
            .await
            .unwrap();
        assert!(back == data);
        assert_eq!(fake.writes.get(), 0);
    });
}
