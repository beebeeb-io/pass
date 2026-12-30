//! Sign-up, recovery, step-up, account deletion (task 38). Thin exports over `beebeeb_pass::account`.
//!
//! The free functions take the host `fetch` callback (see [`crate::driver`]) as the last argument, like
//! `PassSession.signedOut`: there is no other way to reach the API before a session exists.

use std::cell::RefCell;

use beebeeb_pass::account::{self, SignUp};
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::password_copy;
use beebeeb_pass::{PassError, TransportError};
use js_sys::{Function, Object, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;

use crate::driver::FetchDriver;
use crate::session::{PassSession, err, pe};

/// Sign-up in progress; the steps run in order (verifyEmail, acceptTerms, phrase, acknowledgeSaved,
/// setPassword, finish): the master key first, then the password. Errors carry core's code (`wrong_code`, `password_breached`, ...).
#[wasm_bindgen]
pub struct PassSignUp {
    inner: Option<SignUp<FetchDriver>>,
    driver: FetchDriver,
}

impl PassSignUp {
    fn su(&mut self) -> Result<&mut SignUp<FetchDriver>, JsError> {
        self.inner.as_mut().ok_or_else(|| err("wrong_state"))
    }
}

#[wasm_bindgen]
impl PassSignUp {
    #[wasm_bindgen(js_name = verifyEmail)]
    pub async fn verify_email(&mut self, code: &str) -> Result<(), JsError> {
        self.su()?.verify_email(code).await.map_err(pe)
    }

    /// Mails a new code.
    #[wasm_bindgen(js_name = resendCode)]
    pub async fn resend_code(&mut self) -> Result<(), JsError> {
        self.su()?.resend_code().await.map_err(pe)
    }

    #[wasm_bindgen(js_name = acceptTerms)]
    pub async fn accept_terms(&mut self) -> Result<(), JsError> {
        self.su()?.accept_terms();
        Ok(())
    }

    /// Digits in the e-mail code (core's sign-up policy).
    #[wasm_bindgen(js_name = codeLength)]
    pub fn code_length(&mut self) -> Result<u32, JsError> {
        Ok(self.su()?.code_length())
    }

    /// The server's minimum password length.
    #[wasm_bindgen(js_name = minLength)]
    pub fn min_length(&mut self) -> Result<u32, JsError> {
        Ok(self.su()?.min_length())
    }

    #[wasm_bindgen(js_name = setPassword)]
    pub async fn set_password(&mut self, password: &str) -> Result<(), JsError> {
        self.su()?.set_password(password).await.map_err(pe)
    }

    /// The 12 words of the master key, space separated; shown once. Available once the email is verified and
    /// the terms accepted, before the password.
    pub fn phrase(&mut self) -> Result<String, JsError> {
        let words = self.su()?.phrase();
        if words.is_empty() {
            return Err(err("wrong_state"));
        }
        Ok(words.join(" "))
    }

    /// The "I saved it" tick (call phrase first).
    #[wasm_bindgen(js_name = acknowledgeSaved)]
    pub fn acknowledge_saved(&mut self) -> Result<(), JsError> {
        self.su()?.acknowledge_saved().map_err(pe)
    }

    /// Creates the account; resolves the signed-in, unlocked session. The sign-up is spent after this.
    pub async fn finish(&mut self, device_name: &str) -> Result<PassSession, JsError> {
        let su = self.inner.take().ok_or_else(|| err("wrong_state"))?;
        let auth = su.finish(device_name).await.map_err(pe)?;
        Ok(PassSession::from_parts(auth, self.driver.clone()))
    }
}

#[wasm_bindgen(js_name = signUpStart)]
pub async fn sign_up_start(email: &str, fetch: Function) -> Result<PassSignUp, JsError> {
    let driver = FetchDriver::new(fetch);
    let su = SignUp::start(driver.clone(), email).await.map_err(pe)?;
    Ok(PassSignUp {
        inner: Some(su),
        driver,
    })
}

thread_local! {
    /// The recovery in progress: its fetch driver and the phrase the user typed (to unlock afterwards).
    static RECOVERING: RefCell<Option<(FetchDriver, zeroize::Zeroizing<String>)>> = const { RefCell::new(None) };
}

#[wasm_bindgen(js_name = recoverStart)]
pub async fn recover_start(email: &str, phrase: &str, fetch: Function) -> Result<(), JsError> {
    RECOVERING.with(|r| r.borrow_mut().take());
    let driver = FetchDriver::new(fetch);
    account::recover_start(&driver, email, phrase)
        .await
        .map_err(pe)?;
    RECOVERING
        .with(|r| *r.borrow_mut() = Some((driver, zeroize::Zeroizing::new(phrase.to_string()))));
    Ok(())
}

/// Sets the new password; resolves the signed-in, unlocked session. Rejects `sign_in_required` when the
/// account has two-factor on (the password is changed; sign in normally).
#[wasm_bindgen(js_name = recoverFinish)]
pub async fn recover_finish(new_password: &str) -> Result<PassSession, JsError> {
    let (driver, phrase) = RECOVERING
        .with(|r| r.borrow().as_ref().map(|(d, p)| (d.clone(), p.clone())))
        .ok_or_else(|| err("wrong_state"))?;
    account::recover_finish(&driver, new_password)
        .await
        .map_err(|e| {
            // The password is changed: nothing here needs the words any more.
            if matches!(&e, PassError::Auth(code) if code == "sign_in_required") {
                RECOVERING.with(|r| r.borrow_mut().take());
            }
            pe(e)
        })?;
    RECOVERING.with(|r| r.borrow_mut().take());
    let mut auth = AuthSession::new(driver.clone());
    // The driver holds the new session token: the auth session adopts it so `sealSession` can read it.
    let token = driver
        .session_token()
        .ok_or_else(|| err("no_session_token"))?;
    auth.adopt_session(&token);
    auth.unlock_with_recovery_phrase(&phrase).map_err(pe)?;
    Ok(PassSession::from_parts(auth, driver))
}

/// The recovery ended or was left: forgets the words, here and in core.
#[wasm_bindgen(js_name = recoverForget)]
pub async fn recover_forget() {
    /// Core has no cancel call; a start drops the flow it holds before its first request.
    struct Nowhere;
    impl HttpDriver for Nowhere {
        async fn request(
            &self,
            _method: &str,
            _path: &str,
            _body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            Err(TransportError::Network("cancelled".into()))
        }
    }
    RECOVERING.with(|r| r.borrow_mut().take());
    let _ = account::recover_start(&Nowhere, "", "").await;
}

#[wasm_bindgen]
impl PassSession {
    /// Re-checks the password; resolves a confirm token for destructive calls. Rejects
    /// `invalid_credentials` on a wrong password.
    #[wasm_bindgen(js_name = stepUp)]
    pub async fn step_up(&self, password: &str) -> Result<String, JsError> {
        account::step_up_with(&self.driver, password)
            .await
            .map_err(pe)
    }

    /// After a password sign-in: opens the server's password copy with `password`, proves the key against the
    /// account and unlocks. Resolves `false` (nothing installed, still signed in) when there is no copy, the server
    /// is older, the copy does not open or its key is not the account's.
    #[wasm_bindgen(js_name = openPasswordCopy)]
    pub async fn open_password_copy(&mut self, password: &str) -> Result<bool, JsError> {
        password_copy::open_password_copy(&mut self.auth, password)
            .await
            .map_err(pe)
    }

    /// For an unlocked session and the password just used: puts a current password copy on the server when it has
    /// none (a password step-up first). Does nothing when the server has one or no such route.
    #[wasm_bindgen(js_name = ensurePasswordCopy)]
    pub async fn ensure_password_copy(&self, password: &str) -> Result<(), JsError> {
        password_copy::ensure_password_copy(&self.auth, password)
            .await
            .map_err(pe)
    }

    /// This device's `sealed` blob for the open key under `password` (what `unlockSealed` opens). Rejects when locked.
    #[wasm_bindgen(js_name = sealUnlocked)]
    pub fn seal_unlocked(&self, password: &str) -> Result<Vec<u8>, JsError> {
        password_copy::seal_unlocked(&self.auth, password).map_err(pe)
    }

    /// Changes the account password (core's flow, with the new copy in the same request). Resolves
    /// `{sealed, othersEnded?}`: this device's own blob (`unlockSealed` opens it) under the new password, and whether the
    /// other sessions ended (absent when the server does not say). The new session token stays inside.
    #[wasm_bindgen(js_name = changePassword)]
    pub async fn change_password(
        &mut self,
        current: &str,
        next: &str,
        sign_out_others: bool,
    ) -> Result<Object, JsError> {
        let (sealed, others_ended) =
            password_copy::change_password(&mut self.auth, current, next, sign_out_others)
                .await
                .map_err(pe)?;
        let out = Object::new();
        let set = |key: &str, value: JsValue| {
            Reflect::set(&out, &key.into(), &value)
                .map_err(|_| JsError::new("change password failed"))
        };
        set("sealed", Uint8Array::from(sealed.as_slice()).into())?;
        if let Some(ended) = others_ended {
            set("othersEnded", ended.into())?;
        }
        Ok(out)
    }

    /// Asks the server to email the deletion link, with the single-use token `stepUp` returned and, for an
    /// account with two-factor authentication, its authenticator or backup `code`. Nothing is deleted or signed
    /// out until the link is opened. A refusal rejects with `auth: <code>` (see `account::request_delete_named`):
    /// `store_renewal_unconfirmed` (Apple) or `store_renewal_unconfirmed_google` (Google Play) for a plan that may
    /// still go on, `managed_by_apple` or `managed_by_google` for one that cannot be deleted here.
    /// After a `store_renewal_unconfirmed*` and the person's go: the same token again with `storeRenewalKnown` true.
    #[wasm_bindgen(js_name = deleteAccount)]
    pub async fn delete_account(
        &self,
        #[wasm_bindgen(js_name = confirmToken)] confirm_token: &str,
        code: Option<String>,
        #[wasm_bindgen(js_name = storeRenewalKnown)] store_renewal_known: Option<bool>,
    ) -> Result<(), JsError> {
        let options = account::DeleteOptions {
            code: code.as_deref(),
            store_renewal_known: store_renewal_known.unwrap_or(false),
        };
        account::request_delete_named(&self.driver, confirm_token, options)
            .await
            .map_err(pe)?;
        Ok(())
    }
}
