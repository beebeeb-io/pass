//! Account lifecycle: sign-up, recovery with the phrase, step-up, delete account (core `signup_flow`,
//! `recovery_flow`, `auth_flow::step_up`). The crate only drives core's sans-IO flows over the
//! [`HttpDriver`]; there is no crypto here.
use std::cell::RefCell;

use beebeeb_core::auth_flow::step_up::{StepUp, StepUpPurpose, StepUpStep};
use beebeeb_core::auth_flow::{HttpRequest, HttpResponse, Method};
use beebeeb_core::recovery_flow::{PhraseRecovery, Recovered};
use beebeeb_core::signup_flow::{SignupError, SignupFlow, SignupPolicy};
use zeroize::Zeroizing;

use crate::auth::AuthSession;
use crate::error::PassError;
use crate::http::HttpDriver;

pub(crate) fn su_err(e: SignupError) -> PassError {
    PassError::Auth(e.code().to_string())
}

fn code_err(code: &str) -> PassError {
    PassError::Auth(code.to_string())
}

/// Core's request paths are `/api/v1/...`; the driver's base URL already ends at the API root.
pub(crate) async fn send<D: HttpDriver>(
    driver: &D,
    req: &HttpRequest,
) -> Result<HttpResponse, PassError> {
    let method = match req.method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Delete => "DELETE",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
    };
    let path = req.path.strip_prefix("/api").unwrap_or(&req.path);
    let body = req.body.as_ref().map(|b| b.to_string());
    let (status, text) = driver.request(method, path, body).await?;
    Ok(HttpResponse::from_text(status, &text, None))
}

/// The server's sign-up numbers (`GET /v1/onboarding`): minimum length, breach endpoint, code length.
pub(crate) async fn load_policy<D: HttpDriver>(driver: &D) -> Result<SignupPolicy, PassError> {
    let resp = send(driver, &SignupPolicy::request()).await?;
    SignupPolicy::from_response(&resp).map_err(su_err)
}

/// Asks the breach range endpoint (k-anonymity, the way core's flow builds the request) and records
/// the answer; a transport failure counts as "no answer" and core's policy decides (`fail_open`).
pub(crate) async fn check_breach<D: HttpDriver>(
    driver: &D,
    req: Option<HttpRequest>,
) -> Option<(Option<u16>, String)> {
    let req = req?;
    // The answer is plain text (`SUFFIX:COUNT` lines), so it goes through the driver raw.
    let path = req.path.strip_prefix("/api").unwrap_or(&req.path);
    Some(match driver.request("GET", path, None).await {
        Ok((status, text)) => (Some(status), text),
        Err(_) => (None, String::new()),
    })
}

/// The sign-up steps (master key first, then the password), driven one call at a time by the wasm `PassSignUp` class.
pub struct SignUp<D: HttpDriver> {
    driver: D,
    email: String,
    flow: SignupFlow,
    terms: bool,
    /// The terms version the server has in force (`policy.terms.version`); register-finish must carry it.
    terms_version: Option<String>,
    /// The 12 words were re-typed correctly (`confirm_words`): the password step opens only after this.
    phrase_confirmed: bool,
}

impl<D: HttpDriver> SignUp<D> {
    /// Step 1: starts sign-up for `email` (sends the verification mail).
    pub async fn start(driver: D, email: &str) -> Result<Self, PassError> {
        let policy = load_policy(&driver).await?;
        let terms_version = policy.terms_version.clone();
        let mut flow = SignupFlow::new(policy);
        let req = flow.send_code(email).map_err(su_err)?;
        let resp = send(&driver, &req).await?;
        flow.on_code_sent(&resp).map_err(su_err)?;
        let email = flow.email().unwrap_or(email).to_string();
        Ok(Self {
            driver,
            email,
            flow,
            terms: false,
            terms_version,
            phrase_confirmed: false,
        })
    }

    /// Mails a new code (the UI paces it by the policy's resend delay).
    pub async fn resend_code(&mut self) -> Result<(), PassError> {
        let req = self.flow.send_code(&self.email).map_err(su_err)?;
        let resp = send(&self.driver, &req).await?;
        self.flow.on_code_sent(&resp).map_err(su_err)
    }

