//! Sign-in and unlock for every Pass client. No crypto here: the OPAQUE sign-in is
//! `beebeeb_core::auth_flow::sign_in::SignIn` (login-start, login-finish, optional second factor),
//! the master key arrives from the caller (device key store, recovery phrase via core, device link)
//! and `pass_root` is `derive_product_key(master, Product::Pass)`.
//!
//! Signed in (a session token, held by the [`HttpDriver`]) and unlocked (a `pass_root`) are separate:
//! the server keeps no password-wrapped master key, so a password alone never unlocks a vault.
//! [`AuthSession::lock`] drops `pass_root` and keeps the sign-in; [`AuthSession::sign_out`] drops both.

use beebeeb_core::auth_flow::sign_in::{PendingSecondFactor, SignIn, SignInStep};
use beebeeb_core::auth_flow::{AuthFlowError, HttpRequest, HttpResponse, Method};
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};

use crate::error::PassError;
use crate::http::HttpDriver;

/// What the caller does after [`AuthSession::sign_in`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInOutcome {
    SignedIn,
    /// Call [`AuthSession::verify_second_factor`] with the 6-digit or 8-digit backup code.
    SecondFactor,
}

pub struct AuthSession<D: HttpDriver> {
    driver: D,
    second_factor: Option<PendingSecondFactor>,
    signed_in: bool,
    pass_root: Option<ProductKey>,
}

fn auth_err(e: AuthFlowError) -> PassError {
    PassError::Auth(e.to_string())
}

impl<D: HttpDriver> AuthSession<D> {
    /// `driver` must be the one the sync transport uses (clone a shared handle), so the session token
    /// set here reaches `/v1/pass/...` calls.
    pub fn new(driver: D) -> Self {
        Self { driver, second_factor: None, signed_in: false, pass_root: None }
    }

    /// A host that already holds a session token (extension service worker, CLI) adopts it.
    pub fn adopt_session(&mut self, token: &str) {
        self.driver.set_session_token(Some(token));
        self.signed_in = true;
    }

    /// The host adds the session auth itself (a fetch callback with cookies or a stored token): mark
    /// the session signed in without handing the driver a token.
    pub fn driver(&self) -> &D {
        &self.driver
    }

    pub fn assume_signed_in(&mut self) {
        self.signed_in = true;
    }

    /// Core's request paths are `/api/v1/...`; the driver's base URL already ends at the API root and
    /// the pass paths are `/v1/...`, so the `/api` prefix is dropped.
    async fn send(&self, req: &HttpRequest) -> Result<HttpResponse, PassError> {
        let method = match req.method {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Delete => "DELETE",
            Method::Put => "PUT",
            Method::Patch => "PATCH",
        };
        let path = req.path.strip_prefix("/api").unwrap_or(&req.path);
        let body = req.body.as_ref().map(|b| b.to_string());
        let (status, text) = self.driver.request(method, path, body).await?;
        // Never forward `Retry-After` through a text-only driver: core defaults it.
        Ok(HttpResponse::from_text(status, &text, None))
    }

    /// Password sign-in. The password is only held inside core's flow until the finish leg.
    pub async fn sign_in(&mut self, email: &str, password: &str) -> Result<SignInOutcome, PassError> {
        self.sign_out();
        let (mut flow, mut req) = SignIn::start(email, password.as_bytes()).map_err(auth_err)?;
        loop {
            let resp = self.send(&req).await?;
            match flow.on_response(resp).map_err(auth_err)? {
                SignInStep::Send(next) => req = next,
                SignInStep::SignedIn { session_token } => {
                    self.adopt_session(&session_token);
                    return Ok(SignInOutcome::SignedIn);
                }
                SignInStep::SecondFactor(pending) => {
                    self.second_factor = Some(pending);
                    return Ok(SignInOutcome::SecondFactor);
                }
            }
        }
    }

    /// Completes a sign-in that returned [`SignInOutcome::SecondFactor`]. A wrong code keeps the
    /// pending state, so the next code can be tried.
    pub async fn verify_second_factor(&mut self, code: &str) -> Result<(), PassError> {
        let pending = self.second_factor.as_ref().ok_or_else(|| auth_err(AuthFlowError::WrongState))?;
        let req = pending.verify(code).map_err(auth_err)?;
        let resp = self.send(&req).await?;
        let token = pending.on_verify_response(resp).map_err(auth_err)?;
        self.second_factor = None;
        self.adopt_session(&token);
        Ok(())
    }

    /// Unlocks with the account master key. Requires a sign-in: an unlocked, signed-out session would
    /// read nothing.
    pub fn unlock(&mut self, master: &MasterKey) -> Result<(), PassError> {
        if !self.signed_in {
            return Err(auth_err(AuthFlowError::WrongState));
        }
        self.pass_root =
            Some(derive_product_key(master, Product::Pass).map_err(|e| PassError::Auth(e.to_string()))?);
        Ok(())
    }

    /// Unlocks with the 12-word recovery phrase (core derives the master key).
    pub fn unlock_with_recovery_phrase(&mut self, phrase: &str) -> Result<(), PassError> {
        let master = beebeeb_core::recovery::recover_from_phrase(phrase)
            .map_err(|e| PassError::Auth(e.to_string()))?;
        self.unlock(&master)
    }

    /// Drops `pass_root` (zeroized on drop); the sign-in stays. The caller also locks its `SyncClient`.
    pub fn lock(&mut self) {
        self.pass_root = None;
    }

    /// Locks and forgets the session token locally. Server-side session revocation is the host's call.
    pub fn sign_out(&mut self) {
        self.lock();
        self.second_factor = None;
        self.signed_in = false;
        self.driver.set_session_token(None);
    }

    /// Revokes the session on the server (`POST /v1/auth/logout`, authenticated by the driver's session
    /// token), then signs out locally. The local sign-out happens whatever the call returns: a transport
    /// error or a non-2xx answer is swallowed, because the user must always end up signed out here.
    pub async fn sign_out_remote(&mut self) {
        if self.signed_in {
            // Best effort; the result is deliberately ignored. The token is never logged.
            let _ = self.driver.request("POST", "/v1/auth/logout", None).await;
        }
        self.sign_out();
    }

    /// The driver the session was built with (authenticated requests outside the OPAQUE flow).
    pub fn driver(&self) -> &D {
        &self.driver
    }

    pub fn is_signed_in(&self) -> bool {
        self.signed_in
    }

    pub fn is_unlocked(&self) -> bool {
        self.pass_root.is_some()
    }

    /// The vault root for `SyncClient` calls; [`PassError::Locked`] when locked.
    pub fn pass_root(&self) -> Result<&ProductKey, PassError> {
        self.pass_root.as_ref().ok_or(PassError::Locked)
    }
}

impl From<AuthFlowError> for PassError {
    fn from(e: AuthFlowError) -> Self {
        auth_err(e)
    }
}

