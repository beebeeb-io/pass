//! Sign in on a new browser by approval from a signed-in device (QR + typed code), core `device_link`.
use serde::{Deserialize, Serialize};

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

/// The new device's start: the QR is one SVG path string (`qrcode`, no image features).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkStart {
    pub link_id: String,
    pub qr_svg_path: String,
    pub size: u32,
    /// Short code to type on the approving device.
    pub code: String,
    /// Anonymous link only: the relay's pairing code (`XXXXX-XXXXX`) the approver types to find this
    /// link without scanning. Grants nothing by itself; empty for a signed-in start.
    #[serde(default)]
    pub pairing_code: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkStatus {
    Waiting,
    Approved,
    Denied,
    Expired,
}

/// What the approving device shows before it approves: which device asks, when, from roughly where.
/// Times are unix seconds. `country` is an ISO alpha-2 code (the server never sends an IP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRequestInfo {
    pub link_id: String,
    pub device_name: String,
    pub device_kind: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub status: String,
    pub country: Option<String>,
}

/// A request waiting for this (approving) device.
pub type PendingLink = LinkRequestInfo;

use std::cell::RefCell;
use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::device_link::{
    AccountKeyMaterial, ConfirmedTypedApproval, NewDeviceLink, PakeSealedAccountKeyMaterial,
    SealedAccountKeyMaterial, TypedCodeApprover, TypedCodeReceiver,
};
use beebeeb_core::kdf::MasterKey;
use uuid::Uuid;
use zeroize::Zeroizing;

/// `PassError::Auth` code of [`link_approve_typed_with_master`] while the new device has not answered yet:
/// call it again a moment later (same link id; the typed code is not asked again).
pub const LINK_WAITING: &str = "link_waiting";

// Link state lives between calls (the exported functions are free functions). The runtime is
// single-threaded in the browser; elsewhere each thread has its own map.
enum NewState {
    /// Started; the QR or typed path may still be taken.
    Started(NewDeviceLink),
    /// The approver's typed-code message was answered; waiting for the sealed key.
    Typed(TypedCodeReceiver),
    /// Key received, waiting for [`link_finish`].
    Approved(MasterKey),
}

enum ApproverState {
    /// Our message went out; the new device has not answered (or we have not read it) yet.
    Started { approver: TypedCodeApprover },
    /// The new device's answer was confirmed (it knew the code); the short code comes from the confirmed key.
    Confirmed(ConfirmedTypedApproval),
}

thread_local! {
    /// Per-link bearer secret of a link started without sign-in (new device only).
    static ANON_SECRETS: RefCell<HashMap<String, Zeroizing<String>>> = RefCell::new(HashMap::new());
    /// Session minted for an approved anonymous link, until [`link_finish_device`] adopts it.
    static ANON_SESSIONS: RefCell<HashMap<String, Zeroizing<String>>> = RefCell::new(HashMap::new());
    /// Short code (from the PAKE transcript) of a new-device link, once the approver answered.
    static SHORT_CODES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static NEW: RefCell<HashMap<String, NewState>> = RefCell::new(HashMap::new());
    static APPROVERS: RefCell<HashMap<String, ApproverState>> = RefCell::new(HashMap::new());
}

fn bad(what: &str) -> PassError {
    PassError::Format(what.to_string())
}

fn core_err<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Auth(e.to_string())
}

fn b64_fixed<const N: usize>(v: Option<&str>) -> Result<[u8; N], PassError> {
    b64_vec(v)?
        .try_into()
        .map_err(|_| bad("link: bad field length"))
}

fn b64_vec(v: Option<&str>) -> Result<Vec<u8>, PassError> {
    STANDARD
        .decode(v.ok_or_else(|| bad("link: missing field"))?)
        .map_err(|_| bad("link: bad base64"))
}

/// A path segment must be one plain id: no `/`, `?`, `..`.
fn seg(id: &str) -> Result<&str, PassError> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(bad("link: bad id"));
    }
    Ok(id)
}

/// Header carrying the per-link bearer secret of an anonymous link.
const SECRET_HEADER: &str = "X-Device-Link-Secret";

