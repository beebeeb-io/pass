//! Fixture for the "Continue as" sim check (pass-drive-signin real check B). Ignored: run with
//! `BBT_API_BASE=<.../api> BBT_ACCOUNT_FILE=<0600 file from stack.sh account> BBT_FIXTURE_OUT=<path>
//!  cargo test -p beebeeb-pass-e2e --locked --test drive_fixture -- --ignored`.
//!
//! Signs in the throwaway account, unlocks with its 12 words, proves the key (the session becomes Proven, as a
//! Drive session on a phone is) and writes the 0600 JSON `{api_base, session_token, user_id, master_key_b64}`
//! that `scripts/device-test/drive-standin` turns into Drive's simulator keychain items. Prints the path only.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use beebeeb_pass::auth::{AuthSession, SignInOutcome, master_from_phrase};
use beebeeb_pass::http::{HttpDriver, native::UreqDriver};
use beebeeb_pass::link::prove_key;
use serde_json::{Value, json};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn b64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::new();
    for c in b.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, x)| a | (*x as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= c.len() {
                o.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                o.push('=');
            }
        }
    }
    o
}

/// `email: ...`, `password: ...`, `phrase: w1 ... w12` lines (the account file `stack.sh account` writes).
fn field(text: &str, key: &str) -> String {
    text.lines()
        .find_map(|l| l.trim().strip_prefix(&format!("{key}:")))
        .unwrap_or_else(|| panic!("account file has no `{key}:` line"))
        .trim()
        .to_string()
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} not set"))
}

#[test]
#[ignore]
fn write_drive_fixture() {
    let api = env("BBT_API_BASE");
    let account_path = env("BBT_ACCOUNT_FILE");
    let out_path = env("BBT_FIXTURE_OUT");
    assert!(
        api.starts_with("http://"),
        "the fixture is for a local stack only (http), got a non-http base"
    );
    assert!(
        !api.contains("beebeeb.io") && !api.contains("beebeeb.dev"),
        "never a real Beebeeb host"
    );
    let account = std::fs::read_to_string(&account_path).expect("read account file");
    let email = field(&account, "email");
    let password = field(&account, "password");
    let phrase = field(&account, "phrase");

    let (token, user_id, key) = block_on(async {
        let mut auth = AuthSession::new(UreqDriver::new(api.clone(), ""));
        let out = auth.sign_in(&email, &password).await.expect("sign in");
        assert!(
            matches!(out, SignInOutcome::SignedIn),
            "account has a second factor"
        );
        let master = master_from_phrase(&phrase).expect("phrase");
        auth.unlock(&master).expect("unlock");
        prove_key(auth.driver(), &master).await.expect("prove key");
        let (status, text) = auth
            .driver()
            .request("GET", "/v1/auth/me", None)
            .await
            .expect("me");
        assert!(status == 200, "/v1/auth/me answered {status}");
        let me: Value = serde_json::from_str(&text).expect("me json");
        let user_id = ["user_id", "id"]
            .iter()
            .find_map(|k| me.get(*k).and_then(Value::as_str))
            .or_else(|| me.pointer("/user/id").and_then(Value::as_str))
            .expect("no user id in /v1/auth/me")
            .to_string();
        (
            auth.session_token().expect("session token").to_string(),
            user_id,
            *master.to_bytes(),
        )
    });

    let body = json!({
        "api_base": api,
        "session_token": token,
        "user_id": user_id,
        "master_key_b64": b64(&key),
    })
    .to_string();
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&out_path)
        .expect("open fixture out");
    f.write_all(body.as_bytes()).expect("write fixture");
    // The file may have existed with looser bits: set them.
    std::fs::set_permissions(
        &out_path,
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .expect("chmod");
    println!("fixture written: {out_path}");
}
