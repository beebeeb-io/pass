//! "Continue as" in the window: the card on the sign-in page, the page after the press, and what Pass leaves for the
//! other apps on this computer. The work is in `flow::continue_as`.

use std::sync::atomic::{AtomicU64, Ordering};

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::devices::sessions;
use beebeeb_pass::share::own_identity;

use super::*;
use crate::flow::continue_as::{self as work, Account, Door, Own, Refused, Stop};
use crate::net::block_on;

/// What the window knows of it.
pub struct ContinueUi {
    door: Arc<dyn Door>,
    shelf: Arc<Shelf>,
    /// The account the sign-in page offers.
    pub card: Option<Account>,
    /// The account of the page after the press. Taken once: a card that is found later changes nothing there.
    pub page: Option<Account>,
    pub refused: Option<Refused>,
    /// The question or the sign-in that runs for `page`.
    stop: Option<Arc<Stop>>,
    /// Goes up with every look; an older answer counts for nothing.
    look: u64,
    /// Nothing of Pass stands there any more, as far as this run knows.
    withdrawn: bool,
}

impl ContinueUi {
    pub fn new(door: Arc<dyn Door>) -> Self {
        Self {
            shelf: Arc::new(Shelf::new(door.clone())),
            door,
            card: None,
            page: None,
            refused: None,
            stop: None,
            look: 0,
            withdrawn: false,
        }
    }
}

impl Refused {
    /// The bold line. `app`: the name of the other app.
    pub fn title(self, app: &str) -> String {
        let touch = crate::platform::unlock_name();
        match self {
            Self::Cancelled => format!("You cancelled {touch}"),
            Self::NotRecognized => format!("{touch} did not recognize you"),
            Self::Gone => format!(
                "{app} is no longer signed in on {}",
                crate::platform::device_name()
            ),
            Self::NotOffered => format!("You can't continue from {app} right now"),
            Self::NotProven => format!("Open {app} once, then try again"),
            Self::Suspended => "This account is suspended".into(),
            Self::Deleted => "This account was deleted".into(),
            Self::TooOften => "Too many tries".into(),
            Self::Wrong => "Something went wrong".into(),
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Cancelled | Self::NotRecognized => {
                "Nothing was signed in. You can try again or choose another way."
            }
            Self::TooOften => "Nothing was signed in. Wait a moment, then try again.",
            _ => "Nothing was signed in. Sign in another way.",
        }
    }

    /// Whether the page offers to try again.
    pub fn again(self) -> bool {
        matches!(self, Self::Cancelled | Self::NotRecognized | Self::TooOften)
    }
}

impl State {
    // -- the account of another app --------------------------------------------------------------------------------

