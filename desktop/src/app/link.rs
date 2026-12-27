//! The link area of the window state: new device by link (QR and code shown), and "Sign in a new device".
//!
//! A link job runs on its own worker thread (the crate keeps the handshake thread-local) and reports through
//! `shared`; every change also drops a `Done::Link` in the inbox so the window redraws.

use std::sync::atomic::{AtomicBool, Ordering};

use beebeeb_pass::link::PendingLink;

use super::*;
use crate::flow::link::{Asking, Ended, Fail2, Proof, Qr, Verdict};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// This device asks to be signed in (QR and code shown).
    New,
    /// This device signs in a new one (it approves).
    Approve,
}

/// The new device's frames (PM-A07..A10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewPhase {
    Starting,
    Waiting(Qr),
    /// The other device has the code: the six digits it may ask to compare.
    Answered(String),
    /// The key arrived: opening the vault.
    Opening,
    Ended(Ended),
}

/// The approving device's frames (PM-A12..A17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprPhase {
    /// The list of sign-ins waiting (`None`: still asking).
    List(Option<Vec<(String, String)>>),
    Review {
        link_id: String,
        device: String,
    },
    /// The proof and the exchange are running.
    Working {
        device: String,
    },
    Done {
        device: String,
    },
    /// The pairing code is being proved and looked up.
    Finding,
    /// Who is asking, and the six digits both screens must show, before the person decides.
    Compare {
        device: String,
        short_code: String,
    },
    Ended(Ended),
}

/// The camera scan of the approve entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanPhase {
    Idle,
    /// The camera is on, looking for the new device's QR.
    Looking,
    /// Why it stopped without a code (words for the person).
    Failed(&'static str),
}

#[derive(Debug)]
pub struct Shared2 {
    pub new: NewPhase,
    pub appr: ApprPhase,
    pub scan: ScanPhase,
    /// The text of the QR the camera read; it replaces the typed short code.
    pub scanned: Option<String>,
}

impl Shared2 {
    fn fresh() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Shared2 {
            new: NewPhase::Starting,
            appr: ApprPhase::List(None),
            scan: ScanPhase::Idle,
            scanned: None,
        }))
    }
}

pub struct LinkState {
    pub mode: Mode,
    pub shared: Arc<Mutex<Shared2>>,
    /// Set to stop the running job (the person left the screen).
    pub cancel: Arc<AtomicBool>,
    /// Set to stop the camera only.
    pub scan_cancel: Arc<AtomicBool>,
    /// The code typed on the approving device.
    pub code: TextEdit,
    /// The pairing code shown by the extension or browser that asks to sign in.
    pub pairing: TextEdit,
    /// What the person pressed on the compare screen; the claim job takes it.
    pub verdict: Arc<Mutex<Option<Verdict>>>,
    /// The password, when the platform unlock is not there to prove it is the person.
    pub password: TextEdit,
    pub problem: Option<&'static str>,
}

impl LinkState {
    pub fn new() -> Self {
        LinkState {
            mode: Mode::New,
            shared: Shared2::fresh(),
            cancel: Arc::new(AtomicBool::new(false)),
            scan_cancel: Arc::new(AtomicBool::new(false)),
            code: TextEdit::default(),
            pairing: TextEdit::default(),
            verdict: Arc::new(Mutex::new(None)),
            password: TextEdit::default().secure(),
            problem: None,
        }
    }

    pub fn scan_state(&self) -> (ScanPhase, bool) {
        let g = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (g.scan, g.scanned.is_some())
    }

    pub fn snapshot(&self) -> (NewPhase, ApprPhase) {
        let g = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (g.new.clone(), g.appr.clone())
    }
}

/// What a link job needs to report back.
#[derive(Clone)]
struct Report {
    shared: Arc<Mutex<Shared2>>,
    inbox: Arc<Mutex<Vec<Done>>>,
    waker: Option<Waker>,
}

