//! The platform unlock as a key, not a gate.
//!
//! Hello creates a hardware-backed RSA key pair (`KeyCredentialManager`); using it asks the person for face,
//! finger or PIN. We sign one fixed challenge with it. RSA PKCS#1 v1.5 signatures are deterministic, so the same
//! credential gives the same signature every time, and nobody without Hello can produce it. Its SHA-256 is the
//! 32-byte secret that core's `seal_master_key` wraps the master key under (see `keybag`). So the master key is
//! protected by Hello: a consent prompt over a key sitting on disk would not be.
//!
//! On macOS the same API is Touch ID (`touchid.rs`). Elsewhere there is no Hello: `availability` says so and `secret` refuses, and the password is the way in.
//! The calls block until the person answers: run them on a worker thread, never the UI thread.

use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelloError {
    /// This PC has no Hello, or it is not set up.
    Unavailable,
    /// The person dismissed the prompt.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    Cancelled,
    /// Hello answered with something unusable (credential removed, key gone, driver error).
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
    Failed,
}

/// Names the credential in the sealed blob's context, so a blob made for one credential never opens for another.
pub const CREDENTIAL_ID: &[u8] = b"windows-hello:beebeeb-pass-unlock";

/// Debug demo only: use a separate Hello credential name so the demo never replaces the real one.
#[cfg(debug_assertions)]
pub static DEMO_CREDENTIAL: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The secret to wrap the master key under: made fresh when `enroll` (a new Hello credential replaces any old
/// one), re-derived from the existing credential otherwise.
pub fn secret(enroll: bool) -> Result<Zeroizing<[u8; 32]>, HelloError> {
    imp::secret(enroll)
}

/// The existing secret, for a confirmation: the Touch ID prompt says `reason`. Windows Hello takes no text.
pub fn secret_for(reason: &str) -> Result<Zeroizing<[u8; 32]>, HelloError> {
    imp::secret_for(reason)
}

pub fn availability() -> Availability {
    imp::availability()
}

/// The last Windows error text behind a `HelloError::Failed`, for logs and screenshot runs (empty off Windows).
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn detail() -> String {
    imp::detail()
}

#[cfg(windows)]
mod imp {
    use super::{Availability, HelloError};
    use windows::Security::Credentials::{
        KeyCredential, KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialStatus,
    };
    use windows::Security::Cryptography::CryptographicBuffer;
    use windows::core::{Array, HSTRING};
    use zeroize::Zeroizing;

    const CREDENTIAL: &str = "beebeeb-pass-unlock";
    const CHALLENGE: &[u8] = b"beebeeb/pass/hello-unlock/v1";

    static DETAIL: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

    pub fn detail() -> String {
        DETAIL.lock().map(|d| d.clone()).unwrap_or_default()
    }

    fn say(what: String) {
        if let Ok(mut d) = DETAIL.lock() {
            *d = what;
        }
    }

    fn failed<E: std::fmt::Debug>(e: E) -> HelloError {
        say(format!("{e:?}"));
        HelloError::Failed
    }

    pub fn availability() -> Availability {
        match KeyCredentialManager::IsSupportedAsync().and_then(|op| op.join()) {
            Ok(true) => Availability::Available,
            _ => Availability::Unavailable,
        }
    }

    fn status(s: KeyCredentialStatus) -> Result<(), HelloError> {
        match s {
            KeyCredentialStatus::Success => Ok(()),
            KeyCredentialStatus::UserCanceled => Err(HelloError::Cancelled),
            KeyCredentialStatus::NotFound | KeyCredentialStatus::UserPrefersPassword => {
                Err(HelloError::Unavailable)
            }
            other => {
                say(format!("KeyCredentialStatus {}", other.0));
                Err(HelloError::Failed)
            }
        }
    }

    fn credential(enroll: bool) -> Result<KeyCredential, HelloError> {
        #[cfg(debug_assertions)]
        let demo = super::DEMO_CREDENTIAL.load(std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(debug_assertions))]
        let demo = false;
        let name = HSTRING::from(if demo {
            "beebeeb-pass-demo-unlock"
        } else {
            CREDENTIAL
        });
        let found = if enroll {
            KeyCredentialManager::RequestCreateAsync(
                &name,
                KeyCredentialCreationOption::ReplaceExisting,
            )
        } else {
            KeyCredentialManager::OpenAsync(&name)
        }
        .and_then(|op| op.join())
        .map_err(failed)?;
        status(found.Status().map_err(failed)?)?;
        found.Credential().map_err(failed)
    }

    pub fn secret_for(_reason: &str) -> Result<Zeroizing<[u8; 32]>, HelloError> {
        secret(false)
    }

    pub fn secret(enroll: bool) -> Result<Zeroizing<[u8; 32]>, HelloError> {
        if availability() != Availability::Available {
            return Err(HelloError::Unavailable);
        }
        let key = credential(enroll)?;
        let challenge = CryptographicBuffer::CreateFromByteArray(CHALLENGE).map_err(failed)?;
        let signed = key
            .RequestSignAsync(&challenge)
            .and_then(|op| op.join())
            .map_err(failed)?;
        status(signed.Status().map_err(failed)?)?;
        let buffer = signed.Result().map_err(failed)?;
        let mut signature = Array::<u8>::new();
        CryptographicBuffer::CopyToByteArray(&buffer, &mut signature).map_err(failed)?;
        if signature.is_empty() {
            return Err(HelloError::Failed);
        }
        let digest = beebeeb_core::hash::sha256(&signature);
        let mut out = Zeroizing::new([0u8; 32]);
        out.copy_from_slice(&digest);
        Ok(out)
    }
}

#[cfg(target_os = "macos")]
#[path = "touchid.rs"]
mod touchid;

#[cfg(target_os = "macos")]
mod imp {
    use super::touchid;
    use super::{Availability, HelloError};
    use zeroize::Zeroizing;

    pub fn availability() -> Availability {
        touchid::availability()
    }

    pub fn detail() -> String {
        touchid::detail()
    }

    pub fn secret(enroll: bool) -> Result<Zeroizing<[u8; 32]>, HelloError> {
        touchid::secret(enroll)
    }

    pub fn secret_for(reason: &str) -> Result<Zeroizing<[u8; 32]>, HelloError> {
        touchid::secret_for(reason)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::{Availability, HelloError};
    use zeroize::Zeroizing;

    pub fn availability() -> Availability {
        Availability::Unavailable
    }

    pub fn detail() -> String {
        String::new()
    }

    pub fn secret_for(_reason: &str) -> Result<Zeroizing<[u8; 32]>, HelloError> {
        Err(HelloError::Unavailable)
    }

    pub fn secret(_enroll: bool) -> Result<Zeroizing<[u8; 32]>, HelloError> {
        Err(HelloError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn without_windows_there_is_no_hello_and_no_secret() {
        assert_eq!(super::availability(), super::Availability::Unavailable);
        assert_eq!(
            super::secret(false).err(),
            Some(super::HelloError::Unavailable)
        );
        assert_eq!(
            super::secret(true).err(),
            Some(super::HelloError::Unavailable)
        );
    }
}
