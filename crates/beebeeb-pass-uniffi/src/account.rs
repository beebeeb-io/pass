//! Sign-up, recovery, step-up, account deletion. Mirrors wasm `account.rs`.

use std::sync::{Arc, Mutex};

use beebeeb_pass::account::{self, SignUp};
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::password_copy;

use crate::driver::{HttpFetch, NativeDriver};
use crate::session::PassSession;
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

fn wrong_state() -> PassFfiError {
    PassFfiError::msg("wrong_state")
}

/// Sign-up in progress; the steps run in order (verify_email, accept_terms, phrase, confirm_words,
/// set_password, finish): the master key first, then the password. Errors carry core's code.
#[derive(uniffi::Object)]
pub struct PassSignUp {
    inner: Mutex<Option<SignUp<NativeDriver>>>,
    driver: NativeDriver,
}

impl PassSignUp {
    fn with<T>(&self, f: impl FnOnce(&mut SignUp<NativeDriver>) -> R<T>) -> R<T> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        f(g.as_mut().ok_or_else(wrong_state)?)
    }
}

#[uniffi::export]
impl PassSignUp {
    pub fn verify_email(&self, code: String) -> R<()> {
        self.with(|s| Ok(block_on(s.verify_email(&code))?))
    }

    /// Mails a new code.
    pub fn resend_code(&self) -> R<()> {
        self.with(|s| Ok(block_on(s.resend_code())?))
    }

    pub fn accept_terms(&self) -> R<()> {
        self.with(|s| {
            s.accept_terms();
            Ok(())
        })
    }

    pub fn code_length(&self) -> R<u32> {
        self.with(|s| Ok(s.code_length()))
    }

    pub fn min_length(&self) -> R<u32> {
        self.with(|s| Ok(s.min_length()))
    }

    pub fn set_password(&self, password: String) -> R<()> {
        self.with(|s| Ok(block_on(s.set_password(&password))?))
    }

    /// The 12 words of the master key, space separated; shown once. Available once the email is verified and
    /// the terms accepted, before the password.
    pub fn phrase(&self) -> R<String> {
        self.with(|s| {
            let words = s.phrase();
            if words.is_empty() {
                return Err(wrong_state());
            }
            Ok(words.join(" "))
        })
    }

    /// The 1-based word positions `confirm_words` asks for.
    pub fn challenge_positions(&self) -> R<Vec<u32>> {
        self.with(|s| {
            Ok(s.challenge_positions()
                .into_iter()
                .map(|p| p as u32)
                .collect())
        })
    }

    /// `words` are the answers in the order of `challenge_positions()`. Fails `wrong_words`.
    pub fn confirm_words(&self, words: Vec<String>) -> R<()> {
        self.with(|s| {
            let positions = s.challenge_positions();
            if positions.len() != words.len() {
                return Err(PassFfiError::msg("wrong_words"));
            }
            let answers: Vec<(usize, String)> = positions.into_iter().zip(words).collect();
            if s.confirm_words(&answers) {
                Ok(())
            } else {
                Err(PassFfiError::msg("wrong_words"))
            }
        })
    }

    /// The "I saved it" tick: replaces `confirm_words` (call `phrase` first).
    pub fn acknowledge_saved(&self) -> R<()> {
        self.with(|s| Ok(s.acknowledge_saved()?))
    }

    /// Creates the account; returns the signed-in, unlocked session. The sign-up is spent after this.
    pub fn finish(&self, device_name: String) -> R<Arc<PassSession>> {
        let su = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(wrong_state)?;
        let auth = block_on(su.finish(&device_name))?;
        Ok(PassSession::from_auth(auth, self.driver.clone()))
    }
}

#[uniffi::export]
pub fn sign_up_start(fetch: Arc<dyn HttpFetch>, email: String) -> R<Arc<PassSignUp>> {
    let driver = NativeDriver::new(fetch);
    let su = block_on(SignUp::start(driver.clone(), &email))?;
    Ok(Arc::new(PassSignUp {
        inner: Mutex::new(Some(su)),
        driver,
    }))
}

/// The recovery in progress: its driver and the phrase the user typed (to unlock afterwards).
static RECOVERING: Mutex<Option<(NativeDriver, zeroize::Zeroizing<String>)>> = Mutex::new(None);

