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
    /// Goes up each time the person leaves the 12-words step after a changed-elsewhere unlock; a late answer
    /// carrying an older number counts for nothing.
    static WORDS_ATTEMPT: Cell<u64> = const { Cell::new(0) };
    /// "Forgot password?" was pressed: the sign-in form names the web page and says to come back with the new
    /// password. Whether a browser really opened is not known here.
    static RECOVERY_OPENED: Cell<bool> = const { Cell::new(false) };
    /// The sign-in page says once that this computer stays in the device list after a sign-out from the lock screen.
    static STAYS_NOTE: Cell<bool> = const { Cell::new(false) };
}

/// Where a forgotten account password is replaced: a page of the web app that asks for the email, the master key and
/// a new password. Nothing of what was typed here goes into the address.
const RECOVERY_URL: &str = "https://app.beebeeb.io/recover-with-phrase";
/// The same address as the note under the link spells it, to type or copy when no browser opened.
const RECOVERY_ADDRESS: &str = "app.beebeeb.io/recover-with-phrase";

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

    pub(crate) fn recovery_opened() -> bool {
        RECOVERY_OPENED.with(Cell::get)
    }

    pub(crate) fn recovery_address() -> &'static str {
        RECOVERY_ADDRESS
    }

    pub(crate) fn sign_out_note() -> bool {
        STAYS_NOTE.with(Cell::get)
    }

    fn words_attempt() -> u64 {
        WORDS_ATTEMPT.with(Cell::get)
    }

    /// A changed-elsewhere password on the lock screen without a usable copy: the 12 words step opens with the
    /// old keybag still in place and the typed password kept for the new keybag. Nothing on disk changes yet.
    pub(crate) fn start_words(&mut self, pw: Zeroizing<String>) {
        if let Some(bag) = &self.keybag {
            self.email.text = bag.email.clone();
        }
        self.signin_password = Some(pw);
        self.phrase.clear();
        self.problem = None;
        self.password.clear();
        self.lock_ui.code_pw = None;
        self.lock_ui.code_again = false;
        self.lock_ui.code.clear();
        self.screen = Screen::Recovery;
    }

    /// Back or Escape on that step: end the sign-in and show the lock screen with the old keybag. While a check
    /// runs, its answer is dropped and ends the session when it arrives.
    pub fn leave_words(&mut self) {
        WORDS_ATTEMPT.with(|a| a.set(a.get().wrapping_add(1)));
        self.signin_password = None;
        self.phrase.clear();
        self.problem = None;
        crate::ui::hide_phrase();
        self.password.clear();
        self.screen = Screen::Locked;
        if !self.busy {
            self.end_half_session();
        }
    }

    /// "Forgot password?": open the recovery page in the browser. The person comes back here with a new password.
    pub fn open_recovery_page(&mut self, tx: &mut Tx) {
        self.problem = None;
        if tx.open_url(RECOVERY_URL).is_ok() {
            RECOVERY_OPENED.with(|o| o.set(true));
        }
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
        RECOVERY_OPENED.with(|o| o.set(false));
        STAYS_NOTE.with(|n| n.set(false));
        self.problem = None;
        // A new sign-in starts the second step on the six boxes, whatever the last one ended on (so a failed
        // sign-in, `Done::Auth(Err)`, never leaves backup mode behind).
        Self::set_code_backup(false);
        self.signin_password = Some(pw.clone());
        let session = self.session.clone();
        let generation = self.live_gen;
        self.spawn(move || Done::Auth(generation, flow::sign_in(&session, &email, &pw)));
    }

    /// The answer of a sign-in step came after a lock or a sign-out: that sign-in is over and the screen stays. Only
    /// "Turn on sync" has something to put away: next to an offline vault nobody else signs in, and the lock has reset
    /// `upgrade.active` by now.
    pub(super) fn sign_in_over(&mut self) {
        if self.is_local() {
            self.up_locked();
        }
    }

    /// "Turn on sync" was left while its sign-in ran: nothing here waits for the answer.
    pub(super) fn sign_in_left(&self) -> bool {
        self.is_local() && !self.upgrade.active
    }

    /// The answer of such a sign-in: it ends, and nothing changes on screen.
    pub(super) fn drop_sign_in(&mut self) {
        self.signin_password = None;
        self.end_half_session();
    }

    /// Welcome > "Sign in with another device". The link needs the account password first (it seals the keybag), so
    /// this goes to the password step; once signed in, the master key step offers "Ask another device instead".
    pub fn go_link_sign_in(&mut self) {
        STAYS_NOTE.with(|n| n.set(false));
        self.problem = Some(
            "Sign in with your password, then choose another device instead of your master key.",
        );
        self.screen = Screen::SignIn;
        self.look_for_account();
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
        let (attempt, generation) = (Self::code_attempt(), self.live_gen);
        self.spawn(move || {
            let result = flow::second_factor(&session, &code);
            Done::Apply(Box::new(move |s: &mut State| {
                if s.code_step_over(attempt, generation) {
                    return s.sign_in_over();
                }
                s.code_done(attempt, result)
            }))
        });
    }

    /// Locked while the second step waited. An attempt the person had left before that still ends its session.
    fn code_step_over(&self, attempt: u64, generation: u64) -> bool {
        self.locked_since(generation) && attempt == Self::code_attempt()
    }

    /// The second step's answer. One for an attempt the person walked away from (the back link during
    /// "Checking…") changes nothing on screen; the session it may have opened is ended instead.
    fn code_done(&mut self, attempt: u64, result: Result<(), Fail>) {
        if attempt != Self::code_attempt() {
            return self.end_half_session();
        }
        if self.sign_in_left() {
            return self.drop_sign_in();
        }
        match result {
            Ok(()) => {
                Self::set_code_backup(false);
                self.problem = None;
                // "Does this account have Pass?" still shows "Checking…" on this screen: same guard.
                let (session, generation) = (self.session.clone(), self.live_gen);
                self.spawn(move || {
                    let pass = flow::check_pass(&session);
                    Done::Apply(Box::new(move |s: &mut State| {
                        if s.code_step_over(attempt, generation) {
                            return s.sign_in_over();
                        }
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
        if self.sign_in_left() {
            return self.drop_sign_in();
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
        // Next to an offline vault only the account sign-in ends: that vault may be open.
        let local = self.is_local();
        self.spawn(move || {
            if local {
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
        let generation = self.live_gen;
        self.spawn(move || Done::Pass(generation, flow::check_pass(&session)));
    }

    /// Pass is off for this account: show the "Read only" page, or keep an open vault and say the plan has ended. The
    /// keybag and the local snapshot stay, so enabling Pass later needs no new sign-in.
    pub(crate) fn not_enabled(&mut self) {
        if self.upgrade.active && self.is_local() {
            return self.upgrade_not_enabled();
        }
        if self.open.is_some() {
            // The vault stays open; the plan is why this change was refused.
            self.note = Some(Fail::PlanEnded.words().to_string());
            return;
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
            let (generation, attempt) = (self.live_gen, Self::code_attempt());
            self.spawn(move || {
                let result = flow::open_with_copy(&session, &dir, &api, &email, &password, hello);
                Done::Apply(Box::new(move |s: &mut State| match result {
                    // The back link on the second step, which still shows meanwhile.
                    _ if attempt != State::code_attempt() => s.drop_check(),
                    Ok(Some(opened)) => s.unlocked(generation, Ok(opened)),
                    // Locked or signed out meanwhile: this sign-in is over.
                    _ if s.live_gen != generation => {}
                    Ok(None) => s.screen = Screen::Recovery,
                    Err(f) => {
                        s.screen = Screen::Recovery;
                        s.problem = Some(f.words());
                    }
                }))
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
        let needs_words = self.keybag.is_some();
        if phrase.trim().is_empty() {
            self.problem = Some(if needs_words {
                "Enter your 12 words."
            } else {
                "Enter your master key."
            });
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
        let (generation, attempt) = (self.live_gen, Self::words_attempt());
        self.spawn(move || {
            // The attempt goes through PhraseStep: on failure it keeps the words with the error, on success it wipes them.
            let mut step = flow::PhraseStep::new();
            let result = step
                .submit(&phrase, |w| {
                    flow::recover(&session, &dir, &api, &email, &password, w, hello)
                })
                .map_err(|f| {
                    let words = if needs_words && matches!(f, Fail::BadPhrase | Fail::WrongKey) {
                        "These 12 words don't match your account. Check the words and their order."
                    } else {
                        f.words()
                    };
                    (*f == Fail::NotEnabled, words)
                });
            match result {
                Ok(opened) => Done::Apply(Box::new(move |s: &mut State| {
                    if attempt != State::words_attempt() {
                        return s.drop_check();
                    }
                    let copy = opened.note.is_none() && !s.locked_since(generation);
                    s.unlocked(generation, Ok(opened));
                    // The server gets a password copy now, not only at the next unlock.
                    if copy {
                        flow::ensure_copy_later(&s.session, password);
                    }
                })),
                Err((not_enabled, fail)) => {
                    let words = Zeroizing::new(step.words().to_owned());
                    Done::Apply(Box::new(move |s: &mut State| {
                        if attempt != State::words_attempt() {
                            s.phrase.clear();
                            s.signin_password = None;
                            s.end_half_session();
                            return;
                        }
                        if s.locked_since(generation) {
                            return s.sign_in_over();
                        }
                        s.recovery_failed(fail, not_enabled, &words)
                    }))
                }
            }
            // `step` drops here and zeroises its copy of the words.
        });
    }

    /// Left while the check ran: the answer counts for nothing. The job may have written the new keybag; put the old one
    /// back and end the sign-in.
    pub(super) fn drop_check(&mut self) {
        match self.keybag.clone() {
            Some(mut old) => {
                // The job may have made a new secret for the platform unlock, in the place of the one of this keybag.
                if let Some(new) = Keybag::load(&self.dir) {
                    old.take_ways_in(&new);
                }
                let _ = old.save(&self.dir);
                self.keybag = Some(old);
            }
            None if !self.is_local() => {
                Keybag::erase(&self.dir);
                Snapshot::erase(&self.dir);
                self.withdraw_account();
            }
            None => {}
        }
        self.phrase.clear();
        self.signin_password = None;
        self.end_half_session();
    }

    /// A failed recovery attempt: the error shows next to the field and the words are back in it, so the person
    /// can fix one word or retry (disk, network) without retyping. Gone when the person leaves the screen.
    /// Pass being off for the account is not the master key's fault: that goes to the "Read only" page.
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
        self.sign_out_with(None);
        // The form is empty for whoever signs in next. "Go offline" keeps the address: it calls `sign_out_with` itself.
        self.email.clear();
    }

    /// `sign_out`, with the session's token for when a lock has taken it out: the server still has to hear it.
    pub(super) fn sign_out_with(&mut self, token: Option<String>) {
        let from_lock = self.screen == Screen::Locked && !self.is_local();
        // Nothing here can end the session on the server: there is no token, and it had not ended already.
        let stays = from_lock && token.is_none() && !self.lock_ui.ended;
        self.live_stop();
        self.continue_stop();
        self.withdraw_account();
        self.outlived = self.busy && !self.is_local();
        // A copy into or out of the account holds the session, which has to end now.
        self.drop_copies();
        self.acct.reset();
        Self::set_code_backup(false);
        let pin_device = forget_pin_file(&self.dir);
        self.lock_ui.has_pin = false;
        self.lock_ui.pin_mode = false;
        self.lock_ui.code_pw = None;
        self.lock_ui.code_again = false;
        self.lock_ui.code.clear();
        Keybag::erase(&self.dir);
        self.wire.set_access(None);
        self.plan = plan::PlanUi::default();
        self.travel = travel::TravelState::new();
        // Nothing this account had on a page stays for whoever signs in next.
        self.wipe_sensitive();
        self.send = send::SendState::new();
        self.health = health::HealthState::new();
        self.list = list::ListState::default();
        self.files.clear();
        self.pane = Pane::Detail;
        self.draft = Draft::blank();
        self.confirm_delete = None;
        self.gen_out.clear();
        self.import_preview = None;
        self.import_note = None;
        self.data.wipe();
        self.quick_query.clear();
        self.revealed.clear();
        self.lock_ui.missed = None;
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
        // From the lock screen there is mostly no token to revoke, so the computer stays listed until it is signed
        // out from another device. The sign-in page says so once. From Settings the session does end.
        STAYS_NOTE.with(|n| n.set(stays));
        if from_lock {
            self.screen = Screen::SignIn;
            self.look_for_account();
        }
        self.browsers_signed_out();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let _ = rune::task::spawn("pass-sign-out", move || {
            let mut g = session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(token) = token.filter(|_| g.token().is_none()) {
                g.auth.adopt_token_only(&token);
            }
            // The server's PIN share goes first: removing it needs the session that sign-out ends.
            if let Some(id) = pin_device {
                let _ = crate::net::block_on(beebeeb_pass::pin::pin_remove(g.auth.driver(), &id));
            }
            let ended = g.sign_out();
            drop(g);
            ended.tell();
            // A look at the trash that was still running wrote its file again at the end.
            crate::session::forget_trash_watch(&dir);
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
