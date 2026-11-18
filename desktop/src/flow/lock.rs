//! The lock jobs.

#[allow(unused_imports)]
use super::*;

pub enum How {
    Password(Zeroizing<String>),
    Hello,
}

/// Unlock from the keybag. Offline (or with the session gone) the last synced copy opens read-only.
pub fn unlock(s: &Shared, dir: &Path, bag: &Keybag, how: How) -> Result<Opened, Fail> {
    let key_fail = |e: KeyError| match e {
        KeyError::Wrong => Fail::WrongPassword,
        KeyError::Failed => Fail::Failed,
    };
    let (master, token) = match &how {
        How::Password(pw) => bag.open_password(pw).map_err(key_fail)?,
        How::Hello => {
            let secret = hello::secret(false).map_err(Fail::Hello)?;
            bag.open_hello(&secret).map_err(key_fail)?
        }
    };
    let mut sess = lock(s);
    sess.adopt_session(&token);
    sess.unlock(&master).map_err(|_| Fail::Failed)?;
    let offline = |sess: &mut Session, note: &'static str| -> Result<Opened, Fail> {
        let snap = Snapshot::load(dir).ok_or(Fail::NoNetwork)?;
        let (vault, _) = sess.load_offline(&snap).map_err(|_| Fail::Failed)?;
        Ok(Opened { vault, keybag: None, note: Some(note) })
    };
    match sess.load_online() {
        Ok((vault, snap)) => {
            let _ = snap.save(dir);
            Ok(Opened { vault, keybag: None, note: None })
        }
        Err(e) if is_offline(&e) => offline(&mut sess, "You're offline. This is your last synced copy; changes can't be saved."),
        Err(e) if is_unauthorized(&e) => {
            // The password is at hand: sign in again and keep going. `sign_in` starts by signing out, so on
            // any failure the old session and the unlock are put back before the offline copy opens.
            if let How::Password(pw) = &how
                && matches!(sess.sign_in(&bag.email, pw), Ok(SignInOutcome::SignedIn))
            {
                sess.unlock(&master).map_err(|_| Fail::Failed)?;
                let (vault, snap) = sess.load_online().map_err(|e| fail(&e))?;
                let _ = snap.save(dir);
                let mut fresh = bag.clone();
                let token = sess.token().ok_or(Fail::Failed)?;
                fresh.replace_token(&master, &token).map_err(|_| Fail::Failed)?;
                fresh.save(dir).map_err(|_| Fail::Disk)?;
                return Ok(Opened { vault, keybag: Some(fresh), note: None });
            }
            sess.adopt_session(&token);
            sess.unlock(&master).map_err(|_| Fail::Failed)?;
            offline(&mut sess, "Your session ended. This is your last synced copy; sign out and sign in to sync.")
        }
        Err(e) => Err(fail(&e)),
    }
}

/// Drop every key and plaintext item the session holds.
pub fn lock_session(s: &Shared) {
    lock(s).lock();
}

/// Lock from the calling thread, only if the session is free right now. True when the keys are gone.
pub fn try_lock_session(s: &Shared) -> bool {
    match s.try_lock() {
        Ok(mut g) => {
            g.lock();
            true
        }
        Err(std::sync::TryLockError::Poisoned(p)) => {
            p.into_inner().lock();
            true
        }
        Err(std::sync::TryLockError::WouldBlock) => false,
    }
}
