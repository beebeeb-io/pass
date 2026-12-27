//! Pin store for the people this account hands keys to or receives keys from (crypto-review H1.4, H1.5).
//!
//! Per peer: `{email (as typed, lower-cased), user_id, key fingerprint, compared, pinned_at}`. The first key the
//! server names for a person is pinned (TOFU); every later seal goes through core with
//! `PeerKeyExpectation::Compared(pinned fp)`, so a different key or a different user id for the same address stops
//! with `peer_key_changed` before any byte is sealed. `compared` is true only after the user ticked "the numbers match"
//! for exactly this key. The store also holds the invites this client accepted (invite id, inviter id, key
//! fingerprint): `finish_invite` runs only for those. It also keeps the address each invite was typed for, because the
//! server is blind to addresses.
//!
//! The store lives in the host's KV blob `peers`. It is sealed under the core subkey
//! `derive_file_key(master, "beebeeb-pass/peers/v1")` with `seal_raw_with_aad` (AAD the same label); no HKDF is written
//! here. Public keys and fingerprints are not secret, but the address book is the user's own, so it is sealed.
//! Nothing here is ever logged: [`PeerStore`]'s `Debug` prints only counts.

use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::{FileKey, MasterKey, derive_file_key};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api::{b64, unb64};
use crate::error::PassError;

/// Subkey label and AAD of the sealed blob.
pub const PEERS_LABEL: &[u8] = b"beebeeb-pass/peers/v1";
const VERSION: u32 = 1;

/// Error codes carried in `PassError::Format("<code>:<json>")`; see [`code_of`].
pub const COMPARE_REQUIRED: &str = "compare_required";
pub const PEER_KEY_CHANGED: &str = "peer_key_changed";
pub const INVITE_NOT_ACCEPTED: &str = "invite_not_accepted";
/// An item share to an address with no account: nothing was shared.
pub const UNKNOWN_RECIPIENT: &str = "unknown_recipient";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// As typed, trimmed and lower-cased. Empty for a peer known only by id (an inviter or a grantor: the server is
    /// blind to addresses).
    pub email: String,
    pub user_id: String,
    /// Lower-case hex of core's `key_fingerprint` of the pinned key.
    pub key_fp: String,
    /// Base64 of the pinned public key (public), so the old number can still be shown after a key change.
    pub public_key: String,
    pub compared: bool,
    /// Unix ms the pin was made (set by the host through [`PeerStore::set_now`]; 0 = unknown).
    pub pinned_at: i64,
}

/// An invite this client accepted: the only kind `finish_invite` completes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accepted {
    pub invite_id: String,
    pub inviter_id: String,
    pub key_fp: String,
    pub accepted_at: i64,
}

/// An invite this account sent, with the address it was typed for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invited {
    pub invite_id: String,
    /// Trimmed and lower-cased ([`norm_email`]).
    pub email: String,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct PeerStore {
    #[serde(default)]
    peers: Vec<Peer>,
    #[serde(default)]
    accepted: Vec<Accepted>,
    #[serde(default)]
    invited: Vec<Invited>,
    #[serde(skip)]
    now_ms: i64,
    #[serde(skip)]
    dirty: bool,
}

impl std::fmt::Debug for PeerStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PeerStore")
            .field("peers", &self.peers.len())
            .field("accepted", &self.accepted.len())
            .field("invited", &self.invited.len())
            .finish()
    }
}

pub fn norm_email(email: &str) -> String {
    email.trim().to_lowercase()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A fingerprint typed or posted by a host: 64 hex digits, any case, to the canonical lower-case form.
pub fn norm_fp(fp: &str) -> Result<String, PassError> {
    let fp = fp.trim().to_lowercase();
    if fp.len() != 64 || !fp.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(PassError::Format("key_fp is not 64 hex digits".into()));
    }
    Ok(fp)
}

/// `compare_required:{json}` and friends, from a [`PassError::Format`] built by [`coded`].
pub fn code_of(e: &PassError) -> Option<(&str, &str)> {
    let PassError::Format(m) = e else { return None };
    [
        COMPARE_REQUIRED,
        PEER_KEY_CHANGED,
        INVITE_NOT_ACCEPTED,
        UNKNOWN_RECIPIENT,
    ]
    .into_iter()
    .find_map(|c| {
        m.strip_prefix(c)
            .and_then(|r| r.strip_prefix(':'))
            .map(|j| (c, j))
    })
}

pub(crate) fn coded(code: &str, body: serde_json::Value) -> PassError {
    PassError::Format(format!("{code}:{body}"))
}

pub(crate) fn compare_required(digits: &str, key_fp: &str) -> PassError {
    coded(
        COMPARE_REQUIRED,
        json!({"digits": digits, "key_fp": key_fp}),
    )
}

pub(crate) fn peer_key_changed(
    user_id: &str,
    old_digits: &str,
    new_digits: &str,
    new_key_fp: &str,
) -> PassError {
    coded(
        PEER_KEY_CHANGED,
        json!({"user_id": user_id, "old_digits": old_digits, "new_digits": new_digits, "new_key_fp": new_key_fp}),
    )
}