impl Report {
    fn set(&self, f: impl FnOnce(&mut Shared2)) {
        f(&mut self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        self.ping();
    }

    fn ping(&self) {
        self.inbox
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Done::Link);
        if let Some(w) = &self.waker {
            w();
        }
    }
}

fn device_name() -> String {
    match std::env::var("COMPUTERNAME") {
        Ok(n) if !n.trim().is_empty() => format!("Beebeeb Pass on {}", n.trim()),
        _ => format!("Beebeeb Pass on {}", crate::platform::os_name()),
    }
}

impl State {
    fn link_report(&self) -> Report {
        Report {
            shared: self.link.shared.clone(),
            inbox: self.inbox.clone(),
            waker: self.waker.clone(),
        }
    }

    fn link_reset(&mut self, mode: Mode) {
        self.link.cancel.store(true, Ordering::Relaxed);
        self.link.cancel = Arc::new(AtomicBool::new(false));
        self.link.scan_cancel.store(true, Ordering::Relaxed);
        self.link.scan_cancel = Arc::new(AtomicBool::new(false));
        self.link.mode = mode;
        self.link.code.clear();
        self.link.pairing.clear();
        self.link.password.clear();
        self.link.problem = None;
        // New ones, not emptied ones: a stopped job that wakes up later still writes into its own.
        self.link.verdict = Arc::new(Mutex::new(None));
        self.link.shared = Shared2::fresh();
    }

    /// "Scan with camera": the camera runs on a worker until it reads a Beebeeb sign-in QR, the person stops it, or the
    /// screen is left. A refused or missing camera leaves the typed codes as the way in.
    pub fn link_scan(&mut self) {
        if self.link.scan_state().0 == ScanPhase::Looking {
            return;
        }
        let rep = self.link_report();
        rep.set(|g| {
            g.scan = ScanPhase::Looking;
            g.scanned = None;
        });
        self.link.problem = None;
        self.link.scan_cancel.store(false, Ordering::Relaxed);
        let stop = self.link.scan_cancel.clone();
        let rep2 = rep.clone();
        let started = rune::task::spawn("pass-link-scan", move || {
            use crate::camera::Scan;
            let r = loop {
                match crate::camera::scan(&stop) {
                    // Something else's QR: keep looking until the person stops.
                    Scan::Found(t) if !flow::link::is_scanned(&t) => continue,
                    other => break other,
                }
            };
            rep2.set(|g| match r {
                Scan::Found(t) => {
                    g.scanned = Some(t.trim().to_string());
                    g.scan = ScanPhase::Idle;
                }
                Scan::Cancelled => g.scan = ScanPhase::Idle,
                Scan::Denied => {
                    g.scan = ScanPhase::Failed(
                        "Camera access is off for Beebeeb Pass. Turn it on in System Settings, Privacy & Security, Camera, or type the codes.",
                    )
                }
                Scan::NoCamera => {
                    g.scan = ScanPhase::Failed("No camera found. Type the codes instead.")
                }
                Scan::Unsupported => {
                    g.scan = ScanPhase::Failed(
                        crate::platform::by_device(
                            "Scanning isn't available on this Mac yet. Type the codes instead.",
                            "Scanning isn't available on this PC yet. Type the codes instead.",
                        ),
                    )
                }
            });
        });
        if started.is_err() {
            rep.set(|g| {
                g.scan =
                    ScanPhase::Failed("Beebeeb couldn't start the camera. Type the codes instead.")
            });
        }
    }

    pub fn link_scan_stop(&mut self) {
        self.link.scan_cancel.store(true, Ordering::Relaxed);
    }

    /// Forget a scanned code (scan again, or type the short code).
    pub fn link_scan_clear(&mut self) {
        self.link_report().set(|g| {
            g.scanned = None;
            g.scan = ScanPhase::Idle;
        });
    }

