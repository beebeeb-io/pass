#![cfg_attr(windows, windows_subsystem = "windows")]
//! `beebeeb-pass-setup [--quiet] [--uninstall] [--prefix <dir>] [--register-only <dir>] [--unregister [--prefix <dir>] on Windows] [--extract <dir>]`

use std::process::ExitCode;

/// macOS/Linux: `--register-only <dir>` writes the Firefox host manifest for `<dir>/beebeeb-pass-nm`.
#[cfg(not(windows))]
fn main() -> ExitCode {
    use beebeeb_pass_setup::plan::*;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = std::env::var_os("HOME");
    if args.iter().any(|a| a == "--unregister") {
        let Some(home) = home else {
            eprintln!("HOME is not set");
            return ExitCode::from(1);
        };
        return match unregister_unix(&home.to_string_lossy(), cfg!(target_os = "macos")) {
            Ok(removed) => {
                for p in removed {
                    println!("removed {p}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        };
    }
    let (Some(i), Some(home)) = (args.iter().position(|a| a == "--register-only"), home) else {
        eprintln!(
            "usage: beebeeb-pass-setup --register-only <dir with beebeeb-pass-nm> | --unregister"
        );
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
    // `--extract` is a scripted mode (the signing guard runs it): never show a message box.
    let quiet = args.iter().any(|a| a == "--quiet" || a == "--extract");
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
