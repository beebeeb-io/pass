use thiserror::Error;

/// What a [`crate::api::PassTransport`] reports. `Conflict` is the server's 409 body.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TransportError {
    #[error("revision conflict (server is at {current_revision})")]
    Conflict { current_revision: u64 },
    /// Any other HTTP error, with the server's error body as received (never contains plaintext).
    #[error("http {status}: {body}")]
    Http { status: u16, body: String },
    #[error("network: {0}")]
    Network(String),
}

#[derive(Debug, Error)]
pub enum PassError {
    /// Wrong key, wrong vault/item id (AAD) or tampered bytes.
    #[error("decryption failed")]
    Decrypt,
    #[error("encryption failed: {0}")]
    Encrypt(String),
    #[error("bad format: {0}")]
    Format(String),
    #[error("limit exceeded: {0}")]
    Limit(String),
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// Both sides changed these fields differently and the policy is `Surface`.
    #[error("conflict on item {item_id}: fields {fields:?}")]
    Conflict {
        item_id: uuid::Uuid,
        fields: Vec<String>,
    },
    #[error("cache: {0}")]
    Cache(String),
    /// A sign-in step failed; the code is core's stable `AuthFlowError::code()` (never the password).
    #[error("auth: {0}")]
    Auth(String),
    /// The session is locked or signed out: no `pass_root`.
    #[error("locked")]
    Locked,
    #[error("unknown vault {0}")]
    UnknownVault(uuid::Uuid),
}

impl PassError {
    /// The bytes themselves can't be read: not sealed with this key, or made by a newer app.
    pub fn is_unreadable(&self) -> bool {
        matches!(self, PassError::Decrypt | PassError::Format(_))
    }
}

/// A serde_json error as a fixed message: its category and position only, never the text of the input
/// (serde quotes the offending value, which can be a password from a decrypted item).
pub(crate) fn json_err(e: &serde_json::Error) -> PassError {
    PassError::Format(format!(
        "json {:?} at line {} column {}",
        e.classify(),
        e.line(),
        e.column()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_err_never_echoes_the_input() {
        let e = serde_json::from_str::<Vec<u32>>(r#"["hunter2-secret"]"#).unwrap_err();
        assert!(
            e.to_string().contains("hunter2"),
            "serde does quote the value"
        );
        let PassError::Format(m) = json_err(&e) else {
            panic!()
        };
        assert!(!m.contains("hunter2"), "{m}");
    }
}
