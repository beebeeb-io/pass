//! Pass's [`HttpDriver`] seen as core's [`AccountHttp`], and core's [`AccountError`] as a [`PassError`].
//! The account flows live in core (`beebeeb-account`); this file only joins the two transports.
use std::ops::Deref;

use beebeeb_account::{AccountError, AccountHttp};

use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

/// A driver (borrowed, or shared in an `Arc`) as the transport of core's account flows.
pub(crate) struct CoreHttp<P>(pub P);

fn account_err(e: TransportError) -> AccountError {
    match e {
        TransportError::Http { status, body } => AccountError::Http { status, body },
        TransportError::Network(m) => AccountError::Network(m),
        // Only the sync routes answer a revision conflict; the account routes never do.
        other @ TransportError::Conflict { .. } => AccountError::Network(other.to_string()),
    }
}

impl<P> AccountHttp for CoreHttp<P>
where
    P: Deref,
    P::Target: HttpDriver,
{
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), AccountError> {
        self.0
            .request(method, path, body)
            .await
            .map_err(account_err)
    }

    async fn request_with_headers(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, String), AccountError> {
        self.0
            .request_with_headers(method, path, body, headers)
            .await
            .map_err(account_err)
    }

    fn set_session_token(&self, token: Option<&str>) {
        self.0.set_session_token(token);
    }
}

impl From<AccountError> for PassError {
    fn from(e: AccountError) -> Self {
        match e {
            AccountError::Auth(code) => PassError::Auth(code),
            AccountError::KeyEntry(code) => PassError::Auth(code.into()),
            AccountError::Http { status, body } => TransportError::Http { status, body }.into(),
            AccountError::Network(m) => TransportError::Network(m).into(),
            AccountError::Format(m) => PassError::Format(m),
        }
    }
}
