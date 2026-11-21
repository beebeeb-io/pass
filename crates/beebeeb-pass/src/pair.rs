//! Pairing and channel crypto between the Pass desktop app and the browser extension.
//!
//! Sans-IO: this module only turns messages into messages. The host relays frames, the app and the
//! extension drive these types. The password never crosses; the master key and session token cross
//! only inside [`Inner::Unlock`], sealed under the per-connection channel key.
//!
//! Pairing: the extension commits to its X25519 key and a salt (`pair_commit`), the app answers with
//! its key (`pair_offer`), the extension reveals (`pair_reveal`, the app checks the commit, which stops
//! a man in the middle grinding 6-digit codes), both show the same code, then both prove they derived
//! the same key with a MAC (`pair_confirm`, `pair_done`). A record exists only after the peer's MAC
//! verified. Everything derived binds ext_pub, app_pub, salt, pair_id and the account tag.
//!
//! Every derivation (commit, key schedule, key confirmation, channel keys) is `beebeeb_core::pair_kdf`; this
//! module owns the messages, the order of the steps and the sealed inner messages.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use beebeeb_core::kdf::{FileKey, MasterKey};
use beebeeb_core::opaque::derive_x25519_public;
use beebeeb_core::pair_kdf::{self, PairKeys};
use rand::RngCore;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

pub use beebeeb_core::pair_kdf::{PairSide as Side, account_tag};

pub const VERSION: u32 = 1;
pub const HOST_NAME: &str = "io.beebeeb.pass";

/// Why a pairing step or a connection was refused. Wire names are snake_case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    OtherAccount,
    Locked,
    Declined,
    Mismatch,
    Timeout,
    Busy,
    /// Session `open` for a pair the app has no record of.
    UnknownPair,
}

#[derive(Debug, thiserror::Error)]
pub enum PairError {
    /// The peer sent `refused`, or this side must refuse.
    #[error("refused: {0:?}")]
    Refused(Reason),
    /// Frame did not authenticate (wrong key, tampered, truncated, wrong direction or replayed aad).
    #[error("decryption failed")]
    Decrypt,
    /// `seq` was not exactly last+1: the connection must close.
    #[error("sequence out of order")]
    Seq,
    /// A message that does not belong at this step, or malformed.
    #[error("bad pair message: {0}")]
    Format(String),
    /// The channel failed once and is closed for good.
    #[error("channel closed")]
    Closed,
}

impl From<PairError> for crate::PassError {
    fn from(e: PairError) -> Self {
        match e {
            PairError::Decrypt => crate::PassError::Decrypt,
            other => crate::PassError::Format(format!("pair: {other}")),
        }
    }
}

pub type Result<T> = std::result::Result<T, PairError>;

mod b64 {
    use super::*;
    use serde::{Deserializer, Serializer, de::Error};

    pub fn ser<S: Serializer, T: AsRef<[u8]>>(v: &T, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(v.as_ref()))
    }
    pub fn de_vec<'a, D: Deserializer<'a>>(d: D) -> std::result::Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        STANDARD.decode(s).map_err(D::Error::custom)
    }
    pub fn de_32<'a, D: Deserializer<'a>>(d: D) -> std::result::Result<[u8; 32], D::Error> {
        de_vec(d)?
            .try_into()
            .map_err(|_| D::Error::custom("expected 32 bytes"))
    }
    pub fn de_16<'a, D: Deserializer<'a>>(d: D) -> std::result::Result<[u8; 16], D::Error> {
        de_vec(d)?
            .try_into()
            .map_err(|_| D::Error::custom("expected 16 bytes"))
    }

    /// Padded standard base64 of 32 bytes.
    const KEY_B64_LEN: usize = 44;

    /// A secret key: encoded into a zeroizing buffer of its final size, never into a plain `String`.
    pub fn ser_key<S: Serializer>(
        v: &Zeroizing<[u8; 32]>,
        s: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::Error;
        let mut buf = Zeroizing::new([0u8; KEY_B64_LEN]);
        let n = STANDARD
            .encode_slice(&v[..], &mut buf[..])
            .map_err(|_| S::Error::custom("key encoding"))?;
        s.serialize_str(
            std::str::from_utf8(&buf[..n]).map_err(|_| S::Error::custom("key encoding"))?,
        )
    }

    /// A secret key: decoded from the borrowed text straight into zeroizing bytes. The error never quotes
    /// the input.
    pub fn de_key<'a, D: Deserializer<'a>>(
        d: D,
    ) -> std::result::Result<Zeroizing<[u8; 32]>, D::Error> {
        struct KeyVisitor;
        impl serde::de::Visitor<'_> for KeyVisitor {
            type Value = Zeroizing<[u8; 32]>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("32 bytes as base64")
            }
            fn visit_str<E: Error>(self, v: &str) -> std::result::Result<Self::Value, E> {
                let bad = || E::custom("expected 32 bytes");
                if v.len() != KEY_B64_LEN {
                    return Err(bad());
                }
                // `decode_slice` wants room for its 33-byte estimate of 44 characters.
                let mut buf = Zeroizing::new([0u8; 33]);
                let n = STANDARD.decode_slice(v, &mut buf[..]).map_err(|_| bad())?;
                if n != 32 {
                    return Err(bad());
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&buf[..32]);
                Ok(key)
            }
        }
        d.deserialize_str(KeyVisitor)
    }
}

