//! The auth jobs.

#[allow(unused_imports)]
use super::*;

pub fn sign_in(s: &Shared, email: &str, password: &str) -> Result<SignInOutcome, Fail> {
    lock(s).sign_in(email.trim(), password).map_err(|e| sign_in_fail(&e))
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
    lock(s).second_factor(code.trim()).map_err(|e| match sign_in_fail(&e) {
        Fail::NoNetwork => Fail::NoNetwork,
        Fail::RateLimited => Fail::RateLimited,
        _ => Fail::WrongCode,
    })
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

#[cfg(test)]
mod tests {
    use super::*;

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
