//! Turn on sync never costs the account anything: no newer item is replaced by an older copy from the device, nothing
//! deleted in the account comes back, nothing goes into a vault someone else owns, and a merge that was stopped and
//! started again does not copy an item twice. Both sides are a `LocalTransport<MemoryBackend>`; the account side
//! can answer another role and lose its connection after a number of writes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use beebeeb_pass::api::*;
use beebeeb_pass::attach;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, VaultMeta};
use beebeeb_pass::store::{LocalBackend, LocalTransport, MemoryBackend};
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::upgrade::{self, DuplicateRule, JOURNAL_FILE, Journal, Target, VerifyReport};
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

struct Inner {
    store: LocalTransport<MemoryBackend>,
    roles: RefCell<HashMap<Uuid, Role>>,
    /// Writes still allowed before one network error.
    budget: Cell<Option<usize>>,
}

/// One store, shared by several clients the way devices share a server.
#[derive(Clone)]
struct Side(Rc<Inner>);

impl Side {
    async fn new() -> Self {
        Side(Rc::new(Inner {
            store: LocalTransport::open(MemoryBackend::default())
                .await
                .unwrap(),
            roles: RefCell::default(),
            budget: Cell::new(None),
        }))
    }
    fn spend(&self) -> Result<(), TransportError> {
        match self.0.budget.get() {
            Some(0) => {
                self.0.budget.set(None);
                Err(TransportError::Network("injected".into()))
            }
            Some(n) => {
                self.0.budget.set(Some(n - 1));
                Ok(())
            }
            None => Ok(()),
        }
    }
}

impl PassTransport for Side {
    async fn list_vaults(&self) -> Result<VaultList, TransportError> {
        let mut l = self.0.store.list_vaults().await?;
        for v in &mut l.vaults {
            if let Some(r) = self.0.roles.borrow().get(&v.id) {
                v.role = *r;
            }
        }
        Ok(l)
    }
    async fn create_vault(&self, b: &CreateVault) -> Result<u64, TransportError> {
        self.spend()?;
        self.0.store.create_vault(b).await
    }
    async fn update_vault(&self, v: &Uuid, b: &UpdateVault) -> Result<u64, TransportError> {
        self.0.store.update_vault(v, b).await
    }
    async fn list_items(&self, v: &Uuid, s: u64) -> Result<ItemsResponse, TransportError> {
        self.0.store.list_items(v, s).await
    }
    async fn put_item(&self, v: &Uuid, i: &Uuid, b: &PutItem) -> Result<u64, TransportError> {
        self.spend()?;
        self.0.store.put_item(v, i, b).await
    }
    async fn delete_item(&self, v: &Uuid, i: &Uuid, b: u64) -> Result<u64, TransportError> {
        self.0.store.delete_item(v, i, b).await
    }
    async fn item_history(&self, v: &Uuid, i: &Uuid) -> Result<HistoryResponse, TransportError> {
        self.0.store.item_history(v, i).await
    }
    async fn delete_vault(&self, v: &Uuid, b: u64) -> Result<(), TransportError> {
        self.0.store.delete_vault(v, b).await
    }
    async fn attachment_create(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        s: u64,
        c: u32,
    ) -> Result<(), TransportError> {
        self.spend()?;
        self.0.store.attachment_create(v, i, a, s, c).await
    }
    async fn attachment_put_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        n: u32,
        f: &[u8],
    ) -> Result<(), TransportError> {
        self.spend()?;
        self.0.store.attachment_put_chunk(v, i, a, n, f).await
    }
    async fn attachment_complete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        self.0.store.attachment_complete(v, i, a).await
    }
    async fn attachment_get_chunk(
        &self,
        v: &Uuid,
        i: &Uuid,
        a: &str,
        n: u32,
    ) -> Result<Vec<u8>, TransportError> {
        self.0.store.attachment_get_chunk(v, i, a, n).await
    }
    async fn attachment_delete(&self, v: &Uuid, i: &Uuid, a: &str) -> Result<(), TransportError> {
        self.0.store.attachment_delete(v, i, a).await
    }
}

