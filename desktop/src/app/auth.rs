//! The auth area of the window state.

#[allow(unused_imports)]
use super::*;

use std::cell::Cell;

// The second step's screen-local state. It lives on the UI thread (like `APP`): presses and `drain` both run
// there, and a worker only ever carries a copy of the attempt number.
thread_local! {
    /// Backup-code mode: the field is a plain text input instead of the six boxes.
    static CODE_BACKUP: Cell<bool> = const { Cell::new(false) };
    /// Goes up each time the person leaves the second step; an answer that carries an older number is dropped.
    static CODE_ATTEMPT: Cell<u64> = const { Cell::new(0) };
}

/// What `submit_code` sends for the field's text. The six boxes send digits only, at most six: the field is
/// tidied before an edit lands, not after, so its text can still hold a raw paste ("482 091") or a 7th digit.
/// A backup code goes as typed.
fn code_to_send(raw: &str, backup: bool) -> String {
    if backup {
        raw.trim().to_string()
    } else {
        State::code_digits(raw)
    }
}

impl State {
    pub(crate) const CODE_LEN: usize = 6;

    /// The digits in `raw`, at most `CODE_LEN`; everything else (spaces, dashes from a paste) is dropped.
    pub(crate) fn code_digits(raw: &str) -> String {
        raw.chars()
            .filter(char::is_ascii_digit)
            .take(Self::CODE_LEN)
            .collect()
    }

    pub(crate) fn code_backup() -> bool {
        CODE_BACKUP.with(Cell::get)
    }

    pub(crate) fn set_code_backup(on: bool) {
        CODE_BACKUP.with(|b| b.set(on));
    }

    fn code_attempt() -> u64 {
        CODE_ATTEMPT.with(Cell::get)
    }

