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
        self.phrase.clear();
        self.problem = None;
        let (session, dir, api, email, hello) =
            (self.session.clone(), self.dir.clone(), self.api.clone(), self.email.text.clone(), self.hello_ok);
        self.spawn(move || Done::Opened(flow::recover(&session, &dir, &api, &email, &password, &phrase, hello)));
    }

    /// Forget this account on this PC: the keybag and the offline copy go, the session ends.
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

/// Delete this PC's pin.json; returns the device id the server knows the PIN by, if there was one.
fn forget_pin_file(dir: &std::path::Path) -> Option<String> {
    let id = flow::PinFile::load(dir).map(|f| f.device_id);
    flow::PinFile::erase(dir);
    id
}

#[cfg(test)]
mod tests {
    use super::*;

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
