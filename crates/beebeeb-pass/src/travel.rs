//! Travel mode: with it on, vaults not marked travel-safe vanish from the server's list and item routes.
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::AuthSession;
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

async fn call<D: HttpDriver>(
    driver: &D,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<String, PassError> {
    let (st, text) = driver
        .request(method, path, body.map(|b| b.to_string()))
        .await?;
    if (200..300).contains(&st) {
        Ok(text)
    } else {
        Err(PassError::Transport(TransportError::Http {
            status: st,
            body: text,
        }))
    }
}

/// `GET /v1/pass/settings` -> `{travel_mode: bool}` (`travel`/`travel_on` also read).
pub async fn travel_state<D: HttpDriver>(auth: &AuthSession<D>) -> Result<bool, PassError> {
    travel_state_with(auth.driver()).await
}

/// The same with the driver alone, for a host that lets go of its session before it asks.
pub async fn travel_state_with<D: HttpDriver>(driver: &D) -> Result<bool, PassError> {
    let text = call(driver, "GET", "/v1/pass/settings", None).await?;
    let v: Value = serde_json::from_str(&text).map_err(|_| {
        PassError::Transport(TransportError::Network("bad response: settings".into()))
    })?;
    ["travel_mode", "travel", "travel_on"]
        .iter()
        .find_map(|k| v.get(k).and_then(Value::as_bool))
        .ok_or_else(|| {
            PassError::Transport(TransportError::Network("bad response: travel_mode".into()))
        })
}

/// Error code: travel mode is on, so the Beebeeb Pass entry is left alone.
pub const TRAVEL_MODE: &str = "travel_mode";

/// Refuses with `code` while travel mode is on, and with the failure itself when that is not known. A server without the
/// settings route (404) has no travel mode. Asked before the Beebeeb Pass entry is made or written in an account: the entry
/// there may be in a vault that travel mode hides, and a second one, words and all, would be in a vault that stays visible.
/// Never for a vault without an account.
pub async fn refuse_travelling<D: HttpDriver>(
    auth: &AuthSession<D>,
    code: &str,
) -> Result<(), PassError> {
    match travel_state(auth).await {
        Ok(true) => Err(PassError::Auth(code.into())),
        Ok(false) | Err(PassError::Transport(TransportError::Http { status: 404, .. })) => Ok(()),
        Err(e) => Err(e),
    }
}

/// `PUT /v1/pass/settings/travel`; turning it off needs a step-up token.
pub async fn travel_set<D: HttpDriver>(
    auth: &AuthSession<D>,
    on: bool,
    confirm_token: Option<&str>,
) -> Result<(), PassError> {
    let mut body = json!({ "on": on });
    match confirm_token {
        Some(t) if !t.is_empty() => body["confirm_token"] = json!(t),
        _ if !on => {
            return Err(PassError::Format(
                "turning travel mode off needs a step-up token".into(),
            ));
        }
        _ => {}
    }
    call(auth.driver(), "PUT", "/v1/pass/settings/travel", Some(body))
        .await
        .map(|_| ())
}

/// `PUT /v1/pass/vaults/{id}/travel`.
pub async fn vault_travel_safe<D: HttpDriver>(
    auth: &AuthSession<D>,
    vault_id: &Uuid,
    safe: bool,
) -> Result<(), PassError> {
    call(
        auth.driver(),
        "PUT",
        &format!("/v1/pass/vaults/{vault_id}/travel"),
        Some(json!({ "safe": safe })),
    )
    .await
    .map(|_| ())
}
