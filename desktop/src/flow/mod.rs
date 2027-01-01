//! The jobs behind the buttons. Each one blocks on the network or on Argon2, so the app runs them on a worker
//! thread (`app::State::spawn`) and takes the answer from its inbox. Plain functions over a shared `Session`
//! and the data folder, so the tests drive them directly.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use beebeeb_core::retry::{RetryOutcome, RetryPolicy};
use beebeeb_pass::auth::SignInOutcome;
use beebeeb_pass::error::PassError;
use beebeeb_pass::model::Item;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::hello::{self, HelloError};
use crate::keybag::{KeyError, Keybag};
use crate::session::{Session, Snapshot, is_offline, is_unauthorized};
use crate::store::OpenVault;
use beebeeb_pass::error::TransportError;

pub mod pull;

mod account;
mod attachments;
mod auth;
pub mod backup;
pub mod continue_as;
pub mod downgrade;
mod editor;
pub mod emergency;
mod export;
mod generator;
pub mod health;
mod history;
mod import;
mod item;
pub mod key_entry;
pub mod link;
mod list;
pub mod local;
mod lock;
mod plan;
mod quick;
pub mod send;
mod settings;
pub mod share;
pub mod travel;
pub mod upgrade;

pub use account::*;
pub use attachments::*;
pub use auth::*;
pub use export::*;
pub use history::*;
pub use import::*;
pub use item::*;
pub use list::*;
pub use lock::*;
pub use plan::*;
pub use pull::*;

pub type Shared = Arc<Mutex<Session>>;

/// `Fail::Failed` where nothing was being opened: its own words are about opening a vault.
pub const COULDNT: &str = "Beebeeb couldn't do that. Try again.";

/// Why a job failed, in terms the person can act on.
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    WrongPassword,
    /// Sign-in refused (wrong email or password, or the server said no).
    Auth,
    WrongCode,
    /// The code came after the server's five minutes: only the password starts a new try.
    CodeTooLate,
    /// The lock screen's password was changed elsewhere and the account has a second step: ask for the code.
    NeedsCode,
    /// The password was changed elsewhere and the server has no copy to open: ask for the 12 words once.
    NeedsWords,
    /// Sign-in answered 429 (PM-A21).
    RateLimited,
    /// Sign-in refused because the account was deleted (PM-A63).
    AccountDeleted,
    BadPhrase,
    /// The master key is valid but does not open this account's vault.
    WrongKey,
    NoNetwork,
    /// The typed password does not open the key on this device, and the server could not be asked whether it was changed.
    NotChecked,
    /// A change could not reach the server.
    NotSaved,
    Hello(HelloError),
    Expired,
    /// Wrong PIN; this many of 3 tries are left.
    WrongPin(u8),
    /// Third wrong PIN: the server deleted it and ended the session.
    PinGone,
    Disk,
    Failed,
    /// The server answered 404/405/501 to a Pass call: it has no Pass API (yet). The master key is not at fault.
    NoPassApi,
    /// The same 404 on a write to an item: the vault was open here, and is gone from the account now.
    VaultGone,
    /// Travel mode hides vaults of the account, so nothing can be copied into it.
    TravelMode,
    /// Turn on sync: the vault of the account that this one would go into belongs to someone else.
    NotYourVault,
    /// Turn on sync: others can open every vault of the account that the 12 words could go into.
    SharedVault,
    /// Pass is off for this account (closed beta): 403 `pass_not_enabled`.
    NotEnabled,
    /// The plan does not allow this any more: read-only or offline (`beebeeb_pass::access`).
    PlanEnded,
    /// The session ended and the account has a second step: ask for the code to sync again.
    CodeAgain,
    /// The server refused a change of emergency access because of the plan.
    NoPlan,
    /// The entry "Beebeeb Pass" in a vault of someone else.
    NotYourEntry,
    /// Not everything that had to be stored first could be stored.
    Unfinished,
    /// The item was written by a later version of Pass: this one changes nothing of it.
    NewerVersion,
}

/// Copy that names the platform ("Touch ID", "this Mac") is built once per distinct text and kept, so `words`
/// can stay `&'static str`.
pub(crate) fn interned(text: String) -> &'static str {
    static SEEN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(s) = seen.iter().find(|s| **s == text) {
        return s;
    }
    let s: &'static str = Box::leak(text.into_boxed_str());
    seen.push(s);
    s
}

/// Names the folder Pass tried to write, so a refused write (a sandboxed app, a read-only folder) has a cause.
/// On macOS only; Windows keeps the plain sentence.
fn disk_words() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        let dir = crate::keybag::data_dir();
        interned(format!(
            "Beebeeb couldn't save the local copy on {} in {}. Check that this app may write to that folder.",
            crate::platform::device_name(),
            dir.display()
        ))
    }
    #[cfg(not(target_os = "macos"))]
    interned(format!(
        "Beebeeb couldn't save the local copy on {}.",
        crate::platform::device_name()
    ))
}

