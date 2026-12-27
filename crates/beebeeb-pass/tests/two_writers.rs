//! 144: two processes hold one offline vault open (the iOS app and its AutoFill extension). Whatever one writes,
//! the other sees, and no writer drops another's change. Two stores over one folder stand for the two processes;
//! the last tests use real ones.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use beebeeb_core::recovery::generate_recovery_phrase;
use beebeeb_pass::api::*;
use beebeeb_pass::attach;
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::entry_seal::EntryKeySlot;
use beebeeb_pass::envelope::VaultKey;
use beebeeb_pass::error::TransportError;
use beebeeb_pass::history;
use beebeeb_pass::local::{LocalRoot, ROOT_FILE};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, KeyEntryUpdate, VaultMeta};
use beebeeb_pass::store::*;
use beebeeb_pass::sync::SyncClient;
use beebeeb_pass::upgrade::ensure_key_entry;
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

/// Files in a folder, replaced through a temp file, as both hosts write them.
#[derive(Clone)]
struct Dir(PathBuf);

fn cache_err(e: std::io::Error) -> PassError {
    PassError::Cache(e.to_string())
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = format!("{rel}{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            walk(&e.path(), &format!("{name}/"), out);
        } else {
            out.push(name);
        }
    }
}

impl LocalBackend for Dir {
    async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, PassError> {
        match std::fs::read(self.0.join(name)) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(cache_err(e)),
        }
    }
    async fn write(&self, name: &str, bytes: &[u8]) -> Result<(), PassError> {
        let to = self.0.join(name);
        std::fs::create_dir_all(to.parent().unwrap()).map_err(cache_err)?;
        let tmp = self.0.with_file_name(Uuid::new_v4().to_string());
        std::fs::write(&tmp, bytes).map_err(cache_err)?;
        std::fs::rename(&tmp, to).map_err(cache_err)
    }
    async fn remove(&self, name: &str) -> Result<(), PassError> {
        match std::fs::remove_file(self.0.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(cache_err(e)),
            _ => Ok(()),
        }
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, PassError> {
        let mut out = Vec::new();
        walk(&self.0, "", &mut out);
        out.retain(|n| n.starts_with(prefix));
        Ok(out)
    }
    // new-api-begin
    async fn lock(&self) -> Result<StoreLock, PassError> {
        lock_folder(&self.0)
    }
    async fn stamp(&self, name: &str) -> Option<String> {
        file_stamp(&self.0.join(name))
    }
    // new-api-end
}

type Client = SyncClient<LocalTransport<Dir>, MemoryCache>;

const KEY: [u8; 32] = [7; 32];

struct Rig {
    /// Holds the vault folder and its lock file; removed at the end.
    top: PathBuf,
    dir: Dir,
    vault: Uuid,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.top);
    }
}

fn meta(name: &str) -> VaultMeta {
    VaultMeta {
        name: name.into(),
        icon: String::new(),
        color: String::new(),
    }
}

fn open(dir: &Dir, vaults: &[Uuid]) -> Client {
    let t = block_on(LocalTransport::open(dir.clone())).unwrap();
    let mut c = SyncClient::new(t, MemoryCache::new(), MergePolicy::LastWriterWins);
    for v in vaults {
        c.add_vault_key(*v, VaultKey::from_bytes(KEY));
    }
    c
}

/// A folder with one vault, and the app and the extension both holding it open.
fn rig() -> (Rig, Client, Client) {
    let top = std::env::temp_dir().join(format!("pass-two-writers-{}", Uuid::new_v4()));
    let dir = Dir(top.join("local"));
    std::fs::create_dir_all(&dir.0).unwrap();
    let vault = Uuid::new_v4();
    let mut first = open(&dir, &[]);
    block_on(first.create_vault(vault, VaultKey::from_bytes(KEY), b"w", &meta("Personal")))
        .unwrap();
    let r = Rig { top, dir, vault };
    let (app, ext) = (open(&r.dir, &[vault]), open(&r.dir, &[vault]));
    (r, app, ext)
}

fn login(title: &str, at: i64) -> Item {
    Item::new(ItemType::Login, title, at)
}

