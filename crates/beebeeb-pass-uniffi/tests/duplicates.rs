//! Find duplicates over a Proton-like (Credential Exchange) import into an offline vault: the same export imported
//! twice in part makes 20 duplicates; "Merge all exact", one "differs" merge keeping the older item, Undo, and the
//! result read back by a second session on the same storage. All data here is synthetic.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;
use serde_json::{json, Value};

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

impl LocalStorage for Mem {
    fn read(&self, n: String) -> Result<Option<Vec<u8>>, PassFfiError> {
        Ok(self.0.lock().unwrap().get(&n).cloned())
    }
    fn write(&self, n: String, b: Vec<u8>) -> Result<(), PassFfiError> {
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

const PW: &str = "correct horse battery staple";

fn login(i: usize, pw: &str, modified: i64) -> Value {
    json!({"id": format!("L{i}-{pw}"), "creationAt": 1_600_000_000, "modifiedAt": modified,
        "title": format!("Site {i}"),
        "scope": {"urls": [format!("https://www.site{i}.example.org/login")]},
        "credentials": [{"type": "basic-auth",
            "username": {"fieldType": "string", "value": format!("user{i}@example.org")},
            "password": {"fieldType": "concealed-string", "value": pw}}]})
}

fn note(i: usize) -> Value {
    json!({"id": format!("N{i}"), "creationAt": 1_600_000_000, "title": format!("Note {i}"),
        "credentials": [{"type": "note", "content": {"fieldType": "string", "value": format!("note body {i}")}}]})
}

fn card(i: usize) -> Value {
    json!({"id": format!("C{i}"), "creationAt": 1_600_000_000, "title": format!("Card {i}"),
        "credentials": [{"type": "credit-card", "fullName": {"fieldType": "string", "value": "A Tester"},
            "number": {"fieldType": "concealed-string", "value": format!("41111111111111{i:02}")}}]})
}

fn document(items: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({"version": {"major": 1, "minor": 0}, "exporterRpId": "proton.me",
        "exporterDisplayName": "Proton Pass", "timestamp": 1_700_000_000,
        "accounts": [{"id": "AAAA", "username": "u", "email": "u@example.org", "collections": [], "items": items}]}))
    .unwrap()
}

fn live(s: &PassSession, vid: &str) -> Vec<Value> {
    let pulled: Value = serde_json::from_str(&s.pull_items(vid.into(), 0).unwrap()).unwrap();
    pulled["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| !i["deleted"].as_bool().unwrap_or(false) && i["item"]["trashed"].is_null())
        .filter(|i| i["item"]["bb_account"].is_null())
        .cloned()
        .collect()
}

fn item(s: &PassSession, vid: &str, id: &str) -> Value {
    let pulled: Value = serde_json::from_str(&s.pull_items(vid.into(), 0).unwrap()).unwrap();
    pulled["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id)
        .unwrap()["item"]
        .clone()
}

fn field(it: &Value, name: &str) -> Vec<String> {
    it["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["name"] == name)
        .map(|f| f["value"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn twenty_duplicates_merge_undo_and_read_back() {
    let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
    let s = PassSession::local_create(st.clone(), Arc::new(NoNet), PW.into(), 1).unwrap();
    let vaults: Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let vid = vaults[0]["id"].as_str().unwrap().to_string();

    // First export: 30 logins, 2 notes, 1 card.
    let mut a: Vec<Value> = (0..30)
        .map(|i| login(i, &format!("pw-{i}"), 1_650_000_000))
        .collect();
    a.extend([note(0), note(1), card(0)]);
    // Second, partial export: 15 logins unchanged (exact), 3 with a newer password (differs), a note and the card.
    let mut b: Vec<Value> = (0..15)
        .map(|i| login(i, &format!("pw-{i}"), 1_650_000_000))
        .collect();
    b.extend((15..18).map(|i| login(i, &format!("new-{i}"), 1_660_000_000)));
    b.extend([note(0), card(0)]);
    assert_eq!(b.len(), 20);
    for doc in [a, b] {
        let out = s
            .import_commit(vid.clone(), "cxf".into(), document(doc), None)
            .unwrap();
        assert!(out.failed.is_empty(), "{:?}", out.failed);
    }
    let before = live(&s, &vid).len();
    assert_eq!(before, 53);

    let groups = s.duplicates_scan(vec![vid.clone()]).unwrap();
    assert_eq!(groups.len(), 20);
    assert_eq!(
        groups.iter().map(|g| g.items.len() - 1).sum::<usize>(),
        20,
        "20 duplicates"
    );
    let exact: Vec<_> = groups.iter().filter(|g| g.exact).cloned().collect();
    let differs: Vec<_> = groups.iter().filter(|g| !g.exact).cloned().collect();
    assert_eq!((exact.len(), differs.len()), (17, 3));
    assert!(groups
        .iter()
        .all(|g| g.items.iter().all(|m| m.title != "Beebeeb Pass")));

    // Merge all exact.
    let mut outcomes = Vec::new();
    for g in &exact {
        let others = g.items[1..].iter().map(|m| m.item_id.clone()).collect();
        let o = s
            .duplicates_merge(vid.clone(), g.items[0].item_id.clone(), others)
            .unwrap();
        assert!(o.failed.is_empty());
        assert_eq!(o.trashed.len(), 1);
        outcomes.push(o);
    }
    assert_eq!(live(&s, &vid).len(), 53 - 17);

    // One "differs" group, keeping the older item (the default keep is the newer one, first).
    let g = &differs[0];
    let newer = &g.items[0];
    let older = &g.items[1];
    assert!(newer.updated > older.updated && !older.same_secrets);
    let d = s
        .duplicates_merge(
            vid.clone(),
            older.item_id.clone(),
            vec![newer.item_id.clone()],
        )
        .unwrap();
    assert_eq!(live(&s, &vid).len(), 53 - 18);
    let kept = item(&s, &vid, &older.item_id);
    let n: usize = older.title.trim_start_matches("Site ").parse().unwrap();
    assert_eq!(field(&kept, "Password"), vec![format!("pw-{n}")]);
    assert_eq!(
        field(&kept, "Old password"),
        vec![format!("new-{n}")],
        "the newer password is not lost"
    );
    assert_eq!(s.duplicates_scan(vec![vid.clone()]).unwrap().len(), 2);

    // A second client (a new session on the same storage) reads the merged result.
    {
        let s2 = PassSession::local_open_password(st.clone(), Arc::new(NoNet), PW.into()).unwrap();
        s2.list_vaults().unwrap();
        assert_eq!(live(&s2, &vid).len(), 35);
        let k2 = item(&s2, &vid, &older.item_id);
        assert_eq!(field(&k2, "Old password"), vec![format!("new-{n}")]);
        assert!(!item(&s2, &vid, &newer.item_id)["trashed"].is_null());
        assert_eq!(s2.duplicates_scan(vec![vid.clone()]).unwrap().len(), 2);
    }

    // Undo the "differs" merge and one exact merge: both items back, the kept one as it was.
    let u = s.duplicates_undo(d).unwrap();
    assert_eq!((u.restored, u.kept_reverted, u.failed.len()), (1, true, 0));
    let kept = item(&s, &vid, &older.item_id);
    assert!(field(&kept, "Old password").is_empty());
    assert!(item(&s, &vid, &newer.item_id)["trashed"].is_null());
    let u = s.duplicates_undo(outcomes.pop().unwrap()).unwrap();
    assert_eq!((u.restored, u.failed.len()), (1, 0));
    assert_eq!(live(&s, &vid).len(), 53 - 16);
    assert_eq!(s.duplicates_scan(vec![vid.clone()]).unwrap().len(), 4);
}

#[test]
fn merge_refuses_another_group_and_the_key_entry() {
    let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
    let s = PassSession::local_create(st, Arc::new(NoNet), PW.into(), 1).unwrap();
    let vaults: Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let vid = vaults[0]["id"].as_str().unwrap().to_string();
    s.import_commit(
        vid.clone(),
        "cxf".into(),
        document(vec![login(1, "a", 1), login(2, "b", 1)]),
        None,
    )
    .unwrap();
    let ids: Vec<String> = live(&s, &vid)
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect();
    assert!(s.duplicates_scan(vec![vid.clone()]).unwrap().is_empty());
    assert!(s
        .duplicates_merge(vid.clone(), ids[0].clone(), vec![ids[1].clone()])
        .is_err());
    assert_eq!(live(&s, &vid).len(), 2, "nothing trashed");
}
