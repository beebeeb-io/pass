//! Upgrade (local -> account): separate and merge, resume from the journal, a lost PUT, verify mismatch.
//! Local is a `LocalTransport<MemoryBackend>`; the account is a fake server with revisions and attachments.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_pass::api::*;
use beebeeb_pass::attach::{self, CHUNK_SIZE};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey, VaultMeta};
use beebeeb_pass::store::{LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::upgrade::{self, DuplicateRule, Journal, Target};
use beebeeb_pass::{PassError, TransportError};
use uuid::Uuid;

/// Items the seed saves: one of each item type.
const TYPED: usize = ItemType::ALL.len();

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
    /// (vault, item) the attachment was created in; ids are global, a delete only reaches its own slot.
    slot: (Uuid, Uuid),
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
    async fn delete_item(&self, id: &Uuid, item: &Uuid, _: u64) -> Result<u64, TransportError> {
        let mut s = self.0.borrow_mut();
        let v = s.vaults.get_mut(id).unwrap();
        v.revision += 1;
        v.items.insert(*item, (v.revision, None));
        Ok(v.revision)
    }
    async fn delete_vault(&self, id: &Uuid, _: u64) -> Result<(), TransportError> {
        self.0.borrow_mut().vaults.remove(id);
        Ok(())
    }
    async fn attachment_create(
        &self,
        v: &Uuid,
        i: &Uuid,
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
        s.atts.insert(
            a.into(),
            Att {
                slot: (*v, *i),
                ..Att::default()
            },
        );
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
    async fn attachment_delete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        let mut s = self.0.borrow_mut();
        if s.atts.get(a).is_some_and(|x| x.slot == (*v, *i)) {
            s.atts.remove(a);
        }
        Ok(())
    }
}

// ---- fixtures -----------------------------------------------------------------------------------

type Local = SyncClient<Shared, MemoryCache>;
type Remote = SyncClient<Fake, MemoryCache>;