fn add(c: &mut Client, v: &Uuid, title: &str) -> Uuid {
    let id = Uuid::new_v4();
    block_on(c.save_item(v, &id, login(title, 1))).unwrap();
    id
}

/// The live titles a store shows, sorted.
fn titles(c: &Client, v: &Uuid) -> Vec<String> {
    let mut t: Vec<String> = block_on(c.fetch_since(v, 0))
        .unwrap()
        .1
        .into_iter()
        .filter_map(|r| Some(r.item?.title))
        .collect();
    t.sort();
    t
}

/// What a fresh process finds on disk.
fn on_disk(r: &Rig) -> Vec<String> {
    titles(&open(&r.dir, &[r.vault]), &r.vault)
}

/// Every version of the item a fresh process finds: the live one and its history, by title.
fn versions(r: &Rig, id: &Uuid) -> Vec<String> {
    let mut c = open(&r.dir, &[r.vault]);
    let mut out: Vec<String> = block_on(history::item_history(&mut c, &r.vault, id))
        .unwrap()
        .into_iter()
        .map(|h| h.item.title)
        .collect();
    block_on(c.pull(&r.vault)).unwrap();
    out.extend(
        c.cache()
            .get_item(&r.vault, id)
            .unwrap()
            .map(|i| i.item.title),
    );
    out.sort();
    out.dedup();
    out
}

fn conflict<T>(r: Result<T, PassError>) -> bool {
    matches!(
        r,
        Err(PassError::Transport(TransportError::Conflict { .. }))
    )
}

#[test]
fn two_open_stores_keep_both_adds() {
    let (r, mut app, mut ext) = rig();
    add(&mut ext, &r.vault, "autofill");
    add(&mut app, &r.vault, "app");
    assert_eq!(on_disk(&r), ["app", "autofill"]);
    add(&mut ext, &r.vault, "autofill 2");
    assert_eq!(on_disk(&r), ["app", "autofill", "autofill 2"]);
}

#[test]
fn an_open_store_shows_what_the_other_saved() {
    let (r, mut app, mut ext) = rig();
    add(&mut app, &r.vault, "app");
    let (seen, _) = block_on(app.fetch_since(&r.vault, 0)).unwrap();
    add(&mut ext, &r.vault, "autofill");
    assert_eq!(titles(&app, &r.vault), ["app", "autofill"]);
    // The incremental list the app's index uses finds it as well.
    let (_, rows) = block_on(app.fetch_since(&r.vault, seen)).unwrap();
    assert_eq!(rows.len(), 1);
}

#[test]
fn an_edit_on_both_sides_keeps_every_version() {
    for ext_at in [100, 200, 300] {
        let (r, mut app, mut ext) = rig();
        let id = add(&mut app, &r.vault, "base");
        block_on(ext.pull(&r.vault)).unwrap();
        block_on(ext.save_item(&r.vault, &id, login("from autofill", ext_at))).unwrap();
        // The app saves last; its edit is older, as old, or newer.
        block_on(app.save_item(&r.vault, &id, login("from app", 200))).unwrap();
        assert_eq!(
            versions(&r, &id),
            ["base", "from app", "from autofill"],
            "autofill edit at {ext_at}"
        );
        assert_eq!(on_disk(&r).len(), 1);
    }
}

#[test]
fn edits_of_different_fields_merge() {
    let (r, mut app, mut ext) = rig();
    let id = Uuid::new_v4();
    let mut it = login("Mail", 1);
    it.fields = vec![
        Field::new("Username", FieldKind::Text, "me"),
        Field::new("Password", FieldKind::Hidden, "old"),
    ];
    block_on(app.save_item(&r.vault, &id, it.clone())).unwrap();
    block_on(ext.pull(&r.vault)).unwrap();
    let mut theirs = it.clone();
    (theirs.fields[1].value, theirs.updated) = ("new".into(), 2);
    block_on(ext.save_item(&r.vault, &id, theirs)).unwrap();
    let mut mine = it.clone();
    (mine.fields[0].value, mine.updated) = ("alice".into(), 3);
    let saved = block_on(app.save_item(&r.vault, &id, mine)).unwrap();
    assert_eq!(saved.item.fields[0].value, "alice");
    assert_eq!(saved.item.fields[1].value, "new");
}

