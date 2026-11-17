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

impl HttpFetch for Fake {
    fn request(
        &self,
        method: String,
        path: String,
        body: Option<String>,
        _token: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        self.log.lock().unwrap().push((method, path, body));
        Ok(HttpReply { status: self.status, body: self.body.clone() })
    }
}

fn session(status: u16, body: &str) -> (Arc<PassSession>, Log) {
    let log: Log = Arc::default();
    let fetch = Arc::new(Fake { status, body: body.into(), log: log.clone() });
    (PassSession::with_master_key(fetch, vec![7u8; 32]).unwrap(), log)
}

const ITEM: &str = r#"{"type":"login","title":"Example","fields":[],"urls":[],"notes":"n","created":1,"updated":1}"#;

#[test]
fn unlocked_session_seals_and_opens() {
    let (s, log) = session(200, "{}");
    assert!(s.is_signed_in() && s.is_unlocked());
    let (vault, item) = (new_id(), new_id());
    s.new_local_vault(vault.clone()).unwrap();
    let sealed = s.seal_item(vault.clone(), item.clone(), ITEM.into()).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains("Example"), "envelope must not leak the title");
    let back: serde_json::Value =
        serde_json::from_str(&s.open_item(vault.clone(), item.clone(), sealed.clone()).unwrap()).unwrap();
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
    assert!(matches!(s.unlock(vec![0; 16]), Err(PassFfiError::Failed { .. })));
    s.unlock(vec![7; 32]).unwrap();
    assert!(s.is_unlocked());
    s.sign_out();
    assert!(!s.is_signed_in());
}

#[test]
fn stale_revision_maps_to_conflict_with_revision() {
    let (s, log) = session(409, r#"{"current_revision":42}"#);
    let vault = new_id();
    s.new_local_vault(vault.clone()).unwrap();
    let err = s.save_item(vault, new_id(), ITEM.into(), 3).unwrap_err();
    assert!(matches!(err, PassFfiError::Conflict { current_revision: 42 }), "{err:?}");
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].0, "PUT");
    assert!(log[0].1.starts_with("/v1/pass/vaults/"), "{}", log[0].1);
    assert!(!log[0].2.as_deref().unwrap_or("").contains("Example"), "body must be sealed");
}

#[test]
fn create_vault_posts_a_wrapped_key_and_returns_the_revision() {
    let (s, log) = session(200, r#"{"revision":1}"#);
    let v = s.create_vault("Personal".into(), "key".into()).unwrap();
    assert_eq!(v.revision, 1);
    assert!(uuid_ok(&v.id));
    let log = log.lock().unwrap();
    assert_eq!((log[0].0.as_str(), log[0].1.as_str()), ("POST", "/v1/pass/vaults"));
    assert!(!log[0].2.as_deref().unwrap().contains("Personal"), "vault name is sealed");
}

#[test]
fn host_network_failure_is_a_failed_error() {
    struct Down;
    impl HttpFetch for Down {
        fn request(&self, _: String, _: String, _: Option<String>, _: Option<String>) -> Result<HttpReply, FetchError> {
            Err(FetchError::Network { message: "offline".into() })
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
    let spec = |length| GeneratorSpec { length, lowercase: true, uppercase: true, digits: true, symbols: false };
    let pw = generate_password(spec(24)).unwrap();
    assert_eq!(pw.chars().count(), 24);
    assert!(pw.chars().any(|c| c.is_ascii_digit()) && pw.chars().any(|c| c.is_ascii_uppercase()));
    assert!(password_entropy(spec(24)).unwrap() > password_entropy(spec(12)).unwrap());
    assert!(generate_password(spec(2)).is_err());
}

#[test]
fn import_preview_counts_and_rejects_unknown_format() {
    let csv = b"name,url,username,password,note\nExample,https://example.com,me,pw,\n";
    let p = import_preview("chrome-csv".into(), csv.to_vec()).unwrap();
    assert_eq!((p.total, p.logins), (1, 1));
    assert!(import_preview("keepass".into(), vec![]).is_err());
}

#[test]
fn import_commit_writes_sealed_items() {
    let (s, log) = session(200, r#"{"revision":1,"items":[]}"#);
    let vault = new_id();
    s.new_local_vault(vault.clone()).unwrap();
    let csv = b"name,url,username,password,note\nExample,https://example.com,me,hunter2,\n";
    let out = s.import_commit(vault, "chrome-csv".into(), csv.to_vec()).unwrap();
    assert_eq!(out.preview.total, 1);
    assert_eq!(out.imported + out.failed.len() as u64, 1);
    for (_, _, body) in log.lock().unwrap().iter() {
        assert!(!body.as_deref().unwrap_or("").contains("hunter2"), "password must never leave unsealed");
    }
}