    /// New device: after the password sign-in, ask another device to approve (instead of the master key).
    pub fn start_link_new(&mut self) {
        let Some(password) = self.signin_password.clone() else {
            self.problem = Some("Sign in again to continue.");
            self.screen = Screen::SignIn;
            return;
        };
        self.link_reset(Mode::New);
        self.problem = None;
        self.screen = Screen::Link;
        let (session, dir, api, email, hello) = (
            self.session.clone(),
            self.dir.clone(),
            self.api.clone(),
            self.email.text.clone(),
            self.hello_ok,
        );
        let (rep, cancel) = (self.link_report(), self.link.cancel.clone());
        let generation = self.live_gen;
        let started = rune::task::spawn("pass-link-new", move || {
            let end = |e: Ended| rep.set(|g| g.new = NewPhase::Ended(e));
            let Some(net) = flow::link::job_net(&session, &api) else {
                return end(Ended::Failed(Fail2::SessionEnded));
            };
            let (id, qr) = match flow::link::start(&net, &device_name()) {
                Ok(x) => x,
                Err(e) => return end(e),
            };
            rep.set(|g| g.new = NewPhase::Waiting(qr));
            if let Err(e) = flow::link::wait(&net, &id, &cancel, |digits| {
                rep.set(|g| g.new = NewPhase::Answered(digits))
            }) {
                // Drops the handshake (and an approved key) this worker thread holds.
                beebeeb_pass::link::link_cancel(&id);
                return end(e);
            }
            rep.set(|g| g.new = NewPhase::Opening);
            let opened =
                flow::link::finish(&session, &net, &dir, &api, &email, &password, &id, hello);
            match opened {
                Ok(o) => {
                    rep.inbox
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(Done::Apply(Box::new(move |s: &mut State| {
                            let copy = o.note.is_none() && !s.locked_since(generation);
                            s.unlocked(generation, Ok(o));
                            // The server gets a password copy now, not only at the next unlock.
                            if copy {
                                flow::ensure_copy_later(&s.session, password);
                            }
                        })));
                    rep.ping();
                }
                Err(f) => end(Ended::Failed(match f {
                    Fail::NoNetwork => Fail2::NoNetwork,
                    Fail::Expired => Fail2::SessionEnded,
                    _ => Fail2::Other,
                })),
            }
        });
        if started.is_err() {
            self.link.problem = Some("Beebeeb couldn't start that. Try again.");
        }
    }

    /// Approving device: Settings, Devices and sessions, "Sign in a new device". Needs the open vault (the unlocked account).
    pub fn open_link_approve(&mut self) {
        if self.open.is_none() {
            return;
        }
        self.link_reset(Mode::Approve);
        self.screen = Screen::Link;
        self.link_refresh();
    }

    /// Ask the server which sign-ins wait for this account.
    pub fn link_refresh(&mut self) {
        let (session, api, rep) = (self.session.clone(), self.api.clone(), self.link_report());
        let _ = rune::task::spawn("pass-link-pending", move || {
            let rows = match flow::link::job_net(&session, &api).map(|n| flow::link::pending(&n)) {
                Some(Ok(rows)) => rows,
                _ => Vec::new(),
            };
            let rows = rows
                .into_iter()
                .map(
                    |PendingLink {
                         link_id,
                         device_name,
                         ..
                     }| (link_id, device_name),
                )
                .collect();
            rep.set(|g| {
                if matches!(g.appr, ApprPhase::List(_)) {
                    g.appr = ApprPhase::List(Some(rows));
                }
            });
        });
    }

    /// Open one waiting request to review (PM-A13).
    pub fn link_review(&mut self, link_id: String, device: String) {
        self.link.problem = None;
        self.link.code.clear();
        self.link.password.clear();
        let mut g = self
            .link
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.appr = ApprPhase::Review { link_id, device };
    }

