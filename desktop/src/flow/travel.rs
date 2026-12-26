//! The travel jobs: read the mode and the vaults, turn it on, turn it off (password asked again), mark a vault
//! travel-safe. Every call is `beebeeb_pass::travel`; the step-up is `account::step_up_with`.

use std::collections::HashSet;

use beebeeb_pass::access::PassState;
use beebeeb_pass::account::step_up_with;
use beebeeb_pass::api::{PassTransport, Role};
use beebeeb_pass::travel::{travel_set, travel_state, vault_travel_safe};

use crate::net::block_on;

use super::*;

/// What the screen shows: the mode and the vaults this account owns or is in.
pub struct TravelInfo {
    pub on: bool,
    pub vaults: Vec<(Uuid, String, Role)>,
    /// The ones marked safe for travel. `None`: an older server does not say.
    pub safe: Option<HashSet<Uuid>>,
}

/// A 404 on the settings route means the server is too old for travel mode. That is an error (the screen keeps
/// its last known mode and shows the problem), never "travel is off".
pub fn load(s: &Shared) -> Result<TravelInfo, Fail> {
    load_in(&mut lock(s))
}

fn load_in(sess: &mut Session) -> Result<TravelInfo, Fail> {
    let on = sess
        .with_parts(|auth, _| block_on(travel_state(auth)))
        .map_err(|e| fail(&e))?;
    let (vaults, safe) = sess
        .with_parts(|_, client| {
            let list = block_on(client.transport().list_vaults()).map_err(PassError::Transport)?;
            let told = list.vaults.iter().any(|r| r.travel_safe.is_some());
            let safe = told.then(|| {
                let marked = list.vaults.iter().filter(|r| r.travel_safe == Some(true));
                marked.map(|r| r.id).collect::<HashSet<_>>()
            });
            let vaults = list
                .vaults
                .iter()
                .map(|r| {
                    let name = client
                        .open_vault_meta(&r.id, &r.encrypted_meta)
                        .map_or_else(|_| "Vault".to_string(), |m| m.name);
                    (r.id, name, r.role)
                })
                .collect();
            Ok::<_, PassError>((vaults, safe))
        })
        .map_err(|e| fail(&e))?;
    Ok(TravelInfo { on, vaults, safe })
}

/// What is shown once vaults left because travel mode is on, and the offline copy without them.
pub struct Left {
    pub vault: OpenVault,
    pub snap: Snapshot,
}

/// `load`, and when travel mode is on while vaults it hides are still held here (another device turned it on): forget
/// those, as `hide_after_on` does. When the vaults can't be read again everything stays as it was and that is the error.
/// Not while the plan is offline: then nothing of the copy on this device goes away.
pub fn follow(s: &Shared, open: Option<Uuid>) -> Result<(TravelInfo, Option<Left>), Fail> {
    let mut sess = lock(s);
    let info = load_in(&mut sess)?;
    let hides = info.on
        && sess.pass_state() != Some(PassState::Offline)
        && sess.with_parts(|_, c| {
            let listed = |id: &Uuid| info.vaults.iter().any(|(v, ..)| v == id);
            c.vault_rows().iter().any(|r| !listed(&r.id))
        });
    if !hides {
        return Ok((info, None));
    }
    let (first, snap) = sess.load_from_start().map_err(|e| fail(&e))?;
    let vault = open
        .and_then(|id| sess.view_vault(&id).ok())
        .unwrap_or(first);
    Ok((info, Some(Left { vault, snap })))
}

/// Turn travel mode on, or off after the password step-up. A wrong password is `Fail::WrongPassword`.
pub fn set_mode(s: &Shared, on: bool, password: Option<Zeroizing<String>>) -> Result<(), Fail> {
    let mut sess = lock(s);
    sess.with_parts(|auth, _| {
        let token = match (&password, on) {
            (Some(pw), false) => {
                Some(block_on(step_up_with(auth.driver(), pw)).map_err(|e| step_fail(&e))?)
            }
            (None, false) => return Err(Fail::WrongPassword),
            _ => None,
        };
        block_on(travel_set(auth, on, token.as_deref())).map_err(|e| fail_write(&e))
    })
}

