//! The extension's side of the desktop link, sans-IO: [`ExtPeer`] drives pairing and the encrypted session
//! over the types of [`crate::pair`], and keeps a received handoff until it is taken.
//!
//! The caller moves frames (native messaging) and supplies time; nothing here reads a clock except the
//! non-wasm `receive` / `take_handoff` shorthands.

use crate::PassError;
use crate::auth::AuthSession;
use crate::http::HttpDriver;
use crate::lock::{self, Proof};
use crate::pair::{
    AppState, Channel, ExtHandshake, Handoff, Inner, PairError, PairRecord, PendingPair, Reason,
    Side, Wire, account_tag, new_nonce,
};

/// A held handoff is dropped after this long untaken.
pub const HANDOFF_TTL_MS: i64 = 60_000;

/// What the extension sends on an open channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Lock,
    SignedOut,
    RequestUnlock,
    Unpair,
}

/// What a received frame means to the extension. The handoff itself never leaves the peer: see
/// [`ExtPeer::take_handoff`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtEvent {
    /// The 6-digit code to show; the user compares it with the app's and calls `confirm`.
    Code(String),
    /// Both MACs verified; `record()` now has the record to store.
    Paired,
    /// The app accepted the session `open`.
    Opened,
    State(AppState),
    /// A handoff arrived and is held.
    Unlock,
    Lock,
    SignedOut,
    Unpair,
    /// The app refused, or this side had to (bad MAC, tampered or out-of-order frame: `Mismatch`).
    /// `UnknownPair` also drops the record.
    Refused(Reason),
    AppClosed,
}

#[derive(Debug, Clone, Default)]
pub struct Step {
    pub send: Vec<Wire>,
    pub event: Option<ExtEvent>,
}

impl Step {
    fn event(e: ExtEvent) -> Self {
        Self {
            send: vec![],
            event: Some(e),
        }
    }
}

enum Stage {
    /// Nothing started (or pairing was refused).
    Idle,
    /// `pair_commit` sent, waiting for the offer.
    Committed(ExtHandshake),
    /// Code shown; `confirmed` once the user said yes and `pair_confirm` went out.
    Pending {
        pair: PendingPair,
        confirmed: bool,
    },
    /// A record, no session yet.
    Paired,
    /// `open` sent with this nonce.
    Opening([u8; 16]),
    Open(Channel),
    /// The connection failed or closed; start over with a new peer.
    Dead,
}

pub struct ExtPeer {
    account: [u8; 32],
    email: String,
    stage: Stage,
    record: Option<PairRecord>,
    handoff: Option<(Handoff, i64)>,
}

impl ExtPeer {
    /// A peer with no record: `begin` starts pairing.
    pub fn new(email: &str) -> Self {
        Self {
            account: account_tag(email),
            email: email.to_string(),
            stage: Stage::Idle,
            record: None,
            handoff: None,
        }
    }

    /// A peer with a stored record (`record()` bytes): `begin` opens a session. A record for another
    /// account is refused (`other_account`).
    pub fn from_record(bytes: &[u8], email: &str) -> Result<Self, PairError> {
        let rec: PairRecord =
            serde_json::from_slice(bytes).map_err(|e| PairError::Format(e.to_string()))?;
        let mut peer = Self::new(email);
        if rec.account != peer.account {
            return Err(PairError::Refused(Reason::OtherAccount));
        }
        peer.record = Some(rec);
        peer.stage = Stage::Paired;
        Ok(peer)
    }

    /// First frame: `pair_commit` without a record, `open` with one.
    pub fn begin(&mut self) -> Wire {
        if let Some(rec) = &self.record {
            let nonce = new_nonce();
            self.stage = Stage::Opening(nonce);
            return Wire::Open {
                pair_id: rec.pair_id,
                nonce,
            };
        }
        let (hs, commit) = ExtHandshake::new(&self.email);
        self.stage = Stage::Committed(hs);
        commit
    }

