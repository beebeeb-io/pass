//! The account jobs: devices and sessions, and the password step-up that guards deleting the account.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::account::step_up_with;
use beebeeb_pass::devices::{self, SessionInfo};

use crate::net::block_on;

/// The signed-in devices, newest activity first.
pub fn list_sessions(s: &Shared) -> Result<Vec<SessionInfo>, Fail> {
    let sess = lock(s);
    let mut list = block_on(devices::sessions(sess.auth())).map_err(|e| fail(&e))?;
    list.sort_by(|a, b| {
        b.current
            .cmp(&a.current)
            .then(b.last_seen_at.cmp(&a.last_seen_at))
    });
    Ok(list)
}

/// Sign one other device out, then give back the fresh list.
pub fn revoke_one(s: &Shared, id: &str) -> Result<Vec<SessionInfo>, Fail> {
    block_on(devices::revoke_session(lock(s).auth(), id)).map_err(|e| fail_write(&e))?;
    list_sessions(s)
}

/// "Sign out everywhere else".
pub fn revoke_others(s: &Shared) -> Result<Vec<SessionInfo>, Fail> {
    block_on(devices::revoke_others(lock(s).auth())).map_err(|e| fail_write(&e))?;
    list_sessions(s)
}

/// "Sign out of all Beebeeb apps": the server ends every session; the caller then forgets this device.
pub fn revoke_everywhere(s: &Shared) -> Result<(), Fail> {
    block_on(devices::revoke_all(lock(s).auth())).map_err(|e| fail_write(&e))
}

/// The "Confirm it's you" step of deleting the account. A wrong password is `WrongPassword`.
/// The delete call itself is not in the crate yet (`account::delete_account` is NOT WIRED: no header channel
/// for `X-Confirm-Token`), so even a right password ends in `Fail::Unavailable` and nothing is deleted.
pub fn confirm_delete(s: &Shared, password: Zeroizing<String>) -> Result<(), Fail> {
    let sess = lock(s);
    match block_on(step_up_with(sess.auth().driver(), &password)) {
        Ok(_token) => Err(Fail::Unavailable),
        Err(PassError::Auth(code)) if code.contains("invalid_credentials") => {
            Err(Fail::WrongPassword)
        }
        Err(e) => Err(fail_write(&e)),
    }
}