    /// Approve: the typed code goes through the crate; Hello (or the password) proves it is the person.
    pub fn link_approve(&mut self) {
        let ApprPhase::Review { link_id, device } = self.link.snapshot().1 else {
            return;
        };
        let code = self.link.code.text.trim().to_string();
        if code.is_empty() {
            self.link.problem = Some("Type the code shown on the new device.");
            return;
        }
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        let use_hello = self.hello_ok && bag.has_hello();
        let proof = if use_hello {
            Proof::Hello
        } else {
            let pw = Zeroizing::new(self.link.password.text.clone());
            if pw.is_empty() {
                self.link.problem = Some("Enter your password to approve.");
                return;
            }
            Proof::Password(pw)
        };
        self.link.password.clear();
        self.link.problem = None;
        self.link_set(ApprPhase::Working {
            device: device.clone(),
        });
        let (session, api, rep, cancel) = (
            self.session.clone(),
            self.api.clone(),
            self.link_report(),
            self.link.cancel.clone(),
        );
        let started = rune::task::spawn("pass-link-approve", move || {
            let Some(net) = flow::link::job_net(&session, &api) else {
                return rep.set(|g| g.appr = ApprPhase::Ended(Ended::Failed(Fail2::SessionEnded)));
            };
            let result = flow::link::approve(&net, &bag, &proof, &link_id, &code, &cancel);
            rep.set(|g| {
                g.appr = match result {
                    Ok(()) => ApprPhase::Done { device },
                    Err(e) => ApprPhase::Ended(e),
                }
            });
        });
        if started.is_err() {
            self.link.problem = Some("Beebeeb couldn't start that. Try again.");
        }
    }

    /// Sign in a new device: the pairing code and the code from its screen (the extension or a new browser).
    /// Hello (or the password) proves it is the person, the request is found and the person sees who asks.
    pub fn link_claim(&mut self) {
        // The code is read: the camera must not keep running behind the claim.
        self.link.scan_cancel.store(true, Ordering::Relaxed);
        let scanned = self
            .link
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .scanned
            .clone();
        let pairing = scanned.unwrap_or_else(|| self.link.pairing.text.trim().to_string());
        let code = self.link.code.text.trim().to_string();
        if pairing.is_empty() {
            self.link.problem = Some("Choose the device in the list, or type both codes it shows.");
            return;
        }
        if code.is_empty() {
            self.link.problem = Some("Type the code shown on the new device.");
            return;
        }
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        let use_hello = self.hello_ok && bag.has_hello();
        let proof = if use_hello {
            Proof::Hello
        } else {
            let pw = Zeroizing::new(self.link.password.text.clone());
            if pw.is_empty() {
                self.link.problem = Some("Enter your password to continue.");
                return;
            }
            Proof::Password(pw)
        };
        self.link.password.clear();
        self.link.problem = None;
        *self
            .link
            .verdict
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.link_set(ApprPhase::Finding);
        let (session, api, rep, cancel, verdict) = (
            self.session.clone(),
            self.api.clone(),
            self.link_report(),
            self.link.cancel.clone(),
            self.link.verdict.clone(),
        );
        let started = rune::task::spawn("pass-link-claim", move || {
            let Some(net) = flow::link::job_net(&session, &api) else {
                return rep.set(|g| g.appr = ApprPhase::Ended(Ended::Failed(Fail2::SessionEnded)));
            };
            let (r1, r2) = (rep.clone(), rep.clone());
            let result = flow::link::claim_and_approve(
                &net,
                &bag,
                &proof,
                &pairing,
                &code,
                &cancel,
                move |Asking { device, short_code }| {
                    r1.set(|g| g.appr = ApprPhase::Compare { device, short_code })
                },
                move || {
                    let v = verdict
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take();
                    if v == Some(Verdict::Approve) {
                        r2.set(|g| {
                            if let ApprPhase::Compare { device, .. } = &g.appr {
                                g.appr = ApprPhase::Working {
                                    device: device.clone(),
                                };
                            }
                        });
                    }
                    v
                },
            );
            rep.set(|g| {
                g.appr = match result {
                    Ok(device) => ApprPhase::Done { device },
                    Err(e) => ApprPhase::Ended(e),
                }
            });
        });
        if started.is_err() {
            self.link.problem = Some("Beebeeb couldn't start that. Try again.");
            self.link_set(ApprPhase::List(None));
        }
    }

