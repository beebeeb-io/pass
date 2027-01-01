//! Sign-up, recovery, step-up, account deletion. Mirrors wasm `account.rs`.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, MutexGuard};

use beebeeb_core::recovery_flow::unknown_word_positions;
use beebeeb_pass::account::{self, SignUp};
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::password_copy;
use beebeeb_pass::{PassError, TransportError};
use zeroize::Zeroizing;

use crate::driver::{HttpFetch, NativeDriver};
use crate::link::on_worker;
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

/// Codes of a [`recover_finish`] that did not end signed in and is not a plain "nothing changed".
const SECOND_FACTOR: &str = "second_factor_required";
const CHANGED: &str = "password_changed";
const UNSURE: &str = "recovery_unsure";

/// Where a recovery stands between two calls of the host.
enum Step {
    /// Core holds the proven words and takes a password.
    Ready,
    /// Core's flow is spent and the password is not changed: the words are proved again first.
    Restart,
    /// The new password was sent and no answer came: signing in with it tells.
    Unsure,
    /// The password is changed; the account's two-step code comes next.
    Code(Box<AuthSession<NativeDriver>>),
}

/// The recovery in progress. The words stay until it ends or is cancelled: a retry and the unlock need them.
struct Recovery {
    driver: NativeDriver,
    email: String,
    phrase: Zeroizing<String>,
    step: Step,
}

/// Core keeps its half in a thread-local, so every call here runs on the crate's one worker thread.
static RECOVERING: Mutex<Option<Recovery>> = Mutex::new(None);

fn recovering() -> MutexGuard<'static, Option<Recovery>> {
    RECOVERING.lock().unwrap_or_else(|e| e.into_inner())
}

const REGISTER_PATH: &str = "/v1/auth/recover-opaque-register";
const FINALIZE_PATH: &str = "/v1/auth/recover-with-phrase-finalize";

/// The driver of one `recover_finish`: notes what core's error does not say (did the new password leave, what came
/// back, was there a connection at all) and the session token.
struct Watch {
    driver: NativeDriver,
    offline: Cell<bool>,
    /// The answer to the request that changes the password: its status, or None when no answer came.
    sent: Cell<Option<Option<u16>>>,
    token: RefCell<Option<Zeroizing<String>>>,
}

impl HttpDriver for Watch {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let r = self.driver.request(method, path, body).await;
        if path == FINALIZE_PATH {
            self.sent
                .set(Some(r.as_ref().ok().map(|(status, _)| *status)));
        } else if r.is_err() {
            self.offline.set(true);
        }
        // Core takes another password after a refusal of this step, not after a transport error. Nothing changed
        // on the server either way, so the lost request reads as "unavailable" and the proven words stay good
        // (the server allows 3 recoveries an hour).
        if path == REGISTER_PATH && r.is_err() {
            return Ok((503, String::new()));
        }
        r
    }

    fn set_session_token(&self, token: Option<&str>) {
        *self.token.borrow_mut() = token.map(|t| Zeroizing::new(t.to_string()));
        self.driver.set_session_token(token);
    }
}

fn is_code(e: &PassError, code: &str) -> bool {
    matches!(e, PassError::Auth(c) if c == code)
}

/// What a sign-in with the new password said.
enum Settled {
    Open(R<Arc<PassSession>>),
    Code,
    /// The server does not know this password.
    Refused,
    Unknown,
}

