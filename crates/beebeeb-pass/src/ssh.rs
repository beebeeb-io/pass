//! SSH key generation for the `ssh` item type (ed25519, OpenSSH format). Randomness from `OsRng`.
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use ssh_key::{Algorithm, HashAlg, LineEnding, PrivateKey, PublicKey, private::Ed25519Keypair};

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

/// What a pasted key pair is: `algorithm` is `ed25519`, `rsa` or `ecdsa`; `fingerprint` is `SHA256:...` as
/// `ssh-keygen -l` prints it; `public` is the OpenSSH public key line (derived from the private key when none was given).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SshInspect {
    pub algorithm: String,
    pub fingerprint: String,
    pub public: String,
}

fn algorithm_name(a: &Algorithm) -> Result<&'static str, PassError> {
    match a {
        Algorithm::Ed25519 => Ok("ed25519"),
        Algorithm::Rsa { .. } => Ok("rsa"),
        Algorithm::Ecdsa { .. } => Ok("ecdsa"),
        _ => Err(PassError::Encrypt("ssh key: unsupported key type".into())),
    }
}

/// Parse an OpenSSH public key (`public`), or when it is blank an unencrypted OpenSSH private key (`private`),
/// and describe it. When both are given, the public key must belong to the private key.
pub fn ssh_inspect(public: &str, private: &str) -> Result<SshInspect, PassError> {
    let bad = |m: &str| PassError::Encrypt(format!("ssh key: {m}"));
    let privkey = if private.trim().is_empty() {
        None
    } else {
        let k = PrivateKey::from_openssh(private.trim())
            .map_err(|_| bad("the private key is not in OpenSSH format"))?;
        if k.is_encrypted() {
            return Err(bad(
                "the private key is passphrase-protected; remove the passphrase first",
            ));
        }
        Some(k)
    };
    let pubkey = if public.trim().is_empty() {
        privkey
            .as_ref()
            .ok_or_else(|| bad("paste a public key"))?
            .public_key()
            .clone()
    } else {
        let p = PublicKey::from_openssh(public.trim())
            .map_err(|_| bad("not a valid OpenSSH public key"))?;
        if let Some(k) = &privkey
            && k.public_key().key_data() != p.key_data()
        {
            return Err(bad("the public key does not match the private key"));
        }
        p
    };
    Ok(SshInspect {
        algorithm: algorithm_name(&pubkey.algorithm())?.to_string(),
        fingerprint: pubkey.fingerprint(HashAlg::Sha256).to_string(),
        public: pubkey
            .to_openssh()
            .map_err(|_| bad("cannot write the public key"))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIK9GhwFmHADb7cMg+AgBzQV0QGRdg6Ee8o4EFlqB1QEm user@host";
    // fingerprints as printed by `ssh-keygen -lf`
    const ED_FP: &str = "SHA256:L5+vKSDa1wbB9ZU0vYc9YaQbbvxErBB+P1kaR/7mgcg";
    const RSA: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC+mBmdMpWz9abKVR9XwfVGM4iKqab8WVtxEoAaWtfvckh1OzpeWOZUt//Z8jq1/sT1BNS9hW2ynNYs/HSGR9gXnzj71YhzEllzlaxSikFTb626yheloEf6TnuWJem2CyL0hyxwzy1uQqyBPNJJ4GeOkWBDXkHutJxZwmsN5i3ImsJmJYjNWFhd2eJB1fwg16fkycan//oA2B4J4Vrdv7sfLR9WCGpSrE1tZcNZGVZzWa2yivM0Id/gFB6hiZINT0I++Xz3WzprC3CrSWKE4etqEFqnFbu8dZZ4WBEHDcx6BrTqv/mGL7Wd5DSaMUnGzmKnOYDAN9S+IE+EYnHRQIJj user@host";
    const RSA_FP: &str = "SHA256:uqHeCH8cUVOv1hSRRpdqM2ortIHEur1HsrmwUMBlJso";

    #[test]
    fn known_vectors() {
        let e = ssh_inspect(ED, "").unwrap();
        assert_eq!(
            (e.algorithm.as_str(), e.fingerprint.as_str()),
            ("ed25519", ED_FP)
        );
        let r = ssh_inspect(RSA, "").unwrap();
        assert_eq!(
            (r.algorithm.as_str(), r.fingerprint.as_str()),
            ("rsa", RSA_FP)
        );
    }

    #[test]
    fn generated_pair_roundtrips_and_private_only_derives_public() {
        let k = ssh_keygen("t").unwrap();
        let a = ssh_inspect(&k.public, &k.private).unwrap();
        assert_eq!(a.fingerprint, k.fingerprint);
        let b = ssh_inspect("", &k.private).unwrap();
        assert_eq!(b.fingerprint, k.fingerprint);
        let other = ssh_keygen("o").unwrap();
        assert!(ssh_inspect(&other.public, &k.private).is_err());
    }

    #[test]
    fn invalid_input_errors() {
        assert!(ssh_inspect("", "").is_err());
        assert!(ssh_inspect("ssh-ed25519 notbase64!!", "").is_err());
        assert!(ssh_inspect("hello world", "").is_err());
        assert!(
            ssh_inspect(
                "",
                "-----BEGIN OPENSSH PRIVATE KEY-----\nzzz\n-----END OPENSSH PRIVATE KEY-----"
            )
            .is_err()
        );
    }

    // Throwaway test keys (generated with ssh-keygen, used nowhere).
    const EC_PUB: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBIYSDP7I6KxfWuyhj+g44zzttiDt41VfNT1gYgQPpd77VXeXBRXaHsMpzfQk83Q/N3zoxfzaU7VI8t5JCvlvY1Q= t@h";
    const EC_FP: &str = "SHA256:3DjqeYuD0DOqn7VbCNExWAFYc440jfHoZfCxumhJ1WY";
    const EC_PRIV: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAaAAAABNlY2RzYS
1zaGEyLW5pc3RwMjU2AAAACG5pc3RwMjU2AAAAQQSGEgz+yOisX1rsoY/oOOM87bYg7eNV
XzU9YGIED6Xe+1V3lwUV2h7DKc30JPN0Pzd86MX82lO1SPLeSQr5b2NUAAAAoC1UoVctVK
FXAAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBIYSDP7I6KxfWuyh
j+g44zzttiDt41VfNT1gYgQPpd77VXeXBRXaHsMpzfQk83Q/N3zoxfzaU7VI8t5JCvlvY1
QAAAAhAOPwNdF9Enck2P0IfuDNAYPslyu/O/Vc9OHSPuUsSeajAAAAA3RAaAECAwQ=
-----END OPENSSH PRIVATE KEY-----";
    const ENC_PUB: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHxg23Q2L6gjtsScl4l0MhWgAbcdrSfJt8NxWpqiYdzJ t@h";
    const ENC_PRIV: &str = "-----BEGIN OPENSSH PRIVATE KEY-----
b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABCo69HenP
GS7nw9BvdVmBN4AAAAGAAAAAEAAAAzAAAAC3NzaC1lZDI1NTE5AAAAIHxg23Q2L6gjtsSc
l4l0MhWgAbcdrSfJt8NxWpqiYdzJAAAAkOlJmQuBIbLwTeJdop+mKa8pVKJkbQMu8SiTiU
lk7kELPqvG6HM1qklkvZl6380ojvHi8stvfS/mxn5E1MFQv5VTJl8NjY+fBlBupxDeLzGy
UHjaSpquVX/jdZO+O5KvgL50CG+TpCLmI/Bf0jDV4DDn/01lkRo000agEmkLg3ySo4B1t9
uUMW6dsOFg8hGcgw==
-----END OPENSSH PRIVATE KEY-----";

    #[test]
    fn ecdsa_public_and_private() {
        let a = ssh_inspect(EC_PUB, "").unwrap();
        assert_eq!(
            (a.algorithm.as_str(), a.fingerprint.as_str()),
            ("ecdsa", EC_FP)
        );
        let b = ssh_inspect("", EC_PRIV).unwrap();
        assert_eq!(b.fingerprint, EC_FP);
        assert_eq!(ssh_inspect(EC_PUB, EC_PRIV).unwrap().fingerprint, EC_FP);
        assert!(ssh_inspect(ED, EC_PRIV).is_err());
    }

    #[test]
    fn passphrase_protected_private_key_is_refused() {
        for public in ["", ENC_PUB] {
            let e = ssh_inspect(public, ENC_PRIV).unwrap_err().to_string();
            assert!(e.contains("passphrase"), "{e}");
        }
    }
}
