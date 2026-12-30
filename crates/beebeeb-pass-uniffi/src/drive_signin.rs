//! "Continue as" with the account of another Beebeeb app on the same iPhone or Mac.
//! Core walks both flows (`beebeeb_continue::walk`). Every request of the walk, also those on the new token, goes
//! through `host_fetch`; the session's own driver first hears of the new token when the key is proven on it.

use std::sync::Arc;

use beebeeb_continue::Walked;
use beebeeb_core::auth_flow::continue_as::{ContinueError, end_request};
use beebeeb_core::auth_flow::{HttpRequest, HttpResponse, Method};
use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::products::{has_pass, products};
use zeroize::Zeroizing;

use crate::driver::HttpFetch;
use crate::session::{Inner, PassSession, new_client};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// How the server and the lists of devices call this app.
const APP: &str = "pass-ios";

/// What `continue_as` ends in.
#[derive(uniffi::Enum, Debug, PartialEq, Eq)]
pub enum ContinueResult {
    SignedIn,
    NotEnabled,
}

/// The master key as the other app left it: plain, or sealed for its account beside the secret that opens the seal.
#[derive(uniffi::Enum)]
pub enum HostKey {
    Plain { master_key: Vec<u8> },
    Sealed { seal: Vec<u8>, secret: Vec<u8> },
}

impl HostKey {
    /// The key, or `wrong_key`. What came in is wiped either way.
    fn open(self, account_id: &str) -> R<MasterKey> {
        match self {
            Self::Plain { master_key } => {
                let master_key = Zeroizing::new(master_key);
                let mut key = Zeroizing::new([0u8; 32]);
                if master_key.len() != key.len() {
                    return Err(err("wrong_key"));
                }
                key.copy_from_slice(&master_key);
                Ok(MasterKey::from_bytes(*key))
            }
            Self::Sealed { seal, secret } => {
                let (seal, secret) = (Zeroizing::new(seal), Zeroizing::new(secret));
                beebeeb_continue::open(&secret, &seal, account_id).map_err(|_| err("wrong_key"))
            }
        }
    }
}

fn err(code: &str) -> PassFfiError {
    PassFfiError::msg(code)
}

/// One call through the host's fetch; the caller maps the status.
fn host_call(
    f: &Arc<dyn HttpFetch>,
    method: &str,
    path: &str,
    body: Option<String>,
    token: Option<&str>,
) -> R<(u16, Zeroizing<String>)> {
    let r = f
        .request(method.into(), path.into(), body, token.map(str::to_string))
        .map_err(PassFfiError::msg)?;
    Ok((r.status, Zeroizing::new(r.body)))
}

/// A request of core on the session of `token`. `None`: no answer came. Core's paths are `/api/v1/...`, the host's
/// address already ends at the API root.
fn send(f: &Arc<dyn HttpFetch>, req: &HttpRequest, token: &str) -> Option<HttpResponse> {
    let method = match req.method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Delete => "DELETE",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
    };
    let path = req.path.strip_prefix("/api").unwrap_or(&req.path);
    let body = req.body.as_ref().map(|b| b.to_string());
    let (status, text) = host_call(f, method, path, body, Some(token)).ok()?;
    Some(HttpResponse::from_text(status, &text, None))
}

/// The code the app has words for.
fn refusal(error: Option<ContinueError>) -> PassFfiError {
    err(match error {
        None => "offline",
        Some(ContinueError::SessionRefused) => "host_signed_out",
        Some(ContinueError::ContinueNotOffered) => "app_session_off",
        Some(e) => e.code(),
    })
}

/// Nobody will hold the new session: best-effort revoke with its own token, then forget it here.
fn forget(g: &mut Inner) {
    block_on(g.auth.sign_out_remote());
    g.auth.drop_keys();
    g.client.lock();
    g.client = new_client(&g.driver, g.auth.entry_key());
}

/// The email of the account the host (Drive) token belongs to (GET /v1/auth/me).
#[uniffi::export]
pub fn drive_account_email(host_fetch: Arc<dyn HttpFetch>, host_token: String) -> R<String> {
    let host_token = Zeroizing::new(host_token);
    let (status, body) = host_call(&host_fetch, "GET", "/v1/auth/me", None, Some(&host_token))?;
    match status {
        401 => Err(err("host_signed_out")),
        200..=299 => serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|me| me.get("email")?.as_str().map(str::to_string))
            .ok_or_else(|| err("me: no email")),
        s => Err(err(&format!("me: http {s}"))),
    }
}

