//! Desktop link, extension side: `DesktopPair` wraps `beebeeb_pass::pair_ext::ExtPeer` with JSON strings in
//! and out, and `PassSession.resumeFromDesktop` takes the received handoff inside wasm. No key or token
//! ever crosses to JS.

use std::cell::RefCell;

use wasm_bindgen::prelude::*;

use crate::session::{PassSession, err, now_ms, pe};
use beebeeb_pass::PassError;
use beebeeb_pass::lock::{self, LockState};
use beebeeb_pass::pair::{AppState, PairError, Reason, Wire};
use beebeeb_pass::pair_ext::{Event, ExtEvent, ExtPeer, Step, resume_from_handoff};

#[wasm_bindgen]
pub struct DesktopPair {
    /// Interior mutability, so every method takes `&self`: `resumeFromDesktop` holds a shared borrow of the
    /// object across its network await, and a frame arriving meanwhile (`receive`, `send`) must not hit a
    /// recursive wasm-bindgen borrow. Each borrow here is short and never spans an await.
    peer: RefCell<ExtPeer>,
}

fn wire_json(w: &Wire) -> Result<String, JsError> {
    serde_json::to_string(w).map_err(err)
}

fn reason_str(r: Reason) -> String {
    serde_json::to_value(r)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn step_json(step: &Step) -> Result<String, JsError> {
    let send = step
        .send
        .iter()
        .map(wire_json)
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = serde_json::json!({ "send": send });
    if let Some(ev) = &step.event {
        let (name, extra): (&str, Option<(&str, String)>) = match ev {
            ExtEvent::Code(c) => ("code", Some(("code", c.clone()))),
            ExtEvent::Paired => ("paired", None),
            ExtEvent::Opened => ("opened", None),
            ExtEvent::State(s) => (
                "state",
                Some((
                    "app",
                    match s {
                        AppState::Open => "open",
                        AppState::Locked => "locked",
                        AppState::SignedOut => "signed_out",
                    }
                    .into(),
                )),
            ),
            ExtEvent::Unlock => ("unlock", None),
            ExtEvent::Lock => ("lock", None),
            ExtEvent::SignedOut => ("signed_out", None),
            ExtEvent::Unpair => ("unpair", None),
            ExtEvent::Refused(r) => ("refused", Some(("reason", reason_str(*r)))),
            ExtEvent::AppClosed => ("app_closed", None),
        };
        out["event"] = name.into();
        if let Some((k, v)) = extra {
            out[k] = v.into();
        }
    }
    Ok(out.to_string())
}

#[wasm_bindgen]
impl DesktopPair {
    /// A peer with no record: `begin()` starts pairing.
    #[wasm_bindgen(js_name = new)]
    pub fn create(email: &str) -> DesktopPair {
        DesktopPair {
            peer: RefCell::new(ExtPeer::new(email)),
        }
    }

    /// A peer with a stored record; `begin()` opens a session. Rejects `other_account` for another account's record.
    #[wasm_bindgen(js_name = fromRecord)]
    pub fn from_record(record: &[u8], email: &str) -> Result<DesktopPair, JsError> {
        let peer = ExtPeer::from_record(record, email).map_err(|e| match e {
            PairError::Refused(r) => err(reason_str(r)),
            // A record that does not parse: the one other error the JS side may treat as "drop the pairing".
            _ => err("bad_record"),
        })?;
        Ok(DesktopPair {
            peer: RefCell::new(peer),
        })
    }

    /// First frame to send, as JSON.
    pub fn begin(&self) -> Result<String, JsError> {
        wire_json(&self.peer.borrow_mut().begin())
    }

    /// Feeds one received frame (JSON). Resolves `{send: string[], event?, code?, app?, reason?}`.
    pub fn receive(&self, json: &str) -> Result<String, JsError> {
        let wire: Wire = serde_json::from_str(json).map_err(err)?;
        step_json(&self.peer.borrow_mut().receive_at(&wire, now_ms()))
    }

    /// The user confirmed the code: the `pair_confirm` frame.
    pub fn confirm(&self) -> Result<String, JsError> {
        wire_json(&self.peer.borrow_mut().confirm())
    }

    /// The record to store, once paired; `undefined` before, or after `unknown_pair`, `signed_out`, `unpair`.
    pub fn record(&self) -> Option<Vec<u8>> {
        self.peer.borrow().record()
    }

    /// `'lock' | 'signed_out' | 'request_unlock' | 'unpair'` as a frame to send.
    pub fn send(&self, kind: &str) -> Result<String, JsError> {
        let ev = match kind {
            "lock" => Event::Lock,
            "signed_out" => Event::SignedOut,
            "request_unlock" => Event::RequestUnlock,
            "unpair" => Event::Unpair,
            _ => return Err(err("bad_kind")),
        };
        wire_json(&self.peer.borrow_mut().send(ev))
    }
}

#[wasm_bindgen]
impl PassSession {
    /// Unlocks with the handoff `pair` holds (it is taken: one use). Prefers the extension's own
    /// `sealedSession`, which must open under the handed master key (`own_session_unopened` otherwise,
    /// never the app's token); with no `sealedSession` the app's token is adopted. Rejects `no_handoff`, `other_account` (session stays locked), `session_ended` (the server refused the
    /// token: `vault_closed`).
    #[wasm_bindgen(js_name = resumeFromDesktop)]
    pub async fn resume_from_desktop(
        &mut self,
        pair: &DesktopPair,
        sealed_session: Option<Vec<u8>>,
        device_id: &str,
        email: &str,
    ) -> Result<(), JsError> {
        // Taken synchronously: the RefCell borrow ends before the await below.
        let handoff = pair
            .peer
            .borrow_mut()
            .take_handoff_at(now_ms())
            .ok_or_else(|| err("no_handoff"))?;
        let r = resume_from_handoff(
            &mut self.auth,
            &handoff,
            sealed_session.as_deref(),
            device_id,
            email,
        )
        .await;
        let ended = lock::lock_state(&self.auth) == LockState::VaultClosed;
        if ended {
            self.client = crate::session::new_client_for(&self.driver);
        }
        match r {
            Ok(()) => Ok(()),
            Err(PassError::Auth(m)) if m == "other_account" => Err(err("other_account")),
            Err(_) if ended => Err(err("session_ended")),
            Err(e) => Err(pe(e)),
        }
    }
}
