//! Device link: new device (`link_start`, `link_poll`, `link_finish`, `link_cancel`) and approver
//! (`link_pending`, `link_approve_typed`, `link_deny`). Mirrors wasm `link.rs`; the logic is `beebeeb_pass::link`.
//!
//! `beebeeb_pass::link` keeps a started link in a thread-local, while the host (Swift) calls from any
//! thread. So every call here runs on one dedicated worker thread, and the link state stays in one place.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use beebeeb_pass::link::{self as core, LinkStatus};

use crate::session::{json, PassSession};
use crate::{block_on, PassFfiError};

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
fn on_worker<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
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

    /// Approver: JSON `[{link_id, device_name, created_at}]`.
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
