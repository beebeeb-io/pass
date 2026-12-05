//! Upper bounds on what an import file may ask of the device. A hostile file gets an `ImportError`, not a hang
//! or an out-of-memory kill (jetsam on iOS). Each bound sits far above what real exports use:
//!
//! - PBKDF2 rounds: Bitwarden's default is 600 000 and its UI allows up to 2 000 000; cap 10 000 000.
//! - Argon2 memory: Bitwarden defaults to 64 MiB (UI max 1 GiB), KeePassXC to 64 MiB; cap 1 GiB.
//! - Argon2 iterations: defaults are 2 to 3 (UI max 10); cap 100. Parallelism: defaults 2 to 4; cap 16.
//! - KeePass AES-KDF rounds: KeePass targets about one second, which is some millions of rounds; cap 200 000 000.
//! - Inflated size: the largest real exports are a few hundred MB of JSON with attachments; the Beebeeb zip caps
//!   at 512 MiB and 1Password at 256 MiB, so a Proton `Data.json` or PGP packet is capped at 256 MiB each.
//! - Entries: one import of more than 200 000 items (real vaults hold hundreds to a few thousand) is refused.

use std::io::Read;

use crate::ImportError;

pub const MAX_PBKDF2_ROUNDS: u64 = 10_000_000;
pub const MAX_ARGON2_MEMORY_BYTES: u64 = 1 << 30;
pub const MAX_ARGON2_ITERATIONS: u64 = 100;
pub const MAX_ARGON2_PARALLELISM: u64 = 16;
pub const MAX_AES_KDF_ROUNDS: u64 = 200_000_000;
pub const MAX_INFLATED_BYTES: u64 = 256 << 20;
pub const MAX_ENTRIES: usize = 200_000;

fn too_big(fmt: &'static str, what: &str) -> ImportError {
    ImportError::Format(fmt, format!("{what} is above what an import accepts"))
}

pub fn check_pbkdf2(fmt: &'static str, rounds: u64) -> Result<(), ImportError> {
    if rounds > MAX_PBKDF2_ROUNDS {
        return Err(too_big(fmt, "the key derivation cost"));
    }
    Ok(())
}

pub fn check_argon2(
    fmt: &'static str,
    memory_bytes: u64,
    iterations: u64,
    parallelism: u64,
) -> Result<(), ImportError> {
    if memory_bytes > MAX_ARGON2_MEMORY_BYTES
        || iterations > MAX_ARGON2_ITERATIONS
        || parallelism > MAX_ARGON2_PARALLELISM
    {
        return Err(too_big(fmt, "the key derivation cost"));
    }
    Ok(())
}

pub fn check_entries(n: usize) -> Result<(), ImportError> {
    if n > MAX_ENTRIES {
        return Err(ImportError::Format(
            "import",
            "too many entries in one import".into(),
        ));
    }
    Ok(())
}

/// Reads at most `MAX_INFLATED_BYTES`; one more byte than that is an error (a decompression bomb).
pub fn read_capped(r: impl Read, limit: u64) -> Result<Vec<u8>, std::io::Result<()>> {
    let mut out = Vec::new();
    match r.take(limit.saturating_add(1)).read_to_end(&mut out) {
        Ok(_) if out.len() as u64 > limit => Err(Ok(())),
        Ok(_) => Ok(out),
        Err(e) => Err(Err(e)),
    }
}

/// Checks the key-derivation cost a `.kdbx` file declares in its plain header, before the keepass crate runs it.
/// Unreadable headers pass through: the parser then refuses the file with its own error.
pub fn check_kdbx(data: &[u8]) -> Result<(), ImportError> {
    const F: &str = "kdbx";
    let rd32 = |b: &[u8], at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
    };
    let Some(ver) = rd32(data, 8) else {
        return Ok(());
    };
    let major = ver >> 16;
    let mut at = 12usize;
    loop {
        let Some(&id) = data.get(at) else {
            return Ok(());
        };
        let (len, hdr) = if major >= 4 {
            match rd32(data, at + 1) {
                Some(l) => (l as usize, 5),
                None => return Ok(()),
            }
        } else {
            match data.get(at + 1..at + 3) {
                Some(b) => (u16::from_le_bytes([b[0], b[1]]) as usize, 3),
                None => return Ok(()),
            }
        };
        let Some(body) = data.get(at + hdr..at + hdr + len) else {
            return Ok(());
        };
        if major >= 4 && id == 11 {
            return check_kdbx4_kdf(F, body);
        }
        if major < 4 && id == 6 {
            if let Ok(b) = <[u8; 8]>::try_from(body) {
                if u64::from_le_bytes(b) > MAX_AES_KDF_ROUNDS {
                    return Err(too_big(F, "the key derivation cost"));
                }
            }
            return Ok(());
        }
        if id == 0 {
            return Ok(());
        }
        at += hdr + len;
    }
}