type Client = SyncClient<Side, MemoryCache>;

fn root(seed: u8) -> ProductKey {
    derive_product_key(&MasterKey::from_bytes([seed; 32]), Product::Pass).unwrap()
}

fn login(title: &str, url: &str, password: &str, updated: i64) -> Item {
    let mut it = Item::new(ItemType::Login, title, 1);
    it.urls.push(url.into());
    it.fields
        .push(Field::new("Username", FieldKind::Text, "me"));
    it.fields
        .push(Field::new("Password", FieldKind::Hidden, password));
    it.updated = updated;
    it
}

fn note(title: &str, updated: i64) -> Item {
    let mut it = Item::new(ItemType::Note, title, 1);
    it.updated = updated;
    it
}

/// An offline vault and an account, each with its root key; the journal lives in `disk` as on a device.
struct World {
    phone: Side,
    account: Side,
    phone_root: ProductKey,
    account_root: ProductKey,
    vault: Uuid,
    disk: MemoryBackend,
}

impl World {
    /// A fresh offline vault "Personal"; the account is empty.
    async fn new() -> World {
        let w = World {
            phone: Side::new().await,
            account: Side::new().await,
            phone_root: root(1),
            account_root: root(2),
            vault: Uuid::nil(),
            disk: MemoryBackend::default(),
        };
        let vault = w.new_vault(&w.phone, "Personal").await;
        World { vault, ..w }
    }