/// Whether the server lets this account continue in another app. Only its 404 is a no: without an answer the person
/// still sees the button, and pressing it says what is wrong.
#[uniffi::export]
pub fn continue_is_on(host_fetch: Arc<dyn HttpFetch>, account_id: String) -> bool {
    let body = serde_json::json!({ "account_id": account_id }).to_string();
    !matches!(
        host_call(&host_fetch, "POST", "/v1/auth/app-session", Some(body), None),
        Ok((404, _))
    )
}

#[uniffi::export]
impl PassSession {
    /// Signs Pass in to `account_id`, the account the person saw, with the session and the key of the app that is signed
    /// in already. Pass gets a session of its own, and only keeps it when the key is proven on it. Fails with
    /// `host_signed_out`, `app_session_off`, `offline` or a code of core's `ContinueError`.
    pub fn continue_as(
        &self,
        host_fetch: Arc<dyn HttpFetch>,
        host_token: String,
        account_id: String,
        key: HostKey,
        device_name: String,
    ) -> R<ContinueResult> {
        let host_token = Zeroizing::new(host_token);
        let master = key.open(&account_id)?;

        let mut g = self.ga()?;
        g.lock();
        let walked = beebeeb_continue::walk(
            APP,
            &device_name,
            &account_id,
            &host_token,
            &master,
            &mut |req, token| send(&host_fetch, req, token),
        );
        let session = match walked {
            Ok(session) => session,
            Err(Walked { error, still_open }) => {
                if let Some(token) = still_open {
                    // Once more; without an answer again it stays in the list of devices until it runs out.
                    let _ = send(&host_fetch, &end_request(), &token);
                }
                return Err(refusal(error));
            }
        };

        let g = &mut *g;
        g.auth.adopt_session(&session.token);
        let has = match g.auth.unlock(&master) {
            Ok(()) => block_on(products(&g.auth)),
            Err(e) => Err(e),
        };
        match has {
            Ok(list) if has_pass(&list) => Ok(ContinueResult::SignedIn),
            Ok(_) => {
                forget(g);
                Ok(ContinueResult::NotEnabled)
            }
            Err(e) => {
                forget(g);
                Err(e.into())
            }
        }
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
    const ACCOUNT: &str = "0b0e7c1a-5a0f-4b7e-9d55-3f1f0c9a7e21";
    const OTHER: &str = "7d3c2b1a-1111-4222-8333-444455556666";
    const SESSION: &str = "c4a1f6d2-9b1e-4a55-8f0e-2f6f3f1b7a10";
    const MINT: &str = "/v1/auth/app-session";
    const ME: &str = "/v1/auth/me";
    const START: &str = "/v1/auth/key-proof/start";
    const FINISH: &str = "/v1/auth/key-proof/finish";
    const LOGOUT: &str = "/v1/auth/logout";

    /// 32 bytes of one value as base64 without padding.
    fn b64(v: u8) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bit = |i: usize| (i < 256 && v >> (7 - i % 8) & 1 == 1) as usize;
        (0..43)
            .map(|c| A[(0..6).fold(0, |n, i| n << 1 | bit(c * 6 + i))] as char)
            .collect()
    }

    /// Fake server; logs (fetch, path, token). `host_status` other than 200 answers every call of the host but the proof.
    struct Server {
        host_status: u16,
        /// Who the new session is of, in the 201.
        account: &'static str,
        key_state: &'static str,
        refuse_proof: bool,
        /// The answer to `me` once the key is proven, which `products` reads.
        products: (u16, &'static str),
        /// These paths get no answer.
        silent: &'static [&'static str],
        proven: Mutex<bool>,
        log: Mutex<Vec<(&'static str, String, Option<String>)>>,
    }