/// `call` for a new-device route: an anonymous link authenticates with its bearer secret, a signed-in one
/// with the driver's session.
async fn rcall<D: HttpDriver, R: serde::de::DeserializeOwned>(
    driver: &D,
    id: &str,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<R, PassError> {
    let secret: Option<Zeroizing<String>> = ANON_SECRETS.with(|m| m.borrow().get(id).cloned());
    let Some(secret) = secret else {
        return call(driver, method, path, body).await;
    };
    let (status, text) = driver
        .request_with_headers(
            method,
            path,
            body.map(|b| b.to_string()),
            &[(SECRET_HEADER, secret.as_str())],
        )
        .await?;
    Ok(crate::http::parse(status, &text)?)
}

async fn call<D: HttpDriver, R: serde::de::DeserializeOwned>(
    driver: &D,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<R, PassError> {
    let (status, text) = driver
        .request(method, path, body.map(|b| b.to_string()))
        .await?;
    Ok(crate::http::parse(status, &text)?)
}

#[derive(Deserialize)]
struct StartAnswer {
    #[serde(default)]
    id: String,
}

#[derive(Deserialize)]
struct ResultAnswer {
    status: String,
    #[serde(default)]
    approver_public: Option<String>,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    ciphertext: Option<String>,
    /// Only an anonymous link, once, with the approval: the session minted for this device.
    #[serde(default)]
    session_token: Option<Zeroizing<String>>,
}

#[derive(Deserialize)]
struct PakeAnswer {
    status: String,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct DetailAnswer {
    session_id: String,
    device_name: String,
    status: String,
}

#[derive(Deserialize)]
struct PendingAnswer {
    #[serde(default)]
    links: Vec<PendingRow>,
}

#[derive(Deserialize)]
struct PendingRow {
    id: String,
    device_name: String,
    #[serde(default)]
    device_kind: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    expires_at: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    country: Option<String>,
}

impl From<PendingRow> for LinkRequestInfo {
    fn from(r: PendingRow) -> Self {
        LinkRequestInfo {
            link_id: r.id,
            device_name: r.device_name,
            device_kind: r.device_kind,
            created_at: unix_seconds(&r.created_at),
            expires_at: unix_seconds(&r.expires_at),
            status: r.status,
            country: r.country.filter(|c| !c.is_empty()),
        }
    }
}

/// RFC 3339 (`2026-11-17T10:20:30.123Z`) to unix seconds; 0 when it does not parse.
fn unix_seconds(ts: &str) -> i64 {
    fn num(s: &str) -> Option<i64> {
        s.parse().ok()
    }
    let parse = || -> Option<i64> {
        let (date, time) = ts.split_once('T')?;
        let mut d = date.split('-');
        let (y, m, dd) = (num(d.next()?)?, num(d.next()?)?, num(d.next()?)?);
        let mut t = time.get(..8)?.split(':');
        let (h, mi, sec) = (num(t.next()?)?, num(t.next()?)?, num(t.next()?)?);
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * ((m + 9) % 12) + 2) / 5 + dd - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Some((era * 146097 + doe - 719468) * 86400 + h * 3600 + mi * 60 + sec)
    };
    parse().unwrap_or(0)
}

/// The QR as one SVG path (`M x y h<run>v1h-<run>z` per run of dark modules, quiet zone of 4 modules
/// included) and the side length in modules, for `viewBox="0 0 size size"`.
fn qr_path(payload: &str) -> Result<(String, u32), PassError> {
    let code = qrcode::QrCode::new(payload.as_bytes())
        .map_err(|e| PassError::Format(format!("qr: {e}")))?;
    let w = code.width();
    let colors = code.to_colors();
    let quiet = 4usize;
    let mut path = String::new();
    for y in 0..w {
        let mut x = 0;
        while x < w {
            if colors[y * w + x] == qrcode::Color::Dark {
                let start = x;
                while x < w && colors[y * w + x] == qrcode::Color::Dark {
                    x += 1;
                }
                let run = x - start;
                path.push_str(&format!("M{} {}h{run}v1h-{run}z", start + quiet, y + quiet));
            } else {
                x += 1;
            }
        }
    }
    Ok((path, (w + 2 * quiet) as u32))
}

/// New device: registers the link request. The browser is already signed in with the password (the
/// driver holds the session); this holds the one-time keypair until [`link_finish`].
pub async fn link_start<D: HttpDriver>(
    driver: &D,
    device_name: &str,
) -> Result<LinkStart, PassError> {
    let id = Uuid::new_v4();
    let link = NewDeviceLink::generate(*id.as_bytes(), device_name)
        .map_err(|e| PassError::Format(e.to_string()))?;
    let body = serde_json::json!({
        "session_id": STANDARD.encode(id.as_bytes()),
        "public_key": STANDARD.encode(link.public_key()),
        "device_name": link.device_name(),
    });
    let answer: StartAnswer = call(driver, "POST", "/v1/devices/link/start", Some(body)).await?;
    let link_id = if answer.id.is_empty() {
        id.to_string()
    } else {
        answer.id
    };
    seg(&link_id)?;
    let (qr_svg_path, size) = qr_path(&link.qr_payload())?;
    let code = link.typed_code().to_string();
    NEW.with(|m| {
        m.borrow_mut()
            .insert(link_id.clone(), NewState::Started(link))
    });
    Ok(LinkStart {
        link_id,
        qr_svg_path,
        size,
        code,
        pairing_code: String::new(),
    })
}

/// New device: the text behind the QR of a started link (for tests and for hosts that draw it themselves).
pub fn link_qr_payload(link_id: &str) -> Option<String> {
    NEW.with(|m| match m.borrow().get(link_id) {
        Some(NewState::Started(l)) => Some(l.qr_payload()),
        _ => None,
    })
}

/// New device: abandon a link. Drops its state, an approved master key included, so a cancelled or
/// abandoned link leaves no key in memory. Unknown ids are a no-op.
pub fn link_cancel(link_id: &str) {
    NEW.with(|m| m.borrow_mut().remove(link_id));
    forget_anon(link_id);
}

/// Test hook: whether the anon bearer, the minted session and the short code are still held for a link.
#[doc(hidden)]
pub fn anon_held(link_id: &str) -> (bool, bool, bool) {
    (
        ANON_SECRETS.with(|m| m.borrow().contains_key(link_id)),
        ANON_SESSIONS.with(|m| m.borrow().contains_key(link_id)),
        SHORT_CODES.with(|m| m.borrow().contains_key(link_id)),
    )
}

fn forget_anon(link_id: &str) {
    ANON_SECRETS.with(|m| m.borrow_mut().remove(link_id));
    ANON_SESSIONS.with(|m| m.borrow_mut().remove(link_id));
    SHORT_CODES.with(|m| m.borrow_mut().remove(link_id));
}

/// Drops every link state on this thread: new-device links (an approved master key included) and approver
/// state. Called by the host's lock and sign-out so no key outlives the session.
pub fn link_clear_all() {
    NEW.with(|m| m.borrow_mut().clear());
    APPROVERS.with(|m| m.borrow_mut().clear());
    ANON_SECRETS.with(|m| m.borrow_mut().clear());
    ANON_SESSIONS.with(|m| m.borrow_mut().clear());
    SHORT_CODES.with(|m| m.borrow_mut().clear());
}

/// New device: one poll. Also answers the approver's typed-code message when it has arrived.
/// A wrong code or tampered answer is an error (the state is dropped); the approver side denies the
/// link, so a poll then reports `Denied`.
pub async fn link_poll<D: HttpDriver>(driver: &D, link_id: &str) -> Result<LinkStatus, PassError> {
    let id = seg(link_id)?;
    let state = NEW
        .with(|m| m.borrow_mut().remove(id))
        .ok_or_else(|| bad("link: unknown link"))?;
    let (res, keep) = poll_step(driver, id, state).await;
    if let Some(k) = keep {
        NEW.with(|m| m.borrow_mut().insert(id.to_string(), k));
    }
    res
}

async fn poll_step<D: HttpDriver>(
    driver: &D,
    id: &str,
    state: NewState,
) -> (Result<LinkStatus, PassError>, Option<NewState>) {
    let state = match state {
        // Already received: stays approved until finish.
        s @ NewState::Approved(_) => return (Ok(LinkStatus::Approved), Some(s)),
        s => s,
    };
    let mut result: ResultAnswer = match rcall(
        driver,
        id,
        "GET",
        &format!("/v1/devices/link/{id}/result"),
        None,
    )
    .await
    {
        Ok(r) => r,
        // An anonymous link that expired or was already consumed answers 410.
        Err(PassError::Transport(crate::error::TransportError::Http { status: 410, .. })) => {
            forget_anon(id);
            return (Ok(LinkStatus::Expired), None);
        }
        Err(e) => return (Err(e), Some(state)),
    };
    match result.status.as_str() {
        "pending" => {}
        "denied" => {
            forget_anon(id);
            return (Ok(LinkStatus::Denied), None);
        }
        "expired" => {
            forget_anon(id);
            return (Ok(LinkStatus::Expired), None);
        }
        "approved" => {
            // The answer carries the session once and the link is consumed: keep it before anything can fail.
            if let Some(t) = result.session_token.take() {
                ANON_SESSIONS.with(|m| m.borrow_mut().insert(id.to_string(), t));
            }
            let (res, keep) = approved_step(id, state, &result);
            if res.is_err() {
                // The key could not be opened: the minted session is useless to this device; end it.
                if let Some(t) = ANON_SESSIONS.with(|m| m.borrow().get(id).cloned()) {
                    logout_minted(driver, &t).await;
                }
                forget_anon(id);
            }
            return (res, keep);
        }
        _ => {
            forget_anon(id);
            return (Err(bad("link: link is no longer pending")), None);
        }
    }
    // Still pending: a typed-code approver may have spoken first.
    let NewState::Started(link) = state else {
        return (Ok(LinkStatus::Waiting), Some(state));
    };
    // `role` names the caller, not the message: the relay answers with the other side's message.
    let pake: PakeAnswer = match rcall(
        driver,
        id,
        "GET",
        &format!("/v1/devices/link/{id}/pake?role=new_device"),
        None,
    )
    .await
    {
        Ok(p) => p,
        // Cannot tell yet: keep the link.
        Err(e) => return (Err(e), Some(NewState::Started(link))),
    };
    if pake.status != "ready" {
        return (Ok(LinkStatus::Waiting), Some(NewState::Started(link)));
    }
    let message = match b64_vec(pake.message.as_deref()) {
        Ok(m) => m,
        Err(e) => return (Err(e), Some(NewState::Started(link))),
    };
    let (receiver, outbound) = match link.answer_typed_code(&message) {
        Ok(x) => x,
        Err(e) => {
            forget_anon(id);
            return (Err(core_err(e)), None);
        }
    };
    let short = receiver.short_code().to_string();
    let body = serde_json::json!({ "role": "new_device", "message": STANDARD.encode(&outbound) });
    match rcall::<D, serde_json::Value>(
        driver,
        id,
        "POST",
        &format!("/v1/devices/link/{id}/pake"),
        Some(body),
    )
    .await
    {
        Ok(_) => {
            SHORT_CODES.with(|m| m.borrow_mut().insert(id.to_string(), short));
            (Ok(LinkStatus::Waiting), Some(NewState::Typed(receiver)))
        }
        // The answer did not reach the relay and the link is consumed: the user starts a new link.
        Err(e) => {
            forget_anon(id);
            (Err(e), None)
        }
    }
}

/// Ends a session minted for an anonymous link that this device could not use (best effort).
async fn logout_minted<D: HttpDriver>(driver: &D, token: &str) {
    driver.set_session_token(Some(token));
    let _ = driver.request("POST", "/v1/auth/logout", None).await;
    driver.set_session_token(None);
}

fn approved_step(
    id: &str,
    state: NewState,
    r: &ResultAnswer,
) -> (Result<LinkStatus, PassError>, Option<NewState>) {
    let master = (|| -> Result<MasterKey, PassError> {
        let nonce = b64_fixed::<12>(r.nonce.as_deref())?;
        let ct = b64_vec(r.ciphertext.as_deref())?;
        let material: AccountKeyMaterial = match state {
            NewState::Started(link) => {
                // QR path: the approver's one-time public key travels with the sealed key.
                let approver_public = b64_fixed::<32>(r.approver_public.as_deref())?;
                let sealed = SealedAccountKeyMaterial::from_parts(
                    *link.qr().session_id(),
                    *link.public_key(),
                    approver_public,
                    nonce,
                    ct,
                )
                .map_err(core_err)?;
                link.open(sealed).map_err(core_err)?
            }
            NewState::Typed(receiver) => {
                if r.approver_public.is_some() {
                    return Err(bad("link: malformed answer"));
                }
                let sealed =
                    PakeSealedAccountKeyMaterial::from_parts(nonce, ct).map_err(core_err)?;
                receiver.open(sealed).map_err(core_err)?
            }
            NewState::Approved(_) => unreachable!("handled by the caller"),
        };
        Ok(material.into_master_key())
    })();
    let _ = id;
    match master {
        Ok(m) => (Ok(LinkStatus::Approved), Some(NewState::Approved(m))),
        Err(e) => (Err(e), None),
    }
}

/// New device, after `Approved`: seals the delivered key under `password`, unlocks `auth` with it and returns the `sealed` blob. Needs the browser's password sign-in.
pub async fn link_finish<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    link_id: &str,
    password: &str,
) -> Result<Vec<u8>, PassError> {
    let id = seg(link_id)?;
    let master = NEW.with(|m| {
        let mut m = m.borrow_mut();
        match m.remove(id) {
            Some(NewState::Approved(k)) => Ok(k),
            Some(other) => {
                m.insert(id.to_string(), other);
                Err(bad("link: not approved yet"))
            }
            None => Err(bad("link: unknown link")),
        }
    })?;
    let sealed = crate::persist::seal_master(password, &master);
    let unlocked = sealed.as_ref().ok().map(|_| auth.unlock(&master));
    match (sealed, unlocked) {
        (Ok(s), Some(Ok(()))) => Ok(s),
        (s, u) => {
            // Keep the key so the user can retry.
            NEW.with(|m| {
                m.borrow_mut()
                    .insert(id.to_string(), NewState::Approved(master))
            });
            Err(match (s, u) {
                (Err(e), _) => e,
                (_, Some(Err(e))) => e,
                _ => bad("link: finish failed"),
            })
        }
    }
}

/// New device, after [`link_finish`]: tells the relay the key was received (it drops the sealed blob).
/// Best effort for the caller: the key is already here.
pub async fn link_ack<D: HttpDriver>(driver: &D, link_id: &str) -> Result<(), PassError> {
    let id = seg(link_id)?;
    call::<D, serde_json::Value>(driver, "POST", &format!("/v1/devices/link/{id}/ack"), None)
        .await?;
    Ok(())
}

/// Approver: requests this account's devices have claimed and not yet approved (the notification path).
pub async fn link_pending<D: HttpDriver>(driver: &D) -> Result<Vec<LinkRequestInfo>, PassError> {
    let a: PendingAnswer = call(driver, "GET", "/v1/devices/links/pending", None).await?;
    Ok(a.links.into_iter().map(Into::into).collect())
}

/// Approver: what `link_id` is, before Face ID and approve. An unknown, expired, consumed or foreign
/// id is the same 404, so it is the same error here.
pub async fn link_lookup<D: HttpDriver>(
    driver: &D,
    link_id: &str,
) -> Result<LinkRequestInfo, PassError> {
    if link_id.is_empty()
        || !link_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(bad("link: bad link id"));
    }
    let r: PendingRow = call(driver, "GET", &format!("/v1/devices/link/{link_id}"), None).await?;
    Ok(r.into())
}

