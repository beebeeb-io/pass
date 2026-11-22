//! RFC 6238 TOTP (RFC 4226 HOTP) with `otpauth://` parsing. SHA-1/256/512, 6-8 digits, any period.
//! HMAC comes from the RustCrypto `hmac`/`sha1`/`sha2` crates; RFC test vectors cover it.

use std::fmt;

use hmac::digest::KeyInit;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TotpError {
    InvalidUri(String),
    InvalidSecret,
    InvalidParam(&'static str),
}

impl fmt::Display for TotpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUri(m) => write!(f, "invalid otpauth uri: {m}"),
            Self::InvalidSecret => write!(f, "invalid base32 secret"),
            Self::InvalidParam(p) => write!(f, "invalid parameter: {p}"),
        }
    }
}
impl std::error::Error for TotpError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totp {
    pub secret: Vec<u8>,
    pub algorithm: Algorithm,
    pub digits: u32,
    pub period: u64,
    pub issuer: Option<String>,
    pub account: Option<String>,
}

impl Totp {
    pub fn new(
        secret: Vec<u8>,
        algorithm: Algorithm,
        digits: u32,
        period: u64,
    ) -> Result<Self, TotpError> {
        if secret.is_empty() {
            return Err(TotpError::InvalidSecret);
        }
        if !(6..=8).contains(&digits) {
            return Err(TotpError::InvalidParam("digits"));
        }
        if period == 0 {
            return Err(TotpError::InvalidParam("period"));
        }
        Ok(Self {
            secret,
            algorithm,
            digits,
            period,
            issuer: None,
            account: None,
        })
    }

    /// Parse `otpauth://totp/Label?secret=...&issuer=...&algorithm=SHA1&digits=6&period=30`.
    /// A bare base32 secret is accepted too (defaults: SHA1, 6, 30).
    pub fn parse(input: &str) -> Result<Self, TotpError> {
        let input = input.trim();
        let Some(rest) = input.strip_prefix("otpauth://") else {
            return Self::new(decode_base32(input)?, Algorithm::Sha1, 6, 30);
        };
        let (kind, rest) = rest
            .split_once('/')
            .ok_or_else(|| TotpError::InvalidUri("no label".into()))?;
        if !kind.eq_ignore_ascii_case("totp") {
            return Err(TotpError::InvalidUri(format!("unsupported type {kind}")));
        }
        let (label, query) = rest.split_once('?').unwrap_or((rest, ""));
        let label = percent_decode(label);
        let (mut issuer, account) = match label.split_once(':') {
            Some((i, a)) => (Some(i.trim().to_string()), a.trim().to_string()),
            None => (None, label.trim().to_string()),
        };
        let (mut secret, mut algorithm, mut digits, mut period) =
            (None, Algorithm::Sha1, 6u32, 30u64);
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let v = percent_decode(v);
            match k.to_ascii_lowercase().as_str() {
                "secret" => secret = Some(decode_base32(&v)?),
                "issuer" if !v.is_empty() => issuer = Some(v),
                "algorithm" => {
                    algorithm = match v.to_ascii_uppercase().as_str() {
                        "SHA1" => Algorithm::Sha1,
                        "SHA256" => Algorithm::Sha256,
                        "SHA512" => Algorithm::Sha512,
                        _ => return Err(TotpError::InvalidParam("algorithm")),
                    }
                }
                "digits" => digits = v.parse().map_err(|_| TotpError::InvalidParam("digits"))?,
                "period" => period = v.parse().map_err(|_| TotpError::InvalidParam("period"))?,
                _ => {}
            }
        }
        let mut t = Self::new(
            secret.ok_or(TotpError::InvalidSecret)?,
            algorithm,
            digits,
            period,
        )?;
        t.issuer = issuer;
        t.account = if account.is_empty() {
            None
        } else {
            Some(account)
        };
        Ok(t)
    }

    /// Code for a unix timestamp in seconds.
    pub fn code_at(&self, unix_secs: u64) -> String {
        hotp(
            &self.secret,
            self.algorithm,
            unix_secs / self.period,
            self.digits,
        )
    }

    /// Seconds until the current code rolls over.
    pub fn remaining(&self, unix_secs: u64) -> u64 {
        self.period - unix_secs % self.period
    }
}