/// Travel mode just went on: the hidden vaults must leave the screen, the memory and the disk. The session
/// forgets every vault it holds, reads the list again (the server now hides them), and the offline copy is
/// rewritten from that, or erased when it cannot be. When the reload fails the session is locked and the copy
/// erased, so nothing hidden stays behind. The open vault stays open when it is still there; the shown vault is an empty
/// state when none is visible.
pub fn hide_after_on(s: &Shared, dir: &Path, open: Option<Uuid>) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    sess.forget_vaults();
    match sess.load_online() {
        Ok((vault, snap)) => {
            if snap.save(dir).is_err() {
                Snapshot::erase(dir);
            }
            Ok(open
                .and_then(|id| sess.view_vault(&id).ok())
                .unwrap_or(vault))
        }
        Err(e) => {
            sess.lock();
            Snapshot::erase(dir);
            Err(fail(&e))
        }
    }
}

pub(super) fn step_fail(e: &PassError) -> Fail {
    match e {
        PassError::Auth(_) | PassError::Format(_) => Fail::WrongPassword,
        _ if format!("{e:?}").contains("invalid_credentials") => Fail::WrongPassword,
        _ => fail_write(e),
    }
}

pub fn set_safe(s: &Shared, vault: Uuid, safe: bool) -> Result<(), Fail> {
    lock(s)
        .with_parts(|auth, _| block_on(vault_travel_safe(auth, &vault, safe)))
        .map_err(|e| fail_write(&e))
}

/// The line under a vault in the safe list.
pub fn safe_words(safe: bool) -> &'static str {
    if safe {
        "Stays on this device"
    } else {
        "Removed while travelling"
    }
}

/// How many vaults of the list `before` are not in the list `now`. None when `now` has one that `before` did not have:
/// then `before` was not the whole list.
pub fn hidden_since(before: &[Uuid], now: &[Uuid]) -> Option<usize> {
    now.iter()
        .all(|v| before.contains(v))
        .then(|| before.iter().filter(|v| !now.contains(v)).count())
}