fn root(seed: u8) -> ProductKey {
    derive_product_key(&MasterKey::from_bytes([seed; 32]), Product::Pass).unwrap()
}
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
fn lc(shared: &Shared) -> Local {
    SyncClient::new(
        shared.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
}
fn rc(fake: &Fake) -> Remote {
    SyncClient::new(
        fake.clone(),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
}
fn big() -> Vec<u8> {
    (0..2 * CHUNK_SIZE + 17).map(|i| (i % 251) as u8).collect()
}

struct Seed {
    shared: Shared,
    vault: Uuid,
    /// (type, id) of the typed items.
    items: Vec<(ItemType, Uuid)>,
    /// (item with the 3-chunk file, item with the small file)
    att_items: (Uuid, Uuid),
    dups: Vec<Uuid>,
}

/// A local vault: every ItemType, a TOTP, a passkey, 2 attachments (one of 3 chunks); `dups` adds two logins.
async fn seed_local(lroot: &ProductKey, dups: bool) -> Seed {
    let shared = Shared(Rc::new(
        LocalTransport::open(MemoryBackend::default())
            .await
            .unwrap(),
    ));
    let mut c = lc(&shared);
    let (vault, _) = c.create_new_vault(lroot, &meta("Personal")).await.unwrap();
    let mut items = vec![];
    for t in ItemType::ALL {
        let id = Uuid::new_v4();
        let mut it = Item::from_template(t, format!("t-{}", t.name()), 10);
        it.notes = format!("note for {}", t.name());
        if t == ItemType::Login {
            it.totp = Some("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into());
        }
        if t == ItemType::Passkey {
            it.passkeys.push(Passkey {
                id: "pk1".into(),
                rp_id: "example.org".into(),
                user_name: "me".into(),
                user_handle: "aGFuZGxl".into(),
                credential_id: "Y3JlZA".into(),
                key: "a2V5".into(),
                alg: -7,
                created: 5,
            });
        }
        c.save_item(&vault, &id, it).await.unwrap();
        items.push((t, id));
    }
    let id_of = |t: ItemType| items.iter().find(|(x, _)| *x == t).unwrap().1;
    let (note, card) = (id_of(ItemType::Note), id_of(ItemType::Card));
    attach::upload(
        &mut c,
        &vault,
        &note,
        "big.bin",
        "application/octet-stream",
        &big(),
        &mut |_, _| {},
    )
    .await
    .unwrap();
    attach::upload(
        &mut c,
        &vault,
        &card,
        "s.txt",
        "text/plain",
        b"small file",
        &mut |_, _| {},
    )
    .await
    .unwrap();
    let mut dup_ids = vec![];
    if dups {
        for (t, u, n, up) in [
            ("L1", "https://Example.com/login/", "Alice", 200),
            ("L2", "https://other.org/", "bob", 100),
        ] {
            let id = Uuid::new_v4();
            c.save_item(&vault, &id, login(t, u, n, up)).await.unwrap();
            dup_ids.push(id);
        }
    }
    Seed {
        shared,
        vault,
        items,
        att_items: (note, card),
        dups: dup_ids,
    }
}

/// Runs the upgrade with fresh clients over the same transports (a restart). `saved` is the persisted journal.
async fn go(
    seed: &Seed,
    fake: &Fake,
    lroot: &ProductKey,
    aroot: &ProductKey,
    target: &Target,
    rule: DuplicateRule,
    saved: &RefCell<String>,
) -> Result<(), PassError> {
    let mut j: Journal = if saved.borrow().is_empty() {
        Journal::default()
    } else {
        serde_json::from_str(&saved.borrow()).unwrap()
    };
    let mut l = lc(&seed.shared);
    let mut r = rc(fake);
    let mut save = |j: &Journal| {
        *saved.borrow_mut() = serde_json::to_string(j).unwrap();
        Ok(())
    };
    upgrade::run(
        &mut l,
        lroot,
        &mut r,
        aroot,
        target,
        rule,
        &mut j,
        &mut save,
        &mut |_| {},
    )
    .await
}

async fn check(
    seed: &Seed,
    fake: &Fake,
    lroot: &ProductKey,
    aroot: &ProductKey,
    saved: &RefCell<String>,
) -> (upgrade::VerifyReport, Journal) {
    let mut j: Journal = serde_json::from_str(&saved.borrow()).unwrap();
    let mut l = lc(&seed.shared);
    l.list_vaults(lroot).await.unwrap();
    let mut r = rc(fake);
    r.list_vaults(aroot).await.unwrap();
    let rep = upgrade::verify(&mut l, &mut r, aroot, &mut j)
        .await
        .unwrap();
    (rep, j)
}

fn st() -> RefCell<String> {
    RefCell::new(String::new())
}

/// The account's own vault with the given logins; returns (vault id, ids).
async fn account_vault(fake: &Fake, aroot: &ProductKey, items: Vec<(Uuid, Item)>) -> Uuid {
    let mut c = rc(fake);
    let (v, _) = c.create_new_vault(aroot, &meta("Work")).await.unwrap();
    for (id, it) in items {
        c.save_item(&v, &id, it).await.unwrap();
    }
    v
}

async fn dl(r: &mut Remote, v: &Uuid, item: &Uuid, aid: &str) -> Vec<u8> {
    attach::download(r, v, item, aid).await.unwrap()
}

/// Every local item and attachment is on the remote (separate copy), opened with the account root.
async fn assert_separate_complete(
    seed: &Seed,
    fake: &Fake,
    lroot: &ProductKey,
    aroot: &ProductKey,
) {
    let mut l = lc(&seed.shared);
    let mut r = rc(fake);
    l.list_vaults(lroot).await.unwrap();
    r.list_vaults(aroot).await.unwrap();
    l.pull(&seed.vault).await.unwrap();
    r.pull(&seed.vault).await.unwrap();
    let lm = l.cache().list_items(&seed.vault).unwrap();
    let rm = r.cache().list_items(&seed.vault).unwrap();
    assert_eq!(lm.len(), rm.len());
    assert_eq!(fake.live(&seed.vault), lm.len());
    for (id, c) in &lm {
        assert_eq!(
            r.cache().get_item(&seed.vault, id).unwrap().unwrap().item,
            c.item
        );
    }
    let (note, card) = seed.att_items;
    let a = &l
        .cache()
        .get_item(&seed.vault, &note)
        .unwrap()
        .unwrap()
        .item
        .attachments[0];
    assert_eq!(dl(&mut r, &seed.vault, &note, &a.id).await, big());
    let a = &l
        .cache()
        .get_item(&seed.vault, &card)
        .unwrap()
        .unwrap()
        .item
        .attachments[0];
    assert_eq!(dl(&mut r, &seed.vault, &card, &a.id).await, b"small file");
}

#[test]
fn separate_same_root_is_byte_equal() {
    block_on(async {
        let lroot = root(1);
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        let mut l = lc(&seed.shared);
        let mut r = rc(&fake);
        let plan = upgrade::plan(&mut l, &lroot, &mut r, &lroot, Some(&Target::Separate))
            .await
            .unwrap();
        assert!(plan.same_root);
        assert_eq!(plan.vaults.len(), 1);
        let pv = &plan.vaults[0];
        assert_eq!(
            (pv.items, pv.passkeys, pv.totp, pv.attachments),
            (TYPED, 1, 1, 2)
        );
        assert_eq!(pv.attachment_bytes, big().len() as u64 + 10);
        assert!(plan.account_vaults.is_empty() && plan.duplicates.is_empty());

        go(
            &seed,
            &fake,
            &lroot,
            &lroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        // the vault row is byte-equal
        let lrow = seed.shared.0.list_vaults().await.unwrap().vaults[0].clone();
        assert_eq!(
            fake.row(&seed.vault),
            (lrow.wrapped_key, lrow.encrypted_meta)
        );
        // every item's stored ciphertext is byte-equal
        for (_, id) in &seed.items {
            let mine = seed.shared.0.stored_ciphertext(&seed.vault, id).unwrap();
            let theirs = fake.0.borrow().vaults[&seed.vault].items[id]
                .1
                .clone()
                .unwrap();
            assert_eq!(b64(&mine), theirs);
        }
        assert_separate_complete(&seed, &fake, &lroot, &lroot).await;
        let (rep, j) = check(&seed, &fake, &lroot, &lroot, &saved).await;
        assert!(rep.mismatches.is_empty());
        assert_eq!((rep.items_ok, rep.items_total), (TYPED, TYPED));
        assert_eq!((rep.attachments_ok, rep.attachments_total), (2, 2));
        assert!(j.verified);
    });
}

#[test]
fn separate_different_root_rewraps_the_key() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        let mut l = lc(&seed.shared);
        let mut r = rc(&fake);
        let plan = upgrade::plan(&mut l, &lroot, &mut r, &aroot, None)
            .await
            .unwrap();
        assert!(!plan.same_root);
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        let lrow = seed.shared.0.list_vaults().await.unwrap().vaults[0].clone();
        let (wk, meta_b) = fake.row(&seed.vault);
        assert_ne!(wk, lrow.wrapped_key, "wrapped under another root");
        assert_eq!(meta_b, lrow.encrypted_meta);
        for (_, id) in &seed.items {
            let mine = seed.shared.0.stored_ciphertext(&seed.vault, id).unwrap();
            let theirs = fake.0.borrow().vaults[&seed.vault].items[id]
                .1
                .clone()
                .unwrap();
            assert_eq!(b64(&mine), theirs);
        }
        assert_separate_complete(&seed, &fake, &lroot, &aroot).await;
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified);
    });
}