impl PeerStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The host's clock for `pinned_at` / `accepted_at` (the crate has none: wasm has none).
    pub fn set_now(&mut self, now_ms: i64) {
        self.now_ms = now_ms;
    }

    /// True when the store changed since it was loaded or last sealed: the host should persist [`Self::seal`].
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the store persisted: the host calls this once the sealed blob is stored.
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn peers(&self) -> &[Peer] {
        &self.peers
    }

    pub fn accepted(&self) -> &[Accepted] {
        &self.accepted
    }

    pub fn by_email(&self, email: &str) -> Option<&Peer> {
        let e = norm_email(email);
        (!e.is_empty())
            .then(|| self.peers.iter().find(|p| p.email == e))
            .flatten()
    }

    pub fn by_user_id(&self, user_id: &str) -> Option<&Peer> {
        self.peers.iter().find(|p| p.user_id == user_id)
    }

    /// The pin a seal to `email` / `user_id` is judged against: the address when one is given (so a server that names
    /// another id for a typed address is caught), else the id. A typed address with no pin of its own is first contact (an id-only pin does not vouch for it).
    pub(crate) fn find(&self, email: &str, user_id: &str) -> Option<&Peer> {
        let e = norm_email(email);
        if e.is_empty() {
            return self.by_user_id(user_id);
        }
        // A typed address with no pin of its own is first contact, even when the id is pinned without an address.
        self.peers.iter().find(|p| p.email == e)
    }

    /// Pins (or re-pins) a peer. An existing entry for the same address, or for the same id, is replaced.
    pub(crate) fn pin(
        &mut self,
        email: &str,
        user_id: &str,
        key_fp: &str,
        public_key: &str,
        compared: bool,
    ) {
        let email = norm_email(email);
        let entry = Peer {
            email: email.clone(),
            user_id: user_id.to_string(),
            key_fp: key_fp.to_string(),
            public_key: public_key.to_string(),
            compared,
            pinned_at: self.now_ms,
        };
        let idx = self
            .peers
            .iter()
            .position(|p| !email.is_empty() && p.email == email)
            .or_else(|| {
                self.peers.iter().position(|p| {
                    p.user_id == user_id
                        && (p.email.is_empty() || email.is_empty() || p.email == email)
                })
            });
        match idx {
            Some(i) => {
                // A re-pin of the same key keeps its history; a compare is never lost by an unrelated pin.
                let keep = self.peers[i].user_id == user_id && self.peers[i].key_fp == key_fp;
                let mut e = entry;
                if keep {
                    e.compared |= self.peers[i].compared;
                    e.pinned_at = self.peers[i].pinned_at;
                    if e.email.is_empty() {
                        e.email = self.peers[i].email.clone();
                    }
                }
                self.peers[i] = e;
            }
            None => self.peers.push(entry),
        }
        self.dirty = true;
    }

    /// Sets `compared` on the peer with this id and this exact key fingerprint. False when no such pin exists.
    pub fn mark_compared(&mut self, user_id: &str, key_fp: &str) -> Result<bool, PassError> {
        let fp = norm_fp(key_fp)?;
        let Some(p) = self
            .peers
            .iter_mut()
            .find(|p| p.user_id == user_id && p.key_fp == fp)
        else {
            return Ok(false);
        };
        if !p.compared {
            p.compared = true;
            self.dirty = true;
        }
        Ok(true)
    }

    pub fn forget(&mut self, user_id: &str) {
        let n = self.peers.len();
        self.peers.retain(|p| p.user_id != user_id);
        if n != self.peers.len() {
            self.dirty = true;
        }
    }

    pub(crate) fn record_accepted(&mut self, invite_id: &str, inviter_id: &str, key_fp: &str) {
        self.accepted.retain(|a| a.invite_id != invite_id);
        self.accepted.push(Accepted {
            invite_id: invite_id.to_string(),
            inviter_id: inviter_id.to_string(),
            key_fp: key_fp.to_string(),
            accepted_at: self.now_ms,
        });
        self.dirty = true;
    }

    pub fn accepted_invite(&self, invite_id: &str) -> Option<&Accepted> {
        self.accepted.iter().find(|a| a.invite_id == invite_id)
    }

    pub(crate) fn finish_accepted(&mut self, invite_id: &str) {
        let n = self.accepted.len();
        self.accepted.retain(|a| a.invite_id != invite_id);
        if n != self.accepted.len() {
            self.dirty = true;
        }
    }

    /// Keeps the address an invite was typed for. The newest one for the same invite wins.
    pub fn note_invited(&mut self, invite_id: &str, email: &str) {
        self.invited.retain(|i| i.invite_id != invite_id);
        self.invited.push(Invited {
            invite_id: invite_id.to_string(),
            email: norm_email(email),
        });
        self.dirty = true;
    }

    /// The address invite `invite_id` was typed for, if it was sent from an app that kept it.
    pub fn invited_email(&self, invite_id: &str) -> Option<&str> {
        self.invited
            .iter()
            .find(|i| i.invite_id == invite_id)
            .map(|i| i.email.as_str())
    }

    /// Drops the addresses of invites that no longer exist. `ids`: every open invite of this account, over all its vaults.
    pub fn keep_invited<S: AsRef<str>>(&mut self, ids: &[S]) {
        let n = self.invited.len();
        self.invited
            .retain(|i| ids.iter().any(|id| id.as_ref() == i.invite_id));
        if n != self.invited.len() {
            self.dirty = true;
        }
    }

    /// The store sealed under the master key: base64 of `nonce || ciphertext`, ready for the KV `peers` blob.
    /// Clears the dirty mark.
    pub fn seal(&mut self, master: &MasterKey) -> Result<String, PassError> {
        let body = serde_json::to_vec(
            &json!({"v": VERSION, "peers": self.peers, "accepted": self.accepted, "invited": self.invited}),
        )
        .map_err(|e| PassError::Format(e.to_string()))?;
        let sealed = seal_raw_with_aad(&key(master), &body, PEERS_LABEL)
            .map_err(|e| PassError::Encrypt(e.to_string()))?;
        self.dirty = false;
        Ok(b64(&sealed))
    }

    /// Opens a sealed blob. A wrong master key or a tampered blob is [`PassError::Decrypt`]; an unknown version is a
    /// format error (never silently an empty store).
    pub fn open(master: &MasterKey, blob_b64: &str) -> Result<Self, PassError> {
        let raw = unb64(blob_b64.trim())?;
        let body =
            open_raw_with_aad(&key(master), &raw, PEERS_LABEL).map_err(|_| PassError::Decrypt)?;
        #[derive(Deserialize)]
        struct Blob {
            v: u32,
            #[serde(default)]
            peers: Vec<Peer>,
            #[serde(default)]
            accepted: Vec<Accepted>,
            #[serde(default)]
            invited: Vec<Invited>,
        }
        let b: Blob =
            serde_json::from_slice(&body).map_err(|_| PassError::Format("peers blob".into()))?;
        if b.v != VERSION {
            return Err(PassError::Format("unknown peers blob version".into()));
        }
        Ok(Self {
            peers: b.peers,
            accepted: b.accepted,
            invited: b.invited,
            now_ms: 0,
            dirty: false,
        })
    }
}

