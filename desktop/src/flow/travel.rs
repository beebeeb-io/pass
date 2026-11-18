//! The travel jobs: read the mode and the vaults, turn it on, turn it off (password asked again), mark a vault
//! travel-safe. Every call is `beebeeb_pass::travel`; the step-up is `account::step_up_with`.

use beebeeb_pass::account::step_up_with;
use beebeeb_pass::api::{PassTransport, Role};
use beebeeb_pass::travel::{travel_set, travel_state, vault_travel_safe};

use crate::net::block_on;

use super::*;

/// What the screen shows: the mode and the vaults this account owns or is in.
pub struct TravelInfo {
    pub on: bool,
    pub vaults: Vec<(Uuid, String, Role)>,
}

pub fn load(s: &Shared) -> Result<TravelInfo, Fail> {
    let mut sess = lock(s);
    let on = sess.with_parts(|auth, _| block_on(travel_state(auth))).map_err(|e| fail(&e))?;
    let vaults = sess
        .with_parts(|_, client| {
            let list = block_on(client.transport().list_vaults()).map_err(PassError::Transport)?;
            Ok::<_, PassError>(
                list.vaults
                    .iter()
                    .map(|r| {
                        let name = client.open_vault_meta(&r.id, &r.encrypted_meta).map_or_else(|_| "Vault".to_string(), |m| m.name);
                        (r.id, name, r.role)
                    })
                    .collect(),
            )
        })
        .map_err(|e| fail(&e))?;
    Ok(TravelInfo { on, vaults })
}

/// Turn travel mode on, or off after the password step-up. A wrong password is `Fail::WrongPassword`.
pub fn set_mode(s: &Shared, on: bool, password: Option<Zeroizing<String>>) -> Result<(), Fail> {
    let mut sess = lock(s);
    sess.with_parts(|auth, _| {
        let token = match (&password, on) {
            (Some(pw), false) => Some(block_on(step_up_with(auth.driver(), pw)).map_err(|e| step_fail(&e))?),
            (None, false) => return Err(Fail::WrongPassword),
            _ => None,
        };
        block_on(travel_set(auth, on, token.as_deref())).map_err(|e| fail_write(&e))
    })
}

fn step_fail(e: &PassError) -> Fail {
    match e {
        PassError::Auth(_) | PassError::Format(_) => Fail::WrongPassword,
        _ if format!("{e:?}").contains("invalid_credentials") => Fail::WrongPassword,
        _ => fail_write(e),
    }
}

pub fn set_safe(s: &Shared, vault: Uuid, safe: bool) -> Result<(), Fail> {
    lock(s).with_parts(|auth, _| block_on(vault_travel_safe(auth, &vault, safe))).map_err(|e| fail_write(&e))
}

/// The line under a vault in the safe list.
pub fn safe_words(safe: bool) -> &'static str {
    if safe { "Stays on this device" } else { "Removed while travelling" }
}

/// How many vaults travel mode takes off the device, given the ones marked safe.
pub fn hidden_count(vault_ids: &[Uuid], safe: &std::collections::HashSet<Uuid>) -> usize {
    vault_ids.iter().filter(|v| !safe.contains(v)).count()
}

pub fn banner_words(hidden: usize) -> String {
    match hidden {
        0 => "No vault is removed from this device. Mark a vault as safe for travel to keep it.".to_string(),
        1 => "1 vault is removed from this device until you turn it off. It isn't deleted.".to_string(),
        n => format!("{n} vaults are removed from this device until you turn it off. They aren't deleted."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_count_skips_the_safe_vaults() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let safe = [a].into_iter().collect();
        assert_eq!(hidden_count(&[a, b, c], &safe), 2);
        assert_eq!(hidden_count(&[a], &safe), 0);
        assert_eq!(hidden_count(&[], &safe), 0);
    }

    #[test]
    fn banner_is_plural_aware() {
        assert!(banner_words(2).starts_with("2 vaults are removed"));
        assert!(banner_words(1).starts_with("1 vault is removed"));
        assert!(banner_words(0).starts_with("No vault"));
    }

    #[test]
    fn safe_words_say_what_happens() {
        assert_eq!(safe_words(true), "Stays on this device");
        assert_eq!(safe_words(false), "Removed while travelling");
    }
}