async fn merge_fixture(
    rule: DuplicateRule,
) -> (
    Seed,
    Fake,
    Uuid,
    Vec<Uuid>,
    ProductKey,
    ProductKey,
    RefCell<String>,
) {
    let (lroot, aroot) = (root(1), root(2));
    let seed = seed_local(&lroot, true).await;
    let fake = Fake::default();
    let (a1, a2, a3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let into = account_vault(
        &fake,
        &aroot,
        vec![
            // older than local L1, same url (scheme, case and slash differ) and user (case differs)
            (a1, login("A1", "http://example.com/login", "alice", 100)),
            // newer than local L2
            (a2, login("A2", "https://other.org", "BOB", 500)),
            (a3, login("A3", "https://unrelated.net", "zed", 50)),
        ],
    )
    .await;
    let saved = st();
    go(
        &seed,
        &fake,
        &lroot,
        &aroot,
        &Target::Merge { into },
        rule,
        &saved,
    )
    .await
    .unwrap();
    (seed, fake, into, vec![a1, a2, a3], lroot, aroot, saved)
}

#[test]
fn merge_plan_lists_the_two_duplicates() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, true).await;
        let fake = Fake::default();
        let a1 = Uuid::new_v4();
        let into = account_vault(
            &fake,
            &aroot,
            vec![
                (a1, login("A1", "http://example.com/login", "alice", 100)),
                (Uuid::new_v4(), login("A2", "https://other.org", "BOB", 500)),
            ],
        )
        .await;
        let mut l = lc(&seed.shared);
        let mut r = rc(&fake);
        let plan = upgrade::plan(
            &mut l,
            &lroot,
            &mut r,
            &aroot,
            Some(&Target::Merge { into }),
        )
        .await
        .unwrap();
        assert_eq!(plan.duplicates.len(), 2);
        let d = plan
            .duplicates
            .iter()
            .find(|d| d.local_item == seed.dups[0])
            .unwrap();
        assert_eq!(
            (d.account_item, d.local_modified, d.account_modified),
            (a1, 200, 100)
        );
        assert_eq!(plan.account_vaults.len(), 1);
    });
}