pub fn new_nonce() -> [u8; 16] {
    let mut n = [0u8; 16];
    OsRng.fill_bytes(&mut n);
    n
}

/// What the app tells the extension about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppState {
    Open,
    Locked,
    SignedOut,
}

/// Every outer (unencrypted) message of the link, `t`-tagged. `Hello` and `AppClosed` are made by the
/// host only; the crate carries them so all sides share one serde type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Wire {
    Hello {
        v: u32,
        origin: String,
        browser: String,
    },
    AppClosed,
    PairCommit {
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_32")]
        commit: [u8; 32],
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_32")]
        account: [u8; 32],
    },
    PairOffer {
        #[serde(
            rename = "pub",
            serialize_with = "b64::ser",
            deserialize_with = "b64::de_32"
        )]
        public: [u8; 32],
        pair_id: Uuid,
    },
    PairReveal {
        #[serde(
            rename = "pub",
            serialize_with = "b64::ser",
            deserialize_with = "b64::de_32"
        )]
        public: [u8; 32],
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_16")]
        salt: [u8; 16],
    },
    PairConfirm {
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_32")]
        mac: [u8; 32],
    },
    PairDone {
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_32")]
        mac: [u8; 32],
    },
    Refused {
        reason: Reason,
    },
    Open {
        pair_id: Uuid,
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_16")]
        nonce: [u8; 16],
    },
    Opened {
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_16")]
        nonce: [u8; 16],
    },
    Msg {
        seq: u64,
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_vec")]
        ct: Vec<u8>,
    },
}

fn random_private() -> Zeroizing<[u8; 32]> {
    let mut k = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *k);
    k
}

// ---- Handshake ----------------------------------------------------------------------------------

pub struct ExtHandshake {
    private: Zeroizing<[u8; 32]>,
    public: [u8; 32],
    salt: [u8; 16],
    account: [u8; 32],
}

impl ExtHandshake {
    /// Start pairing in the extension: the first message is `pair_commit`.
    pub fn new(email: &str) -> (Self, Wire) {
        let private = random_private();
        let public = derive_x25519_public(&private);
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let account = account_tag(email);
        let msg = Wire::PairCommit {
            commit: pair_kdf::commit(&public, &salt),
            account,
        };
        (
            Self {
                private,
                public,
                salt,
                account,
            },
            msg,
        )
    }

    /// The app's `pair_offer` arrives: reveal and derive. A `refused` is surfaced as an error.
    pub fn on_offer(self, offer: &Wire) -> Result<(PendingPair, Wire)> {
        let (app_pub, pair_id) = match offer {
            Wire::PairOffer { public, pair_id } => (*public, *pair_id),
            Wire::Refused { reason } => return Err(PairError::Refused(*reason)),
            _ => return Err(PairError::Format("expected pair_offer".into())),
        };
        let pending = PendingPair::derive(
            Side::Ext,
            &self.private,
            &self.public,
            &app_pub,
            &self.salt,
            pair_id,
            self.account,
        )?;
        Ok((
            pending,
            Wire::PairReveal {
                public: self.public,
                salt: self.salt,
            },
        ))
    }
}

