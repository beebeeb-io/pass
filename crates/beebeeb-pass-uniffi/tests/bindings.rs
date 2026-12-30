//! Binding-surface tests: the exported API driven from Rust with a fake host HTTP callback.

use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;

type Log = Arc<Mutex<Vec<(String, String, Option<String>)>>>;

/// Replies with a fixed status/body to every request and records what the host would have sent.
struct Fake {
    status: u16,
    body: String,
    log: Log,
}

/// A valid `POST .../items/bulk` reply for `req`: every entry created at revision 1.
fn bulk_reply(req: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(req).unwrap_or_default();
    let results: Vec<serde_json::Value> = v["items"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| serde_json::json!({"id": e["id"], "status": "created", "revision": 1}))
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({"revision": 1, "results": results}).to_string()
}

impl HttpFetch for Fake {
    fn request(
        &self,
        method: String,
        path: String,
        body: Option<String>,
        _token: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        // A bulk write answers per item, in request order: echo the ids back as created.
        let bulk = (self.status == 200 && method == "POST" && path.ends_with("/items/bulk"))
            .then(|| bulk_reply(body.as_deref().unwrap_or("{}")));
        self.log.lock().unwrap().push((method, path, body));
        Ok(HttpReply {
            status: self.status,
            body: bulk.unwrap_or_else(|| self.body.clone()),
        })
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _h: std::collections::HashMap<String, String>,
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

fn session(status: u16, body: &str) -> (Arc<PassSession>, Log) {
    let log: Log = Arc::default();
    let fetch = Arc::new(Fake {
        status,
        body: body.into(),
        log: log.clone(),
    });
    (
        PassSession::with_master_key(fetch, vec![7u8; 32]).unwrap(),
        log,
    )
}

const ITEM: &str = r#"{"type":"login","title":"Example","fields":[],"urls":[],"notes":"n","created":1,"updated":1}"#;

#[test]
fn unlocked_session_seals_and_opens() {
    let (s, log) = session(200, "{}");
    assert!(s.is_signed_in() && s.is_unlocked());
    let (vault, item) = (new_id(), new_id());
    s.new_local_vault(vault.clone()).unwrap();
    let sealed = s
        .seal_item(vault.clone(), item.clone(), ITEM.into())
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&sealed).contains("Example"),
        "envelope must not leak the title"
    );
    let back: serde_json::Value = serde_json::from_str(
        &s.open_item(vault.clone(), item.clone(), sealed.clone())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(back["title"], "Example");
    // Another item id must not open it (the id is bound into the envelope).
    assert!(s.open_item(vault, new_id(), sealed).is_err());
    assert!(log.lock().unwrap().is_empty(), "pure helpers do no network");
}

#[test]
fn lock_drops_keys_and_unlock_needs_32_bytes() {
    let (s, _) = session(200, "{}");
    let vault = new_id();
    s.new_local_vault(vault.clone()).unwrap();
    s.lock();
    assert!(!s.is_unlocked() && s.is_signed_in());
    assert!(s.seal_item(vault.clone(), new_id(), ITEM.into()).is_err());
    assert!(s.new_local_vault(new_id()).is_err(), "locked: no pass_root");
    assert!(matches!(
        s.unlock(vec![0; 16]),
        Err(PassFfiError::Failed { .. })
    ));
    s.unlock(vec![7; 32]).unwrap();
    assert!(s.is_unlocked());
    s.sign_out();
    assert!(!s.is_signed_in());
}

#[test]
fn sign_out_remote_ends_the_session_once() {
    let (s, log) = session(200, "{}");
    s.sign_out_remote();
    s.sign_out_remote();
    assert!(!s.is_signed_in() && !s.is_unlocked());
    let logouts = log
        .lock()
        .unwrap()
        .iter()
        .filter(|(method, path, _)| method == "POST" && path == "/v1/auth/logout")
        .count();
    assert_eq!(logouts, 1, "a signed-out session asks the server nothing");
}

#[test]
fn stale_revision_maps_to_conflict_with_revision() {
    let (s, log) = session(409, r#"{"current_revision":42}"#);
    let vault = new_id();
    s.new_local_vault(vault.clone()).unwrap();
    let err = s.save_item(vault, new_id(), ITEM.into(), 3).unwrap_err();
    assert!(
        matches!(
            err,
            PassFfiError::Conflict {
                current_revision: 42
            }
        ),
        "{err:?}"
    );
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].0, "PUT");
    assert!(log[0].1.starts_with("/v1/pass/vaults/"), "{}", log[0].1);
    assert!(
        !log[0].2.as_deref().unwrap_or("").contains("Example"),
        "body must be sealed"
    );
}

