//! Local session lock: a locked local session never sends HTTP; reserved/locked guards.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

impl LocalStorage for Mem {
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
        Ok(self
            .0
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect())
    }
    fn folder(&self) -> Option<String> {
        None
    }
}

struct Count(Arc<AtomicUsize>);

impl HttpFetch for Count {
    fn request(
        &self,
        _m: String,
        _p: String,
        _b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        self.0.fetch_add(1, Ordering::SeqCst);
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
        _h: HashMap<String, String>,
    ) -> Result<HttpReply, FetchError> {
        self.request(m, p, b, t)
    }
    fn request_bytes(
        &self,
        _m: String,
        _p: String,
        _b: Option<Vec<u8>>,
        _t: Option<String>,
        _c: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(FetchError::Network {
            message: "offline".into(),
        })
    }
}

fn local() -> (Arc<PassSession>, Arc<AtomicUsize>) {
    let n = Arc::new(AtomicUsize::new(0));
    let s = PassSession::local_create(
        Arc::new(Mem::default()),
        Arc::new(Count(n.clone())),
        "correct horse battery staple".into(),
        1,
    )
    .unwrap();
    (s, n)
}

#[test]
fn locked_local_session_makes_zero_http_calls() {
    let (s, n) = local();
    let vid = {
        let v: serde_json::Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
        v[0]["id"].as_str().unwrap().to_string()
    };
    s.lock();
    assert!(!s.is_unlocked());
    let _ = s.list_vaults();
    let _ = s.sync_vault(vid.clone());
    let _ = s.pull_items(vid, 0);
    assert_eq!(
        n.load(Ordering::SeqCst),
        0,
        "locked local session sent HTTP"
    );
}

#[test]
fn reserved_name_and_locked_guards() {
    let (s, _) = local();
    assert!(s.local_add_secret("password".into(), vec![1; 32]).is_err());
    s.local_add_secret("face".into(), vec![1; 32]).unwrap();
    s.lock();
    assert!(s.local_remove_secret("face".into()).is_err());
    assert!(s.local_mark_phrase_saved().is_err());
    assert!(!s.local_phrase_saved());
}