fn key(master: &MasterKey) -> FileKey {
    derive_file_key(master, PEERS_LABEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refuses_a_wrong_master() {
        let m = MasterKey::from_bytes([7; 32]);
        let mut s = PeerStore::new();
        s.set_now(5);
        s.pin(" Bob@X.eu ", "u1", &"ab".repeat(32), "cGs=", true);
        s.record_accepted("i1", "u2", &"cd".repeat(32));
        assert!(s.is_dirty());
        let blob = s.seal(&m).unwrap();
        assert!(!s.is_dirty());
        let back = PeerStore::open(&m, &blob).unwrap();
        assert_eq!(back.peers(), s.peers());
        assert_eq!(back.by_email("bob@x.eu").unwrap().pinned_at, 5);
        assert!(back.accepted_invite("i1").is_some());
        assert!(matches!(
            PeerStore::open(&MasterKey::from_bytes([8; 32]), &blob),
            Err(PassError::Decrypt)
        ));
        let mut raw = unb64(&blob).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 1;
        assert!(matches!(
            PeerStore::open(&m, &b64(&raw)),
            Err(PassError::Decrypt)
        ));
    }

    #[test]
    fn an_invite_keeps_its_address_and_an_older_file_still_opens() {
        let m = MasterKey::from_bytes([7; 32]);
        // The blob as earlier versions wrote it: no `invited`.
        let old = json!({"v": VERSION, "peers": [], "accepted": []}).to_string();
        let sealed = seal_raw_with_aad(&key(&m), old.as_bytes(), PEERS_LABEL).unwrap();
        let mut s = PeerStore::open(&m, &b64(&sealed)).unwrap();
        assert_eq!(s.invited_email("i1"), None);

        s.note_invited("i1", "old@x.eu");
        s.note_invited("i1", " Bob@X.eu ");
        s.note_invited("i2", "eva@x.eu");
        assert!(s.is_dirty());
        let blob = s.seal(&m).unwrap();
        let mut back = PeerStore::open(&m, &blob).unwrap();
        assert_eq!(back.invited_email("i1"), Some("bob@x.eu"));
        back.keep_invited(&["i1", "i2"]);
        assert!(!back.is_dirty());
        back.keep_invited(&["i2"]);
        assert!(back.is_dirty());
        assert_eq!(back.invited_email("i1"), None);
        assert_eq!(back.invited_email("i2"), Some("eva@x.eu"));
    }

    #[test]
    fn codes_parse_back() {
        let e = compare_required("1 2", &"a".repeat(64));
        let (c, j) = code_of(&e).unwrap();
        assert_eq!(c, COMPARE_REQUIRED);
        assert!(j.starts_with('{'));
        assert!(code_of(&PassError::Format("bad".into())).is_none());
    }
}
