//! Apple in-app purchase calls: the account token a purchase is bound to, and the signed transaction
//! hand-over. The server decides the plan from the verified product id; the client sends only Apple's JWS.
//! Must not: carry a price, a plan or a web checkout link.
use serde_json::{json, Value};

use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

/// The `error` code of the server's 409 when the plan is managed on the web (a live Mollie subscription).
pub const MANAGED_ON_WEB: &str = "managed_on_web";

fn http_error(status: u16, body: String) -> PassError {
    TransportError::Http { status, body }.into()
}

/// `GET /v1/billing/apple/account-token`: the stable UUID passed to StoreKit as `appAccountToken`.
pub async fn account_token<D: HttpDriver>(driver: &D) -> Result<String, PassError> {
    let (status, text) = driver
        .request("GET", "/v1/billing/apple/account-token", None)
        .await?;
    if !(200..300).contains(&status) {
        return Err(http_error(status, text));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| crate::error::json_err(&e))?;
    v.get("account_token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| PassError::Format("no account_token".into()))
}

/// `POST /v1/billing/apple/transactions` with Apple's `jwsRepresentation`. Ok only when the server accepted
/// it (the caller finishes the StoreKit transaction after this returns).
pub async fn post_transaction<D: HttpDriver>(driver: &D, jws: &str) -> Result<(), PassError> {
    let body = json!({ "signedTransaction": jws }).to_string();
    let (status, text) = driver
        .request("POST", "/v1/billing/apple/transactions", Some(body))
        .await?;
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(http_error(status, text))
    }
}

impl PassError {
    /// True for the server's 409 whose JSON body `error` is [`MANAGED_ON_WEB`].
    pub fn is_managed_on_web(&self) -> bool {
        match self {
            PassError::Transport(TransportError::Http { status: 409, body }) => {
                serde_json::from_str::<Value>(body)
                    .ok()
                    .and_then(|v| {
                        v.get("error")
                            .and_then(Value::as_str)
                            .map(|e| e == MANAGED_ON_WEB)
                    })
                    .unwrap_or(false)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut f = std::pin::pin!(f);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    struct Fake {
        status: u16,
        body: &'static str,
        seen: Mutex<Vec<(String, String, Option<String>)>>,
    }

    impl HttpDriver for Fake {
        async fn request(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            self.seen
                .lock()
                .unwrap()
                .push((method.into(), path.into(), body));
            Ok((self.status, self.body.to_string()))
        }
    }

    fn fake(status: u16, body: &'static str) -> Fake {
        Fake {
            status,
            body,
            seen: Mutex::new(vec![]),
        }
    }

    #[test]
    fn token_is_read() {
        let d = fake(
            200,
            r#"{"account_token":"6f1c0a5e-0000-4000-8000-000000000001"}"#,
        );
        assert_eq!(
            block_on(account_token(&d)).unwrap(),
            "6f1c0a5e-0000-4000-8000-000000000001"
        );
        assert_eq!(
            d.seen.lock().unwrap()[0].1,
            "/v1/billing/apple/account-token"
        );
        assert!(block_on(account_token(&fake(200, "{}"))).is_err());
        assert!(block_on(account_token(&fake(401, "{}"))).is_err());
    }

    #[test]
    fn transaction_sends_the_jws_only() {
        let d = fake(200, r#"{"plan":"starter"}"#);
        block_on(post_transaction(&d, "a.b.c")).unwrap();
        let seen = d.seen.lock().unwrap();
        assert_eq!(seen[0].0, "POST");
        let sent: Value = serde_json::from_str(seen[0].2.as_ref().unwrap()).unwrap();
        assert_eq!(sent, json!({"signedTransaction": "a.b.c"}));
    }

    #[test]
    fn server_refusal_is_an_error_and_409_is_named() {
        let e = block_on(post_transaction(
            &fake(409, r#"{"error":"managed_on_web","message":"x"}"#),
            "a.b.c",
        ))
        .unwrap_err();
        assert!(e.is_managed_on_web());
        let e = block_on(post_transaction(&fake(500, "boom"), "a.b.c")).unwrap_err();
        assert!(!e.is_managed_on_web());
        let e = block_on(post_transaction(
            &fake(409, r#"{"error":"conflict"}"#),
            "a.b.c",
        ))
        .unwrap_err();
        assert!(!e.is_managed_on_web());
    }
}