#[test]
fn create_vault_posts_a_wrapped_key_and_returns_the_revision() {
    let (s, log) = session(200, r#"{"revision":1}"#);
    let v = s.create_vault("Personal".into(), "key".into()).unwrap();
    assert_eq!(v.revision, 1);
    assert!(uuid_ok(&v.id));
    let log = log.lock().unwrap();
    assert_eq!(
        (log[0].0.as_str(), log[0].1.as_str()),
        ("POST", "/v1/pass/vaults")
    );
    assert!(
        !log[0].2.as_deref().unwrap().contains("Personal"),
        "vault name is sealed"
    );
}

#[test]
fn host_network_failure_is_a_failed_error() {
    struct Down;
    impl HttpFetch for Down {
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
            _: String,
            _: String,
            _: Option<String>,
            _: Option<String>,
            _: std::collections::HashMap<String, String>,
        ) -> Result<HttpReply, FetchError> {
            Err(FetchError::Network {
                message: "offline".into(),
            })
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
    let s = PassSession::with_master_key(Arc::new(Down), vec![1; 32]).unwrap();
    let err = s.list_vaults().unwrap_err();
    assert!(err.to_string().contains("offline"), "{err}");
}

fn uuid_ok(s: &str) -> bool {
    s.len() == 36 && s.matches('-').count() == 4
}

#[test]
fn totp_matches_rfc6238_vector() {
    // RFC 6238 SHA1 secret "12345678901234567890", T=59 -> 94287082 (8 digits); 6-digit tail 287082.
    let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".to_string();
    assert_eq!(totp_code(secret.clone(), 59).unwrap(), "287082");
    let st = totp_state(secret, 59).unwrap();
    assert_eq!((st.period, st.digits, st.remaining), (30, 6, 1));
    assert!(totp_code("not base32 !!".into(), 0).is_err());
}

#[test]
fn generator_obeys_spec() {
    let spec = |length| GeneratorSpec {
        length,
        lowercase: true,
        uppercase: true,
        digits: true,
        symbols: false,
    };
    let pw = generate_password(spec(24)).unwrap();
    assert_eq!(pw.chars().count(), 24);
    assert!(pw.chars().any(|c| c.is_ascii_digit()) && pw.chars().any(|c| c.is_ascii_uppercase()));
    assert!(password_entropy(spec(24)).unwrap() > password_entropy(spec(12)).unwrap());
    assert!(generate_password(spec(2)).is_err());
}

#[test]
fn import_preview_counts_and_rejects_unknown_format() {
    let csv = b"name,url,username,password,note\nExample,https://example.com,me,pw,\n";
    let p = import_preview("chrome-csv".into(), csv.to_vec(), None).unwrap();
    assert_eq!((p.total, p.logins, p.other), (1, 1, 0));
    assert!(import_preview("keepass".into(), vec![], None).is_err());
}

#[test]
fn import_commit_writes_sealed_items() {
    let (s, log) = session(200, r#"{"revision":1,"items":[]}"#);
    let vault = new_id();
    s.new_local_vault(vault.clone()).unwrap();
    let csv = b"name,url,username,password,note\nExample,https://example.com,me,hunter2,\n";
    let out = s
        .import_commit(vault, "chrome-csv".into(), csv.to_vec(), None)
        .unwrap();
    assert_eq!(out.preview.total, 1);
    assert_eq!(out.imported, 1, "failed: {:?}", out.failed.len());
    assert!(out.pending.is_empty());
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|(m, p, _)| m == "POST" && p.ends_with("/items/bulk")),
        "the import goes through the bulk route"
    );
    for (_, _, body) in log.lock().unwrap().iter() {
        assert!(
            !body.as_deref().unwrap_or("").contains("hunter2"),
            "password must never leave unsealed"
        );
    }
}

// ---- Lock, PIN, sealed persistence, snapshot ----

use beebeeb_core::kdf::MasterKey;

const DEVICE: &str = "dev-1";

fn master() -> MasterKey {
    MasterKey::from_bytes([7u8; 32])
}

fn share_body() -> String {
    // base64 of 32 bytes of 0x09.
    r#"{"server_share":"CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk="}"#.into()
}

#[test]
fn pin_valid_is_exactly_six_digits() {
    assert!(pin_valid("123456".into()));
    for bad in ["12345", "1234567", "12345a", "", "１２３４５６"] {
        assert!(!pin_valid(bad.into()), "{bad}");
    }
}

#[test]
fn pin_set_posts_verifier_and_returns_record_then_remove_deletes() {
    let (s, log) = session(200, &share_body());
    assert!(
        s.pin_set("12345".into(), DEVICE.into()).is_err(),
        "short pin refused before any request"
    );
    assert!(log.lock().unwrap().is_empty());
    let rec = s.pin_set("123456".into(), DEVICE.into()).unwrap();
    let v: serde_json::Value = serde_json::from_str(&rec).unwrap();
    assert_eq!(v["v"], 1);
    assert!(!rec.contains("123456"));
    {
        let l = log.lock().unwrap();
        assert_eq!((l[0].0.as_str(), l[0].1.as_str()), ("POST", "/v1/pass/pin"));
        assert!(
            !l[0].2.as_ref().unwrap().contains("123456"),
            "the PIN itself never leaves the device"
        );
    }
    s.pin_remove(DEVICE.into()).unwrap();
    assert_eq!(log.lock().unwrap()[1].1, format!("/v1/pass/pin/{DEVICE}"));
    s.lock();
    assert!(s.pin_set("123456".into(), DEVICE.into()).is_err(), "locked");
}

#[test]
fn pin_unlock_wrong_gone_and_success() {
    // The record comes from an online unlocked session; unlock runs on a locked one.
    let (a, _) = session(200, &share_body());
    let rec = a.pin_set("123456".into(), DEVICE.into()).unwrap();
    let sealed = beebeeb_pass::persist::seal_session(&master(), DEVICE, "tok").unwrap();

    let (l, _) = session(401, r#"{"attempts_left":2}"#);
    l.lock();
    let e = l
        .pin_unlock(rec.clone(), "123456".into(), DEVICE.into(), sealed.clone())
        .unwrap_err();
    assert_eq!(e.to_string(), "pin_wrong:attempts_left:2");
    assert!(!l.is_unlocked());

    let (l, _) = session(410, "{}");
    l.lock();
    let e = l
        .pin_unlock(rec.clone(), "123456".into(), DEVICE.into(), sealed.clone())
        .unwrap_err();
    assert_eq!(e.to_string(), "pin_gone");

    let (l, _) = session(200, &share_body());
    l.lock();
    assert!(
        l.pin_unlock(
            "not json".into(),
            "123456".into(),
            DEVICE.into(),
            sealed.clone()
        )
        .is_err()
    );
    assert!(
        l.pin_unlock(rec.clone(), "12".into(), DEVICE.into(), sealed.clone())
            .is_err()
    );
    // Wrong device: the sealed session is bound to it.
    assert!(
        l.pin_unlock(rec.clone(), "123456".into(), "other".into(), sealed.clone())
            .is_err()
    );
    assert!(!l.is_unlocked());
    l.pin_unlock(rec, "123456".into(), DEVICE.into(), sealed)
        .unwrap();
    assert!(l.is_unlocked());
    assert_eq!(l.lock_state(), "open");
}

#[test]
fn sealed_session_roundtrip_and_lock_state() {
    let (s, _) = session(200, "{}");
    assert!(s.seal_session(DEVICE.into()).is_err(), "no token yet");
    assert_eq!(s.lock_state(), "open");
    s.lock();
    assert_eq!(s.lock_state(), "screen_locked");
    s.unlock(vec![7; 32]).unwrap();
    let sealed = beebeeb_pass::persist::seal_session(&master(), DEVICE, "tok").unwrap();
    assert!(s.resume_sealed(sealed.clone(), "other".into()).is_err());
    s.resume_sealed(sealed, DEVICE.into()).unwrap();
    let again = s.seal_session(DEVICE.into()).unwrap();
    assert_eq!(
        beebeeb_pass::persist::open_session(&master(), DEVICE, &again).unwrap(),
        "tok"
    );
    s.sign_out();
    assert_eq!(s.lock_state(), "signed_out");
}

#[test]
fn password_unlock_with_back_off() {
    // One test: the attempt counter is process-global.
    beebeeb_pass::lock::reset_attempts();
    let (s, _) = session(200, "{}");
    assert!(s.seal_master_key("pw".into()).is_ok());
    let sealed = s.seal_master_key("correct horse".into()).unwrap();
    let sealed_session = beebeeb_pass::persist::seal_session(&master(), DEVICE, "tok").unwrap();
    assert!(
        !sealed.windows(7).any(|w| w == [7u8; 7]),
        "master key not in the blob"
    );
    s.lock();
    assert_eq!(
        s.attempt_state(),
        AttemptState {
            failures: 0,
            wait_until_ms: 0
        }
    );

    let e = s
        .unlock_password(
            sealed.clone(),
            "wrong".into(),
            sealed_session.clone(),
            DEVICE.into(),
        )
        .unwrap_err();
    assert_eq!(e.to_string(), "wrong_password", "{e}");
    assert!(!s.is_unlocked());
    assert!(s.attempt_state().failures >= 1);

    beebeeb_pass::lock::reset_attempts();
    s.unlock_password(
        sealed,
        "correct horse".into(),
        sealed_session,
        DEVICE.into(),
    )
    .unwrap();
    assert!(s.is_unlocked() && s.lock_state() == "open");
    assert_eq!(s.attempt_state().failures, 0);
    s.lock();
    assert!(
        s.seal_master_key("x".into()).is_err(),
        "locked: no master key"
    );
}

#[test]
fn snapshot_export_load_roundtrip_records_last_synced() {
    let (a, _) = session(200, "{}");
    assert_eq!(a.last_synced(), 0);
    let snap = a.snapshot_export().unwrap();
    let text = String::from_utf8_lossy(&snap).to_string();
    assert!(text.contains("last_synced"));
    let (b, _) = session(200, "{}");
    b.snapshot_load(snap.clone()).unwrap();
    assert!(b.last_synced() > 1_700_000_000_000, "export stamps now");
    assert!(b.snapshot_load(b"garbage".to_vec()).is_err());
    b.lock();
    assert!(b.snapshot_load(snap).is_err(), "locked: no pass_root");
}
