//! Account lifecycle: sign-up, recovery with the master key, step-up, delete account, plan state. The flows live
//! in core's `beebeeb-account`; this file wraps them for a Pass [`HttpDriver`] (errors as [`PassError`] with
//! core's codes, the created account as an [`AuthSession`]). There is no crypto here.
use std::sync::Arc;

use beebeeb_account::signup::SignUp as CoreSignUp;
use beebeeb_account::{delete, recovery, step_up as stepup};
use beebeeb_core::auth_flow::HttpResponse;
use beebeeb_core::signup_flow::SignupPolicy;
use serde_json::Value;

pub use beebeeb_account::delete::{DeleteOptions, DeleteRequested};
pub use beebeeb_account::plan_state::PlanState;

use crate::auth::AuthSession;
use crate::core_http::CoreHttp;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

/// The server's sign-up numbers (`GET /v1/onboarding`): minimum length, breach endpoint, code length. (Core
/// keeps its own copy for the flows it drives; `password_copy` needs the policy on its own.)
pub(crate) async fn load_policy<D: HttpDriver>(driver: &D) -> Result<SignupPolicy, PassError> {
    let req = SignupPolicy::request();
    // Core's request paths are `/api/v1/...`; the driver's base URL already ends at the API root.
    let path = req.path.strip_prefix("/api").unwrap_or(&req.path);
    let (status, text) = driver.request("GET", path, None).await?;
    SignupPolicy::from_response(&HttpResponse::from_text(status, &text, None))
        .map_err(|e| PassError::Auth(e.code().to_string()))
}

/// The sign-up steps (master key first, then the password), driven one call at a time by the host.
pub struct SignUp<D: HttpDriver> {
    inner: CoreSignUp<CoreHttp<Arc<D>>>,
    driver: Arc<D>,
}

impl<D: HttpDriver> SignUp<D> {
    /// Step 1: starts sign-up for `email` (sends the verification mail).
    pub async fn start(driver: D, email: &str) -> Result<Self, PassError> {
        let driver = Arc::new(driver);
        let inner = CoreSignUp::start(CoreHttp(driver.clone()), email).await?;
        Ok(Self { inner, driver })
    }

    /// Mails a new code (the UI paces it by the policy's resend delay).
    pub async fn resend_code(&mut self) -> Result<(), PassError> {
        Ok(self.inner.resend_code().await?)
    }

    pub async fn verify_email(&mut self, code: &str) -> Result<(), PassError> {
        Ok(self.inner.verify_email(code).await?)
    }

    pub fn accept_terms(&mut self) {
        self.inner.accept_terms();
    }

    /// Digits in the e-mail code (the server's `/v1/onboarding`).
    pub fn code_length(&self) -> u32 {
        self.inner.code_length()
    }

    /// The server's minimum password length.
    pub fn min_length(&self) -> u32 {
        self.inner.min_length()
    }

    /// Step after the master key is confirmed: checks the password against the server's minimum length and
    /// the breach range endpoint, and keeps it for the registration. Refuses a breached password.
    pub async fn set_password(&mut self, password: &str) -> Result<(), PassError> {
        Ok(self.inner.set_password(password).await?)
    }

    /// The 12 words of the master key, shown once. Empty until the email is verified and the terms are
    /// accepted.
    pub fn phrase(&mut self) -> Vec<String> {
        self.inner.phrase()
    }

    /// The 1-based word positions `confirm_words` asks for.
    pub fn challenge_positions(&self) -> Vec<usize> {
        self.inner.challenge_positions()
    }

    /// The user re-typed the asked word positions (1-based); false = wrong words.
    pub fn confirm_words(&mut self, words: &[(usize, String)]) -> bool {
        self.inner.confirm_words(words)
    }

    /// The "I saved it" tick, in place of `confirm_words`. Needs the phrase shown first (`phrase`).
    pub fn acknowledge_saved(&mut self) -> Result<(), PassError> {
        Ok(self.inner.acknowledge_saved()?)
    }

    /// Finishes: creates the account and signs in (unlocked); returns the session.
    pub async fn finish(self, device_name: &str) -> Result<AuthSession<D>, PassError> {
        let Self { inner, driver } = self;
        // Core sets the session token on the driver and drops its handle on it when it returns.
        let created = inner.finish(device_name).await?;
        let driver = Arc::try_unwrap(driver)
            .map_err(|_| PassError::Format("sign-up transport still shared".into()))?;
        let mut auth = AuthSession::new(driver);
        auth.adopt_session(created.session_token.as_str());
        auth.unlock(&created.master_key)?;
        Ok(auth)
    }
}

/// Forgot password, step 1: proves the master key (12 words) for `email`.
pub async fn recover_start<D: HttpDriver>(
    driver: &D,
    email: &str,
    phrase: &str,
) -> Result<(), PassError> {
    Ok(recovery::recover_start(&CoreHttp(driver), email, phrase).await?)
}

/// Forgot password, step 2: sets the new password; the vault opens again with the master key.
/// Signed in on success (the driver holds the session); the caller unlocks with the 12 words. A
/// two-factor account answers `sign_in_required`: the password is changed, sign in normally.
pub async fn recover_finish<D: HttpDriver>(
    driver: &D,
    new_password: &str,
) -> Result<(), PassError> {
    Ok(recovery::recover_finish(&CoreHttp(driver), new_password).await?)
}

