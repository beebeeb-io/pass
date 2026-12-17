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
    /// The Hello prompt running now was asked for by a paired browser: its answer goes back to the browser.
    pub from_browser: bool,
    pub has_pin: bool,
    /// The PIN field is showing instead of the password.
    pub pin_mode: bool,
    pub pin: TextEdit,
    /// Offline vault: "Forgot your password?" is showing (recovery phrase and a new password).
    pub forgot: bool,
    pub phrase: TextEdit,
    pub new_password: TextEdit,
    /// The import pane shows the file password in clear (reset on open and on lock).
    pub show_import_password: bool,
    /// The password was changed elsewhere on a two-step account: the typed password waits here (memory only)
    /// while the code field shows; the flag says the Hello opt-in was what asked.
    pub code_pw: Option<(Zeroizing<String>, bool)>,
    pub code: TextEdit,
}

impl Default for LockUi {
    fn default() -> Self {
        Self {
            hello_fails: 0,
            ended: false,
            step: None,
            from_browser: false,
            has_pin: false,
            pin_mode: false,
            pin: TextEdit::default().secure(),
            forgot: false,
            phrase: TextEdit::default(),
            new_password: TextEdit::default().secure(),
            show_import_password: false,
            code_pw: None,
            code: TextEdit::default(),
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

/// An offline vault opened (or not): `root.json` may have changed on disk (platform unlock added, password
/// replaced), so the window's copy is read again with the result.
fn local_opened(dir: &Path, r: Result<Opened, Fail>) -> Done {
    let file = r.is_ok().then(|| flow::local::load_file(dir)).flatten();
    Done::Apply(Box::new(move |s: &mut State| match r {
        Ok(o) => {
            if file.is_some() {
                s.local.file = file;
            }
            s.opened(o);
        }
        Err(f) => s.unlock_failed(&f),
    }))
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

/// A changed-elsewhere unlock on a two-step account is not a failure: the screen asks for the code and keeps the
/// typed password (in memory) for it.
fn needs_code(r: Result<Opened, Fail>, pw: Zeroizing<String>, hello: bool) -> Done {
    match r {
        Err(Fail::NeedsCode) => Done::Apply(Box::new(move |s: &mut State| {
            s.lock_ui.code_pw = Some((pw, hello));
            s.lock_ui.code.clear();
            s.problem = None;
        })),
        r => Done::Opened(r),
    }
}

/// An online password unlock (no offline note) asks for the server's password copy in the background.
fn ensure_copy_after(session: &Shared, r: &Result<Opened, Fail>, password: Zeroizing<String>) {
    if r.as_ref().is_ok_and(|o| o.note.is_none()) {
        flow::ensure_copy_later(session, password);
    }
}

impl State {
    /// An unlock (or the Hello step) failed: say why, and count it.
    pub fn unlock_failed(&mut self, f: &Fail) {
        let asked = std::mem::take(&mut self.lock_ui.from_browser);
        self.lock_ui.code_pw = None;
        self.lock_ui.code.clear();
        if *f == Fail::NotEnabled {
            return self.not_enabled();
        }
        self.problem = Some(f.words());
        if self.screen == Screen::Locked {
            self.lock_ui.failed(f);
        }
        if asked {
            self.browser_unlock_failed(f);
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
        if self.is_local() {
            return self.local_unlock(How::PasswordTurnOnHello);
        }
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
            let again = pw.clone();
            let r = flow::unlock(&session, &dir, &bag, How::PasswordTurnOnHello(pw));
            ensure_copy_after(&session, &r, again.clone());
            needs_code(r, again, true)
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
        if self.is_local() {
            return self.local_unlock(How::Password);
        }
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
            let again = pw.clone();
            let r = flow::unlock(&session, &dir, &bag, How::Password(pw));
            ensure_copy_after(&session, &r, again.clone());
            needs_code(r, again, false)
        });
    }

    /// The code step: finish the sign-in the password started, then open through the server's copy.
    pub fn submit_lock_code(&mut self) {
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        let Some((pw, hello)) = self.lock_ui.code_pw.clone() else {
            return;
        };
        let code = self.lock_ui.code.text.trim().to_string();
        if self.busy {
            return;
        }
        if code.is_empty() {
            self.problem = Some("Enter the code.");
            return;
        }
        self.lock_ui.code.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(
            move || match flow::unlock_with_code(&session, &dir, &bag, &pw, &code, hello) {
                Err(f @ (Fail::WrongCode | Fail::RateLimited | Fail::NoNetwork)) => {
                    Done::Apply(Box::new(move |s: &mut State| s.problem = Some(f.words())))
                }
                r => Done::Opened(r),
            },
        );
    }

    /// Leave the code step: the half sign-in ends and the password field shows again.
    pub fn cancel_lock_code(&mut self) {
        self.lock_ui.code_pw = None;
        self.lock_ui.code.clear();
        self.problem = None;
        let session = self.session.clone();
        let _ = rune::task::spawn("pass-code-cancel", move || flow::sign_out_session(&session));
    }

    /// Unlock with the platform unlock: the prompt runs on the worker, the key is bound to the credential.
    pub fn unlock_hello(&mut self) {
        if self.is_local() {
            if self.busy || !self.local_hello_on() {
                return;
            }
            self.problem = None;
            let (session, dir) = (self.session.clone(), self.dir.clone());
            self.spawn(move || local_opened(&dir, flow::unlock_local(&session, &dir, How::Hello)));
            return;
        }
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

    /// The offline vault has a platform unlock sealed in `root.json`, and this device can use it.
    pub fn local_hello_on(&self) -> bool {
        self.hello_ok
            && self
                .local
                .file
                .as_ref()
                .is_some_and(|f| f.has_secret(flow::local::LOCAL_PLATFORM))
    }

    /// Offline vault: the typed password opens `root.json` on a worker and is wiped at once.
    fn local_unlock(&mut self, how: impl FnOnce(Zeroizing<String>) -> How + Send + 'static) {
        if self.busy {
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || local_opened(&dir, flow::unlock_local(&session, &dir, how(pw))));
    }

    pub fn toggle_forgot(&mut self) {
        self.lock_ui.forgot = !self.lock_ui.forgot;
        self.lock_ui.phrase.clear();
        self.lock_ui.new_password.clear();
        self.password.clear();
        self.problem = None;
    }

    /// Forgot the password: the recovery phrase and a new password open and re-seal the offline vault.
    pub fn submit_recover(&mut self) {
        if self.busy || !self.is_local() {
            return;
        }
        if !beebeeb_pass::local::LocalRoot::password_check(&self.lock_ui.new_password.text)
            .meets_minimum
        {
            self.problem = Some("Choose a longer password.");
            return;
        }
        let phrase = Zeroizing::new(self.lock_ui.phrase.text.clone());
        let pw = Zeroizing::new(self.lock_ui.new_password.text.clone());
        self.lock_ui.phrase.clear();
        self.lock_ui.new_password.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || local_opened(&dir, flow::local::recover(&session, &dir, &phrase, pw)));
    }

    /// Lock now: the plaintext goes from the window and, on a worker, from the session; the keybag stays.
    pub fn lock(&mut self) {
        let was_open = self.open.is_some();
        self.live_stop();
        self.backup_if_due();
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
        self.lock_ui.forgot = false;
        self.lock_ui.phrase.clear();
        self.lock_ui.new_password.clear();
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
        // Auto-lock during a scan: the camera goes off with the lock.
        self.link
            .scan_cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.link.code.clear();
        self.link.password.clear();
        self.link.problem = None;
        // The offline-mode secrets: the words and the create in progress, the password waiting for the platform step.
        self.local.reset(LocalStep::Password);
        if self.downgrade.copied.is_some() {
            flow::downgrade::discard(&self.dir);
        }
        let keep_copy = self.downgrade.keep_copy;
        self.downgrade = downgrade::DowngradeUi::default();
        self.downgrade.keep_copy = keep_copy;
        self.upgrade.account_phrase.clear();
        self.backup.password.clear();
        self.backup.phrase.clear();
        self.phrase.clear();
        self.remove_back();
        self.lock_ui.show_import_password = false;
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
        // A running worker job (import, export, upgrade, backup) counts as activity; the idle clock restarts
        // when it ends (the clock runs every second meanwhile, see `next_due`).
        if self.busy {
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
        let code = (self.totp_shown() || (self.busy && lock.is_some())).then_some(1.0);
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
    fn a_running_job_holds_off_the_auto_lock() {
        use crate::net::{Net, fake::Server};
        let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", uuid::Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(Server::default()),
            "http://t/api".into(),
            false,
        );
        s.open = Some(crate::store::OpenVault::new(
            "T".into(),
            uuid::Uuid::new_v4(),
            vec![],
            true,
        ));
        s.auto_lock = 0;
        let limit = loop {
            if let Some(l) = s.auto_lock_secs() {
                break l;
            }
            s.cycle_auto_lock();
        };
        s.busy = true;
        let mut t = 0.0;
        while t < limit * 3.0 {
            t += 1.0;
            s.tick(t, t as u64);
        }
        assert!(
            s.open.is_some(),
            "a job past the auto-lock time keeps the vault open"
        );
        s.busy = false;
        s.tick(t + 1.0, 0);
        assert!(s.open.is_some());
        s.tick(t + 1.0 + limit + 1.0, 0);
        assert!(
            s.open.is_none(),
            "locks after the job ends plus the auto-lock time"
        );
    }

    #[test]
    fn the_camera_stops_on_back_claim_and_lock() {
        use crate::net::{Net, fake::Server};
        use std::sync::atomic::Ordering::Relaxed;
        let dir = std::env::temp_dir().join(format!("bbpass-cam-{}", uuid::Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(Server::default()),
            "http://t/api".into(),
            false,
        );
        let arm = |s: &mut State| s.link.scan_cancel.store(false, Relaxed);
        arm(&mut s);
        s.close_link();
        assert!(
            s.link.scan_cancel.load(Relaxed),
            "Back/Done stops the camera"
        );
        arm(&mut s);
        s.link_claim();
        assert!(s.link.scan_cancel.load(Relaxed), "a claim stops the camera");
        arm(&mut s);
        s.wipe_sensitive();
        assert!(
            s.link.scan_cancel.load(Relaxed),
            "auto-lock stops the camera"
        );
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

    /// A password changed elsewhere on a two-step account is the code step, not a failure; the password waits in
    /// memory for it and goes with any other failure or when the step is left.
    #[test]
    fn a_needed_code_keeps_the_password_for_the_code_step_and_any_failure_drops_it() {
        let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(crate::net::fake::Server::default()),
            "http://test/api".into(),
            false,
        );
        let Done::Apply(f) = needs_code(Err(Fail::NeedsCode), Zeroizing::new("pw".into()), false)
        else {
            panic!("the code step is an apply");
        };
        f(&mut s);
        assert_eq!(
            s.lock_ui.code_pw.as_ref().map(|(p, _)| p.as_str()),
            Some("pw")
        );
        assert!(s.problem.is_none());
        s.unlock_failed(&Fail::Expired);
        assert!(s.lock_ui.code_pw.is_none());
        assert!(matches!(
            needs_code(Err(Fail::WrongPassword), Zeroizing::new("pw".into()), false),
            Done::Opened(Err(Fail::WrongPassword))
        ));
    }

    mod local {
        use super::*;
        use crate::net::fake::Server;

        const PW: &str = "correct horse battery staple 42!";

        fn settle(s: &mut State) {
            for _ in 0..1200 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                s.drain();
                if !s.busy {
                    return;
                }
            }
            panic!("the worker never finished");
        }

        /// A created offline vault with one item, locked.
        fn locked(server: &Server) -> State {
            let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", Uuid::new_v4()));
            let mut s = State::with(
                dir,
                Net::new(server.clone()),
                "http://test/api".into(),
                false,
            );
            s.test_make_local(PW);
            assert_eq!(s.screen, Screen::Local, "{:?}", s.problem);
            s.new_item();
            s.draft.title.text = "Kept".into();
            s.save_item();
            settle(&mut s);
            s.lock();
            for _ in 0..100 {
                s.drain();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert_eq!(s.screen, Screen::Locked);
            s
        }

        #[test]
        fn right_password_unlocks_keeps_items_and_never_calls_the_server() {
            let server = Server::default();
            let mut s = locked(&server);
            s.password.replace_text(PW.to_string());
            s.submit_unlock();
            settle(&mut s);
            assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
            assert_eq!(s.visible().len(), 1);
            assert_eq!(server.calls(), 0);
        }

        #[test]
        fn wrong_password_shows_the_notice_and_stays_locked() {
            let server = Server::default();
            let mut s = locked(&server);
            s.password.replace_text("nope nope nope nope".to_string());
            s.submit_unlock();
            settle(&mut s);
            assert_eq!(s.screen, Screen::Locked);
            assert_eq!(s.problem, Some(Fail::WrongPassword.words()));
            assert_eq!(server.calls(), 0);
        }

        #[test]
        fn no_platform_button_without_hello_and_a_pin_is_refused() {
            let server = Server::default();
            let mut s = locked(&server);
            s.hello_ok = false;
            assert!(!s.local_hello_on());
            s.unlock_hello();
            assert!(!s.busy);
            let r = flow::unlock_local(
                &s.session,
                &s.dir,
                How::Pin(Zeroizing::new("123456".into())),
            );
            assert!(r.is_err());
        }
    }
}
