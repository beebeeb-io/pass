//! Secret seal (v2): round trip, wrong secret, password blob vs v2, no key bytes in the blob, reseal states.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::lock::{
    LockState, attempts, lock, lock_state, reset_attempts, unlock_password, unlock_secret,
};
use beebeeb_pass::persist::{
    open_master, open_master_secret, seal_master, seal_master_secret, seal_session,
};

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
    fn set_session_token(&self, _t: Option<&str>) {}
}

fn code(e: beebeeb_pass::PassError) -> String {
    match e {
        beebeeb_pass::PassError::Auth(c) => c,
        e => format!("{e}"),
    }
}

#[test]
fn secret_seal() {
    reset_attempts();
    let master = MasterKey::from_bytes([7; 32]);
    let secret = [0x5au8; 32];
    let sealed = seal_master_secret(&secret, &master).unwrap();

    // round trip; master bytes never appear in the blob
    assert_eq!(
        open_master_secret(&sealed, &secret).unwrap().to_bytes(),
        master.to_bytes()
    );
    assert!(!sealed.windows(32).any(|w| w == &master.to_bytes()[..]));
    // fresh salt per seal
    assert_ne!(sealed, seal_master_secret(&secret, &master).unwrap());

    // the header is bound: a flipped byte in magic, version or salt fails to open
    for i in 0..36 {
        let mut bad = sealed.clone();
        bad[i] ^= 1;
        assert!(
            open_master_secret(&bad, &secret).is_err(),
            "header byte {i}"
        );
    }

    // wrong secret, bad lengths
    assert_eq!(
        code(open_master_secret(&sealed, &[1u8; 32]).err().unwrap()),
        "wrong_secret"
    );
    assert_eq!(
        code(open_master_secret(&sealed, &[0x5a; 31]).err().unwrap()),
        "bad_secret_length"
    );
    assert_eq!(
        code(seal_master_secret(&[0x5a; 33], &master).err().unwrap()),
        "bad_secret_length"
    );

    // a password blob is never v2; v2 is never a password blob; password path unchanged
    let pw = seal_master("pw", &master).unwrap();
    assert_eq!(
        code(open_master_secret(&pw, &secret).err().unwrap()),
        "wrong_format"
    );
    assert_eq!(
        open_master(&pw, "pw").unwrap().to_bytes(),
        master.to_bytes()
    );
    assert!(open_master(&sealed, "pw").is_err());
    // reseal states (crash between steps): the old v1 and the new v2 both open
    let v2 = seal_master_secret(&secret, &open_master(&pw, "pw").unwrap()).unwrap();
    assert_eq!(
        open_master(&pw, "pw").unwrap().to_bytes(),
        master.to_bytes()
    );
    assert_eq!(
        open_master_secret(&v2, &secret).unwrap().to_bytes(),
        master.to_bytes()
    );

    // unlock_secret: resumes like unlock_password, no back-off, wrong_format for a password blob
    let sealed_session = seal_session(&master, "dev-1", "tok-1").unwrap();
    let fake = Fake::default();
    *fake.status.borrow_mut() = 200;
    let mut auth = AuthSession::new(fake.clone());
    auth.adopt_session("tok-1");
    auth.unlock(&master).unwrap();
    lock(&mut auth);
    assert_eq!(lock_state(&auth), LockState::ScreenLocked);
    let r = block_on(unlock_secret(
        &mut auth,
        &pw,
        &secret,
        &sealed_session,
        "dev-1",
    ));
    assert_eq!(code(r.err().unwrap()), "wrong_format");
    let r = block_on(unlock_secret(
        &mut auth,
        &sealed,
        &[2; 32],
        &sealed_session,
        "dev-1",
    ));
    assert_eq!(code(r.err().unwrap()), "wrong_secret");
    assert_eq!(attempts().failures, 0);
    assert_eq!(lock_state(&auth), LockState::ScreenLocked);
    block_on(unlock_secret(
        &mut auth,
        &sealed,
        &secret,
        &sealed_session,
        "dev-1",
    ))
    .unwrap();
    assert_eq!(lock_state(&auth), LockState::Open);
    assert_eq!(attempts().failures, 0);

    // 401: vault closed
    lock(&mut auth);
    *fake.status.borrow_mut() = 401;
    assert!(
        block_on(unlock_secret(
            &mut auth,
            &sealed,
            &secret,
            &sealed_session,
            "dev-1"
        ))
        .is_err()
    );
    assert_eq!(lock_state(&auth), LockState::VaultClosed);
    // password path still works
    *fake.status.borrow_mut() = 200;
    block_on(unlock_password(
        &mut auth,
        &pw,
        "pw",
        &sealed_session,
        "dev-1",
        10,
    ))
    .unwrap();
    assert_eq!(lock_state(&auth), LockState::Open);
}
