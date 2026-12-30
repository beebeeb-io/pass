//! The plan state of Pass and the refusal the server sends. Mirrors wasm `access.rs`.

use beebeeb_pass::access as core;

use crate::session::PassSession;
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

/// What the account may do with Pass.
#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassState {
    Full,
    ReadOnly,
    Offline,
}

impl From<PassState> for core::PassState {
    fn from(s: PassState) -> Self {
        match s {
            PassState::Full => core::PassState::Full,
            PassState::ReadOnly => core::PassState::ReadOnly,
            PassState::Offline => core::PassState::Offline,
        }
    }
}

impl From<core::PassState> for PassState {
    fn from(s: core::PassState) -> Self {
        match s {
            core::PassState::Full => PassState::Full,
            core::PassState::ReadOnly => PassState::ReadOnly,
            core::PassState::Offline => PassState::Offline,
        }
    }
}

/// The `pass` field of the plan answer.
#[derive(uniffi::Record, Debug, Clone, PartialEq, Eq)]
pub struct PassAccess {
    pub state: PassState,
    pub sync_ends_at: Option<String>,
}

impl From<core::PassAccess> for PassAccess {
    fn from(a: core::PassAccess) -> Self {
        Self {
            state: a.state.into(),
            sync_ends_at: a.sync_ends_at,
        }
    }
}

/// A plan refusal in an answer: `None` = none, else the state the account is in now.
#[uniffi::export]
pub fn plan_refusal(status: u16, body: String, known: Option<PassState>) -> Option<PassState> {
    core::plan_refusal(status, &body).map(|said| {
        PassState::from(known.map(Into::into).unwrap_or(core::PassState::Full).refused(said))
    })
}

/// A plan refusal inside an error message.
#[uniffi::export]
pub fn plan_refusal_in(message: String, known: Option<PassState>) -> Option<PassState> {
    core::plan_refusal_in(&message).map(|said| {
        PassState::from(known.map(Into::into).unwrap_or(core::PassState::Full).refused(said))
    })
}

#[uniffi::export]
impl PassSession {
    /// `GET /v1/account/plan`: the Pass part of the plan. `None` on an older server.
    /// The request runs beside the session.
    pub fn pass_access(&self) -> R<Option<PassAccess>> {
        let driver = {
            let g = self.ga()?;
            g.driver.until(g.over.clone())
        };
        Ok(block_on(core::pass_access(&driver))?.map(PassAccess::from))
    }

    /// What the account may do with Pass, as last told. Nothing in local mode.
    pub fn set_pass_state(&self, state: Option<PassState>) {
        let mut g = self.g();
        if g.is_local() {
            return;
        }
        g.client.set_pass_state(state.map(Into::into));
    }

    /// `POST /v1/pass/export`: opens reads for a while on a read-only account. Returns `open_until`.
    pub fn open_export(&self, confirm_token: String) -> R<String> {
        let g = self.ga()?;
        Ok(block_on(core::open_export(
            &g.driver,
            &confirm_token,
        ))?)
    }
}