    /// The sign-in page opened: look whether another app here is signed in. Not without Touch ID, which has to seal the
    /// vault afterwards, and not next to an offline vault, where a sign-in turns sync on.
    pub(super) fn look_for_account(&mut self) {
        self.cont.look = self.cont.look.wrapping_add(1);
        if self.is_local() || !self.hello_ok {
            self.cont.card = None;
            return;
        }
        let Some(net) = work::client(&self.wire) else {
            return;
        };
        let (door, api, look) = (self.cont.door.clone(), self.api.clone(), self.cont.look);
        self.start_worker(move || {
            let card = work::find(&*door, &net, &api);
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.cont.look == look {
                    s.cont.card = card;
                }
            }))
        });
    }

    /// The button on the card: its own page, with the question over it.
    pub fn continue_open(&mut self) {
        if self.busy {
            return;
        }
        let Some(account) = self.cont.card.clone() else {
            return;
        };
        self.password.clear();
        self.problem = None;
        self.cont.page = Some(account);
        self.screen = Screen::ContinueAs;
        self.continue_ask();
    }

    /// Ask for Touch ID, and sign in after a yes.
    pub fn continue_ask(&mut self) {
        if self.busy {
            return;
        }
        let Some(account) = self.cont.page.clone() else {
            return;
        };
        let Some(net) = work::client(&self.wire) else {
            self.cont.refused = Some(Refused::Wrong);
            return;
        };
        let stop = Arc::new(Stop::default());
        self.cont.refused = None;
        self.cont.stop = Some(stop.clone());
        self.problem = None;
        let (session, door, dir, api, generation) = (
            self.session.clone(),
            self.cont.door.clone(),
            self.dir.clone(),
            self.api.clone(),
            self.live_gen,
        );
        self.spawn(move || {
            let r = work::continue_as(&session, &net, &*door, &dir, &api, &account, &stop);
            Done::Apply(Box::new(move |s: &mut State| {
                s.continue_done(&stop, generation, r)
            }))
        });
    }

    fn continue_done(&mut self, stop: &Arc<Stop>, generation: u64, r: Result<Opened, Refused>) {
        if !self
            .cont
            .stop
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, stop))
        {
            // The page was left just as it finished: what was written goes and the sign-in ends.
            if r.is_ok() {
                self.drop_check();
            }
            return;
        }
        self.cont.stop = None;
        match r {
            Ok(o) => {
                self.cont.page = None;
                self.cont.card = None;
                if let Some(bag) = &o.keybag {
                    self.email.text = bag.email.clone();
                }
                self.unlocked(generation, Ok(o));
            }
            Err(refused) => {
                if refused == Refused::Gone {
                    self.cont.card = None;
                }
                self.cont.refused = Some(refused);
            }
        }
    }

    /// Back to the sign-in page. The question goes off the screen; `busy` stays until its worker has ended.
    pub fn continue_leave(&mut self) {
        self.continue_stop();
        self.go_sign_in();
    }

    pub(super) fn continue_stop(&mut self) {
        if let Some(stop) = self.cont.stop.take() {
            stop.stop();
        }
        self.cont.page = None;
        self.cont.refused = None;
    }

    // -- the account of Pass, for the others -----------------------------------------------------------------------

    /// A vault opened. The session of an account that just loaded is left for the other apps; one that turned out to be
    /// over is taken away. A lock leaves it, an offline vault has none, and neither has somebody who opens Pass only with
    /// the password: the card opens with Touch ID or the password of the Mac.
    pub(super) fn leave_account(&mut self) {
        if self.is_local() || !self.cont.door.leaves() {
            return;
        }
        let touch = self.hello_ok && self.keybag.as_ref().is_some_and(Keybag::has_hello);
        if self.session_is_over() || !touch {
            return self.withdraw_account();
        }
        if !self.open.as_ref().is_some_and(|o| o.online) {
            return;
        }
        self.cont.withdrawn = false;
        let shelf = self.cont.shelf.clone();
        let (turn, session, api) = (shelf.turn(), self.session.clone(), self.api.clone());
        let _ = rune::task::spawn("pass-continue", move || shelf.keep(turn, &session, &api));
    }

    /// The account is gone from this computer, or its session ended.
    pub(super) fn withdraw_account(&mut self) {
        if !self.cont.door.leaves() || std::mem::replace(&mut self.cont.withdrawn, true) {
            return;
        }
        let shelf = self.cont.shelf.clone();
        let turn = shelf.turn();
        let _ = rune::task::spawn("pass-continue", move || shelf.withdraw(turn));
    }

    /// The server said that the session of this account is over: on the lock screen, or in a line of the open vault.
    pub(super) fn session_is_over(&self) -> bool {
        let said = |words: Option<&str>| {
            words.is_some_and(|w| {
                w == Fail::Expired.words() || w == Fail::AccountDeleted.words() || w == flow::ENDED
            })
        };
        !self.is_local()
            && (self.lock_ui.ended
                || said(self.note.as_deref())
                || said(self.problem)
                || said(self.offline_why))
    }
}

// -- leaving ---------------------------------------------------------------------------------------------------

/// Leaves and withdraws in the order in which it was asked, whichever worker is first: a card never comes back after a
/// sign-out, and a late withdraw never takes the card of the next sign-in.
pub struct Shelf {
    door: Arc<dyn Door>,
    asked: AtomicU64,
    /// The turn that wrote last.
    written: Mutex<u64>,
}

impl Shelf {
    pub fn new(door: Arc<dyn Door>) -> Self {
        Self {
            door,
            asked: AtomicU64::new(0),
            written: Mutex::new(0),
        }
    }

    /// Take this on the window's thread, when the person does something; the worker then brings it along.
    pub fn turn(&self) -> u64 {
        self.asked.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The open session of `s` for the other apps. An offline vault, a locked one and a server that does not answer leave
    /// what was there.
    pub fn keep(&self, turn: u64, s: &Shared, api: &str) {
        // First what the server knows, over a client of its own: the session stays free for other jobs, and no key waits.
        let Some(reader) = hold(s).reader() else {
            return;
        };
        let Some(token) = reader.session_token() else {
            return;
        };
        let Ok((user_id, email)) = block_on(own_identity(&reader)) else {
            return;
        };
        if user_id.is_empty() || email.is_empty() {
            return;
        }
        let session = block_on(sessions(&reader))
            .ok()
            .and_then(|all| all.into_iter().find(|x| x.current))
            .map(|x| x.id);
        let master = {
            let g = hold(s);
            // Locked, signed out or signed in again meanwhile.
            if g.token().as_deref() != Some(token) {
                return;
            }
            match g.auth().master_key() {
                Some(m) => MasterKey::from_bytes(*m.to_bytes()),
                None => return,
            }
        };
        // After the session: a withdraw waits for this lock and must never wait for the network.
        let mut written = self
            .written
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.asked.load(Ordering::SeqCst) != turn {
            return;
        }
        *written = turn;
        self.door.keep(&Own {
            api,
            user_id: &user_id,
            email: &email,
            token,
            master: &master,
            session: session.as_deref(),
        });
    }

    pub fn withdraw(&self, turn: u64) {
        let mut written = self
            .written
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *written < turn {
            *written = turn;
            self.door.withdraw();
        }
    }
}

fn hold(s: &Shared) -> std::sync::MutexGuard<'_, Session> {
    s.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::continue_as::tests::{Cloud, Fake, NEW};

