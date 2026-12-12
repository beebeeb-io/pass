//! Native-messaging host: the browser starts this for the extension. It relays frames between the
//! browser's stdio and the app's pipe, unchanged, and says `hello` first. Frame contents are never
//! logged.

use std::io::{self, Write};
use std::process::ExitCode;

use beebeeb_pass_nm::frame;
use beebeeb_pass_nm::ipc::{Ipc, Platform, Stream};
use beebeeb_pass_nm::trust;
use beebeeb_pass_nm::{allowed_caller, browser_from_chain, endpoint, parent_chain};

const APP_CLOSED: &[u8] = br#"{"t":"app_closed"}"#;

fn app_closed() {
    let mut out = io::stdout().lock();
    let _ = frame::write(&mut out, APP_CLOSED);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(origin) = allowed_caller(&args) else {
        eprintln!("beebeeb-pass-nm: origin not allowed");
        return ExitCode::from(2);
    };

    let mut pipe = match Platform::connect(&endpoint()) {
        Ok(p) => p,
        Err(_) => {
            // No app is listening.
            app_closed();
            return ExitCode::SUCCESS;
        }
    };

    let host_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let trusted = match (pipe.peer(), host_dir) {
        (Ok(peer), Some(dir)) => trust::check_app(&peer, &dir),
        _ => trust::Trust::WrongPath("peer unknown".into()),
    };
    if !trusted.is_trusted() {
        eprintln!("beebeeb-pass-nm: pipe server refused: {trusted:?}");
        app_closed();
        return ExitCode::from(3);
    }

    let hello = format!(
        r#"{{"t":"hello","v":1,"origin":{},"browser":"{}"}}"#,
        serde_json::Value::String(origin),
        browser_from_chain(parent_chain())
    );
    if frame::write(&mut pipe, hello.as_bytes()).is_err() {
        app_closed();
        return ExitCode::SUCCESS;
    }

    // Browser -> app on a thread; app -> browser here. Either side ending ends the host.
    let mut to_app = match pipe.try_clone() {
        Ok(p) => p,
        Err(_) => return ExitCode::from(1),
    };
    std::thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        // Ends when the browser closes the port or sends something we do not relay.
        while let Ok(Some(f)) = frame::read(&mut stdin) {
            if frame::write(&mut to_app, &f).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });

    let mut stdout = io::stdout().lock();
    loop {
        match frame::read(&mut pipe) {
            Ok(Some(f)) => {
                if frame::write(&mut stdout, &f).is_err() {
                    return ExitCode::SUCCESS;
                }
            }
            _ => {
                let _ = frame::write(&mut stdout, APP_CLOSED);
                let _ = stdout.flush();
                return ExitCode::SUCCESS;
            }
        }
    }
}
