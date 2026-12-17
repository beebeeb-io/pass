//! Session resume: keeps an unlocked session across a dead or restarted worker (and, with a server share, across a
//! browser restart) for the time the user chose.
//!
//! The host holds a random 32-byte `r`. `blob = ver || encrypt_blob(k, master_key)` with
//! `k = HKDF(r [|| server_share], "beebeeb/pass/resume/key/v1")`; ver 1 has no share (memory-only record), ver 2 adds the
//! server's share (on-disk record: the server can revoke it, so a copied profile alone does not open the vault).
//! The share lives in the same pattern as the PIN's: the server keeps `sha256(verifier)`, `verifier = HKDF(r, ".../verifier/v1")`.
//! Routes: `POST /v1/pass/resume {device_id, verifier, minutes?}` -> `{server_share}`; public `POST /v1/pass/resume/unlock` (200 share | 410
//! gone); `DELETE /v1/pass/resume/{device_id}`.
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use beebeeb_core::kdf::MasterKey;
use hkdf::Hkdf;
use serde::Deserialize;
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;

const INFO_KEY: &[u8] = b"beebeeb/pass/resume/key/v1";
const INFO_VERIFIER: &[u8] = b"beebeeb/pass/resume/verifier/v1";
const INFO_LOCAL: &[u8] = b"beebeeb/pass/resume/local/v2";
const VER_PLAIN: u8 = 1;
const VER_SHARED: u8 = 2;

fn fmt<E: std::fmt::Display>(e: E) -> PassError {
    PassError::Format(e.to_string())
}

fn check_r(r: &[u8]) -> Result<(), PassError> {
    if r.len() == 32 {
        Ok(())
    } else {
        Err(PassError::Format("resume secret must be 32 bytes".into()))
    }
}

fn check_device_id(device_id: &str) -> Result<(), PassError> {
    let ok = !device_id.is_empty()
        && device_id.len() <= 64
        && device_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(PassError::Format("bad device id".into()))
    }
}

fn hkdf32(ikm: &[u8], info: &[u8]) -> Result<Zeroizing<[u8; 32]>, PassError> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(None, ikm)
        .expand(info, &mut out[..])
        .map_err(fmt)?;
    Ok(out)
}

fn key(r: &[u8], share: Option<&[u8]>) -> Result<Zeroizing<[u8; 32]>, PassError> {
    let mut ikm = Zeroizing::new(Vec::with_capacity(64));
    ikm.extend_from_slice(r);
    if let Some(s) = share {
        ikm.extend_from_slice(s);
    }
    hkdf32(&ikm, INFO_KEY)
}

/// The local part of an on-disk record: derived from `r` one way, so the disk holds neither `r` (which opens the memory record)
/// nor a key: with the server share it opens the blob, without it nothing. The share request's verifier derives from it too.
pub fn local_part(r: &[u8]) -> Result<Zeroizing<[u8; 32]>, PassError> {
    check_r(r)?;
    hkdf32(r, INFO_LOCAL)
}

/// True when the blob needs the server share to open (version 2).
pub fn blob_needs_share(blob: &[u8]) -> bool {
    blob.first() == Some(&VER_SHARED)
}

/// Seals the master key under the secret `r` (no share: the memory record), or, with a share, under the local part and the
/// share: pass `local_part(r)` as `r` then, so the disk record's secret is never `r` itself.
pub fn export_resume(
    master: &MasterKey,
    r: &[u8],
    share: Option<&[u8]>,
) -> Result<Vec<u8>, PassError> {
    check_r(r)?;
    if share.is_some_and(|s| s.len() != 32) {
        return Err(PassError::Format("bad server share".into()));
    }
    let k = key(r, share)?;
    let enc = beebeeb_core::blob::encrypt_blob(&k, &master.to_bytes()[..])
        .map_err(|e| PassError::Encrypt(e.to_string()))?;
    let mut out = Vec::with_capacity(enc.len() + 1);
    out.push(if share.is_some() {
        VER_SHARED
    } else {
        VER_PLAIN
    });
    out.extend_from_slice(&enc);
    Ok(out)
}

