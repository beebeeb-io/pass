//! Re-importing into a vault that already holds the items ("Update matching items") and the import clean-up,
//! on an offline vault with the 974-item, 7-collection fixture. All data here is synthetic.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

/// The files, and whether the disk is full.
#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>, AtomicBool);

impl LocalStorage for Mem {
    fn read(&self, n: String) -> Result<Option<Vec<u8>>, PassFfiError> {
        Ok(self.0.lock().unwrap().get(&n).cloned())
    }
    fn write(&self, n: String, b: Vec<u8>) -> Result<(), PassFfiError> {
        if self.1.load(Ordering::SeqCst) {
            return Err(PassFfiError::Failed {
                message: "no space left".into(),
            });
        }
        self.0.lock().unwrap().insert(n, b);
        Ok(())
    }
    fn remove(&self, n: String) -> Result<(), PassFfiError> {
        self.0.lock().unwrap().remove(&n);
        Ok(())
    }
    fn list(&self, p: String) -> Result<Vec<String>, PassFfiError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with(&p))
            .cloned()
            .collect())
    }
    fn folder(&self) -> Option<String> {
        None
    }
}

struct NoNet;

impl HttpFetch for NoNet {
    fn request(
        &self,
        _: String,
        _: String,
        _: Option<String>,
        _: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        Err(FetchError::Network {
            message: "offline".into(),
        })
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _: HashMap<String, String>,
    ) -> Result<HttpReply, FetchError> {
        self.request(m, p, b, t)
    }
    fn request_bytes(
        &self,
        _: String,
        _: String,
        _: Option<Vec<u8>>,
        _: Option<String>,
        _: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Err(FetchError::Network {
            message: "offline".into(),
        })
    }
}

fn login(i: usize) -> Value {
    json!({"id": format!("L{i}"), "creationAt": 1_600_000_000, "modifiedAt": 1_650_000_000,
        "title": format!("Site {i} \u{e9}\u{1f512}\u{65e5}\u{672c}"),
        "scope": {"urls": [format!("https://site{i}.example.org/login")]},
        "credentials": [{"type": "basic-auth",
            "username": {"fieldType": "string", "value": format!("user{i}@example.org")},
            "password": {"fieldType": "concealed-string", "value": format!("pw-{i}-xxxxxxxxxx")}}]})
}

fn note(i: usize, len: usize) -> Value {
    json!({"id": format!("N{i}"), "creationAt": 1_600_000_000, "title": format!("Note {i}"),
        "credentials": [{"type": "note", "content": {"fieldType": "string", "value": "n".repeat(len)}}]})
}

fn card(i: usize) -> Value {
    json!({"id": format!("C{i}"), "creationAt": 1_600_000_000, "title": format!("Card {i}"),
        "credentials": [{"type": "credit-card", "fullName": {"fieldType": "string", "value": "A Tester"},
            "number": {"fieldType": "concealed-string", "value": "4111111111111111"}}]})
}

fn document(items: Vec<Value>) -> Vec<u8> {
    // Seven collections, every item in one of them.
    let ids: Vec<String> = items
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    let cols: Vec<Value> = (0..7)
        .map(|c| {
            let held: Vec<Value> = ids
                .iter()
                .enumerate()
                .filter(|(n, _)| n % 7 == c)
                .map(|(_, id)| json!({"item": id}))
                .collect();
            json!({"id": format!("COL{c}"), "title": format!("Vault {c}"), "items": held})
        })
        .collect();
    serde_json::to_vec(&json!({"version": {"major": 1, "minor": 0}, "exporterRpId": "example.org",
        "exporterDisplayName": "Test", "timestamp": 1_700_000_000,
        "accounts": [{"id": "AAAA", "username": "u", "email": "u@example.org", "collections": cols, "items": items}]}))
    .unwrap()
}

fn session() -> (Arc<PassSession>, String) {
    let s = PassSession::local_create(
        Arc::new(Mem::default()),
        Arc::new(NoNet),
        "correct horse battery staple".into(),
        1,
    )
    .unwrap();
    let vaults: Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let vid = vaults[0]["id"].as_str().unwrap().to_string();
    (s, vid)
}

