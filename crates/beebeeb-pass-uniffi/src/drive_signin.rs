//! "Continue as" with the Beebeeb Drive account on the phone (pass-drive-signin).
//! The host (Drive) token only ever goes through `host_fetch`, on /v1/auth/me and /v1/auth/app-session;
//! everything after runs on the session's own driver with the minted Pass token.

use std::sync::Arc;

use beebeeb_pass::PassError;
use beebeeb_pass::link::prove_key;
use beebeeb_pass::products::{has_pass, products};
use zeroize::Zeroizing;

use crate::driver::HttpFetch;
use crate::session::{PassSession, new_client};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// What `continue_as` ends in.
#[derive(uniffi::Enum, Debug, PartialEq, Eq)]
pub enum ContinueResult {
    SignedIn,
    NotEnabled,
}

fn err(code: &str) -> PassFfiError {
    PassFfiError::msg(code)
}

/// One call with the host token; the caller maps the status.
fn host_call(
    f: &Arc<dyn HttpFetch>,
    method: &str,
    path: &str,
    body: Option<String>,
    token: &str,
) -> R<(u16, String)> {
    let r = f
        .request(method.into(), path.into(), body, Some(token.to_string()))
        .map_err(PassFfiError::msg)?;
    Ok((r.status, r.body))
}

fn field(body: &str, key: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()?
        .get(key)?
        .as_str()
        .map(str::to_string)
}

/// The email of the account the host (Drive) token belongs to (GET /v1/auth/me).
#[uniffi::export]
pub fn drive_account_email(host_fetch: Arc<dyn HttpFetch>, host_token: String) -> R<String> {
    let host_token = Zeroizing::new(host_token);
    let (status, body) = host_call(&host_fetch, "GET", "/v1/auth/me", None, &host_token)?;
    match status {
        401 => Err(err("host_signed_out")),
        200..=299 => field(&body, "email").ok_or_else(|| err("me: no email")),
        s => Err(err(&format!("me: http {s}"))),
    }
}

