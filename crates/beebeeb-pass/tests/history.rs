//! Item history, restore, move between vaults and trash purge against an in-memory server that keeps revisions.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use beebeeb_pass::TransportError;
use beebeeb_pass::api::*;
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::history::{item_history, restore_revision};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Item, ItemType, VaultMeta};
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

#[derive(Default)]
struct VaultState {
    revision: u64,
    items: BTreeMap<Uuid, (u64, Option<String>)>,
    history: BTreeMap<Uuid, Vec<HistoryRow>>,
}
#[derive(Clone, Default)]
struct Fake(Rc<RefCell<BTreeMap<Uuid, VaultState>>>);

impl PassTransport for Fake {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        unimplemented!()
    }
    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        self.0.borrow_mut().insert(
            b.id,
            VaultState {
                revision: 1,
                ..Default::default()
            },
        );
        Ok(1)
    }
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        unimplemented!()
    }
    async fn list_items(&self, id: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        let s = self.0.borrow();
        let v = &s[id];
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
        let v = s.get_mut(id).unwrap();
        let cur = v.items.get(item).map(|(r, _)| *r).unwrap_or(0);
        if b.base_revision != cur {
            return Err(TransportError::Conflict {
                current_revision: v.revision,
            });
        }
        if let Some((r, Some(ct))) = v.items.get(item).cloned() {
            v.history.entry(*item).or_default().push(HistoryRow {
                revision: r,
                ciphertext: ct,
                created_at: r as i64,
            });
        }
        v.revision += 1;
        v.items
            .insert(*item, (v.revision, Some(b.ciphertext.clone())));
        Ok(v.revision)
    }
    async fn delete_item(&self, id: &Uuid, item: &Uuid, base: u64) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let v = s.get_mut(id).unwrap();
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
    async fn item_history(
        &self,
        id: &Uuid,
        item: &Uuid,
    ) -> Result<HistoryResponse, TransportError> {
        let s = self.0.borrow();
        let mut revisions = s[id].history.get(item).cloned().unwrap_or_default();
        revisions.reverse();
        Ok(HistoryResponse { revisions })
    }
}

type Client = SyncClient<Fake, MemoryCache>;

fn meta() -> VaultMeta {
    VaultMeta {
        name: "P".into(),
        icon: String::new(),
        color: String::new(),
    }
}

async fn setup() -> (Client, Uuid, Uuid) {
    let mut c = SyncClient::new(
        Fake::default(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    c.create_vault(a, VaultKey::from_bytes([1; 32]), b"w", &meta())
        .await
        .unwrap();
    c.create_vault(b, VaultKey::from_bytes([2; 32]), b"w", &meta())
        .await
        .unwrap();
    (c, a, b)
}

fn login(title: &str, notes: &str) -> Item {
    let mut i = Item::new(ItemType::Login, title, 100);
    i.notes = notes.into();
    i
}

#[test]
fn restore_gives_old_content_at_a_new_revision() {
    block_on(async {
        let (mut c, v, _) = setup().await;
        let id = Uuid::new_v4();
        c.save_item(&v, &id, login("site", "one")).await.unwrap();
        c.save_item(&v, &id, login("site", "two")).await.unwrap();
        let s3 = c.save_item(&v, &id, login("site", "three")).await.unwrap();

        let hist = item_history(&mut c, &v, &id).await.unwrap();
        assert_eq!(hist.len(), 2);
        assert!(hist[0].revision > hist[1].revision);
        assert_eq!(hist[1].item.notes, "one");
        let old = hist[1].revision;

        let r = restore_revision(&mut c, &v, &id, old).await.unwrap();
        assert_eq!(r.item.notes, "one");
        assert!(r.revision > s3.revision);
        // A fresh client reads the restored content at the new revision; history grew, nothing rewritten.
        let hist = item_history(&mut c, &v, &id).await.unwrap();
        assert_eq!(hist.len(), 3);
        assert_eq!(hist[0].item.notes, "three");
        let (_, rows) = c.fetch_since(&v, 0).await.unwrap();
        assert_eq!(rows[0].revision, r.revision);
        assert_eq!(rows[0].item.as_ref().unwrap().notes, "one");
        assert!(restore_revision(&mut c, &v, &id, 9999).await.is_err());
    });
}

#[test]
fn move_keeps_item_readable_and_gone_from_source() {
    block_on(async {
        let (mut c, a, b) = setup().await;
        let id = Uuid::new_v4();
        c.save_item(&a, &id, login("moved", "secret"))
            .await
            .unwrap();
        let rev = c.move_item(&a, &b, &id).await.unwrap();

        let (_, src) = c.fetch_since(&a, 0).await.unwrap();
        assert!(src[0].deleted && src[0].item.is_none());
        let (_, dst) = c.fetch_since(&b, 0).await.unwrap();
        assert_eq!(dst[0].revision, rev);
        assert_eq!(dst[0].item.as_ref().unwrap().notes, "secret");
        // Opens with the target vault key only, same item key.
        assert!(c.item_key(&b, &id).is_some());
        // And back again (over the source tombstone).
        c.move_item(&b, &a, &id).await.unwrap();
        let (_, back) = c.fetch_since(&a, 0).await.unwrap();
        assert_eq!(back[0].item.as_ref().unwrap().notes, "secret");
        assert!(c.move_item(&a, &a, &id).await.is_err());
    });
}

#[test]
fn purge_leaves_younger_trash_alone() {
    block_on(async {
        let (mut c, v, _) = setup().await;
        let (old, young, live) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut o = login("old", "");
        o.trashed = Some(1_000);
        let mut y = login("young", "");
        y.trashed = Some(9_000);
        c.save_item(&v, &old, o).await.unwrap();
        c.save_item(&v, &young, y).await.unwrap();
        c.save_item(&v, &live, login("live", "")).await.unwrap();

        let purged = c.purge_trash(&v, 5_000).await.unwrap();
        assert_eq!(purged, vec![old]);
        let (_, rows) = c.fetch_since(&v, 0).await.unwrap();
        let alive: Vec<_> = rows.iter().filter(|r| !r.deleted).map(|r| r.id).collect();
        assert!(alive.contains(&young) && alive.contains(&live) && !alive.contains(&old));
    });
}
