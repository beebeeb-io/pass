//! A ~980-item Credential Exchange import into an offline vault: every item the preview counts must be in
//! the vault afterwards (Guus's phone showed ~300 of 973). All data here is synthetic.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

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
    serde_json::to_vec(&json!({"version": {"major": 1, "minor": 0}, "exporterRpId": "example.org",
        "exporterDisplayName": "Test", "timestamp": 1_700_000_000,
        "accounts": [{"id": "AAAA", "username": "u", "email": "u@example.org", "collections": [], "items": items}]}))
    .unwrap()
}

#[test]
fn nine_hundred_eighty_item_cxf_import_lands_every_item() {
    let mut items = Vec::new();
    for i in 0..924 {
        items.push(login(i));
    }
    // Duplicates of title + username.
    for _ in 0..4 {
        items.push(login(7));
    }
    for i in 0..21 {
        items.push(note(i, if i < 3 { 20_000 } else { 200 }));
    }
    for i in 0..28 {
        items.push(card(i));
    }
    // 40 logins on *.beebeeb.io (own usernames) and 100 logins sharing one domain and one title.
    for i in 0..40 {
        let mut l = login(2000 + i);
        l["title"] = json!(format!("beebeeb {i}"));
        let u = [
            "https://admin.beebeeb.io/login",
            "app.beebeeb.io",
            "https://beebeeb.io",
            "http://x.beebeeb.io/a/b?q=1",
        ][i % 4];
        l["scope"] = json!({ "urls": [u] });
        items.push(l);
    }
    for i in 0..100 {
        let mut l = login(3000 + i);
        l["title"] = json!("shared.example.com");
        l["scope"] = json!({"urls": ["https://shared.example.com"]});
        items.push(l);
    }
    let total = items.len() as u64;
    let data = document(items);

    let p = import_preview("cxf".into(), data.clone(), None).unwrap();
    assert_eq!(p.total, total);

    let s = PassSession::local_create(
        Arc::new(Mem::default()),
        Arc::new(NoNet),
        "correct horse battery staple".into(),
        1,
    )
    .unwrap();
    let vaults: Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let vid = vaults[0]["id"].as_str().unwrap().to_string();
    let t = std::time::Instant::now();
    let out = s
        .import_commit(vid.clone(), "cxf".into(), data, None)
        .unwrap();
    eprintln!(
        "commit took {:?}: imported {} failed {:?}",
        t.elapsed(),
        out.imported,
        out.failed
            .iter()
            .take(3)
            .map(|f| f.reason.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!((out.imported, out.failed.len() as u64), (total, 0));

    let pulled: Value = serde_json::from_str(&s.pull_items(vid, 0).unwrap()).unwrap();
    let live = pulled["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| !i["deleted"].as_bool().unwrap_or(false))
        .count() as u64;
    assert_eq!(live, total);
    let all = pulled["items"].as_array().unwrap();
    let urls = |pat: &str| {
        all.iter()
            .filter(|i| i["item"]["urls"].to_string().contains(pat))
            .count()
    };
    assert_eq!(
        urls("beebeeb.io"),
        40,
        "every beebeeb.io login keeps its url"
    );
    assert_eq!(
        urls("shared.example.com"),
        100,
        "same-domain logins do not collapse"
    );
}
