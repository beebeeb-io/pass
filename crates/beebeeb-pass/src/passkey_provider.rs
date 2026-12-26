//! Software WebAuthn authenticator for the Pass extension provider. P-256 keygen, ES256 and the COSE key come from core
//! (`webauthn_cred`), and so does the PKCS#8 form of the private key (`model::Passkey.key`, base64, which the vault
//! encrypts) and the SPKI form of the public key; this module owns the rpId check, authenticatorData and the "none"
//! attestation.
//!
//! `request_json` is the extension's `CreateRequest` / `GetRequest` (binary fields base64url); the result is its
//! `CredentialJSON`. Flags are UP|BE (+BS when the caller says `backed_up`, +AT on create), and UV only when the caller says the user was
//! verified; every app passes `backed_up` true, also for an offline vault, since Apple requires BS from a provider;
//! signCount 0, attestation "none".
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use beebeeb_core::webauthn_cred::{COSE_ALG_ES256, CredentialKey};
use rand::RngCore;
use rand::rngs::OsRng;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::error::PassError;
use crate::model::Passkey;

/// The Beebeeb Pass AAGUID, generated once (random v4), never changed.
pub const AAGUID: [u8; 16] = [
    0x6b, 0x1e, 0x0c, 0x5a, 0x93, 0x4d, 0x4f, 0x27, 0x8a, 0x3e, 0xd1, 0x72, 0x5b, 0x08, 0xc4, 0xe9,
];

const UP: u8 = 0x01;
const UV: u8 = 0x04;
const BE: u8 = 0x08;
const BS: u8 = 0x10;
const AT: u8 = 0x40;

pub struct Created {
    pub record: Passkey,
    pub credential: Value,
}

#[derive(Deserialize)]
struct CreateRequest {
    challenge: String,
    rp: RpIn,
    user: UserIn,
    #[serde(default, rename = "pubKeyCredParams")]
    pub_key_cred_params: Vec<ParamIn>,
    #[serde(default, rename = "excludeCredentials")]
    exclude_credentials: Vec<CredIn>,
}
#[derive(Deserialize)]
struct RpIn {
    id: Option<String>,
}
#[derive(Deserialize)]
struct UserIn {
    id: String,
    name: String,
}
#[derive(Deserialize)]
struct ParamIn {
    #[serde(rename = "type")]
    kind: String,
    alg: i64,
}
#[derive(Deserialize)]
struct CredIn {
    id: String,
}
#[derive(Deserialize)]
struct GetRequest {
    challenge: String,
    #[serde(rename = "rpId")]
    rp_id: Option<String>,
    #[serde(default, rename = "allowCredentials")]
    allow_credentials: Vec<CredIn>,
}

fn err(code: &str) -> PassError {
    PassError::Auth(code.to_string())
}
fn malformed() -> PassError {
    err("passkey_malformed")
}
fn b64u(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}

/// scheme, lowercase host of an origin like `https://a.example.com:8443`.
fn split_origin(origin: &str) -> Option<(&str, String)> {
    let (scheme, rest) = origin.split_once("://")?;
    let auth = rest.split(['/', '?', '#']).next()?;
    if auth.contains('@') || auth.is_empty() {
        return None;
    }
    let host = if auth.starts_with('[') {
        auth.split_once(']').map(|(h, _)| format!("{h}]"))?
    } else {
        auth.split(':').next()?.to_string()
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme, host.to_ascii_lowercase()))
}

fn is_ip(h: &str) -> bool {
    h.starts_with('[') || h.parse::<std::net::Ipv4Addr>().is_ok()
}

/// A page may use an rpId that is its own host or a parent of it (WebAuthn §5.1.3), over https (or http on localhost /
/// 127.0.0.1). Never a public suffix (PSL: `co.uk`, `github.io`), never an IP parent.
pub fn rp_id_allowed(rp_id: &str, origin: &str) -> bool {
    let Some((scheme, host)) = split_origin(origin) else {
        return false;
    };
    let local = host == "localhost" || host == "127.0.0.1";
    if !(scheme == "https" || (scheme == "http" && local)) {
        return false;
    }
    let rp = rp_id.to_ascii_lowercase();
    if rp.is_empty() || rp.ends_with('.') || rp != rp_id {
        return false;
    }
    if rp == host {
        return local || (!is_ip(&rp) && psl::domain(rp.as_bytes()).is_some());
    }
    host.ends_with(&format!(".{rp}"))
        && !is_ip(&rp)
        && !is_ip(&host)
        && psl::domain(rp.as_bytes()).is_some()
}

