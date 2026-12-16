//! The lock jobs.

#[allow(unused_imports)]
use super::*;

pub enum How {
    Password(Zeroizing<String>),
    Hello,
    Pin(Zeroizing<String>),
    /// The password, and the platform unlock is turned on for next time (the Hello opt-in step).
    PasswordTurnOnHello(Zeroizing<String>),
}

const PIN_FILE: &str = "pin.json";

/// The local half of a PIN: the device id the server knows it by, and the record that is useless alone.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PinFile {
    pub device_id: String,
    pub record: beebeeb_pass::pin::PinRecord,
}

impl PinFile {
    pub fn load(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(dir.join(PIN_FILE)).ok()?).ok()
    }
    pub fn erase(dir: &Path) {
        let _ = crate::keybag::wipe_remove(&dir.join(PIN_FILE));
    }
}

/// Fold a PIN answer into the person's words and the disk: three wrong tries wipe the local PIN.
pub fn pin_failure(dir: &Path, f: beebeeb_pass::pin::PinFailure) -> Fail {
    use beebeeb_pass::pin::PinFailure;
    match f {
        PinFailure::Wrong { attempts_left } => Fail::WrongPin(attempts_left),
        PinFailure::Exhausted => {
            PinFile::erase(dir);
            Fail::PinGone
        }
    }
}