impl Recovery {
    fn finish(&mut self, password: &str) -> R<Arc<PassSession>> {
        if matches!(self.step, Step::Unsure) {
            match self.settle(password) {
                Settled::Open(r) => return r,
                Settled::Code => return Err(PassFfiError::msg(SECOND_FACTOR)),
                Settled::Unknown => return Err(PassFfiError::msg(UNSURE)),
                Settled::Refused => self.step = Step::Restart,
            }
        }
        let mut again = false;
        loop {
            if !matches!(self.step, Step::Ready) {
                again = true;
                self.prove_again()?;
            }
            let watch = Watch {
                driver: self.driver.clone(),
                offline: Cell::new(false),
                sent: Cell::new(None),
                token: RefCell::new(None),
            };
            let Err(e) = block_on(account::recover_finish(&watch, password)) else {
                let mut auth = AuthSession::new(self.driver.clone());
                match watch.token.borrow().as_ref() {
                    Some(t) => auth.adopt_session(t),
                    None => return Err(PassFfiError::msg(CHANGED)),
                }
                return self.open(auth);
            };
            let expired = is_code(&e, "recovery_expired");
            match watch.sent.get() {
                None if watch.offline.get() => {
                    return Err(PassFfiError::msg("network: no connection"));
                }
                None if !again && (expired || is_code(&e, "wrong_state")) => {
                    self.step = Step::Restart;
                }
                None => return Err(e.into()),
                Some(answer)
                    if is_code(&e, "sign_in_required")
                        || answer.is_some_and(|s| (200..300).contains(&s)) =>
                {
                    // Changed. With two-step on, or from an older server, there is no session yet.
                    return match self.settle(password) {
                        Settled::Open(r) => r,
                        Settled::Code => Err(PassFfiError::msg(SECOND_FACTOR)),
                        Settled::Refused | Settled::Unknown => Err(PassFfiError::msg(CHANGED)),
                    };
                }
                Some(answer) if answer.is_none_or(|s| s >= 500) => {
                    self.step = Step::Unsure;
                    return match self.settle(password) {
                        Settled::Open(r) => r,
                        Settled::Code => Err(PassFfiError::msg(SECOND_FACTOR)),
                        Settled::Unknown => Err(PassFfiError::msg(UNSURE)),
                        Settled::Refused => {
                            self.step = Step::Restart;
                            Err(e.into())
                        }
                    };
                }
                Some(_) => {
                    self.step = Step::Restart;
                    if again || !expired {
                        return Err(e.into());
                    }
                }
            }
        }
    }

    /// Core's flow is spent: proves the words again. They were right before, so a refusal now is the server's
    /// limit on recoveries (it answers that as wrong words).
    fn prove_again(&mut self) -> R<()> {
        block_on(account::recover_start(
            &self.driver,
            &self.email,
            &self.phrase,
        ))
        .map_err(|e| {
            if is_code(&e, "phrase_not_accepted") {
                PassFfiError::msg("rate_limited")
            } else {
                e.into()
            }
        })?;
        self.step = Step::Ready;
        Ok(())
    }

    /// Signs in with the new password. `Code` leaves the half-done sign-in in `step`.
    fn settle(&mut self, password: &str) -> Settled {
        // Core keeps its half (the master key) after a lost answer or a 5xx. From here a sign-in decides, and a new try
        // starts from the words again (`prove_again`), so that half is never used any more.
        forget_in_core();
        let mut auth = AuthSession::new(self.driver.clone());
        match block_on(auth.sign_in(&self.email, password)) {
            Ok(SignInOutcome::SignedIn) => Settled::Open(self.open(auth)),
            Ok(SignInOutcome::SecondFactor) => {
                self.step = Step::Code(Box::new(auth));
                Settled::Code
            }
            Err(e) if is_code(&e, "invalid_credentials") => Settled::Refused,
            Err(_) => Settled::Unknown,
        }
    }

    /// The password is changed and `auth` signed in: proves the key for this session (a server can refuse vault
    /// calls without it) and unlocks. A failure is `password_changed`: a normal sign-in goes on from there.
    fn open(&self, mut auth: AuthSession<NativeDriver>) -> R<Arc<PassSession>> {
        block_on(async {
            match auth.unlock_with_phrase_proved(&self.phrase).await {
                Ok(()) => Ok(()),
                Err(_) => auth.unlock_with_phrase_proved(&self.phrase).await,
            }
        })
        .map_err(|_| PassFfiError::msg(CHANGED))?;
        Ok(PassSession::from_auth(auth, self.driver.clone()))
    }
}

