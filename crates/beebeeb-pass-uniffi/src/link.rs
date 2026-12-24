//! Device link: new device (`link_start`, `link_poll`, `link_finish`, `link_cancel`) and approver
//! (`link_pending`, `link_approve_typed`, `link_deny`). Mirrors wasm `link.rs`; the logic is `beebeeb_pass::link`.
//!
//! `beebeeb_pass::link` keeps a started link in a thread-local, while the host (Swift) calls from any
//! thread. So every call here runs on one dedicated worker thread, and the link state stays in one place.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use beebeeb_pass::link::{self as core, LinkStatus};

use crate::session::{PassSession, json};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;
type Job = Box<dyn FnOnce() + Send>;

fn worker() -> &'static Mutex<Sender<Job>> {
    static W: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    W.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new()
            .name("bb-link".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job();
                }
            })
            .expect("link worker thread");
        Mutex::new(tx)
    })
}

/// Runs `f` on the link worker thread and waits for its result.
pub(crate) fn on_worker<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = channel();
    let job: Job = Box::new(move || {
        let _ = tx.send(f());
    });
    worker()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .send(job)
        .expect("link worker running");
    rx.recv().expect("link worker answered")
}

/// The approver's lookups are refused for a session that has not proven the account key, so a session
/// that holds the master proves first (as the claims do); one without it (a plain token) goes as it is.
fn prove_if_unlocked(g: &crate::session::Inner) -> R<()> {
    if let Some(master) = g.auth.master_key() {
        block_on(core::prove_key(g.auth.driver(), master))?;
    }
    Ok(())
}

#[uniffi::export]
impl PassSession {
    /// New device (signed in with the password already): JSON `{link_id, qr_svg_path, size, code}`.
    /// `qr_svg_path` is one SVG path string in a `size` x `size` module box (quiet zone included).
    pub fn link_start(self: Arc<Self>, device_name: String) -> R<String> {
        on_worker(move || {
            let driver = self.g().driver.clone();
            json(&block_on(core::link_start(&driver, &device_name))?)
        })
    }

    /// New device that never signed in: opens a link with no session. Same JSON as `link_start`. The
    /// per-link bearer stays inside; the approver learns `link_id` from the host's QR and types `code`.
    pub fn link_start_anon(self: Arc<Self>, device_name: String) -> R<String> {
        on_worker(move || {
            let driver = self.g().driver.clone();
            json(&block_on(core::link_start_anon(&driver, &device_name))?)
        })
    }

    /// Short code (`"123 456"`) both screens show once the approver answered; empty before.
    pub fn link_short_code(self: Arc<Self>, link_id: String) -> String {
        on_worker(move || core::link_short_code(&link_id).unwrap_or_default())
    }

    /// After `"approved"` on an anonymous link: adopts the session the approval minted and seals the key
    /// for this device only under `device_secret` (the blob for `open_master_secret`). No password.
    pub fn link_finish_device(
        self: Arc<Self>,
        link_id: String,
        device_secret: Vec<u8>,
    ) -> R<Vec<u8>> {
        on_worker(move || {
            let device_secret = zeroize::Zeroizing::new(device_secret);
            let mut g = self.g();
            Ok(block_on(core::link_finish_device(
                &mut g.auth,
                &link_id,
                &device_secret,
            ))?)
        })
    }

    /// Approver of an anonymous link: JSON `{device_name, short_code}` to compare, or `""` while the new
    /// device has not answered (call again shortly). Then `link_approve_typed` approves.
    pub fn link_anon_review(self: Arc<Self>, link_id: String, code: String) -> R<String> {
        on_worker(move || {
            let g = self.g();
            Ok(
                match block_on(core::link_anon_review_session(&g.auth, &link_id, &code))? {
                    Some(r) => json(&r)?,
                    None => String::new(),
                },
            )
        })
    }

    /// `"waiting" | "approved" | "denied" | "expired"`. A wrong code is an error.
    pub fn link_poll(self: Arc<Self>, link_id: String) -> R<String> {
        on_worker(move || {
            let driver = self.g().driver.clone();
            Ok(match block_on(core::link_poll(&driver, &link_id))? {
                LinkStatus::Waiting => "waiting",
                LinkStatus::Approved => "approved",
                LinkStatus::Denied => "denied",
                LinkStatus::Expired => "expired",
            }
            .to_string())
        })
    }