/// Unlock the offline vault from `root.json`: the password, the platform unlock, or the password that also
/// turns the platform unlock on. No server is asked; a PIN has no meaning here.
pub fn unlock_local(s: &Shared, dir: &Path, how: How) -> Result<Opened, Fail> {
    use crate::local::FsBackend;
    use crate::net::block_on;
    use beebeeb_pass::local::LocalRoot;
    use beebeeb_pass::store::LocalTransport;
    let mut file = crate::flow::local::load_file(dir).ok_or(Fail::Failed)?;
    let wrong = |_| Fail::WrongPassword;
    let root = match &how {
        How::Pin(_) => return Err(Fail::Failed),
        How::Password(pw) => LocalRoot::open_password(&file, pw).map_err(wrong)?,
        How::PasswordTurnOnHello(pw) => {
            let root = LocalRoot::open_password(&file, pw).map_err(wrong)?;
            let secret = hello::secret(true).map_err(Fail::Hello)?;
            root.add_secret(&mut file, crate::flow::local::LOCAL_PLATFORM, &secret)
                .map_err(|_| Fail::Failed)?;
            block_on(file.save(&FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
            root
        }
        How::Hello => {
            let secret = hello::secret(false).map_err(Fail::Hello)?;
            LocalRoot::open_secret(&file, crate::flow::local::LOCAL_PLATFORM, &secret)
                .map_err(wrong)?
        }
    };
    let store = block_on(LocalTransport::open(FsBackend::new(dir))).map_err(|_| Fail::Disk)?;
    let vault = lock(s).open_local(root, store).map_err(|_| Fail::Failed)?;
    Ok(Opened {
        vault,
        keybag: None,
        note: None,
    })
}

/// Unlock from the keybag. Offline (or with the session gone) the last synced copy opens read-only.
pub fn unlock(s: &Shared, dir: &Path, bag: &Keybag, how: How) -> Result<Opened, Fail> {
    let key_fail = |e: KeyError| match e {
        KeyError::Wrong => Fail::WrongPassword,
        KeyError::Failed => Fail::Failed,
    };
    let (master, token) = match &how {
        How::Password(pw) | How::PasswordTurnOnHello(pw) => match bag.open_password(pw) {
            Ok(v) => v,
            // The keybag does not open: the password may have been changed elsewhere. Only the server knows.
            Err(KeyError::Wrong) => {
                return reopen_through_copy(
                    s,
                    dir,
                    bag,
                    pw,
                    matches!(how, How::PasswordTurnOnHello(_)),
                );
            }
            Err(e) => return Err(key_fail(e)),
        },
        How::Pin(pin) => {
            let file = PinFile::load(dir).ok_or(Fail::Failed)?;
            let master = match lock(s).pin_unlock(&file.record, pin, &file.device_id) {
                Ok(Ok(m)) => m,
                Ok(Err(f)) => return Err(pin_failure(dir, f)),
                Err(e) => return Err(fail(&e)),
            };
            let token = bag.open_token(&master).map_err(key_fail)?;
            (master, token)
        }
        How::Hello => {
            let secret = hello::secret(false).map_err(Fail::Hello)?;
            bag.open_hello(&secret).map_err(key_fail)?
        }
    };
    // The Hello opt-in: bind the key first, so an unavailable Hello shows its own step and nothing else moves.
    let turned_on = match &how {
        How::PasswordTurnOnHello(pw) => {
            let secret = hello::secret(true).map_err(Fail::Hello)?;
            let fresh = Keybag::create(&bag.api, &bag.email, &master, &token, pw, Some(&secret))
                .map_err(|_| Fail::Failed)?;
            fresh.save(dir).map_err(|_| Fail::Disk)?;
            Some(fresh)
        }
        _ => None,
    };
    let bag = turned_on.as_ref().unwrap_or(bag);
    let mut opened = open_with(s, dir, bag, how, master, token)?;
    if opened.keybag.is_none() {
        opened.keybag = turned_on;
    }
    Ok(opened)
}

/// A locked app whose keybag refuses the typed password: ask the server with a sign-in. A refusal (or no network)
/// is a wrong password as before and nothing on disk moves. When it accepts, the password was changed elsewhere:
/// open through the server's copy and write a new keybag under it. Hello was bound to the old keybag, so it is
/// offered again (unless this was the Hello opt-in itself).
fn reopen_through_copy(
    s: &Shared,
    dir: &Path,
    bag: &Keybag,
    pw: &str,
    turn_on_hello: bool,
) -> Result<Opened, Fail> {
    let mut sess = lock(s);
    match sess.sign_in(&bag.email, pw) {
        Ok(SignInOutcome::SignedIn) => {}
        // Accepted but a second step is due: the lock screen asks for the code (`unlock_with_code`). The half
        // sign-in stays in the session until then.
        Ok(_) => return Err(Fail::NeedsCode),
        Err(_) => return Err(Fail::WrongPassword),
    }
    let r = reopen_signed_in(&mut sess, dir, bag, pw, turn_on_hello);
    if r.is_err() {
        sess.sign_out();
    }
    r
}

/// The code step of a changed-elsewhere unlock: the second factor completes the sign-in `reopen_through_copy`
/// started, then the copy opens as usual. A wrong code keeps the half sign-in so the code can be retried; any
/// other failure ends it.
pub fn unlock_with_code(
    s: &Shared,
    dir: &Path,
    bag: &Keybag,
    pw: &str,
    code: &str,
    turn_on_hello: bool,
) -> Result<Opened, Fail> {
    let mut sess = lock(s);
    if let Err(e) = sess.second_factor(code.trim()) {
        return Err(match sign_in_fail(&e) {
            Fail::NoNetwork => Fail::NoNetwork,
            Fail::RateLimited => Fail::RateLimited,
            _ => Fail::WrongCode,
        });
    }
    let r = reopen_signed_in(&mut sess, dir, bag, pw, turn_on_hello);
    if r.is_err() {
        sess.sign_out();
    }
    r
}

/// The part after the server accepted the password (a signed-in session): the copy opens, the vault loads, and
/// only then the new keybag and the snapshot are written.
pub(super) fn reopen_signed_in(
    sess: &mut Session,
    dir: &Path,
    bag: &Keybag,
    pw: &str,
    turn_on_hello: bool,
) -> Result<Opened, Fail> {
    match crate::net::block_on(beebeeb_pass::password_copy::open_password_copy(
        &mut sess.auth,
        pw,
    )) {
        Ok(true) => {}
        _ => return Err(Fail::WrongPassword),
    }
    let master = sess
        .auth
        .master_key()
        .map(|m| beebeeb_core::kdf::MasterKey::from_bytes(*m.to_bytes()))
        .ok_or(Fail::Failed)?;
    let (vault, snap) = sess.load_online().map_err(|e| fail(&e))?;
    let token = sess.token().ok_or(Fail::Failed)?;
    let hello = if turn_on_hello {
        Some(hello::secret(true).map_err(Fail::Hello)?)
    } else {
        None
    };
    let fresh = Keybag::create(&bag.api, &bag.email, &master, &token, pw, hello.as_deref())
        .map_err(|_| Fail::Failed)?;
    fresh.save(dir).map_err(|_| Fail::Disk)?;
    let _ = snap.save(dir);
    Ok(Opened {
        vault,
        keybag: Some(fresh),
        note: None,
    })
}

/// After an online password unlock: make sure the server holds a current password copy. In the background, errors
/// dropped; it waits for the session like any job (core's step-up proves the password is the current one).
pub fn ensure_copy_later(s: &Shared, password: Zeroizing<String>) {
    let s = s.clone();
    let _ = rune::task::spawn("pass-password-copy", move || {
        let g = lock(&s);
        if g.auth.is_unlocked() && !g.is_local() {
            let _ = crate::net::block_on(beebeeb_pass::password_copy::ensure_password_copy(
                &g.auth, &password,
            ));
        }
    });
}

fn open_with(
    s: &Shared,
    dir: &Path,
    bag: &Keybag,
    how: How,
    master: beebeeb_core::kdf::MasterKey,
    token: String,
) -> Result<Opened, Fail> {
    let mut sess = lock(s);
    sess.adopt_session(&token);
    sess.unlock(&master).map_err(|_| Fail::Failed)?;
    let offline = |sess: &mut Session, note: &'static str| -> Result<Opened, Fail> {
        let snap = Snapshot::load(dir).ok_or(Fail::NoNetwork)?;
        let (vault, _) = sess.load_offline(&snap).map_err(|_| Fail::Failed)?;
        Ok(Opened {
            vault,
            keybag: None,
            note: Some(note),
        })
    };
    match sess.load_online() {
        Ok((vault, snap)) => {
            let _ = snap.save(dir);
            Ok(Opened {
                vault,
                keybag: None,
                note: None,
            })
        }
        Err(e) if is_offline(&e) => offline(
            &mut sess,
            "You're offline. This is your last synced copy; changes can't be saved.",
        ),
        Err(e) if is_unauthorized(&e) => {
            // The password is at hand: sign in again and keep going. `sign_in` starts by signing out, so on
            // any failure the old session and the unlock are put back before the offline copy opens.
            if let How::Password(pw) | How::PasswordTurnOnHello(pw) = &how
                && matches!(sess.sign_in(&bag.email, pw), Ok(SignInOutcome::SignedIn))
            {
                sess.unlock(&master).map_err(|_| Fail::Failed)?;
                let (vault, snap) = sess.load_online().map_err(|e| fail(&e))?;
                let _ = snap.save(dir);
                let mut fresh = bag.clone();
                let token = sess.token().ok_or(Fail::Failed)?;
                fresh
                    .replace_token(&master, &token)
                    .map_err(|_| Fail::Failed)?;
                fresh.save(dir).map_err(|_| Fail::Disk)?;
                return Ok(Opened {
                    vault,
                    keybag: Some(fresh),
                    note: None,
                });
            }
            if !matches!(how, How::Password(_) | How::PasswordTurnOnHello(_)) {
                // Hello and PIN cannot sign in again: the lock screen asks for the password.
                sess.lock();
                return Err(Fail::Expired);
            }
            sess.adopt_session(&token);
            sess.unlock(&master).map_err(|_| Fail::Failed)?;
            offline(
                &mut sess,
                "Your session ended. This is your last synced copy; sign out and sign in to sync.",
            )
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
