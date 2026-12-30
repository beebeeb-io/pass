//! Who is asking for the key entry's secrets: the password, Touch ID or Windows Hello opens the key again, and
//! `entry_guard` turns that into a proof good for one item and one use. Nothing here is kept or logged.

use beebeeb_pass::entry_guard::{self, Confirmed, KeyEntrySecrets};
use beebeeb_pass::local::LocalRoot;

use super::*;
use crate::net::block_on;

pub enum Proof {
    /// The account password; offline, the vault password.
    Password(Zeroizing<String>),
    /// Touch ID or Windows Hello, with what the prompt says it is for.
    Platform(&'static str),
}

/// Why nothing was handed out. `Wrong` is a wrong password; the screen says what was not done.
#[derive(Debug)]
pub enum KeyFail {
    Wrong,
    /// The person closed the Touch ID or Hello prompt: a choice, not a failure.
    Cancelled,
    Other(String),
}

fn guard_fail(e: PassError) -> KeyFail {
    match &e {
        PassError::Auth(c) if c == entry_guard::WRONG_PASSWORD => KeyFail::Wrong,
        PassError::Auth(c) if c.starts_with("rate_limited") => {
            KeyFail::Other("Too many tries. Wait a moment, then try again.".into())
        }
        _ => KeyFail::Other(fail(&e).words().to_string()),
    }
}

/// The server gave no verdict on the password (not reached, down, or no password check for this account).
fn server_cannot_tell(e: &PassError) -> bool {
    is_offline(e) || matches!(e, PassError::Auth(c) if c == "server" || c == "opaque_unavailable")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn platform_secret(reason: &str) -> Result<Zeroizing<[u8; 32]>, KeyFail> {
    hello::secret_for(reason).map_err(|e| match e {
        hello::HelloError::Cancelled => KeyFail::Cancelled,
        e => KeyFail::Other(Fail::Hello(e).words().to_string()),
    })
}

/// Confirm for the item `item`. Offline the key of `root.json` is opened again; signed in, the server says
/// whether it is the account password, and only when it cannot tell, the password has to open the keybag.
pub fn confirm(
    s: &Shared,
    dir: &Path,
    bag: Option<&Keybag>,
    proof: Proof,
    item: Uuid,
) -> Result<Confirmed, KeyFail> {
    let failed = || KeyFail::Other("Beebeeb couldn't check that. Nothing was shown.".into());
    if lock(s).is_local() {
        let file = crate::flow::local::load_file(dir).ok_or_else(failed)?;
        let opened = match &proof {
            Proof::Password(pw) => LocalRoot::open_password(&file, pw),
            Proof::Platform(reason) => LocalRoot::open_secret(
                &file,
                crate::flow::local::LOCAL_PLATFORM,
                &*platform_secret(reason)?,
            ),
        }
        .map_err(guard_fail)?;
        let sess = lock(s);
        let root = sess.local_root().ok_or_else(failed)?;
        return entry_guard::confirm_with_master(root.master(), opened.master(), item)
            .map_err(guard_fail);
    }
    let bag = bag.ok_or_else(failed)?;
    let opened = match &proof {
        Proof::Password(pw) => {
            let sess = lock(s);
            match block_on(entry_guard::confirm_with_password(
                sess.auth(),
                None,
                pw,
                item,
                now_ms(),
            )) {
                Ok(c) => return Ok(c),
                Err(e) if server_cannot_tell(&e) => {}
                Err(e) => return Err(guard_fail(e)),
            }
            drop(sess);
            // After "Continue as" there is no password here to compare with.
            if !bag.has_password() {
                return Err(KeyFail::Other(format!(
                    "Your password can't be checked right now. Use {}.",
                    crate::platform::unlock_name()
                )));
            }
            bag.open_password(pw)
        }
        Proof::Platform(reason) => bag.open_hello(&*platform_secret(reason)?),
    };
    let (master, _token) = opened.map_err(|e| match e {
        KeyError::Wrong => KeyFail::Wrong,
        KeyError::Failed => failed(),
    })?;
    let sess = lock(s);
    let session_key = sess.auth().master_key().ok_or_else(failed)?;
    entry_guard::confirm_with_master(session_key, &master, item).map_err(guard_fail)
}

/// Confirm, then hand out the secrets of the stored entry.
pub fn reveal(
    s: &Shared,
    dir: &Path,
    bag: Option<&Keybag>,
    proof: Proof,
    vault: Uuid,
    item: Uuid,
) -> Result<KeyEntrySecrets, KeyFail> {
    let confirmed = confirm(s, dir, bag, proof, item)?;
    let stored = lock(s)
        .full_item(&vault, &item)
        .map_err(guard_fail)?
        .ok_or_else(|| KeyFail::Other("This item is no longer there.".into()))?;
    entry_guard::reveal(confirmed, &item, &stored).map_err(guard_fail)
}