#[test]
fn merge_keep_both_adds_every_local_item() {
    block_on(async {
        let (seed, fake, into, acc, lroot, aroot, saved) =
            merge_fixture(DuplicateRule::KeepBoth).await;
        // 3 account + 13 typed + 2 duplicates, all kept
        assert_eq!(fake.live(&into), 3 + TYPED + 2);
        let mut r = rc(&fake);
        r.list_vaults(&aroot).await.unwrap();
        r.pull(&into).await.unwrap();
        // account items untouched
        assert_eq!(
            r.cache()
                .get_item(&into, &acc[0])
                .unwrap()
                .unwrap()
                .item
                .title,
            "A1"
        );
        // local duplicates are separate new items
        for d in &seed.dups {
            assert!(r.cache().get_item(&into, d).unwrap().is_some());
        }
        // attachments live under the target path
        let (note, _) = seed.att_items;
        let mut l = lc(&seed.shared);
        l.list_vaults(&lroot).await.unwrap();
        l.pull(&seed.vault).await.unwrap();
        let a = l
            .cache()
            .get_item(&seed.vault, &note)
            .unwrap()
            .unwrap()
            .item
            .attachments[0]
            .id
            .clone();
        assert_eq!(dl(&mut r, &into, &note, &a).await, big());
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(
            rep.mismatches.is_empty() && j.verified,
            "{:?}",
            rep.mismatches
        );
        assert_eq!(rep.items_total, TYPED + 2);
    });
}

