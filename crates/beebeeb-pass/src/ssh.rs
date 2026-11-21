//! SSH key generation for the `ssh` item type (ed25519, OpenSSH format). Randomness from `OsRng`.
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use ssh_key::{Algorithm, HashAlg, LineEnding, PrivateKey, private::Ed25519Keypair};

use crate::error::PassError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshKeypair {
    /// OpenSSH private key (PEM).
    pub private: String,
    /// `ssh-ed25519 AAAA... comment`.
    pub public: String,
    /// `SHA256:...`.
    pub fingerprint: String,
}

pub fn ssh_keygen(comment: &str) -> Result<SshKeypair, PassError> {
    let fail = |e: ssh_key::Error| PassError::Encrypt(format!("ssh keygen: {e}"));
    let mut key = PrivateKey::from(Ed25519Keypair::random(&mut OsRng));
    debug_assert_eq!(key.algorithm(), Algorithm::Ed25519);
    key.set_comment(comment);
    let private = key.to_openssh(LineEnding::LF).map_err(fail)?.to_string();
    let public = key.public_key().to_openssh().map_err(fail)?;
    let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
    Ok(SshKeypair {
        private,
        public,
        fingerprint,
    })
}
