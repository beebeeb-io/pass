#![allow(dead_code, unused_variables, clippy::too_many_arguments)]
//! Account lifecycle: sign-up, recovery with the phrase, step-up, delete account (core `account_flows`).
use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

/// The six sign-up steps, driven one call at a time by the wasm `PassSignUp` class.
pub struct SignUp<D: HttpDriver> {
    driver: D,
    email: String,
}

impl<D: HttpDriver> SignUp<D> {
    /// Step 1: starts sign-up for `email` (sends the verification mail).
    pub async fn start(driver: D, email: &str) -> Result<Self, PassError> {
        todo!("pass-web-38")
    }
    pub async fn verify_email(&mut self, code: &str) -> Result<(), PassError> {
        todo!("pass-web-38")
    }
    pub fn accept_terms(&mut self) {
        todo!("pass-web-38")
    }
    /// Checks the password against zxcvbn and the breach range endpoint, then registers it (OPAQUE).
    pub async fn set_password(&mut self, password: &str) -> Result<(), PassError> {
        todo!("pass-web-38")
    }
    /// The 12 recovery words, shown once.
    pub fn phrase(&self) -> Vec<String> {
        todo!("pass-web-38")
    }
    /// The user re-typed the asked word positions; false = wrong words.
    pub fn confirm_words(&mut self, words: &[(usize, String)]) -> bool {
        todo!("pass-web-38")
    }
    /// Finishes: creates the account and signs in; returns the session.
    pub async fn finish(self, device_name: &str) -> Result<AuthSession<D>, PassError> {
        todo!("pass-web-38")
    }
}

/// Forgot password, step 1: proves the phrase for `email`.
pub async fn recover_start<D: HttpDriver>(driver: &D, email: &str, phrase: &str) -> Result<(), PassError> {
    todo!("pass-web-38")
}

/// Forgot password, step 2: sets the new password; the vault key is re-wrapped from the phrase.
pub async fn recover_finish<D: HttpDriver>(driver: &D, new_password: &str) -> Result<(), PassError> {
    todo!("pass-web-38")
}

/// Password step-up; returns the confirm token (delete account, export CSV, travel off).
pub async fn step_up<D: HttpDriver>(auth: &AuthSession<D>, password: &str) -> Result<String, PassError> {
    todo!("pass-web-38")
}

pub async fn delete_account<D: HttpDriver>(auth: &mut AuthSession<D>, confirm_token: &str) -> Result<(), PassError> {
    todo!("pass-web-38")
}