fn rows(s: &PassSession, vid: &str) -> Vec<Value> {
    let pulled: Value = serde_json::from_str(&s.pull_items(vid.into(), 0).unwrap()).unwrap();
    pulled["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| !i["deleted"].as_bool().unwrap_or(false))
        .cloned()
        .collect()
}

fn live(s: &PassSession, vid: &str) -> Vec<Value> {
    rows(s, vid)
        .into_iter()
        .filter(|i| i["item"]["trashed"].is_null())
        .collect()
}

fn fixture() -> Vec<Value> {
    let mut items: Vec<Value> = (0..924).map(login).collect();
    items.extend((0..21).map(|i| note(i, 200)));
    items.extend((0..28).map(card));
    for i in 0..1 {
        let mut l = login(5000 + i);
        l["title"] = json!("shared.example.com");
        items.push(l);
    }
    items.truncate(974);
    items
}

#[test]
fn the_974_item_fixture_imported_twice_is_still_974_items() {
    let items = fixture();
    assert_eq!(items.len(), 974);
    let data = document(items);
    let (s, vid) = session();

    let plan = s
        .import_plan(vid.clone(), "cxf".into(), data.clone(), None)
        .unwrap();
    assert_eq!((plan.existing, plan.added, plan.updated), (0, 974, 0));
    let out = s
        .import_commit_mode(vid.clone(), "cxf".into(), data.clone(), None, true)
        .unwrap();
    assert_eq!(
        (out.imported, out.updated, out.failed.len() as u64),
        (974, 0, 0)
    );
    assert_eq!(live(&s, &vid).len(), 974);

    let plan = s
        .import_plan(vid.clone(), "cxf".into(), data.clone(), None)
        .unwrap();
    assert_eq!(
        (plan.existing, plan.added, plan.updated, plan.unchanged),
        (974, 0, 0, 974)
    );
    let out = s
        .import_commit_mode(vid.clone(), "cxf".into(), data, None, true)
        .unwrap();
    assert_eq!((out.imported, out.updated, out.unchanged), (0, 0, 974));
    assert_eq!(live(&s, &vid).len(), 974);
}

#[test]
fn reimport_with_changes_updates_in_place_and_add_everything_still_adds() {
    let (s, vid) = session();
    let data = document(fixture());
    s.import_commit_mode(vid.clone(), "cxf".into(), data.clone(), None, true)
        .unwrap();
    let ids: std::collections::BTreeSet<String> = live(&s, &vid)
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();

    let mut changed = fixture();
    for l in changed
        .iter_mut()
        .filter(|l| l["id"].as_str().unwrap().starts_with('L'))
    {
        l["credentials"][0]["password"]["value"] = json!("rotated");
    }
    let changed = document(changed);
    let plan = s
        .import_plan(vid.clone(), "cxf".into(), changed.clone(), None)
        .unwrap();
    assert_eq!((plan.updated, plan.added, plan.unchanged), (925, 0, 49));
    let out = s
        .import_commit_mode(vid.clone(), "cxf".into(), changed.clone(), None, true)
        .unwrap();
    assert_eq!((out.updated, out.imported), (plan.updated, 0));
    let after = live(&s, &vid);
    assert_eq!(after.len(), 974);
    assert_eq!(
        after
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_string())
            .collect::<std::collections::BTreeSet<_>>(),
        ids,
        "same item ids"
    );
    assert!(
        after
            .iter()
            .any(|i| i["item"]["fields"].to_string().contains("rotated"))
    );

    // "Add everything as new" on the same file doubles the vault.
    let out = s
        .import_commit_mode(vid.clone(), "cxf".into(), changed, None, false)
        .unwrap();
    assert_eq!((out.imported, out.updated), (974, 0));
    assert_eq!(live(&s, &vid).len(), 1948);
}

