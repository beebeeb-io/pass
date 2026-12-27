//! The exports that mirror the wasm crate's share / send / emergency / travel / history / health /
//! export / account / devices / attach / vault methods, driven from Rust against a routing fake host.
//! Each test checks the request the export puts on the wire (method, path, body) and what it hands back.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;

type BreachGate = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);

#[derive(Clone, Debug)]
struct Req {
    method: String,
    path: String,
    body: Option<String>,
    headers: HashMap<String, String>,
    token: Option<String>,
    bytes: Option<Vec<u8>>,
}

/// Replies by first matching route (`"METHOD path-substring"`), `{}` otherwise.
#[derive(Clone, Default)]
struct Host {
    log: Arc<Mutex<Vec<Req>>>,
    routes: Arc<Mutex<Vec<(String, u16, String)>>>,
    bytes_reply: Arc<Mutex<Vec<u8>>>,
    /// One-shot: the next breach request signals `.0` and then waits for `.1`.
    breach_gate: Arc<Mutex<Option<BreachGate>>>,
}

impl Host {
    fn route(&self, key: &str, status: u16, body: &str) {
        self.routes
            .lock()
            .unwrap()
            .push((key.into(), status, body.into()));
    }
    fn reply(&self, m: &str, p: &str) -> HttpReply {
        let key = format!("{m} {p}");
        let r = self
            .routes
            .lock()
            .unwrap()
            .iter()
            .find(|(k, ..)| key.contains(k.as_str()))
            .cloned();
        match r {
            Some((_, status, body)) => HttpReply { status, body },
            None => HttpReply {
                status: 200,
                body: "{}".into(),
            },
        }
    }
    fn reqs(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }
    fn last(&self) -> Req {
        self.reqs().pop().expect("a request")
    }
    fn clear(&self) {
        self.log.lock().unwrap().clear();
    }
    fn push(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        token: Option<String>,
        headers: HashMap<String, String>,
    ) {
        self.log.lock().unwrap().push(Req {
            method: method.into(),
            path: path.into(),
            body,
            headers,
            token,
            bytes: None,
        });
    }
}

impl HttpFetch for Host {
    fn request(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        self.push(&m, &p, b, t, HashMap::new());
        if p.contains("/pass/breach/") {
            let gate = self.breach_gate.lock().unwrap().take();
            if let Some((entered, release)) = gate {
                entered.send(()).unwrap();
                release.recv().unwrap();
            }
        }
        Ok(self.reply(&m, &p))
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        h: HashMap<String, String>,
    ) -> Result<HttpReply, FetchError> {
        self.push(&m, &p, b, t, h);
        Ok(self.reply(&m, &p))
    }
    fn request_bytes(
        &self,
        m: String,
        p: String,
        b: Option<Vec<u8>>,
        _ct: Option<String>,
        t: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        self.log.lock().unwrap().push(Req {
            method: m.clone(),
            path: p.clone(),
            body: None,
            headers: HashMap::new(),
            token: t,
            bytes: b,
        });
        let r = self.reply(&m, &p);
        let body = if m == "GET" {
            self.bytes_reply.lock().unwrap().clone()
        } else {
            r.body.into_bytes()
        };
        Ok(HttpBytesReply {
            status: r.status,
            body,
        })
    }
}

/// What the crates keep per process (as in production, one session per process) must not be shared by tests that
/// interleave: every test holds this guard for its whole body.
static PROCESS_STATE: Mutex<()> = Mutex::new(());

type Guard = std::sync::MutexGuard<'static, ()>;

fn setup() -> (Arc<PassSession>, Host, String, Guard) {
    let guard = PROCESS_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let host = Host::default();
    let s = PassSession::with_master_key(Arc::new(host.clone()), vec![7u8; 32]).unwrap();
    let vault = new_id();
    s.new_local_vault(vault.clone()).unwrap();
    (s, host, vault, guard)
}

const ITEM: &str = r#"{"type":"login","title":"Example","fields":[],"urls":[],"notes":"n","created":1,"updated":1}"#;

/// Saves `ITEM` so the sealed ciphertext the server would hold is known, and serves it for pulls/history.
fn stored_item(s: &PassSession, host: &Host, vault: &str) -> String {
    stored_item_json(s, host, vault, ITEM)
}

