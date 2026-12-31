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
mod window;

#[cfg(windows)]
fn main() -> ExitCode {
    use beebeeb_pass_setup::apply;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = windows_main(args);
    apply::delete_left_behind();
    code
}

/// Installing and removing have a window; the scripted flags never open one.
#[cfg(windows)]
fn windows_main(mut args: Vec<String>) -> ExitCode {
    use beebeeb_pass_setup::apply;
    let has = |flag: &str| args.iter().any(|a| a == flag);
    // `--extract` is a scripted mode (the signing guard runs it): never show a message box.
    let quiet = has("--quiet") || has("--extract");
    if quiet || has("--register-only") || has("--unregister") {
        return told(apply::run(&args, quiet), quiet);
    }
    let job = match apply::job(&args) {
        Ok(job) => job,
        Err(e) => return told(Err(e), false),
    };
    let (prefix, done) = (
        job.paths.prefix.clone(),
        match job.remove {
            true => {
                "Beebeeb Pass was removed (your sealed vault key stays on this PC).".to_string()
            }
            false => format!("Beebeeb Pass is installed in {}", job.paths.prefix),
        },
    );
    match window::show(job) {
        window::Shown::Closed(code) => ExitCode::from(code),
        window::Shown::Broke(result) => told(result.map(|()| done), false),
        // No window on this PC: the same work with a message box, in the folder where Pass is.
        window::Shown::NoWindow => {
            if !args.iter().any(|a| a == "--prefix") {
                args.extend(["--prefix".to_string(), prefix]);
            }
            told(apply::run(&args, false), false)
        }
    }
}

#[cfg(windows)]
fn told(result: Result<String, beebeeb_pass_setup::apply::Failure>, quiet: bool) -> ExitCode {
    use beebeeb_pass_setup::apply;
    match result {
        Ok(msg) => {
            println!("{msg}");
            if !quiet {
                apply::message_box(&msg);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            let said = match e.kept {
                true => format!(
                    "Pass was not updated\n\n{}\n\nThe Pass you had is still there.",
                    e.message
                ),
                false => e.message,
            };
            eprintln!("error: {said}");
            if !quiet {
                apply::message_box(&said);
            }
            ExitCode::from(e.code)
        }
    }
}
