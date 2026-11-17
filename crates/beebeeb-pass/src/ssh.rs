#![allow(unused_variables, clippy::too_many_arguments)]
//! SSH key generation for the `ssh` item type (ed25519, OpenSSH format).
use serde::{Deserialize, Serialize};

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
    todo!("pass-web-48")
}