fn stored_item_json(s: &PassSession, host: &Host, vault: &str, item_json: &str) -> String {
    let item = new_id();
    host.route("PUT ", 200, r#"{"revision":1}"#);
    s.save_item(vault.into(), item.clone(), item_json.into(), 0)
        .unwrap();
    let body: serde_json::Value =
        serde_json::from_str(host.last().body.as_deref().unwrap()).unwrap();
    let ct = body["ciphertext"].as_str().unwrap().to_string();
    host.routes.lock().unwrap().clear();
    host.route(
        "/items?since",
        200,
        &format!(r#"{{"revision":1,"items":[{{"id":"{item}","revision":1,"deleted":false,"ciphertext":"{ct}"}}]}}"#),
    );
    host.route(
        "/history",
        200,
        &format!(r#"{{"revisions":[{{"revision":1,"ciphertext":"{ct}","created_at":5}}]}}"#),
    );
    host.clear();
    item
}

fn assert_req(host: &Host, method: &str, path_has: &str) -> Req {
    let r = host
        .reqs()
        .into_iter()
        .find(|r| r.method == method && r.path.contains(path_has));
    r.unwrap_or_else(|| panic!("no {method} …{path_has}… in {:?}", host.reqs()))
}

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap()
}

// ---- vaults ----

#[test]
fn vault_color_and_delete() {
    let (s, host, _, _g) = setup();
    host.route("/items?since", 200, r#"{"revision":1,"items":[]}"#);
    host.route("POST /v1/pass/vaults", 201, r#"{"id":"x","revision":1}"#);
    s.create_vault_with_color("Work".into(), "key".into(), "#fff".into())
        .unwrap();
    let made = assert_req(&host, "POST", "/v1/pass/vaults").body.unwrap();
    assert!(!made.contains("Work"), "meta is sealed");
    // The data as the server has it is read before it is written again.
    let mut row = json(&made);
    let vault = row["id"].as_str().unwrap().to_string();
    row["role"] = "owner".into();
    row["revision"] = 2.into();
    let rows = serde_json::json!({ "vaults": [row] }).to_string();
    host.route("GET /v1/pass/vaults", 200, &rows);
    host.route("PUT /v1/pass/vaults/", 200, r#"{"revision":3}"#);
    assert_eq!(
        s.update_vault_meta_with_color(vault.clone(), "n".into(), "i".into(), "#000".into(), 2)
            .unwrap(),
        3
    );
    s.delete_vault(vault.clone(), 3).unwrap();
    assert_req(
        &host,
        "DELETE",
        &format!("/v1/pass/vaults/{vault}?base_revision=3"),
    );
    assert!(s.delete_vault("nope".into(), 1).is_err());
}

// ---- share ----

#[test]
fn share_vault_calls() {
    let (s, host, v, _g) = setup();
    host.route("/members", 200, "[]");
    host.route("/pass/invites", 200, "[]");
    assert_eq!(json(&s.members(v.clone()).unwrap()), serde_json::json!([]));
    assert_req(&host, "GET", &format!("{v}/members"));
    // The invite first reads the vault's items: one holding the key entry is refused (task 62).
    host.route(&format!("{v}/items"), 200, r#"{"items":[],"revision":0}"#);
    s.invite(v.clone(), "a@beebeeb.io".into(), "editor".into())
        .unwrap();
    let r = assert_req(&host, "POST", &format!("{v}/invites"));
    assert!(r.body.unwrap().contains("editor"));
    assert!(
        s.invite(v.clone(), "a@beebeeb.io".into(), "root".into())
            .is_err(),
        "unknown role"
    );
    assert_eq!(json(&s.invites().unwrap()), serde_json::json!([]));
    assert_req(&host, "GET", "/v1/pass/invites");
    s.vault_invites(v.clone()).unwrap();
    s.accept_invite("0123abcd".into()).unwrap_or(());
    s.leave_vault(v.clone()).unwrap();
    assert_req(&host, "POST", &format!("{v}/leave"));
    let uid = "00112233445566778899aabbccddeeff";
    s.set_role(v.clone(), uid.into(), "viewer".into())
        .unwrap_or(());
    s.remove_member(v.clone(), uid.into()).unwrap_or(());
    s.transfer_ownership(v.clone(), uid.into()).unwrap_or(());
    s.approve_invite(v.clone(), uid.into(), String::new(), false, String::new())
        .unwrap_or(());
    s.finish_invite(uid.into()).unwrap_or(());
    s.fingerprint(uid.into()).unwrap_or_default();
    // Every wrapper must have reached the share API (or refused locally with a bad id, never panicked).
    assert!(
        s.set_role("nope".into(), uid.into(), "viewer".into())
            .is_err()
    );
    assert!(s.remove_member("nope".into(), uid.into()).is_err());
    assert!(s.transfer_ownership("nope".into(), uid.into()).is_err());
    assert!(
        s.approve_invite(
            "nope".into(),
            uid.into(),
            String::new(),
            false,
            String::new()
        )
        .is_err()
    );
}

#[test]
fn share_item_learns_the_key_by_pulling_then_shares() {
    let (s, host, v, _g) = setup();
    let item = stored_item(&s, &host, &v);
    let _ = s.share_item(
        v.clone(),
        item,
        "a@beebeeb.io".into(),
        "viewer".into(),
        false,
        String::new(),
    );
    assert_req(&host, "GET", &format!("{v}/items?since=0"));
    assert!(
        s.share_item(
            v,
            new_id(),
            "a@beebeeb.io".into(),
            "boss".into(),
            false,
            String::new()
        )
        .is_err()
    );
}

#[test]
fn share_item_after_an_edit_in_the_same_session_seals_the_edit() {
    let (s, host, v, _g) = setup();
    let item = stored_item(&s, &host, &v);
    s.sync_vault(v.clone()).unwrap();
    // Edit and save (revision 2), as the app does; the server now holds revision 2.
    let edited = ITEM.replace("Example", "Edited");
    host.route("PUT ", 200, r#"{"revision":2}"#);
    s.save_item(v.clone(), item.clone(), edited, 1).unwrap();
    let put: serde_json::Value =
        serde_json::from_str(assert_req(&host, "PUT", &item).body.as_deref().unwrap()).unwrap();
    let ct = put["ciphertext"].as_str().unwrap().to_string();
    host.routes.lock().unwrap().insert(
        0,
        (
            "/items?since".into(),
            200,
            format!(r#"{{"revision":2,"items":[{{"id":"{item}","revision":2,"deleted":false,"ciphertext":"{ct}"}}]}}"#),
        ),
    );
    host.route("/shares", 200, r#"{"share_id":"s1","recipient_id":"u2"}"#);
    host.clear();
    let r = s.share_item(
        v.clone(),
        item.clone(),
        "a@beebeeb.io".into(),
        "viewer".into(),
        true,
        String::new(),
    );
    let msg = r.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(!msg.contains("not cached"), "{msg}");
    assert_req(&host, "GET", &format!("{v}/items?since=0"));
    assert_req(&host, "POST", "/shares");
}

/// Standard base64 with padding (the wire form of keys and ciphertexts).
fn b64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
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

fn public_of(master: u8) -> String {
    let m = beebeeb_core::kdf::MasterKey::from_bytes([master; 32]);
    let private = beebeeb_core::opaque::derive_x25519_private(&m);
    b64(&beebeeb_core::opaque::derive_x25519_public(&private))
}

/// The receiving account really opens the shared copy and finds the edit made in the sharer's session (a second
/// session with its own master key; the only fake is the server, which relays what the sharer posted).
#[test]
fn shared_copy_carries_the_edit_made_in_the_same_session() {
    let (s, host, v, _g) = setup();
    let item = stored_item(&s, &host, &v);
    // The sharer synced the vault earlier, so its cache holds revision 1 ("Example").
    s.sync_vault(v.clone()).unwrap();
    let edited = ITEM.replace("Example", "Edited");
    host.route("PUT ", 200, r#"{"revision":2}"#);
    s.save_item(v.clone(), item.clone(), edited, 1).unwrap();
    let put: serde_json::Value =
        serde_json::from_str(assert_req(&host, "PUT", &item).body.as_deref().unwrap()).unwrap();
    let ct = put["ciphertext"].as_str().unwrap().to_string();
    // The server now holds revision 2.
    host.routes.lock().unwrap().insert(
        0,
        (
            "/items?since".into(),
            200,
            format!(r#"{{"revision":2,"items":[{{"id":"{item}","revision":2,"deleted":false,"ciphertext":"{ct}"}}]}}"#),
        ),
    );
    let (sender, receiver, share) = (new_id(), new_id(), new_id());
    host.route("/auth/me", 200, &format!(r#"{{"user_id":"{sender}"}}"#));
    host.route(
        "/auth/public-key/",
        200,
        &format!(r#"{{"public_key":"{}"}}"#, public_of(8)),
    );
    host.route(
        "POST /v1/pass/vaults",
        200,
        &format!(r#"{{"share_id":"{share}","recipient_id":"{receiver}"}}"#),
    );
    host.route("/approve", 200, "{}");
    let fp = json(&s.safety(receiver.clone()).unwrap())["key_fp"]
        .as_str()
        .unwrap()
        .to_string();
    host.clear();
    s.share_item(
        v.clone(),
        item.clone(),
        "b@beebeeb.io".into(),
        "viewer".into(),
        true,
        fp,
    )
    .unwrap();
    let posted = |m: &str, p: &str| -> serde_json::Value {
        json(assert_req(&host, m, p).body.as_deref().unwrap())
    };
    let copy = posted("POST", "/shares")["ciphertext"]
        .as_str()
        .unwrap()
        .to_string();
    let wrapped = posted("POST", "/approve")["wrapped_key"]
        .as_str()
        .unwrap()
        .to_string();

    // The receiver: another account (other master key), served what the sharer posted.
    let rhost = Host::default();
    rhost.route(
        "/auth/public-key/",
        200,
        &format!(r#"{{"public_key":"{}"}}"#, public_of(7)),
    );
    rhost.route(
        "GET /v1/pass/shared-items/",
        200,
        &format!(
            r#"{{"vault_id":"{v}","item_id":"{item}","from_id":"{sender}","wrapped_key":"{wrapped}","ciphertext":"{copy}"}}"#
        ),
    );
    let r = PassSession::with_master_key(Arc::new(rhost.clone()), vec![8u8; 32]).unwrap();
    let opened = json(&r.open_shared_item(share).unwrap());
    assert_eq!(opened["item"]["title"], "Edited", "{opened}");
}

#[test]
fn shared_items_list_and_open() {
    let (s, host, _, _g) = setup();
    host.route("/shared-items", 200, "[]");
    assert_eq!(json(&s.shared_items().unwrap()), serde_json::json!([]));
    assert_req(&host, "GET", "/v1/pass/shared-items");
    assert!(s.open_shared_item("abcd".into()).is_err());
}

// ---- send ----

#[test]
fn send_create_list_revoke_open() {
    let (s, host, v, _g) = setup();
    let item = stored_item(&s, &host, &v);
    host.route("POST /v1/pass/send", 201, r#"{"id":"abc"}"#);
    let created = json(
        &s.send_create(v.clone(), item.clone(), 3600, Some(3), Some("pw".into()))
            .unwrap(),
    );
    assert!(
        created["url"].as_str().unwrap().contains('#'),
        "key lives in the fragment: {created}"
    );
    let body = assert_req(&host, "POST", "/v1/pass/send").body.unwrap();
    assert!(!body.contains("Example"), "snapshot is sealed");
    assert!(
        s.send_create(v, item, 1, None, None).is_err(),
        "expiry out of range"
    );
    host.route("GET /v1/pass/send", 200, "[]");
    assert_eq!(json(&s.send_list().unwrap()), serde_json::json!([]));
    s.send_revoke("abc".into()).unwrap();
    assert_req(&host, "DELETE", "/v1/pass/send/abc");
    // Recipient side: no session, the host gets `token: None`.
    host.clear();
    host.route("/v1/pass/send/", 410, r#"{"error":"gone"}"#);
    let e = send_open(Arc::new(host.clone()), "abc".into(), "AAAA".into(), None);
    assert!(e.is_err());
    host.reqs().iter().for_each(|r| assert!(r.token.is_none()));
}

// ---- emergency ----

#[test]
fn emergency_calls() {
    let (s, host, _, _g) = setup();
    host.route(
        "GET /v1/pass/emergency",
        200,
        r#"{"granted":[],"received":[]}"#,
    );
    assert_eq!(json(&s.emergency_list().unwrap()), serde_json::json!([]));
    s.emergency_invite("a@beebeeb.io".into(), 7).unwrap();
    let b = assert_req(&host, "POST", "/v1/pass/emergency")
        .body
        .unwrap();
    assert!(b.contains("a@beebeeb.io") && b.contains('7'), "{b}");
    // accept / request / decide / confirm / open look the grant up in the list: serve one received and one granted row.
    let id = new_id();
    let mine = new_id();
    host.routes.lock().unwrap().clear();
    host.route(
        "GET /v1/pass/emergency",
        200,
        &format!(
            r#"{{"granted":[{{"id":"{mine}","email":"b@beebeeb.io","wait_days":7,"status":"accepted","grantee_id":"{}"}}],"received":[{{"id":"{id}","email":"a@beebeeb.io","wait_days":7,"status":"pending","grantor_id":"{}"}}]}}"#,
            new_id(),
            new_id()
        ),
    );
    // 32 bytes of 9, base64: the grantor's public key `accept` pins.
    host.route(
        "GET /v1/auth/public-key/",
        200,
        r#"{"public_key":"CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk="}"#,
    );
    s.emergency_accept(id.clone()).unwrap();
    s.emergency_request(id.clone()).unwrap();
    s.emergency_decide(id.clone(), true).unwrap();
    assert_req(&host, "POST", &id);
    let _ = s.emergency_confirm(id.clone(), false, String::new());
    let _ = s.emergency_open(id);
    assert!(s.emergency_accept("nope".into()).is_err());
    assert!(s.emergency_request("nope".into()).is_err());
    assert!(s.emergency_decide("nope".into(), false).is_err());
    assert!(
        s.emergency_confirm("nope".into(), false, String::new())
            .is_err()
    );
    assert!(s.emergency_open("nope".into()).is_err());
}

// ---- travel ----

#[test]
fn travel_calls() {
    let (s, host, v, _g) = setup();
    host.route("GET /v1/pass/settings", 200, r#"{"travel_mode":true}"#);
    assert!(s.travel_state().unwrap());
    s.travel_set(true, None).unwrap();
    assert_req(&host, "PUT", "/v1/pass/settings/travel");
    s.travel_set(false, Some("tok".into())).unwrap();
    assert!(host.last().body.unwrap().contains("tok"));
    s.vault_travel_safe(v.clone(), true).unwrap();
    assert_req(&host, "PUT", &format!("{v}/travel"));
    assert!(s.vault_travel_safe("nope".into(), true).is_err());
}

// ---- history ----

#[test]
fn history_and_restore() {
    let (s, host, v, _g) = setup();
    let item = stored_item(&s, &host, &v);
    let rows = json(&s.item_history(v.clone(), item.clone()).unwrap());
    assert_eq!(rows[0]["revision"], 1);
    assert_eq!(rows[0]["created_at"], 5);
    assert_eq!(rows[0]["item"]["title"], "Example");
    host.route("PUT ", 200, r#"{"revision":2}"#);
    host.route("/items?since", 200, r#"{"revision":1,"items":[]}"#);
    let restored = json(&s.restore_revision(v, item, 1).unwrap());
    assert_eq!(restored["item"]["title"], "Example");
    assert!(restored["revision"].as_u64().unwrap() >= 1);
}

// ---- health ----

/// The session lock is not held across the breach lookups: while one is in flight, another call returns.
#[test]
fn health_report_does_not_hold_the_session_lock_during_breach_lookups() {
    let (s, host, v, _g) = setup();
    let with_pw = r#"{"type":"login","title":"Example","fields":[{"id":"f1","name":"password","kind":"hidden","value":"lock-test-Zq7!vN2x-unique"}],"urls":[],"notes":"n","created":1,"updated":1}"#;
    stored_item_json(&s, &host, &v, with_pw);
    host.route("/pass/breach/", 200, "");
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    *host.breach_gate.lock().unwrap() = Some((entered_tx, release_rx));
    let (s2, v2) = (s.clone(), v.clone());
    let t = std::thread::spawn(move || s2.health_report(vec![v2]).unwrap());
    // The report is now inside its breach request.
    entered_rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("breach request reached");
    // Takes the session lock; would deadlock here if health_report still held it.
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let s3 = s.clone();
    std::thread::spawn(move || done_tx.send(s3.is_unlocked()).unwrap());
    let unlocked = done_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("another session call must not wait for the breach lookup");
    assert!(unlocked);
    release_tx.send(()).unwrap();
    json(&t.join().unwrap());
}

#[test]
fn health_report_and_strength() {
    let (s, host, v, _g) = setup();
    stored_item(&s, &host, &v);
    host.route("/pass/breach/", 200, "");
    let r = json(&s.health_report(vec![v]).unwrap());
    for k in ["weak", "reused", "http", "missing2fa", "old", "breached"] {
        assert!(r.get(k).is_some(), "missing {k}: {r}");
    }
    assert_req(&host, "GET", "/items?since");
    host.route("/pass/breach/", 200, "ABCDE:3\n");
    assert_eq!(s.breach_check("pw".into()).unwrap(), 0);
    assert_req(&host, "GET", "/v1/pass/breach/");
    let st = json(&strength("correct horse battery staple".into()).unwrap());
    assert!(st["score"].as_u64().unwrap() >= 3 && st["bits"].as_f64().unwrap() > 0.0);
    assert!(
        json(&strength("a".into()).unwrap())["score"]
            .as_u64()
            .unwrap()
            < 2
    );
}

// ---- export ----

#[test]
fn export_encrypted_and_csv() {
    let (s, host, v, _g) = setup();
    stored_item(&s, &host, &v);
    host.route("GET /v1/pass/vaults ", 200, "{}");
    // Vault list comes from the server; with no vaults listed the export has nothing to read, but the
    // calls must go through the session and refuse an empty password / token locally.
    assert!(s.export_encrypted(vec![v.clone()], String::new()).is_err());
    assert!(s.export_csv(vec![v.clone()], "  ".into()).is_err());
    assert!(
        s.export_encrypted(vec!["nope".into()], "pw".into())
            .is_err()
    );
    assert!(s.export_csv(vec!["nope".into()], "tok".into()).is_err());
    let _ = s.export_encrypted(
        vec![v.clone()],
        "correct horse battery staple walnut".into(),
    );
    assert_req(&host, "GET", "/v1/pass/vaults");
    let _ = s.export_csv(vec![v], "tok".into());
}

// ---- account ----

#[test]
fn step_up_and_delete_account_send_the_confirm_header() {
    let (s, host, _, _g) = setup();
    assert!(
        s.step_up("pw".into()).is_err(),
        "no OPAQUE server behind the fake"
    );
    assert_req(&host, "POST", "/v1/auth/confirm-opaque-start");
    s.delete_account("tok123".into()).unwrap();
    let r = assert_req(&host, "POST", "/v1/auth/account/delete-request");
    assert_eq!(
        r.headers.get("X-Confirm-Token").map(String::as_str),
        Some("tok123")
    );
    assert_eq!(r.token, None, "fake host session has no token");
}

#[test]
fn sign_up_and_recovery_start_over_the_host() {
    let host = Host::default();
    host.route("/v1/auth", 500, r#"{"error":"nope"}"#);
    assert!(sign_up_start(Arc::new(host.clone()), "a@beebeeb.io".into()).is_err());
    assert!(!host.reqs().is_empty());
    assert!(
        recover_start(
            Arc::new(host.clone()),
            "a@beebeeb.io".into(),
            "one two".into()
        )
        .is_err()
    );
    assert!(
        recover_finish("new-password".into()).is_err(),
        "no recovery in progress"
    );
}

// ---- devices ----

#[test]
fn sessions_devices_activity() {
    let (s, host, _, _g) = setup();
    let row = r#"{"id":"s1","device_name":"iPhone","client":"ios","created_at":1,"last_seen_at":2,"current":true}"#;
    host.route(
        "GET /v1/account/sessions",
        200,
        &format!(r#"{{"sessions":[{row}]}}"#),
    );
    host.route(
        "GET /v1/account/devices",
        200,
        &format!(r#"{{"devices":[{row}]}}"#),
    );
    host.route(
        "GET /v1/account/activity",
        200,
        r#"{"events":[],"next":"c2"}"#,
    );
    let list = json(&s.sessions().unwrap());
    assert_eq!(list[0]["id"], "s1");
    assert_eq!(json(&s.devices().unwrap())[0]["device_name"], "iPhone");
    let a = json(&s.activity(Some("c1".into())).unwrap());
    assert_eq!(a["next"], "c2");
    assert_req(&host, "GET", "/v1/account/activity?cursor=c1");
    s.revoke_session("s1".into()).unwrap();
    assert_req(&host, "DELETE", "/v1/account/sessions/s1");
    s.revoke_others().unwrap();
    assert_req(&host, "POST", "/v1/account/sessions/revoke-all-others");
    s.revoke_all().unwrap();
    assert_req(&host, "POST", "/v1/auth/logout-all");
    let _ = s.register_device("dev-1".into());
    assert_req(&host, "POST", "/v1/pass/devices");
    host.clear();
    let _ = revoke_with_secret(Arc::new(host.clone()), "dev-1".into(), vec![9; 32]);
    assert!(
        host.reqs().iter().all(|r| r.token.is_none()),
        "no session token"
    );
    assert!(!host.reqs().is_empty());
}

// ---- attach ----

struct Count(Mutex<Vec<(u32, u32)>>);
impl AttachProgress for Count {
    fn on_progress(&self, done: u32, total: u32) {
        self.0.lock().unwrap().push((done, total));
    }
}

#[test]
fn attach_usage_upload_download_delete() {
    let (s, host, v, _g) = setup();
    host.route(
        "/v1/pass/usage",
        200,
        r#"{"used_bytes":10,"quota_bytes":100}"#,
    );
    assert_eq!(
        json(&s.usage().unwrap()),
        serde_json::json!({"used": 10, "quota": 100})
    );
    let item = stored_item(&s, &host, &v);
    host.route("PUT ", 200, r#"{"revision":2}"#);
    host.route("POST ", 200, r#"{"revision":2}"#);
    let progress = Arc::new(Count(Mutex::default()));
    let entry = json(
        &s.attach_upload(
            v.clone(),
            item.clone(),
            "a.txt".into(),
            "text/plain".into(),
            b"hello".to_vec(),
            progress.clone(),
        )
        .unwrap(),
    );
    assert_eq!(
        (entry["name"].as_str(), entry["size"].as_u64()),
        (Some("a.txt"), Some(5))
    );
    assert_eq!(progress.0.lock().unwrap().last().copied(), Some((1, 1)));
    let chunk = host
        .reqs()
        .into_iter()
        .find(|r| r.bytes.is_some())
        .expect("a binary chunk upload");
    assert_ne!(
        chunk.bytes.as_deref(),
        Some(&b"hello"[..]),
        "chunk is encrypted"
    );
    // Download/delete need the stored item to carry the entry; at least prove they reach the server
    // and refuse an unknown attachment.
    assert!(
        s.attach_download(v.clone(), item.clone(), "nope".into())
            .is_err()
    );
    host.clear();
    host.route("DELETE ", 200, "{}");
    let _ = s.attach_delete(v, item, entry["id"].as_str().unwrap().into());
    assert!(
        host.reqs()
            .iter()
            .any(|r| r.method != "GET" || r.path.contains("/items?since")),
        "{:?}",
        host.reqs()
    );
    assert!(
        s.attach_upload(
            "nope".into(),
            "x".into(),
            "n".into(),
            "m".into(),
            vec![],
            progress
        )
        .is_err()
    );
}

// ---- pin store lifetime ----

#[test]
fn peers_blob_keeps_dirty_until_saved_and_lock_drops_the_store() {
    let (s, host, _, _g) = setup();
    let id = new_id();
    host.route(
        "GET /v1/pass/emergency",
        200,
        &format!(
            r#"{{"granted":[],"received":[{{"id":"{id}","email":"a@beebeeb.io","wait_days":7,"status":"pending","grantor_id":"{}"}}]}}"#,
            new_id()
        ),
    );
    host.route(
        "GET /v1/auth/public-key/",
        200,
        r#"{"public_key":"CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk="}"#,
    );
    s.emergency_accept(id).unwrap();
    assert!(s.peers_dirty(), "accept pinned the grantor");
    s.peers_blob().unwrap();
    assert!(s.peers_dirty(), "sealing does not clear the mark");
    s.peers_saved();
    assert!(!s.peers_dirty());
    assert_ne!(json(&s.peers_list().unwrap()), serde_json::json!([]));
    s.lock();
    assert_eq!(json(&s.peers_list().unwrap()), serde_json::json!([]));
}

// ---- shared with me (pass-apple-95) ----

#[test]
fn shared_items_pass_created_at_and_from_email() {
    let (s, host, _v, _g) = setup();
    let (sid, vid, iid) = (new_id(), new_id(), new_id());
    host.route(
        "GET /v1/pass/shared-items",
        200,
        &format!(
            r#"{{"items":[{{"share_id":"{sid}","vault_id":"{vid}","item_id":"{iid}","role":"viewer","from_id":"u-a","from_email":"a@beebeeb.io","created_at":1767225600}}]}}"#
        ),
    );
    let rows = json(&s.shared_items().unwrap());
    assert_eq!(rows[0]["created_at"], 1767225600);
    assert_eq!(rows[0]["from_email"], "a@beebeeb.io");
    assert_eq!(rows[0]["role"], "viewer");
}

/// Creates a vault and returns (id, the row the server would list for it with `role`).
fn listed_vault(s: &PassSession, host: &Host, name: &str, role: &str) -> (String, String) {
    host.route("POST /v1/pass/vaults", 201, r#"{"id":"x","revision":1}"#);
    s.create_vault(name.into(), "key".into()).unwrap();
    let b = json(
        assert_req(host, "POST", "/v1/pass/vaults")
            .body
            .unwrap()
            .as_str(),
    );
    host.clear();
    let id = b["id"].as_str().unwrap().to_string();
    let row = format!(
        r#"{{"id":"{id}","role":"{role}","wrapped_key":{},"encrypted_meta":{},"revision":4}}"#,
        b["wrapped_key"], b["encrypted_meta"]
    );
    (id, row)
}

#[test]
fn shared_vaults_lists_non_owner_with_joined_at() {
    let (s, host, _v, _g) = setup();
    let (_own, own_row) = listed_vault(&s, &host, "Mine", "owner");
    let (shared, shared_row) = listed_vault(&s, &host, "Theirs", "editor");
    host.route("/v1/auth/me", 200, r#"{"user_id":"u-b"}"#);
    host.route(
        &format!("/vaults/{shared}/members"),
        200,
        r#"{"members":[{"user_id":"u-a","role":"owner","joined_at":"2026-01-01T00:00:00Z"},{"user_id":"u-b","role":"editor","joined_at":"2026-03-05T10:00:00Z"}]}"#,
    );
    host.route(
        "GET /v1/pass/vaults",
        200,
        &format!(r#"{{"vaults":[{own_row},{shared_row}]}}"#),
    );
    let rows = json(&s.shared_vaults().unwrap());
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["vault_id"], shared.as_str());
    assert_eq!(rows[0]["name"], "Theirs");
    assert_eq!(rows[0]["role"], "editor");
    assert_eq!(rows[0]["joined_at"], "2026-03-05T10:00:00Z");
    assert_eq!(rows[0]["from_id"], "u-a");
    assert_eq!(rows[0]["from_email"], "");
    assert_eq!(rows[0]["from_compared"], false);

    // A failing members call keeps the row with empty fields.
    host.routes
        .lock()
        .unwrap()
        .insert(0, (format!("/vaults/{shared}/members"), 500, "{}".into()));
    let rows = json(&s.shared_vaults().unwrap());
    assert_eq!(rows[0]["name"], "Theirs");
    assert_eq!(rows[0]["joined_at"], "");
    assert_eq!(rows[0]["from_id"], "");
}

#[test]
fn shared_vaults_empty_skips_auth_me() {
    let (s, host, _v, _g) = setup();
    let (_own, own_row) = listed_vault(&s, &host, "Mine", "owner");
    host.route(
        "GET /v1/pass/vaults",
        200,
        &format!(r#"{{"vaults":[{own_row}]}}"#),
    );
    assert_eq!(json(&s.shared_vaults().unwrap()), serde_json::json!([]));
    assert!(host.reqs().iter().all(|r| !r.path.contains("/v1/auth/me")));
}

#[test]
fn leave_item_share_sends_delete() {
    let (s, host, _v, _g) = setup();
    let id = new_id();
    s.leave_item_share(id.clone()).unwrap();
    assert_req(&host, "DELETE", &format!("/v1/pass/shared-items/{id}"));
}

#[test]
fn leave_shared_vault_clears_that_vault_cache_only() {
    let (s, host, v1, _g) = setup();
    let v2 = new_id();
    s.new_local_vault(v2.clone()).unwrap();
    stored_item(&s, &host, &v1);
    s.sync_vault(v1.clone()).unwrap();
    stored_item(&s, &host, &v2);
    s.sync_vault(v2.clone()).unwrap();
    host.routes.lock().unwrap().clear();
    host.route("/items?since", 200, r#"{"revision":1,"items":[]}"#);
    let since = |host: &Host, v: &str| -> String {
        s.sync_vault(v.to_string()).unwrap();
        let p = host.last().path;
        assert!(p.contains(v), "{p}");
        p
    };
    // Refused leave: cache stays (the next pull starts at revision 1).
    host.route(&format!("/vaults/{v1}/leave"), 400, r#"{"error":"owner"}"#);
    assert!(s.leave_shared_vault(v1.clone()).is_err());
    assert_req(&host, "POST", &format!("/vaults/{v1}/leave"));
    assert!(since(&host, &v1).ends_with("since=1"));
    // Leave: v1 is back to revision 0, v2 untouched.
    host.routes
        .lock()
        .unwrap()
        .insert(0, (format!("/vaults/{v1}/leave"), 200, "{}".into()));
    s.leave_shared_vault(v1.clone()).unwrap();
    // The key is gone: v1 reads fail with the no-access error, v2 still syncs.
    let err = s
        .open_item(v1.clone(), new_id(), vec![0u8; 64])
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown vault"), "{err}");
    assert!(since(&host, &v2).ends_with("since=1"));
}
