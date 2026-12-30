//! A listing that runs beside the session: it holds no save, a lock ends it, and an edit after a pull is one PUT.
//! A loaded copy asks only for what changed; another account's copy changes nothing; a vault that answers 404 is an error.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

#[derive(Clone)]
struct Rec {
    revision: u64,
    ciphertext: String,
}

/// Holds a listing thread until released, and lets the test wait until it is there.
struct Gate {
    /// (entered, released)
    state: Mutex<(bool, bool)>,
    cv: Condvar,
}

impl Gate {
    fn new() -> Self {
        Self {
            state: Mutex::new((false, false)),
            cv: Condvar::new(),
        }
    }
    fn enter_and_wait(&self) {
        let mut s = self.state.lock().unwrap();
        s.0 = true;
        self.cv.notify_all();
        while !s.1 {
            s = self.cv.wait(s).unwrap();
        }
    }
    fn entered(&self) {
        let mut s = self.state.lock().unwrap();
        while !s.0 {
            s = self.cv.wait(s).unwrap();
        }
    }
    fn release(&self) {
        let mut s = self.state.lock().unwrap();
        s.1 = true;
        self.cv.notify_all();
    }
}

struct Server {
    vaults: Mutex<Vec<Value>>,
    rev: Mutex<HashMap<String, u64>>,
    items: Mutex<HashMap<(String, String), Rec>>,
    /// Every request as `"METHOD path"`, path with its query.
    log: Mutex<Vec<String>>,
    /// The vault answers 404 on every listing.
    gone: AtomicBool,
    /// The network is gone.
    down: AtomicBool,
    /// Hold every listing at `gate`.
    hold: AtomicBool,
    gate: Gate,
}

impl Server {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            vaults: Mutex::new(Vec::new()),
            rev: Mutex::new(HashMap::new()),
            items: Mutex::new(HashMap::new()),
            log: Mutex::new(Vec::new()),
            gone: AtomicBool::new(false),
            down: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            gate: Gate::new(),
        })
    }

    fn listing(path: &str) -> Option<(&str, u64)> {
        let rest = path.strip_prefix("/v1/pass/vaults/")?;
        let (vid, since) = rest.split_once("/items?since=")?;
        since.parse().ok().map(|s| (vid, s))
    }

    fn put(path: &str) -> Option<(&str, &str)> {
        let rest = path.strip_prefix("/v1/pass/vaults/")?;
        let (vid, iid) = rest.split_once("/items/")?;
        (!iid.is_empty() && !iid.contains('/')).then_some((vid, iid))
    }

    fn answer(&self, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
        if let Some((vid, since)) = Self::listing(path) {
            if self.hold.load(Ordering::SeqCst) {
                self.gate.enter_and_wait();
            }
            if self.gone.load(Ordering::SeqCst) {
                return (404, r#"{"error":"not_found"}"#.into());
            }
            let rev = self.rev.lock().unwrap().get(vid).copied().unwrap_or(0);
            let items: Vec<Value> = self
                .items
                .lock()
                .unwrap()
                .iter()
                .filter(|((v, _), r)| v == vid && r.revision > since)
                .map(|((_, id), r)| {
                    json!({"id": id, "revision": r.revision, "deleted": false, "ciphertext": r.ciphertext})
                })
                .collect();
            return (
                200,
                json!({"items": items, "revision": rev}).to_string(),
            );
        }
        match (method, path) {
            ("GET", "/v1/pass/vaults") => (
                200,
                json!({"vaults": self.vaults.lock().unwrap().clone()}).to_string(),
            ),
            ("POST", "/v1/pass/vaults") => {
                let b: Value = serde_json::from_str(body.unwrap_or("null")).unwrap();
                self.vaults.lock().unwrap().push(json!({
                    "id": b["id"],
                    "role": "owner",
                    "wrapped_key": b["wrapped_key"],
                    "encrypted_meta": b["encrypted_meta"],
                    "revision": 1,
                }));
                self.rev
                    .lock()
                    .unwrap()
                    .insert(b["id"].as_str().unwrap().to_string(), 1);
                (200, json!({"revision": 1}).to_string())
            }
            ("PUT", p) => {
                let Some((vid, iid)) = Self::put(p) else {
                    panic!("unexpected call {method} {path}");
                };
                let b: Value = serde_json::from_str(body.unwrap_or("null")).unwrap();
                let base = b["base_revision"].as_u64().unwrap();
                let ct = b["ciphertext"].as_str().unwrap().to_string();
                let key = (vid.to_string(), iid.to_string());
                let mut items = self.items.lock().unwrap();
                let cur = items.get(&key).map_or(0, |r| r.revision);
                if base != cur {
                    return (409, json!({"current_revision": cur}).to_string());
                }
                let mut revs = self.rev.lock().unwrap();
                let next = revs.get(vid).copied().unwrap_or(0) + 1;
                revs.insert(vid.to_string(), next);
                items.insert(
                    key,
                    Rec {
                        revision: next,
                        ciphertext: ct,
                    },
                );
                (200, json!({"revision": next}).to_string())
            }
            _ => panic!("unexpected call {method} {path}"),
        }
    }
}