/// The 16-byte session id (base64) of what the approver scanned: the QR text (`beebeeb-link:v2:…`; core
/// refuses v1) or the bare base64 session id the host already parsed.
fn qr_session_id(scanned: &str) -> Result<String, PassError> {
    let scanned = scanned.trim();
    if scanned.starts_with("beebeeb-link:") {
        let qr = beebeeb_core::device_link::DeviceLinkQr::parse(scanned).map_err(core_err)?;
        return Ok(STANDARD.encode(qr.session_id()));
    }
    let raw = STANDARD
        .decode(scanned)
        .map_err(|_| bad("link: bad session id"))?;
    if raw.len() != 16 {
        return Err(bad("link: bad session id"));
    }
    Ok(STANDARD.encode(raw))
}

/// The 10 Crockford base32 characters of a typed pairing code (case, spaces and dashes ignored; I and L
/// read as 1, O as 0), as the relay hashes them; `None` when it cannot be one.
fn normalize_pairing_code(raw: &str) -> Option<String> {
    const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut out = String::with_capacity(10);
    for c in raw.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'I' | 'L' => '1',
            'O' => '0',
            c => c,
        };
        if !ALPHABET.contains(c) {
            return None;
        }
        out.push(c);
    }
    (out.len() == 10).then_some(out)
}