#[test]
fn a_delete_never_drops_an_edit_it_has_not_seen_and_an_edit_beats_a_delete() {
    let (r, mut app, mut ext) = rig();
    let id = add(&mut app, &r.vault, "base");
    block_on(ext.pull(&r.vault)).unwrap();
    let seen = ext.cache().get_item(&r.vault, &id).unwrap().unwrap();
    block_on(app.save_item(&r.vault, &id, login("edited", 5))).unwrap();
    assert!(conflict(block_on(ext.delete_at(
        &r.vault,
        &id,
        seen.revision
    ))));
    assert_eq!(on_disk(&r), ["edited"]);

    // The other way round: deleted here, edited there from an older copy. The edit stays.
    let now = app.cache().get_item(&r.vault, &id).unwrap().unwrap();
    block_on(app.delete_at(&r.vault, &id, now.revision)).unwrap();
    assert!(titles(&ext, &r.vault).is_empty());
    block_on(ext.save_item(&r.vault, &id, login("kept", 9))).unwrap();
    assert_eq!(on_disk(&r), ["kept"]);
}

#[test]
fn an_attachment_survives_the_other_writer() {
    let (r, mut app, mut ext) = rig();
    let id = add(&mut app, &r.vault, "Files");
    block_on(ext.pull(&r.vault)).unwrap();
    let up = |c: &mut Client, name: &str, data: &[u8]| {
        block_on(attach::upload(
            c,
            &r.vault,
            &id,
            name,
            "text/plain",
            data,
            &mut |_, _| {},
        ))
        .unwrap()
        .id
    };
    let a = up(&mut app, "a.txt", b"first");
    let mut edit = login("Files renamed", 7);
    edit.created = 1;
    block_on(ext.save_item(&r.vault, &id, edit)).unwrap();
    let b = up(&mut ext, "b.txt", b"second");
    add(&mut app, &r.vault, "other");
    for c in [&mut app, &mut ext, &mut open(&r.dir, &[r.vault])] {
        block_on(c.pull(&r.vault)).unwrap();
        let get =
            |c: &mut Client, aid: &str| block_on(attach::download(c, &r.vault, &id, aid)).unwrap();
        assert_eq!(get(c, &a), b"first");
        assert_eq!(get(c, &b), b"second");
    }
    assert_eq!(on_disk(&r), ["Files renamed", "other"]);
}

fn names(c: &Client) -> Vec<String> {
    let rows = block_on(c.transport().list_vaults()).unwrap().vaults;
    let mut n: Vec<String> = rows
        .iter()
        .map(|v| c.open_vault_meta(&v.id, &v.encrypted_meta).unwrap().name)
        .collect();
    n.sort();
    n
}

#[test]
fn vaults_made_and_renamed_on_both_sides() {
    let (r, mut app, mut ext) = rig();
    let (v1, v2) = (Uuid::new_v4(), Uuid::new_v4());
    block_on(ext.create_vault(v1, VaultKey::from_bytes(KEY), b"w", &meta("Ext"))).unwrap();
    block_on(app.create_vault(v2, VaultKey::from_bytes(KEY), b"w", &meta("App"))).unwrap();
    let all = open(&r.dir, &[r.vault, v1, v2]);
    assert_eq!(names(&all), ["App", "Ext", "Personal"]);

    // Both rename the same vault from the same copy: the second is told, not silently merged.
    block_on(ext.update_vault_meta(&r.vault, &meta("Home"), 1)).unwrap();
    assert!(conflict(block_on(app.update_vault_meta(
        &r.vault,
        &meta("Mine"),
        1
    ))));
    assert_eq!(names(&all), ["App", "Ext", "Home"]);
    block_on(app.update_vault_meta(&r.vault, &meta("Mine"), 2)).unwrap();
    assert_eq!(names(&all), ["App", "Ext", "Mine"]);
}

