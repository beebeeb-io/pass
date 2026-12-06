//! Export. Mirrors wasm `export.rs`: bytes for the host to save.

use beebeeb_pass::export;

use crate::session::{PassSession, uuid};
use crate::{PassFfiError, block_on};

type R<T> = Result<T, PassFfiError>;

#[uniffi::export]
impl PassSession {
    /// The encrypted Pass file (`.bbpass`, Argon2id + AES-256-GCM, see `beebeeb_pass::export`) under
    /// `file_password`. Works in local (offline) mode too.
    pub fn export_encrypted(&self, vault_ids: Vec<String>, file_password: String) -> R<Vec<u8>> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        let mut g = self.g();
        let g = &mut *g;
        if let Some(root) = g.local.as_ref() {
            return Ok(block_on(export::export_encrypted_local(
                root.pass_root(),
                &mut g.client,
                &ids,
                &file_password,
            ))?);
        }
        g.acct()?;
        Ok(block_on(export::export_encrypted(
            &g.auth,
            &mut g.client,
            &ids,
            &file_password,
        ))?)
    }

    /// Unencrypted CSV; `confirm_token` comes from `step_up` (any non-empty token in local mode, which has no
    /// account to step up against).
    pub fn export_csv(&self, vault_ids: Vec<String>, confirm_token: String) -> R<Vec<u8>> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        let mut g = self.g();
        let g = &mut *g;
        if let Some(root) = g.local.as_ref() {
            return Ok(block_on(export::export_csv_local(
                root.pass_root(),
                &mut g.client,
                &ids,
                &confirm_token,
            ))?);
        }
        g.acct()?;
        Ok(block_on(export::export_csv(
            &g.auth,
            &mut g.client,
            &ids,
            &confirm_token,
        ))?)
    }

    /// Credential Exchange (FIDO CXF JSON) of the vaults, passkey private keys included, so the bytes are
    /// plaintext secrets: the caller hands them to the system and keeps no copy. The platform's own
    /// confirmation (Face ID) is the caller's step; no step-up token is taken.
    pub fn export_cxf(&self, vault_ids: Vec<String>) -> R<Vec<u8>> {
        let ids = vault_ids
            .iter()
            .map(|s| uuid(s))
            .collect::<Result<Vec<_>, _>>()?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut g = self.ga()?;
        let g = &mut *g;
        Ok(block_on(export::export_cxf(
            &g.auth,
            &mut g.client,
            &ids,
            now_ms,
        ))?)
    }
}
