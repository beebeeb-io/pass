//! The paired-browser side of the window state: what the service tells the window, and what the window tells it.
//! The service (`crate::browser`) owns the pipe and the pair records; here a lock, an unlock or a sign-out is
//! passed on, and what a browser did is applied. A lock or sign-out that a browser caused is never sent back
//! (the service skips the connection it came from).

use super::*;
use crate::browser::{BrowserEvent, Browsers, PairPrompt};
use crate::hello::HelloError;
use beebeeb_pass::pair::AppState;

#[cfg(test)]
thread_local! {
    static RAISED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static REFUSED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static PROMPTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

impl State {
    /// Start the service over `dir`. Its threads reach the window through `inbox` and `wake`; the unlock
    /// secrets are read from the session at send time.
    #[cfg_attr(
        not(any(windows, target_os = "macos", target_os = "linux")),
        allow(dead_code)
    )] // started in `new`; tests start it by hand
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
                if self.plan_ended() {
                    // The plan has ended: signing out here would lose the copy this device holds.
                    if self.open.is_some() {
                        self.note = Some(format!(
                            "You signed out in your browser. Pass stays signed in on {}.",
                            crate::platform::device_name()
                        ));
                    }
                } else if self.keybag.is_some() || self.open.is_some() {
                    self.sign_out();
                }
            }
            BrowserEvent::RequestUnlock => self.browser_asks_unlock(),
            BrowserEvent::PairPrompt | BrowserEvent::Changed => {}
        }
    }

    /// The extension wants this app unlocked (the popup's button, or the page's automatic offer: the same
    /// request). With Hello on only the system prompt shows, the window stays behind. A request that comes
    /// while a prompt is up joins it. With Hello off, paused or ended the lock screen is the way in, so the
    /// window comes forward. An open or signed-out app does nothing.
    fn browser_asks_unlock(&mut self) {
        if self.open.is_some() || self.screen != Screen::Locked {
            return;
        }
        let u = &self.lock_ui;
        let hello_on = self.hello_ok
            && self.keybag.as_ref().is_some_and(|k| k.has_hello())
            && !u.hello_paused()
            && !u.ended
            && u.step.is_none();
        if !hello_on {
            return raise_window();
        }
        if self.busy {
            return; // a prompt (or another job) is running: this request joins it
        }
        self.lock_ui.from_browser = true;
        #[cfg(test)]
        PROMPTS.with(|c| c.set(c.get() + 1));
        self.unlock_hello();
    }

    /// The system prompt a browser asked for did not open the vault. A cancel is answered as a refused
    /// unlock and nothing else moves. A failure answers too; the window comes forward only when Hello is
    /// no longer usable (unavailable or paused), because then the lock screen is the way in.
    pub(super) fn browser_unlock_failed(&mut self, f: &Fail) {
        self.answer_refused();
        let unusable = matches!(f, Fail::Hello(HelloError::Unavailable) | Fail::Expired)
            || self.lock_ui.hello_paused();
        if unusable && !matches!(f, Fail::Hello(HelloError::Cancelled)) {
            raise_window();
        }
    }

    /// Tell the paired browsers the app stays locked: the extension reads it as a refused unlock.
    fn answer_refused(&self) {
        #[cfg(test)]
        REFUSED.with(|c| c.set(c.get() + 1));
        self.browsers_state(AppState::Locked);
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

    pub fn browser_paired(&self) -> bool {
        self.browsers
            .as_ref()
            .is_some_and(|b| !b.paired().is_empty())
    }

    /// A paired browser is connected now: a sign-out here reaches it.
    pub fn browser_connected(&self) -> bool {
        self.browsers.as_ref().is_some_and(|b| b.connected())
    }

    /// A paired browser is closed now: it stays signed in.
    pub fn browser_closed(&self) -> bool {
        self.browsers.as_ref().is_some_and(|b| b.any_closed())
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
    #[cfg(test)]
    RAISED.with(|c| c.set(c.get() + 1));
    super::APP.with(|a| {
        if let Some(h) = a.borrow().as_ref() {
            h.open();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Net, fake::Server};
    use beebeeb_core::kdf::MasterKey;

    fn counts() -> (u32, u32, u32) {
        (
            RAISED.with(|c| c.get()),
            REFUSED.with(|c| c.get()),
            PROMPTS.with(|c| c.get()),
        )
    }

    /// A locked app with a Hello-sealed keybag, as the lock screen has it.
    fn locked_with_hello() -> State {
        let dir = std::env::temp_dir().join(format!("bbpass-auto-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(Server::default()),
            "http://t/api".into(),
            true,
        );
        let master = MasterKey::from_bytes([3u8; 32]);
        s.keybag = Some(
            crate::keybag::Keybag::create(
                "http://t/api",
                "a@beebeeb.io",
                &master,
                "tok",
                "pw pw pw pw",
                Some(&[9u8; 32]),
            )
            .expect("keybag"),
        );
        s.screen = Screen::Locked;
        s
    }

    #[test]
    fn auto_unlock_never_raises_the_window_while_locked() {
        let mut s = locked_with_hello();
        let before = counts();
        s.browser_asks_unlock();
        let after = counts();
        assert_eq!(after.0, before.0, "the window was raised");
        assert_eq!(after.2, before.2 + 1, "no system prompt was asked");
        assert!(s.busy);
    }

    #[test]
    fn auto_unlock_cancel_answers_refused_and_does_not_raise() {
        let mut s = locked_with_hello();
        s.browser_asks_unlock();
        let before = counts();
        s.unlock_failed(&Fail::Hello(HelloError::Cancelled));
        let after = counts();
        assert_eq!(after.1, before.1 + 1, "the browser was not told");
        assert_eq!(after.0, before.0, "a cancel raised the window");
        assert!(!s.lock_ui.from_browser);
    }

    #[test]
    fn auto_unlock_two_requests_give_one_prompt() {
        let mut s = locked_with_hello();
        let before = counts();
        s.browser_asks_unlock();
        s.browser_asks_unlock();
        assert_eq!(counts().2, before.2 + 1);
        assert_eq!(counts().0, before.0);
    }
}