pub struct AppHandshake {
    private: Zeroizing<[u8; 32]>,
    public: [u8; 32],
    pair_id: Uuid,
    account: [u8; 32],
    commit: [u8; 32],
}

impl AppHandshake {
    /// The extension's `pair_commit` arrives at an unlocked app signed in as `email`. Another account
    /// is refused (`other_account`) before any key is made.
    pub fn new(email: &str, commit: &Wire) -> Result<(Self, Wire)> {
        let (commit, account) = match commit {
            Wire::PairCommit { commit, account } => (*commit, *account),
            _ => return Err(PairError::Format("expected pair_commit".into())),
        };
        if account != account_tag(email) {
            return Err(PairError::Refused(Reason::OtherAccount));
        }
        let private = random_private();
        let public = derive_x25519_public(&private);
        let pair_id = Uuid::new_v4();
        let msg = Wire::PairOffer { public, pair_id };
        Ok((
            Self {
                private,
                public,
                pair_id,
                account,
                commit,
            },
            msg,
        ))
    }

    /// The extension's `pair_reveal` arrives: the commit must match (`mismatch`), then derive.
    pub fn on_reveal(self, reveal: &Wire) -> Result<PendingPair> {
        let (ext_pub, salt) = match reveal {
            Wire::PairReveal { public, salt } => (*public, *salt),
            Wire::Refused { reason } => return Err(PairError::Refused(*reason)),
            _ => return Err(PairError::Format("expected pair_reveal".into())),
        };
        if !pair_kdf::commit_matches(&self.commit, &ext_pub, &salt) {
            return Err(PairError::Refused(Reason::Mismatch));
        }
        PendingPair::derive(
            Side::App,
            &self.private,
            &ext_pub,
            &self.public,
            &salt,
            self.pair_id,
            self.account,
        )
    }
}

/// Keys derived, nothing stored yet: show [`code`](Self::code), swap MACs, then [`finish`](Self::finish).
pub struct PendingPair {
    side: Side,
    pair_id: Uuid,
    account: [u8; 32],
    keys: PairKeys,
    verified: bool,
}

impl PendingPair {
    fn derive(
        side: Side,
        my_private: &[u8; 32],
        ext_pub: &[u8; 32],
        app_pub: &[u8; 32],
        salt: &[u8; 16],
        pair_id: Uuid,
        account: [u8; 32],
    ) -> Result<Self> {
        let keys = PairKeys::derive(
            side,
            my_private,
            ext_pub,
            app_pub,
            salt,
            pair_id.as_bytes(),
            &account,
        )
        .map_err(|_| PairError::Format("bad public key".into()))?;
        Ok(Self {
            side,
            pair_id,
            account,
            keys,
            verified: false,
        })
    }

    /// The 6 digits both screens show.
    pub fn code(&self) -> String {
        self.keys.code().to_string()
    }

    /// This side's key-confirmation MAC (send after the user confirmed the code).
    pub fn mac(&self) -> [u8; 32] {
        self.keys.confirmation_mac(self.side)
    }

    /// Check the peer's MAC (constant time). A wrong one is `mismatch`.
    pub fn verify_peer(&mut self, mac: &[u8; 32]) -> Result<()> {
        if !self.keys.verify_confirmation_mac(self.side.peer(), mac) {
            return Err(PairError::Refused(Reason::Mismatch));
        }
        self.verified = true;
        Ok(())
    }

    /// The record to store. Only after [`verify_peer`](Self::verify_peer) succeeded (panics otherwise:
    /// a record from an unconfirmed pairing must never exist). `created_ms` is 0: the caller stamps it.
    pub fn finish(self) -> PairRecord {
        assert!(self.verified, "finish() before verify_peer()");
        PairRecord {
            pair_id: self.pair_id,
            account: self.account,
            key: self.keys.pair_key(),
            created_ms: 0,
        }
    }
}

// ---- Record, handoff, inner messages ----------------------------------------------------------

/// What each side stores after pairing. The key is base64 in serde and redacted in Debug.
#[derive(Clone, Serialize, Deserialize)]
pub struct PairRecord {
    pub pair_id: Uuid,
    #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_32")]
    pub account: [u8; 32],
    #[serde(serialize_with = "b64::ser_key", deserialize_with = "b64::de_key")]
    pub key: Zeroizing<[u8; 32]>,
    pub created_ms: i64,
}