#[test]
fn items_an_older_build_wrote_without_ids_match_by_fingerprint_and_clean_up_finds_them() {
    let (s, vid) = session();
    let data = document(fixture());
    s.import_commit_mode(vid.clone(), "cxf".into(), data.clone(), None, true)
        .unwrap();
    // Strip what only new builds write: the source id and the marker (re-save every item without them).
    for r in live(&s, &vid) {
        let mut item = r["item"].clone();
        item.as_object_mut().unwrap().retain(|k, _| {
            !matches!(
                k.as_str(),
                "import_source_id" | "imported_from" | "import_tags" | "import_key"
            )
        });
        let id = r["id"].as_str().unwrap().to_string();
        s.save_item_merged(vid.clone(), id, item.to_string())
            .unwrap();
    }
    let scan = s.import_cleanup_scan(vid.clone()).unwrap();
    assert_eq!(scan.marked, 0, "no marker on older imports");
    assert_eq!(
        scan.legacy_batches, 974,
        "one commit instant is the only trace"
    );

    let plan = s
        .import_plan(vid.clone(), "cxf".into(), data.clone(), None)
        .unwrap();
    assert_eq!((plan.added, plan.updated + plan.unchanged), (0, 974));
    let out = s
        .import_commit_mode(vid.clone(), "cxf".into(), data, None, true)
        .unwrap();
    assert_eq!(
        (out.imported, out.updated),
        (0, 974),
        "the first update only adds the marker"
    );
    assert_eq!(live(&s, &vid).len(), 974);
    let scan = s.import_cleanup_scan(vid.clone()).unwrap();
    assert_eq!(scan.marked, 974);

    // A manual item stays; clean-up trashes the imported ones and leaves the manual one.
    let mine = json!({"type": "login", "title": "Mine", "fields": [], "created": 5, "updated": 5});
    s.save_item_merged(vid.clone(), new_id(), mine.to_string())
        .unwrap();
    let out = s.import_cleanup_run(vid.clone(), "marked".into()).unwrap();
    assert_eq!((out.trashed, out.failed.len()), (974, 0));
    let left = live(&s, &vid);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["item"]["title"], "Mine");
    assert_eq!(rows(&s, &vid).len(), 975, "trashed, not deleted");
}

#[test]
fn clean_up_all_trashes_everything_and_a_reimport_after_it_brings_items_back() {
    let (s, vid) = session();
    let data = document(fixture());
    s.import_commit(vid.clone(), "cxf".into(), data.clone(), None)
        .unwrap();
    assert!(
        s.import_cleanup_run(vid.clone(), "nonsense".into())
            .is_err()
    );
    let out = s.import_cleanup_run(vid.clone(), "all".into()).unwrap();
    assert_eq!(out.trashed, 974);
    assert_eq!(live(&s, &vid).len(), 0);
    let out = s
        .import_commit_mode(vid.clone(), "cxf".into(), data, None, true)
        .unwrap();
    assert_eq!((out.imported, out.updated), (974, 0));
    assert_eq!(live(&s, &vid).len(), 974);
}

struct Quiet;

impl ImportProgress for Quiet {
    fn on_progress(&self, _: u64, _: u64, _: u64) {}
}

#[test]
fn after_a_failed_write_the_same_import_and_the_same_erase_do_all_of_it() {
    let mem = Arc::new(Mem::default());
    let s = PassSession::local_create(
        mem.clone(),
        Arc::new(NoNet),
        "correct horse battery staple".into(),
        1,
    )
    .unwrap();
    let vaults: Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let vid = vaults[0]["id"].as_str().unwrap().to_string();
    let data = document((0..3).map(login).collect());
    let import = || {
        s.import_commit_mode(vid.clone(), "cxf".into(), data.clone(), None, true)
            .unwrap()
    };
    let full = |yes: bool| mem.1.store(yes, Ordering::SeqCst);

    full(true);
    let out = import();
    assert_eq!((out.imported, out.failed.len()), (0, 3));
    full(false);
    assert_eq!(import().imported, 3);

    full(true);
    let out = s.erase_items(None, Arc::new(Quiet)).unwrap();
    assert_eq!((out.deleted, out.failed.len()), (0, 3));
    full(false);
    assert_eq!(s.erase_scan(None).unwrap().items, 3);
    let out = s.erase_items(None, Arc::new(Quiet)).unwrap();
    assert_eq!((out.deleted, out.failed.len()), (3, 0));
}
