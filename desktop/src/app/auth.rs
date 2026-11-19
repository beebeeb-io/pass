//! The auth area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    /// Sign-in: email and password go to the server (OPAQUE, through core); the password never leaves this call
    /// except to be sealed into the keybag once the recovery step finishes.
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
        self.signin_password = Some(pw.clone());
        let session = self.session.clone();
        self.spawn(move || Done::Auth(flow::sign_in(&session, &email, &pw)));
    }

    /// Welcome > "Sign in with another device". The link needs the account password first (it seals the keybag), so
    /// this goes to the password step; once signed in, the recovery step offers "Ask another device instead".
    pub fn go_link_sign_in(&mut self) {
        self.problem = Some("Sign in with your password, then choose another device instead of the recovery phrase.");
        self.screen = Screen::SignIn;
    }

    pub fn submit_code(&mut self) {
        if self.busy {
            return;
        }
        let code = self.code.text.trim().to_string();
        if code.is_empty() {
            self.problem = Some("Enter the code.");
            return;
        }
        self.code.clear();
        self.problem = None;
        let session = self.session.clone();
        self.spawn(move || Done::Code(flow::second_factor(&session, &code)));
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
        if self.open.is_some() {
            self.lock();
        }
        self.problem = None;
        self.screen = Screen::NotEnabled;
    }

    /// Pass is on: continue where the sign-in left off (the recovery step, or the lock screen on a known PC).
    pub(crate) fn pass_on(&mut self) {
        self.problem = None;
        self.screen = if self.signin_password.is_some() || self.keybag.is_none() { Screen::Recovery } else { Screen::Locked };
    }

    /// The recovery phrase opens the master key; the vault loads; the keybag is written.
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
            self.problem = Some("Enter your recovery phrase.");
            return;
        }
        // The field empties while the attempt runs; a failed attempt puts the words back (see below).
        self.phrase.clear();
        self.problem = None;
        let (session, dir, api, email, hello) =
            (self.session.clone(), self.dir.clone(), self.api.clone(), self.email.text.clone(), self.hello_ok);
        self.spawn(move || {
            // The attempt goes through PhraseStep: on failure it keeps the words with the error, on success it wipes them.
            let mut step = flow::PhraseStep::new();
            let result = step.submit(&phrase, |w| flow::recover(&session, &dir, &api, &email, &password, w, hello)).map_err(|f| (*f == Fail::NotEnabled, f.words()));
            match result {
                Ok(opened) => Done::Apply(Box::new(move |s: &mut State| s.opened(opened))),
                Err((not_enabled, fail)) => {
                    let words = Zeroizing::new(step.words().to_owned());
                    Done::Apply(Box::new(move |s: &mut State| s.recovery_failed(fail, not_enabled, &words)))
                }
            }
            // `step` drops here and zeroises its copy of the words.
        });
    }

    /// A failed recovery attempt: the error shows next to the field and the words are back in it, so the person
    /// can fix one word or retry (disk, network) without retyping. Gone when the person leaves the screen.
    /// Pass being off for the account is not the phrase's fault: that goes to the not-enabled screen.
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
        self.acct.reset();
        let pin_device = forget_pin_file(&self.dir);
        self.lock_ui.has_pin = false;
        self.lock_ui.pin_mode = false;
        Keybag::erase(&self.dir);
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
                let g = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let mut s = State::with(dir.to_path_buf(), Net::new(server.clone()), "http://test/api".into(), false);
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
        let (dir1, dir2) = (std::env::temp_dir().join(format!("bbpass-ph-{}", Uuid::new_v4())), std::env::temp_dir().join(format!("bbpass-ph-{}", Uuid::new_v4())));
        let first = device(&server, &dir1, &right);
        assert_eq!(first.screen, Screen::Vault, "{:?}", first.problem);
        // Another PC: the wrong words fail; they come back into the field with the error shown.
        let mut s = device(&server, &dir2, &wrong);
        assert_eq!(s.screen, Screen::Recovery);
        assert_eq!(s.problem, Some(Fail::WrongKey.words()));
        assert!(s.phrase.text == wrong, "the words must stay in the field after a failed attempt");
        // Retry with the right words (the password is still held for the retry).
        assert!(s.signin_password.is_some());
        s.phrase.text = right.clone();
        s.submit_recovery();
        assert!(s.phrase.text.is_empty(), "the field empties while the attempt runs");
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(s.phrase.text.is_empty() && s.problem.is_none());
        let _ = (std::fs::remove_dir_all(dir1), std::fs::remove_dir_all(dir2));
    }

    #[test]
    fn pass_not_enabled_during_recovery_leaves_the_recovery_screen() {
        let dir = std::env::temp_dir().join(format!("bbpass-ne-{}", Uuid::new_v4()));
        let mut s = State::with(dir.clone(), Net::new(crate::net::fake::Server::default()), "http://test/api".into(), false);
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
