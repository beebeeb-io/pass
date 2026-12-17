//! The built host against a fake app over the unix dev transport.
#![cfg(unix)]
#![cfg(debug_assertions)]

use std::io::Read;
use std::process::{Command, Stdio};

use beebeeb_pass_nm::EXTENSION_IDS;
use beebeeb_pass_nm::frame;
use beebeeb_pass_nm::ipc::{Ipc, Listener, Platform};

const HOST: &str = env!("CARGO_BIN_EXE_beebeeb-pass-nm");

/// A temp dir the socket rules accept (0700).
fn private_dir() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    d
}

fn origin() -> String {
    format!("chrome-extension://{}/", EXTENSION_IDS[0])
}

fn host(sock: &str, origin: &str) -> Command {
    let mut c = Command::new(HOST);
    c.arg(origin)
        .env("BB_PASS_PIPE", sock)
        // The app end is this test binary, not <host dir>/beebeeb-pass.
        .env("BB_PASS_EXPECT_PEER", std::env::current_exe().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    c
}

#[test]
fn hello_first_then_frames_both_ways_unchanged() {
    let dir = private_dir();
    let sock = dir.path().join("a.sock").to_string_lossy().into_owned();
    let listener = Platform::listen(&sock).unwrap();
    let mut child = host(&sock, &origin()).spawn().unwrap();
    let mut app = listener.accept().unwrap();

    let hello = frame::read(&mut app).unwrap().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&hello).unwrap();
    assert_eq!(v["t"], "hello");
    assert_eq!(v["v"], 1);
    assert_eq!(v["origin"], origin());
    assert_eq!(v["browser"], "other");

    let mut to_host = child.stdin.take().unwrap();
    let mut from_host = child.stdout.take().unwrap();
    // Not JSON on purpose: the host relays bytes, it does not parse.
    let up = b"\x00\x01 opaque \xff frame".to_vec();
    frame::write(&mut to_host, &up).unwrap();
    assert_eq!(frame::read(&mut app).unwrap().unwrap(), up);
    let down = br#"{"t":"pair_offer","pub":"AAAA"}"#.to_vec();
    frame::write(&mut app, &down).unwrap();
    assert_eq!(frame::read(&mut from_host).unwrap().unwrap(), down);

    // Browser closes: the host exits and the app sees the pipe close.
    drop(to_host);
    assert!(child.wait().unwrap().success());
    assert!(frame::read(&mut app).unwrap().is_none());
}

#[test]
fn app_going_away_tells_the_extension() {
    let dir = private_dir();
    let sock = dir.path().join("b.sock").to_string_lossy().into_owned();
    let listener = Platform::listen(&sock).unwrap();
    let mut child = host(&sock, &origin()).spawn().unwrap();
    let app = listener.accept().unwrap();
    let mut from_host = child.stdout.take().unwrap();
    drop(app);
    let f = frame::read(&mut from_host).unwrap().unwrap();
    assert_eq!(f, br#"{"t":"app_closed"}"#);
    assert!(child.wait().unwrap().success());
}

#[test]
fn bad_origin_never_connects() {
    let dir = private_dir();
    let sock = dir.path().join("c.sock").to_string_lossy().into_owned();
    let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    l.set_nonblocking(true).unwrap();
    for bad in [
        "",
        "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/",
        "https://evil.example/",
    ] {
        let mut child = host(&sock, bad).spawn().unwrap();
        let mut out = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(out.is_empty(), "nothing is written for a refused origin");
        assert_eq!(
            l.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

#[test]
fn wrong_server_path_is_refused() {
    let dir = private_dir();
    let sock = dir.path().join("d.sock").to_string_lossy().into_owned();
    let listener = Platform::listen(&sock).unwrap();
    let mut cmd = host(&sock, &origin());
    cmd.env("BB_PASS_EXPECT_PEER", "/nonexistent/beebeeb-pass");
    let mut child = cmd.spawn().unwrap();
    let mut app = listener.accept().unwrap();
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    assert!(!child.wait().unwrap().success());
    // No hello reached the impostor.
    assert!(frame::read(&mut app).unwrap().is_none());
}

#[test]
fn app_closed_when_nothing_listens() {
    let dir = private_dir();
    let sock = dir.path().join("none.sock").to_string_lossy().into_owned();
    let mut child = host(&sock, &origin()).spawn().unwrap();
    let f = frame::read(&mut child.stdout.take().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(f, br#"{"t":"app_closed"}"#);
    assert!(child.wait().unwrap().success());
}
