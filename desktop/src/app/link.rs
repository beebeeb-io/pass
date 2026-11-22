//! The link area of the window state: new device by link (QR and code shown), and approving a sign-in.
//!
//! A link job runs on its own worker thread (the crate keeps the handshake thread-local) and reports through
//! `shared`; every change also drops a `Done::Link` in the inbox so the window redraws.

use std::sync::atomic::{AtomicBool, Ordering};

use beebeeb_pass::link::PendingLink;

use super::*;
use crate::flow::link::{Ended, Fail2, Proof, Qr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// This PC asks to be signed in (QR and code shown).
    New,
    /// This PC approves a sign-in on another device.
    Approve,
}

/// The new device's frames (PM-A07..A10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewPhase {
    Starting,
    Waiting(Qr),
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
    Ended(Ended),
}

#[derive(Debug)]
pub struct Shared2 {
    pub new: NewPhase,
    pub appr: ApprPhase,
}

pub struct LinkState {
    pub mode: Mode,
    pub shared: Arc<Mutex<Shared2>>,
    /// Set to stop the running job (the person left the screen).
    pub cancel: Arc<AtomicBool>,
    /// The code typed on the approving device.
    pub code: TextEdit,
    /// The password, when the platform unlock is not there to prove it is the person.
    pub password: TextEdit,
    pub problem: Option<&'static str>,
}

impl LinkState {
    pub fn new() -> Self {
        LinkState {
            mode: Mode::New,
            shared: Arc::new(Mutex::new(Shared2 {
                new: NewPhase::Starting,
                appr: ApprPhase::List(None),
            })),
            cancel: Arc::new(AtomicBool::new(false)),
            code: TextEdit::default(),
            password: TextEdit::default().secure(),
            problem: None,
        }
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
        self.link.mode = mode;
        self.link.code.clear();
        self.link.password.clear();
        self.link.problem = None;
        let mut g = self
            .link
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.new = NewPhase::Starting;
        g.appr = ApprPhase::List(None);
    }

    /// New device: after the password sign-in, ask another device to approve (instead of the recovery phrase).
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
            if let Err(e) = flow::link::wait(&net, &id, &cancel) {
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
                        .push(Done::Opened(Ok(o)));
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

    /// Approving device: Account > Approve a sign-in. Needs the open vault (the unlocked account).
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

    /// Leave the screen: any running job stops; back to the vault, or to the recovery step of a first sign-in.
    pub fn close_link(&mut self) {
        self.link.cancel.store(true, Ordering::Relaxed);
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
