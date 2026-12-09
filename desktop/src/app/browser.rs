//! The paired-browser side of the window state: what the service tells the window, and what the window tells it.
//! The service (`crate::browser`) owns the pipe and the pair records; here a lock, an unlock or a sign-out is
//! passed on, and what a browser did is applied. A lock or sign-out that a browser caused is never sent back
//! (the service skips the connection it came from).

use super::*;
use crate::browser::{BrowserEvent, Browsers, PairPrompt};
use beebeeb_pass::pair::AppState;

impl State {
    /// Start the service over `dir`. Its threads reach the window through `inbox` and `wake`; the unlock
    /// secrets are read from the session at send time.
    #[cfg_attr(not(any(windows, target_os = "macos", target_os = "linux")), allow(dead_code))] // started in `new`; tests start it by hand
    pub(crate) fn start_browsers(&mut self, dir: PathBuf) {
        let (inbox, wake) = (self.inbox.clone(), self.wake.clone());
        let notify = Box::new(move |e: BrowserEvent| {
            inbox
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Done::Browser(e));
            if let Some(w) = wake.get() {
                w();
            }
        });
        let (session, email) = (self.session.clone(), self.acct_email.clone());
        let secrets = Box::new(move || {
            let email = email
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()?;
            session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .handoff(&email)
        });
        self.browsers = Some(Browsers::start(dir, notify, secrets));
    }

    /// The vault opened: tell the service the account and that the app is open (it sends the unlock).
    pub(crate) fn browsers_open(&mut self) {
        let email = self
            .keybag
            .as_ref()
            .map(|k| k.email.clone())
            .unwrap_or_else(|| self.email.text.clone());
        let email = email.trim().to_lowercase();
        *self
            .acct_email
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(email.clone());
        if let Some(b) = &self.browsers {
            b.set_account(Some(email));
        }
        self.browsers_state(AppState::Open);
    }

    pub(super) fn browsers_state(&self, app: AppState) {
        if let Some(b) = &self.browsers {
            b.set_state(app);
        }
    }

    /// Signed out: the service drops every pairing and tells the browsers.
    pub(super) fn browsers_signed_out(&mut self) {
        *self
            .acct_email
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        if let Some(b) = &self.browsers {
            b.set_account(None);
            b.set_state(AppState::SignedOut);
        }
    }

    /// What a paired browser did.
    pub(super) fn on_browser(&mut self, e: BrowserEvent) {
        match e {
            BrowserEvent::Lock => {
                if self.open.is_some() {
                    self.lock();
                }
            }
            BrowserEvent::SignedOut => {
                if self.keybag.is_some() || self.open.is_some() {
                    self.sign_out();
                }
            }
            BrowserEvent::RequestUnlock => self.browser_asks_unlock(),
            BrowserEvent::PairPrompt | BrowserEvent::Changed => {}
        }
    }

    /// The extension wants this app unlocked: raise the window, and ask for Hello when it is on (otherwise
    /// the lock screen is what the person sees). An open or signed-out app does nothing.
    fn browser_asks_unlock(&mut self) {
        if self.open.is_some() || self.screen != Screen::Locked {
            return;
        }
        raise_window();
        let u = &self.lock_ui;
        let hello_on = self.hello_ok
            && self.keybag.as_ref().is_some_and(|k| k.has_hello())
            && !u.hello_paused()
            && !u.ended;
        if hello_on && u.step.is_none() {
            self.unlock_hello();
        }
    }

    /// The pairing waiting for a yes, while the vault is open (a locked app shows no prompt).
    pub fn pair_prompt(&self) -> Option<PairPrompt> {
        self.open.as_ref()?;
        self.browsers.as_ref()?.pending()
    }

    pub fn browser_confirm(&mut self, yes: bool) {
        self.touch();
        if let (Some(b), Some(p)) = (&self.browsers, self.pair_prompt()) {
            b.confirm(p.conn, yes);
        }
    }

    pub fn browser_remove(&mut self, pair_id: Uuid) {
        self.touch();
        if let Some(b) = &self.browsers {
            b.unpair(pair_id);
        }
    }
}

/// Bring the window to the front, as the global shortcut does.
fn raise_window() {
    super::APP.with(|a| {
        if let Some(h) = a.borrow().as_ref() {
            h.open();
        }
    });
}
