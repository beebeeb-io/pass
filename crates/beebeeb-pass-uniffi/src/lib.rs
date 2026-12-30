//! UniFFI bindings for Beebeeb Pass (Swift for iOS and macOS, Kotlin for Android).
//!
//! Same surface as the wasm crate: `PassSession` (sign-in, unlock, sync, model, import) plus the
//! stateless `totp_*`, `generate_password`, `password_entropy` and `import_preview`. All crypto, merge
//! and REST mapping live in `beebeeb-pass` and `beebeeb-core`; this crate only marshals.
//!
//! Items, vault lists and results cross the boundary as JSON strings (the item model is a JSON
//! document, and the three hosts already parse it). Network is a host callback ([`HttpFetch`]): one
//! blocking request, called from the thread that called the session method, so call the session from a
//! background thread / coroutine.

mod access;
mod account;
mod attach;
mod billing;
mod autofill;
mod backup;
mod devices;
mod drive_signin;
mod driver;
mod duplicates;
mod emergency;
mod erase;
mod export;
mod health;
mod history;
mod import_push;
mod import_vaults;
mod key_entry;
mod link;
mod local;
mod lock;
mod passkey_provider;
mod prove;
mod send;
mod session;
mod share;
mod shared_card;
mod tools;
mod trash;
mod travel;
mod twin;
mod upgrade;
mod usage;
mod vault_delete;

pub use access::{PassAccess, PassState, plan_refusal, plan_refusal_in};
pub use account::{
    PassSignUp, recover_cancel, recover_finish, recover_second_factor, recover_start, sign_up_start,
};
pub use attach::AttachProgress;
pub use backup::{
    BackupInfoFfi, BackupSecretFfi, local_backup_check_file, local_backup_peek_file,
    local_backup_restore_file, local_backup_write_file, local_store_fingerprint,
};
pub use devices::revoke_with_secret;
pub use duplicates::{
    DuplicateGroupFfi, DuplicateItemFfi, DuplicateMergeOutcome, DuplicateTrashed, DuplicateUndoOutcome,
};
pub use driver::{FetchError, HttpBytesReply, HttpFetch, HttpReply};
pub use erase::{EraseOutcome, EraseScan};
pub use export::{ExportReport, MissingFile};
pub use health::strength;
pub use import_push::{ImportClock, ImportProgress};
pub use local::{
    LocalCreate, LocalStorage, PasswordCheckFfi, local_exists, local_has_secret,
    local_password_check,
};
pub use lock::{AttemptState, pin_valid};
pub use prove::AccountEntry;
pub use send::send_open;
pub use session::{
    CleanupOutcome, CleanupScan, CopyItem, CopyRow, ImportOutcome, ImportPlanCounts, ItemNow,
    PassSession, SavedItem, SignInResult, SyncResult, VaultCreated, new_id,
};
pub use tools::*;
pub use trash::{TrashErased, TrashSweepAsk, TrashSweepHost, TrashSweepOutcome, trash_watch_pause};
pub use upgrade::{
    AccountVaultFfi, DowngradePlanFfi, DowngradeReportFfi, DuplicateFfi, DuplicateRuleFfi,
    EraseGuard, PlanVaultFfi, ProgressSink, SkippedVaultFfi, UpgradePlanFfi, UpgradeTargetFfi,
    VerifyReportFfi,
};

uniffi::setup_scaffolding!();

/// Errors the hosts see. `Conflict` carries the server revision so the UI can re-pull and retry.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PassFfiError {
    #[error("conflict: server is at revision {current_revision}")]
    Conflict { current_revision: u64 },
    #[error("{message}")]
    Failed { message: String },
    /// The words are not the master key of that account (code `master_key_mismatch`).
    #[error("master_key_mismatch")]
    MasterKeyMismatch,
}

impl PassFfiError {
    /// Stub error of the core-track exports until their task fills them in.
    pub(crate) fn not_implemented(what: &str) -> Self {
        Self::Failed {
            message: format!("not implemented: {what}"),
        }
    }

    pub(crate) fn msg<E: std::fmt::Display>(e: E) -> Self {
        Self::Failed {
            message: e.to_string(),
        }
    }
}

/// A host callback failed with an error that is not a `PassFfiError` (Swift: a file write on a full disk). Without this,
/// uniffi panics, and the panic skips the store's rollback.
impl From<uniffi::UnexpectedUniFFICallbackError> for PassFfiError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::msg(e.reason)
    }
}

impl From<beebeeb_pass::PassError> for PassFfiError {
    fn from(e: beebeeb_pass::PassError) -> Self {
        match e {
            beebeeb_pass::PassError::Transport(beebeeb_pass::TransportError::Conflict {
                current_revision,
            }) => Self::Conflict { current_revision },
            // A same-field clash the merge could not combine (the item and fields are not shown to the user): the
            // host's calm conflict copy, not the raw error text. The revision is unknown here; hosts refetch it.
            beebeeb_pass::PassError::Conflict { .. } => Self::Conflict {
                current_revision: 0,
            },
            // The host's storage or its lock file. "exception" makes the hosts show their own sentence, not this text.
            beebeeb_pass::PassError::Cache(e) => Self::msg(format!("storage exception: {e}")),
            e => Self::msg(e),
        }
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Drives a future that only awaits the (blocking) host callback, so it is ready on the first poll.
pub(crate) fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}