/// KDBX4 `KdfParameters`: a VariantDictionary (u16 version, then type/key/value entries, type 0 ends).
fn check_kdbx4_kdf(fmt: &'static str, d: &[u8]) -> Result<(), ImportError> {
    let (mut rounds, mut mem, mut iters, mut par) = (0u64, 0u64, 0u64, 0u64);
    let mut at = 2usize;
    while let Some(&ty) = d.get(at) {
        if ty == 0 {
            break;
        }
        let Some(kl) = d
            .get(at + 1..at + 5)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
        else {
            return Ok(());
        };
        let Some(key) = d.get(at + 5..at + 5 + kl) else {
            return Ok(());
        };
        let vl_at = at + 5 + kl;
        let Some(vl) = d
            .get(vl_at..vl_at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)
        else {
            return Ok(());
        };
        let Some(val) = d.get(vl_at + 4..vl_at + 4 + vl) else {
            return Ok(());
        };
        let num = match (ty, val.len()) {
            (0x04, 4) => u32::from_le_bytes(val.try_into().unwrap()) as u64,
            (0x05, 8) => u64::from_le_bytes(val.try_into().unwrap()),
            _ => 0,
        };
        match key {
            b"R" => rounds = num,
            b"M" => mem = num,
            b"I" => iters = num,
            b"P" => par = num,
            _ => {}
        }
        at = vl_at + 4 + vl;
    }
    if rounds > MAX_AES_KDF_ROUNDS {
        return Err(too_big(fmt, "the key derivation cost"));
    }
    check_argon2(fmt, mem, iters, par)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ty: u8, key: &str, val: &[u8]) -> Vec<u8> {
        let mut v = vec![ty];
        v.extend((key.len() as u32).to_le_bytes());
        v.extend(key.as_bytes());
        v.extend((val.len() as u32).to_le_bytes());
        v.extend(val);
        v
    }

    fn kdbx4(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut dict = vec![0x00, 0x01];
        for e in entries {
            dict.extend(e);
        }
        dict.push(0);
        let mut f = vec![
            0x03, 0x9A, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 0x00, 0x00, 0x04, 0x00,
        ];
        f.push(11);
        f.extend((dict.len() as u32).to_le_bytes());
        f.extend(dict);
        f.push(0);
        f.extend(0u32.to_le_bytes());
        f
    }

    #[test]
    fn kdbx4_argon2_costs() {
        let ok = kdbx4(&[
            entry(0x05, "M", &(64u64 << 20).to_le_bytes()),
            entry(0x05, "I", &3u64.to_le_bytes()),
            entry(0x04, "P", &4u32.to_le_bytes()),
        ]);
        assert!(check_kdbx(&ok).is_ok());
        let mem = kdbx4(&[entry(0x05, "M", &(64u64 << 30).to_le_bytes())]);
        assert!(check_kdbx(&mem).is_err());
        let it = kdbx4(&[entry(0x05, "I", &1_000_000u64.to_le_bytes())]);
        assert!(check_kdbx(&it).is_err());
        let aes = kdbx4(&[entry(0x05, "R", &u64::MAX.to_le_bytes())]);
        assert!(check_kdbx(&aes).is_err());
    }

    #[test]
    fn kdbx3_rounds_and_garbage() {
        let mut f = vec![
            0x03, 0x9A, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5, 0x01, 0x00, 0x03, 0x00,
        ];
        f.push(6);
        f.extend(8u16.to_le_bytes());
        f.extend(u64::MAX.to_le_bytes());
        assert!(check_kdbx(&f).is_err());
        assert!(check_kdbx(b"nope").is_ok());
    }

    #[test]
    fn capped_read() {
        assert!(read_capped(&[0u8; 10][..], 10).is_ok());
        assert!(read_capped(&[0u8; 11][..], 10).is_err());
    }
}