    impl Server {
        fn new() -> Self {
            Self {
                host_status: 200,
                account: ACCOUNT,
                key_state: "locked",
                refuse_proof: false,
                products: (200, r#"["drive","pass"]"#),
                silent: &[],
                proven: Mutex::default(),
                log: Mutex::default(),
            }
        }

        fn answer(&self, path: &str, token: Option<&str>) -> (u16, String) {
            let new = token == Some(NEW);
            let proven = new && *self.proven.lock().unwrap();
            let refused = |code: &str| format!(r#"{{"error":"{code}"}}"#);
            match path {
                START => (
                    200,
                    serde_json::json!({
                        "session_id": SESSION, "account_id": ACCOUNT, "nonce": b64(3), "server_public_key": b64(9),
                    })
                    .to_string(),
                ),
                FINISH if self.refuse_proof => (401, refused("key_proof_failed")),
                FINISH => {
                    *self.proven.lock().unwrap() |= new;
                    (200, r#"{"key_state":"proven"}"#.into())
                }
                LOGOUT if new => (200, "{}".into()),
                ME | MINT if !new && self.host_status != 200 => (
                    self.host_status,
                    refused(match self.host_status {
                        403 => "caller_not_proven",
                        429 => "rate_limited",
                        _ => "other",
                    }),
                ),
                MINT if token == Some(HOST) => (
                    201,
                    serde_json::json!({
                        "session_id": SESSION, "session_token": NEW, "key_state": self.key_state,
                        "user_id": self.account, "email": "a@beebeeb.io",
                    })
                    .to_string(),
                ),
                ME if proven && self.products.0 != 200 => (self.products.0, refused("other")),
                ME if token.is_some() => (
                    200,
                    format!(
                        r#"{{"user_id":"{ACCOUNT}","email":"a@beebeeb.io","products":{}}}"#,
                        self.products.1
                    ),
                ),
                "/v1/account/sessions" if proven => (
                    200,
                    serde_json::json!({ "sessions": [
                        { "id": OTHER, "current": false }, { "id": SESSION, "current": true },
                    ]})
                    .to_string(),
                ),
                _ => (401, refused("unauthorized")),
            }
        }

        fn calls(&self) -> Vec<(&'static str, String, Option<String>)> {
            self.log.lock().unwrap().clone()
        }

        /// The fetches over which the new session was ended; the session of the host never is.
        fn ended(&self) -> Vec<&'static str> {
            let ends = self.calls().into_iter().filter(|(_, p, _)| p == LOGOUT);
            ends.map(|(via, _, t)| {
                assert_eq!(t.as_deref(), Some(NEW));
                via
            })
            .collect()
        }
    }

    /// The fetch of the host or the one of Pass itself, to the same server.
    struct Via(Arc<Server>, &'static str);

    impl HttpFetch for Via {
        fn request(&self, _: String, p: String, _: Option<String>, t: Option<String>) -> Result<HttpReply, FetchError> {
            self.0.log.lock().unwrap().push((self.1, p.clone(), t.clone()));
            if self.0.silent.contains(&p.as_str()) {
                return Err(FetchError::Network { message: "gone".into() });
            }
            let (status, body) = self.0.answer(&p, t.as_deref());
            Ok(HttpReply { status, body })
        }
        fn request_with_headers(
            &self, m: String, p: String, b: Option<String>, t: Option<String>, _: HashMap<String, String>,
        ) -> Result<HttpReply, FetchError> {
            self.request(m, p, b, t)
        }
        fn request_bytes(
            &self, _: String, p: String, _: Option<Vec<u8>>, _: Option<String>, _: Option<String>,
        ) -> Result<HttpBytesReply, FetchError> {
            Err(FetchError::Network { message: format!("unexpected bytes call {p}") })
        }
    }

    fn plain() -> HostKey {
        HostKey::Plain { master_key: vec![7; 32] }
    }

    fn run_with(srv: Server, key: HostKey) -> (R<ContinueResult>, Arc<PassSession>, Arc<Server>) {
        let srv = Arc::new(srv);
        let s = PassSession::signed_out(Arc::new(Via(srv.clone(), "own")));
        let host = Arc::new(Via(srv.clone(), "host"));
        let r = s.continue_as(host, HOST.into(), ACCOUNT.into(), key, "iPhone".into());
        assert_eq!(s.is_signed_in(), matches!(r, Ok(ContinueResult::SignedIn)));
        assert_eq!(s.is_unlocked(), s.is_signed_in());
        (r, s, srv)
    }

    /// Runs into an error; its code and the server.
    fn fails(srv: Server) -> (String, Arc<Server>) {
        let (r, _, srv) = run_with(srv, plain());
        (r.unwrap_err().to_string(), srv)
    }

    #[test]
    fn signs_in_with_the_account_checked_before_the_proof() {
        for key_state in ["locked", "legacy"] {
            let (r, _, srv) = run_with(Server { key_state, ..Server::new() }, plain());
            assert_eq!(r.unwrap(), ContinueResult::SignedIn);
            let want = [("host", MINT, HOST), ("host", ME, NEW), ("host", START, NEW), ("host", FINISH, NEW), ("own", ME, NEW)];
            assert_eq!(srv.calls(), want.map(|(v, p, t)| (v, p.to_string(), Some(t.to_string()))));
        }
    }

    #[test]
    fn a_sealed_key_signs_in_and_only_opens_for_its_account() {
        let sealed = |account: &str| {
            let (secret, seal) = beebeeb_continue::seal(&MasterKey::from_bytes([7; 32]), account).unwrap();
            HostKey::Sealed { seal, secret: secret.to_vec() }
        };
        let (r, _, _) = run_with(Server::new(), sealed(ACCOUNT));
        assert_eq!(r.unwrap(), ContinueResult::SignedIn);
        for key in [sealed(OTHER), HostKey::Plain { master_key: vec![1; 5] }] {
            let (r, _, srv) = run_with(Server::new(), key);
            assert_eq!(r.unwrap_err().to_string(), "wrong_key");
            assert!(srv.calls().is_empty());
        }
    }

    #[test]
    fn a_refusal_of_the_host_session_makes_nothing() {
        for (host_status, code) in
            [(401, "host_signed_out"), (404, "app_session_off"), (403, "caller_not_proven"), (429, "rate_limited")]
        {
            let (got, srv) = fails(Server { host_status, ..Server::new() });
            assert_eq!(got, code);
            assert!(srv.calls().iter().all(|(via, _, t)| *via == "host" && t.as_deref() == Some(HOST)));
        }
    }

    #[test]
    fn a_session_that_may_not_be_used_is_ended_once() {
        for (srv, code) in [
            (Server { account: OTHER, ..Server::new() }, "other_account"),
            (Server { key_state: "weird", ..Server::new() }, "unexpected"),
            (Server { refuse_proof: true, ..Server::new() }, "wrong_key"),
        ] {
            let (got, srv) = fails(srv);
            assert_eq!(got, code);
            assert_eq!(srv.ended(), ["host"]);
        }
    }

    #[test]
    fn no_answer_half_way_ends_the_new_session() {
        for silent in [&[ME] as &[_], &[START], &[FINISH]] {
            let (got, srv) = fails(Server { silent, ..Server::new() });
            assert_eq!(got, "offline");
            assert_eq!(srv.ended(), ["host"]);
        }
        let (got, srv) = fails(Server { silent: &[MINT], ..Server::new() });
        assert_eq!((got.as_str(), srv.ended().len()), ("offline", 0));
        // The end got no answer either: once more, and no more than that.
        let (got, srv) = fails(Server { silent: &[START, LOGOUT], ..Server::new() });
        assert_eq!((got.as_str(), srv.ended().len()), ("offline", 2));
    }

    #[test]
    fn without_pass_or_without_its_products_the_new_session_is_ended_last() {
        let (r, _, srv) = run_with(Server { products: (200, r#"["drive"]"#), ..Server::new() }, plain());
        assert_eq!(r.unwrap(), ContinueResult::NotEnabled);
        assert_eq!(srv.ended(), ["own"]);
        assert_eq!(srv.calls().last().unwrap().1, LOGOUT);
        let (got, srv) = fails(Server { products: (500, "[]"), ..Server::new() });
        assert!(got.contains("500"), "{got}");
        assert_eq!(srv.ended(), ["own"]);
        assert_eq!(srv.calls().last().unwrap().1, LOGOUT);
    }

    #[test]
    fn asks_who_and_whether_on_the_fetch_of_the_host() {
        for (host_status, on) in [(200, true), (401, true), (404, false), (500, true)] {
            let srv = Arc::new(Server { host_status, ..Server::new() });
            assert_eq!(continue_is_on(Arc::new(Via(srv.clone(), "host")), ACCOUNT.into()), on);
            assert_eq!(srv.calls(), [("host", MINT.to_string(), None)]);
        }
        let email = |host_status| {
            let srv = Arc::new(Server { host_status, ..Server::new() });
            drive_account_email(Arc::new(Via(srv, "host")), HOST.into())
        };
        assert_eq!(email(200).unwrap(), "a@beebeeb.io");
        assert_eq!(email(401).unwrap_err().to_string(), "host_signed_out");
    }

    #[test]
    fn an_open_session_leaves_a_card_that_opens() {
        let (_, s, _) = run_with(Server::new(), plain());
        let card = s.shared_card().ok().unwrap();
        assert_eq!((card.user_id.as_str(), card.email.as_str(), card.token.as_str()), (ACCOUNT, "a@beebeeb.io", NEW));
        let key = beebeeb_continue::open(&card.secret, &card.seal, ACCOUNT).unwrap();
        assert_eq!(*key.to_bytes(), [7; 32]);
        assert_eq!(s.shared_card_session().as_deref(), Some(SESSION));
        s.lock();
        assert_eq!(s.shared_card().err().unwrap().to_string(), "locked");
        let none = PassSession::signed_out(Arc::new(Via(Arc::new(Server::new()), "own")));
        assert_eq!(none.shared_card().err().unwrap().to_string(), "signed_out");
        assert!(none.shared_card_session().is_none());
    }
}
