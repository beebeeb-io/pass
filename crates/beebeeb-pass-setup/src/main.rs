//! `beebeeb-pass-setup [--quiet] [--uninstall] [--prefix <dir>] [--register-only <dir>] [--extract <dir>]`

use std::process::ExitCode;

/// macOS/Linux: `--register-only <dir>` writes the Firefox host manifest for `<dir>/beebeeb-pass-nm`.
#[cfg(not(windows))]
fn main() -> ExitCode {
    use beebeeb_pass_setup::plan::*;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(i), Some(home)) = (
        args.iter().position(|a| a == "--register-only"),
        std::env::var_os("HOME"),
    ) else {
        eprintln!("usage: beebeeb-pass-setup --register-only <dir with beebeeb-pass-nm> (macOS/Linux, Firefox manifest only)");
        return ExitCode::from(1);
    };
    let Some(dir) = args.get(i + 1).and_then(|d| std::path::absolute(d).ok()) else {
        eprintln!("--register-only needs a directory");
        return ExitCode::from(64);
    };
    let home = home.to_string_lossy().into_owned();
    let manifest = if cfg!(target_os = "macos") {
        firefox_manifest_path_macos(&home)
    } else {
        firefox_manifest_path_linux(&home)
    };
    let host = dir.join("beebeeb-pass-nm").to_string_lossy().into_owned();
    for a in firefox_unix_plan(&manifest, &host) {
        if let Action::WriteFile {
            path,
            content: Content::Text(t),
        } = a
        {
            let r = std::path::Path::new(&path)
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|_| std::fs::write(&path, t));
            if let Err(e) = r {
                eprintln!("error: {path}: {e}");
                return ExitCode::from(1);
            }
            println!("wrote {path}");
        }
    }
    ExitCode::SUCCESS
}

#[cfg(windows)]
fn main() -> ExitCode {
    use beebeeb_pass_setup::apply;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quiet = args.iter().any(|a| a == "--quiet");
    let result = apply::run(&args, quiet);
    match result {
        Ok(msg) => {
            println!("{msg}");
            if !quiet {
                apply::message_box(&msg);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {}", e.message);
            if !quiet {
                apply::message_box(&e.message);
            }
            ExitCode::from(e.code)
        }
    }
}
