//! Offline snapshot: export -> load into a fresh client -> items open; the blob holds no key or plaintext.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, derive_product_key};
use beebeeb_pass::api::*;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType, VaultMeta};
use beebeeb_pass::snapshot::{last_synced, snapshot_export, snapshot_load, snapshot_marked};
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

#[derive(Default)]
struct S {
    #[allow(clippy::type_complexity)]
    vaults: BTreeMap<Uuid, (String, String, u64, BTreeMap<Uuid, (u64, String)>)>,
}
#[derive(Clone, Default)]
struct Fake(Rc<RefCell<S>>);

impl PassTransport for Fake {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        Ok(VaultList {
            vaults: self
                .0
                .borrow()
                .vaults
                .iter()
                .map(|(id, v)| VaultRow {
                    id: *id,
                    role: Role::Owner,
                    wrapped_key: v.0.clone(),
                    encrypted_meta: v.1.clone(),
                    revision: v.2,
                    created_at: None,
                    travel_safe: None,
                })
                .collect(),
        })
    }
    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        self.0.borrow_mut().vaults.insert(
            b.id,
            (
                b.wrapped_key.clone(),
                b.encrypted_meta.clone(),
                1,
                BTreeMap::new(),
            ),
        );
        Ok(1)
    }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        unreachable!()
    }
    async fn list_items(&self, id: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        let s = self.0.borrow();
        let v = &s.vaults[id];
        Ok(ItemsResponse {
            items: v
                .3
                .iter()
                .filter(|(_, (r, _))| *r > since)
                .map(|(i, (r, ct))| ItemRow {
                    id: *i,
                    revision: *r,
                    deleted: false,
                    ciphertext: Some(ct.clone()),
                })
                .collect(),
            revision: v.2,
        })
    }
    async fn put_item(&self, id: &Uuid, item: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let v = s.vaults.get_mut(id).unwrap();
        v.2 += 1;
        let r = v.2;
        v.3.insert(*item, (r, b.ciphertext.clone()));
        Ok(r)
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        unreachable!()
    }
}

const TITLE: &str = "Zebra-Bank-Secret-Title";

#[test]
fn export_load_opens_offline_and_blob_is_ciphertext() {
    let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
    let mut a = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    let (vid, _) = block_on(a.create_new_vault(
        &root,
        &VaultMeta {
            name: "Personal".into(),
            icon: String::new(),
            color: String::new(),
        },
    ))
    .unwrap();
    let item = Item::new(ItemType::Login, TITLE, 1_000);
    let iid = Uuid::new_v4();
    block_on(a.save_item(&vid, &iid, item.clone())).unwrap();
    block_on(a.list_vaults(&root)).unwrap();
    block_on(a.pull(&vid)).unwrap();
    a.set_last_synced(1_700_000_000_000);

    let blob = snapshot_export(&a).unwrap();
    let text = String::from_utf8_lossy(&blob);
    assert!(!text.contains(TITLE), "plaintext title in snapshot");
    assert!(
        !text.contains("Personal"),
        "plaintext vault name in snapshot"
    );

    // A fresh client with a dead transport (offline), only the snapshot and the unlocked pass_root.
    let mut b = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    snapshot_load(&mut b, &root, &blob).unwrap();
    assert_eq!(last_synced(&b), 1_700_000_000_000);
    let cached = b.cache().list_items(&vid).unwrap();
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].1.item.title, TITLE);
    assert_eq!(b.vault_rows().len(), 1);
    let meta = b
        .open_vault_meta(&vid, &b.vault_rows()[0].encrypted_meta)
        .unwrap();
    assert_eq!(meta.name, "Personal");
    // Re-exporting round-trips.
    assert!(snapshot_export(&b).is_ok());

    // Wrong key and corrupt blobs fail without touching the client.
    let other = derive_product_key(&MasterKey::from_bytes([8; 32]), Product::Pass).unwrap();
    let mut c = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    assert!(snapshot_load(&mut c, &other, &blob).is_err());
    assert!(c.cache().list_items(&vid).unwrap().is_empty());
    assert!(matches!(
        snapshot_load(&mut c, &root, b"nope"),
        Err(PassError::Format(_))
    ));
}

/// A copy with one item, saved with a key of its own; `change` edits the written document.
fn copy_with(change: impl FnOnce(&mut serde_json::Value)) -> (uuid::Uuid, Vec<u8>) {
    let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
    let mut a = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    let (vid, _) = block_on(a.create_new_vault(
        &root,
        &VaultMeta {
            name: "Personal".into(),
            icon: String::new(),
            color: String::new(),
        },
    ))
    .unwrap();
    let iid = Uuid::new_v4();
    block_on(a.put_kept(&vid, &iid, Item::new(ItemType::Login, TITLE, 1_000), 0)).unwrap();
    block_on(a.list_vaults(&root)).unwrap();
    block_on(a.pull(&vid)).unwrap();
    let blob = snapshot_export(&a).unwrap();
    let mut doc: serde_json::Value = serde_json::from_slice(&blob).unwrap();
    change(&mut doc);
    (vid, serde_json::to_vec(&doc).unwrap())
}

#[test]
fn a_copy_without_marks_gives_no_keys() {
    let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
    // A copy of an earlier version: no word on which rows hold their own key.
    let (vid, blob) = copy_with(|doc| {
        doc.as_object_mut().unwrap().remove("marked").unwrap();
        assert!(doc["vaults"][0]["items"][0].get("own_key").is_none());
    });
    assert!(!snapshot_marked(&blob));
    let mut u = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    snapshot_load(&mut u, &root, &blob).unwrap();
    let items = u.cache().list_items(&vid).unwrap();
    assert_eq!(items.len(), 1);
    // `snapshot_marked` tells the host, and a host whose earlier copies can hold other keys drops them all.
    assert!(u.item_key(&vid, &items[0].0).is_some());
    u.drop_item_keys();
    assert!(u.item_key(&vid, &items[0].0).is_none());
    assert_eq!(u.cache().list_items(&vid).unwrap().len(), 1);

    // A marked copy whose row says that it does not hold the item's own key: loading gives none.
    let (vid, blob) = copy_with(|doc| doc["vaults"][0]["items"][0]["own_key"] = false.into());
    assert!(snapshot_marked(&blob));
    let mut m = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    snapshot_load(&mut m, &root, &blob).unwrap();
    let items = m.cache().list_items(&vid).unwrap();
    assert_eq!(items.len(), 1);
    assert!(m.item_key(&vid, &items[0].0).is_none());
}

#[test]
fn a_marked_copy_keeps_the_keys() {
    let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
    let (vid, blob) = copy_with(|_| {});
    assert!(snapshot_marked(&blob));
    assert!(!snapshot_marked(b"nope"));
    let mut m = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    snapshot_load(&mut m, &root, &blob).unwrap();
    let items = m.cache().list_items(&vid).unwrap();
    assert_eq!(items.len(), 1);
    assert!(m.item_key(&vid, &items[0].0).is_some());
}