/// Opens a blob: the master key, or `PassError::Decrypt` (wrong `r` or share, or a changed blob).
pub fn open_resume(blob: &[u8], r: &[u8], share: Option<&[u8]>) -> Result<MasterKey, PassError> {
    check_r(r)?;
    let (ver, body) = blob.split_first().ok_or(PassError::Decrypt)?;
    match (*ver, share) {
        (VER_PLAIN, None) | (VER_SHARED, Some(_)) => {}
        _ => return Err(PassError::Decrypt),
    }
    let k = key(r, share)?;
    let plain =
        Zeroizing::new(beebeeb_core::blob::decrypt_blob(&k, body).map_err(|_| PassError::Decrypt)?);
    let bytes: [u8; 32] = plain[..].try_into().map_err(|_| PassError::Decrypt)?;
    Ok(MasterKey::from_bytes(bytes))
}

fn verifier_b64(r: &[u8]) -> Result<Zeroizing<String>, PassError> {
    let v = hkdf32(r, INFO_VERIFIER)?;
    Ok(Zeroizing::new(STANDARD.encode(&v[..])))
}

fn body(device_id: &str, r: &[u8], minutes: Option<u32>) -> Result<String, PassError> {
    let v = verifier_b64(r)?;
    let mut b = serde_json::json!({ "device_id": device_id, "verifier": &*v });
    if let Some(m) = minutes {
        b["minutes"] = m.into();
    }
    serde_json::to_string(&b).map_err(fmt)
}

fn http_err(status: u16) -> PassError {
    // The body is dropped on purpose: it could carry a share.
    TransportError::Http {
        status,
        body: String::new(),
    }
    .into()
}

fn parse_share(text: &str) -> Result<Zeroizing<Vec<u8>>, PassError> {
    #[derive(Deserialize)]
    struct Share {
        server_share: String,
    }
    let mut r: Share =
        serde_json::from_str(text).map_err(|_| PassError::Format("bad resume response".into()))?;
    let share = STANDARD
        .decode(&r.server_share)
        .map_err(|_| PassError::Format("bad server share".into()));
    r.server_share.zeroize();
    let share = Zeroizing::new(share?);
    if share.len() != 32 {
        return Err(PassError::Format("bad server share".into()));
    }
    Ok(share)
}

/// Asks the server to hold a share for `r` (authenticated, while unlocked) for `minutes` (the user's "stay unlocked" time; the
/// server caps it at 30 days, and `None` = 30 days, what an older client gets). An error (a server without the route answers
/// 404) means the caller keeps a memory-only record.
pub async fn share_set<D: HttpDriver>(
    driver: &D,
    r: &[u8],
    device_id: &str,
    minutes: Option<u32>,
) -> Result<Zeroizing<Vec<u8>>, PassError> {
    check_r(r)?;
    check_device_id(device_id)?;
    let (status, text) = driver
        .request(
            "POST",
            "/v1/pass/resume",
            Some(body(device_id, r, minutes)?),
        )
        .await?;
    let text = Zeroizing::new(text);
    if !(200..300).contains(&status) {
        return Err(http_err(status));
    }
    parse_share(&text)
}

/// Fetches the share back (public call: the session is locked). `Ok(None)`: the server no longer holds it (410, 404 or 401:
/// signed out elsewhere, device removed, wrong `r`), so the record is dead.
pub async fn share_get<D: HttpDriver>(
    driver: &D,
    r: &[u8],
    device_id: &str,
) -> Result<Option<Zeroizing<Vec<u8>>>, PassError> {
    check_r(r)?;
    check_device_id(device_id)?;
    let (status, text) = driver
        .request_public(
            "POST",
            "/v1/pass/resume/unlock",
            Some(body(device_id, r, None)?),
        )
        .await?;
    let text = Zeroizing::new(text);
    match status {
        200..=299 => parse_share(&text).map(Some),
        401 | 404 | 410 => Ok(None),
        s => Err(http_err(s)),
    }
}

