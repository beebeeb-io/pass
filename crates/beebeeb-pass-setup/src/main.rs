//! `beebeeb-pass-setup [--quiet] [--uninstall] [--prefix <dir>] [--register-only <dir>] [--extract <dir>]`

use std::process::ExitCode;

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("beebeeb-pass-setup runs on Windows only");
    ExitCode::from(1)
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
