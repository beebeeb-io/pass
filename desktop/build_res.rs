//! Windows: writes a raw .res for the linker with the version block and the icon of the exe, so
//! the file's Details tab, a pinned button, the Start menu and the setup show the Pass icon.
//! Written by hand like the version block, so no resource compiler or extra crate is needed.

use std::{env, fs, path::Path};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const LANG_EN_US: u16 = 0x0409;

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

/// The VS_VERSION_INFO resource data (file/product version = the workspace version).
fn version_data(description: &str, internal: &str, file: &str) -> Vec<u8> {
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
        ("FileDescription", description),
        ("FileVersion", version.as_str()),
        ("InternalName", internal),
        ("OriginalFilename", file),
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
    block("VS_VERSION_INFO", 52, false, &fixed, &children)
}

/// Appends one .res resource entry (32-byte header by ordinal, data padded to 4 bytes).
fn entry(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(0x20u32.to_le_bytes());
    res.extend(0xFFFFu16.to_le_bytes());
    res.extend(kind.to_le_bytes());
    res.extend(0xFFFFu16.to_le_bytes());
    res.extend(id.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(flags.to_le_bytes());
    res.extend(LANG_EN_US.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(0u32.to_le_bytes());
    res.extend(data);
    pad4(res);
}

/// Appends every picture of the .ico as RT_ICON (ids 1..=count) and one RT_GROUP_ICON (id 1).
fn icons(res: &mut Vec<u8>, ico: &Path) {
    let raw = fs::read(ico).unwrap_or_else(|e| panic!("read {}: {e}", ico.display()));
    if raw.len() < 6
        || u16::from_le_bytes([raw[0], raw[1]]) != 0
        || u16::from_le_bytes([raw[2], raw[3]]) != 1
    {
        panic!("{}: not an .ico file", ico.display());
    }
    let count = u16::from_le_bytes([raw[4], raw[5]]) as usize;
    if raw.len() < 6 + count * 16 {
        panic!("{}: short .ico directory", ico.display());
    }
    let mut group = raw[..6].to_vec();
    for n in 0..count {
        let e = &raw[6 + n * 16..6 + n * 16 + 16];
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let offset = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let end = offset
            .checked_add(size)
            .filter(|&end| end <= raw.len())
            .unwrap_or_else(|| panic!("{}: entry {n} is outside the file", ico.display()));
        let id = (n + 1) as u16;
        entry(res, RT_ICON, id, 0x1010, &raw[offset..end]);
        // A group entry is the picture's 12 directory bytes, then its RT_ICON id.
        group.extend(&e[..12]);
        group.extend(id.to_le_bytes());
    }
    entry(res, RT_GROUP_ICON, 1, 0x1030, &group);
}

/// Writes `version.res` with the version block and the icon, and passes it to the linker.
/// Not Windows with msvc: writes nothing and returns.
pub fn write(description: &str, internal: &str, file: &str, ico: &std::path::Path) {
    println!("cargo:rerun-if-changed={}", ico.display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let mut res = Vec::new();
    // Empty leading entry every .res file starts with.
    for x in [0u32, 0x20, 0xFFFF, 0xFFFF, 0, 0, 0, 0] {
        res.extend(x.to_le_bytes());
    }
    // RT_VERSION (16), name 1, language en-US.
    entry(
        &mut res,
        RT_VERSION,
        1,
        0x0030,
        &version_data(description, internal, file),
    );
    icons(&mut res, ico);

    let out = Path::new(&env::var_os("OUT_DIR").unwrap()).join("version.res");
    fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
