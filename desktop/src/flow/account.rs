//! The account jobs: devices and sessions, and the emailed link that starts deleting the account.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::account::{DeleteOptions, plan_state, request_delete_named, step_up_with};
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

/// Why no delete link was sent. Every sentence is about the request only: nothing is ever deleted here.
#[derive(Debug, PartialEq, Eq)]
pub enum NoDelete {
    WrongPassword,
    /// Two-factor authentication is on: ask the code, then try again.
    NeedsCode,
    WrongCode,
    /// Apple bills the plan and the person has not said yet that they know it goes on: they may, with the same token.
    StoreRenewal,
    /// Google Play bills the plan and the person has not said yet that they know it goes on: they may, with the same token.
    StoreRenewalGoogle,
    /// The token of that answer is too old by now: the password again.
    AskAgain,
    /// A subscription Apple bills; it is cancelled with Apple.
    AppleSubscription,
    /// A subscription Google Play bills; it is cancelled with Google Play.
    GoogleSubscription,
    /// A subscription billed on the web.
    Subscription,
    JustSent,
    Scheduled,
    MailFailed,
    TooMany,
    NoNetwork,
    Expired,
    Failed,
}

impl NoDelete {
    pub fn words(&self) -> &'static str {
        match self {
            NoDelete::WrongPassword => "That password isn't right. Nothing was deleted.",
            NoDelete::NeedsCode => "Enter the code from your authenticator app, or a backup code.",
            NoDelete::WrongCode => "That code isn't right. Nothing was deleted.",
            NoDelete::StoreRenewal => {
                "Your plan is paid through Apple. Deleting your account doesn't stop it: only you can, in your App Store subscriptions. Until you do, Apple keeps charging you."
            }
            NoDelete::StoreRenewalGoogle => {
                "Your plan is paid through Google Play. Deleting your account doesn't stop it: only you can, in your Google Play subscriptions. Until you do, Google keeps charging you."
            }
            NoDelete::AskAgain => "Enter your password again. Nothing was deleted.",
            NoDelete::AppleSubscription => {
                "Your plan is billed by Apple. Cancel it in your App Store subscriptions, then come back here. Nothing was deleted."
            }
            NoDelete::GoogleSubscription => {
                "Your plan is billed by Google Play. Cancel it in your Google Play subscriptions, then come back here. Nothing was deleted."
            }
            NoDelete::Subscription => {
                "Your plan is managed on the web. Sign in on the web to cancel it, then come back here. Nothing was deleted."
            }
            NoDelete::JustSent => {
                "We sent a link less than a minute ago. Check your email, or try again in a minute."
            }
            NoDelete::Scheduled => {
                "This account is already scheduled for deletion. Use the link in your email to cancel it."
            }
            NoDelete::MailFailed => {
                "The email could not be sent. Nothing was deleted. Try again later."
            }
            NoDelete::TooMany => "Too many attempts. Nothing was deleted. Try again later.",
            NoDelete::NoNetwork => {
                "Beebeeb can't be reached. Nothing was deleted. Check your connection."
            }
            NoDelete::Expired => Fail::Expired.words(),
            NoDelete::Failed => "That didn't work. Nothing was deleted. Try again later.",
        }
    }

    /// The words after a try with a backup code. The server spends the code before anything else, so it may be gone
    /// although the request failed.
    pub fn words_after_backup(&self) -> &'static str {
        match self {
            NoDelete::MailFailed => {
                "The email could not be sent. Nothing was deleted. Your backup code may be used up now, so use another one."
            }
            NoDelete::NoNetwork => {
                "Beebeeb can't be reached. Nothing was deleted. Check your connection. Your backup code may be used up now, so use another one."
            }
            NoDelete::Failed => {
                "That didn't work. Nothing was deleted. Your backup code may be used up now, so use another one."
            }
            r => r.words(),
        }
    }

    fn from_error(e: &PassError) -> Self {
        match e {
            _ if is_offline(e) => NoDelete::NoNetwork,
            _ if is_unauthorized(e) => NoDelete::Expired,
            PassError::Transport(TransportError::Http { status: 429, .. }) => NoDelete::TooMany,
            PassError::Transport(TransportError::Http { status: 403, body })
                if body.contains("confirmation_required") =>
            {
                NoDelete::AskAgain
            }
            PassError::Auth(code) => match code.as_str() {
                "invalid_credentials" => NoDelete::WrongPassword,
                "second_factor_required" => NoDelete::NeedsCode,
                "invalid_totp_code" => NoDelete::WrongCode,
                "store_renewal_unconfirmed" => NoDelete::StoreRenewal,
                "store_renewal_unconfirmed_google" => NoDelete::StoreRenewalGoogle,
                "managed_by_apple" => NoDelete::AppleSubscription,
                "managed_by_google" => NoDelete::GoogleSubscription,
                "delete_subscription_active" => NoDelete::Subscription,
                "delete_request_rate_limited" => NoDelete::JustSent,
                "delete_already_scheduled" => NoDelete::Scheduled,
                "delete_email_failed" => NoDelete::MailFailed,
                "rate_limited" => NoDelete::TooMany,
                _ => NoDelete::Failed,
            },
            _ => NoDelete::Failed,
        }
    }
}