#[uniffi::export]
pub fn recover_start(fetch: Arc<dyn HttpFetch>, email: String, phrase: String) -> R<()> {
    RECOVERING.lock().unwrap_or_else(|e| e.into_inner()).take();
    let driver = NativeDriver::new(fetch);
    block_on(account::recover_start(&driver, &email, &phrase))?;
    *RECOVERING.lock().unwrap_or_else(|e| e.into_inner()) =
        Some((driver, zeroize::Zeroizing::new(phrase)));
    Ok(())
}

/// Sets the new password; returns the signed-in, unlocked session. Fails `sign_in_required` when the
/// account has two-factor on (the password is changed; sign in normally).
#[uniffi::export]
pub fn recover_finish(new_password: String) -> R<Arc<PassSession>> {
    let (driver, phrase) = RECOVERING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(d, p)| (d.clone(), p.clone()))
        .ok_or_else(wrong_state)?;
    let finished = block_on(account::recover_finish(&driver, &new_password));
    // Success or failure, the phrase must not stay in memory.
    RECOVERING.lock().unwrap_or_else(|e| e.into_inner()).take();
    finished?;
    let mut auth = AuthSession::new(driver.clone());
    // The driver holds the new session token already.
    auth.assume_signed_in();
    auth.unlock_with_recovery_phrase(&phrase)?;
    Ok(PassSession::from_auth(auth, driver))
}

#[uniffi::export]
impl PassSession {
    /// Re-checks the password; returns a confirm token for destructive calls.
    pub fn step_up(&self, password: String) -> R<String> {
        let d = self.ga()?.driver.clone();
        Ok(block_on(account::step_up_with(&d, &password))?)
    }

    /// Asks the server to email the delete link, with a fresh token from `step_up` (single use) and, for an
    /// account with two-step sign-in, its authenticator or backup `code`. Nothing is deleted or signed out
    /// until the link is opened; returns when the link stops working (RFC 3339, empty when the server did
    /// not say). Refusals carry the server's code: `second_factor_required`, `invalid_totp_code`,
    /// `managed_by_apple`, `delete_subscription_active`, `delete_request_rate_limited`,
    /// `delete_already_scheduled`, `delete_email_failed`.
    pub fn request_account_delete(&self, confirm_token: String, code: Option<String>) -> R<String> {
        let d = self.ga()?.driver.clone();
        let sent = block_on(account::request_delete_with(
            &d,
            &confirm_token,
            code.as_deref(),
        ))?;
        Ok(sent.link_expires_at.unwrap_or_default())
    }

    /// After a password sign-in: opens the server's password copy with `password`, proves the key against the
    /// account and unlocks. `false` (nothing installed, still signed in): no copy, an older server, a copy that
    /// does not open or a key that is not the account's.
    pub fn open_password_copy(&self, password: String) -> R<bool> {
        let mut g = self.ga()?;
        Ok(block_on(password_copy::open_password_copy(
            &mut g.auth,
            &password,
        ))?)
    }

    /// For an unlocked session and the password just used: puts a current password copy on the server when it
    /// has none (a password step-up first). Nothing when the server has one or no such route.
    pub fn ensure_password_copy(&self, password: String) -> R<()> {
        let g = self.ga()?;
        Ok(block_on(password_copy::ensure_password_copy(
            &g.auth, &password,
        ))?)
    }

    /// This device's `sealed` blob for the open key under `password`. Errors when locked.
    pub fn seal_unlocked(&self, password: String) -> R<Vec<u8>> {
        let g = self.ga()?;
        Ok(password_copy::seal_unlocked(&g.auth, &password)?)
    }

    /// Changes the account password (core's flow, with the new copy in the same request). Returns this device's
    /// own `sealed` blob under the new password; the new session token stays inside.
    pub fn change_password(
        &self,
        current: String,
        next: String,
        sign_out_others: bool,
    ) -> R<Vec<u8>> {
        let mut g = self.ga()?;
        Ok(block_on(password_copy::change_password(
            &mut g.auth,
            &current,
            &next,
            sign_out_others,
        ))?)
    }

    /// Requests account deletion with the token `step_up` returned.
    pub fn delete_account(&self, confirm_token: String) -> R<()> {
        let d = self.ga()?.driver.clone();
        Ok(block_on(account::delete_account_with(&d, &confirm_token))?)
    }
}