#[test]
fn a_vault_with_a_login_not_seen_here_is_not_deleted() {
    let (r, mut app, mut ext) = rig();
    add(&mut app, &r.vault, "seen");
    let rev = block_on(app.transport().list_vaults()).unwrap().vaults[0].revision;
    add(&mut ext, &r.vault, "autofill");
    assert!(conflict(block_on(app.delete_vault(&r.vault, rev))));
    assert_eq!(titles(&app, &r.vault), ["autofill", "seen"]);
    block_on(app.delete_vault(&r.vault, rev)).unwrap();
    // The other writer's next save finds no vault, and says so.
    let id = Uuid::new_v4();
    assert!(block_on(ext.save_item(&r.vault, &id, login("late", 1))).is_err());
}

#[test]
fn one_key_entry_from_two_writers() {
    let (r, app, ext) = rig();
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let mut app = app.with_entry_key(EntryKeySlot::of(&master));
    let mut ext = ext.with_entry_key(EntryKeySlot::of(&master));
    let ensure = |c: &mut Client| {
        block_on(ensure_key_entry(
            c,
            &[r.vault],
            &master,
            Some(&phrase),
            None,
            KeyEntryUpdate::default(),
            1_000,
        ))
        .unwrap()
        .id
    };
    let id = ensure(&mut app);
    add(&mut ext, &r.vault, "autofill");
    assert_eq!(ensure(&mut ext), id);
    assert_eq!(ensure(&mut app), id);
    let (_, rows) = block_on(open(&r.dir, &[r.vault]).fetch_since(&r.vault, 0)).unwrap();
    let entries = rows
        .iter()
        .filter(|x| x.item.as_ref().is_some_and(Item::is_key_entry));
    assert_eq!((entries.count(), rows.len()), (1, 2));
}

#[test]
fn last_use_of_both_writers_is_kept() {
    let (r, mut app, mut ext) = rig();
    let id = add(&mut app, &r.vault, "login").to_string();
    block_on(app.record_use(&r.vault, &id, "a.example", 10)).unwrap();
    block_on(ext.record_use(&r.vault, &id, "b.example", 20)).unwrap();
    block_on(app.record_use(&r.vault, &id, "a.example", 30)).unwrap();
    let used = block_on(open(&r.dir, &[r.vault]).last_used(&r.vault)).unwrap();
    assert_eq!(used[&id].len(), 2);
}

#[test]
fn a_batch_lands_on_top_of_the_other_writers_changes() {
    let (r, mut app, mut ext) = rig();
    let edited = add(&mut app, &r.vault, "edited");
    let removed = add(&mut app, &r.vault, "removed");
    let both = add(&mut app, &r.vault, "both");
    app.transport().begin_batch().unwrap();
    add(&mut app, &r.vault, "import 1");
    block_on(app.save_item(&r.vault, &both, login("both app", 9))).unwrap();
    block_on(app.delete_item(&r.vault, &edited)).unwrap();
    block_on(app.delete_item(&r.vault, &removed)).unwrap();
    // This client reads mid-batch, so it holds revisions the disk never had.
    block_on(app.pull(&r.vault)).unwrap();
    // Meanwhile AutoFill adds a login and edits two.
    add(&mut ext, &r.vault, "autofill");
    block_on(ext.pull(&r.vault)).unwrap();
    block_on(ext.save_item(&r.vault, &edited, login("edited ext", 5))).unwrap();
    block_on(ext.save_item(&r.vault, &both, login("both ext", 5))).unwrap();
    block_on(app.transport().commit_batch()).unwrap();

    let want = ["autofill", "both app", "edited ext", "import 1"];
    assert_eq!(on_disk(&r), want);
    assert_eq!(versions(&r, &both), ["both", "both app", "both ext"]);
    // An incremental pull of the client that ran the batch misses nothing either.
    block_on(app.pull(&r.vault)).unwrap();
    let mut held: Vec<String> = app
        .cache()
        .list_items(&r.vault)
        .unwrap()
        .into_iter()
        .map(|(_, c)| c.item.title)
        .collect();
    held.sort();
    assert_eq!(held, want);
}