    pub async fn verify_email(&mut self, code: &str) -> Result<(), PassError> {
        let req = self.flow.verify_code(code).map_err(su_err)?;
        let resp = send(&self.driver, &req).await?;
        self.flow.on_code_verified(&resp).map_err(su_err)
    }

    pub fn accept_terms(&mut self) {
        self.terms = true;
    }

    /// Digits in the e-mail code (core's sign-up policy, from the server's `/v1/onboarding`).
    pub fn code_length(&self) -> u32 {
        self.flow.policy().code_length
    }

    /// The server's minimum password length.
    pub fn min_length(&self) -> u32 {
        self.flow.policy().min_length
    }

    /// Step after the master key is confirmed: checks the password against the server's minimum length and the breach range endpoint (core's
    /// gate), and keeps it for the registration. Refuses a breached password.
    pub async fn set_password(&mut self, password: &str) -> Result<(), PassError> {
        if !self.terms {
            return Err(code_err("terms_not_accepted"));
        }
        if !self.flow.email_verified() {
            return Err(su_err(SignupError::WrongState));
        }
        if !self.phrase_confirmed {
            return Err(code_err("master_key_first"));
        }
        let req = self.flow.breach_request(password);
        if let Some((status, body)) = check_breach(&self.driver, req).await {
            self.flow.on_breach_response(status, &body);
        }
        self.flow.set_password(password, password).map_err(su_err)?;
        Ok(())
    }