pub fn hotp(secret: &[u8], alg: Algorithm, counter: u64, digits: u32) -> String {
    let mac = hmac(alg, secret, &counter.to_be_bytes());
    let off = (mac[mac.len() - 1] & 0x0f) as usize;
    let bin = u32::from_be_bytes([mac[off] & 0x7f, mac[off + 1], mac[off + 2], mac[off + 3]]);
    let code = bin % 10u32.pow(digits);
    format!("{code:0width$}", width = digits as usize)
}

pub fn decode_base32(s: &str) -> Result<Vec<u8>, TotpError> {
    let (mut buf, mut bits, mut out) = (0u32, 0u32, Vec::new());
    for c in s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
    {
        let v = match c.to_ascii_uppercase() {
            c @ 'A'..='Z' => c as u32 - 'A' as u32,
            c @ '2'..='7' => c as u32 - '2' as u32 + 26,
            _ => return Err(TotpError::InvalidSecret),
        };
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    if out.is_empty() {
        Err(TotpError::InvalidSecret)
    } else {
        Ok(out)
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---- MAC ----

fn hmac(alg: Algorithm, key: &[u8], msg: &[u8]) -> Vec<u8> {
    fn run<M: Mac + KeyInit>(key: &[u8], msg: &[u8]) -> Vec<u8> {
        // HMAC accepts keys of any length.
        let mut m = <M as Mac>::new_from_slice(key).expect("HMAC takes any key length");
        m.update(msg);
        m.finalize().into_bytes().to_vec()
    }
    match alg {
        Algorithm::Sha1 => run::<Hmac<Sha1>>(key, msg),
        Algorithm::Sha256 => run::<Hmac<Sha256>>(key, msg),
        Algorithm::Sha512 => run::<Hmac<Sha512>>(key, msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_vectors() {
        let k1 = b"12345678901234567890".to_vec();
        let k256 = b"12345678901234567890123456789012".to_vec();
        let k512 = b"1234567890123456789012345678901234567890123456789012345678901234".to_vec();
        let cases: [(u64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1111111109, "07081804", "68084774", "25091201"),
            (1111111111, "14050471", "67062674", "99943326"),
            (1234567890, "89005924", "91819424", "93441116"),
            (2000000000, "69279037", "90698825", "38618901"),
            (20000000000, "65353130", "77737706", "47863826"),
        ];
        for (t, a, b, c) in cases {
            assert_eq!(
                Totp::new(k1.clone(), Algorithm::Sha1, 8, 30)
                    .unwrap()
                    .code_at(t),
                a
            );
            assert_eq!(
                Totp::new(k256.clone(), Algorithm::Sha256, 8, 30)
                    .unwrap()
                    .code_at(t),
                b
            );
            assert_eq!(
                Totp::new(k512.clone(), Algorithm::Sha512, 8, 30)
                    .unwrap()
                    .code_at(t),
                c
            );
        }
    }

    #[test]
    fn hotp_rfc4226() {
        let k = b"12345678901234567890";
        let exp = ["755224", "287082", "359152", "969429", "338314"];
        for (i, e) in exp.iter().enumerate() {
            assert_eq!(hotp(k, Algorithm::Sha1, i as u64, 6), *e);
        }
    }

    #[test]
    fn parse_uri() {
        let t = Totp::parse(
            "otpauth://totp/Acme%20Co:alice%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Acme%20Co&algorithm=SHA256&digits=8&period=60",
        )
        .unwrap();
        assert_eq!(t.secret, b"12345678901234567890");
        assert_eq!(
            (t.algorithm, t.digits, t.period),
            (Algorithm::Sha256, 8, 60)
        );
        assert_eq!(t.issuer.as_deref(), Some("Acme Co"));
        assert_eq!(t.account.as_deref(), Some("alice@example.com"));
        assert_eq!(t.remaining(61), 59);
        let b = Totp::parse("gezd gnbv gy3t qojq gezd gnbv gy3t qojq").unwrap();
        assert_eq!(b.code_at(59), "287082");
    }

    #[test]
    fn parse_rejects() {
        assert!(Totp::parse("otpauth://hotp/x?secret=GEZDGNBV").is_err());
        assert!(Totp::parse("otpauth://totp/x?secret=GEZDGNBV&digits=9").is_err());
        assert!(Totp::parse("otpauth://totp/x?secret=GEZDGNBV&period=0").is_err());
        assert!(Totp::parse("otpauth://totp/x").is_err());
        assert!(Totp::parse("otpauth://totp/x?secret=!!!").is_err());
        assert!(Totp::parse("otpauth://totp/x%?secret=GEZDGNBV").is_ok());
    }
}
