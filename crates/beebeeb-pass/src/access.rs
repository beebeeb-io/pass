//! What the account may do right now (`GET /v1/account/plan`, field `pass`), the refusal the server sends
//! when Pass may not sync or write, and opening reads for an export while the account is read-only.
use serde::{Deserialize, Serialize};

use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

/// What the account may do with Pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum PassState {
    Full,
    ReadOnly,
    Offline,
}

impl PassState {
    /// "full", "read_only" or "offline"; any other text is read-only.
    pub fn parse(s: &str) -> Self {
        match s {
            "full" => Self::Full,
            "offline" => Self::Offline,
            _ => Self::ReadOnly,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::ReadOnly => "read_only",
            Self::Offline => "offline",
        }
    }

    /// What a state becomes when the server refuses with `said`: offline when either is offline, else read-only.
    pub fn refused(self, said: PassState) -> PassState {
        if self == Self::Offline || said == Self::Offline {
            Self::Offline
        } else {
            Self::ReadOnly
        }
    }
}

impl From<String> for PassState {
    fn from(s: String) -> Self {
        Self::parse(&s)
    }
}

impl From<PassState> for String {
    fn from(s: PassState) -> Self {
        s.as_str().to_string()
    }
}

/// The `pass` field of the plan answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassAccess {
    pub state: PassState,
    #[serde(default)]
    pub sync_ends_at: Option<String>,
}

impl PassAccess {
    /// `answer` is the whole plan answer. `None` when an older server has no `pass` field.
    pub fn from_plan(answer: &serde_json::Value) -> Option<Self> {
        let pass = answer.get("pass")?;
        if !pass.is_object() {
            return None;
        }
        let state = pass
            .get("state")
            .and_then(|v| v.as_str())
            .map(PassState::parse)
            .unwrap_or(PassState::ReadOnly);
        let sync_ends_at = pass
            .get("sync_ends_at")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        Some(Self {
            state,
            sync_ends_at,
        })
    }

    pub fn sync_ends_ms(&self) -> Option<i64> {
        self.sync_ends_at
            .as_deref()
            .and_then(crate::devices::parse_rfc3339)
    }
}

/// `GET /v1/account/plan`: the Pass part of the account's plan. `None` on an older server.
pub async fn pass_access<D: HttpDriver>(driver: &D) -> Result<Option<PassAccess>, PassError> {
    let (status, body) = driver.request("GET", "/v1/account/plan", None).await?;
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body }.into());
    }
    let answer: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| crate::error::json_err(&e))?;
    Ok(PassAccess::from_plan(&answer))
}

/// A 403 with a JSON body naming a plan refusal. Only the named codes count.
pub fn plan_refusal(status: u16, body: &str) -> Option<PassState> {
    if status != 403 {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    if v.get("error").and_then(|e| e.as_str()) == Some("pass_sync_stopped") {
        return Some(PassState::Offline);
    }
    if matches!(
        v.get("error").and_then(|e| e.as_str()),
        Some("pass_read_only" | "pass_not_enabled")
    ) || v.get("was").and_then(|e| e.as_str()) == Some("pass_not_enabled")
    {
        return Some(PassState::ReadOnly);
    }
    None
}

/// A plan refusal inside an error message (`http 403: {...}`).
pub fn plan_refusal_in(message: &str) -> Option<PassState> {
    let (_, rest) = message.split_once("http 403: ")?;
    plan_refusal(403, rest)
}

impl TransportError {
    pub fn plan_refusal(&self) -> Option<PassState> {
        match self {
            TransportError::Http { status, body } => plan_refusal(*status, body),
            _ => None,
        }
    }

    /// Whether the local copy stays valid after this error. Everything but 401 does.
    pub fn keeps_copy(&self) -> bool {
        !matches!(self, TransportError::Http { status: 401, .. })
    }
}

impl PassError {
    pub fn plan_refusal(&self) -> Option<PassState> {
        match self {
            PassError::Transport(e) => e.plan_refusal(),
            _ => None,
        }
    }
}

/// `POST /v1/pass/export`: opens reads for an hour on a read-only account. Returns `open_until`.
pub async fn open_export<D: HttpDriver>(
    driver: &D,
    confirm_token: &str,
) -> Result<String, PassError> {
    if confirm_token.is_empty() {
        return Err(PassError::Format("export needs a step-up token".into()));
    }
    let body = serde_json::json!({ "confirm_token": confirm_token }).to_string();
    let (status, text) = driver
        .request("POST", "/v1/pass/export", Some(body))
        .await?;
    if !(200..300).contains(&status) {
        return Err(TransportError::Http { status, body: text }.into());
    }
    let answer: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| crate::error::json_err(&e))?;
    Ok(answer
        .get("open_until")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string())
}