/// Approver: finds the link a QR names. `scanned` is the QR text (or its base64 session id); the relay
/// resolves it and answers the same 404 for an unknown, expired, consumed or foreign link. The returned
/// `link_id` is what every later call takes. The session must have proven the account key (the relay
/// refuses a legacy or impersonated one); [`link_claim_by_session`] does that first.
pub async fn link_lookup_by_session<D: HttpDriver>(
    driver: &D,
    scanned: &str,
) -> Result<LinkRequestInfo, PassError> {
    let body = serde_json::json!({ "session_id": qr_session_id(scanned)? });
    let r: PendingRow = call(
        driver,
        "POST",
        "/v1/devices/link/lookup-by-session",
        Some(body),
    )
    .await?;
    seg(&r.id)?;
    Ok(r.into())
}

/// Approver: finds the link whose new device shows `pairing_code` (any case, dash optional). Single use,
/// dies with the link; a wrong or spent code is the relay's usual 404, and attempts are rate limited.
pub async fn link_lookup_by_code<D: HttpDriver>(
    driver: &D,
    pairing_code: &str,
) -> Result<LinkRequestInfo, PassError> {
    let code = normalize_pairing_code(pairing_code).ok_or_else(|| bad("link: bad pairing code"))?;
    let r: PendingRow = call(
        driver,
        "POST",
        "/v1/devices/link/lookup-by-code",
        Some(serde_json::json!({ "code": code })),
    )
    .await?;
    seg(&r.id)?;
    Ok(r.into())
}

