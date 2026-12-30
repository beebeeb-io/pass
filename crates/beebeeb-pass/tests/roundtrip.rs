//! Whole trip: local -> account (upgrade) -> new local (downgrade) keeps every item, id and byte.
//! Three paths: same root + Separate, other root + Separate, other root + Merge (KeepBoth).
//! The fake server and local wrapper are copied from tests/upgrade.rs.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_pass::api::*;
use beebeeb_pass::attach::{self, CHUNK_SIZE};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::local::LocalRoot;
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use beebeeb_pass::passkey_provider;
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::upgrade::{self, DuplicateRule, Journal, Target};
use beebeeb_pass::{TransportError, downgrade};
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

// ---- local side -------------------------------------------------------------------------------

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

// ---- the account: a fake server ------------------------------------------------------------------

#[derive(Default)]
struct VaultState {
    wrapped_key: String,
    meta: String,
    revision: u64,
    items: BTreeMap<Uuid, (u64, Option<String>)>,
}
#[derive(Default)]
struct Att {
    complete: bool,
    chunks: BTreeMap<u32, Vec<u8>>,
}
#[derive(Default)]
struct Server {
    vaults: BTreeMap<Uuid, VaultState>,
    atts: BTreeMap<String, Att>,
    /// Mutating calls still allowed before a network error (cleared after it fires).
    budget: Option<usize>,
    /// The next PUT is applied, then answers with a network error.
    lose_put: bool,
    creates: usize,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Server>>);

fn net() -> TransportError {
    TransportError::Network("injected".into())
}
fn spend(s: &mut Server) -> Result<(), TransportError> {
    if let Some(b) = s.budget {
        if b == 0 {
            s.budget = None;
            return Err(net());
        }
        s.budget = Some(b - 1);
    }
    Ok(())
}

impl Fake {
    fn live(&self, v: &Uuid) -> usize {
        self.0.borrow().vaults[v]
            .items
            .values()
            .filter(|(_, c)| c.is_some())
            .count()
    }
    fn att_count(&self) -> usize {
        self.0.borrow().atts.len()
    }
    fn corrupt(&self, v: &Uuid, item: &Uuid) {
        let mut s = self.0.borrow_mut();
        let e = s.vaults.get_mut(v).unwrap().items.get_mut(item).unwrap();
        let ct = e.1.as_mut().unwrap();
        let last = ct.pop().unwrap();
        ct.push(if last == 'A' { 'B' } else { 'A' });
    }
    fn row(&self, v: &Uuid) -> (String, String) {
        let s = self.0.borrow();
        (s.vaults[v].wrapped_key.clone(), s.vaults[v].meta.clone())
    }
}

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
        spend(&mut s)?;
        if s.vaults.contains_key(&b.id) {
            return Err(TransportError::Conflict {
                current_revision: 1,
            });
        }
        s.creates += 1;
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
    async fn update_vault(&self, _: &Uuid, _: &UpdateVault) -> Result<u64, TransportError> {
        unimplemented!()
    }
    async fn list_items(&self, id: &Uuid, since: u64) -> Result<ItemsResponse, TransportError> {
        let s = self.0.borrow();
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
        spend(&mut s)?;
        let lose = std::mem::take(&mut s.lose_put);
        let v = s.vaults.get_mut(id).unwrap();
        let cur = v.items.get(item).map(|(r, _)| *r).unwrap_or(0);
        if b.base_revision != cur {
            return Err(TransportError::Conflict {
                current_revision: v.revision,
            });
        }
        v.revision += 1;
        v.items
            .insert(*item, (v.revision, Some(b.ciphertext.clone())));
        if lose {
            return Err(net());
        }
        Ok(v.revision)
    }
    async fn delete_item(&self, _: &Uuid, _: &Uuid, _: u64) -> Result<u64, TransportError> {
        unimplemented!()
    }
    async fn delete_vault(&self, id: &Uuid, _: u64) -> Result<(), TransportError> {
        self.0.borrow_mut().vaults.remove(id);
        Ok(())
    }
    async fn attachment_create(
        &self,
        _: &Uuid,
        _: &Uuid,
        a: &str,
        _: u64,
        _: u32,
    ) -> Result<(), TransportError> {
        let mut s = self.0.borrow_mut();
        spend(&mut s)?;
        if s.atts.contains_key(a) {
            return Err(TransportError::Http {
                status: 400,
                body: "attachment id already exists".into(),
            });
        }
        s.atts.insert(a.into(), Att::default());
        Ok(())
    }
    async fn attachment_put_chunk(
        &self,
        _: &Uuid,
        _: &Uuid,
        a: &str,
        i: u32,
        f: &[u8],
    ) -> Result<(), TransportError> {
        let mut s = self.0.borrow_mut();
        spend(&mut s)?;
        s.atts.get_mut(a).unwrap().chunks.insert(i, f.to_vec());
        Ok(())
    }
    async fn attachment_complete(&self, _: &Uuid, _: &Uuid, a: &str) -> Result<(), TransportError> {
        let mut s = self.0.borrow_mut();
        spend(&mut s)?;
        s.atts.get_mut(a).unwrap().complete = true;
        Ok(())
    }
    async fn attachment_get_chunk(
        &self,
        _: &Uuid,
        _: &Uuid,
        a: &str,
        i: u32,
    ) -> Result<Vec<u8>, TransportError> {
        let s = self.0.borrow();
        s.atts
            .get(a)
            .and_then(|b| b.chunks.get(&i))
            .cloned()
            .ok_or(TransportError::Http {
                status: 404,
                body: "{}".into(),
            })
    }
    async fn attachment_delete(&self, _: &Uuid, _: &Uuid, a: &str) -> Result<(), TransportError> {
        self.0.borrow_mut().atts.remove(a);
        Ok(())
    }
}

