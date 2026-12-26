//! The Beebeeb Pass entry and the account password (Guus 12-22): one the person typed is never written, one Pass
//! generated is saved when the account is made, and one that is in the entry stays. The fake server runs core's own
//! OPAQUE server half and keeps the uploaded vaults.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use beebeeb_core::opaque_protocol as op;
use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

const EMAIL: &str = "anna@beebeeb.io";
const PW: &str = "a long fresh password 4711";
const USER: &str = "00000000-0000-4000-8000-000000000001";

fn b64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, v)| n | (*v as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unb64(v: &Value) -> Vec<u8> {
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    } as u32;
    let s = v.as_str().unwrap().trim_end_matches('=').as_bytes();
    let mut out = Vec::new();
    for c in s.chunks(4) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, v)| n | val(*v) << (18 - 6 * i));
        for i in 0..c.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    out
}

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

impl LocalStorage for Mem {
    fn folder(&self) -> Option<String> {
        None
    }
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
        let m = self.0.lock().unwrap();
        Ok(m.keys().filter(|k| k.starts_with(&p)).cloned().collect())
    }
}

#[derive(Default)]
struct Server {
    setup: Vec<u8>,
    /// Vault id to its row and its items (id to row).
    vaults: BTreeMap<String, (Value, BTreeMap<String, Value>)>,
}

impl Server {
    fn answer(&mut self, method: &str, path: &str, b: &Value) -> (u16, Value) {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let parts: Vec<&str> = path.trim_start_matches("/v1/").split('/').collect();
        match (method, parts.as_slice()) {
            (_, ["onboarding"]) => (
                200,
                json!({ "policy": {
                    "password": { "min_length": 12, "breach_check": { "endpoint": "/api/v1/auth/pwned-range/{prefix}", "fail_open": false } },
                    "email_code": { "length": 8, "ttl_seconds": 900, "resend_after_seconds": 60 },
                }}),
            ),
            (_, ["auth", "signup", "email-verify"]) => (200, json!({ "signup_ticket": "ticket" })),
            (_, ["opaque", "register-start"]) => {
                let m = op::server_registration_start(
                    &self.setup,
                    &unb64(&b["client_message"]),
                    EMAIL.as_bytes(),
                )
                .unwrap();
                (200, json!({ "server_message": b64(&m) }))
            }
            (_, ["opaque", "register-finish"]) => {
                (200, json!({ "session_token": "sess-1", "user_id": USER }))
            }
            (_, ["auth", "key-proof", "start"]) => {
                let mut point = [0u8; 32];
                point[0] = 9;
                (
                    200,
                    json!({ "session_id": USER, "account_id": USER, "nonce": b64(&[5; 32]), "server_public_key": b64(&point) }),
                )
            }
            (_, ["auth", "key-proof", "finish"]) => (200, json!({})),
            (_, ["auth", "me"]) => (200, json!({ "user_id": USER, "email": EMAIL })),
            ("GET", ["pass", "settings"]) => (200, json!({ "travel_mode": false })),
            ("GET", ["pass", "vaults"]) => {
                let rows: Vec<&Value> = self.vaults.values().map(|v| &v.0).collect();
                (200, json!({ "vaults": rows }))
            }
            ("POST", ["pass", "vaults"]) => {
                let row = json!({ "id": b["id"], "role": "owner", "wrapped_key": b["wrapped_key"],
                    "encrypted_meta": b["encrypted_meta"], "revision": 1 });
                let id = b["id"].as_str().unwrap().to_string();
                self.vaults.insert(id, (row, BTreeMap::new()));
                (200, json!({ "revision": 1 }))
            }
            ("GET", ["pass", "vaults", _, "members"]) => {
                (200, json!({ "members": [], "invites": [] }))
            }
            ("GET", ["pass", "vaults", v, "items"]) => {
                let since: u64 = query
                    .strip_prefix("since=")
                    .map_or(0, |s| s.parse().unwrap());
                let (row, items) = &self.vaults[*v];
                let rows: Vec<&Value> = items
                    .values()
                    .filter(|i| i["revision"].as_u64().unwrap() > since)
                    .collect();
                (200, json!({ "revision": row["revision"], "items": rows }))
            }
            ("PUT", ["pass", "vaults", v, "items", i]) => {
                let (row, items) = self.vaults.get_mut(*v).unwrap();
                let rev = row["revision"].as_u64().unwrap() + 1;
                row["revision"] = json!(rev);
                let item = json!({ "id": i, "revision": rev, "ciphertext": b["ciphertext"] });
                items.insert(i.to_string(), item);
                (200, json!({ "revision": rev }))
            }
            _ => (404, json!({ "error": "not_found" })),
        }
    }
}

