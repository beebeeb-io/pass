//! The HTTP side of the desktop app: one driver shared by the sign-in session and the sync transport.
//!
//! `beebeeb-pass` speaks to the server through `HttpDriver`. The real backend is its blocking `UreqDriver`; the
//! tests plug in an in-memory server through the same `Backend` seam, so no test touches the network.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use beebeeb_pass::access::{PassAccess, PassState, plan_refusal};
use beebeeb_pass::error::TransportError;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::http::native::UreqDriver;

/// This app knows the offline state (contracts/pass-plan.md of the server). The crate sends it under /v1/pass/ only.
const PASS_SIGN: (&str, &str) = ("X-Beebeeb-Capabilities", "pass-offline");

/// This app's name for the server, in the header `X-Beebeeb-Client`.
const CLIENT: &str = if cfg!(target_os = "macos") {
    "pass-desktop-mac"
} else if cfg!(windows) {
    "pass-desktop-windows"
} else {
    "pass-desktop-linux"
};

/// The plan state and the last refusal, shared by every clone of a `Net`.
#[derive(Default)]
struct Plan {
    access: Option<PassAccess>,
    refused: Option<PassState>,
}

/// The production API root (core's request paths are `/api/v1/...`; the driver strips the `/api`).
pub const DEFAULT_API: &str = "https://api.beebeeb.io";

/// The dev API (`make dev-native`): what debug builds use when `BEEBEEB_API` is not set.
pub const DEV_API: &str = "http://localhost:3001";

/// The origin used without `BEEBEEB_API`: the dev API in debug builds, production in release builds.
pub const fn default_origin() -> &'static str {
    if cfg!(debug_assertions) {
        DEV_API
    } else {
        DEFAULT_API
    }
}

/// The API root: `BEEBEEB_API` (an origin such as `http://localhost:3001`) or the build's default, plus `/api`.
pub fn api_base() -> String {
    let origin = std::env::var("BEEBEEB_API")
        .ok()
        .filter(|s| !s.trim().is_empty());
    format!(
        "{}/api",
        origin
            .as_deref()
            .unwrap_or(default_origin())
            .trim()
            .trim_end_matches('/')
    )
}

/// What answers a request: the network, or a fake in tests.
pub trait Backend: Send + Sync {
    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError>;
    /// A JSON request with extra headers (`X-Confirm-Token`). Backends without them refuse, so a gated call never
    /// goes out without its header.
    fn call_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        if headers.is_empty() {
            return self.call(method, path, body);
        }
        Err(TransportError::Network(
            "extra request headers are not supported by this backend".into(),
        ))
    }
    /// A binary request (attachment chunks). Backends that only speak JSON refuse.
    fn call_bytes(
        &self,
        _method: &str,
        _path: &str,
        _body: Option<Vec<u8>>,
        _content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        Err(TransportError::Network(
            "binary requests are not supported by this backend".into(),
        ))
    }
    fn set_token(&self, token: Option<&str>);
    /// Another client of the same server, with a token of its own; a fake has none.
    fn apart(&self) -> Option<Net> {
        None
    }
    /// What time it is by the server (unix ms), once it answered; a fake has no clock.
    fn server_now_ms(&self) -> Option<i64> {
        None
    }
}

/// Cloneable handle: `AuthSession` and the sync transport each hold one.
#[derive(Clone)]
pub struct Net {
    backend: Arc<dyn Backend>,
    /// The session token last set, so it can be sealed into the keybag (the driver keeps its own copy).
    token: Arc<Mutex<Option<String>>>,
    plan: Arc<Mutex<Plan>>,
    /// When set and true, no request goes out any more: the session was locked.
    over: Option<Arc<AtomicBool>>,
}

impl Net {
    pub fn new(backend: impl Backend + 'static) -> Self {
        Net {
            backend: Arc::new(backend),
            token: Arc::new(Mutex::new(None)),
            plan: Arc::new(Mutex::new(Plan::default())),
            over: None,
        }
    }

    /// The real server at `base` (ending at the API root, see [`api_base`]).
    pub fn live(base: &str) -> Self {
        Net::new(Live(
            UreqDriver::new(base, "")
                .signed(PASS_SIGN.0, PASS_SIGN.1)
                .named(CLIENT),
            base.to_string(),
        ))
    }

    /// A client of its own for one last call with `token`, while the session goes on with something else.
    pub fn apart(&self, token: &str) -> Option<Self> {
        let net = self.backend.apart()?;
        net.set_token(Some(token));
        Some(net)
    }

