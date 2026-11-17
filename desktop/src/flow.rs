//! The jobs behind the buttons. Each one blocks on the network or on Argon2, so the app runs them on a worker
//! thread (`app::State::spawn`) and takes the answer from its inbox. Plain functions over a shared `Session`
//! and the data folder, so the tests drive them directly.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use beebeeb_core::recovery::recover_from_phrase;
use beebeeb_core::retry::{RetryOutcome, RetryPolicy};
use beebeeb_pass::auth::SignInOutcome;
use beebeeb_pass::error::PassError;
use beebeeb_pass::model::Item;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::hello::{self, HelloError};
use crate::keybag::{KeyError, Keybag};
use crate::session::{Session, Snapshot, is_offline, is_unauthorized};
use beebeeb_pass::error::TransportError;
use crate::store::OpenVault;

pub type Shared = Arc<Mutex<Session>>;

/// Why a job failed, in terms the person can act on.
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    WrongPassword,
    /// Sign-in refused (wrong email or password, or the server said no).
    Auth,
    WrongCode,
    BadPhrase,
    /// The phrase is valid but does not open this account's vault.
    WrongKey,
    NoNetwork,
    /// A change could not reach the server.
    NotSaved,
    Hello(HelloError),
    Expired,
    Disk,
    Failed,
}

impl Fail {
    pub fn words(&self) -> &'static str {
        match self {
            Fail::WrongPassword => "That password isn't right.",
            Fail::Auth => "Beebeeb couldn't sign you in. Check your email and password.",
            Fail::WrongCode => "That code isn't right.",
            Fail::BadPhrase => "That isn't a valid recovery phrase. Check the 12 words.",
            Fail::WrongKey => "That recovery phrase doesn't open this account's vault.",
            Fail::NoNetwork => "Beebeeb can't be reached. Check your connection.",
            Fail::NotSaved => "You're offline. That change wasn't saved.",
            Fail::Hello(HelloError::Cancelled) => "Windows Hello was cancelled. Use your password instead.",
            Fail::Hello(_) => "Windows Hello couldn't unlock Pass. Use your password instead.",
            Fail::Expired => "Your session ended. Sign out and sign in again.",
            Fail::Disk => "Beebeeb couldn't save the local copy on this PC.",
            Fail::Failed => "Beebeeb couldn't open the vault. Nothing was unlocked.",
        }
    }
}

fn fail(e: &PassError) -> Fail {
    match e {
        _ if is_offline(e) => Fail::NoNetwork,
        _ if is_unauthorized(e) => Fail::Expired,
        PassError::Decrypt => Fail::WrongKey,
        PassError::Auth(_) => Fail::Auth,
        _ => Fail::Failed,
    }
}

fn fail_write(e: &PassError) -> Fail {
    if is_offline(e) { Fail::NotSaved } else { fail(e) }
}

fn lock(s: &Shared) -> MutexGuard<'_, Session> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What an unlock or sign-in hands back to the window.
pub struct Opened {
    pub vault: OpenVault,
    /// Set when a keybag was written (first sign-in) or re-sealed (new session token).
    pub keybag: Option<Keybag>,
    /// A line to show beside the vault (offline copy, session ended).
    pub note: Option<&'static str>,
}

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

fn persist(dir: &Path, result: Result<(OpenVault, Snapshot), PassError>) -> Result<OpenVault, Fail> {
    let (vault, snap) = result.map_err(|e| fail_write(&e))?;
    let _ = snap.save(dir);
    Ok(vault)
}

/// Save one item, then show the vault as the server now has it.
pub fn save(s: &Shared, dir: &Path, vault: Uuid, id: Uuid, item: Item) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.put(&vault, id, item).map_err(|e| fail_write(&e))?;
    persist(dir, sess.current(true))
}

pub fn delete(s: &Shared, dir: &Path, vault: Uuid, id: Uuid) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.remove(&vault, &id).map_err(|e| fail_write(&e))?;
    persist(dir, sess.current(true))
}

/// How an import ended.
pub struct Imported {
    pub added: usize,
    /// Items that did not reach the server (rate limit that outlasted the retries, offline, rejected).
    pub failed: usize,
    pub vault: Result<OpenVault, Fail>,
}

/// An id that is the same for the same item in the same vault, so importing a file again (or retrying after a
/// lost answer) rewrites the item it made before instead of adding a copy. Timestamps are left out of it.
fn import_id(vault: &Uuid, item: &Item) -> Uuid {
    let mut plain = item.clone();
    plain.created = 0;
    plain.updated = 0;
    let mut data = vault.as_bytes().to_vec();
    data.extend(serde_json::to_vec(&plain).unwrap_or_default());
    let digest = beebeeb_core::hash::sha256(&data);
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x50;
    b[8] = (b[8] & 0x3f) | 0x80;
    Uuid::from_bytes(b)
}

fn put_with_backoff(
    sess: &mut Session,
    vault: &Uuid,
    id: Uuid,
    item: &Item,
    wait: &dyn Fn(u64),
) -> Result<(), PassError> {
    let policy = RetryPolicy::DEFAULT;
    let mut attempts = 0;
    loop {
        attempts += 1;
        let e = match sess.put(vault, id, item.clone()) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        // Only a 429 is waited out here; offline and the rest surface to the caller as they always did.
        let outcome = match &e {
            PassError::Transport(TransportError::Http { status: 429, .. }) => RetryOutcome::Status(429),
            _ => RetryOutcome::Fatal,
        };
        match policy.decide(attempts, outcome, None) {
            Some(ms) => wait(ms),
            None => return Err(e),
        }
    }
}

/// Save many items. A 429 is retried with core's backoff; nothing is skipped silently: the result counts what
/// went through and what did not. Ids are stable per item, so a second import adds no duplicates.
pub fn import(s: &Shared, dir: &Path, vault: Uuid, items: Vec<Item>) -> Imported {
    import_with(s, dir, vault, items, &|ms| std::thread::sleep(std::time::Duration::from_millis(ms)))
}

fn import_with(s: &Shared, dir: &Path, vault: Uuid, items: Vec<Item>, wait: &dyn Fn(u64)) -> Imported {
    let mut sess = lock(s);
    let (mut added, mut failed) = (0, 0);
    let mut offline = false;
    for item in items {
        if offline {
            failed += 1;
            continue;
        }
        match put_with_backoff(&mut sess, &vault, import_id(&vault, &item), &item, wait) {
            Ok(()) => added += 1,
            Err(e) => {
                offline = is_offline(&e);
                failed += 1;
            }
        }
    }
    Imported { added, failed, vault: persist(dir, sess.current(true)) }
}

/// Retry the server from an offline copy.
pub fn resync(s: &Shared, dir: &Path) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    let (vault, snap) = sess.load_online().map_err(|e| fail(&e))?;
    let _ = snap.save(dir);
    Ok(vault)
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

pub fn sign_out_session(s: &Shared) {
    lock(s).sign_out();
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::model::ItemType;

    fn item(title: &str, at: i64) -> Item {
        Item { item_type: ItemType::Note, title: title.into(), fields: vec![], urls: vec![], totp: None, notes: String::new(), created: at, updated: at }
    }

    #[test]
    fn the_same_item_gets_the_same_id_on_a_second_import() {
        let v = Uuid::new_v4();
        assert_eq!(import_id(&v, &item("Mail", 1)), import_id(&v, &item("Mail", 99)));
        assert_ne!(import_id(&v, &item("Mail", 1)), import_id(&v, &item("Bank", 1)));
        assert_ne!(import_id(&v, &item("Mail", 1)), import_id(&Uuid::new_v4(), &item("Mail", 1)));
    }
}
