//! The password copy of the master key (epic "Password copy", core's `password_wrap`): the server keeps the master key
//! sealed under a key derived from the account password, so a new device needs only the password. No crypto here:
//! core seals and opens the blob and drives the password change; this module only moves bytes over the
//! [`HttpDriver`] and decides what is trusted.
//!
//! * [`open_password_copy`]: right after a password sign-in; fetches the copy, opens it, PROVES the key against
//!   the account, then unlocks. Anything short of that answers `false` and installs nothing.
//! * [`ensure_password_copy`]: for an unlocked session and the password just used; puts a current copy when the
//!   server has none, behind a password step-up (which proves the password is the account's current one).
//! * [`change_password`]: core's `change_password_wrapped`; returns this device's own `sealed` blob and whether
//!   the other sessions ended.
use beebeeb_core::account_flows::{
    AccountFlow, AccountFlowError, AccountOutcome, ApiRequest, ApiResponse, PasswordWrapPutError,
    Step, parse_password_wrap_put, parse_password_wrap_response, password_wrap_get_request,
    password_wrap_put_request,
};
use beebeeb_core::onboarding::BreachCheck;
use beebeeb_core::onboarding::breach::BreachResponse;
use beebeeb_core::password_wrap::{open_master_key, wrap_master_key};
use beebeeb_core::signup_flow::password_gate;

use crate::account::{load_policy, step_up_with};
use crate::auth::{AuthSession, KEY_BINDING_MISSING, prove_account_key};
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

/// Core's paths are `/api/v1/...`; the driver's base URL already ends at the API root.
fn driver_path(path: &str) -> &str {
    path.strip_prefix("/api").unwrap_or(path)
}

fn flow_err(e: AccountFlowError) -> PassError {
    PassError::Auth(e.code().to_string())
}

/// Sends one of core's requests; a step-up token goes out as `X-Confirm-Token`, never anywhere else.
async fn send_api<D: HttpDriver>(driver: &D, req: &ApiRequest) -> Result<ApiResponse, PassError> {
    let path = driver_path(&req.path);
    let body = req.body.as_ref().map(|b| b.to_string());
    let (status, text) = match req.confirm_token() {
        Some(token) => {
            driver
                .request_with_headers(
                    req.method.as_str(),
                    path,
                    body,
                    &[("X-Confirm-Token", token)],
                )
                .await?
        }
        None => driver.request(req.method.as_str(), path, body).await?,
    };
    Ok(ApiResponse::from_text(status, &text))
}

/// The account id the copy is bound to: the lowercase user id from `GET /v1/auth/me`.
async fn account_id<D: HttpDriver>(auth: &AuthSession<D>) -> Result<String, PassError> {
    Ok(crate::share::own_user_id(auth).await?.to_lowercase())
}

/// What the server says about the copy; `None` when the server has no such route (404, an older server).
async fn read_state<D: HttpDriver>(
    driver: &D,
) -> Result<Option<beebeeb_core::account_flows::PasswordWrapState>, PassError> {
    let req = password_wrap_get_request();
    let (status, text) = driver
        .request(req.method.as_str(), driver_path(&req.path), None)
        .await?;
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body: text }.into());
    }
    parse_password_wrap_response(&ApiResponse::from_text(status, &text))
        .map(Some)
        .map_err(flow_err)
}

/// After a password sign-in: opens the server's copy with `password`, proves the key against the account and
/// unlocks. `Ok(false)`: no copy, an older server (404), a copy that does not open or one whose key is not the
/// account's; nothing is installed and the session stays signed in. A network or server error is an error.
pub async fn open_password_copy<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    password: &str,
) -> Result<bool, PassError> {
    let Some(state) = read_state(auth.driver()).await? else {
        return Ok(false);
    };
    let Some(wrap) = state.password_wrap.filter(|_| state.stored) else {
        return Ok(false);
    };
    let id = account_id(auth).await?;
    let Ok(master) = open_master_key(&wrap, password, &id) else {
        return Ok(false);
    };
    match prove_account_key(auth.driver(), &master).await {
        Ok(()) => {}
        // Not the account's key (or no way to tell): never installed.
        Err(PassError::Auth(c)) if c == "wrong_words" || c == KEY_BINDING_MISSING => {
            return Ok(false);
        }
        Err(e) => return Err(e),
    }
    auth.unlock(&master)?;
    Ok(true)
}

/// For an unlocked session and the password just used: nothing when the server has a current copy or no such
/// route; else steps up with `password` (this proves it is the account's CURRENT password; a local unlock can
/// still use an old one), seals and puts the copy at the counter the server gave. A 409 (the password changed
/// meanwhile) is not an error.
pub async fn ensure_password_copy<D: HttpDriver>(
    auth: &AuthSession<D>,
    password: &str,
) -> Result<(), PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let driver = auth.driver();
    let Some(state) = read_state(driver).await? else {
        return Ok(());
    };
    if state.stored {
        return Ok(());
    }
    let token = step_up_with(driver, password).await?;
    let id = account_id(auth).await?;
    let wrap =
        wrap_master_key(master, password, &id).map_err(|e| PassError::Auth(e.to_string()))?;
    let req = password_wrap_put_request(&wrap, state.password_counter, &token);
    let resp = send_api(driver, &req).await?;
    match parse_password_wrap_put(&resp) {
        Ok(()) | Err(PasswordWrapPutError::Stale) => Ok(()),
        Err(PasswordWrapPutError::Other(e)) => Err(flow_err(e)),
    }
}

