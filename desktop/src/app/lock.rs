//! The lock area of the window state.

#[allow(unused_imports)]
use super::*;
use crate::hello::HelloError;
use std::path::Path;

/// Wrong or cancelled Hello checks before it pauses and the lock screen asks for the password (or PIN).
pub const HELLO_TRIES: u8 = 5;

/// The platform-unlock step shown from the lock screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// "Turn on" the platform unlock: asks for the password once.
    Offer,
    /// Hello isn't set up on this device, or Pass isn't allowed to use it.
    Unavailable,
}

/// What only the lock screen knows.
pub struct LockUi {
    /// Failed Hello checks since the last good unlock.
    pub hello_fails: u8,
    /// The server ended the session: only the password (a full sign-in) opens the vault now.
    pub ended: bool,
    pub step: Option<Step>,
    pub has_pin: bool,
    /// The PIN field is showing instead of the password.
    pub pin_mode: bool,
    pub pin: TextEdit,
}

impl Default for LockUi {
    fn default() -> Self {
        Self {
            hello_fails: 0,
            ended: false,
            step: None,
            has_pin: false,
            pin_mode: false,
            pin: TextEdit::default().secure(),
        }
    }
}

impl LockUi {
    pub fn load(dir: &Path) -> Self {
        Self {
            has_pin: flow::PinFile::load(dir).is_some(),
            ..Self::default()
        }
    }

    pub fn hello_paused(&self) -> bool {
        self.hello_fails >= HELLO_TRIES
    }

    /// Fold a failed unlock into the screen's state. Cancelling the prompt is a choice, not a failed try.
    pub fn failed(&mut self, f: &Fail) {
        match f {
            Fail::Hello(HelloError::Cancelled) => {}
            Fail::Hello(HelloError::Unavailable) => self.step = Some(Step::Unavailable),
            Fail::Hello(HelloError::Failed) => {
                self.hello_fails = self.hello_fails.saturating_add(1)
            }
            Fail::Expired => self.ended = true,
            Fail::PinGone => {
                self.has_pin = false;
                self.pin_mode = false;
                self.ended = true;
            }
            _ => {}
        }
    }

    /// A vault opened: every counter starts again.
    pub fn opened(&mut self) {
        let has_pin = self.has_pin;
        *self = Self {
            has_pin,
            ..Self::default()
        };
    }
}

/// The picker's words for each `AUTO_LOCK` preset.
pub fn auto_lock_words(i: usize) -> String {
    match AUTO_LOCK[i % AUTO_LOCK.len()] {
        None => "Never".to_string(),
        Some(s) if s < 3600.0 => {
            let m = (s / 60.0).round() as u32;
            format!("After {m} minute{}", if m == 1 { "" } else { "s" })
        }
        Some(s) => {
            let h = (s / 3600.0).round() as u32;
            format!("After {h} hour{}", if h == 1 { "" } else { "s" })
        }
    }
}

impl State {
    /// An unlock (or the Hello step) failed: say why, and count it.
    pub fn unlock_failed(&mut self, f: &Fail) {
        if *f == Fail::NotEnabled {
            return self.not_enabled();
        }
        self.problem = Some(f.words());
        if self.screen == Screen::Locked {
            self.lock_ui.failed(f);
        }
    }

