//! The lock area of the window state.

#[allow(unused_imports)]
use super::*;
use crate::hello::HelloError;
use std::path::Path;

/// Wrong or cancelled Hello checks before it pauses and the lock screen asks for the password (or PIN).
pub const HELLO_TRIES: u8 = 5;

/// A save that did not come through because Pass locked meanwhile. The lock screen adds what to do.
pub const CUT_SAVE: &str = "Your last change may not be saved.";

/// The platform-unlock step shown from the lock screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// "Turn on" the platform unlock: asks for the password once.
    Offer,
    /// Hello isn't set up on this device, or Pass isn't allowed to use it.
    Unavailable,
}

/// An unlock press that arrived while an older job was still ending, kept for right after it.
#[derive(Clone, Copy, PartialEq)]
pub enum Press {
    Password,
    Pin,
    Hello,
}

/// What only the lock screen knows.
pub struct LockUi {
    /// An unlock job of Pass itself is running ("Unlocking…" shows; a press meanwhile is kept).
    pub opening: bool,
    /// A press made while an older job was ending, done once it has.
    pub then: Option<Press>,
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
    /// Offline vault: "Forgot your password?" is showing (master key and a new password).
    pub forgot: bool,
    pub phrase: TextEdit,
    pub new_password: TextEdit,
    /// The import and export pages show the file password in clear (reset on open, on close and on lock).
    pub show_file_password: bool,
    /// The password was changed elsewhere on a two-factor account: the typed password waits here (memory only)
    /// while the code field shows; the flag says the Hello opt-in was what asked.
    pub code_pw: Option<(Zeroizing<String>, bool)>,
    pub code: TextEdit,
    /// The code step is there because the session ended on the server: Back opens the last synced copy.
    pub code_again: bool,
    /// What a job could not finish because Pass locked meanwhile: said here, and once more after the unlock.
    pub missed: Option<String>,
}

