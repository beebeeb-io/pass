//! Sync client against an in-memory fake server that enforces revisions like the real one.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use beebeeb_pass::api::*;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::envelope::{VaultKey, wrap_vault_key};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::{PassError, TransportError};
use uuid::Uuid;

/// Minimal executor: the fake transport never pends.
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
struct VaultState {
    wrapped_key: String,
    meta: String,
    revision: u64,
    // id -> (revision, ciphertext or None for tombstone)
    items: BTreeMap<Uuid, (u64, Option<String>)>,
}

#[derive(Default)]
struct Server {
    vaults: BTreeMap<Uuid, VaultState>,
    fail_next: Option<TransportError>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Server>>);

impl PassTransport for Fake {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        let s = self.0.borrow();
        Ok(VaultList {
            vaults: s
                .vaults
                .iter()
                .map(|(id, v)| VaultRow {
                    id: *id,
                    role: Role::Owner,
                    wrapped_key: v.wrapped_key.clone(),
                    encrypted_meta: v.meta.clone(),
                    revision: v.revision,
                    created_at: None,
                    travel_safe: None,
                })
                .collect(),
        })
    }
    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        s.vaults.insert(
            b.id,
            VaultState {
                wrapped_key: b.wrapped_key.clone(),
                meta: b.encrypted_meta.clone(),
                revision: 1,
                items: BTreeMap::new(),
            },
        );
        Ok(1)
    }
    async fn update_vault(&self, id: &Uuid, b: &UpdateVault) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let v = s.vaults.get_mut(id).unwrap();
        if b.base_revision != v.revision {
            return Err(TransportError::Conflict {
                current_revision: v.revision,
            });
        }
        v.revision += 1;
        v.meta = b.encrypted_meta.clone();
        Ok(v.revision)
    }
    async fn list_items(&self, id: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        let mut s = self.0.borrow_mut();
        if let Some(e) = s.fail_next.take() {
            return Err(e);
        }
        let v = &s.vaults[id];
        Ok(ItemsResponse {
            items: v
                .items
                .iter()
                .filter(|(_, (r, _))| *r > since)
                .map(|(i, (r, ct))| ItemRow {
                    id: *i,
                    revision: *r,
                    deleted: ct.is_none(),
                    ciphertext: ct.clone(),
                })
                .collect(),
            revision: v.revision,
        })
    }
    async fn put_item(&self, id: &Uuid, item: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let v = s.vaults.get_mut(id).unwrap();
        // Contract: base = live revision, or the tombstone's revision to recreate (0 over a tombstone = 409).
        let cur = v.items.get(item).map(|(r, _)| *r).unwrap_or(0);
        if b.base_revision != cur {
            return Err(TransportError::Conflict {
                current_revision: v.revision,
            });
        }
        v.revision += 1;
        v.items
            .insert(*item, (v.revision, Some(b.ciphertext.clone())));
        Ok(v.revision)
    }
    async fn delete_item(&self, id: &Uuid, item: &Uuid, base: u64) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let v = s.vaults.get_mut(id).unwrap();
        let cur = v
            .items
            .get(item)
            .filter(|(_, c)| c.is_some())
            .map(|(r, _)| *r)
            .unwrap_or(0);
        if base != cur {
            return Err(TransportError::Conflict {
                current_revision: v.revision,
            });
        }
        v.revision += 1;
        v.items.insert(*item, (v.revision, None));
        Ok(v.revision)
    }
}

type Client = SyncClient<Fake, MemoryCache>;

fn field(id: &str, name: &str, value: &str) -> Field {
    Field {
        id: id.into(),
        name: name.into(),
        kind: FieldKind::Text,
        value: value.into(),
        requestable: false,
    }
}

/// Two devices of one account on one server, same vault key.
async fn two_devices(policy: MergePolicy) -> (Fake, Client, Client, Uuid) {
    let server = Fake::default();
    let vid = Uuid::new_v4();
    let mut a = SyncClient::new(server.clone(), MemoryCache::new(), policy);
    let mut b = SyncClient::new(server.clone(), MemoryCache::new(), policy);
    let key = [9u8; 32];
    a.create_vault(
        vid,
        VaultKey::from_bytes(key),
        b"wrapped",
        &VaultMeta {
            name: "P".into(),
            icon: String::new(),
            color: String::new(),
        },
    )
    .await
    .unwrap();
    b.add_vault_key(vid, VaultKey::from_bytes(key));
    (server, a, b, vid)
}