fn resolve_rp(rp: Option<&str>, origin: &str) -> Result<String, PassError> {
    let (_, host) = split_origin(origin).ok_or_else(malformed)?;
    let rp = rp.map(str::to_string).unwrap_or(host);
    if rp_id_allowed(&rp, origin) {
        Ok(rp)
    } else {
        Err(err("passkey_rp_mismatch"))
    }
}

fn decode(s: &str) -> Result<Vec<u8>, PassError> {
    URL_SAFE_NO_PAD.decode(s).map_err(|_| malformed())
}

fn client_data(kind: &str, challenge: &str, origin: &str) -> Result<Vec<u8>, PassError> {
    decode(challenge)?;
    let s = |v: &str| serde_json::to_string(v).map_err(|_| malformed());
    Ok(format!(
        "{{\"type\":{},\"challenge\":{},\"origin\":{},\"crossOrigin\":false}}",
        s(kind)?,
        s(challenge)?,
        s(origin)?
    )
    .into_bytes())
}

/// UP|BE always; BS only when `backed_up`, which every app passes as true (Apple requires it, also for an
/// offline vault); UV when the user was verified for this ceremony.
fn flags(user_verified: bool, backed_up: bool) -> u8 {
    UP | BE | if backed_up { BS } else { 0 } | if user_verified { UV } else { 0 }
}

fn rp_hash(rp_id: &str) -> [u8; 32] {
    Sha256::digest(rp_id.as_bytes()).into()
}

/// CBOR byte string / text string / map heads (lengths below 65536), enough for the "none" attestation object.
fn head(major: u8, n: usize, out: &mut Vec<u8>) {
    let m = major << 5;
    match n {
        0..=23 => out.push(m | n as u8),
        24..=255 => out.extend_from_slice(&[m | 24, n as u8]),
        _ => out.extend_from_slice(&[m | 25, (n >> 8) as u8, n as u8]),
    }
}

/// `{"fmt": "none", "attStmt": {}, "authData": bytes}` in CTAP canonical key order (length, then bytewise).
fn attestation_object(auth_data: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    head(5, 3, &mut o);
    for (k, v) in [("fmt", "none"), ("attStmt", "")] {
        head(3, k.len(), &mut o);
        o.extend_from_slice(k.as_bytes());
        if k == "fmt" {
            head(3, v.len(), &mut o);
            o.extend_from_slice(v.as_bytes());
        } else {
            head(5, 0, &mut o);
        }
    }
    head(3, 8, &mut o);
    o.extend_from_slice(b"authData");
    head(2, auth_data.len(), &mut o);
    o.extend_from_slice(auth_data);
    o
}

/// Register: a new key, the passkey record for the vault, and the "none" attestation for the page. `user_verified`
/// sets the UV flag: true only when the user was verified (password, PIN or biometrics) for this ceremony.
pub fn create(
    request_json: &str,
    origin: &str,
    now_ms: i64,
    user_verified: bool,
    backed_up: bool,
) -> Result<Created, PassError> {
    let req: CreateRequest = serde_json::from_str(request_json).map_err(|_| malformed())?;
    let rp_id = resolve_rp(req.rp.id.as_deref(), origin)?;
    if !req.pub_key_cred_params.is_empty()
        && !req
            .pub_key_cred_params
            .iter()
            .any(|p| p.kind == "public-key" && p.alg == COSE_ALG_ES256)
    {
        return Err(err("passkey_alg_unsupported"));
    }
    decode(&req.user.id)?;
    let client_data = client_data("webauthn.create", &req.challenge, origin)?;

    let key = CredentialKey::generate();
    let mut cred_id = [0u8; 32];
    let mut rec_id = [0u8; 16];
    OsRng.fill_bytes(&mut cred_id);
    OsRng.fill_bytes(&mut rec_id);
    let credential_id = b64u(&cred_id);
    if req
        .exclude_credentials
        .iter()
        .any(|e| e.id == credential_id)
    {
        return Err(malformed());
    }

    let cose = key.cose_public_key();
    let mut auth = rp_hash(&rp_id).to_vec();
    auth.push(flags(user_verified, backed_up) | AT);
    auth.extend_from_slice(&[0, 0, 0, 0]);
    auth.extend_from_slice(&AAGUID);
    auth.extend_from_slice(&(cred_id.len() as u16).to_be_bytes());
    auth.extend_from_slice(&cred_id);
    auth.extend_from_slice(&cose);

    let spki = key.public_key_spki_der();

    let record = Passkey {
        id: b64u(&rec_id),
        rp_id,
        user_name: req.user.name,
        user_handle: req.user.id,
        credential_id: credential_id.clone(),
        key: key.to_pkcs8_base64().as_str().to_owned(),
        alg: COSE_ALG_ES256,
        created: now_ms,
    };
    let credential = json!({
        "id": credential_id, "rawId": credential_id, "type": "public-key", "authenticatorAttachment": "platform",
        "response": {
            "clientDataJSON": b64u(&client_data),
            "attestationObject": b64u(&attestation_object(&auth)),
            "authenticatorData": b64u(&auth),
            "publicKey": b64u(&spki),
            "publicKeyAlgorithm": COSE_ALG_ES256,
        }
    });
    Ok(Created { record, credential })
}