/// Forgot password, step 1: proves the 12 words for `email`; nothing changes yet. A word that is no master-key word
/// fails `wrong_words:<position>` before anything is sent.
#[uniffi::export]
pub fn recover_start(fetch: Arc<dyn HttpFetch>, email: String, phrase: String) -> R<()> {
    let phrase = Zeroizing::new(phrase);
    on_worker(move || {
        *recovering() = None;
        let driver = NativeDriver::new(fetch);
        block_on(account::recover_start(&driver, &email, &phrase)).map_err(|e| {
            let words: Vec<&str> = phrase.split_whitespace().collect();
            match unknown_word_positions(&words).first() {
                Some(i) if is_code(&e, "invalid_phrase") => {
                    PassFfiError::msg(format!("wrong_words:{}", i + 1))
                }
                _ => e.into(),
            }
        })?;
        *recovering() = Some(Recovery {
            driver,
            email,
            phrase,
            step: Step::Ready,
        });
        Ok(())
    })
}

/// Step 2: sets the new password; returns the signed-in, unlocked session. After an error the same call can be made
/// again. The password is NOT changed, except on: `second_factor_required` (changed; go on with
/// `recover_second_factor`), `password_changed` (changed; sign in normally) and `recovery_unsure` (no answer came: call
/// again with the SAME password to find out).
#[uniffi::export]
pub fn recover_finish(new_password: String) -> R<Arc<PassSession>> {
    let password = Zeroizing::new(new_password);
    on_worker(move || {
        let mut g = recovering();
        let s = g.as_mut().ok_or_else(wrong_state)?.finish(&password)?;
        *g = None;
        Ok(s)
    })
}

/// After `second_factor_required`: the 6-digit or backup code; returns the signed-in, unlocked session. A wrong code
/// or no connection can be tried again.
#[uniffi::export]
pub fn recover_second_factor(code: String) -> R<Arc<PassSession>> {
    on_worker(move || {
        let mut g = recovering();
        let r = g.as_mut().ok_or_else(wrong_state)?;
        let Step::Code(auth) = &mut r.step else {
            return Err(wrong_state());
        };
        // A code that was right is spent: a retry after a lost connection goes on from the sign-in it gave.
        if !auth.is_signed_in() {
            block_on(auth.verify_second_factor(&code))?;
        }
        block_on(auth.unlock_with_phrase_proved(&r.phrase))?;
        match g.take() {
            Some(Recovery {
                driver,
                step: Step::Code(auth),
                ..
            }) => Ok(PassSession::from_auth(*auth, driver)),
            _ => Err(wrong_state()),
        }
    })
}

/// Core has no cancel call; a start drops the flow it holds before its first request. On the worker thread only.
fn forget_in_core() {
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
    let _ = block_on(account::recover_start(&Nowhere, "", ""));
}

/// The person left the recovery: forgets the words, here and in core.
#[uniffi::export]
pub fn recover_cancel() {
    on_worker(|| {
        *recovering() = None;
        forget_in_core();
    })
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
    /// `delete_already_scheduled`, `delete_email_failed`, `store_renewal_unconfirmed` (tell the person, then the
    /// same token again with `store_renewal_known`; see `account::request_delete_with`).
    pub fn request_account_delete(
        &self,
        confirm_token: String,
        code: Option<String>,
        store_renewal_known: bool,
    ) -> R<String> {
        let d = self.ga()?.driver.clone();
        let sent = block_on(account::request_delete_with(
            &d,
            &confirm_token,
            account::DeleteOptions {
                code: code.as_deref(),
                store_renewal_known,
            },
        ))?;
        Ok(sent.link_expires_at.unwrap_or_default())
    }

    /// After a password sign-in: opens the server's password copy with `password`, proves the key against the
    /// account and unlocks. `false` (nothing installed, still signed in): no copy, an older server, a copy that
    /// does not open or a key that is not the account's. A password that opened it is a right one: the
    /// count of tries starts again.
    pub fn open_password_copy(&self, password: String) -> R<bool> {
        let mut g = self.ga()?;
        let opened = block_on(password_copy::open_password_copy(&mut g.auth, &password))?;
        if opened {
            beebeeb_pass::lock::reset_attempts();
        }
        Ok(opened)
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
        let (sealed, _) = block_on(password_copy::change_password(
            &mut g.auth,
            &current,
            &next,
            sign_out_others,
        ))?;
        Ok(sealed)
    }

    /// Requests account deletion with the token `step_up` returned.
    pub fn delete_account(&self, confirm_token: String) -> R<()> {
        let d = self.ga()?.driver.clone();
        Ok(block_on(account::delete_account_with(&d, &confirm_token))?)
    }
}