    /// A client of this one over the same backend, token and plan, that stops going out once `over` is true: each call
    /// but a DELETE then answers `TransportError::Network("locked")` without a request.
    pub fn until(&self, over: Arc<AtomicBool>) -> Net {
        Net {
            backend: self.backend.clone(),
            token: self.token.clone(),
            plan: self.plan.clone(),
            over: Some(over),
        }
    }

    /// As `until`, over a driver with its own copy of the token: a lock does not take that away, so an unfinished file
    /// can still be taken back.
    pub fn until_own(&self, over: Arc<AtomicBool>) -> Net {
        match self.token().and_then(|t| self.apart(&t)) {
            Some(own) => Net {
                plan: self.plan.clone(),
                over: Some(over),
                ..own
            },
            None => self.until(over),
        }
    }

    /// Refuses once `over` is true. A DELETE still goes out: it takes back what a stopped job left on the server.
    fn closed(&self, method: &str) -> Result<(), TransportError> {
        if method != "DELETE" && self.over.as_ref().is_some_and(|o| o.load(Ordering::SeqCst)) {
            return Err(TransportError::Network("locked".into()));
        }
        Ok(())
    }

    pub fn set_token(&self, token: Option<&str>) {
        *self
            .token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = token.map(str::to_string);
        self.backend.set_token(token);
    }

    /// What time it is by the server (unix ms), once it answered.
    pub fn server_now_ms(&self) -> Option<i64> {
        self.backend.server_now_ms()
    }

    pub fn token(&self) -> Option<String> {
        self.token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn access(&self) -> Option<PassAccess> {
        self.plan
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .access
            .clone()
    }

    pub fn pass_state(&self) -> Option<PassState> {
        self.access().map(|a| a.state)
    }

    /// The state known now; any refusal heard before it is forgotten.
    pub fn set_access(&self, access: Option<PassAccess>) {
        let mut plan = self
            .plan
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        plan.access = access;
        plan.refused = None;
    }

    /// The refusal heard since the last look (`plan_refusal`), once.
    pub fn take_refusal(&self) -> Option<PassState> {
        self.plan
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .refused
            .take()
    }

    /// Every answer from the server passes here: a refusal of the plan is kept for the window.
    fn heard(&self, status: u16, body: &str) {
        if let Some(said) = plan_refusal(status, body) {
            self.plan
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .refused = Some(said);
        }
    }
}

impl HttpDriver for Net {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.closed(method)?;
        let answer = self.backend.call(method, path, body)?;
        self.heard(answer.0, &answer.1);
        Ok(answer)
    }

    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        self.closed(method)?;
        let answer = self
            .backend
            .call_with_headers(method, path, body, headers)?;
        self.heard(answer.0, &answer.1);
        Ok(answer)
    }

    async fn request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        self.closed(method)?;
        let answer = self.backend.call_bytes(method, path, body, content_type)?;
        if answer.0 == 403
            && let Ok(text) = String::from_utf8(answer.1.clone())
        {
            self.heard(403, &text);
        }
        Ok(answer)
    }

    fn set_session_token(&self, token: Option<&str>) {
        self.set_token(token);
    }
}

/// The driver and the API root it was made for.
struct Live(UreqDriver, String);

impl Backend for Live {
    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        block_on(self.0.request(method, path, body))
    }

    fn call_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        block_on(self.0.request_with_headers(method, path, body, headers))
    }

    fn call_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        block_on(self.0.request_bytes(method, path, body, content_type))
    }

    fn set_token(&self, token: Option<&str>) {
        self.0.set_session_token(token);
    }

    fn apart(&self) -> Option<Net> {
        Some(Net::live(&self.1))
    }

    fn server_now_ms(&self) -> Option<i64> {
        self.0.server_now_ms()
    }
}

/// Minimal executor: every driver here answers without ever pending (blocking I/O), so one poll finishes.
pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_base_ends_at_the_api_root() {
        // The env var is not set in tests; the default is the build's origin.
        if std::env::var("BEEBEEB_API").is_err() {
            assert_eq!(api_base(), format!("{}/api", default_origin()));
        }
    }

    #[test]
    fn default_origin_is_dev_in_debug_and_production_in_release() {
        if cfg!(debug_assertions) {
            assert_eq!(default_origin(), "http://localhost:3001");
        } else {
            assert_eq!(default_origin(), "https://api.beebeeb.io");
        }
        assert_eq!(DEFAULT_API, "https://api.beebeeb.io");
    }
}