    /// Sign-in: email and password go to the server (OPAQUE, through core); the password never leaves this call
    /// except to be sealed into the keybag once the master key step finishes.
    pub fn sign_in(&mut self) {
        if self.busy {
            return;
        }
        let email = self.email.text.trim().to_string();
        if email.is_empty() || self.password.text.is_empty() {
            self.problem = Some("Enter your email and password.");
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        // A new sign-in starts the second step on the six boxes, whatever the last one ended on (so a failed
        // sign-in, `Done::Auth(Err)`, never leaves backup mode behind).
        Self::set_code_backup(false);
        self.signin_password = Some(pw.clone());
        let session = self.session.clone();
        self.spawn(move || Done::Auth(flow::sign_in(&session, &email, &pw)));
    }

    /// Welcome > "Sign in with another device". The link needs the account password first (it seals the keybag), so
    /// this goes to the password step; once signed in, the master key step offers "Ask another device instead".
    pub fn go_link_sign_in(&mut self) {
        self.problem = Some(
            "Sign in with your password, then choose another device instead of your master key.",
        );
        self.screen = Screen::SignIn;
    }

    pub fn submit_code(&mut self) {
        if self.busy {
            return;
        }
        let backup = Self::code_backup();
        let code = code_to_send(&self.code.text, backup);
        if code.is_empty() {
            self.problem = Some("Enter the code.");
            return;
        }
        if !backup && code.len() < Self::CODE_LEN {
            self.problem = Some("Enter all 6 digits.");
            return;
        }
        self.code.clear();
        self.problem = None;
        let session = self.session.clone();
        let attempt = Self::code_attempt();
        self.spawn(move || {
            let result = flow::second_factor(&session, &code);
            Done::Apply(Box::new(move |s: &mut State| s.code_done(attempt, result)))
        });
    }

    /// The second step's answer. One for an attempt the person walked away from (the back link during
    /// "Checking…") changes nothing on screen; the session it may have opened is ended instead.
    fn code_done(&mut self, attempt: u64, result: Result<(), Fail>) {
        if attempt != Self::code_attempt() {
            return self.end_half_session();
        }
        match result {
            Ok(()) => {
                Self::set_code_backup(false);
                self.problem = None;
                // "Does this account have Pass?" still shows "Checking…" on this screen: same guard.
                let session = self.session.clone();
                self.spawn(move || {
                    let pass = flow::check_pass(&session);
                    Done::Apply(Box::new(move |s: &mut State| {
                        s.code_pass_done(attempt, pass)
                    }))
                });
            }
            Err(f) => self.problem = Some(f.words()),
        }
    }

    fn code_pass_done(&mut self, attempt: u64, pass: Result<bool, Fail>) {
        if attempt != Self::code_attempt() {
            return self.end_half_session();
        }
        match pass {
            Ok(true) => self.pass_on(),
            Ok(false) => self.not_enabled(),
            Err(f) => self.problem = Some(f.words()),
        }
    }

    /// The back link on the second step: the attempt is over, also when its answer is still on the way. The
    /// password kept for the master key step goes, and so does the session.
    pub fn leave_second_step(&mut self) {
        CODE_ATTEMPT.with(|a| a.set(a.get().wrapping_add(1)));
        Self::set_code_backup(false);
        self.signin_password = None;
        self.code.clear();
        // While a check runs it holds the session; its answer arrives as an abandoned attempt and ends the
        // session then. `busy` stays set until that answer, so a new sign-in can't start underneath it.
        if !self.busy {
            self.end_half_session();
        }
        self.go_sign_in();
    }

    /// Forget the sign-in that never got past the second step (and revoke it on the server if the code had
    /// just been accepted). A job like any other, so nothing else uses the session until it is gone.
    fn end_half_session(&mut self) {
        let session = self.session.clone();
        // Mid-upgrade the local vault is open: only the account sign-in ends.
        let upgrading = self.upgrade.active;
        self.spawn(move || {
            if upgrading {
                flow::upgrade::end_account(&session);
            } else {
                flow::sign_out_session(&session);
            }
            Done::Apply(Box::new(|_: &mut State| {}))
        });
    }

    /// Ask the server whether this account has Pass (closed beta). Runs on a worker.
    pub fn check_pass(&mut self) {
        if self.busy {
            return;
        }
        let session = self.session.clone();
        self.spawn(move || Done::Pass(flow::check_pass(&session)));
    }

    /// Pass is off for this account: lock whatever is open and show the not-enabled screen. The keybag and the
    /// local snapshot stay, so enabling Pass later needs no new sign-in.
    pub(crate) fn not_enabled(&mut self) {
        if self.upgrade.active && self.is_local() {
            return self.upgrade_not_enabled();
        }
        if self.open.is_some() {
            self.lock();
        }
        self.problem = None;
        self.screen = Screen::NotEnabled;
    }

    /// Pass is on: continue where the sign-in left off (the master key step, or the lock screen on a known PC).
    pub(crate) fn pass_on(&mut self) {
        if self.upgrade.active && self.is_local() {
            return self.upgrade_signed_in();
        }
        self.problem = None;
        // First sign-in with the password at hand: the server's password copy may open the vault, so the 12 words
        // are asked only without a usable one.
        if let Some(password) = self.signin_password.clone() {
            let (session, dir, api, email, hello) = (
                self.session.clone(),
                self.dir.clone(),
                self.api.clone(),
                self.email.text.clone(),
                self.hello_ok,
            );
            self.spawn(move || {
                match flow::open_with_copy(&session, &dir, &api, &email, &password, hello) {
                    Ok(Some(opened)) => {
                        Done::Apply(Box::new(move |s: &mut State| s.opened(opened)))
                    }
                    Ok(None) => Done::Apply(Box::new(|s: &mut State| s.screen = Screen::Recovery)),
                    Err(f) => Done::Apply(Box::new(move |s: &mut State| {
                        s.screen = Screen::Recovery;
                        s.problem = Some(f.words());
                    })),
                }
            });
            return;
        }
        self.screen = if self.keybag.is_none() {
            Screen::Recovery
        } else {
            Screen::Locked
        };
    }

    /// The 12 words of the master key are entered; the vault loads; the keybag is written.
    pub fn submit_recovery(&mut self) {
        if self.busy {
            return;
        }
        let Some(password) = self.signin_password.clone() else {
            self.problem = Some("Sign in again to continue.");
            self.screen = Screen::SignIn;
            return;
        };
        let phrase = Zeroizing::new(self.phrase.text.clone());
        if phrase.trim().is_empty() {
            self.problem = Some("Enter your master key.");
            return;
        }
        // The field empties while the attempt runs; a failed attempt puts the words back (see below).
        self.phrase.clear();
        self.problem = None;
        let (session, dir, api, email, hello) = (
            self.session.clone(),
            self.dir.clone(),
            self.api.clone(),
            self.email.text.clone(),
            self.hello_ok,
        );
        self.spawn(move || {
            // The attempt goes through PhraseStep: on failure it keeps the words with the error, on success it wipes them.
            let mut step = flow::PhraseStep::new();
            let result = step
                .submit(&phrase, |w| {
                    flow::recover(&session, &dir, &api, &email, &password, w, hello)
                })
                .map_err(|f| (*f == Fail::NotEnabled, f.words()));
            match result {
                Ok(opened) => Done::Apply(Box::new(move |s: &mut State| s.opened(opened))),
                Err((not_enabled, fail)) => {
                    let words = Zeroizing::new(step.words().to_owned());
                    Done::Apply(Box::new(move |s: &mut State| {
                        s.recovery_failed(fail, not_enabled, &words)
                    }))
                }
            }
            // `step` drops here and zeroises its copy of the words.
        });
    }

    /// A failed recovery attempt: the error shows next to the field and the words are back in it, so the person
    /// can fix one word or retry (disk, network) without retyping. Gone when the person leaves the screen.
    /// Pass being off for the account is not the master key's fault: that goes to the not-enabled screen.
    fn recovery_failed(&mut self, problem: &'static str, not_enabled: bool, words: &str) {
        if not_enabled {
            return self.not_enabled();
        }
        if self.screen == Screen::Recovery {
            self.phrase.text = words.to_owned();
        }
        self.problem = Some(problem);
    }

    /// Forget this account on this device: the keybag and the offline copy go, the session ends.
    pub fn sign_out(&mut self) {
        self.live_stop();
        self.acct.reset();
        Self::set_code_backup(false);
        let pin_device = forget_pin_file(&self.dir);
        self.lock_ui.has_pin = false;
        self.lock_ui.pin_mode = false;
        Keybag::erase(&self.dir);
        crate::pins::erase_in(&self.dir);
        Snapshot::erase(&self.dir);
        self.keybag = None;
        self.signin_password = None;
        self.open = None;
        self.selected = None;
        self.quick = false;
        self.search.clear();
        self.password.clear();
        self.phrase.clear();
        self.code.clear();
        self.problem = None;
        self.note = None;
        self.clear_clip = true;
        self.screen = Screen::Welcome;
        self.browsers_signed_out();
        let session = self.session.clone();
        let _ = rune::task::spawn("pass-sign-out", move || {
            // The server's PIN share goes first: removing it needs the session that sign-out ends.
            if let Some(id) = pin_device {
                let g = session
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let _ = crate::net::block_on(beebeeb_pass::pin::pin_remove(g.auth.driver(), &id));
            }
            flow::sign_out_session(&session)
        });
    }
}

/// Delete this device's pin.json; returns the device id the server knows the PIN by, if there was one.
fn forget_pin_file(dir: &std::path::Path) -> Option<String> {
    let id = flow::PinFile::load(dir).map(|f| f.device_id);
    flow::PinFile::erase(dir);
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(s: &mut State) {
        for _ in 0..1200 {
            if !s.busy {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            s.drain();
        }
        panic!("the worker never finished");
    }

    fn device(server: &crate::net::fake::Server, dir: &std::path::Path, phrase: &str) -> State {
        let mut s = State::with(
            dir.to_path_buf(),
            Net::new(server.clone()),
            "http://test/api".into(),
            false,
        );
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase.into();
        s.submit_recovery();
        settle(&mut s);
        s
    }

    #[test]
    fn a_failed_recovery_keeps_the_words_then_a_retry_succeeds_and_wipes_them() {
        let server = crate::net::fake::Server::default();
        let (right, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        let (wrong, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        server.seed_phrase(&right);
        let (dir1, dir2) = (
            std::env::temp_dir().join(format!("bbpass-ph-{}", Uuid::new_v4())),
            std::env::temp_dir().join(format!("bbpass-ph-{}", Uuid::new_v4())),
        );
        let first = device(&server, &dir1, &right);
        assert_eq!(first.screen, Screen::Vault, "{:?}", first.problem);
        // Another PC: the wrong words fail; they come back into the field with the error shown.
        let mut s = device(&server, &dir2, &wrong);
        assert_eq!(s.screen, Screen::Recovery);
        assert_eq!(s.problem, Some(Fail::WrongKey.words()));
        assert!(
            s.phrase.text == wrong,
            "the words must stay in the field after a failed attempt"
        );
        // Retry with the right words (the password is still held for the retry).
        assert!(s.signin_password.is_some());
        s.phrase.text = right.clone();
        s.submit_recovery();
        assert!(
            s.phrase.text.is_empty(),
            "the field empties while the attempt runs"
        );
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(s.phrase.text.is_empty() && s.problem.is_none());
        let _ = (std::fs::remove_dir_all(dir1), std::fs::remove_dir_all(dir2));
    }

    #[test]
    fn pass_not_enabled_during_recovery_leaves_the_recovery_screen() {
        let dir = std::env::temp_dir().join(format!("bbpass-ne-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir.clone(),
            Net::new(crate::net::fake::Server::default()),
            "http://test/api".into(),
            false,
        );
        s.screen = Screen::Recovery;
        s.recovery_failed(Fail::NotEnabled.words(), true, "some words");
        assert_eq!(s.screen, Screen::NotEnabled);
        assert!(s.problem.is_none());
        // Any other failure stays on the Recovery screen with the error shown.
        s.screen = Screen::Recovery;
        s.recovery_failed(Fail::WrongKey.words(), false, "some words");
        assert_eq!(s.screen, Screen::Recovery);
        assert_eq!(s.problem, Some(Fail::WrongKey.words()));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn fresh(tag: &str) -> (State, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bbpass-{tag}-{}", Uuid::new_v4()));
        let s = State::with(
            dir.clone(),
            Net::new(crate::net::fake::Server::default()),
            "http://test/api".into(),
            false,
        );
        (s, dir)
    }

    fn signed_in(s: &State) -> bool {
        s.session.lock().unwrap().token().is_some()
    }

    // (a) The field's text is cleaned again on submit.
    #[test]
    fn submit_sends_six_digits_whatever_the_field_holds() {
        assert_eq!(code_to_send("482 091", false), "482091");
        assert_eq!(code_to_send("4820917", false), "482091");
        assert_eq!(code_to_send(" 482-091 ", false), "482091");
        assert_eq!(code_to_send("  ", false), "");
        // A backup code goes as typed.
        assert_eq!(code_to_send(" ab12-cd34 ", true), "ab12-cd34");

        // Too few digits never reach the server.
        let (mut s, dir) = fresh("code-a");
        s.screen = Screen::SecondFactor;
        s.code.text = "48 2".into();
        s.submit_code();
        assert!(!s.busy);
        assert_eq!(s.problem, Some("Enter all 6 digits."));
        assert_eq!(s.code.text, "48 2");
        // A raw paste with a space is a full code: it goes out (and the field empties).
        s.code.text = "482 091".into();
        s.submit_code();
        assert!(s.busy && s.code.text.is_empty() && s.problem.is_none());
        settle(&mut s);
        let _ = std::fs::remove_dir_all(dir);
    }

    // (b) Backup mode ends with the attempt: on success, on sign-out and on a new (here: failing) sign-in.
    #[test]
    fn backup_mode_resets_on_success_sign_out_and_a_failed_sign_in() {
        let (mut s, dir) = fresh("code-b");
        s.screen = Screen::SecondFactor;
        State::set_code_backup(true);
        s.code_done(State::code_attempt(), Err(Fail::WrongCode));
        assert!(
            State::code_backup(),
            "a wrong code keeps the mode for the retry"
        );
        assert_eq!(s.problem, Some(Fail::WrongCode.words()));
        s.code_done(State::code_attempt(), Ok(()));
        assert!(!State::code_backup());
        settle(&mut s);

        State::set_code_backup(true);
        s.sign_out();
        assert!(!State::code_backup());

        State::set_code_backup(true);
        s.email.text = "nobody@beebeeb.io".into();
        s.password.text = "wrong".into();
        s.sign_in();
        settle(&mut s);
        assert!(
            s.problem.is_some() && s.signin_password.is_none(),
            "the sign-in fails: Done::Auth(Err)"
        );
        assert!(!State::code_backup());
        let _ = std::fs::remove_dir_all(dir);
    }

    // (c) The back link during "Checking…": the late answer changes nothing and the session ends.
    #[test]
    fn a_late_code_answer_for_an_abandoned_attempt_is_ignored() {
        let (mut s, dir) = fresh("code-c");
        s.session.lock().unwrap().adopt_session("tok-1");
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::SecondFactor;
        s.code.text = "482091".into();
        let attempt = State::code_attempt();
        s.busy = true; // the check is on its way
        s.leave_second_step();
        assert_eq!(s.screen, Screen::SignIn);
        assert!(s.signin_password.is_none() && s.code.text.is_empty());
        assert!(
            s.busy,
            "no new sign-in while the old check still holds the session"
        );
        s.sign_in();
        // The check comes back accepted, as `drain` hands it over.
        s.busy = false;
        s.code_done(attempt, Ok(()));
        settle(&mut s);
        assert_eq!(s.screen, Screen::SignIn);
        assert!(s.problem.is_none() && s.signin_password.is_none());
        assert!(
            !signed_in(&s),
            "the session the abandoned code opened is ended"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    // The same through the real worker and `drain`: the attempt number travels with the job.
    #[test]
    fn going_back_while_a_real_check_runs_shows_nothing_of_its_answer() {
        let (mut s, dir) = fresh("code-c1");
        s.session.lock().unwrap().adopt_session("tok-1");
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::SecondFactor;
        s.code.text = "482091".into();
        s.submit_code();
        assert!(s.busy);
        s.leave_second_step();
        settle(&mut s);
        assert_eq!(s.screen, Screen::SignIn);
        assert_eq!(
            s.problem, None,
            "the abandoned check's answer must not show on the sign-in screen"
        );
        assert!(!signed_in(&s) && s.signin_password.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn leaving_during_the_pass_check_or_while_idle_ends_the_session_too() {
        // Idle: no answer is on the way, so the back link ends the half session itself.
        let (mut s, dir) = fresh("code-c2");
        s.session.lock().unwrap().adopt_session("tok-1");
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::SecondFactor;
        State::set_code_backup(true);
        s.leave_second_step();
        assert!(!State::code_backup());
        settle(&mut s);
        assert_eq!(s.screen, Screen::SignIn);
        assert!(!signed_in(&s) && s.signin_password.is_none());

        // The code was accepted and "has Pass?" is on its way when the person goes back.
        s.session.lock().unwrap().adopt_session("tok-2");
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::SecondFactor;
        let attempt = State::code_attempt();
        s.busy = true;
        s.leave_second_step();
        s.busy = false;
        s.code_pass_done(attempt, Ok(true));
        settle(&mut s);
        assert_eq!(
            s.screen,
            Screen::SignIn,
            "a late answer must not open the master key step"
        );
        assert!(!signed_in(&s));
        // A current answer still moves on.
        s.screen = Screen::SecondFactor;
        s.code_pass_done(State::code_attempt(), Ok(false));
        assert_eq!(s.screen, Screen::NotEnabled);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// po-67: sign-out on a local vault erases keybag, PINs and snapshot only; the vault files under local/
    /// stay, so the vault opens again with its password or master key. The sidebar no longer offers it.
    #[test]
    fn sign_out_keeps_the_local_vault_files() {
        let dir = std::env::temp_dir().join(format!("bb-pass-so-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let server = crate::net::fake::Server::default();
        let mut s = State::with(
            dir.clone(),
            Net::new(server),
            "http://test/api".into(),
            false,
        );
        s.test_make_local("a long local test password 42");
        assert!(
            s.is_local() && crate::local::has_local(&dir),
            "{:?}",
            s.problem
        );
        s.sign_out();
        assert!(crate::local::has_local(&dir));
        assert!(s.is_local());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sign_out_leaves_no_pin_file() {
        let dir = std::env::temp_dir().join(format!("bb-pass-pin-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pin.json"), b"{not a pin}").unwrap();
        forget_pin_file(&dir);
        assert!(!dir.join("pin.json").exists());
        assert_eq!(forget_pin_file(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