/// Password step-up through a driver: returns the confirm token (delete account, export CSV,
/// travel off). A wrong password is `invalid_credentials`.
pub async fn step_up_with<D: HttpDriver>(driver: &D, password: &str) -> Result<String, PassError> {
    let token = stepup::step_up(&CoreHttp(driver), password).await?;
    Ok(token.to_string())
}

/// Password step-up on the session's driver; returns the confirm token (delete account, export CSV,
/// travel off). A wrong password is `invalid_credentials`.
pub async fn step_up<D: HttpDriver>(
    auth: &AuthSession<D>,
    password: &str,
) -> Result<String, PassError> {
    step_up_with(auth.driver(), password).await
}

/// The gated `POST /v1/auth/account/delete-request` through a driver, with `confirm_token` (from
/// [`step_up_with`]) as `X-Confirm-Token`. The server only emails a link (see [`request_delete_with`]).
pub async fn delete_account_with<D: HttpDriver>(
    driver: &D,
    confirm_token: &str,
) -> Result<(), PassError> {
    Ok(delete::delete_account(&CoreHttp(driver), confirm_token).await?)
}

/// `POST /v1/auth/account/delete-request` with `confirm_token` (from [`step_up_with`], single use) as
/// `X-Confirm-Token` and, for an account with two-factor authentication, its authenticator or backup `code` in `options`. The server only
/// emails a link: nothing is deleted or signed out until it is opened. A known refusal is
/// `PassError::Auth(code)`: `second_factor_required` asks for the code, `invalid_totp_code` is a wrong one,
/// `managed_by_apple`, `delete_subscription_active`, `delete_request_rate_limited`,
/// `delete_already_scheduled`, `delete_email_failed`.
///
/// `store_renewal_unconfirmed`: Apple bills the plan and the person may still go on. Tell them that deleting the
/// account does not stop it, then send the same request with `store_renewal_known` and the same token, which was not
/// used. Any other refusal needs a new token; `store_renewal_known` stays true for the rest of that delete.
pub async fn request_delete_with<D: HttpDriver>(
    driver: &D,
    confirm_token: &str,
    options: DeleteOptions<'_>,
) -> Result<DeleteRequested, PassError> {
    delete::request_delete(&CoreHttp(driver), confirm_token, options)
        .await
        .map_err(|refused| {
            if refused.can_continue {
                PassError::Auth("store_renewal_unconfirmed".into())
            } else {
                refused.error.into()
            }
        })
}

/// As [`request_delete_with`], and says which store bills the plan when a plan may still go on: a Google Play plan
/// gives `PassError::Auth("store_renewal_unconfirmed_google")`, an Apple plan `store_renewal_unconfirmed`. The
/// same token works again with `store_renewal_known`.
pub async fn request_delete_named<D: HttpDriver>(
    driver: &D,
    confirm_token: &str,
    options: DeleteOptions<'_>,
) -> Result<DeleteRequested, PassError> {
    delete::request_delete(&CoreHttp(driver), confirm_token, options)
        .await
        .map_err(|refused| {
            if refused.can_continue {
                match &refused.error {
                    beebeeb_account::AccountError::Auth(code) if code == "managed_by_google" => {
                        PassError::Auth("store_renewal_unconfirmed_google".into())
                    }
                    _ => PassError::Auth("store_renewal_unconfirmed".into()),
                }
            } else {
                refused.error.into()
            }
        })
}

/// Asks for the emailed delete link with the confirm token from [`step_up`].
pub async fn delete_account<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    confirm_token: &str,
) -> Result<(), PassError> {
    delete_account_with(auth.driver(), confirm_token).await
}

/// `GET /v1/account/plan` as the JSON of a [`PlanState`], plus `billing_retry`: Apple could not collect and still tries.
/// Core's `PlanState` has no field for that mark, so it is read here; false when the server does not send it.
/// `billing_source` is the server's own value (null without one): core reads an unknown one as "none", and the app
/// sells only on an exact "none".
/// With the mark the server names the product in `billing_retry_product_id` and leaves `product_id` null.
pub async fn plan_state<D: HttpDriver>(driver: &D) -> Result<String, PassError> {
    let (status, body) = driver.request("GET", "/v1/account/plan", None).await?;
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body }.into());
    }
    let state = PlanState::parse(&body).ok_or_else(|| PassError::Format("no plan".into()))?;
    let answer: Value = serde_json::from_str(&body).map_err(|e| crate::error::json_err(&e))?;
    let mut out = serde_json::to_value(&state).map_err(|e| crate::error::json_err(&e))?;
    let retry =
        state.billing_source == "apple" && answer["apple"]["billing_retry"].as_bool() == Some(true);
    out["billing_source"] = answer["billing_source"].clone();
    out["billing_retry"] = Value::Bool(retry);
    if retry && state.apple_product_id.is_none() {
        out["apple_product_id"] = answer["apple"]["billing_retry_product_id"].clone();
    }
    out["pass"] = match crate::access::PassAccess::from_plan(&answer) {
        Some(access) => serde_json::to_value(access).map_err(|e| crate::error::json_err(&e))?,
        None => Value::Null,
    };
    Ok(out.to_string())
}