/// `hidden` is None when the number is not known.
pub fn banner_words(hidden: Option<usize>) -> String {
    let Some(hidden) = hidden else {
        return "Vaults you didn't mark as safe are removed from this device until you turn Travel mode off. They aren't deleted."
            .to_string();
    };
    match hidden {
        0 => "No vault is removed from this device. Mark a vault as safe for travel to keep it."
            .to_string(),
        1 => "1 vault is removed from this device until you turn it off. It isn't deleted."
            .to_string(),
        n => format!(
            "{n} vaults are removed from this device until you turn it off. They aren't deleted."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fake::Server;
    use crate::net::{Backend, Net};
    use crate::session::Session;
    use beebeeb_core::recovery::{generate_recovery_phrase, recover_from_phrase};
    use beebeeb_pass::error::TransportError;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// The fake server plus the travel routes: with travel on, the vault list is empty (no vault is safe).
    #[derive(Clone)]
    struct Travelling(Server, Arc<AtomicBool>);

    impl Backend for Travelling {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            let on = self.1.load(Ordering::SeqCst);
            match (method, path) {
                ("GET", "/v1/pass/settings") => Ok((200, format!("{{\"travel_mode\":{on}}}"))),
                ("PUT", "/v1/pass/settings/travel") => {
                    self.1
                        .store(body.unwrap().contains("true"), Ordering::SeqCst);
                    Ok((200, "{}".into()))
                }
                ("GET", "/v1/pass/vaults") if on => Ok((200, "{\"vaults\":[]}".into())),
                _ => self.0.call(method, path, body),
            }
        }
        fn set_token(&self, t: Option<&str>) {
            self.0.set_token(t);
        }
    }

    #[test]
    fn travel_on_leaves_no_hidden_vault_in_the_copy_and_creates_none() {
        let server = Server::default();
        let flag = Arc::new(AtomicBool::new(false));
        let mut sess = Session::new(Net::new(Travelling(server.clone(), flag.clone())));
        sess.adopt_session("tok-1");
        let (phrase, _) = generate_recovery_phrase().unwrap();
        sess.unlock(&recover_from_phrase(&phrase).unwrap()).unwrap();
        let (vault, snap) = sess.load_online().unwrap();
        assert_eq!(vault.name, "Personal");
        let dir = std::env::temp_dir().join(format!("bbpass-travel-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        snap.save(&dir).unwrap();
        let before = server.stored_text();
        assert!(
            String::from_utf8_lossy(&std::fs::read(dir.join("cache.json")).unwrap())
                .contains(&vault.vault_id.to_string())
        );

        let shared: Shared = Arc::new(Mutex::new(sess));
        set_mode(&shared, true, None).unwrap();
        let shown = hide_after_on(&shared, &dir, None).unwrap();

        assert!(
            shown.items.is_empty() && shown.vault_id.is_nil(),
            "an empty state, not the hidden vault"
        );
        let disk =
            String::from_utf8_lossy(&std::fs::read(dir.join("cache.json")).unwrap()).to_string();
        assert!(
            !disk.contains(&vault.vault_id.to_string()),
            "the hidden vault left the copy on disk"
        );
        assert_eq!(
            server.stored_text(),
            before,
            "no vault was created while travel is on"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A server without the settings route answers 404 there.
    struct OldServer(Server);

    impl Backend for OldServer {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            match path {
                "/v1/pass/settings" => Ok((404, "{}".into())),
                _ => self.0.call(method, path, body),
            }
        }
        fn set_token(&self, t: Option<&str>) {
            self.0.set_token(t);
        }
    }

    #[test]
    fn a_404_on_travel_settings_is_an_error_not_travel_off() {
        let mut sess = Session::new(Net::new(OldServer(Server::default())));
        sess.adopt_session("tok-1");
        let (phrase, _) = generate_recovery_phrase().unwrap();
        sess.unlock(&recover_from_phrase(&phrase).unwrap()).unwrap();
        let shared: Shared = Arc::new(Mutex::new(sess));
        assert!(
            matches!(load(&shared), Err(Fail::Failed | Fail::NoPassApi)),
            "404 must not read as travel off"
        );
    }

    #[test]
    fn hidden_since_counts_what_left_the_list() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(hidden_since(&[a, b, c], &[a]), Some(2));
        assert_eq!(hidden_since(&[a], &[a]), Some(0));
        assert_eq!(hidden_since(&[a], &[a, b]), None);
    }

    #[test]
    fn banner_is_plural_aware() {
        assert!(banner_words(Some(2)).starts_with("2 vaults are removed"));
        assert!(banner_words(Some(1)).starts_with("1 vault is removed"));
        assert!(banner_words(Some(0)).starts_with("No vault"));
        assert_eq!(
            banner_words(None),
            "Vaults you didn't mark as safe are removed from this device until you turn Travel mode off. They aren't deleted."
        );
    }

    #[test]
    fn safe_words_say_what_happens() {
        assert_eq!(safe_words(true), "Stays on this device");
        assert_eq!(safe_words(false), "Removed while travelling");
    }
}

/// Travel mode went off: read every vault again and keep the open one on screen. In the offline state the
/// server allows it for an hour after this.
pub fn show_after_off(s: &Shared, dir: &Path, open: Option<Uuid>) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    let (first, snap) = sess.load_from_start().map_err(|e| fail(&e))?;
    let _ = snap.save(dir);
    Ok(open
        .and_then(|id| sess.view_vault(&id).ok())
        .unwrap_or(first))
}
