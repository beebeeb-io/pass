//! One item for one fill: read alone from the offline store, or opened from a host's sealed copy without the network.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

impl LocalStorage for Mem {
    fn folder(&self) -> Option<String> {
        None
    }
    fn read(&self, name: String) -> Result<Option<Vec<u8>>, PassFfiError> {
        Ok(self.0.lock().unwrap().get(&name).cloned())
    }
    fn write(&self, name: String, bytes: Vec<u8>) -> Result<(), PassFfiError> {
        self.0.lock().unwrap().insert(name, bytes);
        Ok(())
    }
    fn remove(&self, name: String) -> Result<(), PassFfiError> {
        self.0.lock().unwrap().remove(&name);
        Ok(())
    }
    fn list(&self, prefix: String) -> Result<Vec<String>, PassFfiError> {
        let m = self.0.lock().unwrap();
        Ok(m.keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect())
    }
}

/// Answers the vault list with `vaults`, everything else as offline; records the paths.
#[derive(Default)]
struct Server {
    vaults: Mutex<Option<String>>,
    paths: Mutex<Vec<String>>,
}

struct Fetch(Arc<Server>);

impl HttpFetch for Fetch {
    fn request(
        &self,
        _m: String,
        path: String,
        _b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        self.0.paths.lock().unwrap().push(path.clone());
        match (path.as_str(), self.0.vaults.lock().unwrap().clone()) {
            ("/v1/pass/vaults", Some(body)) => Ok(HttpReply { status: 200, body }),
            _ => Err(FetchError::Network {
                message: "offline".into(),
            }),
        }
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

fn item(title: &str) -> String {
    format!(
        r#"{{"type":"login","title":"{title}","fields":[],"urls":[],"notes":"","created":1,"updated":1}}"#
    )
}

fn title(json: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v["title"].as_str().unwrap().into()
}

#[test]
fn stored_item_reads_the_newest_live_item_of_a_reopened_offline_vault() {
    let st: Arc<dyn LocalStorage> = Arc::new(Mem::default());
    let net = Arc::new(Server::default());
    let fetch = || Arc::new(Fetch(net.clone())) as Arc<dyn HttpFetch>;
    let pw = "read-one-pw-1234".to_string();
    let s = PassSession::local_create(st.clone(), fetch(), pw.clone(), 1).unwrap();
    let vaults: serde_json::Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let vid = vaults[0]["id"].as_str().unwrap().to_string();
    let (a, b) = (new_id(), new_id());
    let rev = s.save_item(vid.clone(), a.clone(), item("old"), 0).unwrap();
    let gone = s
        .save_item(vid.clone(), b.clone(), item("gone"), 0)
        .unwrap();
    s.save_item(vid.clone(), a.clone(), item("new"), rev)
        .unwrap();
    s.delete_item(vid.clone(), b.clone(), gone).unwrap();

    // A second session, as the AutoFill extension opens it: nothing listed or pulled first.
    let t = PassSession::local_open_password(st, fetch(), pw).unwrap();
    let got = t.stored_item(vid.clone(), a.clone()).unwrap().unwrap();
    assert_eq!(title(&got), "new");
    assert!(t.stored_item(vid.clone(), b).unwrap().is_none(), "deleted");
    assert!(t.stored_item(vid.clone(), new_id()).unwrap().is_none());
    assert!(t.stored_item(new_id(), a.clone()).unwrap().is_none());
    t.lock();
    assert!(t.stored_item(vid, a).is_err(), "locked");
    assert!(net.paths.lock().unwrap().is_empty(), "no network");
}

#[test]
fn a_kept_wrapped_key_opens_one_item_without_the_network() {
    let net = Arc::new(Server::default());
    let fetch = || Arc::new(Fetch(net.clone())) as Arc<dyn HttpFetch>;
    let s = PassSession::with_master_key(fetch(), vec![7; 32]).unwrap();
    let (vid, iid) = (new_id(), new_id());
    // A vault as the server lists it: the wrapped key and the sealed name.
    let wrapped = s.new_local_vault(vid.clone()).unwrap();
    let envelope = s
        .seal_item(vid.clone(), iid.clone(), item("sealed"))
        .unwrap();
    assert_eq!(s.wrapped_vault_key(vid.clone()).unwrap(), None);
    let key = beebeeb_pass::api::b64(&wrapped);

    let t = PassSession::with_master_key(fetch(), vec![7; 32]).unwrap();
    assert!(t
        .open_item(vid.clone(), iid.clone(), envelope.clone())
        .is_err());
    let got = t
        .open_item_with_key(vid.clone(), key.clone(), iid.clone(), envelope.clone())
        .unwrap();
    assert_eq!(title(&got), "sealed");
    // The key is known now, as after a list; a lock drops it.
    t.open_item(vid.clone(), iid.clone(), envelope.clone())
        .unwrap();
    t.lock();
    let locked = t.open_item_with_key(vid.clone(), key.clone(), iid.clone(), envelope.clone());
    assert!(locked.is_err(), "locked");
    assert!(net.paths.lock().unwrap().is_empty(), "no network");

    // Another account, another item id: refused. An offline read stays an error, never an empty list.
    let other = PassSession::with_master_key(fetch(), vec![8; 32]).unwrap();
    let foreign = other.open_item_with_key(vid.clone(), key.clone(), iid.clone(), envelope.clone());
    assert!(foreign.is_err());
    let u = PassSession::with_master_key(fetch(), vec![7; 32]).unwrap();
    assert!(u
        .open_item_with_key(vid.clone(), key.clone(), new_id(), envelope.clone())
        .is_err());
    u.open_item_with_key(vid.clone(), key, iid.clone(), envelope)
        .unwrap();
    assert!(u.pull_items(vid.clone(), 0).is_err(), "offline is an error");
    assert!(u.stored_item(vid, iid).is_err(), "not a local session");
}

#[test]
fn wrapped_vault_key_is_the_listed_one() {
    let net = Arc::new(Server::default());
    let s = PassSession::with_master_key(Arc::new(Fetch(net.clone())), vec![7; 32]).unwrap();
    let maker = PassSession::with_master_key(Arc::new(Fetch(net.clone())), vec![7; 32]).unwrap();
    let created = maker.create_vault("Personal".into(), String::new());
    assert!(created.is_err(), "offline"); // the body is not needed: the row is built below
    let vid = new_id();
    let wrapped = maker.new_local_vault(vid.clone()).unwrap();
    let key = beebeeb_pass::api::b64(&wrapped);
    *net.vaults.lock().unwrap() = Some(r#"{"vaults":[]}"#.into());
    s.list_vaults().unwrap();
    assert_eq!(s.wrapped_vault_key(vid.clone()).unwrap(), None);
    let row = format!(
        r#"{{"v":1,"last_synced":0,"vaults":[{{"row":{{"id":"{vid}","role":"owner","wrapped_key":"{key}","encrypted_meta":"","revision":1}},"revision":1,"items":[]}}]}}"#
    );
    s.snapshot_load(row.into_bytes()).unwrap();
    assert_eq!(s.wrapped_vault_key(vid).unwrap(), Some(key));
}
