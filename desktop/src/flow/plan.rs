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
    // Start from the copy: the pull then only brings what changed since. A copy that does not open is as good as none.
    let held = Snapshot::load(dir).is_some_and(|snap| {
        let opens = sess.load_offline(&snap).is_ok();
        if !opens {
            sess.forget_vaults();
        }
        opens
    });
    let read = from_server(sess, held);
    answered(sess, dir, email, read)
}

/// The copy on this device, opened at once while the server is asked. None when the plan is Offline, there is no
/// copy, or it does not open (then its vaults are forgotten).
pub fn copy_first(sess: &mut Session, dir: &Path, email: &str) -> Option<OpenVault> {
    let net = sess.auth().driver().clone();
    net.set_access(crate::access::load(dir, email));
    if net.pass_state() == Some(PassState::Offline) {
        return None;
    }
    let snap = Snapshot::load(dir)?;
    match sess.open_copy(&snap) {
        Ok(vault) => Some(vault),
        Err(_) => {
            sess.forget_vaults();
            None
        }
    }
}

/// The server's answer to the copy shown first: `Same`/`New` were applied beside the copy already; `Away` is the
/// error `from_server` would have given; `LongWay` reads the list again. `Over` (the session was locked) is an error
/// that is not shown.
pub(super) fn after_copy(
    sess: &mut Session,
    dir: &Path,
    email: &str,
    read: Read,
) -> Result<Loaded, PassError> {
    match read {
        Read::Same | Read::New => {
            let (vault, snap) = sess.current(true)?;
            answered(sess, dir, email, Ok((vault, snap)))
        }
        Read::Away(e) => answered(sess, dir, email, Err(e)),
        Read::LongWay => {
            let read = from_server(sess, true);
            answered(sess, dir, email, read)
        }
        Read::Over => Err(PassError::Auth("locked".into())),
    }
}

/// `load_online`; when the copy is held and the answer can't be put onto it, once more from nothing.
fn from_server(sess: &mut Session, held: bool) -> Result<(OpenVault, Snapshot), PassError> {
    let net = sess.auth().driver().clone();
    let mut read = sess.load_online();
    if held
        && net.pass_state() == Some(PassState::Full)
        && read
            .as_ref()
            .is_err_and(|e| !matches!(e, PassError::Transport(_)) && e.plan_refusal().is_none())
    {
        read = sess.load_from_start();
    }
    read
}

/// What the server's read means: the vaults, or the copy when the server is away (with its line).
fn answered(
    sess: &mut Session,
    dir: &Path,
    email: &str,
    read: Result<(OpenVault, Snapshot), PassError>,
) -> Result<Loaded, PassError> {
    let net = sess.auth().driver().clone();
    match read {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Backend, fake};
    use beebeeb_core::kdf::MasterKey;
    use beebeeb_pass::envelope::{VaultKey, wrap_vault_key};
    use beebeeb_pass::model::{ItemType, VaultMeta};

    const EMAIL: &str = "a@b.c";

    /// The fake Pass server, and every path that was asked of it.
    #[derive(Clone, Default)]
    struct Paths {
        inner: fake::Server,
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl Backend for Paths {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            self.seen.lock().unwrap().push(path.to_string());
            self.inner.call(method, path, body)
        }

        fn set_token(&self, token: Option<&str>) {
            self.inner.set_token(token);
        }
    }

    fn session(paths: &Paths) -> Session {
        let mut sess = Session::new(Net::new(paths.clone()));
        sess.adopt_session("tok");
        sess.unlock(&MasterKey::from_bytes([7; 32])).unwrap();
        sess
    }

    /// A paid account with one note, and its copy in a folder of its own. What was asked until here is forgotten.
    fn with_copy(tag: &str) -> (Paths, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("bbpass-{tag}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::access::save(
            &dir,
            EMAIL,
            Some(&PassAccess {
                state: PassState::Full,
                sync_ends_at: None,
            }),
        );
        let paths = Paths::default();
        let mut sess = session(&paths);
        let vault = load_vault(&mut sess, &dir, EMAIL).unwrap().vault.vault_id;
        sess.put(&vault, Uuid::new_v4(), Item::new(ItemType::Note, "one", 1))
            .unwrap();
        sess.current(true).unwrap().1.save(&dir).unwrap();
        paths.seen.lock().unwrap().clear();
        (paths, dir)
    }

    fn titles(vault: &OpenVault) -> Vec<&str> {
        vault.items.iter().map(|(_, i)| i.title.as_str()).collect()
    }

    #[test]
    fn an_unlock_fetches_only_what_changed_since_the_copy() {
        let (paths, dir) = with_copy("plan-since");
        let loaded = load_vault(&mut session(&paths), &dir, EMAIL).unwrap();
        assert_eq!(titles(&loaded.vault), ["one"]);
        let seen = paths.seen.lock().unwrap().clone();
        let pulls: Vec<&String> = seen.iter().filter(|p| p.contains("items?since=")).collect();
        assert!(!pulls.is_empty(), "{seen:?}");
        assert!(pulls.iter().all(|p| !p.ends_with("since=0")), "{pulls:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_that_does_not_open_is_fetched_again() {
        let (paths, dir) = with_copy("plan-broken");
        std::fs::write(dir.join("cache.json"), b"{}").unwrap();
        let loaded = load_vault(&mut session(&paths), &dir, EMAIL).unwrap();
        assert_eq!(titles(&loaded.vault), ["one"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "Go offline" on another computer deletes the vault, "Turn on sync" there makes it again: the same id, a new key, and
    /// its changes counted from the start.
    #[test]
    fn a_vault_that_was_made_again_does_not_keep_the_items_of_the_old_one() {
        let (paths, dir) = with_copy("plan-again");
        let id = load_vault(&mut session(&paths), &dir, EMAIL)
            .unwrap()
            .vault
            .vault_id;
        let again = Paths::default();
        let sess = session(&again);
        let mut other = sess.account_client();
        let key = VaultKey::generate();
        let wrapped = wrap_vault_key(sess.root().unwrap(), &id, &key).unwrap();
        let meta = VaultMeta {
            name: "Personal".into(),
            icon: String::new(),
            color: String::new(),
        };
        block_on(other.create_vault(id, key, &wrapped, &meta)).unwrap();
        block_on(other.save_item(&id, &Uuid::new_v4(), Item::new(ItemType::Note, "two", 1)))
            .unwrap();
        let loaded = load_vault(&mut session(&again), &dir, EMAIL).unwrap();
        assert_eq!(loaded.vault.vault_id, id);
        assert_eq!(titles(&loaded.vault), ["two"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
