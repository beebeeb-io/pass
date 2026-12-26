//! The plan state around an unlock or a sign-in: what is known about the account, and where the vaults come from.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::access::{PassAccess, PassState, open_export, pass_access};

use crate::net::{Net, block_on};

/// Known from here on, in memory and on disk. None: an older server, so full until it refuses.
pub fn remember_plan(net: &Net, dir: &Path, email: &str, access: Option<PassAccess>) {
    net.set_access(access.clone());
    crate::access::save(dir, email, access.as_ref());
}

/// What is known after a refusal; the date stays.
pub fn after_refusal(known: Option<PassAccess>, said: PassState) -> PassAccess {
    let state = known
        .as_ref()
        .map_or(PassState::Full, |a| a.state)
        .refused(said);
    PassAccess {
        state,
        sync_ends_at: known.and_then(|a| a.sync_ends_at),
    }
}

/// The note of a copy that opened because the server could not be read.
pub(super) const CANT_SYNC: &str =
    "Beebeeb can't sync right now. This is your last synced copy; changes can't be saved.";

/// The vaults handed to the window. `snap` None: the copy on this device opened and stays as it is.
pub(super) struct Loaded {
    pub vault: OpenVault,
    pub snap: Option<Snapshot>,
    pub note: Option<&'static str>,
}

/// The copy on this device, opened. None when there is none, it does not open or it holds no vault.
fn copy(sess: &mut Session, dir: &Path) -> Option<OpenVault> {
    let snap = Snapshot::load(dir)?;
    sess.load_offline(&snap).ok().map(|(vault, _)| vault)
}

/// The vaults for an unlock or a sign-in: from the server, else the copy. Only 401 and an error that is no answer
/// of the server come out.
pub(super) fn load_vault(sess: &mut Session, dir: &Path, email: &str) -> Result<Loaded, PassError> {
    let net = sess.auth().driver().clone();
    net.set_access(crate::access::load(dir, email));
    if net.pass_state() == Some(PassState::Offline) {
        // Offline: they may have paid since, and only the server knows. No list, no pull.
        match block_on(pass_access(&net)) {
            Ok(access) => remember_plan(&net, dir, email, access),
            Err(e) if is_unauthorized(&e) => return Err(e),
            Err(_) => {}
        }
        if net.pass_state() == Some(PassState::Offline) {
            let vault = copy(sess, dir).unwrap_or_else(OpenVault::nothing);
            return Ok(Loaded {
                vault,
                snap: None,
                note: None,
            });
        }
    }
    if net.pass_state() != Some(PassState::Full)
        && let Some(snap) = Snapshot::load(dir)
    {
        // Check the list against what is held, and pull only what changed. Full starts empty: pull everything once.
        let _ = sess.load_offline(&snap);
    }
    match sess.load_online() {
        Ok((vault, snap)) => Ok(Loaded {
            vault,
            snap: Some(snap),
            note: None,
        }),
        Err(e) => {
            let said = e.plan_refusal();
            if let Some(said) = said {
                remember_plan(&net, dir, email, Some(after_refusal(net.access(), said)));
            }
            if !matches!(&e, PassError::Transport(t) if t.keeps_copy()) {
                return Err(e);
            }
            let note = if is_offline(&e) {
                Some("You're offline. This is your last synced copy; changes can't be saved.")
            } else if said.is_some() {
                None
            } else {
                Some(CANT_SYNC)
            };
            match copy(sess, dir) {
                Some(vault) => Ok(Loaded {
                    vault,
                    snap: None,
                    note,
                }),
                None if net.pass_state() == Some(PassState::Offline) => Ok(Loaded {
                    vault: OpenVault::nothing(),
                    snap: None,
                    note,
                }),
                None => Err(e),
            }
        }
    }
}

/// Why reading with the account password failed: no network, a refused password, or what the rest says.
pub fn reads_fail(e: &PassError) -> Fail {
    if is_offline(e) {
        Fail::NoNetwork
    } else if matches!(e, PassError::Auth(c) if c == "invalid_credentials") {
        Fail::WrongPassword
    } else {
        super::travel::step_fail(e)
    }
}

/// Offline state: with the account password the server lets every device of the account read for an hour.
/// Gives the step-up token; an export takes the same one.
pub fn open_reads(s: &Shared, password: &str) -> Result<String, PassError> {
    let driver = lock(s).auth().driver().clone();
    let token = block_on(beebeeb_pass::account::step_up_with(&driver, password))?;
    block_on(open_export(&driver, &token))?;
    Ok(token)
}

/// Offline state without a copy on this device: read every vault from the server and keep the copy.
pub fn get_copy(s: &Shared, dir: &Path, password: &str) -> Result<OpenVault, Fail> {
    open_reads(s, password).map_err(|e| reads_fail(&e))?;
    let mut sess = lock(s);
    let (vault, snap) = sess.load_from_start().map_err(|e| reads_fail(&e))?;
    snap.save(dir).map_err(|_| Fail::Disk)?;
    Ok(vault)
}