#[test]
fn merge_keep_newer_local_wins_or_account_wins() {
    block_on(async {
        let (seed, fake, into, acc, lroot, aroot, saved) =
            merge_fixture(DuplicateRule::KeepNewer).await;
        // L1 (200) is newer than A1 (100): it replaces A1. L2 (100) is older than A2 (500): skipped.
        // 3 account + 13 typed; no extra items for the duplicates.
        assert_eq!(fake.live(&into), 3 + TYPED);
        let mut r = rc(&fake);
        r.list_vaults(&aroot).await.unwrap();
        r.pull(&into).await.unwrap();
        let a1 = r.cache().get_item(&into, &acc[0]).unwrap().unwrap();
        assert_eq!(a1.item.title, "L1");
        assert!(a1.revision > 1, "written over the account revision");
        assert_eq!(
            r.cache()
                .get_item(&into, &acc[1])
                .unwrap()
                .unwrap()
                .item
                .title,
            "A2"
        );
        assert!(r.cache().get_item(&into, &seed.dups[0]).unwrap().is_none());
        assert!(r.cache().get_item(&into, &seed.dups[1]).unwrap().is_none());
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(
            rep.mismatches.is_empty() && j.verified,
            "{:?}",
            rep.mismatches
        );
        assert_eq!(
            rep.items_total,
            TYPED + 1,
            "the skipped local duplicate is not counted"
        );
    });
}

#[test]
fn merge_keep_newer_vault_holds_account_items_plus_local_minus_duplicates() {
    block_on(async {
        let (seed, fake, into, acc, lroot, aroot, saved) =
            merge_fixture(DuplicateRule::KeepNewer).await;
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        // 3 account items (1 replaced by L1, 1 kept, 1 untouched) + TYPED local items; 2 local attachments
        assert_eq!(
            (rep.vault_items, rep.expected_items),
            (3 + TYPED, 3 + TYPED)
        );
        assert_eq!((rep.vault_attachments, rep.expected_attachments), (2, 2));
        assert!(rep.mismatches.is_empty() && j.verified);
        // none of the account's items is lost
        let mut r = rc(&fake);
        r.list_vaults(&aroot).await.unwrap();
        r.pull(&into).await.unwrap();
        for a in &acc {
            assert!(r.cache().get_item(&into, a).unwrap().is_some());
        }
        // an item lost from the vault after the merge is caught by the count
        let mut k = rc(&fake);
        k.list_vaults(&aroot).await.unwrap();
        k.pull(&into).await.unwrap();
        k.delete_item(&into, &acc[2]).await.unwrap();
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert_eq!(
            (rep.vault_items, rep.expected_items),
            (TYPED + 2, TYPED + 3)
        );
        assert!(!rep.mismatches.is_empty() && !j.verified);
    });
}

#[test]
fn merge_id_collision_gets_a_new_id_and_new_attachment_ids() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let (note, _) = seed.att_items;
        let fake = Fake::default();
        // the account already has an unrelated item under the local "note" id
        let into = account_vault(
            &fake,
            &aroot,
            vec![(note, Item::new(ItemType::Note, "other", 1))],
        )
        .await;
        let saved = st();
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Merge { into },
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        let j: Journal = serde_json::from_str(&saved.borrow()).unwrap();
        let new_id: Uuid = j.ids[&format!("{}:{}", seed.vault, note)].parse().unwrap();
        assert_ne!(new_id, note);
        assert_eq!(fake.live(&into), 1 + TYPED);
        let mut r = rc(&fake);
        r.list_vaults(&aroot).await.unwrap();
        r.pull(&into).await.unwrap();
        assert_eq!(
            r.cache()
                .get_item(&into, &note)
                .unwrap()
                .unwrap()
                .item
                .title,
            "other"
        );
        let moved = r.cache().get_item(&into, &new_id).unwrap().unwrap().item;
        assert_eq!(moved.attachments.len(), 1);
        let mut l = lc(&seed.shared);
        l.list_vaults(&lroot).await.unwrap();
        l.pull(&seed.vault).await.unwrap();
        let old = l
            .cache()
            .get_item(&seed.vault, &note)
            .unwrap()
            .unwrap()
            .item
            .attachments[0]
            .clone();
        assert_ne!(moved.attachments[0].id, old.id, "new attachment id");
        assert_eq!(
            dl(&mut r, &into, &new_id, &moved.attachments[0].id).await,
            big()
        );
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(
            rep.mismatches.is_empty() && j.verified,
            "{:?}",
            rep.mismatches
        );
    });
}

