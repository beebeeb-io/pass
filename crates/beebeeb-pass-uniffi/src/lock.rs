//! Lock state, device PIN, sealed-session persistence and the offline snapshot: the wasm crate's
//! `lock.rs`, `pin.rs` and `snapshot.rs` surface (same names in snake_case), over the shared
//! `beebeeb_pass::{lock, pin, persist, snapshot}`. Secrets in and out are opaque byte blobs / JSON
//! the host keeps in its key store.

use beebeeb_pass::lock::{self, LockState, Proof};
use beebeeb_pass::pin::{PinFailure, PinRecord};
use beebeeb_pass::snapshot;

use crate::session::{Inner, PassSession, new_client};
use crate::{PassFfiError, block_on, now_ms};

type R<T> = Result<T, PassFfiError>;

/// Wrong-password back-off. `wait_until_ms` 0 = no wait.
#[derive(uniffi::Record, Debug, PartialEq, Eq)]
pub struct AttemptState {
    pub failures: u32,
    pub wait_until_ms: u64,
}

/// True for exactly six ASCII digits.
#[uniffi::export]
pub fn pin_valid(pin: String) -> bool {
    beebeeb_pass::pin::pin_valid(&pin)
}

#[uniffi::export]
impl PassSession {
    /// `"signed_out" | "open" | "screen_locked" | "vault_closed"` (a 401 reads as `vault_closed`).
    pub fn lock_state(&self) -> String {
        match lock::lock_state(&self.g().auth) {
            LockState::SignedOut => "signed_out",
            LockState::Open => "open",
            LockState::ScreenLocked => "screen_locked",
            LockState::VaultClosed => "vault_closed",
        }
        .into()
    }

    /// Opens `sealed` with the password, then the sealed session. Fails with `rate_limited:<untilMs>`,
    /// `local_check_off` or `wrong_password`; a token the server refuses (401) ends the session
    /// (`lock_state` = `vault_closed`).
    pub fn unlock_password(
        &self,
        sealed: Vec<u8>,
        password: String,
        sealed_session: Vec<u8>,
        device_id: String,
    ) -> R<()> {
        let mut g = self.ga()?;
        let r = block_on(lock::unlock_password(
            &mut g.auth,
            &sealed,
            &password,
            &sealed_session,
            &device_id,
            now_ms().max(0) as u64,
        ));
        if lock::lock_state(&g.auth) == LockState::VaultClosed {
            g.client = new_client(&g.driver, g.auth.entry_key());
        }
        r.map_err(|e| match e {
            beebeeb_pass::PassError::Auth(code) => PassFfiError::msg(code),
            e => e.into(),
        })
    }

    /// Opens a `seal_master_key_secret` blob with the 32-byte device secret (no Argon2id), then the sealed
    /// session. Not a password try. Fails with `bad_secret_length`, `wrong_secret` or `wrong_format` (a
    /// password blob: fall back to `unlock_password`, then reseal); a 401 leaves `vault_closed`.
    pub fn unlock_secret(
        &self,
        sealed: Vec<u8>,
        secret: Vec<u8>,
        sealed_session: Vec<u8>,
        device_id: String,
    ) -> R<()> {
        let secret = zeroize::Zeroizing::new(secret);
        let mut g = self.ga()?;
        let r = block_on(lock::unlock_secret(
            &mut g.auth,
            &sealed,
            &secret,
            &sealed_session,
            &device_id,
        ));
        if lock::lock_state(&g.auth) == LockState::VaultClosed {
            g.client = new_client(&g.driver, g.auth.entry_key());
        }
        r.map_err(|e| match e {
            beebeeb_pass::PassError::Auth(code) => PassFfiError::msg(code),
            e => e.into(),
        })
    }

    /// Seals the unlocked master key under the 32-byte device secret (HKDF-SHA256, own salt, v2 header);
    /// `unlock_secret` opens it. Open-verified before it returns, so a host that replaces the old blob
    /// with it (the iOS host updates the keychain item in place) only ever writes a blob that opens.
    pub fn seal_master_key_secret(&self, secret: Vec<u8>) -> R<Vec<u8>> {
        let secret = zeroize::Zeroizing::new(secret);
        let g = self.ga()?;
        let master = g
            .auth
            .master_key()
            .ok_or_else(|| PassFfiError::msg("locked"))?;
        beebeeb_pass::persist::seal_master_secret(&secret, master).map_err(|e| match e {
            beebeeb_pass::PassError::Auth(code) => PassFfiError::msg(code),
            e => e.into(),
        })
    }

    /// Back-off state of the lock screen.
    pub fn attempt_state(&self) -> AttemptState {
        let a = lock::attempts();
        AttemptState {
            failures: a.failures,
            wait_until_ms: a.wait_until_ms,
        }
    }