#[uniffi::export]
impl PassSession {
    /// Mints Pass's own session from the host's, then unlocks with the master key and proves it.
    pub fn continue_as(
        &self,
        host_fetch: Arc<dyn HttpFetch>,
        host_token: String,
        master_key: Vec<u8>,
        device_name: String,
    ) -> R<ContinueResult> {
        let host_token = Zeroizing::new(host_token);
        let master_key = Zeroizing::new(master_key);
        let mk: [u8; 32] = master_key
            .as_slice()
            .try_into()
            .map_err(|_| err("master key must be 32 bytes"))?;
        let master = beebeeb_core::kdf::MasterKey::from_bytes(mk);

        let mut g = self.ga()?;
        g.lock();
        let body = serde_json::json!({"app": "pass-ios", "device_name": device_name});
        let (status, text) = host_call(
            &host_fetch,
            "POST",
            "/v1/auth/app-session",
            Some(body.to_string()),
            &host_token,
        )?;
        match status {
            401 => return Err(err("host_signed_out")),
            404 => return Err(err("app_session_off")),
            200..=299 => {}
            s => {
                return Err(err(
                    &field(&text, "error").unwrap_or_else(|| format!("app-session: http {s}"))
                ));
            }
        }
        let token = Zeroizing::new(
            field(&text, "session_token").ok_or_else(|| err("app-session: no session_token"))?,
        );
        g.auth.adopt_session(&token);

        let g = &mut *g;
        // Both known states prove the key before any other call; anything else is not trusted.
        if !matches!(
            field(&text, "key_state").as_deref(),
            Some("locked" | "legacy")
        ) {
            block_on(g.auth.sign_out_remote());
            g.client.lock();
            g.client = new_client(&g.driver, g.auth.entry_key());
            return Err(err("app_session_bad_key_state"));
        }
        let proven = match g.auth.unlock(&master) {
            Ok(()) => block_on(prove_key(g.auth.driver(), &master)),
            Err(e) => Err(e),
        };
        if let Err(e) = proven {
            // Best-effort revoke with the NEW token, then forget it locally.
            block_on(g.auth.sign_out_remote());
            g.client.lock();
            g.client = new_client(&g.driver, g.auth.entry_key());
            return Err(match e {
                PassError::Auth(m) if m == "wrong_key" => err("wrong_key"),
                e => e.into(),
            });
        }
        if !has_pass(&block_on(products(&g.auth))?) {
            // Nobody will hold this session: best-effort revoke with the NEW token, then forget it locally.
            block_on(g.auth.sign_out_remote());
            g.auth.drop_keys();
            g.client.lock();
            g.client = new_client(&g.driver, g.auth.entry_key());
            return Ok(ContinueResult::NotEnabled);
        }
        Ok(ContinueResult::SignedIn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{FetchError, HttpBytesReply, HttpReply};
    use std::collections::HashMap;
    use std::sync::Mutex;

    const HOST: &str = "drive-tok";
    const NEW: &str = "pass-tok";

    fn b64(b: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in b.chunks(3) {
            let n = c
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, v)| n | (*v as u32) << (16 - 8 * i));
            for i in 0..=c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        out
    }

    /// Fake server over `HttpFetch`; logs (method, path, token). `host_status` answers both host calls.
    struct Server {
        host_status: u16,
        app_session: u16,
        refuse_proof: bool,
        /// `key_state` in the 201; None = field missing.
        key_state: Option<&'static str>,
        /// Locked: every non-proof path is 403 until key-proof/finish.
        proven: Mutex<bool>,
        products: &'static str,
        log: Mutex<Vec<(String, String, Option<String>)>>,
    }

    impl Server {
        fn new() -> Self {
            Self {
                host_status: 200,
                app_session: 201,
                refuse_proof: false,
                key_state: Some("locked"),
                proven: Mutex::new(false),
                products: r#"["drive","pass"]"#,
                log: Mutex::default(),
            }
        }
    }

    impl HttpFetch for Server {
        fn request(
            &self,
            m: String,
            p: String,
            _b: Option<String>,
            t: Option<String>,
        ) -> Result<HttpReply, FetchError> {
            self.log
                .lock()
                .unwrap()
                .push((m.clone(), p.clone(), t.clone()));
            let ok = |v: String| HttpReply {
                status: 200,
                body: v,
            };
            let gated = self.key_state == Some("locked")
                && t.as_deref() == Some(NEW)
                && !*self.proven.lock().unwrap()
                && !p.starts_with("/v1/auth/key-proof/")
                && p != "/v1/auth/logout";
            let (status, body) = match (m.as_str(), p.as_str(), t.as_deref()) {
                _ if gated => (403, r#"{"error":"caller_not_proven"}"#.to_string()),
                ("GET", "/v1/auth/me", Some(HOST)) if self.host_status != 200 => {
                    (self.host_status, "{}".to_string())
                }
                ("GET", "/v1/auth/me", Some(HOST)) => {
                    (200, r#"{"email":"a@beebeeb.io"}"#.to_string())
                }
                ("POST", "/v1/auth/app-session", Some(HOST)) if self.host_status != 200 => (
                    self.host_status,
                    match self.host_status {
                        403 => r#"{"error":"caller_not_proven"}"#.to_string(),
                        429 => r#"{"error":"rate_limited"}"#.to_string(),
                        _ => "{}".to_string(),
                    },
                ),
                ("POST", "/v1/auth/app-session", Some(HOST)) => (
                    self.app_session,
                    match self.key_state {
                        Some(k) => format!(
                            r#"{{"session_id":"s","session_token":"{NEW}","expires_at":1,"key_state":"{k}"}}"#
                        ),
                        None => format!(
                            r#"{{"session_id":"s","session_token":"{NEW}","expires_at":1}}"#
                        ),
                    },
                ),
                ("POST", "/v1/auth/key-proof/start", Some(NEW)) => (
                    200,
                    serde_json::json!({
                        "session_id": uuid::Uuid::new_v4().to_string(),
                        "account_id": uuid::Uuid::new_v4().to_string(),
                        "nonce": b64(&[3; 32]),
                        "server_public_key": b64(&[9; 32]),
                    })
                    .to_string(),
                ),
                ("POST", "/v1/auth/key-proof/finish", Some(NEW)) => {
                    if self.refuse_proof {
                        (401, r#"{"error":"bad_proof"}"#.to_string())
                    } else {
                        *self.proven.lock().unwrap() = true;
                        (200, "{}".to_string())
                    }
                }
                ("GET", "/v1/auth/me", Some(NEW)) => (
                    200,
                    format!(r#"{{"email":"a@beebeeb.io","products":{}}}"#, self.products),
                ),
                ("POST", "/v1/auth/logout", Some(NEW)) => (200, "{}".to_string()),
                _ => (401, r#"{"error":"unauthorized"}"#.to_string()),
            };
            Ok(if status == 200 && body == "{}" {
                ok(body)
            } else {
                HttpReply { status, body }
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
            p: String,
            _: Option<Vec<u8>>,
            _: Option<String>,
            _: Option<String>,
        ) -> Result<HttpBytesReply, FetchError> {
            Err(FetchError::Network {
                message: format!("unexpected bytes call {p}"),
            })
        }
    }

    /// Host calls go through their own fetch; the session's driver has another (here: the same fake,
    /// so the log shows which token went where).
    fn run(srv: Arc<Server>) -> (R<ContinueResult>, Arc<PassSession>) {
        let own: Arc<dyn HttpFetch> = srv.clone();
        let s = PassSession::signed_out(own);
        let host: Arc<dyn HttpFetch> = srv;
        let r = s.continue_as(host, HOST.into(), vec![7; 32], "iPhone".into());
        (r, s)
    }

    fn msg<T: std::fmt::Debug>(r: R<T>) -> String {
        r.unwrap_err().to_string()
    }

    #[test]
    fn host_token_only_on_me_and_app_session() {
        let srv = Arc::new(Server::new());
        let (r, s) = run(srv.clone());
        assert_eq!(r.unwrap(), ContinueResult::SignedIn);
        assert!(s.is_signed_in() && s.is_unlocked());
        let log = srv.log.lock().unwrap();
        for (_, p, t) in log.iter() {
            let host = t.as_deref() == Some(HOST);
            assert_eq!(host, p == "/v1/auth/app-session", "{p} with {t:?}");
        }
        for p in [
            "/v1/auth/key-proof/start",
            "/v1/auth/key-proof/finish",
            "/v1/auth/me",
        ] {
            assert!(
                log.iter()
                    .any(|(_, lp, t)| lp == p && t.as_deref() == Some(NEW)),
                "{p}"
            );
        }
    }

    #[test]
    fn email_read_uses_host_token() {
        let srv = Arc::new(Server::new());
        let f: Arc<dyn HttpFetch> = srv.clone();
        assert_eq!(drive_account_email(f, HOST.into()).unwrap(), "a@beebeeb.io");
        let log = srv.log.lock().unwrap();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].2.as_deref(), Some(HOST));
    }

    #[test]
    fn host_401_is_host_signed_out() {
        let mut srv = Server::new();
        srv.host_status = 401;
        let srv = Arc::new(srv);
        let f: Arc<dyn HttpFetch> = srv.clone();
        assert_eq!(msg(drive_account_email(f, HOST.into())), "host_signed_out");
        let (r, s) = run(srv);
        assert_eq!(msg(r), "host_signed_out");
        assert!(!s.is_signed_in());
    }

    #[test]
    fn app_session_off_is_404() {
        let mut srv = Server::new();
        srv.host_status = 404;
        let (r, s) = run(Arc::new(srv));
        assert_eq!(msg(r), "app_session_off");
        assert!(!s.is_signed_in());
    }

    #[test]
    fn locked_session_calls_only_proof_before_the_proof() {
        let srv = Arc::new(Server::new());
        let (r, s) = run(srv.clone());
        assert_eq!(r.unwrap(), ContinueResult::SignedIn);
        assert!(s.is_signed_in() && s.is_unlocked());
        let log = srv.log.lock().unwrap();
        let fin = log
            .iter()
            .position(|(_, p, _)| p == "/v1/auth/key-proof/finish")
            .unwrap();
        for (_, p, t) in &log[..fin] {
            assert!(
                t.as_deref() != Some(NEW) || p.starts_with("/v1/auth/key-proof/"),
                "{p} before the proof"
            );
        }
    }

    #[test]
    fn legacy_key_state_signs_in() {
        let mut srv = Server::new();
        srv.key_state = Some("legacy");
        let (r, s) = run(Arc::new(srv));
        assert_eq!(r.unwrap(), ContinueResult::SignedIn);
        assert!(s.is_signed_in());
    }

    fn bad_key_state(srv: Server) {
        let srv = Arc::new(srv);
        let (r, s) = run(srv.clone());
        assert_eq!(msg(r), "app_session_bad_key_state");
        assert!(!s.is_signed_in() && !s.is_unlocked());
        let log = srv.log.lock().unwrap();
        assert!(
            log.iter().any(|(m, p, t)| m == "POST"
                && p == "/v1/auth/logout"
                && t.as_deref() == Some(NEW))
        );
        assert!(
            !log.iter()
                .any(|(_, p, _)| p.starts_with("/v1/auth/key-proof/"))
        );
    }

    #[test]
    fn missing_key_state_revokes_and_signs_out() {
        let mut srv = Server::new();
        srv.key_state = None;
        bad_key_state(srv);
    }

    #[test]
    fn unknown_key_state_revokes_and_signs_out() {
        let mut srv = Server::new();
        srv.key_state = Some("weird");
        bad_key_state(srv);
    }

    #[test]
    fn caller_not_proven_403_keeps_its_code() {
        let mut srv = Server::new();
        srv.host_status = 403;
        let (r, s) = run(Arc::new(srv));
        assert_eq!(msg(r), "caller_not_proven");
        assert!(!s.is_signed_in());
    }

    #[test]
    fn rate_limited_429_keeps_its_code() {
        let mut srv = Server::new();
        srv.host_status = 429;
        let (r, s) = run(Arc::new(srv));
        assert_eq!(msg(r), "rate_limited");
        assert!(!s.is_signed_in());
    }

    #[test]
    fn wrong_key_revokes_new_session_and_signs_out() {
        let mut srv = Server::new();
        srv.refuse_proof = true;
        let srv = Arc::new(srv);
        let (r, s) = run(srv.clone());
        assert_eq!(msg(r), "wrong_key");
        assert!(!s.is_signed_in() && !s.is_unlocked());
        let log = srv.log.lock().unwrap();
        assert!(
            log.iter().any(|(m, p, t)| m == "POST"
                && p == "/v1/auth/logout"
                && t.as_deref() == Some(NEW))
        );
        assert!(
            !log.iter()
                .any(|(_, p, t)| p == "/v1/auth/logout" && t.as_deref() == Some(HOST))
        );
    }

    #[test]
    fn pass_not_enabled_revokes_new_session_and_drops_keys() {
        let mut srv = Server::new();
        srv.products = r#"["drive"]"#;
        let srv = Arc::new(srv);
        let (r, s) = run(srv.clone());
        assert_eq!(r.unwrap(), ContinueResult::NotEnabled);
        assert!(!s.is_signed_in() && !s.is_unlocked());
        let log = srv.log.lock().unwrap();
        let revokes = log
            .iter()
            .filter(|(m, p, _)| m == "POST" && p == "/v1/auth/logout")
            .collect::<Vec<_>>();
        assert_eq!(revokes.len(), 1);
        assert_eq!(revokes[0].2.as_deref(), Some(NEW));
        // the revoke is the last call: nothing uses the session after it
        assert_eq!(log.last().unwrap().1, "/v1/auth/logout");
    }

    #[test]
    fn short_master_key_mints_nothing() {
        let srv = Arc::new(Server::new());
        let own: Arc<dyn HttpFetch> = srv.clone();
        let s = PassSession::signed_out(own);
        let host: Arc<dyn HttpFetch> = srv.clone();
        assert!(
            s.continue_as(host, HOST.into(), vec![1; 5], "x".into())
                .is_err()
        );
        assert!(srv.log.lock().unwrap().is_empty());
    }
}
