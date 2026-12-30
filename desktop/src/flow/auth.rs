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
            "partial_token_expired" => Fail::CodeTooLate,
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
    let mut sess = lock(s);
    // The code was accepted before and only the step after it failed: go on from that sign-in, the code is spent.
    if sess.auth().is_signed_in() {
        return Ok(());
    }
    sess.second_factor(code.trim())
        .map_err(|e| match sign_in_fail(&e) {
            Fail::NoNetwork => Fail::NoNetwork,
            Fail::RateLimited => Fail::RateLimited,
            Fail::CodeTooLate => Fail::CodeTooLate,
            _ => Fail::WrongCode,
        })
}

/// First sign-in, last step: the 12 words of the master key are entered, the vault loads, and the keybag is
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

/// First sign-in, after the password, any two-factor code and the Pass check: try the server's password copy. `Ok(None)`:
/// no usable copy (none stored, a stale one, an older server, offline); nothing is installed and the sign-in
/// stays, so the master key step shows. `Ok(Some)`: finished exactly as after the 12 words.
pub fn open_with_copy(
    s: &Shared,
    dir: &Path,
    api: &str,
    email: &str,
    password: &str,
    want_hello: bool,
) -> Result<Option<Opened>, Fail> {
    let mut sess = lock(s);
    let token = sess.token();
    let copy = crate::net::block_on(beebeeb_pass::password_copy::open_password_copy(
        &mut sess.auth,
        password,
    ));
    if !matches!(copy, Ok(true)) {
        return Ok(None);
    }
    let Some(master) = sess
        .auth
        .master_key()
        .map(|m| beebeeb_core::kdf::MasterKey::from_bytes(*m.to_bytes()))
    else {
        return Ok(None);
    };
    let r = recover_finish(&mut sess, dir, api, email, password, &master, want_hello);
    if r.is_err() {
        sess.lock();
        if let Some(t) = token {
            sess.adopt_session(&t);
        }
    }
    r.map(Some)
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
    let loaded = super::plan::load_vault(sess, dir, email).map_err(|e| fail(&e))?;
    let token = sess.token().ok_or(Fail::Failed)?;
    crate::pins::erase_unless_account(dir, email);
    let mut bag =
        Keybag::create(api, email, master, &token, password, None).map_err(|_| Fail::Failed)?;
    bag.save(dir).map_err(|_| Fail::Disk)?;
    if let Some(snap) = &loaded.snap {
        snap.save(dir).map_err(|_| Fail::Disk)?;
    }
    // Last, and nothing after it fails: a new secret takes the place of the one an older keybag here opens with. The
    // keybag on the disk opens with the password by now.
    if want_hello
        && let Ok(secret) = hello::secret(true)
        && bag.add_hello(master, &secret).is_ok()
    {
        let _ = bag.save(dir);
    }
    Ok(Opened {
        vault: loaded.vault,
        keybag: Some(bag),
        note: loaded.note,
    })
}