#[test]
fn network_error_after_five_steps_resumes_from_the_journal() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        fake.0.borrow_mut().budget = Some(5);
        let e = go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(e, PassError::Transport(TransportError::Network(_))),
            "{e}"
        );
        let partial: Journal = serde_json::from_str(&saved.borrow()).unwrap();
        assert!(!partial.done.is_empty() && !partial.verified);
        let mid = fake.live(&seed.vault);
        assert!(mid < TYPED);
        // restart with fresh clients and the saved journal
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        assert_eq!(fake.live(&seed.vault), TYPED, "no duplicate items");
        assert_eq!(fake.att_count(), 2, "no duplicate attachments");
        assert_eq!(fake.0.borrow().creates, 1);
        assert_separate_complete(&seed, &fake, &lroot, &aroot).await;
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified);
    });
}

#[test]
fn interrupted_attachment_is_deleted_and_copied_again() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        // A crash left both attachments half-written (id known, one stray chunk, not complete).
        let mut l = lc(&seed.shared);
        l.list_vaults(&lroot).await.unwrap();
        l.pull(&seed.vault).await.unwrap();
        for id in [seed.att_items.0, seed.att_items.1] {
            let a = l
                .cache()
                .get_item(&seed.vault, &id)
                .unwrap()
                .unwrap()
                .item
                .attachments[0]
                .clone();
            let mut s = fake.0.borrow_mut();
            let e = s.atts.entry(a.id).or_default();
            e.slot = (seed.vault, id);
            e.chunks.insert(0, b"stale".to_vec());
        }
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        assert_eq!(fake.att_count(), 2);
        assert!(fake.0.borrow().atts.values().all(|a| a.complete));
        assert_separate_complete(&seed, &fake, &lroot, &aroot).await;
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified);
    });
}

#[test]
fn lost_put_response_counts_as_done() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        fake.0.borrow_mut().lose_put = true;
        let e = go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap_err();
        assert!(matches!(
            e,
            PassError::Transport(TransportError::Network(_))
        ));
        assert_eq!(fake.live(&seed.vault), 1, "the server applied the lost PUT");
        let j: Journal = serde_json::from_str(&saved.borrow()).unwrap();
        assert!(
            !j.done.iter().any(|s| s.starts_with("i:")),
            "the journal never saw it"
        );
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        assert_eq!(fake.live(&seed.vault), TYPED);
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified);
    });
}

#[test]
fn lost_put_in_merge_is_resumed_as_done() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let into = account_vault(&fake, &aroot, vec![]).await;
        let saved = st();
        let t = Target::Merge { into };
        fake.0.borrow_mut().lose_put = true;
        assert!(
            go(
                &seed,
                &fake,
                &lroot,
                &aroot,
                &t,
                DuplicateRule::KeepBoth,
                &saved
            )
            .await
            .is_err()
        );
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &t,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        assert_eq!(fake.live(&into), TYPED);
        assert_eq!(fake.att_count(), 2);
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(
            rep.mismatches.is_empty() && j.verified,
            "{:?}",
            rep.mismatches
        );
    });
}

#[test]
fn verify_mismatch_leaves_verified_false() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        let victim = seed.items[3].1;
        fake.corrupt(&seed.vault, &victim);
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert_eq!(rep.mismatches, vec![victim]);
        assert_eq!(rep.items_ok, TYPED - 1);
        assert!(!j.verified);
    });
}

#[test]
fn an_empty_only_account_vault_is_removed_after_a_passing_verify() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let empty = account_vault(&fake, &aroot, vec![]).await;
        let saved = st();
        go(
            &seed,
            &fake,
            &lroot,
            &aroot,
            &Target::Separate,
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        let j: Journal = serde_json::from_str(&saved.borrow()).unwrap();
        assert_eq!(j.placeholder, Some(empty));
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified);
        assert!(!fake.0.borrow().vaults.contains_key(&empty));
        assert!(fake.0.borrow().vaults.contains_key(&seed.vault));
    });
}