    async fn client(&self, side: &Side) -> Client {
        let mut c = SyncClient::new(
            side.clone(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
        let ids = c.list_vaults(self.root_of(side)).await.unwrap();
        for v in ids {
            c.pull(&v.id).await.unwrap();
        }
        c
    }

    fn root_of(&self, side: &Side) -> &ProductKey {
        if Rc::ptr_eq(&side.0, &self.phone.0) {
            &self.phone_root
        } else {
            &self.account_root
        }
    }

    async fn new_vault(&self, side: &Side, name: &str) -> Uuid {
        let mut c = SyncClient::new(
            side.clone(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
        let meta = VaultMeta {
            name: name.into(),
            icon: String::new(),
            color: String::new(),
        };
        c.create_new_vault(self.root_of(side), &meta)
            .await
            .unwrap()
            .0
    }

    async fn save(&self, side: &Side, vault: &Uuid, id: &Uuid, it: Item) {
        let mut c = self.client(side).await;
        c.save_item(vault, id, it).await.unwrap();
    }

    async fn delete(&self, side: &Side, vault: &Uuid, id: &Uuid) {
        let mut c = self.client(side).await;
        c.delete_item(vault, id).await.unwrap();
    }

    async fn attach(&self, side: &Side, vault: &Uuid, id: &Uuid, bytes: &[u8]) {
        let mut c = self.client(side).await;
        attach::upload(
            &mut c,
            vault,
            id,
            "f.bin",
            "text/plain",
            bytes,
            &mut |_, _| {},
        )
        .await
        .unwrap();
    }

    async fn items(&self, side: &Side, vault: &Uuid) -> HashMap<Uuid, Item> {
        self.client(side)
            .await
            .cache()
            .list_items(vault)
            .unwrap()
            .into_iter()
            .map(|(id, c)| (id, c.item))
            .collect()
    }

    /// What Go offline leaves: the offline vault is also in the account, with every item.
    async fn keep_account_copy(&self) {
        self.turn_on(&Target::Separate, DuplicateRule::KeepBoth)
            .await
            .unwrap();
        self.disk.remove(JOURNAL_FILE).await.unwrap();
    }

    async fn journal(&self) -> Journal {
        match self.disk.read(JOURNAL_FILE).await.unwrap() {
            Some(b) => serde_json::from_slice(&b).unwrap(),
            None => Journal::default(),
        }
    }

    /// Turn on sync: the copy and its check, with fresh clients and the journal on disk.
    async fn turn_on(
        &self,
        target: &Target,
        rule: DuplicateRule,
    ) -> Result<VerifyReport, PassError> {
        let mut j = self.journal().await;
        let mut l = self.client(&self.phone).await;
        let mut r = SyncClient::new(
            self.account.clone(),
            MemoryCache::new(),
            MergePolicy::LastWriterWins,
        );
        let mut save = |j: &Journal| {
            block_on(
                self.disk
                    .write(JOURNAL_FILE, &serde_json::to_vec(j).unwrap()),
            )
        };
        upgrade::run(
            &mut l,
            &self.phone_root,
            &mut r,
            &self.account_root,
            target,
            rule,
            &mut j,
            &mut save,
            &mut |_| {},
        )
        .await?;
        let rep =
            upgrade::verify(&mut l, &self.phone_root, &mut r, &self.account_root, &mut j).await?;
        self.disk
            .write(JOURNAL_FILE, &serde_json::to_vec(&j).unwrap())
            .await?;
        assert_eq!(j.verified, rep.mismatches.is_empty(), "{rep:?}");
        Ok(rep)
    }

    async fn turn_on_ok(&self, target: &Target, rule: DuplicateRule) -> VerifyReport {
        let rep = self.turn_on(target, rule).await.unwrap();
        assert!(rep.mismatches.is_empty(), "{rep:?}");
        rep
    }
}

fn password(it: &Item) -> &str {
    &it.fields
        .iter()
        .find(|f| f.name == "Password")
        .unwrap()
        .value
}

/// Go offline, then on another client: change one login, delete one for good, trash one. On the phone: edit one.
struct Kept {
    w: World,
    changed: Uuid,
    deleted: Uuid,
    trashed: Uuid,
    edited: Uuid,
}

async fn kept() -> Kept {
    let w = World::new().await;
    let ids: Vec<Uuid> = (0..4).map(|_| Uuid::new_v4()).collect();
    for (n, id) in ids.iter().enumerate() {
        let it = login(
            &format!("L{n}"),
            &format!("https://site{n}.example/"),
            "old",
            100,
        );
        w.save(&w.phone, &w.vault, id, it).await;
    }
    w.keep_account_copy().await;
    let (changed, deleted, trashed, edited) = (ids[0], ids[1], ids[2], ids[3]);
    w.save(
        &w.account,
        &w.vault,
        &changed,
        login("L0", "https://site0.example/", "new on the web", 200),
    )
    .await;
    w.delete(&w.account, &w.vault, &deleted).await;
    let mut t = w.items(&w.account, &w.vault).await[&trashed].clone();
    t.trashed = Some(150);
    w.save(&w.account, &w.vault, &trashed, t).await;
    w.save(
        &w.phone,
        &w.vault,
        &edited,
        login("L3", "https://site3.example/", "new on the phone", 300),
    )
    .await;
    Kept {
        w,
        changed,
        deleted,
        trashed,
        edited,
    }
}

// ---- finding 1: what the account has stays, and nothing on the phone is lost -----------------------------------

async fn assert_kept(k: &Kept, what: &str) {
    let acc = k.w.items(&k.w.account, &k.w.vault).await;
    assert_eq!(
        password(&acc[&k.changed]),
        "new on the web",
        "{what}: a newer account item was replaced"
    );
    assert_eq!(
        acc[&k.deleted].title, "L1",
        "{what}: still on the phone, so it is put in"
    );
    assert_eq!(
        acc[&k.trashed].trashed,
        Some(150),
        "{what}: a trashed item came back"
    );
    let copies = acc.values().filter(|i| i.title == "L2").count();
    assert_eq!(copies, 2, "{what}: the phone's is an item of its own");
    assert_eq!(password(&acc[&k.edited]), "new on the phone", "{what}");
    assert_eq!(acc.len(), 5, "{what}: no other item is there twice");
}

#[test]
fn keep_separate_keeps_both_sides() {
    block_on(async {
        let k = kept().await;
        k.w.turn_on_ok(&Target::Separate, DuplicateRule::KeepBoth)
            .await;
        assert_kept(&k, "separate").await;
    });
}

#[test]
fn merge_into_the_kept_account_vault_keeps_both_sides() {
    for rule in [DuplicateRule::KeepBoth, DuplicateRule::KeepNewer] {
        block_on(async {
            let k = kept().await;
            k.w.turn_on_ok(&Target::Merge { into: k.w.vault }, rule)
                .await;
            assert_kept(&k, "merge into the kept vault").await;
        });
    }
}

#[test]
fn merge_into_another_vault_puts_in_everything_and_leaves_the_kept_vault_alone() {
    block_on(async {
        let k = kept().await;
        let into = k.w.new_vault(&k.w.account, "Work").await;
        k.w.turn_on_ok(&Target::Merge { into }, DuplicateRule::KeepBoth)
            .await;
        let work = k.w.items(&k.w.account, &into).await;
        assert_eq!(work.len(), 4);
        // the kept vault itself is not written
        let acc = k.w.items(&k.w.account, &k.w.vault).await;
        assert_eq!(password(&acc[&k.changed]), "new on the web");
        assert_eq!(password(&acc[&k.edited]), "old");
    });
}

#[test]
fn an_item_trashed_in_the_account_stays_trashed_after_a_later_phone_edit() {
    block_on(async {
        let k = kept().await;
        let it = login("L2", "https://site2.example/", "phone", 900);
        k.w.save(&k.w.phone, &k.w.vault, &k.trashed, it).await;
        k.w.turn_on_ok(&Target::Separate, DuplicateRule::KeepBoth)
            .await;
        assert_kept(&k, "separate").await;
    });
}

/// A copy stopped partway; before Try again, another client changes one copied item and deletes another.
#[test]
fn a_resumed_copy_keeps_what_changed_on_either_side_meanwhile() {
    for merge in [false, true] {
        block_on(async {
            let w = World::new().await;
            for n in 0..4 {
                let id = Uuid::new_v4();
                w.save(&w.phone, &w.vault, &id, note(&format!("N{n}"), 100))
                    .await;
            }
            let into = w.new_vault(&w.account, "Work").await;
            let (target, at) = if merge {
                (Target::Merge { into }, into)
            } else {
                (Target::Separate, w.vault)
            };
            w.account.0.budget.set(Some(if merge { 3 } else { 4 }));
            w.turn_on(&target, DuplicateRule::KeepBoth)
                .await
                .unwrap_err();
            let part = w.items(&w.account, &at).await;
            assert_eq!(part.len(), 3);
            let mut ids = part.keys().copied();
            let (changed, deleted) = (ids.next().unwrap(), ids.next().unwrap());
            let mut it = part[&changed].clone();
            it.notes = "changed on the web".into();
            it.updated = 200;
            w.save(&w.account, &at, &changed, it).await;
            w.delete(&w.account, &at, &deleted).await;
            // and one the phone edits after it was copied, deleted in the account too: it is put in again
            let mut mine = part[&deleted].clone();
            mine.updated = 300;
            w.save(&w.phone, &w.vault, &deleted, mine).await;

            w.turn_on_ok(&target, DuplicateRule::KeepBoth).await;
            let acc = w.items(&w.account, &at).await;
            assert_eq!(acc[&changed].notes, "changed on the web");
            assert!(acc.contains_key(&deleted));
            assert_eq!(acc.len(), 4, "merge {merge}");
        });
    }
}

/// The account item won, but its file never finished uploading: the phone still holds the only copy.
#[test]
fn a_newer_account_item_still_gets_a_file_that_never_finished_uploading() {
    for merge in [false, true] {
        block_on(async {
            let w = World::new().await;
            let id = Uuid::new_v4();
            w.save(&w.phone, &w.vault, &id, note("with a file", 100))
                .await;
            w.attach(&w.phone, &w.vault, &id, b"the only copy").await;
            let into = w.new_vault(&w.account, "Work").await;
            let (target, at) = if merge {
                (Target::Merge { into }, into)
            } else {
                (Target::Separate, w.vault)
            };
            // vault (separate) and item are written, then the connection drops at the file
            w.account.0.budget.set(Some(if merge { 1 } else { 2 }));
            w.turn_on(&target, DuplicateRule::KeepBoth)
                .await
                .unwrap_err();
            let mut it = w.items(&w.account, &at).await[&id].clone();
            it.notes = "changed on the web".into();
            it.updated += 1_000_000_000_000_000;
            w.save(&w.account, &at, &id, it).await;
            w.turn_on_ok(&target, DuplicateRule::KeepBoth).await;
            let mut c = w.client(&w.account).await;
            let it = c.cache().get_item(&at, &id).unwrap().unwrap().item;
            assert_eq!(it.notes, "changed on the web");
            let got = attach::download(&mut c, &at, &id, &it.attachments[0].id)
                .await
                .unwrap();
            assert_eq!(got, b"the only copy");
        });
    }
}

// ---- finding 2: only vaults the account owns -------------------------------------------------------------------

#[test]
fn merge_into_a_vault_someone_else_owns_is_refused_and_writes_nothing() {
    block_on(async {
        for role in [Role::Manager, Role::Editor, Role::Viewer] {
            let w = World::new().await;
            w.save(&w.phone, &w.vault, &Uuid::new_v4(), note("private", 100))
                .await;
            let into = w.new_vault(&w.account, "Personal").await;
            w.account.0.roles.borrow_mut().insert(into, role);
            let e = w
                .turn_on(&Target::Merge { into }, DuplicateRule::KeepBoth)
                .await
                .unwrap_err();
            assert!(e.to_string().contains("not_your_vault"), "{e}");
            assert!(w.items(&w.account, &into).await.is_empty());
        }
    });
}

/// The kept account copy was handed to someone else after Go offline.
#[test]
fn keep_separate_into_a_vault_someone_else_owns_now_is_refused_and_writes_nothing() {
    block_on(async {
        let w = World::new().await;
        w.keep_account_copy().await;
        w.account.0.roles.borrow_mut().insert(w.vault, Role::Editor);
        w.save(&w.phone, &w.vault, &Uuid::new_v4(), note("private", 100))
            .await;
        let e = w
            .turn_on(&Target::Separate, DuplicateRule::KeepBoth)
            .await
            .unwrap_err();
        assert!(e.to_string().contains("not_your_vault"), "{e}");
        assert!(w.items(&w.account, &w.vault).await.is_empty());
    });
}

// ---- finding 3: "Not now", then the same merge again -------------------------------------------------------------

#[test]
fn not_now_after_a_failed_merge_then_merging_again_copies_nothing_twice() {
    for rule in [DuplicateRule::KeepBoth, DuplicateRule::KeepNewer] {
        block_on(async {
            let w = World::new().await;
            let with_file = Uuid::new_v4();
            for (id, it) in [
                (with_file, note("a file", 100)),
                (Uuid::new_v4(), note("note", 100)),
                (
                    Uuid::new_v4(),
                    login("login", "https://a.example/", "pw", 100),
                ),
                (Uuid::new_v4(), Item::new(ItemType::Card, "card", 100)),
            ] {
                w.save(&w.phone, &w.vault, &id, it).await;
            }
            w.attach(&w.phone, &w.vault, &with_file, b"file").await;
            let into = w.new_vault(&w.account, "Work").await;
            w.save(
                &w.account,
                &into,
                &Uuid::new_v4(),
                login("theirs", "https://a.example/", "x", 50),
            )
            .await;
            let target = Target::Merge { into };
            // The connection drops one write later each time; "Not now" after every try.
            for budget in 1..7 {
                w.account.0.budget.set(Some(budget));
                if w.turn_on(&target, rule).await.is_ok() {
                    break;
                }
                upgrade::abort(&w.disk).await.unwrap();
            }
            w.account.0.budget.set(None);
            w.turn_on_ok(&target, rule).await;
            let acc = w.items(&w.account, &into).await;
            let mut titles: Vec<&str> = acc.values().map(|i| i.title.as_str()).collect();
            titles.sort_unstable();
            // "theirs" is older, but has another password: it stays with either rule.
            assert_eq!(titles, ["a file", "card", "login", "note", "theirs"]);
        });
    }
}

/// Half copies removed by hand after "Not now": the phone holds the only copy, so a new merge copies them again.
#[test]
fn half_copies_removed_by_hand_after_not_now_are_copied_again() {
    block_on(async {
        let w = World::new().await;
        for n in 0..3 {
            w.save(
                &w.phone,
                &w.vault,
                &Uuid::new_v4(),
                note(&format!("N{n}"), 100),
            )
            .await;
        }
        let into = w.new_vault(&w.account, "Work").await;
        let target = Target::Merge { into };
        w.account.0.budget.set(Some(2));
        w.turn_on(&target, DuplicateRule::KeepBoth)
            .await
            .unwrap_err();
        assert!(upgrade::abort(&w.disk).await.unwrap());
        assert!(w.journal().await.is_idle(), "nothing to resume");
        assert!(!upgrade::abort(&w.disk).await.unwrap(), "nothing to stop");
        for id in w.items(&w.account, &into).await.keys() {
            w.delete(&w.account, &into, id).await;
        }
        w.turn_on_ok(&target, DuplicateRule::KeepBoth).await;
        assert_eq!(w.items(&w.account, &into).await.len(), 3);
    });
}

/// The screen says "its own vault, 'Personal (iPhone)'": that is the name the account gets when it has a "Personal".
#[test]
fn a_separate_copy_gets_its_own_name_next_to_a_vault_with_the_same_name() {
    block_on(async {
        let w = World::new().await;
        let theirs = w.new_vault(&w.account, "Personal").await;
        w.save(&w.account, &theirs, &Uuid::new_v4(), note("theirs", 1))
            .await;
        let mut l = w.client(&w.phone).await;
        let mut r = w.client(&w.account).await;
        let plan = upgrade::plan(&mut l, &w.phone_root, &mut r, &w.account_root, None)
            .await
            .unwrap();
        let names = upgrade::separate_names(&plan, &w.account_root, "iPhone");
        assert_eq!(names, ["Personal (iPhone)"]);
        assert!(plan.already_in_account.is_empty());
        let j = Journal {
            device: Some("iPhone".into()),
            ..Default::default()
        };
        w.disk
            .write(JOURNAL_FILE, &serde_json::to_vec(&j).unwrap())
            .await
            .unwrap();
        w.turn_on_ok(&Target::Separate, DuplicateRule::KeepBoth)
            .await;
        let mut r = w.client(&w.account).await;
        let names: HashMap<Uuid, String> = r
            .list_vaults(&w.account_root)
            .await
            .unwrap()
            .into_iter()
            .map(|v| (v.id, v.name))
            .collect();
        assert_eq!(names[&w.vault], "Personal (iPhone)");
        assert_eq!(names[&theirs], "Personal");
        // Turned off and on again: the vault keeps the name it has in the account.
        let plan = upgrade::plan(&mut l, &w.phone_root, &mut r, &w.account_root, None)
            .await
            .unwrap();
        let names = upgrade::separate_names(&plan, &w.account_root, "iPhone");
        assert_eq!(names, ["Personal (iPhone)"]);
        assert_eq!(plan.already_in_account, [w.vault]);
    });
}

/// Finalize wipes the phone's copy once the journal says verified: a run that writes again and stops takes that back.
#[test]
fn a_run_that_stops_after_a_checked_one_is_not_checked_any_more() {
    block_on(async {
        let w = World::new().await;
        w.save(&w.phone, &w.vault, &Uuid::new_v4(), note("one", 100))
            .await;
        w.turn_on_ok(&Target::Separate, DuplicateRule::KeepBoth)
            .await;
        assert!(w.journal().await.verified);
        w.save(&w.phone, &w.vault, &Uuid::new_v4(), note("two", 100))
            .await;
        w.account.0.budget.set(Some(0));
        w.turn_on(&Target::Separate, DuplicateRule::KeepBoth)
            .await
            .unwrap_err();
        assert!(!w.journal().await.verified);
    });
}