/// Approver: proves the key, finds the link by its QR and claims it (answers the new device's PAKE
/// message with the typed `code`). Then poll [`link_anon_review_session`] and approve with the returned id.
pub async fn link_claim_by_session<D: HttpDriver>(
    auth: &AuthSession<D>,
    scanned: &str,
    code: &str,
) -> Result<LinkRequestInfo, PassError> {
    let master = auth
        .master_key()
        .ok_or_else(|| PassError::Auth("master_key_unavailable".into()))?;
    prove_key(auth.driver(), master).await?;
    let info = link_lookup_by_session(auth.driver(), scanned).await?;
    approver_start(auth.driver(), &info.link_id, code).await?;
    Ok(info)
}

/// [`link_claim_by_session`] for a link found by its pairing code; the claim spends the code.
pub async fn link_claim_by_code<D: HttpDriver>(
    auth: &AuthSession<D>,
    pairing_code: &str,
    code: &str,
) -> Result<LinkRequestInfo, PassError> {
    let master = auth
        .master_key()
        .ok_or_else(|| PassError::Auth("master_key_unavailable".into()))?;
    prove_key(auth.driver(), master).await?;
    let info = link_lookup_by_code(auth.driver(), pairing_code).await?;
    approver_start(auth.driver(), &info.link_id, code).await?;
    Ok(info)
}