// ---- po-87: upgrade after Go offline with the account copy kept, resume edge cases --------------------

async fn separate_run(
    seed: &Seed,
    fake: &Fake,
    lroot: &ProductKey,
    aroot: &ProductKey,
    saved: &RefCell<String>,
) -> Result<(), PassError> {
    go(
        seed,
        fake,
        lroot,
        aroot,
        &Target::Separate,
        DuplicateRule::KeepBoth,
        saved,
    )
    .await
}

/// Edits the local item `id` (changes its notes) the way the user would offline.
async fn edit_local(seed: &Seed, lroot: &ProductKey, id: &Uuid) {
    let mut c = lc(&seed.shared);
    c.list_vaults(lroot).await.unwrap();
    c.pull(&seed.vault).await.unwrap();
    let mut it = c.cache().get_item(&seed.vault, id).unwrap().unwrap().item;
    it.notes = "edited offline".into();
    it.updated += 1;
    c.save_item(&seed.vault, id, it).await.unwrap();
}

#[test]
fn separate_over_a_kept_account_copy_puts_at_the_current_revision() {
    block_on(async {
        let lroot = root(1);
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        separate_run(&seed, &fake, &lroot, &lroot, &st())
            .await
            .unwrap();
        // Go offline kept the account copy; an item is edited offline; turning sync on again starts a new run
        edit_local(&seed, &lroot, &seed.att_items.0).await;
        let mut l = lc(&seed.shared);
        let mut r = rc(&fake);
        let plan = upgrade::plan(&mut l, &lroot, &mut r, &lroot, Some(&Target::Separate))
            .await
            .unwrap();
        assert_eq!(plan.already_in_account, vec![seed.vault]);
        let saved = st();
        separate_run(&seed, &fake, &lroot, &lroot, &saved)
            .await
            .unwrap();
        let (rep, j) = check(&seed, &fake, &lroot, &lroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified, "{rep:?}");
        assert_eq!(fake.live(&seed.vault), TYPED);
        assert_separate_complete(&seed, &fake, &lroot, &lroot).await;
    });
}

#[test]
fn merge_over_a_kept_account_copy_reseals_under_fresh_attachment_ids() {
    block_on(async {
        let lroot = root(1);
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        separate_run(&seed, &fake, &lroot, &lroot, &st())
            .await
            .unwrap();
        // the kept copy holds both attachment ids; merge the local vault into another account vault
        let into = account_vault(&fake, &lroot, vec![]).await;
        let saved = st();
        go(
            &seed,
            &fake,
            &lroot,
            &lroot,
            &Target::Merge { into },
            DuplicateRule::KeepBoth,
            &saved,
        )
        .await
        .unwrap();
        let (rep, j) = check(&seed, &fake, &lroot, &lroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified, "{rep:?}");
        assert_eq!(rep.attachments_ok, 2);
        let jr: Journal = serde_json::from_str(&saved.borrow()).unwrap();
        assert_eq!(jr.ids.keys().filter(|k| k.starts_with("att:")).count(), 2);
        assert_eq!(
            fake.att_count(),
            4,
            "the kept copy's attachments are untouched"
        );
        // the merged note opens with its new attachment id, the kept copy with the old one
        let mut l = lc(&seed.shared);
        l.list_vaults(&lroot).await.unwrap();
        l.pull(&seed.vault).await.unwrap();
        let old = l
            .cache()
            .get_item(&seed.vault, &seed.att_items.0)
            .unwrap()
            .unwrap()
            .item
            .attachments[0]
            .id
            .clone();
        let new = jr.ids[&format!("att:{old}")].clone();
        let mut r = rc(&fake);
        r.list_vaults(&lroot).await.unwrap();
        assert_eq!(dl(&mut r, &into, &seed.att_items.0, &new).await, big());
        assert_eq!(
            dl(&mut r, &seed.vault, &seed.att_items.0, &old).await,
            big()
        );
    });
}

