//! The auth jobs.

#[allow(unused_imports)]
use super::*;

pub fn sign_in(s: &Shared, email: &str, password: &str) -> Result<SignInOutcome, Fail> {
    lock(s)
        .sign_in(email.trim(), password)
        .map_err(|e| sign_in_fail(&e))
}

/// Core's stable sign-in code (`AuthFlowError::code()`, first word of the crate's `Auth` text) as the person
/// can act on it. Wrong password, unknown email and a locked account arrive as one code (anti-enumeration), so
/// PM-A19 and PM-A22 share one honest line; a locked account is told apart only by waiting (`Fail::Auth`).
pub fn sign_in_fail(e: &PassError) -> Fail {
    if let PassError::Auth(text) = e {
        return match text.split([' ', '(']).next().unwrap_or("") {
            "rate_limited" => Fail::RateLimited,
            "account_deleted" => Fail::AccountDeleted,
            _ => Fail::Auth,
        };
    }
    fail(e)
}

/// Does the signed-in account have Pass? (`GET /v1/auth/me`; closed beta.)
pub fn check_pass(s: &Shared) -> Result<bool, Fail> {
    let g = lock(s);
    crate::net::block_on(beebeeb_pass::products::products(g.auth()))
        .map(|p| beebeeb_pass::products::has_pass(&p))
        .map_err(|e| fail(&e))
}

pub fn second_factor(s: &Shared, code: &str) -> Result<(), Fail> {
    lock(s)
        .second_factor(code.trim())
        .map_err(|e| match sign_in_fail(&e) {
            Fail::NoNetwork => Fail::NoNetwork,
            Fail::RateLimited => Fail::RateLimited,
            _ => Fail::WrongCode,
        })
}

/// First sign-in, last step: the recovery phrase opens the master key, the vault loads, and the keybag is
/// written so the next unlock needs only Hello or the password. `want_hello` asks the platform unlock to bind a key.
pub fn recover(
    s: &Shared,
    dir: &Path,
    api: &str,
    email: &str,
    password: &str,
    phrase: &str,
    want_hello: bool,
) -> Result<Opened, Fail> {
    let master = beebeeb_pass::auth::master_from_phrase(phrase).map_err(|_| Fail::BadPhrase)?;
    let mut sess = lock(s);
    // Kept so a failed attempt can be retried from the same screen: only the keys go, not the sign-in.
    let token = sess.token();
    // Prove the words against the account before any key is installed: a fake phrase stores nothing.
    crate::net::block_on(beebeeb_pass::auth::prove_account_key(
        sess.auth().driver(),
        &master,
    ))
    .map_err(|e| match e {
        PassError::Auth(c) if c == "wrong_words" => Fail::WrongKey,
        e => fail(&e),
    })?;
    sess.unlock(&master).map_err(|_| Fail::Failed)?;
    // Whatever goes wrong from here, the keys must not stay in the session: a half-finished sign-in is locked.
    let r = recover_finish(&mut sess, dir, api, email, password, &master, want_hello);
    if r.is_err() {
        sess.lock();
        if let Some(t) = token {
            sess.adopt_session(&t);
        }
    }
    r
}

fn recover_finish(
    sess: &mut Session,
    dir: &Path,
    api: &str,
    email: &str,
    password: &str,
    master: &beebeeb_core::kdf::MasterKey,
    want_hello: bool,
) -> Result<Opened, Fail> {
    // `load_online` opens every vault the account owns with this key (a wrong key fails as `WrongKey`) before
    // anything is stored below; the keybag is written only after that.
    let (vault, snap) = sess.load_online().map_err(|e| fail(&e))?;
    let token = sess.token().ok_or(Fail::Failed)?;
    let hello = if want_hello {
        hello::secret(true).ok()
    } else {
        None
    };
    crate::pins::erase_unless_account(dir, email);
    let bag = Keybag::create(api, email, master, &token, password, hello.as_deref())
        .map_err(|_| Fail::Failed)?;
    bag.save(dir).map_err(|_| Fail::Disk)?;
    snap.save(dir).map_err(|_| Fail::Disk)?;
    Ok(Opened {
        vault,
        keybag: Some(bag),
        note: None,
    })
}

/// The recovery-phrase step's state. After a failed attempt (bad phrase, disk, network) the entered words stay
/// here, in memory only, so the screen can show the error and the person can retry without retyping. The words
/// are zeroised when the step succeeds, is left (`leave`) or is dropped.
#[derive(Default)]
pub struct PhraseStep {
    words: zeroize::Zeroizing<String>,
    error: Option<Fail>,
}

impl PhraseStep {
    pub fn new() -> Self {
        Self::default()
    }

    /// The words to show again in the field.
    pub fn words(&self) -> &str {
        &self.words
    }

    /// The error from the last attempt, to show next to the field.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn error(&self) -> Option<&Fail> {
        self.error.as_ref()
    }

    /// Run one attempt with the retained words. On failure the words and the error are kept; on success
    /// the words are wiped.
    pub fn submit<T>(
        &mut self,
        words: &str,
        attempt: impl FnOnce(&str) -> Result<T, Fail>,
    ) -> Result<T, &Fail> {
        self.words = zeroize::Zeroizing::new(words.to_owned());
        match attempt(&self.words) {
            Ok(v) => {
                self.leave();
                Ok(v)
            }
            Err(e) => Err(&*self.error.insert(e)),
        }
    }

    /// Leaving the step (back, cancel, sign-out): wipe the words and clear the error.
    pub fn leave(&mut self) {
        zeroize::Zeroize::zeroize(&mut *self.words);
        self.words = zeroize::Zeroizing::new(String::new());
        self.error = None;
    }
}

pub fn sign_out_session(s: &Shared) {
    lock(s).sign_out();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrase_step_keeps_words_on_failure_and_wipes_on_leave() {
        let mut st = PhraseStep::new();
        let r = st.submit("one two three", |_| Err::<(), _>(Fail::Disk));
        assert_eq!(r, Err(&Fail::Disk));
        assert_eq!(st.words(), "one two three");
        assert_eq!(st.error(), Some(&Fail::Disk));
        // Retry sees the retained words.
        let kept = st.words().to_owned();
        let r = st.submit(&kept, |w| {
            if w == "one two three" {
                Ok(())
            } else {
                Err(Fail::BadPhrase)
            }
        });
        assert!(r.is_ok());
        assert_eq!(st.words(), "");
        assert!(st.error().is_none());
        // Leave after a failure wipes too.
        let _ = st.submit("four five", |_| Err::<(), _>(Fail::BadPhrase));
        assert_eq!(st.words(), "four five");
        st.leave();
        assert_eq!(st.words(), "");
        assert!(st.error().is_none());
    }

    #[test]
    fn sign_in_codes_map_to_states() {
        let a = |t: &str| sign_in_fail(&PassError::Auth(t.into()));
        assert_eq!(a("rate_limited (30s)"), Fail::RateLimited);
        assert_eq!(a("account_deleted"), Fail::AccountDeleted);
        assert_eq!(a("invalid_credentials"), Fail::Auth);
        assert_eq!(a("server (500)"), Fail::Auth);
        let net = PassError::Transport(beebeeb_pass::error::TransportError::Network("x".into()));
        assert_eq!(sign_in_fail(&net), Fail::NoNetwork);
    }
}