    /// The user confirmed the code in the extension. Without a shown code this is a decline.
    pub fn confirm(&mut self) -> Wire {
        match &mut self.stage {
            Stage::Pending { pair, confirmed } => {
                *confirmed = true;
                Wire::PairConfirm { mac: pair.mac() }
            }
            _ => Wire::Refused {
                reason: Reason::Declined,
            },
        }
    }

    /// The stored record, `None` before pairing, after `unknown_pair`, `signed_out` or `unpair`.
    pub fn record(&self) -> Option<Vec<u8>> {
        // The key's base64 is part of the JSON: write it into a buffer that is wiped on drop, not a
        // growing Vec that leaves stale copies behind. The longest record is 194 bytes (i64 `created_ms`).
        let mut buf = zeroize::Zeroizing::new([0u8; 256]);
        let mut cur = std::io::Cursor::new(&mut buf[..]);
        serde_json::to_writer(&mut cur, self.record.as_ref()?).ok()?;
        let n = cur.position() as usize;
        Some(buf[..n].to_vec())
    }

    /// Seals a message on the open channel. With no open channel it answers a `refused{declined}` frame.
    /// `Lock`, `SignedOut` and `Unpair` drop a held handoff and `SignedOut` and `Unpair` the record, open
    /// channel or not.
    pub fn send(&mut self, ev: Event) -> Wire {
        let inner = match ev {
            Event::Lock => Inner::Lock,
            Event::SignedOut => Inner::SignedOut,
            Event::RequestUnlock => Inner::RequestUnlock,
            Event::Unpair => Inner::Unpair,
        };
        // The local effect comes first: with no open channel nothing reaches the app, but the extension
        // still locks or signs out and must not keep a handoff or a record.
        match ev {
            Event::Lock => self.handoff = None,
            Event::SignedOut | Event::Unpair => {
                self.handoff = None;
                self.drop_record();
            }
            Event::RequestUnlock => {}
        }
        let wire = match &mut self.stage {
            Stage::Open(ch) => ch.seal(&inner).ok(),
            _ => None,
        };
        wire.unwrap_or(Wire::Refused {
            reason: Reason::Declined,
        })
    }

