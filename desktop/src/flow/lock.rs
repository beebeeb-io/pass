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

/// The note of a copy opened after the session ended on the server: only a new sign-in syncs again.
pub const ENDED: &str = "Your session ended. This is your last synced copy; lock Pass and unlock it with your password to sync.";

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
                .map_err(|_| Fail::Hello(HelloError::Failed))?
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

/// Unlock from the keybag. Offline (or with the session gone) the last synced copy opens read-only. With a copy on
/// disk that opens, `show` gets the vault at once, before the server is asked; the answer then comes on its own.
pub fn unlock(
    s: &Shared,
    dir: &Path,
    bag: &Keybag,
    how: How,
    show: &mut dyn FnMut(Opened),
) -> Result<Opened, Fail> {
    let key_fail = |e: KeyError| match e {
        KeyError::Wrong => Fail::WrongPassword,
        KeyError::Failed => Fail::Failed,
    };
    let (master, token) = match &how {
        How::Password(pw) | How::PasswordTurnOnHello(pw) => match bag.open_password(pw) {
            Ok(v) => v,
            // The keybag does not open: the password may have been changed elsewhere, or it was never typed here ("Continue
            // as"). Only the server knows.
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
            // Nothing was typed, so no password is wrong.
            bag.open_hello(&secret)
                .map_err(|_| Fail::Hello(HelloError::Failed))?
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
    let mut opened = open_with(s, dir, bag, how, master, token, show)?;
    if opened.keybag.is_none() {
        opened.keybag = turned_on;
    }
    Ok(opened)
}

/// A locked app whose keybag refuses the typed password: ask the server with a sign-in. A refusal is a wrong
/// password; when the server cannot be asked, NotChecked says so; nothing on disk moves. When it accepts, the
/// password was changed elsewhere: open through the server's copy and write a new keybag under it. Hello was bound
/// to the old keybag, so it is offered again (unless this was the Hello opt-in itself).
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
        Err(e) => {
            return Err(match sign_in_fail(&e) {
                f @ (Fail::RateLimited | Fail::AccountDeleted) => f,
                Fail::NoNetwork => Fail::NotChecked,
                _ if matches!(&e, PassError::Auth(t) if t.starts_with("server (5")) => {
                    Fail::NotChecked
                }
                _ => Fail::WrongPassword,
            });
        }
    }
    let r = reopen_signed_in(&mut sess, dir, bag, pw, turn_on_hello);
    // A needed code or words keeps the session: that step continues the sign-in. Any other failure ends it.
    let keep = matches!(&r, Err(Fail::NeedsWords | Fail::NeedsCode));
    if r.is_err() && !keep {
        let ended = sess.sign_out();
        drop(sess);
        ended.tell();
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
    // The step after an accepted code failed (no connection) and that sign-in was ended: the password, still at hand,
    // starts a new one for this code.
    if !sess.auth().has_sign_in()
        && let Err(e) = sess.sign_in(&bag.email, pw)
    {
        return Err(match sign_in_fail(&e) {
            f @ (Fail::NoNetwork | Fail::RateLimited) => f,
            _ => Fail::CodeTooLate,
        });
    }
    if !sess.auth().is_signed_in()
        && let Err(e) = sess.second_factor(code.trim())
    {
        return Err(match sign_in_fail(&e) {
            Fail::NoNetwork => Fail::NoNetwork,
            Fail::RateLimited => Fail::RateLimited,
            Fail::CodeTooLate => Fail::CodeTooLate,
            _ => Fail::WrongCode,
        });
    }
    // The password is the same as before: the token the keybag keeps opens the vaults again, if it still counts.
    let disk = Keybag::load(dir).unwrap_or_else(|| bag.clone());
    let r = match disk.open_password(pw) {
        Ok((master, _)) => match sess.unlock(&master) {
            Ok(()) => signed_in_again(&mut sess, dir, &disk, &master),
            Err(_) => Err(Fail::Failed),
        },
        Err(_) => reopen_signed_in(&mut sess, dir, bag, pw, turn_on_hello),
    };
    // The 12 words step and a second step continue this sign-in; any other failure ends it.
    let keep = matches!(
        &r,
        Err(Fail::NeedsWords | Fail::NeedsCode | Fail::CodeAgain)
    );
    if r.is_err() && !keep {
        let ended = sess.sign_out();
        drop(sess);
        ended.tell();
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
        Ok(false) => return Err(Fail::NeedsWords),
        Err(e) => {
            return Err(match sign_in_fail(&e) {
                f @ (Fail::NoNetwork | Fail::RateLimited) => f,
                _ => Fail::NeedsWords,
            });
        }
    }
    let master = sess
        .auth
        .master_key()
        .map(|m| beebeeb_core::kdf::MasterKey::from_bytes(*m.to_bytes()))
        .ok_or(Fail::Failed)?;
    let loaded = super::plan::load_vault(sess, dir, &bag.email).map_err(|e| fail(&e))?;
    let token = sess.token().ok_or(Fail::Failed)?;
    let hello = if turn_on_hello {
        Some(hello::secret(true).map_err(Fail::Hello)?)
    } else {
        None
    };
    let fresh = Keybag::create(&bag.api, &bag.email, &master, &token, pw, hello.as_deref())
        .map_err(|_| Fail::Failed)?;
    fresh.save(dir).map_err(|_| Fail::Disk)?;
    if let Some(snap) = &loaded.snap {
        snap.save(dir).map_err(|_| Fail::Disk)?;
    }
    end_old_session(sess, bag, &master, &token);
    Ok(Opened {
        vault: loaded.vault,
        keybag: Some(fresh),
        note: loaded.note,
    })
}

/// The new keybag is saved: the session the old one held, when it is another one than `now`, ends on the server too, over a
/// client of its own. Its token is read with the master key: the new password does not open the old keybag. In the
/// background, and a failure changes nothing: this computer uses the new session either way.
fn end_old_session(sess: &Session, old: &Keybag, master: &beebeeb_core::kdf::MasterKey, now: &str) {
    use beebeeb_pass::http::HttpDriver;
    let Ok(token) = old.open_token(master).map(Zeroizing::new) else {
        return;
    };
    if token.as_str() == now {
        return;
    }
    let net = sess.auth().driver().clone();
    let _ = rune::task::spawn("pass-logout", move || {
        if let Some(apart) = net.apart(&token) {
            let _ = crate::net::block_on(apart.request("POST", "/v1/auth/logout", None));
        }
    });
}

/// A failed unlock leaves nothing open: whatever step failed, the keys that were put in the session go again.
fn locked_on_error<T>(sess: &mut Session, r: Result<T, Fail>) -> Result<T, Fail> {
    if r.is_err() {
        sess.lock();
    }
    r
}

/// The new token goes into the keybag first: whatever the vaults answer, signing in counted.
fn signed_in_again(
    sess: &mut Session,
    dir: &Path,
    bag: &Keybag,
    master: &beebeeb_core::kdf::MasterKey,
) -> Result<Opened, Fail> {
    let token = sess.token().ok_or(Fail::Failed)?;
    let mut fresh = bag.clone();
    fresh
        .replace_token(master, &token)
        .map_err(|_| Fail::Failed)?;
    fresh.save(dir).map_err(|_| Fail::Disk)?;
    let loaded = super::plan::load_vault(sess, dir, &bag.email).map_err(|e| fail(&e))?;
    if let Some(snap) = &loaded.snap {
        let _ = snap.save(dir);
    }
    Ok(Opened {
        vault: loaded.vault,
        keybag: Some(fresh),
        note: loaded.note,
    })
}

/// Back on the code step of an ended session: the password opens the copy, as without a network. Note: ENDED.
pub fn open_copy(s: &Shared, dir: &Path, bag: &Keybag, pw: &str) -> Result<Opened, Fail> {
    let (master, old_token) = bag.open_password(pw).map_err(|e| match e {
        KeyError::Wrong => Fail::WrongPassword,
        KeyError::Failed => Fail::Failed,
    })?;
    let mut sess = lock(s);
    let ended = sess.sign_out();
    drop(sess);
    ended.tell();
    let mut sess = lock(s);
    sess.adopt_session(&old_token);
    let r = last_copy(&mut sess, dir, &master);
    let vault = locked_on_error(&mut sess, r)?;
    Ok(Opened {
        vault,
        keybag: None,
        note: Some(ENDED),
    })
}

/// Opens the last synced copy with the master key.
fn last_copy(
    sess: &mut Session,
    dir: &Path,
    master: &beebeeb_core::kdf::MasterKey,
) -> Result<OpenVault, Fail> {
    sess.unlock(master).map_err(|_| Fail::Failed)?;
    let snap = Snapshot::load(dir).ok_or(Fail::Expired)?;
    let (vault, _) = sess.load_offline(&snap).map_err(|_| Fail::Failed)?;
    Ok(vault)
}

/// The code of a failed password-copy write, for the log: the error's category or stable auth code, never the
/// request, the password or a token.
fn copy_error_code(e: &PassError) -> String {
    if is_offline(e) {
        return "network".into();
    }
    match e {
        PassError::Auth(text) => text.split([' ', '(']).next().unwrap_or("auth").to_string(),
        PassError::Transport(TransportError::Http { status, .. }) => format!("http_{status}"),
        _ => "error".into(),
    }
}

/// After an online password unlock: make sure the server holds a current password copy. In the background, an
/// error is logged with its code only; it waits for the session like any job (core's step-up proves the password
/// is the current one).
pub fn ensure_copy_later(s: &Shared, password: Zeroizing<String>) {
    let s = s.clone();
    let _ = rune::task::spawn("pass-password-copy", move || {
        let g = lock(&s);
        if g.auth.is_unlocked()
            && !g.is_local()
            && let Err(e) = crate::net::block_on(beebeeb_pass::password_copy::ensure_password_copy(
                &g.auth, &password,
            ))
        {
            eprintln!(
                "beebeeb-pass: password copy not stored: {}",
                copy_error_code(&e)
            );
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
    show: &mut dyn FnMut(Opened),
) -> Result<Opened, Fail> {
    let mut sess = lock(s);
    // A lock keeps a sign-in that waits for its code, so the code step still works after it.
    sess.adopt_session(&token);
    sess.unlock(&master).map_err(|_| Fail::Failed)?;
    let Some(vault) = super::plan::copy_first(&mut sess, dir, &bag.email) else {
        let loaded = super::plan::load_vault(&mut sess, dir, &bag.email);
        let r = open_signed_in(&mut sess, dir, bag, how, master, token, loaded);
        return locked_on_error(&mut sess, r);
    };
    // The copy shows at once; the server is asked beside it.
    let over = sess.over();
    drop(sess);
    show(Opened {
        vault,
        keybag: None,
        note: None,
    });
    let read = super::pull::read_beside(s, None, true);
    let mut sess = lock(s);
    // Locked meanwhile, or opened again since: the session is not this job's any more, so nothing in it is touched.
    if over.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(Fail::Expired);
    }
    let r = if !sess.auth.is_unlocked() || sess.token().as_deref() != Some(token.as_str()) {
        // Locked, or another sign-in took over, while the server was asked: the copy stays open no longer. The lock
        // screen's own notice is the words for it.
        Err(Fail::Expired)
    } else {
        let loaded = super::plan::after_copy(&mut sess, dir, &bag.email, read);
        open_signed_in(&mut sess, dir, bag, how, master, token, loaded)
    };
    locked_on_error(&mut sess, r)
}

/// `open_with`, on the held session, with the server's answer (`loaded`). Its errors may leave keys in there:
/// only `open_with` calls it.
fn open_signed_in(
    sess: &mut Session,
    dir: &Path,
    bag: &Keybag,
    how: How,
    master: beebeeb_core::kdf::MasterKey,
    token: String,
    loaded: Result<Loaded, PassError>,
) -> Result<Opened, Fail> {
    let offline = |sess: &mut Session, note: &'static str| -> Result<Opened, Fail> {
        let snap = Snapshot::load(dir).ok_or(Fail::NoNetwork)?;
        let (vault, _) = sess.load_offline(&snap).map_err(|_| Fail::Failed)?;
        Ok(Opened {
            vault,
            keybag: None,
            note: Some(note),
        })
    };
    match loaded {
        Ok(loaded) => {
            if let Some(snap) = &loaded.snap {
                let _ = snap.save(dir);
            }
            Ok(Opened {
                vault: loaded.vault,
                keybag: None,
                note: loaded.note,
            })
        }
        Err(e) if e.plan_refusal().is_some() || is_offline(&e) => offline(sess, ENDED),
        Err(e) if is_unauthorized(&e) => {
            // The password is at hand: sign in again and keep going. `sign_in` starts by signing out, so on
            // any failure the old session and the unlock are put back before the offline copy opens.
            if let How::Password(pw) | How::PasswordTurnOnHello(pw) = &how {
                match sess.sign_in(&bag.email, pw) {
                    Ok(SignInOutcome::SignedIn) => {
                        sess.unlock(&master).map_err(|_| Fail::Failed)?;
                        match signed_in_again(sess, dir, bag, &master) {
                            Ok(o) => return Ok(o),
                            Err(Fail::CodeAgain) => return Err(Fail::CodeAgain),
                            Err(_) => {
                                // The new session is in the keybag already: the copy opens on that one, not on the ended one.
                                let now = sess.token();
                                let fresh = Keybag::load(dir)
                                    .filter(|k| now.is_some() && k.open_token(&master).ok() == now);
                                if let Some(fresh) = fresh {
                                    let mut opened = offline(sess, super::plan::CANT_SYNC)?;
                                    opened.keybag = Some(fresh);
                                    return Ok(opened);
                                }
                                sess.lock()
                            }
                        }
                    }
                    // Accepted, but a second step is due: the lock screen asks for the code.
                    Ok(_) => return Err(Fail::CodeAgain),
                    Err(_) => sess.lock(),
                }
                sess.adopt_session(&token);
                sess.unlock(&master).map_err(|_| Fail::Failed)?;
                return offline(sess, ENDED);
            }
            // Hello and PIN cannot sign in again: the lock screen asks for the password.
            Err(Fail::Expired)
        }
        Err(e) => Err(fail(&e)),
    }
}

/// Drop every key and plaintext item the session holds.
pub fn lock_session(s: &Shared) {
    let ended = lock(s).lock_vault();
    ended.tell();
}

/// Lock on the 12-words page of a locked app. The sign-in there is only half done and nothing keeps it, so it ends. Only
/// a check that has opened the vaults keeps it: the new keybag needs it.
pub fn lock_words_step(s: &Shared) {
    let mut g = lock(s);
    let ended = if g.auth.is_unlocked() {
        g.lock_vault()
    } else {
        g.sign_out()
    };
    drop(g);
    ended.tell();
}

/// Lock from the calling thread, only if the session is free right now. True when the keys are gone.
pub fn try_lock_session(s: &Shared) -> bool {
    let ended = match s.try_lock() {
        Ok(mut g) => g.lock_vault(),
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().lock_vault(),
        Err(std::sync::TryLockError::WouldBlock) => return false,
    };
    ended.tell();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Backend, Net, fake};
    use beebeeb_core::kdf::MasterKey;
    use beebeeb_pass::access::{PassAccess, PassState};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex, mpsc};
    use std::time::Duration;

    const EMAIL: &str = "guus@beebeeb.io";
    const PW: &str = "correct horse battery staple 42!";

    /// The fake server with its vault list held until released.
    #[derive(Clone)]
    struct Gate {
        inner: fake::Server,
        held: Arc<(Mutex<bool>, Condvar)>,
        vault_calls: Arc<AtomicUsize>,
    }

    impl Backend for Gate {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            if path.contains("/v1/pass/vaults") {
                self.vault_calls.fetch_add(1, Ordering::SeqCst);
                let (lock, cv) = &*self.held;
                let mut hold = lock.lock().unwrap();
                while *hold {
                    hold = cv.wait(hold).unwrap();
                }
            }
            self.inner.call(method, path, body)
        }

        fn set_token(&self, token: Option<&str>) {
            self.inner.set_token(token);
        }
    }

    fn gate() -> Gate {
        Gate {
            inner: fake::Server::default(),
            held: Arc::new((Mutex::new(false), Condvar::new())),
            vault_calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// A paid account with a copy on disk and its keybag: the session is unlocked once to make the copy.
    fn with_copy(gate: &Gate) -> (Shared, Keybag, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::access::save(
            &dir,
            EMAIL,
            Some(&PassAccess {
                state: PassState::Full,
                sync_ends_at: None,
            }),
        );
        let master = MasterKey::from_bytes([7; 32]);
        let shared: Shared = Arc::new(Mutex::new(Session::new(Net::new(gate.clone()))));
        let snap = {
            let mut sess = lock(&shared);
            let net = sess.auth().driver().clone();
            net.set_access(crate::access::load(&dir, EMAIL));
            sess.adopt_session("tok-1");
            sess.unlock(&master).unwrap();
            sess.load_online().unwrap().1
        };
        snap.save(&dir).unwrap();
        let bag = Keybag::create("http://test/api", EMAIL, &master, "tok-1", PW, None).unwrap();
        bag.save(&dir).unwrap();
        (shared, bag, dir)
    }

    #[test]
    fn the_copy_shows_before_the_server_answers() {
        let gate = gate();
        let (shared, bag, dir) = with_copy(&gate);
        *gate.held.0.lock().unwrap() = true;
        let (tx, rx) = mpsc::channel();
        let (s, d, b) = (shared.clone(), dir.clone(), bag.clone());
        let worker = std::thread::spawn(move || {
            let mut show = |o: Opened| {
                let _ = tx.send(o);
            };
            unlock(
                &s,
                &d,
                &b,
                How::Password(Zeroizing::new(PW.into())),
                &mut show,
            )
        });
        let shown = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the copy shows before the server answers");
        assert!(shown.vault.behind, "shown from the copy");
        assert!(shown.vault.online, "no offline line while the server is asked");
        assert!(*gate.held.0.lock().unwrap(), "the server has not answered yet");
        {
            let mut hold = gate.held.0.lock().unwrap();
            *hold = false;
            gate.held.1.notify_all();
        }
        let opened = worker.join().unwrap().expect("the server answered");
        assert!(!opened.vault.behind);
        assert!(opened.vault.online);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_a_copy_it_waits_as_before() {
        let gate = gate();
        let dir = std::env::temp_dir().join(format!("bbpass-lock-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::access::save(
            &dir,
            EMAIL,
            Some(&PassAccess {
                state: PassState::Full,
                sync_ends_at: None,
            }),
        );
        let master = MasterKey::from_bytes([7; 32]);
        let shared: Shared = Arc::new(Mutex::new(Session::new(Net::new(gate.clone()))));
        let bag = Keybag::create("http://test/api", EMAIL, &master, "tok-1", PW, None).unwrap();
        let showed = Arc::new(AtomicBool::new(false));
        let flag = showed.clone();
        let mut show = move |_: Opened| flag.store(true, Ordering::SeqCst);
        let opened = unlock(
            &shared,
            &dir,
            &bag,
            How::Password(Zeroizing::new(PW.into())),
            &mut show,
        )
        .expect("opens from the server");
        assert!(!showed.load(Ordering::SeqCst), "nothing shown before the server");
        assert!(!opened.vault.behind);
        assert!(opened.vault.online);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