impl Default for LockUi {
    fn default() -> Self {
        Self {
            opening: false,
            then: None,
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
            show_file_password: false,
            code_pw: None,
            code: TextEdit::default(),
            code_again: false,
            missed: None,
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

    /// A kept press, done now that the job before it ended. Cleared before it runs: a failure does not press again.
    pub fn take_then(&mut self) -> Option<Press> {
        self.then.take()
    }
}

/// An offline vault opened (or not): `root.json` may have changed on disk (platform unlock added, password
/// replaced), so the window's copy is read again with the result. Its 12 words are shown first while nobody has noted
/// them as saved: a lock during the last step of "Go offline" would skip them otherwise. Words that can't be read
/// don't stop the vault: Settings has "Show my master key".
fn local_opened(session: &Shared, generation: u64, dir: &Path, r: Result<Opened, Fail>) -> Done {
    let file = r.is_ok().then(|| flow::local::load_file(dir)).flatten();
    let words = file
        .as_ref()
        .filter(|f| !f.phrase_saved)
        .and_then(|_| flow::local::phrase_words(session, dir).ok());
    Done::Apply(Box::new(move |s: &mut State| {
        if file.is_some() && s.is_local() {
            s.local.file = file;
        }
        s.unlocked(generation, r);
        if let Some(words) = words
            && !s.locked_since(generation)
        {
            s.local.reset(LocalStep::Phrase);
            s.local.words = words;
            s.screen = Screen::Local;
        }
    }))
}

/// An unlock job's answer, with the lock it started under (`State::live_gen`, raised on every lock and sign-out).
fn since(generation: u64, done: Done) -> Done {
    // The job's own quiet ending checks its generation itself (`caught_up`).
    if let Done::Quiet(f) = done {
        return Done::Quiet(f);
    }
    Done::Apply(Box::new(move |s: &mut State| match done {
        Done::Opened(r) => s.unlocked(generation, r),
        Done::Apply(f) if s.live_gen == generation => f(s),
        // The code step for an unlock that is over: the half sign-in ends, and the password with it.
        Done::Apply(_) => s.cancel_lock_code(),
        _ => {}
    }))
}

/// The quiet end of an unlock whose copy showed first: `caught_up` with the result. The code step (a changed-
/// elsewhere sign-in with the password at hand) needs the typed password, which lives no longer than this job.
fn finished(
    generation: u64,
    r: Result<Opened, Fail>,
    code: Option<(Zeroizing<String>, bool)>,
) -> Done {
    Done::Quiet(Box::new(move |s: &mut State| {
        if generation != s.live_gen {
            return s.answer_too_late(&r);
        }
        if let (Some((pw, hello)), Err(f @ (Fail::NeedsCode | Fail::CodeAgain))) = (code, &r) {
            s.live_running = false;
            s.lock();
            s.lock_ui.code_again = matches!(f, Fail::CodeAgain);
            s.lock_ui.code_pw = Some((pw, hello));
            s.lock_ui.code.clear();
            s.problem = None;
            return;
        }
        s.caught_up(generation, r);
    }))
}

/// The picker's words for each `AUTO_LOCK` preset.
#[cfg(test)]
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

/// A changed-elsewhere unlock on a two-factor account is not a failure: the screen asks for the code and keeps the
/// typed password (in memory) for it. Without a usable password copy it asks for the 12 words once, keeping the
/// typed password and the old keybag.
fn needs_code(r: Result<Opened, Fail>, pw: Zeroizing<String>, hello: bool) -> Done {
    match r {
        Err(f @ (Fail::NeedsCode | Fail::CodeAgain)) => {
            Done::Apply(Box::new(move |s: &mut State| {
                s.lock_ui.code_again = matches!(f, Fail::CodeAgain);
                s.lock_ui.code_pw = Some((pw, hello));
                s.lock_ui.code.clear();
                s.problem = None;
            }))
        }
        Err(Fail::NeedsWords) => Done::Apply(Box::new(move |s: &mut State| {
            s.start_words(pw);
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
    /// The `show` of an unlock: swaps in the vault the person had chosen (from the copy, `behind`) and hands it to
    /// `unlocked` under this lock's generation. The flag says `show` ran.
    fn copy_show(
        &self,
        generation: u64,
    ) -> (
        Box<dyn FnMut(Opened) + Send>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) {
        let chosen = self.list.vault;
        let (session, inbox, waker) =
            (self.session.clone(), self.inbox.clone(), self.waker.clone());
        let showed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = showed.clone();
        let show = move |o: Opened| {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            let mut vault = chosen
                .and_then(|id| {
                    let sess = session
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    sess.view_vault(&id).ok()
                })
                .unwrap_or(o.vault);
            vault.behind = true;
            vault.online = true;
            let done = since(
                generation,
                Done::Opened(Ok(Opened {
                    vault,
                    keybag: None,
                    note: None,
                })),
            );
            inbox
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(done);
            if let Some(w) = &waker {
                w();
            }
        };
        (Box::new(show), showed)
    }

    /// An unlock's last answer after a lock or a sign-out. The job may have written a keybag: after a sign-out it goes
    /// again, after a lock it is the one to go on with.
    fn answer_too_late(&mut self, r: &Result<Opened, Fail>) {
        if self.keybag.is_none() {
            // This job did not get to write a keybag: one on disk is of a sign-in that came after it.
            if matches!(r, Err(Fail::Expired)) {
                return self.left_behind();
            }
            // It held the session until now, so no new sign-in wrote anything yet.
            if !self.is_local() {
                Keybag::erase(&self.dir);
                crate::pins::erase_in(&self.dir);
                Snapshot::erase(&self.dir);
            }
            return;
        }
        if let Some(now) = Keybag::load(&self.dir)
            && self
                .keybag
                .as_ref()
                .is_some_and(|b| b.email.eq_ignore_ascii_case(&now.email))
        {
            self.keybag = Some(now);
        }
    }

    /// The server's answer after the copy showed first.
    fn caught_up(&mut self, generation: u64, r: Result<Opened, Fail>) {
        // Locked or signed out meanwhile: never lock or unlock here.
        if generation != self.live_gen {
            return self.answer_too_late(&r);
        }
        self.live_running = false;
        let o = match r {
            Ok(o) => o,
            Err(f) => {
                self.lock();
                if matches!(f, Fail::NeedsCode | Fail::CodeAgain) {
                    self.lock_ui.code_again = matches!(f, Fail::CodeAgain);
                    self.lock_ui.code.clear();
                    self.problem = None;
                    return;
                }
                return self.unlock_failed(&f);
            }
        };
        if o.keybag.is_some() {
            self.keybag = o.keybag;
        }
        // What `opened` said already stays, also when the answer has nothing to add.
        let missed = self.lock_ui.missed.take().or_else(|| self.note.take());
        let note = o.note;
        let online = o.vault.online;
        let vault = o.vault;
        match self.open.as_ref().map(|v| v.vault_id) {
            Some(open_id) => self.live_landed(open_id, list::LivePulled::Items(vault)),
            None => self.open = Some(vault),
        }
        if let Some(words) = missed.or_else(|| note.map(str::to_string)) {
            self.note = Some(words);
        }
        self.offline_why = note;
        if let Some(open) = self.open.as_mut() {
            open.online = online && note.is_none();
        }
        self.browsers_open();
        self.leave_account();
        self.live_start();
        self.trash_next = list::TRASH_JUST_OPENED;
        self.plan_opened();
    }

    /// Run an unlock job. Its answer only opens the vault when nobody locked or signed out while it ran.
    fn spawn_unlock(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let generation = self.live_gen;
        let ending = self.lock_ending.take();
        self.lock_ui.opening = true;
        self.spawn(move || {
            if let Some(b) = ending {
                let _ = b.recv();
            }
            since(generation, work())
        });
    }

    /// A job that opens the vault came back. After a lock the vault stays closed: the keys the job put in the
    /// session go again, and only what it wrote to disk is remembered.
    pub(super) fn unlocked(&mut self, generation: u64, r: Result<Opened, Fail>) {
        if generation == self.live_gen {
            return match r {
                Ok(o) => self.opened(o),
                Err(f) => self.unlock_failed(&f),
            };
        }
        let session = self.session.clone();
        // An account that is gone and no lock screen: the person signed out, and the browsers heard that.
        if self.keybag.is_none() && !self.is_local() && self.screen != Screen::Locked {
            self.lock_ui.from_browser = false;
            // The job may have written these after the sign-out had erased them, also when it failed after that.
            Keybag::erase(&self.dir);
            Snapshot::erase(&self.dir);
            let _ = rune::task::spawn("pass-sign-out", move || flow::sign_out_session(&session));
            return;
        }
        let o = match r {
            Ok(o) => o,
            Err(f) => return self.unlock_failed(&f),
        };
        if std::mem::take(&mut self.lock_ui.from_browser) {
            self.browser_unlock_failed(&Fail::Hello(HelloError::Cancelled));
        }
        if o.keybag.is_some() {
            self.keybag = o.keybag;
        }
        if rune::task::spawn("pass-lock", move || flow::lock_session(&session)).is_err() {
            flow::try_lock_session(&self.session);
        }
    }

    /// An unlock (or the Hello step) failed: say why, and count it.
    pub fn unlock_failed(&mut self, f: &Fail) {
        let asked = std::mem::take(&mut self.lock_ui.from_browser);
        self.lock_ui.opening = false;
        self.lock_ui.code_pw = None;
        self.lock_ui.code.clear();
        self.lock_ui.code_again = false;
        if asked {
            self.browser_unlock_failed(f);
        }
        if *f == Fail::NotEnabled {
            return self.not_enabled();
        }
        // Expired on the lock screen: its own notice ("You were signed out") says it.
        if !(self.screen == Screen::Locked && *f == Fail::Expired) {
            self.problem = Some(f.words());
        }
        if self.screen == Screen::Locked {
            self.lock_ui.failed(f);
        }
    }

    /// Unlock with the PIN typed in the PIN field; wiped at once.
    pub fn submit_pin(&mut self) {
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        if self.busy {
            if !self.lock_ui.opening {
                self.lock_ui.then = Some(Press::Pin);
            }
            return;
        }
        if !pin_ok(&self.lock_ui.pin.text) {
            return;
        }
        let pin = Zeroizing::new(self.lock_ui.pin.text.clone());
        self.lock_ui.pin.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let generation = self.live_gen;
        let (mut show, showed) = self.copy_show(generation);
        self.spawn_unlock(move || {
            let r = flow::unlock(&session, &dir, &bag, How::Pin(pin), &mut *show);
            if showed.load(std::sync::atomic::Ordering::SeqCst) {
                return finished(generation, r, None);
            }
            Done::Opened(r)
        });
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
        let generation = self.live_gen;
        let (mut show, showed) = self.copy_show(generation);
        self.spawn_unlock(move || {
            let again = pw.clone();
            let r = flow::unlock(
                &session,
                &dir,
                &bag,
                How::PasswordTurnOnHello(pw),
                &mut *show,
            );
            ensure_copy_after(&session, &r, again.clone());
            if showed.load(std::sync::atomic::Ordering::SeqCst) {
                return finished(generation, r, Some((again, true)));
            }
            needs_code(r, again, true)
        });
    }

    pub fn set_auto_lock(&mut self, i: usize) {
        if i < AUTO_LOCK.len() {
            self.auto_lock = i;
            self.acct.prefs.auto_lock = i;
            self.acct.prefs.save(&self.dir);
            self.touch();
        }
    }

    /// The answer of a job that Pass locked under. Not after a sign-out: that is over for whoever comes next.
    pub(super) fn cut_off(&mut self, words: &str) {
        if self.screen == Screen::Locked {
            self.lock_ui.missed = Some(words.to_string());
        }
    }

    /// Unlock: the typed password opens the keybag and is wiped at once.
    pub fn submit_unlock(&mut self) {
        if self.is_local() {
            if self.busy {
                if !self.lock_ui.opening {
                    self.lock_ui.then = Some(Press::Password);
                }
                return;
            }
            return self.local_unlock(How::Password);
        }
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        if self.busy {
            if !self.lock_ui.opening {
                self.lock_ui.then = Some(Press::Password);
            }
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let generation = self.live_gen;
        let (mut show, showed) = self.copy_show(generation);
        self.spawn_unlock(move || {
            let again = pw.clone();
            let r = flow::unlock(&session, &dir, &bag, How::Password(pw), &mut *show);
            ensure_copy_after(&session, &r, again.clone());
            if showed.load(std::sync::atomic::Ordering::SeqCst) {
                return finished(generation, r, Some((again, false)));
            }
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
        self.lock_ui.opening = true;
        let ending = self.lock_ending.take();
        self.spawn(move || {
            if let Some(b) = ending {
                let _ = b.recv();
            }
            let r = flow::unlock_with_code(&session, &dir, &bag, &pw, &code, hello);
            ensure_copy_after(&session, &r, pw.clone());
            match r {
                Err(
                    f @ (Fail::WrongCode
                    | Fail::CodeTooLate
                    | Fail::RateLimited
                    | Fail::NoNetwork),
                ) => {
                    Done::Apply(Box::new(move |s: &mut State| {
                        // On the page of an ended session Back opens the copy and asks for no password.
                        s.problem = Some(if f == Fail::CodeTooLate && s.lock_ui.code_again {
                            "That took too long. Go back, then lock Pass and unlock it with your password."
                        } else {
                            f.words()
                        });
                    }))
                }
                Err(f @ (Fail::NeedsWords | Fail::NeedsCode | Fail::CodeAgain)) => {
                    needs_code(Err(f), pw.clone(), hello)
                }
                r => Done::Opened(r),
            }
        });
    }

    /// Leave the code step: the half sign-in ends and the password field shows again.
    pub fn cancel_lock_code(&mut self) {
        self.lock_ui.code_pw = None;
        self.lock_ui.code_again = false;
        self.lock_ui.code.clear();
        self.problem = None;
        let session = self.session.clone();
        let _ = rune::task::spawn("pass-code-cancel", move || flow::sign_out_session(&session));
    }

    /// Back on the code step. On the step of an ended session the password opens the last synced copy; on the
    /// changed-elsewhere step the half sign-in ends, as before.
    pub fn leave_lock_code(&mut self) {
        if self.busy {
            // The late answer ends the half sign-in itself (see `since` and `unlocked`).
            self.live_stop();
            self.lock_ui.code_pw = None;
            self.lock_ui.code_again = false;
            self.lock_ui.code.clear();
            self.problem = None;
            return;
        }
        let Some((pw, _hello)) = self.lock_ui.code_pw.take() else {
            return self.cancel_lock_code();
        };
        self.lock_ui.code.clear();
        self.problem = None;
        let Some(bag) = self
            .keybag
            .clone()
            .filter(|_| self.lock_ui.code_again && !self.busy)
        else {
            return self.cancel_lock_code();
        };
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn_unlock(move || {
            Done::Opened(flow::open_copy(&session, &dir, &bag, &pw))
        });
    }

    /// Unlock with the platform unlock: the prompt runs on the worker, the key is bound to the credential.
    pub fn unlock_hello(&mut self) {
        if self.is_local() {
            if self.busy {
                if !self.lock_ui.opening {
                    self.lock_ui.then = Some(Press::Hello);
                }
                return;
            }
            if !self.local_hello_on() {
                return;
            }
            self.problem = None;
            let (session, dir, generation) =
                (self.session.clone(), self.dir.clone(), self.live_gen);
            self.lock_ui.opening = true;
            let ending = self.lock_ending.take();
            self.spawn(move || {
                if let Some(b) = ending {
                    let _ = b.recv();
                }
                let r = flow::unlock_local(&session, &dir, How::Hello);
                local_opened(&session, generation, &dir, r)
            });
            return;
        }
        let Some(bag) = self.keybag.clone() else {
            return;
        };
        if self.busy {
            if !self.lock_ui.opening {
                self.lock_ui.then = Some(Press::Hello);
            }
            return;
        }
        self.problem = None;
        #[cfg(debug_assertions)]
        if self.demo_hello {
            let dir = self.dir.clone();
            self.spawn_unlock(move || Done::Opened(crate::demo::unlock_hello(&dir, &bag)));
            return;
        }
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let generation = self.live_gen;
        let (mut show, showed) = self.copy_show(generation);
        self.spawn_unlock(move || {
            let r = flow::unlock(&session, &dir, &bag, How::Hello, &mut *show);
            if showed.load(std::sync::atomic::Ordering::SeqCst) {
                return finished(generation, r, None);
            }
            Done::Opened(r)
        });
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
            if !self.lock_ui.opening {
                self.lock_ui.then = Some(Press::Password);
            }
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        let (session, dir, generation) = (self.session.clone(), self.dir.clone(), self.live_gen);
        self.lock_ui.opening = true;
        let ending = self.lock_ending.take();
        self.spawn(move || {
            if let Some(b) = ending {
                let _ = b.recv();
            }
            let r = flow::unlock_local(&session, &dir, how(pw));
            local_opened(&session, generation, &dir, r)
        });
    }

    pub fn toggle_forgot(&mut self) {
        self.lock_ui.forgot = !self.lock_ui.forgot;
        self.lock_ui.phrase.clear();
        self.lock_ui.new_password.clear();
        self.password.clear();
        self.problem = None;
    }

    /// Forgot the password: the master key and a new password open and re-seal the offline vault.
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
        let (session, dir, generation) = (self.session.clone(), self.dir.clone(), self.live_gen);
        self.lock_ui.opening = true;
        let ending = self.lock_ending.take();
        self.spawn(move || {
            if let Some(b) = ending {
                let _ = b.recv();
            }
            let r = flow::local::recover(&session, &dir, &phrase, pw);
            local_opened(&session, generation, &dir, r)
        });
    }

    /// Lock now: the plaintext goes from the window and, on a worker, from the session; the keybag stays.
    pub fn lock(&mut self) {
        let was_open = self.open.is_some();
        self.live_stop();
        // A question of "Continue as" goes away, and its walk stops.
        self.continue_stop();
        self.backup_if_due();
        self.acct.reset();
        // The delete steps type their code here too.
        self.code.clear();
        Self::set_code_backup(false);
        // A copy into or out of the account holds the session: it stops at its next request, so the keys can go.
        self.waiting.stop();
        // The window only shows "locked" once the session has really let go of its keys. A worker does it
        // (the session may be busy with the network); when none can start, try it here; when neither works the
        // vault stays open with the reason.
        let session = self.session.clone();
        // A sign-in that is under way on a computer without an account: nothing here keeps its session, so it ends on
        // the server too. The keys go first there as well.
        let end: fn(&Shared) = if self.is_local() {
            flow::lock_session
        } else if self.keybag.is_none() {
            flow::sign_out_session
        } else if self.screen == Screen::Recovery {
            flow::lock_words_step
        } else {
            flow::lock_session
        };
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let before = self.lock_ending.replace(rx);
        let started = rune::task::spawn("pass-lock", move || {
            if let Some(b) = before {
                let _ = b.recv();
            }
            end(&session);
            drop(tx);
        })
        .is_ok();
        if !started {
            // The closure and its `tx` are gone: `recv` of this lock's channel returns at once.
            if !flow::try_lock_session(&self.session) {
                self.problem = Some(
                    "Beebeeb couldn't lock the vault. It is still open; close the app to be safe.",
                );
                return;
            }
        }
        self.open = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.draft = Draft::blank();
        self.confirm_delete = None;
        self.gen_out.clear();
        self.import_preview = None;
        self.import_note = None;
        self.data.wipe();
        self.quick = false;
        self.quick_query.clear();
        self.search.clear();
        self.revealed.clear();
        self.password.clear();
        self.signin_password = None;
        self.problem = None;
        self.note = None;
        self.clear_clip = true;
        self.lock_ui.opening = false;
        self.lock_ui.then = None;
        self.lock_ui.pin.clear();
        self.lock_ui.pin_mode = false;
        if self.lock_ui.code_pw.is_some() && !self.busy {
            self.cancel_lock_code();
        }
        // While the code is checked its answer ends the half sign-in (see `since`).
        self.lock_ui.code_pw = None;
        self.lock_ui.code_again = false;
        self.lock_ui.code.clear();
        self.lock_ui.forgot = false;
        self.lock_ui.phrase.clear();
        self.lock_ui.new_password.clear();
        self.lock_ui.has_pin = flow::PinFile::load(&self.dir).is_some();
        let going_offline =
            self.downgrade.step == downgrade::DownStep::Running || self.downgrade.copied.is_some();
        self.wipe_sensitive();
        self.screen = Screen::Locked;
        if going_offline {
            self.cut_off(downgrade::CUT_OFFLINE);
        }
        if was_open {
            self.browsers_state(beebeeb_pass::pair::AppState::Locked);
        }
    }

    /// Everything decrypted or secret that the other screens hold, gone on lock. An open link is cancelled:
    /// its worker sees `cancel`, drops the handshake (`link_cancel`) and with it any key that arrived.
    pub(super) fn wipe_sensitive(&mut self) {
        self.hist.clear();
        self.key_ui.reset();
        self.send.created = None;
        self.send.target = None;
        self.send.created_words.clear();
        self.send.password.clear();
        self.quick_gen.clear();
        self.health.report = None;
        self.share = share::ShareState::new();
        self.emergency = emergency::EmergencyState::new();
        self.travel.password.clear();
        self.plan.menu = false;
        self.plan.asking_copy = false;
        self.plan.password.clear();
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
        self.drop_copies();
        self.backup.password.clear();
        self.backup.phrase.clear();
        self.phrase.clear();
        self.remove_back();
        self.lock_ui.show_file_password = false;
    }

    // -- auto-lock and the frame clock --------------------------------------------------------------------

    pub fn auto_lock_secs(&self) -> Option<f64> {
        AUTO_LOCK[self.auto_lock % AUTO_LOCK.len()]
    }

    pub fn cycle_auto_lock(&mut self) {
        self.set_auto_lock((self.auto_lock + 1) % AUTO_LOCK.len());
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
        // `now` stands still while the computer sleeps. Looked at before anything counts as activity, so the first key
        // after the sleep does not keep the vault open.
        let away = unix.saturating_sub(self.last_seen) as f64;
        let rolled = unix != self.unix;
        self.unix = unix;
        if self.open.is_some() && self.auto_lock_secs().is_some_and(|limit| away > limit) {
            self.lock();
            return true;
        }
        let print = self.fingerprint();
        if print != self.print {
            self.print = print;
            self.touch();
        }
        // A running worker job (import, export, upgrade, backup) or file transfer counts as activity; the idle clock
        // restarts when it ends (the clock runs every second meanwhile, see `next_due`).
        if self.busy || self.files.busy() {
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
        self.trash_sweep();
        self.travel_look();
        rolled && self.totp_shown()
    }

    /// Seconds until the clock must run again, or `None` when nothing is due.
    pub fn next_due(&self) -> Option<f64> {
        self.open.as_ref()?;
        let lock = self
            .auto_lock_secs()
            // Never far away: the wait itself stands still while the computer sleeps.
            .map(|l| (l - (self.now - self.last_activity)).clamp(0.1, 30.0));
        // Every second for a code on screen, and while a job or a file transfer holds off the lock.
        let working = self.busy || self.files.busy();
        let code = (self.totp_shown() || (working && lock.is_some())).then_some(1.0);
        // The trash is looked at every few hours, also in a window nobody touches.
        let trash = self
            .open
            .as_ref()
            .filter(|o| o.online)
            .map(|_| (self.trash_next - self.now).max(1.0));
        let travel = self.travel_due().map(|secs| secs.max(1.0));
        [lock, code, trash, travel]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    }

    pub(super) fn totp_shown(&self) -> bool {
        self.pane == Pane::Detail
            && self
                .shown_item()
                .is_some_and(|i| i.first_code().is_some())
    }

    pub fn shown_item(&self) -> Option<&Item> {
        self.open
            .as_ref()?
            .items
            .get(self.selected?)
            .map(|(_, i)| i)
    }

    /// The code now, the seconds it has left and its period, for a one-time code secret. `None`: it can't be read.
    pub fn code_now(&self, secret: &str) -> Option<(String, u64, u64)> {
        let t = Totp::parse(secret).ok()?;
        Some((t.code_at(self.unix), t.remaining(self.unix), t.period))
    }

    /// The current one-time code and the seconds it has left, for the shown item.
    #[cfg(test)]
    pub fn totp_now(&self) -> Option<(String, u64)> {
        let secret = self.shown_item()?.first_code()?;
        let (code, left, _) = self.code_now(secret)?;
        Some((code, left))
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

    /// A password changed elsewhere on a two-factor account is the code step, not a failure; the password waits in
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

    /// A local vault locked and ready, the lock's own thread given a moment to let go.
    fn locked_local() -> State {
        use crate::net::{Net, fake::Server};
        let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(Server::default()),
            "http://test/api".into(),
            false,
        );
        s.test_make_local("correct horse battery staple 42!");
        s.lock();
        for _ in 0..100 {
            s.drain();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(s.screen, Screen::Locked);
        s
    }

    fn wait_done(s: &mut State) {
        for _ in 0..1200 {
            s.drain();
            if !s.busy && !s.live_running && s.open.is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the vault never opened: {:?}", s.problem);
    }

    #[test]
    fn a_press_while_an_older_job_ends_unlocks_after_it() {
        let mut s = locked_local();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        s.spawn(move || {
            let _ = rx.recv();
            Done::Apply(Box::new(|_| {}))
        });
        s.lock();
        assert_eq!(s.screen, Screen::Locked);
        s.password.replace_text("correct horse battery staple 42!");
        s.submit_unlock();
        assert!(s.busy && s.lock_ui.then == Some(Press::Password));
        assert_eq!(
            s.password.text, "correct horse battery staple 42!",
            "what was typed stays in its field"
        );
        tx.send(()).unwrap();
        wait_done(&mut s);
        assert_eq!(s.screen, Screen::Vault);
        assert!(s.password.text.is_empty());
    }

    #[test]
    fn the_older_job_does_not_read_as_unlocking() {
        let mut s = locked_local();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        s.spawn(move || {
            let _ = rx.recv();
            Done::Apply(Box::new(|_| {}))
        });
        s.lock();
        assert!(s.busy && !s.lock_ui.opening);
        tx.send(()).unwrap();
        for _ in 0..200 {
            s.drain();
            if !s.busy {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!s.busy);
        assert!(s.open.is_none());
    }

    #[test]
    fn an_unlock_right_after_a_lock_stays_open() {
        let mut s = locked_local();
        s.password.replace_text("correct horse battery staple 42!");
        s.submit_unlock();
        wait_done(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(s.open.is_some());
    }

    /// An account with a copy on disk and its keybag, locked.
    fn locked_account(server: &crate::net::fake::Server) -> (State, PathBuf) {
        use beebeeb_core::recovery::generate_recovery_phrase;
        use beebeeb_pass::access::{PassAccess, PassState};
        use beebeeb_pass::auth::master_from_phrase;
        let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        let master = master_from_phrase(&phrase).unwrap();
        server.seed_proof(&master);
        crate::access::save(
            &dir,
            "guus@beebeeb.io",
            Some(&PassAccess {
                state: PassState::Full,
                sync_ends_at: None,
            }),
        );
        let mut s = State::with(
            dir.clone(),
            Net::new(server.clone()),
            "http://test/api".into(),
            false,
        );
        {
            let mut sess = s.session.lock().unwrap();
            let net = sess.auth().driver().clone();
            net.set_access(crate::access::load(&dir, "guus@beebeeb.io"));
            sess.adopt_session("tok-1");
            sess.unlock(&master).unwrap();
            let (_, snap) = sess.load_online().unwrap();
            snap.save(&dir).unwrap();
        }
        let bag = Keybag::create(
            "http://test/api",
            "guus@beebeeb.io",
            &master,
            "tok-1",
            "hunter2",
            None,
        )
        .unwrap();
        bag.save(&dir).unwrap();
        s.keybag = Some(bag);
        s.email.text = "guus@beebeeb.io".into();
        s.screen = Screen::Locked;
        s.problem = None;
        (s, dir)
    }

    fn wait_settled(s: &mut State) {
        for _ in 0..1200 {
            s.drain();
            if !s.busy && !s.live_running {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the unlock never settled: {:?}", s.problem);
    }

    #[test]
    fn an_ended_sign_in_locks_again_after_the_copy() {
        use crate::net::fake::Server;
        let (mut s, dir) = locked_account(&Server::default());
        let vault = {
            let sess = s.session.lock().unwrap();
            let mut v = sess.view(true).unwrap();
            v.behind = true;
            v
        };
        s.opened(Opened {
            vault,
            keybag: None,
            note: None,
        });
        assert_eq!(s.screen, Screen::Vault);
        let generation = s.live_gen;
        s.caught_up(generation, Err(Fail::Expired));
        assert!(s.open.is_none());
        assert_eq!(s.screen, Screen::Locked);
        assert!(s.problem.is_none(), "the ended notice says it, not a problem line");
        assert!(s.lock_ui.ended);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dead_line_leaves_the_copy_open_with_the_offline_line() {
        use crate::net::fake::Server;
        let server = Server::default();
        let (mut s, dir) = locked_account(&server);
        server.offline.store(true, std::sync::atomic::Ordering::SeqCst);
        s.password.replace_text("hunter2");
        s.submit_unlock();
        wait_settled(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        let open = s.open.as_ref().expect("the copy stays open");
        assert!(!open.online);
        assert!(
            s.note.as_deref().is_some_and(|n| n.contains("offline")),
            "{:?}",
            s.note
        );
        assert!(!s.live_running);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lock_before_the_answer_stays_locked() {
        use crate::net::fake::Server;
        let (mut s, dir) = locked_account(&Server::default());
        // The answer was read before the lock (the lock empties the session) and lands after it.
        let (vault, late) = {
            let sess = s.session.lock().unwrap();
            let mut v = sess.view(true).unwrap();
            v.behind = true;
            (v, sess.view(true).unwrap())
        };
        s.opened(Opened {
            vault,
            keybag: None,
            note: None,
        });
        assert_eq!(s.screen, Screen::Vault);
        let generation = s.live_gen;
        s.lock();
        s.caught_up(
            generation,
            Ok(Opened {
                vault: late,
                keybag: None,
                note: None,
            }),
        );
        assert!(s.open.is_none());
        assert_eq!(s.screen, Screen::Locked);
        let _ = std::fs::remove_dir_all(&dir);
    }

    mod local {
        use super::*;
        use crate::net::fake::Server;

        const PW: &str = "correct horse battery staple 42!";

        fn settle(s: &mut State) {
            for _ in 0..1200 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                s.drain();
                if !s.busy && !s.live_running {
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
        fn words_not_yet_noted_come_first_until_they_are() {
            use crate::local::FsBackend;
            use crate::net::block_on;
            let server = Server::default();
            let mut s = locked(&server);
            // As a lock during the last step of "Go offline" leaves it.
            let mut file = flow::local::load_file(&s.dir).unwrap();
            file.phrase_saved = false;
            block_on(file.save(&FsBackend::new(&s.dir))).unwrap();
            s.password.replace_text(PW.to_string());
            s.submit_unlock();
            settle(&mut s);
            assert_eq!(
                (s.screen, s.local.step),
                (Screen::Local, LocalStep::Phrase),
                "{:?}",
                s.problem
            );
            assert_eq!(s.local.words.len(), 12);
            assert!(s.open.is_some() && !s.local.saved_ack);
            // Ticked and noted: the next unlock goes to the list.
            s.local_toggle_saved();
            s.local_phrase_written();
            settle(&mut s);
            assert!(flow::local::load_file(&s.dir).unwrap().phrase_saved);
            s.lock();
            for _ in 0..100 {
                s.drain();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            s.password.replace_text(PW.to_string());
            s.submit_unlock();
            settle(&mut s);
            assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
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