/// Approver: approves after the user typed the new device's `code`, with the account master key.
///
/// Resumable: the first call sends the approver's message; while the new device has not answered it
/// returns `PassError::Auth(LINK_WAITING)` and the host calls again a moment later (a wrong code ends the
/// attempt: the link is denied and the error is `confirmation_failed`).
pub async fn link_approve_typed_with_master<D: HttpDriver>(
    driver: &D,
    master: &MasterKey,
    link_id: &str,
    code: &str,
) -> Result<(), PassError> {
    let id = seg(link_id)?;
    if !APPROVERS.with(|m| m.borrow().contains_key(id)) {
        approver_start(driver, id, code).await?;
    }
    let pake: PakeAnswer = call(
        driver,
        "GET",
        &format!("/v1/devices/link/{id}/pake?role=approver"),
        None,
    )
    .await?;
    match pake.status.as_str() {
        "ready" => {}
        "pending" => return Err(PassError::Auth(LINK_WAITING.into())),
        _ => {
            APPROVERS.with(|m| m.borrow_mut().remove(id));
            return Err(bad("link: link is no longer pending"));
        }
    }
    let message = b64_vec(pake.message.as_deref())?;
    let confirmed = confirm_approver(driver, id, &message).await?;
    let copy = MasterKey::from_bytes(*master.to_bytes());
    let sealed = confirmed
        .seal(AccountKeyMaterial::from_master_key(copy))
        .map_err(core_err)?;
    let body = serde_json::json!({
        "nonce": STANDARD.encode(sealed.nonce()),
        "ciphertext": STANDARD.encode(sealed.ciphertext()),
    });
    call::<D, serde_json::Value>(
        driver,
        "POST",
        &format!("/v1/devices/link/{id}/approve"),
        Some(body),
    )
    .await?;
    Ok(())
}

/// The confirmed approval of link `id`: confirms the new device's `message` once (state `Started`), or takes
/// the one confirmed earlier by [`link_anon_review`]. A wrong code denies the link.
async fn confirm_approver<D: HttpDriver>(
    driver: &D,
    id: &str,
    message: &[u8],
) -> Result<ConfirmedTypedApproval, PassError> {
    let state = APPROVERS
        .with(|m| m.borrow_mut().remove(id))
        .ok_or_else(|| bad("link: unknown link"))?;
    let approver = match state {
        ApproverState::Confirmed(c) => return Ok(c),
        ApproverState::Started { approver, .. } => approver,
    };
    match approver.confirm(message) {
        Ok(c) => Ok(c),
        Err(e) => {
            // Wrong code or changed device facts: nothing is sealed and the new device sees the end.
            let _ = link_deny(driver, id).await;
            Err(match e {
                beebeeb_core::CoreError::Decryption => {
                    PassError::Auth("confirmation_failed".into())
                }
                e => core_err(e),
            })
        }
    }
}

/// Approver: reads the link, answers the new device's PAKE message with the typed `code` and stores the
/// approver state (the first step of [`link_approve_typed_with_master`]).
async fn approver_start<D: HttpDriver>(driver: &D, id: &str, code: &str) -> Result<(), PassError> {
    let d: DetailAnswer = call(driver, "GET", &format!("/v1/devices/link/{id}"), None).await?;
    if d.status != "pending" {
        return Err(bad("link: link is no longer pending"));
    }
    let session_id = b64_fixed::<16>(Some(&d.session_id))?;
    let (approver, outbound) =
        TypedCodeApprover::start(code, &session_id, &d.device_name).map_err(core_err)?;
    let body = serde_json::json!({ "role": "approver", "message": STANDARD.encode(&outbound) });
    call::<D, serde_json::Value>(
        driver,
        "POST",
        &format!("/v1/devices/link/{id}/pake"),
        Some(body),
    )
    .await?;
    APPROVERS.with(|m| {
        m.borrow_mut()
            .insert(id.to_string(), ApproverState::Started { approver })
    });
    Ok(())
}

/// What the approver of an anonymous link checks before approving.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnonReview {
    pub device_name: String,
    /// Six digits from the PAKE transcript; the new device shows the same code.
    pub short_code: String,
}

/// Approver of a link a device started without signing in (`link_id` from its QR): answers its PAKE message
/// with the typed `code` and, once the new device has answered, returns its name and the short code to
/// compare. `None`: the new device has not answered yet, call again shortly. Approving is then
/// [`link_approve_typed_with_master`] with the same id and code (it deny-and-drops on a wrong code).
pub async fn link_anon_review<D: HttpDriver>(
    driver: &D,
    link_id: &str,
    code: &str,
) -> Result<Option<AnonReview>, PassError> {
    let id = seg(link_id)?;
    if !APPROVERS.with(|m| m.borrow().contains_key(id)) {
        approver_start(driver, id, code).await?;
    }
    let already = APPROVERS.with(|m| match m.borrow().get(id) {
        Some(ApproverState::Confirmed(c)) => Some(AnonReview {
            device_name: c.device_name().to_string(),
            short_code: c.short_code().to_string(),
        }),
        _ => None,
    });
    if already.is_some() {
        return Ok(already);
    }
    let pake: PakeAnswer = call(
        driver,
        "GET",
        &format!("/v1/devices/link/{id}/pake?role=approver"),
        None,
    )
    .await?;
    match pake.status.as_str() {
        "ready" => {}
        "pending" => return Ok(None),
        _ => {
            APPROVERS.with(|m| m.borrow_mut().remove(id));
            return Err(bad("link: link is no longer pending"));
        }
    }
    let message = b64_vec(pake.message.as_deref())?;
    // Confirm now: the short code is derived from the confirmed PAKE key, so a wrong code ends here.
    let confirmed = confirm_approver(driver, id, &message).await?;
    let review = AnonReview {
        device_name: confirmed.device_name().to_string(),
        short_code: confirmed.short_code().to_string(),
    };
    APPROVERS.with(|m| {
        m.borrow_mut()
            .insert(id.to_string(), ApproverState::Confirmed(confirmed))
    });
    Ok(Some(review))
}

