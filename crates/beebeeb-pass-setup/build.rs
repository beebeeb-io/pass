//! Embeds the payload exes from `BB_PASS_PAYLOAD_DIR`. Unset = an empty payload (only `--register-only` works).

use std::{env, fs, path::Path};

const FILES: &[&str] = &["beebeeb-pass.exe", "beebeeb-pass-nm.exe"];

fn main() {
    println!("cargo:rerun-if-env-changed=BB_PASS_PAYLOAD_DIR");
    let mut out = String::from("pub const PAYLOAD: &[(&str, &[u8])] = &[\n");
    if let Some(dir) = env::var_os("BB_PASS_PAYLOAD_DIR").filter(|d| !d.is_empty()) {
        let dir = fs::canonicalize(Path::new(&dir)).expect("BB_PASS_PAYLOAD_DIR does not exist");
        for name in FILES {
            let p = dir.join(name);
            assert!(p.is_file(), "BB_PASS_PAYLOAD_DIR is missing {name}");
            println!("cargo:rerun-if-changed={}", p.display());
            out.push_str(&format!(
                "    ({name:?}, include_bytes!({:?})),\n",
                p.to_string_lossy()
            ));
        }
    }
    out.push_str("];\n");
    let dest = Path::new(&env::var_os("OUT_DIR").unwrap()).join("payload.rs");
    fs::write(dest, out).unwrap();
}