    /// Unlock with the PIN typed in the PIN field; wiped at once.
    pub fn submit_pin(&mut self) {
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        if self.busy || !pin_ok(&self.lock_ui.pin.text) {
            return;
        }
        let pin = Zeroizing::new(self.lock_ui.pin.text.clone());
        self.lock_ui.pin.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Opened(flow::unlock(&session, &dir, &bag, How::Pin(pin))));
    }

    pub fn toggle_pin_mode(&mut self) {
        self.lock_ui.pin_mode = !self.lock_ui.pin_mode && self.lock_ui.has_pin;
        self.lock_ui.pin.clear();
        self.password.clear();
        self.problem = None;
    }

    /// The Hello step: show it, or leave it for the password screen.
    pub fn show_hello_step(&mut self, on: bool) {
        self.lock_ui.step = on.then_some(if self.hello_ok {
            Step::Offer
        } else {
            Step::Unavailable
        });
        self.password.clear();
        self.problem = None;
    }

    /// Turn Hello on: the password opens the vault and binds the key to this device.
    pub fn turn_on_hello(&mut self) {
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || {
            Done::Opened(flow::unlock(
                &session,
                &dir,
                &bag,
                How::PasswordTurnOnHello(pw),
            ))
        });
    }

    pub fn set_auto_lock(&mut self, i: usize) {
        if i < AUTO_LOCK.len() {
            self.auto_lock = i;
            self.touch();
        }
    }

    /// Unlock: the typed password opens the keybag and is wiped at once.
    pub fn submit_unlock(&mut self) {
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Opened(flow::unlock(&session, &dir, &bag, How::Password(pw))));
    }

    /// Unlock with the platform unlock: the prompt runs on the worker, the key is bound to the credential.
    pub fn unlock_hello(&mut self) {
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.problem = None;
        #[cfg(debug_assertions)]
        if self.demo_hello {
            let dir = self.dir.clone();
            self.spawn(move || Done::Opened(crate::demo::unlock_hello(&dir, &bag)));
            return;
        }
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Opened(flow::unlock(&session, &dir, &bag, How::Hello)));
    }

    /// Lock now: the plaintext goes from the window and, on a worker, from the session; the keybag stays.
    pub fn lock(&mut self) {
        let was_open = self.open.is_some();
        self.acct.reset();
        // The window only shows "locked" once the session has really let go of its keys. A worker does it
        // (the session may be busy with the network); when none can start, try it here; when neither works the
        // vault stays open with the reason.
        let session = self.session.clone();
        let started = rune::task::spawn("pass-lock", move || flow::lock_session(&session)).is_ok();
        if !started && !flow::try_lock_session(&self.session) {
            self.problem = Some(
                "Beebeeb couldn't lock the vault. It is still open; close the app to be safe.",
            );
            return;
        }
        self.open = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.draft = Draft::blank();
        self.confirm_delete = false;
        self.gen_out.clear();
        self.import_preview = None;
        self.import_note = None;
        self.data.wipe();
        self.quick = false;
        self.quick_query.clear();
        self.search.clear();
        self.revealed.clear();
        self.password.clear();
        self.problem = None;
        self.note = None;
        self.clear_clip = true;
        self.lock_ui.pin.clear();
        self.lock_ui.pin_mode = false;
        self.lock_ui.has_pin = flow::PinFile::load(&self.dir).is_some();
        self.wipe_sensitive();
        self.screen = Screen::Locked;
        if was_open {
            self.browsers_state(beebeeb_pass::pair::AppState::Locked);
        }
    }

    /// Everything decrypted or secret that the other screens hold, gone on lock. An open link is cancelled:
    /// its worker sees `cancel`, drops the handshake (`link_cancel`) and with it any key that arrived.
    fn wipe_sensitive(&mut self) {
        self.hist.clear();
        self.send.created = None;
        self.send.created_words.clear();
        self.send.password.clear();
        self.quick_gen.clear();
        self.health.report = None;
        self.share = share::ShareState::new();
        self.emergency.released = None;
        self.travel.password.clear();
        self.link
            .cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.link.code.clear();
        self.link.password.clear();
        self.link.problem = None;
    }

    // -- auto-lock and the frame clock --------------------------------------------------------------------

    pub fn auto_lock_secs(&self) -> Option<f64> {
        AUTO_LOCK[self.auto_lock % AUTO_LOCK.len()]
    }

    pub fn cycle_auto_lock(&mut self) {
        self.auto_lock = (self.auto_lock + 1) % AUTO_LOCK.len();
        self.touch();
    }

    /// Everything the person can edit, folded to a number: a change means they are still here.
    pub(super) fn fingerprint(&self) -> u64 {
        let mut n = self.selected.map_or(0, |i| i as u64 + 1)
            + (self.pane as u64) * 7
            + u64::from(self.quick) * 11;
        let mut add = |e: &TextEdit| {
            n = n
                .wrapping_mul(31)
                .wrapping_add(e.text.len() as u64 * 17 + e.focus as u64)
        };
        for e in [
            &self.search,
            &self.quick_query,
            &self.import_path,
            &self.draft.title,
            &self.draft.url,
            &self.draft.totp,
            &self.draft.notes,
        ] {
            add(e);
        }
        for f in &self.draft.fields {
            add(&f.name);
            add(&f.value);
        }
        n
    }

    /// One step of the clock: lock when idle for too long, note the wall clock for one-time codes.
    /// True when something the screen shows changed.
    pub fn tick(&mut self, now: f64, unix: u64) -> bool {
        self.now = now;
        let print = self.fingerprint();
        if print != self.print {
            self.print = print;
            self.touch();
        }
        if self.open.is_some()
            && self
                .auto_lock_secs()
                .is_some_and(|limit| now - self.last_activity >= limit)
        {
            self.lock();
            return true;
        }
        let rolled = unix != self.unix;
        self.unix = unix;
        rolled && self.totp_shown()
    }

    /// Seconds until the clock must run again, or `None` when nothing is due.
    pub fn next_due(&self) -> Option<f64> {
        self.open.as_ref()?;
        let lock = self
            .auto_lock_secs()
            .map(|l| (l - (self.now - self.last_activity)).max(0.1));
        let code = self.totp_shown().then_some(1.0);
        [lock, code].into_iter().flatten().reduce(f64::min)
    }

    pub(super) fn totp_shown(&self) -> bool {
        self.pane == Pane::Detail && self.shown_item().is_some_and(|i| i.totp.is_some())
    }

    pub fn shown_item(&self) -> Option<&Item> {
        self.open
            .as_ref()?
            .items
            .get(self.selected?)
            .map(|(_, i)| i)
    }

    /// The current one-time code and the seconds it has left, for the shown item.
    pub fn totp_now(&self) -> Option<(String, u64)> {
        let t = Totp::parse(self.shown_item()?.totp.as_deref()?).ok()?;
        Some((t.code_at(self.unix), t.remaining(self.unix)))
    }
}