struct Fetch(Arc<Server>);

impl HttpFetch for Fetch {
    fn request(
        &self,
        m: String,
        path: String,
        b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        self.0
            .log
            .lock()
            .unwrap()
            .push(format!("{m} {path}"));
        if self.0.down.load(Ordering::SeqCst) {
            return Err(FetchError::Network {
                message: "offline".into(),
            });
        }
        let (status, body) = self.0.answer(&m, &path, b.as_deref());
        Ok(HttpReply { status, body })
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _h: HashMap<String, String>,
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
            message: "unused".into(),
        })
    }
}

fn fetch(srv: &Arc<Server>) -> Arc<dyn HttpFetch> {
    Arc::new(Fetch(srv.clone()))
}

fn open(srv: &Arc<Server>, master: [u8; 32]) -> Arc<PassSession> {
    PassSession::with_master_key(fetch(srv), master.to_vec()).unwrap()
}

/// Creates a vault and lists the vaults, so the session holds the vault's key and its rows.
fn vault(s: &PassSession) -> String {
    let v = s
        .create_vault("Personal".into(), String::new())
        .unwrap();
    s.list_vaults().unwrap();
    v.id
}

fn item(title: &str) -> String {
    format!(
        r#"{{"type":"login","title":"{title}","fields":[],"urls":[],"notes":"","created":1,"updated":1}}"#
    )
}

fn title(json: &str) -> String {
    let v: Value = serde_json::from_str(json).unwrap();
    v["title"].as_str().unwrap().into()
}

#[test]
fn a_listing_that_hangs_holds_no_save() {
    let srv = Server::new();
    let s = open(&srv, [7; 32]);
    let v = vault(&s);
    let first = new_id();
    s.save_item(v.clone(), first.clone(), item("one"), 0).unwrap();

    srv.hold.store(true, Ordering::SeqCst);
    let puller = s.clone();
    let vp = v.clone();
    let t = std::thread::spawn(move || puller.pull_items(vp, 0));
    srv.gate.entered();

    let second = new_id();
    let start = Instant::now();
    s.save_item(v.clone(), second.clone(), item("two"), 0)
        .unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "the save waited for the listing"
    );

    srv.gate.release();
    let pulled = t.join().unwrap().unwrap();
    let j: Value = serde_json::from_str(&pulled).unwrap();
    let ids: Vec<&str> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&first.as_str()) && ids.contains(&second.as_str()));
}

#[test]
fn a_lock_ends_a_listing_that_hangs() {
    let srv = Server::new();
    let s = open(&srv, [7; 32]);
    let v = vault(&s);
    let id = new_id();
    s.save_item(v.clone(), id.clone(), item("one"), 0).unwrap();

    srv.hold.store(true, Ordering::SeqCst);
    let puller = s.clone();
    let vp = v.clone();
    let t = std::thread::spawn(move || puller.pull_items(vp, 0));
    srv.gate.entered();

    let start = Instant::now();
    s.lock();
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "the lock waited for the listing"
    );
    srv.gate.release();

    let e = t.join().unwrap().unwrap_err();
    assert!(e.to_string().contains("locked"), "{e}");
}