    /// The 12 words of the master key, shown once. Empty until the email is verified and the terms are
    /// accepted.
    pub fn phrase(&mut self) -> Vec<String> {
        if !self.terms || !self.flow.email_verified() {
            return Vec::new();
        }
        match self.flow.phrase_words() {
            Ok(words) => words.iter().map(|w| w.to_string()).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// The 1-based word positions `confirm_words` asks for.
    pub fn challenge_positions(&self) -> Vec<usize> {
        self.flow
            .challenge_positions()
            .map(|p| p.into_iter().map(|n| n as usize).collect())
            .unwrap_or_default()
    }

    /// The user re-typed the asked word positions (1-based); false = wrong words.
    pub fn confirm_words(&mut self, words: &[(usize, String)]) -> bool {
        let Ok(positions) = self.flow.challenge_positions() else {
            return false;
        };
        let mut answers = Vec::with_capacity(positions.len());
        for p in &positions {
            match words.iter().find(|(i, _)| *i == *p as usize) {
                Some((_, w)) => answers.push(w.clone()),
                None => return false,
            }
        }
        if self.flow.acknowledge_phrase().is_err() {
            return false;
        }
        let ok = self.flow.confirm_phrase(&answers).is_ok();
        self.phrase_confirmed = ok;
        ok
    }

    /// The "I saved it" tick, in place of `confirm_words`. Needs the phrase shown first (`phrase`).
    pub fn acknowledge_saved(&mut self) -> Result<(), PassError> {
        if !self.terms || !self.flow.email_verified() {
            return Err(code_err("wrong_state"));
        }
        self.flow.acknowledge_phrase_saved().map_err(su_err)?;
        self.phrase_confirmed = true; // the tick stands in for the re-type: the password step opens
        Ok(())
    }

    /// Finishes: creates the account and signs in (unlocked); returns the session.
    pub async fn finish(self, device_name: &str) -> Result<AuthSession<D>, PassError> {
        let Self {
            driver,
            email: _,
            mut flow,
            terms,
            terms_version,
            phrase_confirmed: _,
        } = self;
        let device_name = device_name.trim();
        if device_name.is_empty() || device_name.chars().count() > 64 {
            return Err(code_err("invalid_device_name"));
        }
        let req = flow.register_start().map_err(su_err)?;
        let resp = send(&driver, &req).await?;
        let mut req = flow.on_register_start(&resp).map_err(su_err)?;
        // The pinned core's register-finish body has no `terms_version`; the server answers 400 without it.
        if let (Some(v), Some(serde_json::Value::Object(o))) = (terms_version, req.body.as_mut()) {
            o.insert("terms_version".into(), serde_json::Value::String(v));
        }
        let resp = send(&driver, &req).await?;
        let created = flow.on_register_finish(&resp).map_err(su_err)?;
        driver.set_session_token(Some(created.session_token.as_str()));
        if terms && let Some(req) = flow.terms_request() {
            // The account exists already: a failed terms record must not undo the sign-up.
            let _ = send(&driver, &req).await;
        }
        let mut auth = AuthSession::new(driver);
        auth.adopt_session(created.session_token.as_str());
        auth.unlock(&created.master_key)?;
        Ok(auth)
    }
}

thread_local! {
    /// The recovery in progress: `recover_start` and `recover_finish` are two free calls with no
    /// handle between them (hosts are single-threaded; the phrase proof lives here, zeroized).
    static RECOVERY: RefCell<Option<PhraseRecovery>> = const { RefCell::new(None) };
}

/// Forgot password, step 1: proves the phrase for `email`.
pub async fn recover_start<D: HttpDriver>(
    driver: &D,
    email: &str,
    phrase: &str,
) -> Result<(), PassError> {
    RECOVERY.with(|r| r.borrow_mut().take());
    let policy = load_policy(driver).await?;
    let (mut flow, req) = PhraseRecovery::start(policy, email, phrase).map_err(su_err)?;
    let resp = send(driver, &req).await?;
    flow.on_start_response(&resp).map_err(su_err)?;
    RECOVERY.with(|r| *r.borrow_mut() = Some(flow));
    Ok(())
}

/// Forgot password, step 2: sets the new password; the vault key is re-wrapped from the phrase.
/// Signed in on success (the driver holds the session); the caller unlocks with the phrase. A
/// two-factor account answers `sign_in_required`: the password is changed, sign in normally.
pub async fn recover_finish<D: HttpDriver>(
    driver: &D,
    new_password: &str,
) -> Result<(), PassError> {
    let mut flow = RECOVERY
        .with(|r| r.borrow_mut().take())
        .ok_or_else(|| su_err(SignupError::WrongState))?;
    let req = match recover_register(driver, &mut flow, new_password).await {
        Ok(req) => req,
        Err(e) => {
            // A refused password (short, breached, mismatch) or a network error can be retried.
            RECOVERY.with(|r| *r.borrow_mut() = Some(flow));
            return Err(e);
        }
    };
    let resp = send(driver, &req).await?;
    match flow.on_finalize_response(&resp).map_err(su_err)? {
        Recovered::SignedIn { session_token, .. } => {
            driver.set_session_token(Some(session_token.as_str()));
            Ok(())
        }
        Recovered::SignInRequired => Err(code_err("sign_in_required")),
    }
}

async fn recover_register<D: HttpDriver>(
    driver: &D,
    flow: &mut PhraseRecovery,
    password: &str,
) -> Result<HttpRequest, PassError> {
    let req = flow.breach_request(password);
    if let Some((status, body)) = check_breach(driver, req).await {
        flow.on_breach_response(status, &body);
    }
    let req = flow.set_password(password, password).map_err(su_err)?;
    let resp = send(driver, &req).await?;
    flow.on_register_response(&resp).map_err(su_err)
}

/// Password step-up through a driver: returns the confirm token (delete account, export CSV,
/// travel off). A wrong password is `invalid_credentials`.
pub async fn step_up_with<D: HttpDriver>(driver: &D, password: &str) -> Result<String, PassError> {
    let (mut flow, mut req) = StepUp::start(password.as_bytes(), StepUpPurpose::Generic)?;
    loop {
        let resp = send(driver, &req).await?;
        match flow.on_response(resp)? {
            StepUpStep::Send(next) => req = next,
            StepUpStep::Confirmed(token) => {
                // Core hides the string on purpose: it can only go onto a request. Put it on one and
                // read it back, the host sends it as `X-Confirm-Token` on the gated call.
                let gated = token.attach(HttpRequest::session_post(
                    String::new(),
                    serde_json::Value::Null,
                ));
                let token =
                    Zeroizing::new(gated.confirm_token_header().unwrap_or_default().to_string());
                return Ok(token.to_string());
            }
        }
    }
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
/// [`step_up_with`]) as `X-Confirm-Token`. The server starts the deletion grace period.
pub async fn delete_account_with<D: HttpDriver>(
    driver: &D,
    confirm_token: &str,
) -> Result<(), PassError> {
    if confirm_token.trim().is_empty() {
        return Err(code_err("confirm_token_required"));
    }
    let (status, text) = driver
        .request_with_headers(
            "POST",
            "/v1/auth/account/delete-request",
            Some("{}".to_string()),
            &[("X-Confirm-Token", confirm_token)],
        )
        .await?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(crate::error::TransportError::Http { status, body: text }.into())
    }
}

/// What `delete-request` answered: a link went out to the account's address. Nothing is scheduled and
/// nothing is signed out until the person opens it (the server's three-step delete).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteRequested {
    /// RFC 3339; when the emailed link stops working (24 h on the server).
    pub link_expires_at: Option<String>,
}

/// The refusals of `delete-request` an app turns into its own screen, by the server's code. A
/// subscription Apple bills (`managed_by_apple`, or any refusal with `store_subscription_active`) reads
/// as `managed_by_apple`; a web one stays `delete_subscription_active`.
const DELETE_REFUSALS: &[&str] = &[
    "second_factor_required",
    "invalid_totp_code",
    "managed_by_apple",
    "delete_subscription_active",
    "delete_request_rate_limited",
    "delete_already_scheduled",
    "delete_email_failed",
];

/// The code of a `delete-request` refusal the apps know (see [`DELETE_REFUSALS`]), from `error` or
/// `code` in the server's body; `None` for any other answer.
fn delete_refusal(body: &str) -> Option<&'static str> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let store = v.get("store_subscription_active").and_then(|b| b.as_bool()) == Some(true);
    let code = ["error", "code"]
        .iter()
        .filter_map(|k| v.get(*k).and_then(|c| c.as_str()))
        .find_map(|c| DELETE_REFUSALS.iter().find(|k| **k == c).copied())?;
    match code {
        "delete_subscription_active" if store => Some("managed_by_apple"),
        c => Some(c),
    }
}

