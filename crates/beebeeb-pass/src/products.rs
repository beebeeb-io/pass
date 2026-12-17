//! Product entitlements: which Beebeeb products (`drive`, `pass`) the signed-in account may use.
//! The server reports them on `GET /v1/auth/me` (`products`) and refuses `/v1/pass/**` with 403
//! `pass_not_enabled` while Pass is off. Callers decide what to do with either signal.
use serde_json::Value;

use crate::auth::AuthSession;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

/// The `error` code of the server's 403 when Pass is off for the account.
pub const PASS_NOT_ENABLED: &str = "pass_not_enabled";

/// The products the account has, from `GET /v1/auth/me`. A missing `products` field (older server) counts
/// as `["drive","pass"]`, so an old server never locks anyone out.
pub async fn products<D: HttpDriver>(auth: &AuthSession<D>) -> Result<Vec<String>, PassError> {
    let (status, text) = auth.driver().request("GET", "/v1/auth/me", None).await?;
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body: text }.into());
    }
    let me: Value = serde_json::from_str(&text).map_err(|e| crate::error::json_err(&e))?;
    Ok(parse_products(&me))
}

fn parse_products(me: &Value) -> Vec<String> {
    match me.get("products").and_then(Value::as_array) {
        Some(list) => list
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        None => vec!["drive".to_string(), "pass".to_string()],
    }
}

/// The account's email from `GET /v1/auth/me`, as the server returns it (lowercase). Empty when the body has none.
pub async fn account_email<D: HttpDriver>(auth: &AuthSession<D>) -> Result<String, PassError> {
    let (status, text) = auth.driver().request("GET", "/v1/auth/me", None).await?;
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body: text }.into());
    }
    let me: Value = serde_json::from_str(&text).map_err(|e| crate::error::json_err(&e))?;
    Ok(parse_email(&me))
}

fn parse_email(me: &Value) -> String {
    me.get("email")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

pub fn has_pass(products: &[String]) -> bool {
    products.iter().any(|p| p == "pass")
}

impl PassError {
    /// True for the server's 403 whose JSON body `error` is [`PASS_NOT_ENABLED`] (never a message match).
    pub fn is_pass_not_enabled(&self) -> bool {
        match self {
            PassError::Transport(TransportError::Http { status: 403, body }) => {
                serde_json::from_str::<Value>(body)
                    .ok()
                    .and_then(|v| {
                        v.get("error")
                            .and_then(Value::as_str)
                            .map(|e| e == PASS_NOT_ENABLED)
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

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut f = std::pin::pin!(f);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    struct Fake(u16, &'static str);

    impl HttpDriver for Fake {
        async fn request(
            &self,
            method: &str,
            path: &str,
            _body: Option<String>,
        ) -> Result<(u16, String), TransportError> {
            assert_eq!((method, path), ("GET", "/v1/auth/me"));
            Ok((self.0, self.1.to_string()))
        }
    }

    fn me(status: u16, body: &'static str) -> Result<Vec<String>, PassError> {
        block_on(products(&AuthSession::new(Fake(status, body))))
    }

    fn http(status: u16, body: &str) -> PassError {
        TransportError::Http {
            status,
            body: body.into(),
        }
        .into()
    }

    #[test]
    fn email_is_read_lowercase() {
        let r = block_on(account_email(&AuthSession::new(Fake(
            200,
            r#"{"email":"Qr@Beebeeb.io","products":["drive"]}"#,
        ))));
        assert_eq!(r.unwrap(), "qr@beebeeb.io");
        let none = block_on(account_email(&AuthSession::new(Fake(200, "{}"))));
        assert_eq!(none.unwrap(), "");
        let bad = block_on(account_email(&AuthSession::new(Fake(401, "{}"))));
        assert!(bad.is_err());
    }

    #[test]
    fn exact_server_403_is_not_enabled() {
        let body =
            r#"{"error":"pass_not_enabled","message":"Pass isn't enabled for your account yet."}"#;
        assert!(http(403, body).is_pass_not_enabled());
    }

    #[test]
    fn other_codes_are_not() {
        assert!(
            !http(403, r#"{"error":"forbidden","message":"pass_not_enabled"}"#)
                .is_pass_not_enabled()
        );
        assert!(!http(403, "pass_not_enabled").is_pass_not_enabled());
        assert!(!http(403, "").is_pass_not_enabled());
        assert!(!http(401, r#"{"error":"pass_not_enabled"}"#).is_pass_not_enabled());
        assert!(!PassError::Locked.is_pass_not_enabled());
    }

    #[test]
    fn me_with_and_without_pass() {
        let p = me(200, r#"{"user_id":"u","products":["drive","pass"]}"#).unwrap();
        assert!(has_pass(&p));
        let p = me(200, r#"{"user_id":"u","products":["drive"]}"#).unwrap();
        assert_eq!(p, vec!["drive"]);
        assert!(!has_pass(&p));
    }

    #[test]
    fn me_without_products_field_means_all() {
        let p = me(200, r#"{"user_id":"u"}"#).unwrap();
        assert_eq!(p, vec!["drive", "pass"]);
        assert!(has_pass(&p));
    }

    #[test]
    fn me_error_status_is_an_error() {
        assert!(me(500, "boom").is_err());
    }
}