impl std::fmt::Debug for PairRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairRecord")
            .field("pair_id", &self.pair_id)
            .field("key", &"<redacted>")
            .field("created_ms", &self.created_ms)
            .finish()
    }
}

/// What the app hands the extension on unlock. Never printed.
pub struct Handoff {
    pub master: MasterKey,
    pub token: Zeroizing<String>,
    pub account: [u8; 32],
}

impl std::fmt::Debug for Handoff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Handoff(<redacted>)")
    }
}

/// Messages inside `Wire::Msg.ct`.
#[derive(Debug)]
pub enum Inner {
    State(AppState),
    Unlock(Handoff),
    Lock,
    SignedOut,
    RequestUnlock,
    Unpair,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum InnerRepr {
    State {
        app: AppState,
    },
    Unlock {
        #[serde(serialize_with = "b64::ser_key", deserialize_with = "b64::de_key")]
        master: Zeroizing<[u8; 32]>,
        token: Zeroizing<String>,
        #[serde(serialize_with = "b64::ser", deserialize_with = "b64::de_32")]
        account: [u8; 32],
    },
    Lock,
    SignedOut,
    RequestUnlock,
    Unpair,
}

/// More than the longest inner message without its token (`unlock`: 138 bytes).
const PLAIN_FIXED_MAX: usize = 192;

impl Inner {
    fn to_plain(&self) -> Result<Zeroizing<Vec<u8>>> {
        let repr = match self {
            Inner::State(app) => InnerRepr::State { app: *app },
            Inner::Unlock(h) => InnerRepr::Unlock {
                master: h.master.to_bytes(),
                token: h.token.clone(),
                account: h.account,
            },
            Inner::Lock => InnerRepr::Lock,
            Inner::SignedOut => InnerRepr::SignedOut,
            Inner::RequestUnlock => InnerRepr::RequestUnlock,
            Inner::Unpair => InnerRepr::Unpair,
        };
        // One allocation that is never outgrown (a JSON-escaped character is at most 6 bytes), so no
        // unwiped copy of the master key or the token is left behind by a reallocation.
        let token_len = match &repr {
            InnerRepr::Unlock { token, .. } => token.len(),
            _ => 0,
        };
        let mut out = Zeroizing::new(Vec::with_capacity(PLAIN_FIXED_MAX + 6 * token_len));
        serde_json::to_writer(&mut *out, &repr).map_err(|e| PairError::Format(e.to_string()))?;
        Ok(out)
    }

    fn from_plain(plain: &[u8]) -> Result<Self> {
        let repr: InnerRepr =
            serde_json::from_slice(plain).map_err(|e| PairError::Format(e.to_string()))?;
        Ok(match repr {
            InnerRepr::State { app } => Inner::State(app),
            InnerRepr::Unlock {
                master,
                token,
                account,
            } => Inner::Unlock(Handoff {
                master: MasterKey::from_bytes(*master),
                token,
                account,
            }),
            InnerRepr::Lock => Inner::Lock,
            InnerRepr::SignedOut => Inner::SignedOut,
            InnerRepr::RequestUnlock => Inner::RequestUnlock,
            InnerRepr::Unpair => Inner::Unpair,
        })
    }
}

// ---- Channel ----------------------------------------------------------------------------------

/// One connection's AEAD stream. Per-direction keys from the pair key and both nonces; `seq` starts at 1
/// and must arrive exactly in order. After any failed `open` the channel is closed for good.
pub struct Channel {
    pair_id: Uuid,
    send_key: FileKey,
    recv_key: FileKey,
    send_seq: u64,
    recv_seq: u64,
    closed: bool,
}

impl Channel {
    pub fn new(record: &PairRecord, side: Side, ext_nonce: [u8; 16], app_nonce: [u8; 16]) -> Self {
        let keys = pair_kdf::channel_keys(&record.key, &ext_nonce, &app_nonce);
        let (e2a, a2e) = (keys.ext_to_app, keys.app_to_ext);
        let (send_key, recv_key) = if side == Side::Ext {
            (e2a, a2e)
        } else {
            (a2e, e2a)
        };
        Self {
            pair_id: record.pair_id,
            send_key,
            recv_key,
            send_seq: 0,
            recv_seq: 0,
            closed: false,
        }
    }