/// [`link_anon_review`] by session: proves the account key first (the server lets only a key-proven session
/// answer a link), once per link.
pub async fn link_anon_review_session<D: HttpDriver>(
    auth: &AuthSession<D>,
    link_id: &str,
    code: &str,
) -> Result<Option<AnonReview>, PassError> {
    let master = auth
        .master_key()
        .ok_or_else(|| PassError::Auth("master_key_unavailable".into()))?;
    let id = seg(link_id)?;
    if !APPROVERS.with(|m| m.borrow().contains_key(id)) {
        prove_key(auth.driver(), master).await?;
    }
    link_anon_review(auth.driver(), link_id, code).await
}

/// New device that never signed in: opens a link with no session. The relay answers a link id and a
/// per-link bearer secret that only this device holds (kept here, never returned to the host); an
/// approving signed-in device then gives it a session and the master key. The same `LinkStart` as
/// [`link_start`]; the approver learns `link_id` from the host's own QR (it is no secret: it opens nothing
/// without the bearer) and types `code`.
pub async fn link_start_anon<D: HttpDriver>(
    driver: &D,
    device_name: &str,
) -> Result<LinkStart, PassError> {
    let session = Uuid::new_v4();
    let link = NewDeviceLink::generate(*session.as_bytes(), device_name)
        .map_err(|e| PassError::Format(e.to_string()))?;
    #[derive(Deserialize)]
    struct Anon {
        id: String,
        link_secret: String,
        #[serde(default)]
        pairing_code: String,
    }
    let body = serde_json::json!({
        "session_id": STANDARD.encode(session.as_bytes()),
        "public_key": STANDARD.encode(link.public_key()),
        "device_name": link.device_name(),
    });
    let a: Anon = call(driver, "POST", "/v1/devices/link/start-anon", Some(body)).await?;
    seg(&a.id)?;
    let (qr_svg_path, size) = qr_path(&link.qr_payload())?;
    let code = link.typed_code().to_string();
    ANON_SECRETS.with(|m| {
        m.borrow_mut()
            .insert(a.id.clone(), Zeroizing::new(a.link_secret))
    });
    NEW.with(|m| m.borrow_mut().insert(a.id.clone(), NewState::Started(link)));
    Ok(LinkStart {
        link_id: a.id,
        qr_svg_path,
        size,
        code,
        pairing_code: a.pairing_code,
    })
}

/// New device: the short code of a link to compare with the approver's screen, once the approver answered.
pub fn link_short_code(link_id: &str) -> Option<String> {
    SHORT_CODES.with(|m| m.borrow().get(link_id).cloned())
}

/// Anonymous new device, after `Approved`: adopts the session the relay minted for the approval and
/// seals the delivered master key for THIS device only under `device_secret` (the host's keychain or
/// secure-enclave secret; no password), the blob for [`crate::persist::open_master_secret`]. The link is
/// already consumed on the relay.
pub async fn link_finish_device<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    link_id: &str,
    device_secret: &[u8],
) -> Result<Vec<u8>, PassError> {
    let id = seg(link_id)?;
    let token = ANON_SESSIONS
        .with(|m| m.borrow().get(id).cloned())
        .ok_or_else(|| bad("link: no session for this link"))?;
    let master = NEW.with(|m| {
        let mut m = m.borrow_mut();
        match m.remove(id) {
            Some(NewState::Approved(k)) => Ok(k),
            Some(other) => {
                m.insert(id.to_string(), other);
                Err(bad("link: not approved yet"))
            }
            None => Err(bad("link: unknown link")),
        }
    })?;
    let sealed = match crate::persist::seal_master_secret(device_secret, &master) {
        Ok(s) => s,
        Err(e) => {
            NEW.with(|m| {
                m.borrow_mut()
                    .insert(id.to_string(), NewState::Approved(master))
            });
            return Err(e);
        }
    };
    auth.adopt_session(&token);
    if let Err(e) = auth.unlock(&master) {
        auth.sign_out();
        NEW.with(|m| {
            m.borrow_mut()
                .insert(id.to_string(), NewState::Approved(master))
        });
        return Err(e);
    }
    forget_anon(id);
    Ok(sealed)
}

/// Approver, by session: uses the master key the session holds while unlocked (after sign-up, unlock,
/// phrase or link). A locked session has none: `master_key_unavailable`.
pub async fn link_approve_typed<D: HttpDriver>(
    auth: &AuthSession<D>,
    link_id: &str,
    code: &str,
) -> Result<(), PassError> {
    let master = auth
        .master_key()
        .ok_or_else(|| PassError::Auth("master_key_unavailable".into()))?;
    // The server lets only a key-proven session approve: prove once, before the first message of this link.
    let id = seg(link_id)?;
    if !APPROVERS.with(|m| m.borrow().contains_key(id)) {
        prove_key(auth.driver(), master).await?;
    }
    link_approve_typed_with_master(auth.driver(), master, link_id, code).await
}

