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
        How::Password(pw) => bag.open_password(pw).map_err(key_fail)?,
        How::PasswordTurnOnHello(pw) => bag.open_password(pw).map_err(key_fail)?,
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
