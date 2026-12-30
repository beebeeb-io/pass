//! What Pass leaves for our other apps on the same iPhone or Mac: who is signed in, and what opens the account there.
//! The host puts it in the shared keychain; `continue_as` is the other side.

use beebeeb_pass::devices::sessions;
use beebeeb_pass::share::own_identity;

use crate::session::PassSession;
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// The account of this session, its token, and the master key sealed for this account beside the secret that opens the
/// seal. No `Debug`: nothing of it belongs in a print.
#[derive(uniffi::Record)]
pub struct SharedCard {
    pub user_id: String,
    pub email: String,
    pub token: String,
    pub seal: Vec<u8>,
    pub secret: Vec<u8>,
}

#[uniffi::export]
impl PassSession {
    /// The card of an open session of an account, with a fresh secret every time. Fails with `needs_account` (an offline
    /// vault), `signed_out` or `locked`.
    pub fn shared_card(&self) -> R<SharedCard> {
        let g = self.ga()?;
        if !g.auth.is_signed_in() {
            return Err(PassFfiError::msg("signed_out"));
        }
        let locked = || PassFfiError::msg("locked");
        let master = g.auth.master_key().ok_or_else(locked)?;
        let token = g.auth.session_token().ok_or_else(locked)?;
        let (user_id, email) = block_on(own_identity(&g.auth))?;
        if user_id.is_empty() || email.is_empty() {
            return Err(PassFfiError::msg("me: no account"));
        }
        let (secret, seal) =
            beebeeb_continue::seal(master, &user_id).map_err(PassFfiError::msg)?;
        Ok(SharedCard {
            token: token.to_string(),
            secret: secret.to_vec(),
            user_id,
            email,
            seal,
        })
    }

    /// The id of this session in the account's list of devices. `None` when it is not open, or the list did not come.
    pub fn shared_card_session(&self) -> Option<String> {
        let g = self.ga().ok()?;
        g.auth.master_key()?;
        let own = block_on(sessions(&g.auth)).ok()?;
        own.into_iter().find(|s| s.current).map(|s| s.id)
    }
}
