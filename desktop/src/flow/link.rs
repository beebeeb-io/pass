//! The link jobs: sign in on this device by approval from another device (QR and typed code), and approve a
//! sign-in on another device. All crypto is `beebeeb_pass::link` (core `device_link`); this file only drives it.
//!
//! The crate keeps each link's handshake in thread-local state, so one link runs start to finish on ONE worker
//! thread: the job loops (poll, sleep) instead of returning between steps.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::link::{self as crate_link, LINK_WAITING, LinkStatus, PendingLink};
use beebeeb_pass::persist::open_master;

use crate::net::{Net, block_on};

use super::*;

/// How often the new device asks the server whether the request was answered.
pub const POLL_EVERY: Duration = Duration::from_secs(2);
/// A request lives this long on the server; the approving side stops waiting for the new device after it.
pub const WAIT_AT_MOST: Duration = Duration::from_secs(300);

/// The QR as drawn on screen: per row the runs of dark modules as (gap before it, length).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qr {
    pub size: u32,
    pub rows: Vec<Vec<(u32, u32)>>,
    /// The code the person types on the approving device.
    pub code: String,
}

/// Turns the crate's QR path (`M x y h<run>v1h-<run>z` per run) into rows of runs. None for anything else.
pub fn qr_rows(path: &str, size: u32) -> Option<Vec<Vec<(u32, u32)>>> {
    let mut rows: Vec<Vec<(u32, u32)>> = vec![Vec::new(); size as usize];
    for part in path.split('z').filter(|p| !p.is_empty()) {
        let rest = part.strip_prefix('M')?;
        let (xy, tail) = rest.split_once('h')?;
        let (x, y) = xy.split_once(' ')?;
        let (len, back) = tail.split_once("v1h-")?;
        if len != back {
            return None;
        }
        let (x, y, len): (u32, u32, u32) = (x.parse().ok()?, y.parse().ok()?, len.parse().ok()?);
        if y >= size || x + len > size || len == 0 {
            return None;
        }
        rows[y as usize].push((x, len));
    }
    for r in &mut rows {
        r.sort_unstable();
        // Gaps instead of absolute starts.
        let mut at = 0;
        for (x, len) in r.iter_mut() {
            let gap = x.checked_sub(at)?;
            at = *x + *len;
            *x = gap;
        }
    }
    Some(rows)
}

/// The text behind a new device's QR starts like this; anything else the camera reads is not ours.
pub const SCAN_PREFIX: &str = "beebeeb-link:";

pub fn is_scanned(text: &str) -> bool {
    text.trim().starts_with(SCAN_PREFIX)
}

/// How a link ended, for either side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Denied,
    Expired,
    /// Something else went wrong: say so in words.
    Failed(Fail2),
}

/// The reasons a link job can fail that the person can act on (words in `Fail2::words`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail2 {
    NoNetwork,
    SessionEnded,
    WrongPassword,
    Hello,
    /// No sign-in waits for the code that was typed (wrong, spent or expired).
    NoSuchCode,
    Other,
}

impl Fail2 {
    pub fn words(self) -> &'static str {
        match self {
            Fail2::NoNetwork => "Beebeeb can't be reached. Check your connection.",
            Fail2::SessionEnded => "Your session ended. Sign out and sign in again.",
            Fail2::WrongPassword => "That password isn't right.",
            Fail2::Hello => super::interned(format!(
                "{} couldn't confirm it's you. Use your password instead.",
                crate::platform::unlock_name()
            )),
            Fail2::NoSuchCode => "No sign-in is waiting for that code. Check it on the new device.",
            Fail2::Other => "That didn't work. Start again.",
        }
    }
}

/// What an error from the approving call means. A wrong typed code ends the link on the server (denied);
/// a link that is no longer pending ran out.
pub fn approve_end(e: &PassError) -> Ended {
    match e {
        PassError::Auth(c) if c == "confirmation_failed" => Ended::Denied,
        PassError::Format(m) if m.contains("no longer pending") => Ended::Expired,
        _ if is_offline(e) => Ended::Failed(Fail2::NoNetwork),
        _ if is_unauthorized(e) => Ended::Failed(Fail2::SessionEnded),
        _ => Ended::Failed(Fail2::Other),
    }
}

/// The same for the new device's polls and finish.
pub fn new_end(e: &PassError) -> Ended {
    match e {
        // A wrong code or a tampered answer: the approving side denies the link.
        PassError::Auth(_) | PassError::Decrypt => Ended::Denied,
        _ => approve_end(e),
    }
}

