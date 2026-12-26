//! Sign-in and unlock for every Pass client. No crypto here: the OPAQUE sign-in is
//! `beebeeb_core::auth_flow::sign_in::SignIn` (login-start, login-finish, optional second factor),
//! the master key arrives from the caller (device key store, recovery phrase via core, device link)
//! and `pass_root` is `derive_product_key(master, Product::Pass)`.
//!
//! Signed in (a session token, held by the [`HttpDriver`]) and unlocked (a `pass_root`) are separate:
//! a password alone does not unlock a vault here. The server MAY keep a password copy of the master key
//! (core's `password_wrap`: the key sealed under a key from the account password, stored behind a fresh-sign-in
//! gate), but a copy is only a way to obtain the key: [`crate::password_copy::open_password_copy`] opens it with the
//! password, proves the key against the account and only then calls [`AuthSession::unlock`]. With no copy, a
//! stale one or an older server, the key comes from the caller (device key store, 12 words, device link).
//! [`AuthSession::lock`] drops `pass_root` and keeps the sign-in; [`AuthSession::sign_out`] drops both.

use beebeeb_core::auth_flow::sign_in::{PendingSecondFactor, SignIn, SignInStep};
use beebeeb_core::auth_flow::{AuthFlowError, HttpRequest, HttpResponse, Method};
use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::{Product, ProductKey, derive_product_key};
use core_flows::flows::{LockFlow, LockLevel, LockState as CoreLockState, StartFacts};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;

use crate::entry_seal::EntryKeySlot;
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
    /// Kept only while unlocked, so `sealSession` can seal the token. Dropped by [`Self::lock`].
    master: Option<MasterKey>,
    /// The session token, when this session holds one (not when the host adds the auth itself).
    token: Option<Zeroizing<String>>,
    flow: LockFlow,
    /// Set (from any clone of [`Self::end_flag`]) when the server answered 401 to the session token.
    ended: Arc<AtomicBool>,
    /// Opens the block of the Beebeeb Pass entry. Every client of this session has a clone ([`Self::entry_key`]).
    entry_key: EntryKeySlot,
}

fn closed_flow() -> LockFlow {
    LockFlow::at_start(StartFacts {
        session_stored: true,
        ask_password_at_start: None,
        vault_closed: None,
        app_lock: None,
    })
}

fn auth_err(e: AuthFlowError) -> PassError {
    PassError::Auth(e.to_string())
}

impl<D: HttpDriver> AuthSession<D> {
    /// `driver` must be the one the sync transport uses (clone a shared handle), so the session token
    /// set here reaches `/v1/pass/...` calls.
    pub fn new(driver: D) -> Self {
        Self {
            driver,
            second_factor: None,
            signed_in: false,
            pass_root: None,
            master: None,
            token: None,
            flow: LockFlow::at_start(StartFacts {
                session_stored: false,
                ask_password_at_start: None,
                vault_closed: None,
                app_lock: None,
            }),
            ended: Arc::new(AtomicBool::new(false)),
            entry_key: EntryKeySlot::default(),
        }
    }

    /// A host that already holds a session token (extension service worker, CLI) adopts it.
    pub fn adopt_session(&mut self, token: &str) {
        self.driver.set_session_token(Some(token));
        self.token = Some(Zeroizing::new(token.to_string()));
        self.signed_in = true;
        self.signed_in_flow();
    }

    /// A locked but signed-in session gets its token back (the driver sends it again).
    pub fn adopt_token_only(&mut self, token: &str) {
        self.driver.set_session_token(Some(token));
        self.token = Some(Zeroizing::new(token.to_string()));
    }

    /// A signed-in session with no key yet is a closed vault in core's lock flow.
    fn signed_in_flow(&mut self) {
        self.ended.store(false, Ordering::SeqCst);
        if self.flow.state() == CoreLockState::SignedOut {
            self.flow = closed_flow();
        }
    }

    /// The host adds the session auth itself (a fetch callback with cookies or a stored token): mark
    /// the session signed in without handing the driver a token.
    pub fn driver(&self) -> &D {
        &self.driver
    }