/// Signs an assertion whose authenticatorData the caller already has (iOS hands over a ready clientDataHash).
/// Refuses unless the authenticatorData is at least 37 bytes, its rpIdHash is SHA-256 of the record's rpId, and the
/// hash is 32 bytes. Returns the DER ES256 signature over `authenticator_data || client_data_hash`.
pub fn sign_assertion(
    record: &Passkey,
    authenticator_data: &[u8],
    client_data_hash: &[u8],
) -> Result<Vec<u8>, PassError> {
    if record.alg != COSE_ALG_ES256 {
        return Err(err("passkey_alg_unsupported"));
    }
    let hash: [u8; 32] = client_data_hash.try_into().map_err(|_| malformed())?;
    if authenticator_data.len() < 37 {
        return Err(malformed());
    }
    if authenticator_data[..32] != rp_hash(&record.rp_id) {
        return Err(err("passkey_rp_mismatch"));
    }
    let key = CredentialKey::from_pkcs8_base64(&record.key).map_err(|_| malformed())?;
    Ok(key.sign(authenticator_data, &hash))
}

/// An assertion over a caller-supplied clientDataHash: core builds the authenticatorData.
pub struct Assertion {
    pub authenticator_data: Vec<u8>,
    pub signature: Vec<u8>,
}

/// Sign in when the system supplies `client_data_hash` (and `rp_id`): builds authenticatorData (no AT; flags as in
/// [`get`]) and signs it. The rpId must equal the record's.
pub fn get_with_client_data_hash(
    record: &Passkey,
    rp_id: &str,
    client_data_hash: &[u8],
    user_verified: bool,
    backed_up: bool,
) -> Result<Assertion, PassError> {
    if record.rp_id != rp_id {
        return Err(err("passkey_rp_mismatch"));
    }
    let mut auth = rp_hash(rp_id).to_vec();
    auth.push(flags(user_verified, backed_up));
    auth.extend_from_slice(&[0, 0, 0, 0]);
    let signature = sign_assertion(record, &auth, client_data_hash)?;
    Ok(Assertion {
        authenticator_data: auth,
        signature,
    })
}

/// Sign in with a stored passkey: authenticatorData (no AT) and a DER ES256 signature over
/// `authenticatorData || SHA-256(clientDataJSON)`. `user_verified` sets the UV flag, as in [`create`].
pub fn get(
    record: &Passkey,
    request_json: &str,
    origin: &str,
    user_verified: bool,
    backed_up: bool,
) -> Result<Value, PassError> {
    let req: GetRequest = serde_json::from_str(request_json).map_err(|_| malformed())?;
    let rp_id = resolve_rp(req.rp_id.as_deref(), origin)?;
    if record.rp_id != rp_id {
        return Err(err("passkey_rp_mismatch"));
    }
    if record.alg != COSE_ALG_ES256 {
        return Err(err("passkey_alg_unsupported"));
    }
    if !req.allow_credentials.is_empty()
        && !req
            .allow_credentials
            .iter()
            .any(|c| c.id == record.credential_id)
    {
        return Err(malformed());
    }
    let key = CredentialKey::from_pkcs8_base64(&record.key).map_err(|_| malformed())?;
    let client_data = client_data("webauthn.get", &req.challenge, origin)?;
    let mut auth = rp_hash(&rp_id).to_vec();
    auth.push(flags(user_verified, backed_up));
    auth.extend_from_slice(&[0, 0, 0, 0]);
    let hash: [u8; 32] = Sha256::digest(&client_data).into();
    let sig = key.sign(&auth, &hash);
    Ok(json!({
        "id": record.credential_id, "rawId": record.credential_id, "type": "public-key",
        "authenticatorAttachment": "platform",
        "response": {
            "clientDataJSON": b64u(&client_data),
            "authenticatorData": b64u(&auth),
            "signature": b64u(&sig),
            "userHandle": record.user_handle,
        }
    }))
}