/// A fresh Net with the signed-in session's token, for a job that runs its own thread.
pub fn job_net(s: &Shared, api: &str) -> Option<Net> {
    let token = lock(s).token()?;
    let net = Net::live(api);
    net.set_token(Some(&token));
    Some(net)
}

pub fn pending(net: &Net) -> Result<Vec<PendingLink>, Fail> {
    block_on(crate_link::link_pending(net)).map_err(|e| fail(&e))
}

pub fn deny(net: &Net, link_id: &str) {
    let _ = block_on(crate_link::link_deny(net, link_id));
}

/// How the approving person proves it is them: the keybag opens the master key the approval seals.
pub enum Proof {
    Password(Zeroizing<String>),
    Hello,
}

/// The master key the keybag gives back for a proof (the approval seals it for the new device).
fn open_proof(bag: &Keybag, proof: &Proof) -> Result<MasterKey, Ended> {
    let opened = match proof {
        Proof::Password(pw) => bag.open_password(pw),
        Proof::Hello => match hello::secret(false) {
            Ok(sec) => bag.open_hello(&sec),
            Err(_) => Err(KeyError::Failed),
        },
    };
    let (master, _) = opened.map_err(|e| match e {
        KeyError::Wrong => Ended::Failed(Fail2::WrongPassword),
        KeyError::Failed if matches!(proof, Proof::Hello) => Ended::Failed(Fail2::Hello),
        KeyError::Failed => Ended::Failed(Fail2::Other),
    })?;
    Ok(master)
}

/// What the person decides on the compare screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approve,
    Deny,
}

/// What the approver sees before deciding: who asks, and the six digits both screens must show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub device: String,
    pub short_code: String,
}

/// A lookup by pairing code that found nothing is the relay's plain 404; say so instead of "didn't work".
pub fn lookup_end(e: &PassError) -> Ended {
    match e {
        PassError::Transport(TransportError::Http {
            status: 404 | 429, ..
        }) => Ended::Failed(Fail2::NoSuchCode),
        PassError::Format(m) if m.contains("bad pairing code") => Ended::Failed(Fail2::NoSuchCode),
        _ => approve_end(e),
    }
}