#[test]
fn after_a_pull_an_edit_is_one_put() {
    let srv = Server::new();
    let s = open(&srv, [7; 32]);
    let v = vault(&s);
    let id = new_id();
    let r = s.save_item(v.clone(), id.clone(), item("one"), 0).unwrap();

    let pulled: Value = serde_json::from_str(&s.pull_items(v.clone(), 0).unwrap()).unwrap();
    let row = pulled["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id.as_str())
        .unwrap()
        .clone();
    let base_json = row["item"].to_string();
    let base_rev = row["revision"].as_u64().unwrap();
    assert_eq!(base_rev, r);

    srv.log.lock().unwrap().clear();
    let saved = s
        .save_item_edit(v.clone(), id.clone(), item("one edited"), base_json, base_rev)
        .unwrap();
    assert!(!saved.merged);
    assert_eq!(saved.revision, r + 1);
    let log = srv.log.lock().unwrap().clone();
    assert_eq!(
        log,
        vec![format!("PUT /v1/pass/vaults/{v}/items/{id}")],
        "{log:?}"
    );
}

#[test]
fn a_loaded_copy_asks_only_for_what_changed() {
    let srv = Server::new();
    let maker = open(&srv, [7; 32]);
    let v = vault(&maker);
    let id = new_id();
    let r = maker.save_item(v.clone(), id.clone(), item("one"), 0).unwrap();
    let _ = maker.pull_items(v.clone(), 0).unwrap();
    let rows = maker
        .seal_copy(
            v.clone(),
            vec![CopyItem {
                id: id.clone(),
                revision: r,
                item: item("one"),
            }],
        )
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].envelope.len() > 1);

    let s = open(&srv, [7; 32]);
    s.list_vaults().unwrap();
    srv.log.lock().unwrap().clear();
    let listed = s.load_copy(v.clone(), r, rows, true).unwrap().unwrap();
    assert!(
        srv.log.lock().unwrap().is_empty(),
        "a copy needs no request: {:?}",
        srv.log.lock().unwrap()
    );
    let j: Value = serde_json::from_str(&listed).unwrap();
    assert_eq!(j["revision"].as_u64().unwrap(), r);
    assert_eq!(title(&j["items"][0]["item"].to_string()), "one");
    assert_eq!(s.copy_revision(v.clone()).unwrap(), r);

    srv.log.lock().unwrap().clear();
    let now = s.item_now(v.clone(), id.clone()).unwrap().unwrap();
    assert_eq!(title(&now.item_json), "one");
    assert_eq!(now.revision, r);
    let log = srv.log.lock().unwrap().clone();
    assert_eq!(
        log,
        vec![format!("GET /v1/pass/vaults/{v}/items?since={r}")],
        "{log:?}"
    );
    assert!(s.item_now(v.clone(), new_id()).unwrap().is_none());
}

#[test]
fn a_foreign_copy_changes_nothing() {
    let srv = Server::new();
    let maker = open(&srv, [7; 32]);
    let v = vault(&maker);
    let id = new_id();
    let r = maker.save_item(v.clone(), id.clone(), item("one"), 0).unwrap();
    let _ = maker.pull_items(v.clone(), 0).unwrap();
    let rows = maker
        .seal_copy(
            v.clone(),
            vec![CopyItem {
                id: id.clone(),
                revision: r,
                item: item("one"),
            }],
        )
        .unwrap();

    // Another account: it has no key for this vault.
    let other = open(&srv, [8; 32]);
    assert_eq!(other.copy_revision(v.clone()).unwrap(), 0);
    srv.log.lock().unwrap().clear();
    assert!(other.load_copy(v.clone(), r, rows.clone(), true).is_err());
    assert_eq!(other.copy_revision(v.clone()).unwrap(), 0);
    // A vault it does not know at all.
    let unknown = new_id();
    assert!(other.load_copy(unknown.clone(), r, rows, true).is_err());
    assert_eq!(other.copy_revision(unknown).unwrap(), 0);
    assert!(srv.log.lock().unwrap().is_empty(), "a copy opens without the network");
}

#[test]
fn a_vault_that_answers_404_at_since_0_is_an_error_also_with_rows() {
    let srv = Server::new();
    let s = open(&srv, [7; 32]);
    let v = vault(&s);
    let id = new_id();
    let r = s.save_item(v.clone(), id.clone(), item("one"), 0).unwrap();
    let rows = s
        .seal_copy(
            v.clone(),
            vec![CopyItem {
                id: id.clone(),
                revision: r,
                item: item("one"),
            }],
        )
        .unwrap();
    s.load_copy(v.clone(), r, rows, false).unwrap();
    assert_eq!(s.copy_revision(v.clone()).unwrap(), r);

    // Offline: the rows held here answer.
    srv.down.store(true, Ordering::SeqCst);
    let held: Value = serde_json::from_str(&s.pull_items(v.clone(), 0).unwrap()).unwrap();
    assert_eq!(held["revision"].as_u64().unwrap(), r);
    assert_eq!(held["items"].as_array().unwrap().len(), 1);
    srv.down.store(false, Ordering::SeqCst);

    // The server says the vault is gone: that is an answer, not the held rows.
    srv.gone.store(true, Ordering::SeqCst);
    let e = s.pull_items(v.clone(), 0).unwrap_err();
    assert!(e.to_string().contains("404"), "{e}");
    let e = s.pull_items_live(v.clone(), 0).unwrap_err();
    assert!(e.to_string().contains("404"), "{e}");
}