/// The body of `delete-request`: `{code}` when the account has two-step sign-in, `{}` otherwise.
fn delete_request_body(code: Option<&str>) -> String {
    match code.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => serde_json::json!({ "code": c }).to_string(),
        None => "{}".to_string(),
    }
}

/// `POST /v1/auth/account/delete-request` with `confirm_token` (from [`step_up_with`], single use) as
/// `X-Confirm-Token` and, for a two-step account, its authenticator or backup `code`. The server only
/// emails a link: nothing is deleted or signed out until it is opened. A known refusal is
/// `PassError::Auth(code)` (see [`DELETE_REFUSALS`]); `second_factor_required` asks for the code,
/// `invalid_totp_code` is a wrong one.
pub async fn request_delete_with<D: HttpDriver>(
    driver: &D,
    confirm_token: &str,
    code: Option<&str>,
) -> Result<DeleteRequested, PassError> {
    if confirm_token.trim().is_empty() {
        return Err(code_err("confirm_token_required"));
    }
    let (status, text) = driver
        .request_with_headers(
            "POST",
            "/v1/auth/account/delete-request",
            Some(delete_request_body(code)),
            &[("X-Confirm-Token", confirm_token)],
        )
        .await?;
    if !(200..300).contains(&status) {
        return Err(match delete_refusal(&text) {
            Some(c) => code_err(c),
            None => crate::error::TransportError::Http { status, body: text }.into(),
        });
    }
    let link_expires_at = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("link_expires_at")?.as_str().map(str::to_string));
    Ok(DeleteRequested { link_expires_at })
}

/// Requests account deletion with the confirm token from [`step_up`].
pub async fn delete_account<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    confirm_token: &str,
) -> Result<(), PassError> {
    delete_account_with(auth.driver(), confirm_token).await
}

/// What the server says about the plan and who bills it (`GET /v1/account/plan`). The app shows "Managed by
/// Apple" or "Managed on the web" from this and sends no plan or price back.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlanState {
    pub plan: String,
    /// `apple`, `web` or `none`; anything else the server may add later reads as `none`.
    pub billing_source: String,
    pub apple_product_id: Option<String>,
    pub renews: bool,
    /// RFC 3339, Apple plans only.
    pub expires_at: Option<String>,
}