/// Approver of a sign-in that shows a pairing code (the extension, a new browser): proves it is the person,
/// finds the link by its pairing code, answers it with the typed `code`, hands `asking` (device name and the
/// six digits) to `review`, then waits for `verdict`. All on this one worker thread (the crate keeps the
/// handshake thread-local). Ok: the device name that is now signed in.
#[allow(clippy::too_many_arguments)]
pub fn claim_and_approve(
    net: &Net,
    bag: &Keybag,
    proof: &Proof,
    pairing_code: &str,
    code: &str,
    cancel: &AtomicBool,
    review: impl Fn(Asking),
    verdict: impl Fn() -> Option<Verdict>,
) -> Result<String, Ended> {
    let master = open_proof(bag, proof)?;
    block_on(crate_link::prove_key(net, &master)).map_err(|e| approve_end(&e))?;
    // A scanned QR (the camera) names the link by its session; typed, it is the pairing code.
    let info = if is_scanned(pairing_code) {
        block_on(crate_link::link_lookup_by_session(net, pairing_code.trim()))
    } else {
        block_on(crate_link::link_lookup_by_code(net, pairing_code))
    }
    .map_err(|e| lookup_end(&e))?;
    let id = info.link_id;
    let started = Instant::now();
    let asking = loop {
        if cancel.load(Ordering::Relaxed) {
            deny(net, &id);
            return Err(Ended::Denied);
        }
        match block_on(crate_link::link_anon_review(net, &id, code.trim())) {
            Ok(Some(r)) => {
                break Asking {
                    device: r.device_name,
                    short_code: r.short_code,
                };
            }
            Ok(None) => {
                if started.elapsed() > WAIT_AT_MOST {
                    deny(net, &id);
                    return Err(Ended::Expired);
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => return Err(approve_end(&e)),
        }
    };
    let device = asking.device.clone();
    review(asking);
    loop {
        if cancel.load(Ordering::Relaxed) || started.elapsed() > WAIT_AT_MOST {
            deny(net, &id);
            return Err(Ended::Denied);
        }
        match verdict() {
            Some(Verdict::Deny) => {
                deny(net, &id);
                return Err(Ended::Denied);
            }
            Some(Verdict::Approve) => break,
            None => std::thread::sleep(Duration::from_millis(150)),
        }
    }
    loop {
        match block_on(crate_link::link_approve_typed_with_master(
            net,
            &master,
            &id,
            code.trim(),
        )) {
            Ok(()) => return Ok(device),
            Err(PassError::Auth(c)) if c == LINK_WAITING => {
                std::thread::sleep(Duration::from_millis(300))
            }
            Err(e) => return Err(approve_end(&e)),
        }
    }
}

/// Approver: after the proof, the approval runs until the new device answered, the link ended or time ran out.
/// `cancel` is set when the person leaves the screen.
pub fn approve(
    net: &Net,
    bag: &Keybag,
    proof: &Proof,
    link_id: &str,
    code: &str,
    cancel: &AtomicBool,
) -> Result<(), Ended> {
    let master = open_proof(bag, proof)?;
    block_on(crate_link::prove_key(net, &master)).map_err(|e| approve_end(&e))?;
    let started = Instant::now();
    loop {
        match block_on(crate_link::link_approve_typed_with_master(
            net,
            &master,
            link_id,
            code.trim(),
        )) {
            Ok(()) => return Ok(()),
            Err(PassError::Auth(c)) if c == LINK_WAITING => {
                if cancel.load(Ordering::Relaxed) {
                    deny(net, link_id);
                    return Err(Ended::Denied);
                }
                if started.elapsed() > WAIT_AT_MOST {
                    deny(net, link_id);
                    return Err(Ended::Expired);
                }
                std::thread::sleep(POLL_EVERY);
            }
            Err(e) => return Err(approve_end(&e)),
        }
    }
}

/// New device, step 1: register the request and give back what to show (QR and code).
pub fn start(net: &Net, device_name: &str) -> Result<(String, Qr), Ended> {
    let st = block_on(crate_link::link_start(net, device_name)).map_err(|e| new_end(&e))?;
    let rows = qr_rows(&st.qr_svg_path, st.size).ok_or(Ended::Failed(Fail2::Other))?;
    Ok((
        st.link_id,
        Qr {
            size: st.size,
            rows,
            code: st.code,
        },
    ))
}

/// New device, step 2: wait for the approval. Ok when the key arrived. `answered` gets the six digits once the other
/// device has answered: that one may ask whether both screens show the same.
pub fn wait(
    net: &Net,
    link_id: &str,
    cancel: &AtomicBool,
    answered: impl Fn(String),
) -> Result<(), Ended> {
    let mut told = false;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Ended::Denied);
        }
        match block_on(crate_link::link_poll(net, link_id)) {
            Ok(LinkStatus::Approved) => return Ok(()),
            Ok(LinkStatus::Waiting) => {
                if !told && let Some(digits) = crate_link::link_short_code(link_id) {
                    told = true;
                    answered(digits);
                }
                std::thread::sleep(POLL_EVERY)
            }
            Ok(LinkStatus::Denied) => return Err(Ended::Denied),
            Ok(LinkStatus::Expired) => return Err(Ended::Expired),
            // A dropped connection is not the end of the request: keep asking.
            Err(e) if is_offline(&e) => std::thread::sleep(POLL_EVERY),
            Err(e) => return Err(new_end(&e)),
        }
    }
}