type Local = SyncClient<Shared, MemoryCache>;
type Remote = SyncClient<Fake, MemoryCache>;

const PW: &str = "Correct-Horse-9-Battery";

fn meta(n: &str) -> VaultMeta {
    VaultMeta {
        name: n.into(),
        icon: String::new(),
        color: String::new(),
    }
}
fn text(name: &str, v: &str) -> Field {
    Field::new(name, FieldKind::Text, v)
}
fn login(title: &str, url: &str, user: &str, updated: i64) -> Item {
    let mut it = Item::new(ItemType::Login, title, 1);
    it.urls.push(url.into());
    it.fields.push(text("Username", user));
    it.fields
        .push(Field::new("Password", FieldKind::Hidden, "pw"));
    it.updated = updated;
    it
}
fn lc(shared: &Shared, slot: &EntryKeySlot) -> Local {
    SyncClient::new(
        shared.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(slot.clone())
}
fn rc(fake: &Fake, slot: &EntryKeySlot) -> Remote {
    SyncClient::new(
        fake.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(slot.clone())
}
fn big() -> Vec<u8> {
    (0..2 * CHUNK_SIZE + 17).map(|i| (i % 251) as u8).collect()
}
fn root_of(master: &MasterKey) -> (ProductKey, EntryKeySlot) {
    let root = derive_product_key(master, Product::Pass).unwrap();
    (root, EntryKeySlot::of(master))
}

/// What a client sees: vault id -> name, item id -> (vault, item).
type View = (BTreeMap<Uuid, String>, BTreeMap<Uuid, (Uuid, Item)>);

async fn snap<T: PassTransport>(c: &mut SyncClient<T, MemoryCache>, root: &ProductKey) -> View {
    let mut names = BTreeMap::new();
    let mut items = BTreeMap::new();
    for v in c.list_vaults(root).await.unwrap() {
        names.insert(v.id, v.name);
        let (_, rows) = c.fetch_since(&v.id, 0).await.unwrap();
        for r in rows {
            if !r.deleted {
                items.insert(r.id, (v.id, r.item.unwrap()));
            }
        }
    }
    (names, items)
}

/// The seeded local vault. Returns (shared store, vault id, passkey PKCS#8 base64, attachments by item).
async fn seed_local(
    lroot: &ProductKey,
    lkey: &EntryKeySlot,
    dups: bool,
) -> (Shared, Uuid, String, Vec<(Uuid, String, Vec<u8>)>) {
    let shared = Shared(Rc::new(
        LocalTransport::open(MemoryBackend::default())
            .await
            .unwrap(),
    ));
    let mut c = lc(&shared, lkey);
    let (vault, _) = c.create_new_vault(lroot, &meta("Personal")).await.unwrap();
    let req = serde_json::json!({"challenge": "Y2hhbGxlbmdl", "rp": {"id": "example.org", "name": "Ex"},
        "user": {"id": "dXNlci0x", "name": "ann@example.org"}, "pubKeyCredParams": [{"type": "public-key", "alg": -7}]})
    .to_string();
    let created = passkey_provider::create(&req, "https://example.org", 5, true, true).unwrap();
    let pk_key = created.record.key.clone();
    let mut ids = vec![];
    for (n, t) in ItemType::ALL.into_iter().enumerate() {
        let id = Uuid::new_v4();
        let mut it = Item::from_template(t, format!("t-{}", t.name()), 10 + n as i64);
        it.notes = format!("note for {}", t.name());
        it.fields.push(text("Custom", &format!("custom {n}")));
        it.fields
            .push(Field::new("Custom secret", FieldKind::Hidden, "s3cret"));
        it.favorite = n % 3 == 0;
        if n % 4 == 1 {
            it.trashed = Some(900 + n as i64);
        }
        if t == ItemType::Login {
            it.totp = Some("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into());
        }
        if t == ItemType::Passkey {
            it.passkeys.push(created.record.clone());
        }
        c.save_item(&vault, &id, it).await.unwrap();
        ids.push((t, id));
    }
    let id_of = |t: ItemType| ids.iter().find(|(x, _)| *x == t).unwrap().1;
    let mut atts = vec![];
    for (t, name, data) in [
        (ItemType::Note, "big.bin", big()),
        (ItemType::Card, "s.txt", b"small file".to_vec()),
    ] {
        let a = attach::upload(
            &mut c,
            &vault,
            &id_of(t),
            name,
            "application/octet-stream",
            &data,
            &mut |_, _| {},
        )
        .await
        .unwrap();
        atts.push((id_of(t), a.id, data));
    }
    assert_eq!(atts[0].2.len() / CHUNK_SIZE, 2, "one file of 3 chunks");
    if dups {
        for (t, u, n, up) in [
            ("L1", "https://Example.com/login/", "Alice", 200),
            ("L2", "https://other.org/", "bob", 100),
        ] {
            c.save_item(&vault, &Uuid::new_v4(), login(t, u, n, up))
                .await
                .unwrap();
        }
    }
    (shared, vault, pk_key, atts)
}

/// An item without the ids of its files: a file gets an id of its own in the account.
fn no_ids(it: &Item) -> Item {
    let mut it = it.clone();
    for a in &mut it.attachments {
        a.id.clear();
    }
    it
}

/// Upgrade, then downgrade every account vault into a new local root; check the whole trip.
async fn trip(same_root: bool, merge: bool) {
    let lr = LocalRoot::create(PW, 1).unwrap().0;
    let ((lroot, lkey), (aroot, akey)) = if same_root {
        (root_of(lr.master()), root_of(lr.master()))
    } else {
        let of = |seed: u8| root_of(&MasterKey::from_bytes([seed; 32]));
        (of(1), of(2))
    };
    let (shared, vault, pk_key, atts) = seed_local(&lroot, &lkey, merge).await;
    let fake = Fake::default();
    let mut local_view = snap(&mut lc(&shared, &lkey), &lroot).await;
    assert_eq!(
        local_view.1.len(),
        ItemType::ALL.len() + if merge { 2 } else { 0 }
    );

    // the account side
    let mut account_items: BTreeMap<Uuid, Item> = BTreeMap::new();
    let target = if merge {
        let mut c = rc(&fake, &akey);
        let (into, _) = c.create_new_vault(&aroot, &meta("Work")).await.unwrap();
        for (t, u, n, up) in [
            ("A1", "http://example.com/login", "alice", 100),
            ("A2", "https://other.org", "BOB", 500),
            ("A3", "https://unrelated.net", "zed", 50),
        ] {
            let id = Uuid::new_v4();
            c.save_item(&into, &id, login(t, u, n, up)).await.unwrap();
        }
        let view = snap(&mut rc(&fake, &akey), &aroot).await;
        account_items = view.1.into_iter().map(|(k, (_, i))| (k, i)).collect();
        Target::Merge { into }
    } else {
        Target::Separate
    };

    // upgrade
    let mut j = Journal::default();
    {
        let mut l = lc(&shared, &lkey);
        let mut r = rc(&fake, &akey);
        upgrade::run(
            &mut l,
            &lroot,
            &mut r,
            &aroot,
            &target,
            DuplicateRule::KeepBoth,
            &mut j,
            &mut |_| Ok(()),
            &mut |_| {},
        )
        .await
        .unwrap();
    }
    // the upgrade's own verify leaves the journal verified
    {
        let mut l = lc(&shared, &lkey);
        l.list_vaults(&lroot).await.unwrap();
        let mut r = rc(&fake, &akey);
        r.list_vaults(&aroot).await.unwrap();
        let rep = upgrade::verify(&mut l, &lroot, &mut r, &aroot, &mut j)
            .await
            .unwrap();
        assert!(rep.mismatches.is_empty() && j.verified);
    }
    if !same_root {
        assert!(
            rc(&fake, &akey).list_vaults(&lroot).await.is_err(),
            "old local root opens the account"
        );
    }
    let acct = snap(&mut rc(&fake, &akey), &aroot).await;
    let acct_vault = match &target {
        Target::Merge { into } => *into,
        Target::Separate => vault,
    };
    assert_eq!(acct.0.len(), 1);

    // downgrade into a new local root
    let backend = MemoryBackend::default();
    let new_local = LocalTransport::open(backend.clone()).await.unwrap();
    let (new_root, _) = LocalRoot::create("Another-Password-2", 2).unwrap();
    let rep = downgrade::run(
        &mut rc(&fake, &akey),
        &aroot,
        &new_local,
        &new_root,
        &[acct_vault],
        &mut |_| {},
    )
    .await
    .unwrap();
    assert!(rep.mismatches.is_empty());
    assert_eq!((rep.attachments_ok, rep.attachments_total), (2, 2));
    let fin = Shared(Rc::new(new_local));
    assert!(
        lc(&fin, &akey).list_vaults(&aroot).await.is_err(),
        "account root opens the final local vault"
    );
    let mut fc = lc(&fin, &new_root.entry_key());
    let final_view = snap(&mut fc, new_root.pass_root()).await;

    // vault names: the final one is the account's
    assert_eq!(final_view.0, acct.0);
    assert_eq!(final_view.0.keys().collect::<Vec<_>>(), vec![&acct_vault]);
    if !merge {
        assert_eq!(final_view.0[&vault], "Personal");
    }
    // every local item survived with its id (nothing collided), and the account's own items too
    for (id, (_, item)) in local_view.1.iter_mut() {
        let (v, got) = &final_view.1[id];
        assert_eq!(*v, acct_vault);
        if item.is_key_entry() {
            item.trashed = None; // the entry never stays in the trash
        }
        assert_eq!(no_ids(got), no_ids(item), "item {id}");
    }
    for (id, item) in &account_items {
        assert_eq!(&final_view.1[id].1, item);
    }
    assert_eq!(final_view.1.len(), local_view.1.len() + account_items.len());
    // trashed and favourite flags came through
    assert!(final_view.1.values().any(|(_, i)| i.trashed.is_some()));
    assert!(final_view.1.values().any(|(_, i)| i.favorite));
    // passkey PKCS#8 bytes
    let pk = final_view
        .1
        .values()
        .flat_map(|(_, i)| i.passkeys.iter())
        .collect::<Vec<_>>();
    assert_eq!(pk.len(), 1);
    assert_eq!(pk[0].key, pk_key);
    // attachment bytes
    for (item, _, data) in &atts {
        let aid = &final_view.1[item].1.attachments[0].id;
        let got = attach::download(&mut fc, &acct_vault, item, aid)
            .await
            .unwrap();
        assert!(&got == data, "attachment {aid}");
    }
}

#[test]
fn an_older_row_never_wins_from_the_cache() {
    block_on(async {
        let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
        let slot = EntryKeySlot::of(&MasterKey::from_bytes([7; 32]));
        let fake = Fake::default();
        let mut c = rc(&fake, &slot);
        let (v, _) = c.create_new_vault(&root, &meta("Personal")).await.unwrap();
        c.list_vaults(&root).await.unwrap();
        let id = Uuid::new_v4();
        let cur = c
            .save_item(&v, &id, login("new", "https://a.org/", "ann", 2))
            .await
            .unwrap();
        let newer = Item::new(ItemType::Login, "newer", 3);
        let rev = c.put_at(&v, &id, &newer, cur.revision).await.unwrap();
        c.pull(&v).await.unwrap();
        // A row sealed with the item's key at a lower revision than the cached item.
        let stale_ct = c
            .seal_item(&v, &id, &login("old", "https://a.org/", "ann", 1))
            .unwrap();
        let resp = ItemsResponse {
            items: vec![ItemRow {
                id,
                revision: rev - 1,
                deleted: false,
                ciphertext: Some(b64(&stale_ct)),
            }],
            revision: rev + 1,
        };
        let report = c.apply_pull(&v, rev, resp).unwrap();
        assert!(report.updated.is_empty());
        assert_eq!(c.cache().get_item(&v, &id).unwrap().unwrap().revision, rev);
        assert_eq!(
            c.cache().get_item(&v, &id).unwrap().unwrap().item.title,
            "newer"
        );
    });
}

#[test]
fn says_more_is_false_for_an_own_save() {
    block_on(async {
        let root = derive_product_key(&MasterKey::from_bytes([7; 32]), Product::Pass).unwrap();
        let slot = EntryKeySlot::of(&MasterKey::from_bytes([7; 32]));
        let fake = Fake::default();
        let mut c = rc(&fake, &slot);
        let (v, _) = c.create_new_vault(&root, &meta("Personal")).await.unwrap();
        c.list_vaults(&root).await.unwrap();
        let id = Uuid::new_v4();
        let saved = c
            .save_item(&v, &id, login("one", "https://a.org/", "ann", 1))
            .await
            .unwrap();
        let ct = c
            .seal_item(&v, &id, &login("one", "https://a.org/", "ann", 1))
            .unwrap();
        let seen = ItemsResponse {
            items: vec![ItemRow {
                id,
                revision: saved.revision,
                deleted: false,
                ciphertext: Some(b64(&ct)),
            }],
            revision: saved.revision,
        };
        assert!(!c.says_more(&v, &seen).unwrap());
        let newer = ItemsResponse {
            items: vec![ItemRow {
                id,
                revision: saved.revision + 1,
                deleted: false,
                ciphertext: Some(b64(&ct)),
            }],
            revision: saved.revision + 1,
        };
        assert!(c.says_more(&v, &newer).unwrap());
    });
}

#[test]
fn same_root_separate_then_downgrade() {
    block_on(trip(true, false));
}

#[test]
fn other_root_separate_then_downgrade() {
    block_on(trip(false, false));
}

#[test]
fn other_root_merge_keep_both_then_downgrade() {
    block_on(trip(false, true));
}