impl PlanState {
    /// Reads the server's JSON body; `None` when it has no `plan`.
    pub fn parse(body: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(body).ok()?;
        let plan = v.get("plan")?.as_str()?.to_string();
        let source = v
            .get("billing_source")
            .and_then(|s| s.as_str())
            .filter(|s| matches!(*s, "apple" | "web"))
            .unwrap_or("none");
        let apple = v.get("apple").filter(|_| source == "apple");
        let text = |k: &str| {
            apple
                .and_then(|a| a.get(k))
                .and_then(|s| s.as_str())
                .map(str::to_string)
        };
        Some(Self {
            plan,
            billing_source: source.to_string(),
            apple_product_id: text("product_id"),
            renews: apple
                .and_then(|a| a.get("renews"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false),
            expires_at: text("expires_at"),
        })
    }
}

/// `GET /v1/account/plan` as the JSON of a [`PlanState`].
pub async fn plan_state<D: HttpDriver>(driver: &D) -> Result<String, PassError> {
    let (status, text) = driver.request("GET", "/v1/account/plan", None).await?;
    if !(200..300).contains(&status) {
        return Err(crate::error::TransportError::Http { status, body: text }.into());
    }
    let state = PlanState::parse(&text).ok_or_else(|| PassError::Format("no plan".into()))?;
    serde_json::to_string(&state).map_err(|e| crate::error::json_err(&e))
}

#[cfg(test)]
mod delete_request_tests {
    use super::{delete_refusal, delete_request_body};

    #[test]
    fn body_carries_the_code_only_when_there_is_one() {
        assert_eq!(delete_request_body(None), "{}");
        assert_eq!(delete_request_body(Some("  ")), "{}");
        assert_eq!(
            delete_request_body(Some(" 123456 ")),
            r#"{"code":"123456"}"#
        );
    }

    #[test]
    fn refusals_read_by_code() {
        assert_eq!(
            delete_refusal(
                r#"{"error":"second_factor_required","code":"second_factor_required","message":"x"}"#
            ),
            Some("second_factor_required")
        );
        assert_eq!(
            delete_refusal(r#"{"error":"invalid_totp_code","message":"x"}"#),
            Some("invalid_totp_code")
        );
        assert_eq!(
            delete_refusal(
                r#"{"error":"managed_by_apple","message":"x","store_subscription_active":true}"#
            ),
            Some("managed_by_apple")
        );
        assert_eq!(
            delete_refusal(
                r#"{"error":"delete_subscription_active","store_subscription_active":true}"#
            ),
            Some("managed_by_apple")
        );
        assert_eq!(
            delete_refusal(
                r#"{"error":"delete_subscription_active","code":"delete_subscription_active"}"#
            ),
            Some("delete_subscription_active")
        );
        assert_eq!(delete_refusal(r#"{"error":"something_else"}"#), None);
        assert_eq!(delete_refusal("not json"), None);
    }
}

#[cfg(test)]
mod plan_state_tests {
    use super::PlanState;

    #[test]
    fn apple_web_and_none() {
        let a = PlanState::parse(r#"{"plan":"basic","billing_source":"apple","apple":{"product_id":"io.beebeeb.pass.basic.monthly","renews":true,"status":"active","expires_at":"2026-12-31T00:00:00+00:00"}}"#).unwrap();
        assert_eq!((a.billing_source.as_str(), a.renews), ("apple", true));
        assert_eq!(
            a.apple_product_id.as_deref(),
            Some("io.beebeeb.pass.basic.monthly")
        );
        let w = PlanState::parse(r#"{"plan":"pro","billing_source":"web"}"#).unwrap();
        assert_eq!(
            (w.billing_source.as_str(), w.apple_product_id),
            ("web", None)
        );
        let n = PlanState::parse(r#"{"plan":"none","billing_source":"none"}"#).unwrap();
        assert_eq!(n.billing_source, "none");
        assert_eq!(
            PlanState::parse(r#"{"plan":"x","billing_source":"stripe"}"#)
                .unwrap()
                .billing_source,
            "none"
        );
        assert!(PlanState::parse("{}").is_none());
    }
}