/// `DELETE /v1/pass/resume/{device_id}` (404: already gone).
pub async fn share_remove<D: HttpDriver>(driver: &D, device_id: &str) -> Result<(), PassError> {
    check_device_id(device_id)?;
    let (status, _) = driver
        .request("DELETE", &format!("/v1/pass/resume/{device_id}"), None)
        .await?;
    if (200..300).contains(&status) || status == 404 {
        Ok(())
    } else {
        Err(http_err(status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn master() -> MasterKey {
        MasterKey::from_bytes([9u8; 32])
    }

    #[test]
    fn plain_blob_round_trips_and_needs_the_right_r() {
        let r = [1u8; 32];
        let blob = export_resume(&master(), &r, None).unwrap();
        assert!(!blob_needs_share(&blob));
        assert_eq!(
            open_resume(&blob, &r, None).unwrap().to_bytes()[..],
            [9u8; 32]
        );
        assert!(matches!(
            open_resume(&blob, &[2u8; 32], None),
            Err(PassError::Decrypt)
        ));
    }

    #[test]
    fn shared_blob_does_not_open_without_or_with_a_wrong_share() {
        let r = [1u8; 32];
        let share = [5u8; 32];
        let blob = export_resume(&master(), &r, Some(&share)).unwrap();
        assert!(blob_needs_share(&blob));
        assert_eq!(
            open_resume(&blob, &r, Some(&share)).unwrap().to_bytes()[..],
            [9u8; 32]
        );
        assert!(
            open_resume(&blob, &r, None).is_err(),
            "r alone is not enough"
        );
        assert!(open_resume(&blob, &r, Some(&[6u8; 32])).is_err());
    }

    #[test]
    fn local_part_is_one_way_and_alone_opens_nothing() {
        let r = [1u8; 32];
        let local = local_part(&r).unwrap();
        assert_ne!(&local[..], &r[..]);
        let share = [5u8; 32];
        let disk = export_resume(&master(), &local[..], Some(&share)).unwrap();
        assert!(open_resume(&disk, &local[..], None).is_err());
        assert!(
            open_resume(&disk, &r, Some(&share)).is_err(),
            "r is not the disk secret"
        );
        assert_eq!(
            open_resume(&disk, &local[..], Some(&share))
                .unwrap()
                .to_bytes()[..],
            [9u8; 32]
        );
        assert_ne!(
            &*verifier_b64(&local[..]).unwrap(),
            &*verifier_b64(&r).unwrap()
        );
    }

    #[test]
    fn share_request_carries_the_chosen_minutes_only_when_given() {
        let r = [1u8; 32];
        let with: serde_json::Value =
            serde_json::from_str(&body("dev-12345678", &r, Some(15)).unwrap()).unwrap();
        assert_eq!(with["minutes"], 15);
        let without: serde_json::Value =
            serde_json::from_str(&body("dev-12345678", &r, None).unwrap()).unwrap();
        assert!(without.get("minutes").is_none(), "an older client's body");
    }

    #[test]
    fn bad_inputs_are_refused() {
        assert!(export_resume(&master(), &[1u8; 31], None).is_err());
        assert!(export_resume(&master(), &[1u8; 32], Some(&[1u8; 8])).is_err());
        assert!(open_resume(&[], &[1u8; 32], None).is_err());
        let mut blob = export_resume(&master(), &[1u8; 32], None).unwrap();
        let last = blob.len() - 1;
        blob[last] ^= 1;
        assert!(
            open_resume(&blob, &[1u8; 32], None).is_err(),
            "a changed blob"
        );
        assert!(check_device_id("../x").is_err());
    }
}
