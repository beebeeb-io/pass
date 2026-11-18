//! The auth jobs.

#[allow(unused_imports)]
use super::*;

pub fn sign_in(s: &Shared, email: &str, password: &str) -> Result<SignInOutcome, Fail> {
    lock(s).sign_in(email.trim(), password).map_err(|e| fail(&e))
}

pub fn second_factor(s: &Shared, code: &str) -> Result<(), Fail> {
    lock(s).second_factor(code.trim()).map_err(|e| if is_offline(&e) { Fail::NoNetwork } else { Fail::WrongCode })
}

/// First sign-in, last step: the recovery phrase opens the master key, the vault loads, and the keybag is
/// written so the next unlock needs only Hello or the password. `want_hello` asks Windows Hello to bind a key.
pub fn recover(
    s: &Shared,
    dir: &Path,
    api: &str,
    email: &str,
    password: &str,
    phrase: &str,
    want_hello: bool,
) -> Result<Opened, Fail> {
    let master = recover_from_phrase(phrase).map_err(|_| Fail::BadPhrase)?;
    let mut sess = lock(s);
    sess.unlock(&master).map_err(|_| Fail::Failed)?;
    // Whatever goes wrong from here, the keys must not stay in the session: a half-finished sign-in is locked.
    let r = recover_finish(&mut sess, dir, api, email, password, &master, want_hello);
    if r.is_err() {
        sess.lock();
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
    let hello = if want_hello { hello::secret(true).ok() } else { None };
    let bag = Keybag::create(api, email, master, &token, password, hello.as_deref()).map_err(|_| Fail::Failed)?;
    bag.save(dir).map_err(|_| Fail::Disk)?;
    snap.save(dir).map_err(|_| Fail::Disk)?;
    Ok(Opened { vault, keybag: Some(bag), note: None })
}

pub fn sign_out_session(s: &Shared) {
    lock(s).sign_out();
}