#[derive(Deserialize)]
struct ProofStart {
    session_id: String,
    account_id: String,
    nonce: String,
    server_public_key: String,
}

/// Answers the server's fresh account-key challenge for this session (`/v1/auth/key-proof`): the session
/// becomes `proven`, which approving a device requires. Public so a host holding the master key itself
/// (the `link_approve_typed_with_master` path) can prove before approving.
pub async fn prove_key<D: HttpDriver>(driver: &D, master: &MasterKey) -> Result<(), PassError> {
    // A 401 can also be an expired challenge or a dead session: retry once with a fresh challenge before
    // calling it the wrong key.
    match prove_key_once(driver, master).await {
        Err(PassError::Auth(c)) if c == "wrong_key" => prove_key_once(driver, master).await,
        r => r,
    }
}

async fn prove_key_once<D: HttpDriver>(driver: &D, master: &MasterKey) -> Result<(), PassError> {
    use base64::engine::general_purpose::STANDARD_NO_PAD;
    use beebeeb_core::key_proof::{KeyProofBinding, KeyProofChallenge, answer_challenge};
    let st: ProofStart = call(driver, "POST", "/v1/auth/key-proof/start", None).await?;
    let fixed = |v: &str| -> Result<[u8; 32], PassError> {
        STANDARD_NO_PAD
            .decode(v.trim_end_matches('='))
            .ok()
            .and_then(|b| b.try_into().ok())
            .ok_or_else(|| bad("key proof: bad challenge"))
    };
    let challenge = KeyProofChallenge::from_parts(fixed(&st.nonce)?, fixed(&st.server_public_key)?);
    let session = Uuid::parse_str(&st.session_id).map_err(|_| bad("key proof: bad session id"))?;
    let account = Uuid::parse_str(&st.account_id).map_err(|_| bad("key proof: bad account id"))?;
    let resp = answer_challenge(
        master,
        KeyProofBinding::Session {
            session_id: session.as_bytes(),
            account_id: account.as_bytes(),
        },
        &challenge,
    )
    .map_err(core_err)?;
    let body = serde_json::json!({ "response": STANDARD_NO_PAD.encode(resp.as_bytes()) });
    let (status, text) = driver
        .request("POST", "/v1/auth/key-proof/finish", Some(body.to_string()))
        .await?;
    // The server answers a proof the account key did not make with 401: that is the wrong key, not the session.
    if status == 401 {
        return Err(PassError::Auth("wrong_key".into()));
    }
    crate::http::parse::<serde_json::Value>(status, &text)?;
    Ok(())
}

pub async fn link_deny<D: HttpDriver>(driver: &D, link_id: &str) -> Result<(), PassError> {
    let id = seg(link_id)?;
    APPROVERS.with(|m| m.borrow_mut().remove(id));
    call::<D, serde_json::Value>(driver, "POST", &format!("/v1/devices/link/{id}/deny"), None)
        .await?;
    Ok(())
}

#[cfg(test)]
mod prove_tests {
    use super::*;
    use crate::error::TransportError;
    use base64::engine::general_purpose::STANDARD_NO_PAD;

    /// Answers the start with a challenge and the finish (or the start) with a fixed status.
    struct Stub {
        start: u16,
        finish: u16,
    }

    impl HttpDriver for Stub {
        async fn request(
            &self,
            _method: &str,
            path: &str,
            _body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            let enc = |b: [u8; 32]| STANDARD_NO_PAD.encode(b);
            if path.ends_with("/start") {
                let body = serde_json::json!({
                    "session_id": Uuid::from_u128(1).to_string(),
                    "account_id": Uuid::from_u128(2).to_string(),
                    "nonce": enc([3; 32]),
                    "server_public_key": enc([9; 32]),
                });
                Ok((self.start, body.to_string()))
            } else {
                Ok((self.finish, "{}".into()))
            }
        }
    }

    fn run(start: u16, finish: u16) -> Result<(), PassError> {
        let master = MasterKey::from_bytes([7; 32]);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let stub = Stub { start, finish };
        let mut f = std::pin::pin!(prove_key(&stub, &master));
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    #[test]
    fn a_refused_proof_is_the_wrong_key_and_a_dead_session_is_not() {
        assert!(run(200, 200).is_ok());
        assert!(matches!(run(200, 401), Err(PassError::Auth(c)) if c == "wrong_key"));
        assert!(matches!(
            run(401, 200),
            Err(PassError::Transport(TransportError::Http {
                status: 401,
                ..
            }))
        ));
        assert!(matches!(
            run(200, 503),
            Err(PassError::Transport(TransportError::Http {
                status: 503,
                ..
            }))
        ));
    }
}