/// The master key step's state. After a failed attempt (bad words, disk, network) the entered words stay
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
    let ended = lock(s).sign_out();
    ended.tell();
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

    // ---- password copy (keys at stake) ----

    use crate::net::{Backend, Net, fake};
    use beebeeb_core::kdf::MasterKey;
    use std::sync::atomic::Ordering;

    const ACCOUNT: &str = "0b6f1c1e-5d52-4a2b-9a57-3f6b0c2a9d11";
    const OLD: &str = "old password for the test 1";
    const NEW: &str = "new password for the test 2";

    /// The fake Pass server plus the two password-copy routes; the copy is sealed by core, as the extension does.
    struct WithCopy {
        inner: fake::Server,
        wrap: Option<Vec<u8>>,
    }

    impl Backend for WithCopy {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            if self.inner.offline.load(Ordering::SeqCst) {
                return Err(TransportError::Network("connection refused".into()));
            }
            match (method, path.trim_start_matches('/')) {
                ("GET", "v1/auth/me") => Ok((200, format!(r#"{{"user_id":"{ACCOUNT}"}}"#))),
                ("GET", "v1/auth/password-wrap") => Ok((
                    200,
                    match &self.wrap {
                        Some(w) => format!(
                            r#"{{"stored":true,"password_counter":1,"password_wrap":"{}"}}"#,
                            beebeeb_pass::api::b64(w)
                        ),
                        None => r#"{"stored":false,"password_counter":1}"#.into(),
                    },
                )),
                _ => self.inner.call(method, path, body),
            }
        }

        fn set_token(&self, token: Option<&str>) {
            self.inner.set_token(token);
        }
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bbpass-{tag}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn keybag_bytes(dir: &Path) -> Vec<u8> {
        let f = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.file_name().is_some_and(|n| n == "account.json"))
            .expect("account.json exists");
        std::fs::read(f).unwrap()
    }

    /// A device holding a keybag under OLD, and a server whose copy is sealed under NEW (password changed elsewhere).
    fn changed_elsewhere(
        tag: &str,
    ) -> (Shared, fake::Server, std::path::PathBuf, Keybag, MasterKey) {
        let (phrase, _) = beebeeb_core::recovery::generate_recovery_phrase().unwrap();
        let master = beebeeb_pass::auth::master_from_phrase(&phrase).unwrap();
        let server = fake::Server::default();
        server.seed_proof(&master);
        let wrap = beebeeb_core::password_wrap::wrap_master_key(&master, NEW, ACCOUNT).unwrap();
        let net = Net::new(WithCopy {
            inner: server.clone(),
            wrap: Some(wrap.to_bytes()),
        });
        let s: Shared = Arc::new(Mutex::new(Session::new(net)));
        let dir = tmp(tag);
        let bag = Keybag::create(
            "http://test/api",
            "guus@beebeeb.io",
            &master,
            "tok-old",
            OLD,
            None,
        )
        .unwrap();
        bag.save(&dir).unwrap();
        (s, server, dir, bag, master)
    }

    #[test]
    fn a_refused_or_offline_try_leaves_the_keybag_byte_identical() {
        let (s, server, dir, bag, _) = changed_elsewhere("pc-refused");
        let before = keybag_bytes(&dir);
        // The fake has no sign-in route: the server refuses the typed password.
        let r = crate::flow::unlock(
            &s,
            &dir,
            &bag,
            How::Password(Zeroizing::new(NEW.into())),
            &mut |_| {},
        );
        assert!(matches!(r, Err(Fail::WrongPassword)));
        assert_eq!(keybag_bytes(&dir), before);
        // Offline: the password was not checked, still untouched.
        server.offline.store(true, Ordering::SeqCst);
        let r = crate::flow::unlock(
            &s,
            &dir,
            &bag,
            How::Password(Zeroizing::new(NEW.into())),
            &mut |_| {},
        );
        assert!(matches!(r, Err(Fail::NotChecked)));
        assert_eq!(keybag_bytes(&dir), before);
        // The old keybag still opens with the old password.
        assert!(Keybag::load(&dir).unwrap().open_password(OLD).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_password_changed_elsewhere_opens_through_the_copy_and_the_new_keybag_opens_with_the_new_password()
     {
        let (s, _server, dir, bag, master) = changed_elsewhere("pc-new");
        let mut sess = lock(&s);
        sess.adopt_session("tok-new");
        let o = crate::flow::lock::reopen_signed_in(&mut sess, &dir, &bag, NEW, false).unwrap();
        let fresh = o.keybag.expect("a new keybag");
        let on_disk = Keybag::load(&dir).unwrap();
        for k in [&fresh, &on_disk] {
            let (m, token) = k.open_password(NEW).unwrap();
            assert_eq!(m.to_bytes(), master.to_bytes());
            assert_eq!(token, "tok-new");
            assert!(k.open_password(OLD).is_err());
        }
        // A typo never opens the copy: nothing is installed.
        drop(sess);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wrong_password_never_opens_the_copy() {
        let (s, _server, dir, bag, _) = changed_elsewhere("pc-typo");
        let before = keybag_bytes(&dir);
        let mut sess = lock(&s);
        sess.adopt_session("tok-new");
        let r =
            crate::flow::lock::reopen_signed_in(&mut sess, &dir, &bag, "a typo password 99", false);
        assert!(matches!(r, Err(Fail::NeedsWords)));
        assert!(!sess.auth.is_unlocked());
        assert_eq!(keybag_bytes(&dir), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn first_sign_in_opens_with_the_copy_and_writes_the_keybag_under_the_password() {
        let (s, _server, dir, _bag, master) = changed_elsewhere("pc-first");
        std::fs::remove_file(dir.join("account.json")).unwrap();
        lock(&s).adopt_session("tok-1");
        let o = open_with_copy(&s, &dir, "http://test/api", "guus@beebeeb.io", NEW, false)
            .unwrap()
            .expect("the copy opens");
        let (m, _) = o.keybag.unwrap().open_password(NEW).unwrap();
        assert_eq!(m.to_bytes(), master.to_bytes());
        assert!(Keybag::load(&dir).is_some());
        // A typo: no copy opens, no keybag is written; the words step is what remains.
        std::fs::remove_file(dir.join("account.json")).unwrap();
        lock(&s).lock();
        let none = open_with_copy(
            &s,
            &dir,
            "http://test/api",
            "guus@beebeeb.io",
            "typo typo typo 12",
            false,
        )
        .unwrap();
        assert!(none.is_none() && Keybag::load(&dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_local_only_vault_never_asks_the_server() {
        let dir = tmp("pc-local");
        let server = fake::Server::default();
        let mut st = crate::app::State::with(
            dir.clone(),
            Net::new(server.clone()),
            "http://test/api".into(),
            false,
        );
        st.test_make_local("a long local test password 42");
        assert!(st.is_local(), "{:?}", st.problem);
        let before = server.calls();
        let r = crate::flow::unlock_local(
            &st.session,
            &dir,
            How::Password(Zeroizing::new("not the password 1234".into())),
        );
        assert!(matches!(r, Err(Fail::WrongPassword)));
        assert_eq!(server.calls(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sign_in_codes_map_to_states() {
        let a = |t: &str| sign_in_fail(&PassError::Auth(t.into()));
        assert_eq!(a("rate_limited (30s)"), Fail::RateLimited);
        assert_eq!(a("account_deleted"), Fail::AccountDeleted);
        assert_eq!(a("invalid_credentials"), Fail::Auth);
        assert_eq!(a("partial_token_expired"), Fail::CodeTooLate);
        assert_eq!(a("server (500)"), Fail::Auth);
        let net = PassError::Transport(beebeeb_pass::error::TransportError::Network("x".into()));
        assert_eq!(sign_in_fail(&net), Fail::NoNetwork);
    }
}