    /// After `"approved"`: seals the delivered master key under `password` (the blob for `unlock_sealed`
    /// and the key store) and unlocks this session. Then a best-effort `link_ack`.
    pub fn link_finish(self: Arc<Self>, link_id: String, password: String) -> R<Vec<u8>> {
        on_worker(move || {
            let mut g = self.g();
            let sealed = block_on(core::link_finish(&mut g.auth, &link_id, &password))?;
            let _ = block_on(core::link_ack(&g.driver, &link_id));
            Ok(sealed)
        })
    }

    /// New device: abandons a link and drops its state (an approved master key included).
    pub fn link_cancel(self: Arc<Self>, link_id: String) {
        on_worker(move || core::link_cancel(&link_id))
    }

    /// Approver: JSON `LinkRequestInfo` (`{link_id, device_name, device_kind, created_at, expires_at,
    /// status, country}`, times in unix seconds) for one link, before approving.
    pub fn link_lookup(self: Arc<Self>, link_id: String) -> R<String> {
        on_worker(move || {
            let driver = self.g().driver.clone();
            json(&block_on(core::link_lookup(&driver, &link_id))?)
        })
    }

    /// Approver: JSON `LinkRequestInfo` for the link a scanned QR names (`scanned` is the QR text, v2, or
    /// its base64 session id). Unknown, expired, consumed and foreign are the same 404.
    pub fn link_lookup_by_session(self: Arc<Self>, scanned: String) -> R<String> {
        on_worker(move || {
            let g = self.g();
            prove_if_unlocked(&g)?;
            let driver = g.driver.clone();
            json(&block_on(core::link_lookup_by_session(&driver, &scanned))?)
        })
    }

    /// Approver: JSON `LinkRequestInfo` for the link whose new device shows `pairing_code` (`XXXXX-XXXXX`).
    /// Single use; a wrong or spent code is the same 404; attempts are rate limited.
    pub fn link_lookup_by_code(self: Arc<Self>, pairing_code: String) -> R<String> {
        on_worker(move || {
            let g = self.g();
            prove_if_unlocked(&g)?;
            let driver = g.driver.clone();
            json(&block_on(core::link_lookup_by_code(
                &driver,
                &pairing_code,
            ))?)
        })
    }

    /// Approver: proves the key, finds the link by its QR and claims it with the typed `code`. JSON
    /// `LinkRequestInfo`; continue with `link_anon_review` and `link_approve_typed` on its `link_id`.
    pub fn link_claim_by_session(self: Arc<Self>, scanned: String, code: String) -> R<String> {
        on_worker(move || {
            let g = self.g();
            json(&block_on(core::link_claim_by_session(
                &g.auth, &scanned, &code,
            ))?)
        })
    }

    /// Approver: like `link_claim_by_session`, for the link found by its pairing code (the claim spends it).
    pub fn link_claim_by_code(self: Arc<Self>, pairing_code: String, code: String) -> R<String> {
        on_worker(move || {
            let g = self.g();
            json(&block_on(core::link_claim_by_code(
                &g.auth,
                &pairing_code,
                &code,
            ))?)
        })
    }

    /// Approver: JSON array of `LinkRequestInfo` for links this account claimed and has not approved.
    pub fn link_pending(self: Arc<Self>) -> R<String> {
        on_worker(move || {
            let driver = self.g().driver.clone();
            json(&block_on(core::link_pending(&driver))?)
        })
    }

    /// Approver: fails with `link_waiting` until the new device answered (call again shortly),
    /// `confirmation_failed` on a wrong code.
    pub fn link_approve_typed(self: Arc<Self>, link_id: String, code: String) -> R<()> {
        on_worker(move || {
            let g = self.g();
            Ok(block_on(core::link_approve_typed(
                &g.auth, &link_id, &code,
            ))?)
        })
    }

    pub fn link_deny(self: Arc<Self>, link_id: String) -> R<()> {
        on_worker(move || {
            let driver = self.g().driver.clone();
            Ok(block_on(core::link_deny(&driver, &link_id))?)
        })
    }
}