    pub fn assume_signed_in(&mut self) {
        self.signed_in = true;
        self.signed_in_flow();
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
    pub async fn sign_in(
        &mut self,
        email: &str,
        password: &str,
    ) -> Result<SignInOutcome, PassError> {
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
        let pending = self
            .second_factor
            .as_ref()
            .ok_or_else(|| auth_err(AuthFlowError::WrongState))?;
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
        self.install_keys(master)?;
        // The strongest proof (key from the device store, recovery phrase, device link).
        let _ = self.flow.known_device_unlocked();
        Ok(())
    }

    /// Loads `pass_root` and the master key without touching the lock flow (the caller reports the proof).
    pub(crate) fn install_keys(&mut self, master: &MasterKey) -> Result<(), PassError> {
        if !self.signed_in || self.ended.load(Ordering::SeqCst) {
            return Err(auth_err(AuthFlowError::WrongState));
        }
        self.pass_root = Some(
            derive_product_key(master, Product::Pass)
                .map_err(|e| PassError::Auth(e.to_string()))?,
        );
        self.master = Some(MasterKey::from_bytes(*master.to_bytes()));
        self.entry_key.set(master);
        Ok(())
    }

    /// Unlocks with the 12 words WITHOUT checking them against the account: only for a caller that
    /// already proved them (recover_finish, after `recover_start` sent the recovery check). A first
    /// sign-in uses [`Self::unlock_with_phrase_proved`].
    pub fn unlock_with_recovery_phrase(&mut self, phrase: &str) -> Result<(), PassError> {
        let master = master_from_phrase(phrase)?;
        self.unlock(&master)
    }

    /// First sign-in with the 12 words: proves the key against the account before any key is installed.
    /// A phrase that is not the account's is `Auth("wrong_words")`, nothing is installed and nothing is
    /// written; a network or server error also installs nothing.
    pub async fn unlock_with_phrase_proved(&mut self, phrase: &str) -> Result<(), PassError> {
        let master = master_from_phrase(phrase)?;
        if !self.signed_in || self.ended.load(Ordering::SeqCst) {
            return Err(auth_err(AuthFlowError::WrongState));
        }
        prove_account_key(&self.driver, &master).await?;
        self.unlock(&master)
    }

    /// After a PASSWORD unlock: gives an account that has no key binding (the oldest) one, so a later 12-word
    /// sign-in can be proved. Sends the recovery check and the sharing public key, both set-once on the server
    /// (an equal resend is a no-op, a different value is refused). Best effort: the server may ask for a step-up
    /// it does not get here (403); the host ignores the error and tries on the next password unlock.
    pub async fn bind_key_if_missing(&self) -> Result<(), PassError> {
        use base64::Engine as _;
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let master = self
            .master
            .as_ref()
            .ok_or_else(|| PassError::Auth("master_key_unavailable".into()))?;
        match crate::link::prove_key(&self.driver, master).await {
            Err(PassError::Transport(crate::error::TransportError::Http { status: 409, body }))
                if body.contains(KEY_BINDING_MISSING) => {}
            r => return r,
        }
        let check = beebeeb_core::opaque::compute_recovery_check(master);
        let private = beebeeb_core::opaque::derive_x25519_private(master);
        let public = beebeeb_core::opaque::derive_x25519_public(&private);
        for (path, body) in [
            (
                "/v1/auth/recovery-check",
                serde_json::json!({ "recovery_check": b64(&*check) }),
            ),
            (
                "/v1/auth/public-key",
                serde_json::json!({ "public_key": b64(&public) }),
            ),
        ] {
            let (status, text) = self
                .driver
                .request("POST", path, Some(body.to_string()))
                .await?;
            crate::http::parse::<serde_json::Value>(status, &text)?;
        }
        Ok(())
    }

    /// Drops `pass_root` (zeroized on drop); the sign-in stays. The caller also locks its `SyncClient`.
    /// Pass "Lock": core's screen level, with every key and the token dropped from memory. The sealed
    /// copies in the host's KV stay. `signed_in` stays (the sealed session can resume it).
    pub fn lock(&mut self) {
        self.pass_root = None;
        self.master = None;
        self.entry_key.clear();
        if self.token.take().is_some() {
            self.driver.set_session_token(None);
        }
        let _ = self.flow.lock(LockLevel::Screen);
    }

    /// Drops every key but keeps the token and the sign-in: for an account Pass is not enabled on, where the
    /// token still answers "Check again" and the revoke at sign-out.
    pub fn drop_keys(&mut self) {
        self.pass_root = None;
        self.master = None;
        self.entry_key.clear();
    }

    /// The server refused the session token: keys and token are dropped, the lock state is `vault_closed`
    /// and only a full sign-in opens it again.
    pub fn session_ended(&mut self) {
        self.pass_root = None;
        self.master = None;
        self.entry_key.clear();
        self.token = None;
        self.second_factor = None;
        self.signed_in = false;
        self.driver.set_session_token(None);
        self.flow.session_ended();
        self.ended.store(false, Ordering::SeqCst);
    }

    /// Applies a 401 reported through [`Self::end_flag`], if one is pending.
    pub fn apply_ended(&mut self) {
        if self.ended.load(Ordering::SeqCst) {
            self.session_ended();
        }
    }

    /// Shared flag a transport layer sets on a 401; until [`Self::apply_ended`] runs the session already
    /// reads as locked and refuses pass calls.
    pub fn end_flag(&self) -> Arc<AtomicBool> {
        self.ended.clone()
    }

    pub(crate) fn flow_mut(&mut self) -> &mut LockFlow {
        &mut self.flow
    }

    pub(crate) fn core_state(&self) -> CoreLockState {
        if self.ended.load(Ordering::SeqCst) && self.flow.state() != CoreLockState::SignedOut {
            return CoreLockState::VaultClosed;
        }
        self.flow.state()
    }

    /// The slot for a `SyncClient` of this session (`with_entry_key`). It is filled at every unlock and emptied at every
    /// lock, whichever was made first.
    pub fn entry_key(&self) -> EntryKeySlot {
        self.entry_key.clone()
    }

    /// The master key while unlocked (for sealing); `None` when locked.
    pub fn master_key(&self) -> Option<&MasterKey> {
        self.master.as_ref()
    }

    /// The session token while unlocked and held here; `None` when locked or the host adds the auth.
    pub fn session_token(&self) -> Option<&str> {
        self.token.as_ref().map(|t| t.as_str())
    }

    /// Locks and forgets the session token locally. Server-side session revocation is the host's call.
    pub fn sign_out(&mut self) {
        // The next account starts with no trace of this one's breach prefixes.
        crate::health::clear_breach_cache();
        self.lock();
        self.second_factor = None;
        self.signed_in = false;
        self.token = None;
        self.driver.set_session_token(None);
        self.flow.signed_out();
        self.ended.store(false, Ordering::SeqCst);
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

    pub fn is_signed_in(&self) -> bool {
        self.signed_in
    }

    /// Signed in, or waiting for the second factor.
    pub fn has_sign_in(&self) -> bool {
        self.signed_in || self.second_factor.is_some()
    }

    pub fn is_unlocked(&self) -> bool {
        self.pass_root.is_some() && !self.ended.load(Ordering::SeqCst)
    }

    /// The vault root for `SyncClient` calls; [`PassError::Locked`] when locked.
    pub fn pass_root(&self) -> Result<&ProductKey, PassError> {
        if self.ended.load(Ordering::SeqCst) {
            return Err(PassError::Locked);
        }
        self.pass_root.as_ref().ok_or(PassError::Locked)
    }
}

impl From<AuthFlowError> for PassError {
    fn from(e: AuthFlowError) -> Self {
        auth_err(e)
    }
}

/// Code of a 12-word sign-in on an account that has no key binding yet (the apps ask for the password once).
pub const KEY_BINDING_MISSING: &str = "key_binding_missing";

/// Proves `master` is the signed-in account's key. First the key-proof challenge (`prove_key`); an old
/// account without a key binding (409 `key_binding_missing`) falls back to the stored recovery check
/// (`POST /v1/auth/verify-recovery-check`). A refusal is `Auth("wrong_words")`. If the fallback cannot
/// answer (no check stored for the account answers as a refusal: `Auth("key_binding_missing")`, not
/// `wrong_words`; a missing route or any other error stays an error), the key is not trusted: nothing is installed.
pub async fn prove_account_key<D: HttpDriver>(
    driver: &D,
    master: &MasterKey,
) -> Result<(), PassError> {
    use crate::error::TransportError;
    let wrong = || PassError::Auth("wrong_words".into());
    match crate::link::prove_key(driver, master).await {
        Ok(()) => Ok(()),
        Err(PassError::Auth(c)) if c == "wrong_key" => Err(wrong()),
        Err(PassError::Transport(TransportError::Http { status: 409, body }))
            if body.contains("key_binding_missing") =>
        {
            use base64::Engine as _;
            let check = beebeeb_core::opaque::compute_recovery_check(master);
            let body = serde_json::json!({
                "recovery_check": base64::engine::general_purpose::STANDARD.encode(*check),
            });
            let (status, text) = driver
                .request(
                    "POST",
                    "/v1/auth/verify-recovery-check",
                    Some(body.to_string()),
                )
                .await?;
            match status {
                200..=299 => Ok(()),
                // No binding AND no stored check (the oldest accounts): the server cannot tell right words from
                // wrong ones, so this is not "wrong_words". The host says "sign in with your password once".
                400 if text.contains("invalid_recovery_phrase") => {
                    Err(PassError::Auth(KEY_BINDING_MISSING.into()))
                }
                _ => Err(TransportError::Http { status, body: text }.into()),
            }
        }
        Err(e) => Err(e),
    }
}

/// Proves 12 words are the master key of the account `email` WITHOUT a session (a device that never
/// signed in, a restore) by sending core's phrase-recovery check to `recover-with-phrase-start` (no auth).
/// WARNING: on correct words the server STARTS A REAL ACCOUNT RECOVERY (recovery token, push, alert mail to
/// the owner) and limits it to 3 per hour. Not for a plain "are these my words" check; use
/// [`prove_account_key`] with a session for that. Nothing is stored on this side. Any refusal of the check (400/401/403/404) is `Auth("wrong_words")`; a network or
/// server error stays an error, so unproved words are never trusted.
pub async fn prove_phrase_for_email<D: HttpDriver>(
    driver: &D,
    email: &str,
    phrase: &str,
) -> Result<(), PassError> {
    use base64::Engine as _;
    let master = master_from_phrase(phrase)?;
    let check = beebeeb_core::opaque::compute_recovery_check(&master);
    let body = serde_json::json!({
        "email": beebeeb_core::auth_flow::sign_in::canonical_email(email),
        "recovery_check": base64::engine::general_purpose::STANDARD.encode(*check),
    });
    let (status, text) = driver
        .request(
            "POST",
            "/v1/auth/recover-with-phrase-start",
            Some(body.to_string()),
        )
        .await?;
    match status {
        200..=299 => Ok(()),
        400 | 401 | 403 | 404 => Err(PassError::Auth("wrong_words".into())),
        _ => Err(crate::error::TransportError::Http { status, body: text }.into()),
    }
}

/// The key the 12 words of a master key open, the way the web client reads it: the phrase is first
/// normalised through core (trim, lowercase, every run of Unicode whitespace -> one space), then core's
/// `recover_from_phrase` derives the key. Core's derivation alone is strict (lowercase words, no stray
/// whitespace), so a phrase typed with a capital, a line break or a non-breaking space from a paste
/// would be refused here while Drive accepts it. Every Pass host goes through this one function.
pub fn master_from_phrase(phrase: &str) -> Result<MasterKey, PassError> {
    let normalized = beebeeb_core::recovery::normalize_phrase(phrase);
    beebeeb_core::recovery::recover_from_phrase(&normalized)
        .map_err(|e| PassError::Auth(e.to_string()))
}

#[cfg(test)]
mod phrase_tests {
    use super::*;
    use beebeeb_core::recovery::{generate_recovery_phrase, recover_from_phrase};

    #[test]
    fn messy_phrase_opens_the_same_key_as_core_on_the_clean_one() {
        let (phrase, key) = generate_recovery_phrase().unwrap();
        let mut cap = phrase.to_uppercase();
        cap = cap.replacen(' ', "\u{00A0}", 1).replacen(' ', "\n", 1);
        let messy = format!("  {cap}\t ");
        assert!(recover_from_phrase(&messy).is_err(), "core alone is strict");
        let got = master_from_phrase(&messy).unwrap();
        assert_eq!(got.to_bytes(), key.to_bytes());
        assert_eq!(
            master_from_phrase(&phrase).unwrap().to_bytes(),
            key.to_bytes()
        );
        assert!(master_from_phrase("not a phrase").is_err());
    }
}
