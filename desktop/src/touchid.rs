//! Touch ID as a key, not a gate (macOS).
//!
//! A random 32-byte secret lives in the Keychain as a generic password whose access control is
//! user presence: reading it makes the system ask for Touch ID or the Mac login password (a Mac without a
//! working sensor still gets in). Items made under the older biometry-only control live under `OLD_SERVICE`;
//! they are never read again (the next password unlock offers Touch ID anew and `create` deletes them). The secret is what core's
//! `seal_master_key` wraps the master key under (see `keybag`), exactly like the platform-unlock secret.
//! The calls block until the person answers: run them on a worker thread, never the UI thread.

use super::{Availability, HelloError};
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_local_authentication::{LAContext, LAPolicy};
use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};
use security_framework::passwords::{
    PasswordOptions, delete_generic_password_options, generic_password,
    set_generic_password_options,
};
use security_framework::passwords_options::AccessControlOptions;
use security_framework::random::SecRandom;
use std::sync::Mutex;
use zeroize::Zeroizing;

const SERVICE: &str = "io.beebeeb.pass.touchid.up";
const OLD_SERVICE: &str = "io.beebeeb.pass.touchid";
const DEMO_SERVICE: &str = "io.beebeeb.pass.touchid.demo.up";
const ACCOUNT: &str = "unlock-secret";

// OSStatus values the Keychain answers with (Security/SecBase.h).
const ERR_USER_CANCELED: i32 = -128;
const ERR_AUTH_FAILED: i32 = -25293;
const ERR_ITEM_NOT_FOUND: i32 = -25300;

static DETAIL: Mutex<String> = Mutex::new(String::new());

pub fn detail() -> String {
    DETAIL.lock().map(|d| d.clone()).unwrap_or_default()
}

fn say(what: String) {
    if let Ok(mut d) = DETAIL.lock() {
        *d = what;
    }
}

/// Which Keychain answer means what to the person: dismissing the prompt is `Cancelled`; a missing item (never
/// enrolled, or a finger was added or removed since) is `Unavailable`; everything else is `Failed`.
fn map_status(code: i32) -> HelloError {
    match code {
        ERR_USER_CANCELED | ERR_AUTH_FAILED => HelloError::Cancelled,
        ERR_ITEM_NOT_FOUND => HelloError::Unavailable,
        _ => HelloError::Failed,
    }
}

fn failed(e: security_framework::base::Error) -> HelloError {
    say(format!("{e}"));
    map_status(e.code())
}

/// Exactly 32 bytes or nothing: a short or long item was not made by us.
fn to_secret(bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, HelloError> {
    let fixed: [u8; 32] = bytes.try_into().map_err(|_| HelloError::Failed)?;
    Ok(Zeroizing::new(fixed))
}

fn service() -> &'static str {
    #[cfg(debug_assertions)]
    if super::DEMO_CREDENTIAL.load(std::sync::atomic::Ordering::Relaxed) {
        return DEMO_SERVICE;
    }
    SERVICE
}

fn options(service: &str) -> PasswordOptions {
    let mut o = PasswordOptions::new_generic_password(service, ACCOUNT);
    o.use_protected_keychain();
    o
}

pub fn availability() -> Availability {
    let context = unsafe { LAContext::new() };
    match unsafe { context.canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication) } {
        Ok(()) => Availability::Available,
        Err(_) => Availability::Unavailable,
    }
}

pub fn secret(enroll: bool) -> Result<Zeroizing<[u8; 32]>, HelloError> {
    if availability() != Availability::Available {
        return Err(HelloError::Unavailable);
    }
    if enroll {
        create(service())
    } else {
        read(service())
    }
}

/// `secret(false)` with our own words in the prompt: the same item, read through an `LAContext`.
pub fn secret_for(reason: &str) -> Result<Zeroizing<[u8; 32]>, HelloError> {
    if availability() != Availability::Available {
        return Err(HelloError::Unavailable);
    }
    let context = unsafe { LAContext::new() };
    unsafe { context.setLocalizedReason(&NSString::from_str(reason)) };
    let mut query = ItemSearchOptions::new();
    query
        .class(ItemClass::generic_password())
        .service(service())
        .account(ACCOUNT)
        .load_data(true)
        .ignore_legacy_keychains();
    // SAFETY: `into_raw` hands over our one retain, and the query releases it when dropped. (The typed setter
    // wants a Core Foundation type, which objc2's LAContext is not.)
    #[allow(deprecated)]
    unsafe {
        query.authentication_context(Retained::into_raw(context).cast());
    }
    match query.search().map_err(failed)?.pop() {
        Some(SearchResult::Data(bytes)) => to_secret(&Zeroizing::new(bytes)),
        _ => Err(HelloError::Failed),
    }
}

fn create(service: &str) -> Result<Zeroizing<[u8; 32]>, HelloError> {
    let mut fresh = Zeroizing::new([0u8; 32]);
    SecRandom::default()
        .copy_bytes(&mut fresh[..])
        .map_err(|_| HelloError::Failed)?;
    // The biometry-only item of an earlier version goes; deleting needs no prompt.
    let _ = delete_generic_password_options(options(OLD_SERVICE));
    // A new enrolment replaces any old secret; a missing one is fine.
    if let Err(e) = delete_generic_password_options(options(service))
        && e.code() != ERR_ITEM_NOT_FOUND
    {
        return Err(failed(e));
    }
    let mut o = options(service);
    o.set_access_control_options(AccessControlOptions::USER_PRESENCE);
    set_generic_password_options(&fresh[..], o).map_err(failed)?;
    Ok(fresh)
}

fn read(service: &str) -> Result<Zeroizing<[u8; 32]>, HelloError> {
    let bytes = Zeroizing::new(generic_password(options(service)).map_err(failed)?);
    to_secret(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_the_prompt_is_cancelled_so_the_password_takes_over() {
        assert_eq!(map_status(ERR_USER_CANCELED), HelloError::Cancelled);
        assert_eq!(map_status(ERR_AUTH_FAILED), HelloError::Cancelled);
    }

    #[test]
    fn a_missing_item_is_unavailable_and_the_rest_failed() {
        assert_eq!(map_status(ERR_ITEM_NOT_FOUND), HelloError::Unavailable);
        assert_eq!(map_status(-34018), HelloError::Failed);
    }

    #[test]
    fn only_32_bytes_make_a_secret() {
        assert_eq!(&*to_secret(&[7u8; 32]).unwrap(), &[7u8; 32]);
        assert_eq!(to_secret(&[7u8; 31]).err(), Some(HelloError::Failed));
        assert_eq!(to_secret(&[7u8; 33]).err(), Some(HelloError::Failed));
        assert_eq!(to_secret(&[]).err(), Some(HelloError::Failed));
    }

    /// Needs a signed build with Keychain entitlements and a finger on the sensor: run by hand.
    #[test]
    #[ignore]
    fn enrol_then_unlock_with_touch_id() {
        let made =
            create("io.beebeeb.pass.touchid.test").unwrap_or_else(|e| panic!("{e:?} {}", detail()));
        let again = read("io.beebeeb.pass.touchid.test").unwrap();
        assert_eq!(*made, *again);
        let _ = delete_generic_password_options(options("io.beebeeb.pass.touchid.test"));
    }
}
