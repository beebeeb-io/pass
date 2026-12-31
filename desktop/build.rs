//! Windows: embeds the version block (file/product version = the workspace version, so the exe's
//! Details tab and `(Get-Item app.exe).VersionInfo` report it) and the icon, as a raw .res for
//! the linker, so no resource compiler or extra crate is needed.

#[path = "build_res.rs"]
mod build_res;

use std::{env, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_res.rs");
    let ico = Path::new(&env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("assets/pass.ico");
    build_res::write("Beebeeb Pass", "beebeeb-pass", "beebeeb-pass.exe", &ico);
}