impl Fail {
    pub fn words(&self) -> &'static str {
        match self {
            Fail::WrongPassword => "That password isn't right.",
            Fail::Auth => "Beebeeb couldn't sign you in. Check your email and password.",
            Fail::WrongCode => "That code isn't right.",
            Fail::CodeTooLate => "That took too long. Go back and enter your password again.",
            Fail::NeedsCode | Fail::CodeAgain => "Enter the code from your authenticator app.",
            Fail::NeedsWords => {
                "Your password was changed on another device. Enter your 12 words once to open Pass here."
            }
            Fail::RateLimited => "Too many attempts. Wait a minute, then try again.",
            Fail::AccountDeleted => "This Beebeeb account was deleted.",
            Fail::BadPhrase => {
                "That is not a valid master key. Check the 12 words and their order."
            }
            Fail::WrongKey => {
                "These words don't match your master key. Check them against what you saved."
            }
            Fail::NoNetwork => "Beebeeb can't be reached. Check your connection.",
            Fail::NotChecked => {
                "That password doesn't open Pass here, and Beebeeb can't be reached to check it."
            }
            Fail::NotSaved => "You're offline. That change wasn't saved.",
            Fail::Hello(HelloError::Cancelled) => interned(format!(
                "{} was cancelled. Use your password instead.",
                crate::platform::unlock_name()
            )),
            Fail::Hello(_) => interned(format!(
                "{} couldn't unlock Pass. Use your password instead.",
                crate::platform::unlock_name()
            )),
            Fail::WrongPin(2) => "That PIN isn't right. 2 tries left.",
            Fail::WrongPin(1) => "That PIN isn't right. 1 try left.",
            Fail::WrongPin(_) => "That PIN isn't right.",
            Fail::PinGone => "Too many wrong PINs. The PIN was removed; use your password.",
            Fail::Expired => "Your session ended. Lock Pass, then unlock it with your password.",
            Fail::Disk => disk_words(),
            Fail::Failed => "Beebeeb couldn't open the vault. Nothing was unlocked.",
            Fail::NotEnabled => "Pass isn't enabled for your account yet.",
            Fail::PlanEnded => "Your plan has ended.",
            Fail::NoPlan => "Pass isn't part of your plan right now, so this can't be changed.",
            Fail::NotYourEntry => "Only the owner of this vault can change this entry.",
            Fail::Unfinished => "Pass couldn't finish this. Check your connection, then try again.",
            Fail::NewerVersion => "This item needs a newer version of Pass. Nothing was changed.",
            Fail::TravelMode => "Travel mode is on in your account. Turn it off, then try again.",
            Fail::NotYourVault => {
                "That vault is shared with other people, so your vault can't be copied into it."
            }
            Fail::SharedVault => {
                "Others can open that vault, so your 12 words can't go into it. Make a vault in your account that only you can open, then try again."
            }
            Fail::VaultGone => "This vault is no longer available. Nothing was changed.",
            Fail::NoPassApi => {
                "This Beebeeb server has no Pass API yet, so the vault can't be opened. Your master key was not the problem."
            }
        }
    }
}

fn fail(e: &PassError) -> Fail {
    match e {
        _ if e.is_pass_not_enabled() => Fail::NotEnabled,
        _ if e.plan_refusal().is_some() => Fail::PlanEnded,
        _ if is_offline(e) => Fail::NoNetwork,
        _ if is_unauthorized(e) => Fail::Expired,
        PassError::Decrypt => Fail::WrongKey,
        PassError::Transport(TransportError::Http {
            status: 404 | 405 | 501,
            ..
        }) => Fail::NoPassApi,
        PassError::Auth(c)
            if c == beebeeb_pass::upgrade::TRAVEL_MODE_ON
                || c == beebeeb_pass::travel::TRAVEL_MODE =>
        {
            Fail::TravelMode
        }
        PassError::Auth(c) if c == beebeeb_pass::model::KEY_ENTRY_NOT_YOURS => Fail::NotYourEntry,
        PassError::Auth(c) if c == beebeeb_pass::model::KEY_ENTRY_OPEN => Fail::Unfinished,
        PassError::Auth(c) if c == beebeeb_pass::upgrade::NOT_YOUR_VAULT => Fail::NotYourVault,
        PassError::Auth(c) if c == beebeeb_pass::model::KEY_ENTRY_PROTECTED => Fail::SharedVault,
        PassError::Auth(_) => Fail::Auth,
        PassError::Format(m) if m == "this item needs a newer version of the app" => Fail::NewerVersion,
        _ => Fail::Failed,
    }
}

fn fail_write(e: &PassError) -> Fail {
    if e.plan_refusal().is_some() {
        Fail::PlanEnded
    } else if is_offline(e) {
        Fail::NotSaved
    } else {
        fail(e)
    }
}

fn lock(s: &Shared) -> MutexGuard<'_, Session> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What an unlock or sign-in hands back to the window.
pub struct Opened {
    pub vault: OpenVault,
    /// Set when a keybag was written (first sign-in) or re-sealed (new session token).
    pub keybag: Option<Keybag>,
    /// A line to show beside the vault (offline copy, session ended).
    pub note: Option<&'static str>,
}

fn persist(
    dir: &Path,
    result: Result<(OpenVault, Snapshot), PassError>,
) -> Result<OpenVault, Fail> {
    let (vault, snap) = result.map_err(|e| fail_write(&e))?;
    if !snap.is_empty() {
        let _ = snap.save(dir);
    }
    Ok(vault)
}

#[cfg(test)]
mod fail_map_tests {
    use super::*;

    #[test]
    fn missing_pass_api_is_not_a_wrong_phrase() {
        let http = |status| {
            PassError::Transport(TransportError::Http {
                status,
                body: String::new(),
            })
        };
        assert_eq!(fail(&http(404)), Fail::NoPassApi);
        assert_ne!(Fail::NoPassApi.words(), Fail::WrongKey.words());
        assert_eq!(fail(&PassError::Decrypt), Fail::WrongKey);
    }
}