    /// The frame loop, until `done`.
    fn until(s: &mut State, done: impl Fn(&State) -> bool) {
        for _ in 0..600 {
            if done(s) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
            s.drain();
        }
        panic!("it never came");
    }

    /// Pass at its sign-in page, beside an app that is signed in.
    fn at_sign_in() -> (State, Arc<Cloud>, Arc<Fake>, PathBuf) {
        let (cloud, door) = (Cloud::new(), Arc::new(Fake::default()));
        let dir = std::env::temp_dir().join(format!("bbpass-ca-{}", Uuid::new_v4()));
        let mut s = State::with(dir.clone(), cloud.net(), "http://test/api".into(), true);
        s.ext_probe = || None;
        s.cont = ContinueUi::new(door.clone());
        s.go_sign_in();
        until(&mut s, |s| s.cont.card.is_some());
        (s, cloud, door, dir)
    }

    #[test]
    fn a_card_signs_in_leaves_one_of_pass_and_a_sign_out_takes_it_away() {
        let (mut s, cloud, door, dir) = at_sign_in();
        s.continue_open();
        assert_eq!(s.screen, Screen::ContinueAs);
        until(&mut s, |s| !s.busy);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.cont.refused);
        assert_eq!(s.email.text, "a@beebeeb.io");
        assert!(s.cont.page.is_none() && s.cont.card.is_none());
        let left = format!("keep a@beebeeb.io {NEW} own-session");
        until(&mut s, |_| door.log().last() == Some(&left));
        // A lock leaves it.
        s.lock();
        assert!(!door.log().contains(&"withdraw".to_string()));
        s.sign_out();
        until(&mut s, |_| {
            door.log().last().is_some_and(|l| l == "withdraw")
        });
        assert!(Keybag::load(&dir).is_none());
        assert!(cloud.used(NEW));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn leaving_the_page_signs_nobody_in() {
        let (mut s, cloud, door, dir) = at_sign_in();
        s.continue_open();
        s.continue_leave();
        assert_eq!(s.screen, Screen::SignIn);
        until(&mut s, |s| !s.busy);
        cloud.wait_ended();
        assert_eq!(s.screen, Screen::SignIn);
        assert!(s.open.is_none() && s.keybag.is_none() && Keybag::load(&dir).is_none());
        assert!(!door.log().iter().any(|l| l.starts_with("keep")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_refusal_stays_on_the_page_with_its_words() {
        let (mut s, _, door, dir) = at_sign_in();
        *door.answer.lock().unwrap() = Some(Refused::Gone);
        s.continue_open();
        until(&mut s, |s| !s.busy);
        assert_eq!(s.screen, Screen::ContinueAs);
        assert_eq!(s.cont.refused, Some(Refused::Gone));
        assert!(s.cont.card.is_none() && s.cont.page.is_some());
        assert_eq!(door.log().last().unwrap(), "remove");
        assert!(Refused::Cancelled.again() && !Refused::Gone.again());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_ended_session_takes_the_card_away_once() {
        let (mut s, _, door, dir) = at_sign_in();
        s.lock_ui.ended = true;
        s.inbox.lock().unwrap().push(Done::Quiet(Box::new(|_| {})));
        s.drain();
        until(&mut s, |_| {
            door.log().last().is_some_and(|l| l == "withdraw")
        });
        assert!(s.cont.withdrawn);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_late_withdraw_or_keep_of_before_changes_nothing() {
        let (cloud, door) = (Cloud::new(), Arc::new(Fake::default()));
        let shelf = Shelf::new(door.clone());
        let session: Shared = Arc::new(Mutex::new(Session::new(cloud.net())));
        {
            let mut g = session.lock().unwrap();
            g.adopt_session(NEW);
            g.unlock(&MasterKey::from_bytes([7; 32])).unwrap();
        }
        let (first, out, second) = (shelf.turn(), shelf.turn(), shelf.turn());
        shelf.keep(first, &session, "http://test/api");
        assert!(door.log().is_empty());
        shelf.keep(second, &session, "http://test/api");
        shelf.withdraw(out);
        assert_eq!(door.log().len(), 1);
        shelf.withdraw(shelf.turn());
        assert_eq!(door.log().last().unwrap(), "withdraw");
    }
}