#[test]
fn create_pull_update_delete() {
    block_on(async {
        let (_s, mut a, mut b, v) = two_devices(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        let mut it = Item::new(ItemType::Login, "Mail", 100);
        it.fields.push(field("u", "Username", "me"));
        let saved = a.save_item(&v, &id, it.clone()).await.unwrap();
        assert!(!saved.merged);

        let r = b.pull(&v).await.unwrap();
        assert_eq!(r.updated, vec![id]);
        assert_eq!(b.cache().get_item(&v, &id).unwrap().unwrap().item, it);
        // Nothing new: empty pull.
        assert!(b.pull(&v).await.unwrap().updated.is_empty());

        it.title = "Mail 2".into();
        it.updated = 200;
        b.save_item(&v, &id, it.clone()).await.unwrap();
        a.pull(&v).await.unwrap();
        assert_eq!(
            a.cache().get_item(&v, &id).unwrap().unwrap().item.title,
            "Mail 2"
        );

        a.delete_item(&v, &id).await.unwrap();
        let r = b.pull(&v).await.unwrap();
        assert_eq!(r.deleted, vec![id]);
        assert!(b.cache().get_item(&v, &id).unwrap().is_none());
    })
}

#[test]
fn conflict_on_different_fields_merges_both() {
    block_on(async {
        let (_s, mut a, mut b, v) = two_devices(MergePolicy::Surface).await;
        let id = Uuid::new_v4();
        let base = Item::new(ItemType::Login, "Mail", 100);
        a.save_item(&v, &id, base.clone()).await.unwrap();
        b.pull(&v).await.unwrap();

        let mut ea = base.clone();
        ea.title = "Mail (work)".into();
        ea.updated = 200;
        a.save_item(&v, &id, ea).await.unwrap();

        let mut eb = base.clone();
        eb.notes = "2fa on phone".into();
        eb.fields.push(field("x", "PIN", "1234"));
        eb.updated = 150;
        let saved = b.save_item(&v, &id, eb).await.unwrap();
        assert!(saved.merged);
        assert_eq!(saved.item.title, "Mail (work)");
        assert_eq!(saved.item.notes, "2fa on phone");
        assert_eq!(saved.item.fields.len(), 1);
        assert_eq!(saved.item.updated, 200);

        a.pull(&v).await.unwrap();
        assert_eq!(
            a.cache().get_item(&v, &id).unwrap().unwrap().item,
            saved.item
        );
    })
}

#[test]
fn same_field_last_writer_wins_by_updated() {
    block_on(async {
        let (_s, mut a, mut b, v) = two_devices(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        let base = Item::new(ItemType::Login, "T", 100);
        a.save_item(&v, &id, base.clone()).await.unwrap();
        b.pull(&v).await.unwrap();
        let mut ea = base.clone();
        ea.title = "from a".into();
        ea.updated = 300;
        a.save_item(&v, &id, ea).await.unwrap();
        // b edited earlier in wall-clock terms but pushes later: a's later edit wins.
        let mut eb = base.clone();
        eb.title = "from b".into();
        eb.updated = 200;
        let saved = b.save_item(&v, &id, eb).await.unwrap();
        assert_eq!(saved.item.title, "from a");
    })
}

#[test]
fn same_field_surfaces_conflict_and_changes_nothing_remote() {
    block_on(async {
        let (server, mut a, mut b, v) = two_devices(MergePolicy::Surface).await;
        let id = Uuid::new_v4();
        let base = Item::new(ItemType::Login, "T", 100);
        a.save_item(&v, &id, base.clone()).await.unwrap();
        b.pull(&v).await.unwrap();
        let mut ea = base.clone();
        ea.title = "from a".into();
        ea.updated = 200;
        a.save_item(&v, &id, ea).await.unwrap();
        let rev_before = server.0.borrow().vaults[&v].revision;
        let mut eb = base.clone();
        eb.title = "from b".into();
        eb.updated = 300;
        match b.save_item(&v, &id, eb).await {
            Err(PassError::Conflict { item_id, fields }) => {
                assert_eq!(item_id, id);
                assert_eq!(fields, vec!["title".to_string()]);
            }
            other => panic!("expected conflict, got {other:?}"),
        }
        assert_eq!(server.0.borrow().vaults[&v].revision, rev_before);
        // The cache now holds the server's copy, so the caller can show both and retry.
        assert_eq!(
            b.cache().get_item(&v, &id).unwrap().unwrap().item.title,
            "from a"
        );
    })
}

#[test]
fn edit_after_remote_delete_recreates_or_surfaces() {
    block_on(async {
        for (policy, recreated) in [
            (MergePolicy::LastWriterWins, true),
            (MergePolicy::Surface, false),
        ] {
            let (_s, mut a, mut b, v) = two_devices(policy).await;
            let id = Uuid::new_v4();
            let base = Item::new(ItemType::Note, "N", 100);
            a.save_item(&v, &id, base.clone()).await.unwrap();
            b.pull(&v).await.unwrap();
            a.delete_item(&v, &id).await.unwrap();
            let mut e = base.clone();
            e.notes = "keep me".into();
            let res = b.save_item(&v, &id, e).await;
            assert_eq!(res.is_ok(), recreated);
        }
    })
}

#[test]
fn server_sees_only_ciphertext() {
    block_on(async {
        let (server, mut a, _b, v) = two_devices(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        let mut it = Item::new(ItemType::Login, "Super secret title", 1);
        it.notes = "hunter2".into();
        a.save_item(&v, &id, it).await.unwrap();
        let s = server.0.borrow();
        let ct = s.vaults[&v].items[&id].1.clone().unwrap();
        let raw = unb64(&ct).unwrap();
        assert_eq!(raw[0], 2);
        assert!(!String::from_utf8_lossy(&raw).contains("hunter2"));
        assert!(!ct.contains("hunter2"));
        assert!(!s.vaults[&v].meta.contains("P\""));
    })
}

#[test]
fn failed_pull_does_not_advance_revision() {
    block_on(async {
        let (server, mut a, mut b, v) = two_devices(MergePolicy::LastWriterWins).await;
        a.save_item(&v, &Uuid::new_v4(), Item::new(ItemType::Note, "x", 1))
            .await
            .unwrap();
        server.0.borrow_mut().fail_next = Some(TransportError::Network("down".into()));
        assert!(matches!(
            b.pull(&v).await,
            Err(PassError::Transport(TransportError::Network(_)))
        ));
        assert_eq!(b.cache().vault_revision(&v).unwrap(), 0);
        // A corrupt item (wrong key on this device) fails the whole pull and leaves the cache alone.
        let mut c = SyncClient::new(server.clone(), MemoryCache::new(), MergePolicy::Surface);
        c.add_vault_key(v, VaultKey::from_bytes([1u8; 32]));
        assert!(matches!(c.pull(&v).await, Err(PassError::Decrypt)));
        assert_eq!(c.cache().vault_revision(&v).unwrap(), 0);
        assert!(c.cache().list_items(&v).unwrap().is_empty());
        assert_eq!(b.pull(&v).await.unwrap().updated.len(), 1);
    })
}

#[test]
fn personal_vault_key_roundtrip_through_the_server() {
    block_on(async {
        use beebeeb_core::kdf::MasterKey;
        use beebeeb_core::product_keys::{Product, derive_product_key};
        let root = derive_product_key(&MasterKey::from_bytes([3u8; 32]), Product::Pass).unwrap();
        let server = Fake::default();
        let vid = Uuid::new_v4();
        let key = VaultKey::generate();
        let wrapped = wrap_vault_key(&root, &vid, &key).unwrap();
        let mut a = SyncClient::new(server.clone(), MemoryCache::new(), MergePolicy::Surface);
        a.create_vault(
            vid,
            key,
            &wrapped,
            &VaultMeta {
                name: "Personal".into(),
                icon: "key".into(),
                color: String::new(),
            },
        )
        .await
        .unwrap();
        let id = Uuid::new_v4();
        a.save_item(&vid, &id, Item::new(ItemType::Note, "n", 1))
            .await
            .unwrap();

        // A new device: list vaults, unwrap with pass_root, read meta and items.
        let row = server.list_vaults().await.unwrap().vaults.remove(0);
        let k = beebeeb_pass::envelope::unwrap_vault_key(
            &root,
            &row.id,
            &unb64(&row.wrapped_key).unwrap(),
        )
        .unwrap();
        let mut d = SyncClient::new(server, MemoryCache::new(), MergePolicy::Surface);
        d.add_vault_key(row.id, k);
        assert_eq!(
            d.open_vault_meta(&row.id, &row.encrypted_meta)
                .unwrap()
                .name,
            "Personal"
        );
        assert_eq!(d.pull(&row.id).await.unwrap().updated, vec![id]);
    })
}

#[test]
fn wire_shapes() {
    block_on(async {
        let row: ItemsResponse = serde_json::from_str(
        r#"{"items":[{"id":"00000000-0000-0000-0000-000000000001","revision":3,"deleted":true}],"revision":3}"#,
    )
    .unwrap();
        assert!(row.items[0].deleted && row.items[0].ciphertext.is_none());
        let r: VaultList = serde_json::from_str(
        r#"{"vaults":[{"id":"00000000-0000-0000-0000-000000000001","role":"viewer","wrapped_key":"AA==","encrypted_meta":"AA==","revision":1}]}"#,
    )
    .unwrap();
        assert_eq!(r.vaults[0].role, Role::Viewer);
        let put = serde_json::to_value(PutItem {
            ciphertext: "AA==".into(),
            base_revision: 0,
        })
        .unwrap();
        assert_eq!(
            put,
            serde_json::json!({"ciphertext":"AA==","base_revision":0})
        );
    })
}

#[test]
fn recreate_over_tombstone_uses_tombstone_revision() {
    block_on(async {
        let (_s, mut a, mut b, v) = two_devices(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        a.save_item(&v, &id, Item::new(ItemType::Note, "n", 1))
            .await
            .unwrap();
        let tomb = a.delete_item(&v, &id).await.unwrap();
        // Same client: the delete's revision is the base for a fresh save.
        let again = a
            .save_item(&v, &id, Item::new(ItemType::Note, "n2", 2))
            .await
            .unwrap();
        assert!(again.revision > tomb);
        // Another client that only learns of the tombstone via pull recreates too.
        b.pull(&v).await.unwrap();
        b.delete_item(&v, &id).await.unwrap();
        let r = b
            .save_item(&v, &id, Item::new(ItemType::Note, "n3", 3))
            .await
            .unwrap();
        assert!(r.revision > again.revision);
    })
}

#[test]
fn edit_keeps_item_key_across_saves_and_devices() {
    block_on(async {
        let (_s, mut a, mut b, v) = two_devices(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        let mut it = Item::new(ItemType::Login, "L", 1);
        a.save_item(&v, &id, it.clone()).await.unwrap();
        let k1 = *a.item_key(&v, &id).unwrap().as_bytes();
        it.title = "L2".into();
        a.save_item(&v, &id, it).await.unwrap();
        assert_eq!(*a.item_key(&v, &id).unwrap().as_bytes(), k1);
        b.pull(&v).await.unwrap();
        assert_eq!(*b.item_key(&v, &id).unwrap().as_bytes(), k1);
        assert!(a.vault_key(&v).is_some());
    })
}

#[test]
fn drop_vault_forgets_key_and_items_but_keeps_others() {
    block_on(async {
        let (_s, mut a, _b, v1) = two_devices(MergePolicy::LastWriterWins).await;
        let v2 = Uuid::new_v4();
        a.create_vault(
            v2,
            VaultKey::from_bytes([5u8; 32]),
            b"wrapped",
            &VaultMeta {
                name: "Q".into(),
                icon: String::new(),
                color: String::new(),
            },
        )
        .await
        .unwrap();
        let (i1, i2) = (Uuid::new_v4(), Uuid::new_v4());
        a.save_item(&v1, &i1, Item::new(ItemType::Note, "a", 1))
            .await
            .unwrap();
        a.save_item(&v2, &i2, Item::new(ItemType::Note, "b", 1))
            .await
            .unwrap();

        a.drop_vault(&v1).unwrap();
        assert!(a.vault_key(&v1).is_none());
        assert!(a.item_key(&v1, &i1).is_none());
        assert!(a.cache().list_items(&v1).unwrap().is_empty());
        assert!(matches!(
            a.pull(&v1).await,
            Err(PassError::UnknownVault(id)) if id == v1
        ));
        assert!(matches!(
            a.save_item(&v1, &i1, Item::new(ItemType::Note, "x", 2))
                .await,
            Err(PassError::UnknownVault(_))
        ));

        // The other vault still works.
        assert!(a.vault_key(&v2).is_some());
        assert_eq!(a.cache().list_items(&v2).unwrap().len(), 1);
        a.save_item(&v2, &i2, Item::new(ItemType::Note, "b2", 2))
            .await
            .unwrap();
    })
}

#[test]
fn list_vaults_drops_a_vault_the_listing_no_longer_has() {
    block_on(async {
        use beebeeb_core::kdf::MasterKey;
        use beebeeb_core::product_keys::{Product, derive_product_key};
        let root = derive_product_key(&MasterKey::from_bytes([3u8; 32]), Product::Pass).unwrap();
        let server = Fake::default();
        let mut a = SyncClient::new(server.clone(), MemoryCache::new(), MergePolicy::Surface);
        let mut ids = Vec::new();
        for n in ["One", "Two"] {
            let vid = Uuid::new_v4();
            let key = VaultKey::generate();
            let wrapped = wrap_vault_key(&root, &vid, &key).unwrap();
            a.create_vault(
                vid,
                key,
                &wrapped,
                &VaultMeta {
                    name: n.into(),
                    icon: String::new(),
                    color: String::new(),
                },
            )
            .await
            .unwrap();
            a.save_item(&vid, &Uuid::new_v4(), Item::new(ItemType::Note, n, 1))
                .await
                .unwrap();
            ids.push(vid);
        }
        assert_eq!(a.list_vaults(&root).await.unwrap().len(), 2);
        let (gone, kept) = (ids[0], ids[1]);

        // Membership of the first vault ends server-side.
        server.0.borrow_mut().vaults.remove(&gone);
        assert_eq!(a.list_vaults(&root).await.unwrap().len(), 1);
        assert!(a.vault_key(&gone).is_none());
        assert!(a.cache().list_items(&gone).unwrap().is_empty());
        assert!(a.item_key(&gone, &Uuid::new_v4()).is_none());
        assert!(a.vault_key(&kept).is_some());
        assert_eq!(a.cache().list_items(&kept).unwrap().len(), 1);
    })
}

#[test]
fn save_item_from_merges_against_the_editors_base_even_when_the_cache_is_ahead() {
    block_on(async {
        let (_s, mut a, mut b, v) = two_devices(MergePolicy::LastWriterWins).await;
        let id = Uuid::new_v4();
        let base = Item::new(ItemType::Login, "Mail", 100);
        let rev0 = a.save_item(&v, &id, base.clone()).await.unwrap().revision;
        b.pull(&v).await.unwrap();

        let mut ea = base.clone();
        ea.notes = "from a".into();
        ea.updated = 200;
        a.save_item(&v, &id, ea).await.unwrap();
        // b's cache already holds a's copy (a sync ran after the editor opened); the editor's base is still rev0.
        b.pull(&v).await.unwrap();

        let mut eb = base.clone();
        eb.title = "Mail (b)".into();
        eb.updated = 300;
        let saved = b
            .save_item_from(&v, &id, eb, Some(base.clone()), rev0, MergePolicy::Surface)
            .await
            .unwrap();
        assert!(saved.merged);
        assert_eq!(saved.item.title, "Mail (b)");
        assert_eq!(saved.item.notes, "from a");

        // The same field on both sides: a conflict, nothing written.
        let mut ec = base.clone();
        ec.notes = "from c".into();
        ec.updated = 400;
        let err = b
            .save_item_from(&v, &id, ec, Some(base), rev0, MergePolicy::Surface)
            .await
            .unwrap_err();
        assert!(matches!(err, PassError::Conflict { .. }));
        a.pull(&v).await.unwrap();
        assert_eq!(
            a.cache().get_item(&v, &id).unwrap().unwrap().item.notes,
            "from a"
        );
    })
}