/// An in-memory Pass server for tests: the `/v1/pass/...` routes, with switches for "offline" and "session gone".
#[cfg(test)]
pub mod fake {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};

    use beebeeb_pass::api::{
        CreateVault, ItemRow, ItemsResponse, PutItem, Role, VaultList, VaultRow,
    };
    use uuid::Uuid;

    use super::*;

    #[derive(Default)]
    struct Vault {
        row: Option<VaultRow>,
        revision: u64,
        items: HashMap<Uuid, (u64, Option<String>)>,
    }

    #[derive(Default)]
    struct Inner {
        vaults: Vec<Vault>,
        calls: u32,
        puts: u32,
        /// Go offline once this many item PUTs have landed.
        offline_after_puts: Option<u32>,
        /// The account master the key-proof route accepts (`None`: any proof is refused).
        proof_master: Option<[u8; 32]>,
        /// Attachments by (vault, item, attachment id).
        atts: HashMap<(Uuid, Uuid, String), Att>,
    }

    #[derive(Default)]
    struct Att {
        chunks: u32,
        frames: HashMap<u32, Vec<u8>>,
        complete: bool,
    }

    const PROOF_NONCE: [u8; 32] = [3; 32];
    const PROOF_PUBLIC: [u8; 32] = [9; 32];
    const PROOF_SESSION: Uuid = Uuid::from_u128(0x5e55);
    const PROOF_ACCOUNT: Uuid = Uuid::from_u128(0xacc0);

    /// Cheap to clone: every clone is the same server.
    #[derive(Clone, Default)]
    pub struct Server {
        inner: Arc<Mutex<Inner>>,
        pub offline: Arc<AtomicBool>,
        pub session_gone: Arc<AtomicBool>,
    }

    impl Server {
        pub fn calls(&self) -> u32 {
            self.inner.lock().unwrap().calls
        }

        /// The key-proof route accepts only a proof made with this master.
        pub fn seed_proof(&self, master: &beebeeb_core::kdf::MasterKey) {
            self.inner.lock().unwrap().proof_master = Some(*master.to_bytes());
        }

        /// The key-proof route accepts only a proof made with the master of these 12 words.
        pub fn seed_phrase(&self, phrase: &str) {
            self.seed_proof(&beebeeb_pass::auth::master_from_phrase(phrase).unwrap());
        }

        /// Item PUTs that reached the server.
        pub fn puts(&self) -> u32 {
            self.inner.lock().unwrap().puts
        }

        /// Set `offline` once `n` item PUTs have landed.
        pub fn offline_after_puts(&self, n: u32) {
            self.inner.lock().unwrap().offline_after_puts = Some(n);
        }

        /// Live item rows across every vault.
        pub fn item_rows(&self) -> usize {
            let g = self.inner.lock().unwrap();
            g.vaults
                .iter()
                .map(|v| v.items.values().filter(|(_, c)| c.is_some()).count())
                .sum()
        }

        /// Overwrite one stored item's ciphertext (a corrupted server row).
        pub fn corrupt_one_item(&self) {
            let mut g = self.inner.lock().unwrap();
            for v in &mut g.vaults {
                if let Some((_, ct)) = v.items.values_mut().find(|(_, c)| c.is_some()) {
                    *ct = Some("AAAA".into());
                    return;
                }
            }
        }

        /// Every ciphertext the server holds, to prove it never sees a title.
        pub fn stored_text(&self) -> String {
            let g = self.inner.lock().unwrap();
            let mut out = String::new();
            for v in &g.vaults {
                if let Some(r) = &v.row {
                    out += &format!("{} {} ", r.wrapped_key, r.encrypted_meta);
                }
                for (_, ct) in v.items.values() {
                    out += ct.as_deref().unwrap_or("");
                }
            }
            out
        }
    }

    fn json<T: serde::Serialize>(status: u16, v: &T) -> Result<(u16, String), TransportError> {
        Ok((status, serde_json::to_string(v).unwrap()))
    }

    impl Backend for Server {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            if self.offline.load(Ordering::SeqCst) {
                return Err(TransportError::Network("connection refused".into()));
            }
            if self.session_gone.load(Ordering::SeqCst) {
                return Ok((401, "{}".into()));
            }
            let mut g = self.inner.lock().unwrap();
            g.calls += 1;
            let (path, query) = path.split_once('?').unwrap_or((path, ""));
            let q = |k: &str| {
                query.split('&').find_map(|p| {
                    p.strip_prefix(&format!("{k}="))
                        .map(|v| v.parse::<u64>().unwrap())
                })
            };
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            match (method, parts.as_slice()) {
                ("POST", ["v1", "auth", "key-proof", "start"]) => {
                    // Without padding, as the server sends it: core takes nothing else.
                    let b64 = |b: &[u8]| beebeeb_pass::api::b64(b).trim_end_matches('=').to_string();
                    json(
                        200,
                        &serde_json::json!({
                            "session_id": PROOF_SESSION.to_string(),
                            "account_id": PROOF_ACCOUNT.to_string(),
                            "nonce": b64(&PROOF_NONCE),
                            "server_public_key": b64(&PROOF_PUBLIC),
                        }),
                    )
                }
                ("POST", ["v1", "auth", "key-proof", "finish"]) => {
                    use beebeeb_core::key_proof::{
                        KeyProofBinding, KeyProofChallenge, answer_challenge,
                    };
                    let Some(m) = g.proof_master else {
                        return Ok((401, "{}".into()));
                    };
                    let master = beebeeb_core::kdf::MasterKey::from_bytes(m);
                    let want = answer_challenge(
                        &master,
                        KeyProofBinding::Session {
                            session_id: PROOF_SESSION.as_bytes(),
                            account_id: PROOF_ACCOUNT.as_bytes(),
                        },
                        &KeyProofChallenge::from_parts(PROOF_NONCE, PROOF_PUBLIC),
                    )
                    .unwrap();
                    let sent: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
                    let mut r = sent["response"].as_str().unwrap_or("").to_string();
                    while !r.len().is_multiple_of(4) {
                        r.push('=');
                    }
                    if beebeeb_pass::api::unb64(&r).is_ok_and(|b| b == want.as_bytes()) {
                        json(200, &serde_json::json!({}))
                    } else {
                        Ok((401, "{}".into()))
                    }
                }
                ("POST", ["v1", "pass", "vaults", v, "items", i, "attachments"]) => {
                    let key = |a: &str| (v.parse().unwrap(), i.parse().unwrap(), a.to_string());
                    let b: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
                    let aid = b["attachment_id"].as_str().unwrap_or("").to_string();
                    let chunks = b["chunks"].as_u64().unwrap_or(0) as u32;
                    let size = b["size"].as_u64().unwrap_or(0);
                    if chunks < 1 || size < 1 || g.atts.contains_key(&key(&aid)) {
                        return Ok((400, "{}".into()));
                    }
                    g.atts.insert(
                        key(&aid),
                        Att {
                            chunks,
                            ..Att::default()
                        },
                    );
                    json(
                        201,
                        &serde_json::json!({"attachment_id": aid, "size": size, "chunks": chunks, "status": "pending"}),
                    )
                }
                (
                    "POST",
                    [
                        "v1",
                        "pass",
                        "vaults",
                        v,
                        "items",
                        i,
                        "attachments",
                        aid,
                        "complete",
                    ],
                ) => {
                    let k = (v.parse().unwrap(), i.parse().unwrap(), aid.to_string());
                    let Some(a) = g.atts.get_mut(&k) else {
                        return Ok((404, "{}".into()));
                    };
                    if (0..a.chunks).any(|n| !a.frames.contains_key(&n)) {
                        return Ok((400, "{}".into()));
                    }
                    a.complete = true;
                    json(
                        200,
                        &serde_json::json!({"attachment_id": aid, "status": "complete"}),
                    )
                }
                ("DELETE", ["v1", "pass", "vaults", v, "items", i, "attachments", aid]) => {
                    let k = (v.parse().unwrap(), i.parse().unwrap(), aid.to_string());
                    if g.atts.remove(&k).is_none() {
                        return Ok((404, "{}".into()));
                    }
                    Ok((204, String::new()))
                }
                ("GET", ["v1", "pass", "settings"]) => {
                    json(200, &serde_json::json!({"travel_mode": false}))
                }
                ("GET", ["v1", "pass", "vaults"]) => {
                    let vaults = g
                        .vaults
                        .iter()
                        .filter_map(|v| {
                            v.row.clone().map(|r| VaultRow {
                                revision: v.revision,
                                ..r
                            })
                        })
                        .collect();
                    json(200, &VaultList { vaults })
                }
                ("POST", ["v1", "pass", "vaults"]) => {
                    let c: CreateVault = serde_json::from_str(&body.unwrap()).unwrap();
                    let row = VaultRow {
                        id: c.id,
                        role: Role::Owner,
                        wrapped_key: c.wrapped_key,
                        encrypted_meta: c.encrypted_meta,
                        revision: 1,
                        created_at: None,
                        travel_safe: None,
                    };
                    g.vaults.push(Vault {
                        row: Some(row),
                        revision: 1,
                        items: HashMap::new(),
                    });
                    json(201, &serde_json::json!({ "revision": 1 }))
                }
                ("GET", ["v1", "pass", "vaults", id, "items"]) => {
                    let id: Uuid = id.parse().unwrap();
                    let since = q("since").unwrap_or(0);
                    let v = g
                        .vaults
                        .iter()
                        .find(|v| v.row.as_ref().is_some_and(|r| r.id == id))
                        .unwrap();
                    let items = v
                        .items
                        .iter()
                        .filter(|(_, (rev, _))| *rev > since)
                        .map(|(i, (rev, ct))| ItemRow {
                            id: *i,
                            revision: *rev,
                            deleted: ct.is_none(),
                            ciphertext: ct.clone(),
                        })
                        .collect();
                    json(
                        200,
                        &ItemsResponse {
                            items,
                            revision: v.revision,
                        },
                    )
                }
                ("PUT", ["v1", "pass", "vaults", id, "items", item]) => {
                    let (id, item): (Uuid, Uuid) = (id.parse().unwrap(), item.parse().unwrap());
                    let put: PutItem = serde_json::from_str(&body.unwrap()).unwrap();
                    if g.offline_after_puts.is_some_and(|n| g.puts >= n) {
                        self.offline.store(true, Ordering::SeqCst);
                        g.offline_after_puts = None;
                        return Err(TransportError::Network("connection refused".into()));
                    }
                    g.puts += 1;
                    let v = g
                        .vaults
                        .iter_mut()
                        .find(|v| v.row.as_ref().is_some_and(|r| r.id == id))
                        .unwrap();
                    let cur = v.items.get(&item).map_or(0, |(r, _)| *r);
                    if put.base_revision != cur {
                        return json(409, &serde_json::json!({ "current_revision": v.revision }));
                    }
                    v.revision += 1;
                    v.items.insert(item, (v.revision, Some(put.ciphertext)));
                    json(200, &serde_json::json!({ "revision": v.revision }))
                }
                ("DELETE", ["v1", "pass", "vaults", id, "items", item]) => {
                    let (id, item): (Uuid, Uuid) = (id.parse().unwrap(), item.parse().unwrap());
                    let v = g
                        .vaults
                        .iter_mut()
                        .find(|v| v.row.as_ref().is_some_and(|r| r.id == id))
                        .unwrap();
                    v.revision += 1;
                    v.items.insert(item, (v.revision, None));
                    json(200, &serde_json::json!({ "revision": v.revision }))
                }
                // A vault with no one but its owner in it (the merge asks before it puts a key entry in).
                ("GET", ["v1", "pass", "vaults", _, "members"]) => {
                    json(200, &serde_json::json!({ "members": [], "invites": [] }))
                }
                _ => Ok((404, "{}".into())),
            }
        }

        fn call_bytes(
            &self,
            method: &str,
            path: &str,
            body: Option<Vec<u8>>,
            _content_type: Option<&str>,
        ) -> Result<(u16, Vec<u8>), TransportError> {
            if self.offline.load(Ordering::SeqCst) {
                return Err(TransportError::Network("connection refused".into()));
            }
            if self.session_gone.load(Ordering::SeqCst) {
                return Ok((401, b"{}".to_vec()));
            }
            let mut g = self.inner.lock().unwrap();
            g.calls += 1;
            let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
            match (method, parts.as_slice()) {
                (
                    "PUT",
                    [
                        "v1",
                        "pass",
                        "vaults",
                        v,
                        "items",
                        i,
                        "attachments",
                        aid,
                        "chunks",
                        n,
                    ],
                ) => {
                    let k = (v.parse().unwrap(), i.parse().unwrap(), aid.to_string());
                    let n: u32 = n.parse().unwrap();
                    let body = body.unwrap_or_default();
                    let Some(a) = g.atts.get_mut(&k) else {
                        return Ok((404, b"{}".to_vec()));
                    };
                    if a.complete || n >= a.chunks || body.is_empty() {
                        return Ok((400, b"{}".to_vec()));
                    }
                    a.frames.insert(n, body);
                    Ok((204, Vec::new()))
                }
                (
                    "GET",
                    [
                        "v1",
                        "pass",
                        "vaults",
                        v,
                        "items",
                        i,
                        "attachments",
                        aid,
                        "chunks",
                        n,
                    ],
                ) => {
                    let k = (v.parse().unwrap(), i.parse().unwrap(), aid.to_string());
                    let n: u32 = n.parse().unwrap();
                    match g.atts.get(&k).and_then(|a| a.frames.get(&n)) {
                        Some(f) => Ok((200, f.clone())),
                        None => Ok((404, b"{}".to_vec())),
                    }
                }
                _ => Ok((404, b"{}".to_vec())),
            }
        }

        fn set_token(&self, _token: Option<&str>) {}
    }
}
