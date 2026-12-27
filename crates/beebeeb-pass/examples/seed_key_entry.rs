//! Puts a "Beebeeb Pass" entry with throwaway words in the first vault of a test account on a local server.
//!
//! `BB_SEED_PASSWORD=... cargo run -p beebeeb-pass --features native-http --example seed_key_entry -- \
//!   http://localhost:3001/api <email> [--with-password]`
//!
//! `--with-password` also stores a throwaway password. For an account without a password copy on the server, give its
//! recovery phrase in `BB_SEED_PHRASE`. Prints ids only.
use std::error::Error;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use beebeeb_pass::TransportError;
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::MemoryCache;
use beebeeb_pass::generator::GeneratorOptions;
use beebeeb_pass::http::native::UreqDriver;
use beebeeb_pass::http::{HttpDriver, HttpTransport};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::{KeyEntryUpdate, new_key_entry};
use beebeeb_pass::password_copy::open_password_copy;
use beebeeb_pass::sync::SyncClient;
use uuid::Uuid;

/// One driver for the sign-in and the sync, so both send the same session token.
#[derive(Clone)]
struct Shared(Rc<UreqDriver>);

impl HttpDriver for Shared {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.0.request(method, path, body).await
    }
    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), TransportError> {
        self.0
            .request_with_headers(method, path, body, headers)
            .await
    }
    fn set_session_token(&self, token: Option<&str>) {
        self.0.set_session_token(token);
    }
}

/// The native driver answers before it returns, so polling again is enough.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Exactly `http://localhost` or `http://127.0.0.1`, with or without a port.
fn is_local(base: &str) -> bool {
    let Some(rest) = base.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = authority.split_once(':').unwrap_or((authority, "80"));
    matches!(host, "localhost" | "127.0.0.1") && port.parse::<u16>().is_ok()
}

async fn seed(base: &str, email: &str, with_password: bool) -> Result<(), Box<dyn Error>> {
    if !is_local(base) {
        return Err("only a server on localhost".into());
    }
    let password = std::env::var("BB_SEED_PASSWORD")?;
    let driver = Shared(Rc::new(UreqDriver::new(base, "")));
    let mut auth = AuthSession::new(driver.clone());
    if auth.sign_in(email, &password).await? != SignInOutcome::SignedIn {
        return Err("the account asks for a second factor".into());
    }
    if !open_password_copy(&mut auth, &password).await? {
        let phrase = std::env::var("BB_SEED_PHRASE")
            .map_err(|_| "no password copy on the server: set BB_SEED_PHRASE")?;
        auth.unlock_with_phrase_proved(&phrase).await?;
    }

    let mut client = SyncClient::new(
        HttpTransport(driver),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    )
    .with_entry_key(auth.entry_key());
    let vaults = client.list_vaults(auth.pass_root()?).await?;
    let vault = vaults.first().ok_or("the account has no vault")?.id;

    let (words, _) = beebeeb_core::recovery::generate_recovery_phrase()?;
    let stored = GeneratorOptions::default().generate()?;
    let fields = KeyEntryUpdate {
        words: Some(&words),
        email: Some(email),
        password: with_password.then_some(stored.as_str()),
        api_base: Some(base),
        user_id: None,
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let id = Uuid::new_v4();
    client
        .save_item(&vault, &id, new_key_entry(&fields, now.as_millis() as i64))
        .await?;
    println!("vault {vault}\nitem {id}");
    auth.sign_out_remote().await;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let with_password = args.iter().any(|a| a == "--with-password");
    let plain: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let [base, email] = plain[..] else {
        return Err(
            "usage: seed_key_entry <http://localhost:PORT/api> <email> [--with-password]".into(),
        );
    };
    block_on(seed(base, email, with_password))
}