fn root_json(id: Uuid) -> Vec<u8> {
    format!(r#"{{"store_id":"{id}"}}"#).into_bytes()
}

#[test]
fn an_erased_vault_is_never_brought_back() {
    let (r, mut app, _) = rig();
    let files = || block_on(r.dir.list("")).unwrap();
    let late = |c: &mut Client| {
        let id = Uuid::new_v4();
        block_on(c.save_item(&r.vault, &id, login("late", 1))).is_err()
    };
    block_on(r.dir.write(ROOT_FILE, &root_json(Uuid::new_v4()))).unwrap();
    let id = add(&mut app, &r.vault, "app");
    let mut ext = open(&r.dir, &[r.vault]);
    let mut idle = open(&r.dir, &[r.vault]);
    block_on(LocalRoot::erase_from_device(&r.dir)).unwrap();
    assert!(late(&mut ext) && late(&mut ext));
    let t = ext.transport();
    assert!(block_on(t.attachment_create(&r.vault, &id, "a", 5, 1)).is_err());
    assert!(files().is_empty(), "{:?}", files());

    // A new vault is set up in its place while the old one is still open somewhere: nothing of the old one gets in.
    let root = root_json(Uuid::new_v4());
    block_on(r.dir.write(ROOT_FILE, &root)).unwrap();
    let v = Uuid::new_v4();
    let mut new = open(&r.dir, &[v]);
    block_on(new.create_vault(v, VaultKey::from_bytes(KEY), b"w", &meta("New"))).unwrap();
    assert!(late(&mut idle));
    let (old, name) = (Uuid::new_v4(), meta("Old"));
    let stray = block_on(idle.create_vault(old, VaultKey::from_bytes(KEY), b"w", &name));
    assert!(stray.is_err());
    assert_eq!(names(&open(&r.dir, &[v])), ["New"]);
}

#[test]
fn a_damaged_file_is_never_overwritten() {
    let (r, mut app, _) = rig();
    add(&mut app, &r.vault, "app");
    let file = r.dir.0.join(STORE_FILE);
    let good = std::fs::read(&file).unwrap();
    for bad in [&good[..good.len() / 2], b"", b"{\"v\":9,\"vaults\":[]}"] {
        std::fs::write(&file, bad).unwrap();
        let id = Uuid::new_v4();
        assert!(block_on(app.save_item(&r.vault, &id, login("x", 1))).is_err());
        app.transport().begin_batch().unwrap();
        block_on(app.save_item(&r.vault, &id, login("x", 1))).unwrap();
        assert!(block_on(app.transport().commit_batch()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), bad);
        // What was open stays readable.
        assert!(titles(&app, &r.vault).contains(&"app".to_string()));
    }
    // Put back (a backup): the open store goes on.
    std::fs::write(&file, &good).unwrap();
    add(&mut app, &r.vault, "after");
    assert_eq!(on_disk(&r), ["after", "app"]);
}

/// The file as 1.0 (iOS) and 0.1.3 (desktop) read it: their structs, copied. Unknown keys are refused here, so a new
/// key cannot slip in either.
mod shipped {
    use super::*;
    use serde::Deserialize;
    use std::collections::BTreeMap;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct StoredItem {
        #[allow(dead_code)]
        pub revision: u64,
        pub deleted: bool,
        #[serde(default)]
        pub ciphertext: String,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    pub struct StoredVault {
        pub row: VaultRow,
        pub revision: u64,
        pub items: BTreeMap<Uuid, StoredItem>,
        #[serde(default)]
        pub history: BTreeMap<Uuid, Vec<HistoryRow>>,
        #[serde(default)]
        pub usage: String,
        #[serde(default)]
        pub usage_version: u64,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct StoreFile {
        pub v: u32,
        pub vaults: Vec<StoredVault>,
    }
}

#[test]
fn the_shipped_versions_still_read_the_file() {
    let (r, mut app, mut ext) = rig();
    let id = add(&mut app, &r.vault, "base");
    block_on(ext.pull(&r.vault)).unwrap();
    block_on(ext.save_item(&r.vault, &id, login("ext", 9))).unwrap();
    block_on(app.save_item(&r.vault, &id, login("app", 5))).unwrap();
    let bytes = std::fs::read(r.dir.0.join(STORE_FILE)).unwrap();
    let f: shipped::StoreFile = serde_json::from_slice(&bytes).unwrap();
    assert_eq!((f.v, f.vaults.len()), (1, 1));
    let v = &f.vaults[0];
    assert!(v
        .items
        .values()
        .all(|i| i.deleted == i.ciphertext.is_empty()));
    // Every version has its own revision, all older than the live one: the shipped history screen lists them.
    let mut revs: Vec<u64> = v.history[&id].iter().map(|h| h.revision).collect();
    let n = revs.len();
    revs.sort_unstable();
    revs.dedup();
    assert_eq!(revs.len(), n);
    assert!(revs.iter().all(|x| *x < v.items[&id].revision));
}

// new-api-begin
#[test]
fn retire_removes_nothing_while_a_login_is_not_copied() {
    let (r, mut app, mut ext) = rig();
    let copied = add(&mut app, &r.vault, "copied");
    let store = block_on(LocalTransport::open(r.dir.clone())).unwrap();
    let late = add(&mut ext, &r.vault, "late");
    let retire = |ids: &[Uuid]| {
        block_on(store.retire(
            &[ROOT_FILE],
            |_, id: &Uuid, _: &str| ids.contains(id),
            || true,
        ))
        .unwrap()
    };
    assert!(!retire(&[copied]));
    assert_eq!(on_disk(&r), ["copied", "late"]);
    assert!(retire(&[copied, late]));
    assert!(block_on(r.dir.list("")).unwrap().is_empty());
}

/// Not a test of its own: the other process, started by the two below with the folder in the environment.
#[test]
fn child_process() {
    let Ok(dir) = std::env::var("TWO_WRITERS_DIR") else {
        return;
    };
    let dir = Dir(dir.into());
    let vault: Uuid = std::env::var("TWO_WRITERS_VAULT").unwrap().parse().unwrap();
    match std::env::var("TWO_WRITERS_JOB").unwrap().as_str() {
        "hold" => {
            let _lock = lock_folder(&dir.0).unwrap();
            println!("HELD");
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
        job => {
            let mut c = open(&dir, &[vault]);
            for i in 0..100 {
                add(&mut c, &vault, &format!("{job} {i:03}"));
            }
        }
    }
}

fn child(r: &Rig, job: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_process", "--nocapture"])
        .env("TWO_WRITERS_DIR", &r.dir.0)
        .env("TWO_WRITERS_VAULT", r.vault.to_string())
        .env("TWO_WRITERS_JOB", job)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn a_crash_with_the_lock_held_blocks_nobody() {
    let (r, mut app, _) = rig();
    let mut p = child(&r, "hold");
    let out = BufReader::new(p.stdout.take().unwrap());
    assert!(out.lines().any(|l| l.unwrap().contains("HELD")));
    // While it lives, a writer waits; it never writes around the lock.
    let (dir, vault) = (r.dir.clone(), r.vault);
    let writer = std::thread::spawn(move || {
        add(&mut open(&dir, &[vault]), &vault, "waited");
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!writer.is_finished());
    p.kill().unwrap();
    p.wait().unwrap();
    writer.join().unwrap();
    add(&mut app, &r.vault, "after");
    assert_eq!(on_disk(&r), ["after", "waited"]);
}

#[test]
fn two_processes_lose_nothing() {
    let (r, mut app, _) = rig();
    let mut ps = [child(&r, "one"), child(&r, "two")];
    for i in 0..100 {
        add(&mut app, &r.vault, &format!("app {i:03}"));
    }
    for p in &mut ps {
        // Read to the end, so a full pipe never stops the child.
        let _ = BufReader::new(p.stdout.take().unwrap()).lines().count();
        assert!(p.wait().unwrap().success());
    }
    assert_eq!(on_disk(&r).len(), 300);
}
// new-api-end
