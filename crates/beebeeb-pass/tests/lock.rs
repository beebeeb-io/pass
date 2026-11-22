//! Lock state table: lock, password unlock, wrong-password back-off, 401 -> closed, sign-out.
//! The back-off counter is process-global, so the cases run in one test.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::lock::{LockState, attempts, lock, lock_state, reset_attempts, unlock_password};
use beebeeb_pass::persist::{seal_master, seal_session};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Clone, Default)]
struct Fake {
    token: Rc<RefCell<Option<String>>>,
    /// Status answered to every request.
    status: Rc<RefCell<u16>>,
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        _m: &str,
        _p: &str,
        _b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Ok((*self.status.borrow(), "{}".into()))
    }
    fn set_session_token(&self, t: Option<&str>) {
        *self.token.borrow_mut() = t.map(String::from);
    }
}

#[test]
fn lock_table() {
    reset_attempts();
    let master = MasterKey::from_bytes([9; 32]);
    let sealed = seal_master("right-pw", &master).unwrap();
    let sealed_session = seal_session(&master, "dev-1", "tok-1").unwrap();

    let fake = Fake::default();
    *fake.status.borrow_mut() = 200;
    let mut auth = AuthSession::new(fake.clone());
    assert_eq!(lock_state(&auth), LockState::SignedOut);

    // signed in + unlocked = open
    auth.adopt_session("tok-1");
    assert_eq!(lock_state(&auth), LockState::VaultClosed);
    auth.unlock(&master).unwrap();
    assert_eq!(lock_state(&auth), LockState::Open);
    assert!(auth.is_unlocked());
    assert!(auth.session_token().is_some() && auth.master_key().is_some());

    // lock: screen level, nothing reachable
    lock(&mut auth);
    assert_eq!(lock_state(&auth), LockState::ScreenLocked);
    assert!(!auth.is_unlocked());
    assert!(auth.pass_root().is_err());
    assert!(auth.master_key().is_none() && auth.session_token().is_none());
    assert!(fake.token.borrow().is_none(), "driver token dropped");

    // wrong password: back-off counts, state stays locked
    for n in 1..=5u32 {
        let r = block_on(unlock_password(
            &mut auth,
            &sealed,
            "wrong",
            &sealed_session,
            "dev-1",
            1_000 + n as u64,
        ));
        assert!(r.is_err());
        assert_eq!(attempts().failures, n);
        assert_eq!(lock_state(&auth), LockState::ScreenLocked);
        assert!(!auth.is_unlocked());
    }
    // 5 failures: 30 s wait, even the right password is refused before it is checked
    let a = attempts();
    assert_eq!(a.wait_until_ms, 1_005 + 30_000);
    let r = block_on(unlock_password(
        &mut auth,
        &sealed,
        "right-pw",
        &sealed_session,
        "dev-1",
        2_000,
    ));
    assert!(format!("{}", r.unwrap_err()).contains("rate_limited"));
    assert!(!auth.is_unlocked());

    // after the wait the right password opens, back-off resets
    block_on(unlock_password(
        &mut auth,
        &sealed,
        "right-pw",
        &sealed_session,
        "dev-1",
        40_000,
    ))
    .unwrap();
    assert_eq!(lock_state(&auth), LockState::Open);
    assert!(auth.is_unlocked());
    assert_eq!(attempts().failures, 0);
    assert_eq!(fake.token.borrow().as_deref(), Some("tok-1"));

    // a sealed session for another device does not resume
    lock(&mut auth);
    let r = block_on(unlock_password(
        &mut auth,
        &sealed,
        "right-pw",
        &sealed_session,
        "dev-2",
        50_000,
    ));
    assert!(r.is_err());
    assert!(!auth.is_unlocked());
    assert_eq!(lock_state(&auth), LockState::ScreenLocked);

    // 401 on the probe: session ended -> vault_closed, nothing held, sealed key stays usable for sign-in
    *fake.status.borrow_mut() = 401;
    let r = block_on(unlock_password(
        &mut auth,
        &sealed,
        "right-pw",
        &sealed_session,
        "dev-1",
        60_000,
    ));
    assert!(matches!(
        r,
        Err(beebeeb_pass::PassError::Transport(TransportError::Http {
            status: 401,
            ..
        }))
    ));
    assert_eq!(lock_state(&auth), LockState::VaultClosed);
    assert!(!auth.is_unlocked() && !auth.is_signed_in());
    assert!(auth.pass_root().is_err() && auth.master_key().is_none());
    assert!(fake.token.borrow().is_none());

    // a 401 flagged by a pass call (shared flag) closes an open session
    *fake.status.borrow_mut() = 200;
    auth.adopt_session("tok-2");
    auth.unlock(&master).unwrap();
    assert_eq!(lock_state(&auth), LockState::Open);
    auth.end_flag()
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(lock_state(&auth), LockState::VaultClosed);
    assert!(!auth.is_unlocked() && auth.pass_root().is_err());
    auth.apply_ended();
    assert_eq!(lock_state(&auth), LockState::VaultClosed);
    assert!(auth.master_key().is_none() && !auth.is_signed_in());

    // sign-out
    auth.adopt_session("tok-3");
    auth.unlock(&master).unwrap();
    block_on(auth.sign_out_remote());
    assert_eq!(lock_state(&auth), LockState::SignedOut);
    assert!(!auth.is_signed_in() && !auth.is_unlocked() && auth.master_key().is_none());
    reset_attempts();
}