    /// Seals the unlocked master key under `password` (`salt || nonce || ciphertext`) for the host's
    /// key store; `unlock_password` opens it.
    pub fn seal_master_key(&self, password: String) -> R<Vec<u8>> {
        let g = self.ga()?;
        let master = g
            .auth
            .master_key()
            .ok_or_else(|| PassFfiError::msg("locked"))?;
        Ok(beebeeb_pass::persist::seal_master(&password, master)?)
    }

    /// Seals the session token for this device (bound to `device_id`). Needs an unlocked session that
    /// holds its token.
    pub fn seal_session(&self, device_id: String) -> R<Vec<u8>> {
        let g = self.ga()?;
        let master = g
            .auth
            .master_key()
            .ok_or_else(|| PassFfiError::msg("locked"))?;
        let token = g
            .auth
            .session_token()
            .ok_or_else(|| PassFfiError::msg("no_session_token"))?;
        Ok(beebeeb_pass::persist::seal_session(
            master, &device_id, token,
        )?)
    }

    /// Gives a session that holds the master key its token back from a `seal_session` blob. Fails when
    /// the master key or `device_id` differ from the sealing ones.
    pub fn resume_sealed(&self, sealed_session: Vec<u8>, device_id: String) -> R<()> {
        let mut g = self.ga()?;
        let master = g
            .auth
            .master_key()
            .ok_or_else(|| PassFfiError::msg("locked"))?;
        let token = beebeeb_pass::persist::open_session(master, &device_id, &sealed_session)?;
        g.auth.adopt_token_only(&token);
        Ok(())
    }

    /// Sets the PIN while unlocked and online. Returns the record (JSON) the host stores.
    pub fn pin_set(&self, pin: String, device_id: String) -> R<String> {
        let g = self.ga()?;
        let master = g
            .auth
            .master_key()
            .ok_or_else(|| PassFfiError::msg("locked"))?;
        let rec = block_on(beebeeb_pass::pin::pin_set(
            &g.driver, master, &pin, &device_id,
        ))?;
        serde_json::to_string(&rec).map_err(PassFfiError::msg)
    }

    /// Unlocks a locked session with the PIN record (JSON), the PIN and the sealed session. Fails with
    /// `pin_wrong:attempts_left:<n>`, `pin_gone` (third wrong try: wipe PIN and session) or, on a 401,
    /// leaves `lock_state` at `vault_closed`.
    pub fn pin_unlock(
        &self,
        pin_record: String,
        pin: String,
        device_id: String,
        sealed_session: Vec<u8>,
    ) -> R<()> {
        let rec: PinRecord =
            serde_json::from_str(&pin_record).map_err(|_| PassFfiError::msg("bad pin record"))?;
        let mut g = self.ga()?;
        let master = match block_on(beebeeb_pass::pin::pin_unlock(
            &g.driver, &rec, &pin, &device_id,
        ))? {
            Ok(m) => m,
            Err(PinFailure::Wrong { attempts_left }) => {
                return Err(PassFfiError::msg(format!(
                    "pin_wrong:attempts_left:{attempts_left}"
                )));
            }
            Err(PinFailure::Exhausted) => return Err(PassFfiError::msg("pin_gone")),
        };
        let token = beebeeb_pass::persist::open_session(&master, &device_id, &sealed_session)?;
        let r = block_on(lock::resume(&mut g.auth, &master, &token, Proof::Platform));
        if lock::lock_state(&g.auth) == LockState::VaultClosed {
            g.client = new_client(&g.driver, g.auth.entry_key());
        }
        Ok(r?)
    }

    pub fn pin_remove(&self, device_id: String) -> R<()> {
        let g = self.ga()?;
        Ok(block_on(beebeeb_pass::pin::pin_remove(
            &g.driver, &device_id,
        ))?)
    }

    /// The ciphertext-only offline copy. Call it right after a successful sync: it records "now" as
    /// the last-synced time.
    pub fn snapshot_export(&self) -> R<Vec<u8>> {
        let mut g = self.g();
        g.client.set_last_synced(now_ms().max(0) as u64);
        Ok(snapshot::snapshot_export(&g.client)?)
    }

    /// Loads a snapshot (needs the unlocked session: it unwraps the vault keys under `pass_root`).
    pub fn snapshot_load(&self, bytes: Vec<u8>) -> R<()> {
        let mut g = self.g();
        let g = &mut *g;
        let root = Inner::root_in(&g.auth, &g.local)?;
        Ok(snapshot::snapshot_load(&mut g.client, root, &bytes)?)
    }

    /// Unix ms of the last sync recorded in the loaded snapshot; 0 = never.
    pub fn last_synced(&self) -> u64 {
        snapshot::last_synced(&self.g().client)
    }
}