    /// [`Self::receive_at`] with the system clock (not on wasm: pass the time).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn receive(&mut self, wire: &Wire) -> Step {
        self.receive_at(wire, system_now_ms())
    }

    /// Takes the held handoff, once. `None` when none arrived, it expired, or a lock or sign-out dropped it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn take_handoff(&mut self) -> Option<Handoff> {
        self.take_handoff_at(system_now_ms())
    }

    pub fn take_handoff_at(&mut self, now_ms: i64) -> Option<Handoff> {
        self.tick(now_ms);
        self.handoff.take().map(|(h, _)| h)
    }

    /// Drops a held handoff older than [`HANDOFF_TTL_MS`]. Runs on every receive and take; a caller with
    /// a timer can also call it on each tick.
    pub fn tick(&mut self, now_ms: i64) {
        if matches!(&self.handoff, Some((_, at)) if now_ms - *at > HANDOFF_TTL_MS) {
            self.handoff = None;
        }
    }

    pub fn receive_at(&mut self, wire: &Wire, now_ms: i64) -> Step {
        self.tick(now_ms);
        match self.step(wire, now_ms) {
            Ok(step) => step,
            Err(PairError::Refused(r)) => self.refused(r),
            Err(_) => {
                // Tampered, out of order or misplaced: the connection is over.
                self.stage = Stage::Dead;
                self.handoff = None;
                Step {
                    send: vec![Wire::Refused {
                        reason: Reason::Mismatch,
                    }],
                    event: Some(ExtEvent::Refused(Reason::Mismatch)),
                }
            }
        }
    }

    fn drop_record(&mut self) {
        self.record = None;
    }

    fn refused(&mut self, r: Reason) -> Step {
        self.handoff = None;
        if r == Reason::UnknownPair {
            self.drop_record();
        }
        self.stage = if self.record.is_some() {
            Stage::Paired
        } else {
            Stage::Idle
        };
        Step::event(ExtEvent::Refused(r))
    }

    fn step(&mut self, wire: &Wire, now_ms: i64) -> Result<Step, PairError> {
        if let Wire::AppClosed = wire {
            self.stage = Stage::Dead;
            self.handoff = None;
            return Ok(Step::event(ExtEvent::AppClosed));
        }
        if let Wire::Refused { reason } = wire {
            // `refused` is unauthenticated: on an open channel it cannot drop the record or the session.
            if *reason == Reason::UnknownPair && matches!(self.stage, Stage::Open(_)) {
                return Ok(Step::default());
            }
            return Err(PairError::Refused(*reason));
        }
        match std::mem::replace(&mut self.stage, Stage::Dead) {
            Stage::Committed(hs) => {
                let (pair, reveal) = hs.on_offer(wire)?;
                let code = pair.code();
                self.stage = Stage::Pending {
                    pair,
                    confirmed: false,
                };
                Ok(Step {
                    send: vec![reveal],
                    event: Some(ExtEvent::Code(code)),
                })
            }
            Stage::Pending {
                mut pair,
                confirmed,
            } => {
                let Wire::PairDone { mac } = wire else {
                    return Err(PairError::Format("expected pair_done".into()));
                };
                if !confirmed {
                    return Err(PairError::Format("pair_done before confirm".into()));
                }
                pair.verify_peer(mac)?;
                self.record = Some(pair.finish());
                self.stage = Stage::Paired;
                Ok(Step::event(ExtEvent::Paired))
            }
            Stage::Opening(ext_nonce) => {
                let Wire::Opened { nonce } = wire else {
                    return Err(PairError::Format("expected opened".into()));
                };
                let rec = self.record.as_ref().ok_or(PairError::Closed)?;
                self.stage = Stage::Open(Channel::new(rec, Side::Ext, ext_nonce, *nonce));
                Ok(Step::event(ExtEvent::Opened))
            }
            Stage::Open(mut ch) => {
                let inner = ch.open(wire)?;
                self.stage = Stage::Open(ch);
                Ok(self.inner(inner, now_ms))
            }
            Stage::Idle | Stage::Paired | Stage::Dead => {
                Err(PairError::Format("unexpected message".into()))
            }
        }
    }

    fn inner(&mut self, inner: Inner, now_ms: i64) -> Step {
        let ev = match inner {
            Inner::State(app) => ExtEvent::State(app),
            Inner::Unlock(h) => {
                self.handoff = Some((h, now_ms));
                ExtEvent::Unlock
            }
            Inner::Lock => {
                self.handoff = None;
                ExtEvent::Lock
            }
            Inner::SignedOut => {
                self.handoff = None;
                self.drop_record();
                ExtEvent::SignedOut
            }
            Inner::Unpair => {
                self.handoff = None;
                self.drop_record();
                ExtEvent::Unpair
            }
            // Only the app answers a request.
            Inner::RequestUnlock => return Step::default(),
        };
        Step::event(ev)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Opens the locked session with a handoff from the app. Refuses `other_account` (the session stays
/// as it was). The token is the extension's own stored session, which must open under the handed master
/// key and device (so the extension keeps its own server session); one that does not open is refused
/// (`own_session_unopened`), never replaced by the app's token. Without a stored session the app's token
/// is used. Then `lock::resume(.., Platform)`:
/// a refused token (401) ends the session.
pub async fn resume_from_handoff<D: HttpDriver>(
    auth: &mut AuthSession<D>,
    handoff: &Handoff,
    own_sealed_session: Option<&[u8]>,
    device_id: &str,
    email: &str,
) -> Result<(), PassError> {
    if handoff.account != account_tag(email) {
        return Err(PassError::Auth("other_account".into()));
    }
    let own = match own_sealed_session {
        Some(sealed) => Some(
            crate::persist::open_session(&handoff.master, device_id, sealed)
                .map_err(|_| PassError::Auth("own_session_unopened".into()))?,
        ),
        None => None,
    };
    let token = own.as_deref().unwrap_or(handoff.token.as_str());
    lock::resume(auth, &handoff.master, token, Proof::Platform).await
}