    /// The compare screen's answer: the job on the worker takes it.
    pub fn link_decide(&mut self, v: Verdict) {
        *self
            .link
            .verdict
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(v);
    }

    /// Deny a request (PM-A16): the server drops it and the new device sees "denied".
    pub fn link_deny(&mut self) {
        let ApprPhase::Review { link_id, .. } = self.link.snapshot().1 else {
            return;
        };
        self.link_set(ApprPhase::Ended(Ended::Denied));
        let (session, api) = (self.session.clone(), self.api.clone());
        let _ = rune::task::spawn("pass-link-deny", move || {
            if let Some(net) = flow::link::job_net(&session, &api) {
                flow::link::deny(&net, &link_id);
            }
        });
    }

    /// Back to the list of waiting sign-ins.
    pub fn link_again(&mut self) {
        self.link_reset(Mode::Approve);
        self.link_refresh();
    }

    fn link_set(&mut self, p: ApprPhase) {
        self.link
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .appr = p;
    }

    /// Leave the screen: any running job stops; back to the vault, or to the master key step of a first sign-in.
    pub fn close_link(&mut self) {
        self.link.cancel.store(true, Ordering::Relaxed);
        self.link.scan_cancel.store(true, Ordering::Relaxed);
        self.link.problem = None;
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else if self.signin_password.is_some() {
            Screen::Recovery
        } else {
            Screen::Welcome
        };
    }

    /// Debug demo frames for the design check: `link-new`, `link-denied`, `link-expired`, `link-list`,
    /// `link-review`, `link-working`, `link-done`, `link-a-denied`, `link-a-expired`.
    #[cfg(debug_assertions)]
    pub fn demo_link(&mut self, name: &str) {
        let dev = "Anna's laptop".to_string();
        let mode = if name.starts_with("link-new") || matches!(name, "link-denied" | "link-expired")
        {
            Mode::New
        } else {
            Mode::Approve
        };
        self.link_reset(mode);
        self.screen = Screen::Link;
        let qr = Qr {
            size: 29,
            rows: demo_qr(),
            code: "K7QM-4TXD".into(),
        };
        let mut g = self
            .link
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match name {
            "link-new" => g.new = NewPhase::Waiting(qr),
            "link-denied" => g.new = NewPhase::Ended(Ended::Denied),
            "link-expired" => g.new = NewPhase::Ended(Ended::Expired),
            "link-list" => {
                g.appr = ApprPhase::List(Some(vec![
                    ("a".into(), dev),
                    ("b".into(), "Office desktop".into()),
                ]))
            }
            "link-review" => {
                g.appr = ApprPhase::Review {
                    link_id: "a".into(),
                    device: dev,
                }
            }
            "link-compare" => {
                g.appr = ApprPhase::Compare {
                    device: dev,
                    short_code: "482 913".into(),
                }
            }
            "link-working" => g.appr = ApprPhase::Working { device: dev },
            "link-done" => g.appr = ApprPhase::Done { device: dev },
            "link-a-denied" => g.appr = ApprPhase::Ended(Ended::Denied),
            "link-a-expired" => g.appr = ApprPhase::Ended(Ended::Expired),
            _ => {}
        }
    }
}

/// A fixed pattern that only looks like a QR, for the design frames (never scannable, never shown for real).
#[cfg(debug_assertions)]
fn demo_qr() -> Vec<Vec<(u32, u32)>> {
    (0..29u32)
        .map(|y| {
            if (4..25).contains(&y) {
                (0..4u32)
                    .map(|i| (1 + (y + i) % 3, 1 + (y * 7 + i) % 3))
                    .collect()
            } else {
                Vec::new()
            }
        })
        .collect()
}
