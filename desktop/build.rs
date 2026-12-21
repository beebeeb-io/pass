//! Windows: embeds a VERSIONINFO resource (file/product version = the workspace version), so the
//! exe's Details tab and `(Get-Item app.exe).VersionInfo` report it. Written as a raw .res for the linker,
//! so no resource compiler or extra crate is needed.

use std::{env, fs, path::Path};

fn pad4(v: &mut Vec<u8>) {
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
}

fn w(v: &mut Vec<u8>, s: &str) {
    for c in s.encode_utf16().chain(Some(0)) {
        v.extend(c.to_le_bytes());
    }
}

/// One VS_VERSIONINFO block: header, key, padded value, children.
fn block(key: &str, value_len: u16, text: bool, value: &[u8], children: &[u8]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(value_len.to_le_bytes());
    b.extend(u16::from(text).to_le_bytes());
    w(&mut b, key);
    pad4(&mut b);
    b.extend(value);
    pad4(&mut b);
    b.extend(children);
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn string(name: &str, value: &str) -> Vec<u8> {
    let mut v = Vec::new();
    w(&mut v, value);
    let words = (v.len() / 2) as u16;
    let mut b = block(name, words, true, &v, &[]);
    pad4(&mut b);
    b
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let mut n = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (a, b, c) = (n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0));
    let (ms, ls) = ((a << 16) | b, c << 16);

    let mut fixed = Vec::new();
    for x in [0xFEEF04BDu32, 0x0001_0000, ms, ls, ms, ls, 0x3f, 0, 0x0004_0004, 1, 0, 0, 0] {
        fixed.extend(x.to_le_bytes());
    }
    let mut table = Vec::new();
    for (k, v) in [
        ("CompanyName", "Initlabs B.V."),
        ("FileDescription", "Beebeeb Pass"),
        ("FileVersion", version.as_str()),
        ("InternalName", "beebeeb-pass"),
        ("OriginalFilename", "beebeeb-pass.exe"),
        ("ProductName", "Beebeeb Pass"),
        ("ProductVersion", version.as_str()),
    ] {
        table.extend(string(k, v));
    }
    let table = block("040904B0", 0, true, &[], &table);
    let mut sfi = block("StringFileInfo", 0, true, &[], &table);
    pad4(&mut sfi);
    let var = block("Translation", 4, false, &[0x09, 0x04, 0xB0, 0x04], &[]);
    let vfi = block("VarFileInfo", 0, true, &[], &var);
    let mut children = sfi;
    children.extend(vfi);
    let data = block("VS_VERSION_INFO", 52, false, &fixed, &children);

    let mut res = Vec::new();
    // Empty leading entry every .res file starts with.
    for x in [0u32, 0x20, 0xFFFF, 0xFFFF, 0, 0, 0, 0] {
        res.extend(x.to_le_bytes());
    }
    // RT_VERSION (16), name 1, language en-US.
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(0x20u32.to_le_bytes());
    res.extend([0xFF, 0xFF, 16, 0, 0xFF, 0xFF, 1, 0]);
    res.extend(0u32.to_le_bytes());
    res.extend(0x0030u16.to_le_bytes());
    res.extend(0x0409u16.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(&data);
    pad4(&mut res);

    let out = Path::new(&env::var_os("OUT_DIR").unwrap()).join("version.res");
    fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
