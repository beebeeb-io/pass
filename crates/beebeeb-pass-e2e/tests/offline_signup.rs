//! Makes a throwaway account (with a real recovery phrase) on the localhost dev stack for the offline pilot.
//! Env: BB_E2E_API (localhost only), BB_MAILPIT_URL (the dev Mailpit, localhost), BB_SIGNUP_OUT (a file that gets
//! BB_VERIFY_EMAIL / BB_VERIFY_PASSWORD / BB_VERIFY_PHRASE lines, mode 0600). Prints nothing secret.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use beebeeb_pass::account::SignUp;
use beebeeb_pass::http::native::UreqDriver;

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"))
}

fn local(url: &str) {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split([':', '/'])
        .next()
        .unwrap_or("");
    assert!(
        matches!(host, "localhost" | "127.0.0.1"),
        "localhost only, got {url}"
    );
}

fn mail_code(mailpit: &str, len: usize) -> String {
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let out = std::process::Command::new("curl")
            .args([
                "-s",
                "-m",
                "3",
                &format!("{mailpit}/api/v1/messages?limit=1"),
            ])
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        if let Some(id) = v["messages"][0]["ID"].as_str() {
            let m = std::process::Command::new("curl")
                .args(["-s", "-m", "3", &format!("{mailpit}/api/v1/message/{id}")])
                .output()
                .unwrap();
            let m: serde_json::Value = serde_json::from_slice(&m.stdout).unwrap_or_default();
            let text = m["Text"].as_str().unwrap_or("");
            let b = text.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i].is_ascii_digit() {
                    let j = (i..b.len())
                        .find(|&k| !b[k].is_ascii_digit())
                        .unwrap_or(b.len());
                    if j - i == len {
                        return text[i..j].to_string();
                    }
                    i = j;
                } else {
                    i += 1;
                }
            }
        }
    }
    panic!("no code mail");
}

#[test]
#[ignore]
fn make_offline_account() {
    let api = env("BB_E2E_API");
    let mailpit = env("BB_MAILPIT_URL");
    local(&api);
    local(&mailpit);
    let email = format!(
        "offline-pilot-{}@example.com",
        uuid::Uuid::new_v4().simple()
    );
    let password = format!(
        "Pw-{}-{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    block_on(async {
        let mut su = SignUp::start(UreqDriver::new(format!("{api}/api"), ""), &email)
            .await
            .expect("start");
        let code = mail_code(&mailpit, su.code_length() as usize);
        su.verify_email(&code).await.expect("verify");
        su.accept_terms();
        su.set_password(&password).await.expect("password");
        let words = su.phrase();
        let answers: Vec<(usize, String)> = su
            .challenge_positions()
            .into_iter()
            .map(|p| (p, words[p - 1].to_uppercase()))
            .collect();
        assert!(su.confirm_words(&answers));
        su.finish("pilot").await.expect("finish");
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(env("BB_SIGNUP_OUT"))
            .unwrap();
        writeln!(f, "export BB_VERIFY_EMAIL='{email}'\nexport BB_VERIFY_PASSWORD='{password}'\nexport BB_VERIFY_PHRASE='{}'", words.join(" ")).unwrap();
    });
}

/// Without a token the driver sends no `Authorization` header: the public onboarding document answers 200.
#[test]
#[ignore]
fn no_token_no_authorization_header() {
    use beebeeb_pass::http::HttpDriver;
    let api = env("BB_E2E_API");
    local(&api);
    let d = UreqDriver::new(format!("{api}/api"), "");
    let (status, body) = block_on(d.request("GET", "/v1/onboarding", None)).expect("request");
    assert_eq!(status, 200, "onboarding without a token: {status}");
    let v: serde_json::Value = serde_json::from_str(&body).expect("json");
    assert!(
        v["policy"]["terms"]["version"].is_string(),
        "server names a terms version"
    );
}