struct Erase;

impl EraseGuard for Erase {
    fn may_erase(&self) -> bool {
        true
    }
}

struct Fetch(Mutex<Server>);

impl HttpFetch for Fetch {
    fn request(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        if p.contains("/pwned-range/") {
            return Ok(HttpReply {
                status: 200,
                body: "00000000000000000000000000000000001:1\n".into(),
            });
        }
        let b = b.map_or(Value::Null, |b| serde_json::from_str(&b).unwrap());
        let (status, body) = self.0.lock().unwrap().answer(&m, &p, &b);
        Ok(HttpReply {
            status,
            body: body.to_string(),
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
        p: String,
        _b: Option<Vec<u8>>,
        _c: Option<String>,
        _t: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Err(FetchError::Network {
            message: format!("unexpected bytes call {p}"),
        })
    }
}

/// A new offline vault and its 12 words.
fn vault() -> (Arc<PassSession>, String) {
    let server = Server {
        setup: op::create_server_setup(),
        ..Default::default()
    };
    let c = LocalCreate::begin().unwrap();
    let words = c.words().unwrap();
    c.acknowledge_saved().unwrap();
    let st = Arc::new(Mem::default());
    let s = c
        .finish(st, Arc::new(Fetch(Mutex::new(server))), PW.into(), 1)
        .unwrap();
    (s, words)
}

/// The one key entry of the session's vaults, by field name.
fn entry(s: &PassSession) -> BTreeMap<String, String> {
    let vaults: Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let mut found = Vec::new();
    for v in vaults.as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        let rows: Value = serde_json::from_str(&s.pull_items(id.into(), 0).unwrap()).unwrap();
        found.extend(
            rows["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["item"]["title"] == "Beebeeb Pass")
                .map(|r| r["item"]["fields"].clone()),
        );
    }
    assert_eq!(found.len(), 1, "one entry");
    let text = |v: &Value| v.as_str().unwrap().to_string();
    let fields = found[0].as_array().unwrap();
    fields
        .iter()
        .map(|f| (text(&f["name"]), text(&f["value"])))
        .collect()
}

fn holds_the_rest(e: &BTreeMap<String, String>, words: &str) {
    assert!(e["Master key"] == words, "the 12 words");
    assert_eq!(e["Email"], EMAIL);
    assert_eq!(e["API base"], "http://localhost/api");
    assert_eq!(e["User ID"], USER);
}

fn args() -> (String, String, String, String) {
    (
        EMAIL.into(),
        PW.into(),
        "12345678".into(),
        "http://localhost/api".into(),
    )
}

#[test]
fn a_typed_account_password_is_not_in_the_entry() {
    let (s, words) = vault();
    let (email, pw, code, base) = args();
    s.create_account(email, pw, code, base).unwrap();
    let e = entry(&s);
    holds_the_rest(&e, &words);
    assert!(!e.contains_key("Password"), "in the vault on the iPhone");

    s.upgrade_finalize(Arc::new(Erase)).unwrap(); // from here the session reads the account
    s.ensure_key_entry(None, None).unwrap();
    let e = entry(&s);
    holds_the_rest(&e, &words);
    assert!(!e.contains_key("Password"), "in the account");
}

#[test]
fn a_generated_account_password_is_in_the_entry_and_stays() {
    let (s, words) = vault();
    let (email, pw, code, base) = args();
    s.create_account_generated(email, pw, code, base).unwrap();
    s.upgrade_finalize(Arc::new(Erase)).unwrap();
    s.ensure_key_entry(None, None).unwrap(); // every later sign-in and unlock
    let e = entry(&s);
    holds_the_rest(&e, &words);
    assert!(e["Password"] == PW, "the generated password is saved");
}