    fn aad(&self, seq: u64) -> [u8; 24] {
        let mut aad = [0u8; 24];
        aad[..16].copy_from_slice(self.pair_id.as_bytes());
        aad[16..].copy_from_slice(&seq.to_be_bytes());
        aad
    }

    pub fn seal(&mut self, msg: &Inner) -> Result<Wire> {
        if self.closed {
            return Err(PairError::Closed);
        }
        let plain = msg.to_plain()?;
        let seq = self.send_seq + 1;
        let ct = beebeeb_core::encrypt::seal_raw_with_aad(&self.send_key, &plain, &self.aad(seq))
            .map_err(|e| PairError::Format(e.to_string()))?;
        self.send_seq = seq;
        Ok(Wire::Msg { seq, ct })
    }

    pub fn open(&mut self, wire: &Wire) -> Result<Inner> {
        if self.closed {
            return Err(PairError::Closed);
        }
        let r = self.open_inner(wire);
        if r.is_err() {
            self.closed = true;
        }
        r
    }

    fn open_inner(&mut self, wire: &Wire) -> Result<Inner> {
        let Wire::Msg { seq, ct } = wire else {
            return Err(PairError::Format("expected msg".into()));
        };
        if *seq != self.recv_seq + 1 {
            return Err(PairError::Seq);
        }
        let plain = beebeeb_core::encrypt::open_raw_with_aad(&self.recv_key, ct, &self.aad(*seq))
            .map(Zeroizing::new)
            .map_err(|_| PairError::Decrypt)?;
        let inner = Inner::from_plain(&plain)?;
        self.recv_seq = *seq;
        Ok(inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wire text of a key and of `unlock` is what the plain serializer wrote before, and the plaintext
    /// buffer is never outgrown.
    #[test]
    fn key_serde_is_byte_identical_and_presized() {
        let key: [u8; 32] = std::array::from_fn(|i| 0xf0 ^ (i as u8).wrapping_mul(7));
        let rec = PairRecord {
            pair_id: Uuid::nil(),
            account: [3u8; 32],
            key: Zeroizing::new(key),
            created_ms: 5,
        };
        let json = serde_json::to_string(&rec).unwrap();
        let expect = format!(
            "{{\"pair_id\":\"{}\",\"account\":\"{}\",\"key\":\"{}\",\"created_ms\":5}}",
            Uuid::nil(),
            STANDARD.encode([3u8; 32]),
            STANDARD.encode(key)
        );
        assert_eq!(json, expect);
        let back: PairRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(*back.key, key);
        // From a reader too (no borrowed input).
        let back: PairRecord = serde_json::from_reader(json.as_bytes()).unwrap();
        assert_eq!(*back.key, key);
        for bad in [
            STANDARD.encode([1u8; 31]),
            STANDARD.encode([1u8; 33]),
            "!".repeat(44),
            String::new(),
        ] {
            let j = json.replace(&STANDARD.encode(key), &bad);
            assert!(serde_json::from_str::<PairRecord>(&j).is_err(), "{bad}");
        }

        // A token made only of characters that escape to 6 bytes: the worst case for the buffer.
        let token = "\u{1}".repeat(40);
        let msg = Inner::Unlock(Handoff {
            master: MasterKey::from_bytes(key),
            token: Zeroizing::new(token.clone()),
            account: [9u8; 32],
        });
        let plain = msg.to_plain().unwrap();
        assert_eq!(
            plain.capacity(),
            PLAIN_FIXED_MAX + 6 * token.len(),
            "never reallocated"
        );
        let expect = format!(
            "{{\"t\":\"unlock\",\"master\":\"{}\",\"token\":\"{}\",\"account\":\"{}\"}}",
            STANDARD.encode(key),
            "\\u0001".repeat(40),
            STANDARD.encode([9u8; 32])
        );
        assert_eq!(std::str::from_utf8(&plain).unwrap(), expect);
        assert!(expect.len() - 6 * token.len() < PLAIN_FIXED_MAX);
        let Inner::Unlock(h) = Inner::from_plain(&plain).unwrap() else {
            panic!("unlock")
        };
        assert_eq!(*h.master.to_bytes(), key);
        assert_eq!(*h.token, token);
    }
}
