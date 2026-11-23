//! The sealed session token must open only with its own master key and device id.

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::persist::{open_session, seal_session};

fn mk(b: u8) -> MasterKey {
    MasterKey::from_bytes([b; 32])
}

#[test]
fn session_round_trips() {
    let sealed = seal_session(&mk(1), "dev-a", "tok-secret").unwrap();
    assert_eq!(
        open_session(&mk(1), "dev-a", &sealed).unwrap(),
        "tok-secret"
    );
    assert!(
        !sealed.windows(10).any(|w| w == b"tok-secret"),
        "token must not appear in the blob"
    );
}

#[test]
fn session_refuses_other_master_or_device() {
    let sealed = seal_session(&mk(1), "dev-a", "tok").unwrap();
    assert!(open_session(&mk(2), "dev-a", &sealed).is_err());
    assert!(open_session(&mk(1), "dev-b", &sealed).is_err());
    let mut tampered = sealed.clone();
    *tampered.last_mut().unwrap() ^= 1;
    assert!(open_session(&mk(1), "dev-a", &tampered).is_err());
    assert!(open_session(&mk(1), "dev-a", &[]).is_err());
}

#[test]
fn sealed_master_needs_the_password() {
    let sealed = beebeeb_pass::persist::seal_master("pw-one", &mk(7)).unwrap();
    let back = beebeeb_pass::persist::open_master(&sealed, "pw-one").unwrap();
    assert_eq!(*back.to_bytes(), [7u8; 32]);
    assert!(beebeeb_pass::persist::open_master(&sealed, "pw-two").is_err());
}