/// The breach check for `password` when the policy declares an endpoint; a transport failure counts as "no
/// answer" and core's policy decides (`fail_open`).
async fn breach_check<D: HttpDriver>(
    driver: &D,
    endpoint: Option<&str>,
    password: &str,
) -> Option<BreachCheck> {
    let endpoint = endpoint?;
    let mut check = BreachCheck::new(password);
    let prefix = check.prefix().to_owned();
    let path = endpoint.replace("{prefix}", &prefix);
    let answer = driver.request("GET", driver_path(&path), None).await;
    let response = match &answer {
        Ok((status, text)) if (200..300).contains(status) => BreachResponse::Body(text),
        _ => BreachResponse::Unavailable,
    };
    if check.record(&prefix, response).is_err() {
        let _ = check.record(&prefix, BreachResponse::Unavailable);
    }
    Some(check)
}

/// Core's gate for a new password (the server's minimum length, then the breach answer), before anything is sent that
/// can be used only once. The refusal is core's code (`password_too_short`, `password_breached`, `breach_check_*`).
pub(crate) async fn check_new_password<D: HttpDriver>(
    driver: &D,
    password: &str,
) -> Result<(), PassError> {
    let policy = load_policy(driver).await?;
    let breach = breach_check(driver, policy.breach_endpoint.as_deref(), password).await;
    password_gate(&policy, breach.as_ref(), password)
        .map_err(|e| PassError::Auth(e.code().to_string()))
}

/// This device's `sealed` blob for the unlocked session under `password` (`persist::seal_master`, the form
/// `unlock_sealed` opens). `Locked` when no key is open.
pub fn seal_unlocked<D: HttpDriver>(
    auth: &AuthSession<D>,
    password: &str,
) -> Result<Vec<u8>, PassError> {
    crate::persist::seal_master(password, auth.master_key().ok_or(PassError::Locked)?)
}

/// Changes the password with core's `change_password_wrapped` under the server's policy and breach check. A
/// wrong current password changes nothing. Before the last request this device's own blob is sealed under the
/// new password in memory, in the `sealed` form (`persist::seal_master`: salt || nonce || ciphertext, what
/// `unlock_sealed` opens; never the 93-byte wrap, which only goes to the server); after success the new session token is adopted (it never leaves this crate) and the
/// blob is returned for the host to keep, with core's `others_ended` (`None`: the server did not say).
pub async fn change_password<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    current: &str,
    next: &str,
    sign_out_others: bool,
) -> Result<(Vec<u8>, Option<bool>), PassError> {
    let master = auth.master_key().ok_or(PassError::Locked)?;
    let id = account_id(auth).await?;
    let driver = auth.driver();
    let policy = load_policy(driver).await?;
    let breach = breach_check(driver, policy.breach_endpoint.as_deref(), next).await;
    let mut flow = AccountFlow::change_password_wrapped(
        current,
        next,
        master,
        &id,
        sign_out_others,
        &policy,
        breach.as_ref(),
    )
    .map_err(flow_err)?;
    let mut blob = None;
    let mut step = flow.start().map_err(flow_err)?;
    let (token, others_ended) = loop {
        let req = match step {
            Step::Send(req) => req,
            Step::Done(AccountOutcome::PasswordChanged {
                session_token,
                others_ended,
            }) => break (session_token, others_ended),
            Step::Done(_) => return Err(flow_err(AccountFlowError::Protocol)),
        };
        // Both step-ups have passed when the finish request is built, so the password is the current one:
        // only now is this device's own blob worth its Argon2id run.
        if req.path == beebeeb_core::account_flows::PATH_CHANGE_PASSWORD_FINISH {
            blob = Some(crate::persist::seal_master(next, master)?);
        }
        // The last request may have been carried out although no usable answer came: say so, never "not changed".
        let last = req.path == beebeeb_core::account_flows::PATH_CHANGE_PASSWORD_FINISH;
        let unsure = || PassError::Auth("password_change_unsure".into());
        let resp = match send_api(driver, &req).await {
            Err(PassError::Transport(TransportError::Network(_))) if last => return Err(unsure()),
            r => r?,
        };
        step = flow.resume(resp).map_err(|e| match e {
            AccountFlowError::Server(s) if last && s >= 500 => unsure(),
            AccountFlowError::Protocol if last => unsure(),
            e => flow_err(e),
        })?;
    };
    let blob = blob.ok_or_else(|| flow_err(AccountFlowError::OutOfOrder))?;
    auth.adopt_session(&token);
    Ok((blob, others_ended))
}
