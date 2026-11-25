//! po-96 diagnostic (ignored; localhost API only): sign in to the real check's throwaway account and answer the
//! account-key challenge with the key of BB_VERIFY_PHRASE, the call the desktop makes on "Prove it's the same vault".
//! Env: BB_E2E_API, BB_VERIFY_EMAIL, BB_VERIFY_PASSWORD, BB_VERIFY_PHRASE. Prints one line, "key proof: accepted" or
//! "key proof: refused (<error>)"; never a secret.
//! Run: cargo test -p beebeeb-pass-e2e --locked --test key_proof_check -- --ignored --nocapture

use beebeeb_pass::auth::{AuthSession, SignInOutcome, master_from_phrase};
use beebeeb_pass::http::native::UreqDriver;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"))
}

#[test]
#[ignore]
fn the_phrase_proves_the_account_key() {
    let api = env("BB_E2E_API");
    assert!(
        api.starts_with("http://localhost") || api.starts_with("http://127.0.0.1"),
        "localhost only"
    );
    let mut auth = AuthSession::new(UreqDriver::new(format!("{api}/api"), ""));
    let out = block_on(auth.sign_in(&env("BB_VERIFY_EMAIL"), &env("BB_VERIFY_PASSWORD")))
        .unwrap_or_else(|e| panic!("sign-in failed: {e}"));
    assert!(
        matches!(out, SignInOutcome::SignedIn),
        "second factor needed"
    );
    let phrase = env("BB_VERIFY_PHRASE");
    println!("phrase: {} words", phrase.split_whitespace().count());
    let master = master_from_phrase(&phrase).expect("not a valid recovery phrase");
    match block_on(beebeeb_pass::link::prove_key(auth.driver(), &master)) {
        Ok(()) => println!("key proof: accepted"),
        Err(e) => panic!("key proof: refused ({e})"),
    }
}