/// New device, step 3: seal the key under the password, open the vault, write the keybag (as the recovery step does).
#[allow(clippy::too_many_arguments)]
pub fn finish(
    s: &Shared,
    net: &Net,
    dir: &Path,
    api: &str,
    email: &str,
    password: &str,
    link_id: &str,
    want_hello: bool,
) -> Result<Opened, Fail> {
    let mut auth = AuthSession::new(net.clone());
    if let Some(t) = net.token() {
        auth.adopt_session(&t);
    }
    let sealed =
        block_on(crate_link::link_finish(&mut auth, link_id, password)).map_err(|e| fail(&e))?;
    let master = open_master(&sealed, password).map_err(|_| Fail::Failed)?;
    let mut sess = lock(s);
    // Kept so "Try again" and the master key step still have the sign-in: only the keys go.
    let kept = sess.token();
    sess.unlock(&master).map_err(|_| Fail::Failed)?;
    let r = (|| {
        let loaded = super::plan::load_vault(&mut sess, dir, email).map_err(|e| fail(&e))?;
        let token = sess.token().ok_or(Fail::Failed)?;
        let hello = if want_hello {
            hello::secret(true).ok()
        } else {
            None
        };
        crate::pins::erase_unless_account(dir, email);
        let bag = Keybag::create(api, email, &master, &token, password, hello.as_deref())
            .map_err(|_| Fail::Failed)?;
        bag.save(dir).map_err(|_| Fail::Disk)?;
        if let Some(snap) = &loaded.snap {
            snap.save(dir).map_err(|_| Fail::Disk)?;
        }
        Ok(Opened {
            vault: loaded.vault,
            keybag: Some(bag),
            note: loaded.note,
        })
    })();
    if r.is_err() {
        sess.lock();
        if let Some(t) = kept {
            sess.adopt_session(&t);
        }
    } else {
        // Best effort: the key is already here.
        let _ = block_on(crate_link::link_ack(net, link_id));
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_path_becomes_rows_of_gaps_and_runs() {
        // Row 1: modules 2..4 and 6..7 dark; row 0: module 0.
        let rows = qr_rows("M0 0h1v1h-1zM2 1h2v1h-2zM6 1h1v1h-1z", 8).unwrap();
        assert_eq!(rows[0], vec![(0, 1)]);
        assert_eq!(rows[1], vec![(2, 2), (2, 1)]);
        assert!(rows[2].is_empty());
    }

    #[test]
    fn qr_path_out_of_bounds_or_garbled_is_refused() {
        assert!(qr_rows("M7 0h2v1h-2z", 8).is_none());
        assert!(qr_rows("M0 9h1v1h-1z", 8).is_none());
        assert!(qr_rows("M0 0h2v1h-3z", 8).is_none());
        assert!(qr_rows("hello", 8).is_none());
    }

    #[test]
    fn the_crates_own_qr_parses() {
        // 21 + 8 quiet modules is the smallest QR version.
        let rows = qr_rows("M4 4h7v1h-7zM13 4h1v1h-1z", 29).unwrap();
        assert_eq!(rows[4], vec![(4, 7), (2, 1)]);
    }

    #[test]
    fn a_pairing_code_nobody_waits_for_says_so() {
        let http = |status| {
            PassError::Transport(TransportError::Http {
                status,
                body: String::new(),
            })
        };
        assert_eq!(lookup_end(&http(404)), Ended::Failed(Fail2::NoSuchCode));
        assert_eq!(lookup_end(&http(429)), Ended::Failed(Fail2::NoSuchCode));
        assert_eq!(lookup_end(&http(401)), Ended::Failed(Fail2::SessionEnded));
        assert_eq!(
            lookup_end(&PassError::Format("link: bad pairing code".into())),
            Ended::Failed(Fail2::NoSuchCode)
        );
    }

    #[test]
    fn approve_errors_map_to_how_the_link_ended() {
        assert_eq!(
            approve_end(&PassError::Auth("confirmation_failed".into())),
            Ended::Denied
        );
        assert_eq!(
            approve_end(&PassError::Format("link: link is no longer pending".into())),
            Ended::Expired
        );
        assert_eq!(
            approve_end(&PassError::Auth("other".into())),
            Ended::Failed(Fail2::Other)
        );
    }

    // -- finish: a full typed-code handshake over a fake relay (the `/v1/devices/link/*` shapes) -----------

    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use beebeeb_core::kdf::MasterKey;
    use beebeeb_pass::error::TransportError;
    use serde_json::{Value, json};

    use crate::net::Backend;

    #[derive(Default)]
    struct Row {
        start: Value,
        status: String,
        approver_pake: Option<String>,
        new_pake: Option<String>,
        approval: Option<Value>,
    }

    /// The link relay, with every other route answered by the in-memory Pass server.
    #[derive(Clone, Default)]
    struct Relay {
        rows: Arc<Mutex<HashMap<String, Row>>>,
        rest: crate::net::fake::Server,
    }

    impl Backend for Relay {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            let Some(rest) = path.strip_prefix("/v1/devices/link") else {
                return self.rest.call(method, path, body);
            };
            let body: Value = body
                .map(|b| serde_json::from_str(&b).unwrap())
                .unwrap_or(Value::Null);
            let ok = |v: Value| Ok((200, v.to_string()));
            let mut rows = self.rows.lock().unwrap();
            if (method, rest) == ("POST", "/start") {
                rows.insert(
                    "lnk-1".into(),
                    Row {
                        start: body,
                        status: "pending".into(),
                        ..Default::default()
                    },
                );
                return ok(json!({"id": "lnk-1", "expires_at": "2026-11-18T10:05:00Z"}));
            }
            let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
            let (id, action) = rest
                .trim_start_matches('/')
                .split_once('/')
                .map_or((rest.trim_start_matches('/'), None), |(a, b)| (a, Some(b)));
            let Some(row) = rows.get_mut(id) else {
                return Ok((404, "{}".into()));
            };
            match (method, action) {
                ("GET", None) => ok(
                    json!({"id": id, "session_id": row.start["session_id"], "public_key": row.start["public_key"],
                    "device_name": row.start["device_name"], "reported_by_device": true, "status": row.status,
                    "expires_at": "2026-11-18T10:05:00Z"}),
                ),
                ("GET", Some("result")) => {
                    let mut v = json!({"status": row.status});
                    if row.status == "approved" {
                        for (k, x) in row.approval.as_ref().unwrap().as_object().unwrap() {
                            v[k] = x.clone();
                        }
                    }
                    ok(v)
                }
                ("POST", Some("approve")) if row.status == "pending" => {
                    row.status = "approved".into();
                    row.approval = Some(body);
                    ok(json!({"ok": true}))
                }
                ("POST", Some("deny")) => {
                    row.status = "denied".into();
                    ok(json!({"ok": true}))
                }
                ("POST", Some("ack")) => {
                    row.status = "acked".into();
                    ok(json!({"ok": true}))
                }
                ("POST", Some("pake")) => {
                    let m = body["message"].as_str().unwrap().to_string();
                    if body["role"] == "approver" {
                        row.approver_pake = Some(m)
                    } else {
                        row.new_pake = Some(m)
                    }
                    ok(json!({"ok": true}))
                }
                ("GET", Some("pake")) => {
                    let m = if query.contains("role=new_device") {
                        &row.approver_pake
                    } else {
                        &row.new_pake
                    };
                    match m {
                        Some(m) => ok(json!({"status": "ready", "message": m})),
                        None => ok(json!({"status": "pending"})),
                    }
                }
                _ => Ok((409, "{}".into())),
            }
        }

        fn set_token(&self, token: Option<&str>) {
            self.rest.set_token(token);
        }
    }

    #[test]
    fn finish_signs_in_by_link_and_opens_the_vault() {
        let relay = Relay::default();
        let net = Net::new(relay.clone());
        net.set_token(Some("tok-link"));
        let dir = std::env::temp_dir().join(format!("bbpass-link-{}", uuid::Uuid::new_v4()));
        let master = MasterKey::from_bytes([0x5a; 32]);

        // The new device starts; the approver and the new device take turns, all on this one thread.
        let st = block_on(crate_link::link_start(&net, "Beebeeb Pass on Windows")).unwrap();
        let waiting =
            |r: Result<(), PassError>| matches!(r, Err(PassError::Auth(c)) if c == LINK_WAITING);
        assert!(waiting(block_on(
            crate_link::link_approve_typed_with_master(&net, &master, &st.link_id, &st.code)
        )));
        assert_eq!(
            block_on(crate_link::link_poll(&net, &st.link_id)).unwrap(),
            LinkStatus::Waiting
        );
        block_on(crate_link::link_approve_typed_with_master(
            &net,
            &master,
            &st.link_id,
            &st.code,
        ))
        .unwrap();
        assert_eq!(
            block_on(crate_link::link_poll(&net, &st.link_id)).unwrap(),
            LinkStatus::Approved
        );

        let shared: Shared = Arc::new(Mutex::new(crate::session::Session::new(net.clone())));
        // The password sign-in that came before the link.
        lock(&shared).adopt_session("tok-link");
        let opened = finish(
            &shared,
            &net,
            &dir,
            "http://t/api",
            "a@b.c",
            "correct horse",
            &st.link_id,
            false,
        )
        .unwrap_or_else(|f| panic!("link finish failed: {f:?}"));
        assert!(opened.keybag.is_some(), "the keybag is written");
        assert!(crate::keybag::Keybag::load(&dir).is_some());
        assert_eq!(relay.rows.lock().unwrap()["lnk-1"].status, "acked");
        assert!(
            lock(&shared).token().is_some(),
            "the session is signed in and keeps its token"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