/// Six ASCII digits, the same rule the crate enforces.
pub fn pin_ok(pin: &str) -> bool {
    beebeeb_pass::pin::pin_valid(pin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_failed_hello_checks_pause_it_but_cancel_does_not_count() {
        let mut u = LockUi::default();
        for _ in 0..10 {
            u.failed(&Fail::Hello(HelloError::Cancelled));
        }
        assert!(!u.hello_paused());
        for _ in 0..HELLO_TRIES - 1 {
            u.failed(&Fail::Hello(HelloError::Failed));
        }
        assert!(!u.hello_paused());
        u.failed(&Fail::Hello(HelloError::Failed));
        assert!(u.hello_paused());
        u.opened();
        assert!(!u.hello_paused());
    }

    #[test]
    fn expired_session_and_spent_pin_show_the_sign_in_notice() {
        let mut u = LockUi {
            has_pin: true,
            pin_mode: true,
            ..LockUi::default()
        };
        u.failed(&Fail::PinGone);
        assert!(u.ended && !u.has_pin && !u.pin_mode);
        let mut u = LockUi::default();
        u.failed(&Fail::Expired);
        assert!(u.ended);
        u.opened();
        assert!(!u.ended);
    }

    #[test]
    fn unavailable_hello_opens_its_own_step() {
        let mut u = LockUi::default();
        u.failed(&Fail::Hello(HelloError::Unavailable));
        assert_eq!(u.step, Some(Step::Unavailable));
    }

    #[test]
    fn every_preset_has_words() {
        let all: Vec<String> = (0..AUTO_LOCK.len()).map(auto_lock_words).collect();
        assert_eq!(
            all,
            [
                "After 1 minute",
                "After 5 minutes",
                "After 15 minutes",
                "After 30 minutes",
                "After 1 hour",
                "Never"
            ]
        );
    }

    #[test]
    fn pins_are_six_digits() {
        assert!(pin_ok("012345") && !pin_ok("12345") && !pin_ok("12345a") && !pin_ok("1234567"));
    }

    #[test]
    fn lock_empties_what_other_screens_hold() {
        use crate::net::{Net, fake::Server};
        let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", uuid::Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(Server::default()),
            "http://t/api".into(),
            false,
        );
        s.hist.revisions = Some(Vec::new());
        s.hist.confirm = Some(3);
        s.send.created = Some(beebeeb_pass::send::SendCreated {
            id: "i".into(),
            url: "https://x/#key".into(),
        });
        s.send.created_words = "Link created".into();
        s.send.password.text = "pw-send".into();
        s.quick_gen = "generated".into();
        s.health.report = Some(Default::default());
        s.share.password.text = "pw-share".into();
        s.share.members = vec![];
        s.share.waiting_for = Some("x@y.z".into());
        s.emergency.released = Some(vec![("Vault".into(), 2)]);
        s.travel.password.text = "pw-travel".into();
        s.link.code.text = "ABCD1234".into();
        s.link.password.text = "pw-link".into();
        let cancel = s.link.cancel.clone();
        s.lock();
        assert!(s.hist.revisions.is_none() && s.hist.confirm.is_none());
        assert!(
            s.send.created.is_none()
                && s.send.created_words.is_empty()
                && s.send.password.text.is_empty()
        );
        assert!(s.quick_gen.is_empty() && s.health.report.is_none());
        assert!(s.share.password.text.is_empty() && s.share.waiting_for.is_none());
        assert!(s.emergency.released.is_none() && s.travel.password.text.is_empty());
        assert!(s.link.code.text.is_empty() && s.link.password.text.is_empty());
        assert!(
            cancel.load(std::sync::atomic::Ordering::Relaxed),
            "an open link's worker is told to stop"
        );
        assert_eq!(s.screen, Screen::Locked);
    }
}