#[test]
fn an_item_edited_between_a_failed_run_and_its_resume_is_copied_again() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        fake.0.borrow_mut().budget = Some(5);
        separate_run(&seed, &fake, &lroot, &aroot, &saved)
            .await
            .unwrap_err();
        let partial: Journal = serde_json::from_str(&saved.borrow()).unwrap();
        let done_item = partial
            .done
            .iter()
            .find_map(|s| s.strip_prefix(&format!("i:{}:", seed.vault)))
            .expect("an item was copied")
            .parse::<Uuid>()
            .unwrap();
        edit_local(&seed, &lroot, &done_item).await;
        separate_run(&seed, &fake, &lroot, &aroot, &saved)
            .await
            .unwrap();
        let (rep, j) = check(&seed, &fake, &lroot, &aroot, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified, "{rep:?}");
    });
}

#[test]
fn a_journal_from_another_account_starts_over() {
    block_on(async {
        let (lroot, a1, a2) = (root(1), root(2), root(3));
        let seed = seed_local(&lroot, false).await;
        let (first, second) = (Fake::default(), Fake::default());
        let saved = st();
        first.0.borrow_mut().budget = Some(5);
        separate_run(&seed, &first, &lroot, &a1, &saved)
            .await
            .unwrap_err();
        // resume signed into another account: nothing of the old run is in it
        separate_run(&seed, &second, &lroot, &a2, &saved)
            .await
            .unwrap();
        assert_eq!(second.live(&seed.vault), TYPED);
        let (rep, j) = check(&seed, &second, &lroot, &a2, &saved).await;
        assert!(rep.mismatches.is_empty() && j.verified, "{rep:?}");
    });
}

#[test]
fn abort_deletes_an_unverified_journal_only() {
    block_on(async {
        use beebeeb_pass::store::LocalBackend;
        let b = MemoryBackend::default();
        assert!(!upgrade::abort(&b).await.unwrap(), "nothing to abort");
        let mut j = Journal::default();
        b.write(upgrade::JOURNAL_FILE, &serde_json::to_vec(&j).unwrap())
            .await
            .unwrap();
        assert!(upgrade::abort(&b).await.unwrap());
        assert!(b.read(upgrade::JOURNAL_FILE).await.unwrap().is_none());
        j.verified = true;
        b.write(upgrade::JOURNAL_FILE, &serde_json::to_vec(&j).unwrap())
            .await
            .unwrap();
        assert!(upgrade::abort(&b).await.is_err());
        assert!(b.read(upgrade::JOURNAL_FILE).await.unwrap().is_some());
    });
}

#[test]
fn verify_fails_when_the_account_vault_key_does_not_open_with_the_account_root() {
    block_on(async {
        let (lroot, aroot) = (root(1), root(2));
        let seed = seed_local(&lroot, false).await;
        let fake = Fake::default();
        let saved = st();
        separate_run(&seed, &fake, &lroot, &aroot, &saved)
            .await
            .unwrap();
        // the vault key left wrapped under the local root
        let lrow = seed.shared.0.list_vaults().await.unwrap().vaults[0].clone();
        fake.0
            .borrow_mut()
            .vaults
            .get_mut(&seed.vault)
            .unwrap()
            .wrapped_key = lrow.wrapped_key;
        let mut j: Journal = serde_json::from_str(&saved.borrow()).unwrap();
        let mut l = lc(&seed.shared);
        l.list_vaults(&lroot).await.unwrap();
        let mut r = rc(&fake);
        let rep = upgrade::verify(&mut l, &mut r, &aroot, &mut j)
            .await
            .unwrap();
        assert!(rep.mismatches.contains(&seed.vault) && !j.verified);
    });
}
