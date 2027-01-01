//! The paired-browser side of the window state: what the service tells the window, and what the window tells it.
//! The service (`crate::browser`) owns the pipe and the pair records; here a lock, an unlock or a sign-out is
//! passed on, and what a browser did is applied. A lock or sign-out that a browser caused is never sent back
//! (the service skips the connection it came from).

use super::*;
use crate::browser::{BrowserEvent, Browsers, PairPrompt};
use crate::hello::HelloError;
use beebeeb_pass::pair::AppState;

/// What the welcome page says after the browser signed this computer out.
const SIGNED_OUT_BROWSER: &str = "You were signed out because you signed out in your browser.";

thread_local! {
    /// The question a browser sign-out raised: 0 when none is open, else that question's own number.
    static SIGN_OUT_ASK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Goes up with each question, so a clock left from an older one never hits a newer one.
    static SIGN_OUT_ASK_NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

#[cfg(test)]
thread_local! {
    static RAISED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static REFUSED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static PROMPTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A browser sign-out question is open.
fn ask_is_open() -> bool {
    SIGN_OUT_ASK.with(|c| c.get() != 0)
}

/// Close the open question (its 60-second clock can no longer hit anything).
fn ask_clear() {
    SIGN_OUT_ASK.with(|c| c.set(0));
}

impl State {
    /// The browser signed out: sign out here too, and the welcome page says why.
    fn signed_out_by_browser(&mut self) {
        self.sign_out();
        self.problem = Some(SIGNED_OUT_BROWSER);
    }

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
        // While the sign-out question is open: a lock closes it and signs out right then; any other
        // message from the browser changes nothing.
        if ask_is_open() {
            if e == BrowserEvent::Lock {
                ask_clear();
                self.signed_out_by_browser();
            }
            return;
        }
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
                } else if (self.keybag.is_some() || self.open.is_some())
                    && !self.ask_before_sign_out()
                {
                    self.signed_out_by_browser();
                }
            }
            BrowserEvent::RequestUnlock => self.browser_asks_unlock(),
            BrowserEvent::PairPrompt | BrowserEvent::Changed => {}
        }
    }

    /// The browser signed out while an item is being typed: bring the window forward with the question, and a clock on
    /// a worker that signs out after 60 seconds without an answer. True when the question is open; false signs out
    /// at once. The clock looks at the question's own number, so an old one never hits a newer question.
    fn ask_before_sign_out(&mut self) -> bool {
        if !(self.open.is_some() && self.pane == Pane::Edit && !self.draft.is_untouched()) {
            return false;
        }
        let id = SIGN_OUT_ASK_NEXT.with(|c| {
            let n = c.get();
            c.set(n + 1);
            n
        });
        SIGN_OUT_ASK.with(|c| c.set(id));
        raise_window();
        let started = self.start_worker(move || {
            std::thread::sleep(Duration::from_secs(60));
            Done::Quiet(Box::new(move |s: &mut State| {
                if SIGN_OUT_ASK.with(|c| c.get()) == id {
                    ask_clear();
                    s.signed_out_by_browser();
                }
            }))
        });
        if !started {
            // No clock could start: never hold the sign-in longer than that minute.
            ask_clear();
            return false;
        }
        true
    }

    /// A browser sign-out waits on the question, and the item being typed still stands in the editor.
    pub fn browser_sign_out_ask_open(&self) -> bool {
        ask_is_open() && self.open.is_some() && self.pane == Pane::Edit && !self.draft.is_untouched()
    }

    /// Every frame: a browser sign-out question closes when Pass was locked (it signs out right then), and it goes
    /// with a sign-out from elsewhere (no second one). The clock closes it after a minute at the latest. True when
    /// the question was closed.
    pub(super) fn browser_sign_out_sweep(&mut self) -> bool {
        if !ask_is_open() {
            return false;
        }
        if self.screen == Screen::Locked || self.open.is_none() {
            ask_clear();
            if self.keybag.is_some() || self.screen == Screen::Locked {
                self.signed_out_by_browser();
            }
            return true;
        }
        false
    }

    /// Escape on the question: it stays, and the 60 second clock goes on.
    pub fn browser_sign_out_wait(&mut self) {
        self.touch();
    }

    /// "Sign out without saving": the typed item goes and this computer signs out now.
    pub fn browser_sign_out_without(&mut self) {
        self.touch();
        if !ask_is_open() {
            return;
        }
        ask_clear();
        self.signed_out_by_browser();
    }

    /// "Save and sign out": save the item, then sign out when the save is done. A save that fails leaves the reason in
    /// the editor and the question open, so nothing is lost by itself.
    pub fn browser_sign_out_save(&mut self) {
        self.touch();
        if self.busy || !ask_is_open() {
            return;
        }
        let item = match self.draft.to_item(now_ms()) {
            Ok(i) => i,
            Err(words) => {
                self.problem = Some(words);
                return;
            }
        };
        let Some(vault) = self.writable() else { return };
        if self.draft.vault.is_some_and(|v| v != vault) {
            self.problem = Some(Fail::VaultGone.words());
            return;
        }
        let id = self.draft.id.unwrap_or_else(Uuid::new_v4);
        let base = self.draft.base.clone();
        let edited = base.is_some();
        self.problem = None;
        let ask = SIGN_OUT_ASK.with(|c| c.get());
        let generation = self.live_gen;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let (inbox, waker) = (self.inbox.clone(), self.waker.clone());
        self.spawn(move || {
            let result = match &base {
                Some(base) => flow::update_now(&session, &dir, vault, id, item, base),
                None => flow::save_now(&session, &dir, vault, id, item),
            };
            let ok = result.is_ok();
            inbox
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Done::Changed {
                    result,
                    note: None,
                    select: Some(id),
                    saved: true,
                });
            if let Some(w) = waker.clone() {
                w();
            }
            if ok {
                let _ = super::item::after_save(&session, &dir, vault, id, edited);
            }
            Done::Quiet(Box::new(move |s: &mut State| {
                if ok && s.live_gen == generation && SIGN_OUT_ASK.with(|c| c.get()) == ask {
                    ask_clear();
                    s.signed_out_by_browser();
                }
            }))
        });
    }

    /// The extension wants this app unlocked (the popup's button, or the page's automatic offer: the same
    /// request). With Hello on only the system prompt shows, the window stays behind. A request that comes
    /// while a prompt is up joins it. With Hello off, paused or ended the lock screen is the way in, so the
    /// window comes forward (and the extension hears Pass is asked for in its own window). An open or
    /// signed-out app does nothing.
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
            if let Some(b) = &self.browsers {
                b.unlock_in_window();
            }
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

    /// A signed-in app with one item in the vault, the vault open.
    fn signed_in_open() -> State {
        let dir = std::env::temp_dir().join(format!("bbpass-bso-{}", Uuid::new_v4()));
        let server = Server::default();
        let (phrase, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let mut s = State::with(
            dir,
            Net::new(server),
            "http://test/api".into(),
            false,
        );
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase;
        s.submit_recovery();
        for _ in 0..1200 {
            if !s.busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            s.drain();
        }
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        let vault = s.open.as_ref().unwrap().vault_id;
        let item = Item::new(ItemType::Login, "GitHub", 1);
        s.open = Some(flow::save(&s.session, &s.dir, vault, Uuid::new_v4(), item).unwrap());
        s.selected = Some(0);
        s
    }

    #[test]
    fn signing_out_in_the_browser_asks_when_an_item_is_typed() {
        ask_clear();
        let mut s = signed_in_open();
        s.edit_item();
        assert_eq!(s.pane, Pane::Edit);
        s.draft.title.text = "GitHub (work)".into();
        let before = counts();
        s.on_browser(BrowserEvent::SignedOut);
        assert!(s.browser_sign_out_ask_open(), "no question was asked");
        assert_eq!(s.screen, Screen::Vault, "the app signed out anyway");
        assert!(s.open.is_some());
        assert_eq!(counts().0, before.0 + 1, "the window was not raised");
        assert!(s.problem.is_none());
        ask_clear();
    }

    #[test]
    fn without_typing_it_signs_out_at_once() {
        ask_clear();
        let mut s = signed_in_open();
        assert_eq!(s.pane, Pane::Detail);
        let before = counts();
        s.on_browser(BrowserEvent::SignedOut);
        assert!(!s.browser_sign_out_ask_open(), "a question was asked");
        assert_eq!(s.screen, Screen::Welcome, "the app stayed signed in");
        assert!(s.open.is_none());
        assert_eq!(counts().0, before.0, "the window was raised");
    }

    #[test]
    fn sign_out_without_saving_signs_out() {
        ask_clear();
        let mut s = signed_in_open();
        s.edit_item();
        s.draft.title.text = "GitHub (work)".into();
        s.on_browser(BrowserEvent::SignedOut);
        assert!(s.browser_sign_out_ask_open());
        s.browser_sign_out_without();
        assert!(!s.browser_sign_out_ask_open(), "the question stayed");
        assert_eq!(s.screen, Screen::Welcome, "the app stayed signed in");
        assert!(s.open.is_none());
    }
}