/// What goes with a request for the delete link, beside the password.
#[derive(Default)]
pub struct DeleteTry {
    pub code: Option<Zeroizing<String>>,
    /// The person knows that Apple keeps charging for the plan, and goes on.
    pub store_renewal_known: bool,
    /// The confirm token of the try that ended in `NoDelete::StoreRenewal`: it was not used.
    pub token: Option<Zeroizing<String>>,
}

/// Ask the server to email the delete link. Nothing is deleted or signed out: that starts only once the link is
/// opened. The confirm token is single use (the server spends it before it looks at anything else, so also when
/// it answers "I need the code"), so every try makes a fresh one with the password. Only `NoDelete::StoreRenewal`
/// and `NoDelete::StoreRenewalGoogle` come
/// before that: its token goes into `ask.token` and is good for the try after it.
pub fn request_delete(s: &Shared, password: &str, ask: &mut DeleteTry) -> Result<(), NoDelete> {
    let sess = lock(s);
    let driver = sess.auth().driver();
    // The plan comes first: it alone tells an ended session from a wrong password (the step-up answers both the same).
    match block_on(plan_state(driver)) {
        Err(e) if is_unauthorized(&e) => return Err(NoDelete::Expired),
        // Without a network the next requests would only make the person wait longer for the same answer.
        Err(e) if is_offline(&e) => return Err(NoDelete::NoNetwork),
        _ => {}
    }
    let token = match ask.token.take() {
        Some(token) => token,
        None => Zeroizing::new(
            block_on(step_up_with(driver, password)).map_err(|e| NoDelete::from_error(&e))?,
        ),
    };
    let options = DeleteOptions {
        code: ask.code.as_ref().map(|c| c.as_str()),
        store_renewal_known: ask.store_renewal_known,
    };
    let sent = block_on(request_delete_named(driver, &token, options));
    let result = sent.map(|_| ()).map_err(|e| NoDelete::from_error(&e));
    if matches!(result, Err(NoDelete::StoreRenewal | NoDelete::StoreRenewalGoogle)) {
        ask.token = Some(token);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_store_codes_become_their_own_step() {
        assert_eq!(
            NoDelete::from_error(&PassError::Auth("store_renewal_unconfirmed_google".into())),
            NoDelete::StoreRenewalGoogle
        );
        assert_eq!(
            NoDelete::from_error(&PassError::Auth("managed_by_google".into())),
            NoDelete::GoogleSubscription
        );
        assert_eq!(
            NoDelete::from_error(&PassError::Auth("store_renewal_unconfirmed".into())),
            NoDelete::StoreRenewal
        );
        assert_eq!(
            NoDelete::from_error(&PassError::Auth("managed_by_apple".into())),
            NoDelete::AppleSubscription
        );
    }
}
