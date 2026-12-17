//! Unix socket transport (macOS, Linux). The socket lives in a 0700 per-user directory and every accepted
//! connection's peer is checked: same uid, and on macOS in release the Team ID signature (see `peer`).
//! `protect` is the identity: the pair file is 0600 in the user's data dir.
//!
//! Release builds keep this link OFF unless the `unix-link` feature is set: on macOS the app and host meet in the
//! app group container (see `default_endpoint`), and the pair key sits in clear in browser-pairs.json,
//! so a same-uid reader could open the vault. Debug builds (and tests) have it on.

use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use super::{Ipc, Listener, Stream};
use crate::Peer;

pub struct Unix;

/// Whether the link may run: debug builds, or release with the `unix-link` feature.
pub(crate) const fn link_allowed(debug: bool, feature: bool) -> bool {
    debug || feature
}

fn check_enabled(allowed: bool) -> io::Result<()> {
    if allowed {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "unix browser link is disabled in this build",
        ))
    }
}

fn enabled() -> io::Result<()> {
    check_enabled(link_allowed(
        cfg!(debug_assertions),
        cfg!(feature = "unix-link"),
    ))
}

pub struct UnixAcceptor(UnixListener);

pub struct UnixConn(UnixStream);

/// The user's real home directory from the account database. A sandboxed app's $HOME is its container, so
/// it is not used on macOS.
#[cfg(target_os = "macos")]
fn real_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buf = vec![0u8; 4096];
    // SAFETY: zeroed passwd is a valid out-parameter for getpwuid_r.
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut out: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: all pointers are valid for the call; buf outlives the borrowed pw_dir read below.
    let rc = unsafe {
        libc::getpwuid_r(
            super::peer::own_uid(),
            &mut pw,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut out,
        )
    };
    if rc != 0 || out.is_null() || pw.pw_dir.is_null() {
        return None;
    }
    // SAFETY: pw_dir points to a NUL-terminated string inside buf.
    let dir = unsafe { std::ffi::CStr::from_ptr(pw.pw_dir) };
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(dir.to_bytes())))
}

/// The app group container both the sandboxed app and the browser-spawned host can reach (macOS).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn group_socket(home: &std::path::Path, team: &str) -> PathBuf {
    home.join("Library")
        .join("Group Containers")
        .join(format!("{team}.io.beebeeb.pass"))
        .join("pass.sock")
}

pub(crate) fn default_endpoint() -> String {
    #[cfg(target_os = "macos")]
    if let Some(home) = real_home() {
        return group_socket(&home, super::peer::TEAM_ID)
            .to_string_lossy()
            .into_owned();
    }
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d).join("io.beebeeb.pass").join("pass.sock"),
        None => std::env::temp_dir()
            .join(format!("io.beebeeb.pass-{}", super::peer::own_uid()))
            .join("pass.sock"),
    }
    .to_string_lossy()
    .into_owned()
}

/// Same uid; on macOS in release also our Team ID. Linux's exe-path rule runs in `trust::check`.
fn verify_peer(s: &UnixStream) -> io::Result<()> {
    let own = super::peer::own_uid();
    #[cfg(target_os = "macos")]
    {
        super::peer::check_uid(super::peer::mac::peer_uid(s)?, own)?;
        if super::peer::signature_required() {
            super::peer::mac::verify_team(&super::peer::mac::peer_token(s)?, super::peer::TEAM_ID)?;
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: `cred` and `len` are valid for the call; the fd is a live socket.
        let rc = unsafe {
            libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        super::peer::check_uid(cred.uid, own)?;
    }
    let _ = (s, own);
    Ok(())
}

impl Ipc for Unix {
    type Stream = UnixConn;
    type Listener = UnixAcceptor;

    fn listen(name: &str) -> io::Result<UnixAcceptor> {
        enabled()?;
        let own = super::peer::own_uid();
        if let Some(dir) = std::path::Path::new(name).parent() {
            super::peer::secure_dir(dir, own)?;
        }
        // A leftover socket file from a crashed run is replaced, a live one is not.
        if std::path::Path::new(name).exists() {
            if UnixStream::connect(name).is_ok() {
                return Err(io::Error::new(io::ErrorKind::AddrInUse, "endpoint in use"));
            }
            let _ = std::fs::remove_file(name);
        }
        let l = UnixListener::bind(name)?;
        std::fs::set_permissions(name, std::fs::Permissions::from_mode(0o600))?;
        Ok(UnixAcceptor(l))
    }

    fn connect(name: &str) -> io::Result<UnixConn> {
        enabled()?;
        let s = UnixStream::connect(name)?;
        verify_peer(&s)?;
        Ok(UnixConn(s))
    }

    fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
        Ok(plain.to_vec())
    }

    fn unprotect(sealed: &[u8]) -> io::Result<Vec<u8>> {
        Ok(sealed.to_vec())
    }
}

impl Listener for UnixAcceptor {
    type Stream = UnixConn;
    fn accept(&self) -> io::Result<UnixConn> {
        loop {
            let (s, _) = self.0.accept()?;
            // A refused peer is dropped here; the caller's accept loop must not end because of it.
            if verify_peer(&s).is_ok() {
                return Ok(UnixConn(s));
            }
        }
    }
}

impl Read for UnixConn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for UnixConn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Stream for UnixConn {
    fn try_clone(&self) -> io::Result<Self> {
        self.0.try_clone().map(UnixConn)
    }

    #[cfg(target_os = "linux")]
    fn peer(&self) -> io::Result<Peer> {
        use std::os::fd::AsRawFd;
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: `cred` and `len` are valid for the call; the fd is a live socket.
        let rc = unsafe {
            libc::getsockopt(
                self.0.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        let exe = std::fs::read_link(format!("/proc/{}/exe", cred.pid))?;
        Ok(Peer {
            pid: cred.pid as u32,
            exe,
        })
    }

    #[cfg(target_os = "macos")]
    fn peer(&self) -> io::Result<Peer> {
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStringExt;
        let mut pid: libc::pid_t = 0;
        let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        // SAFETY: `pid` and `len` are valid for the call; the fd is a live socket.
        let rc = unsafe {
            libc::getsockopt(
                self.0.as_raw_fd(),
                0,     // SOL_LOCAL
                0x002, // LOCAL_PEERPID
                (&raw mut pid).cast(),
                &mut len,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: `buf` is valid for `buf.len()` bytes.
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if n <= 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(n as usize);
        Ok(Peer {
            pid: pid as u32,
            exe: std::ffi::OsString::from_vec(buf).into(),
        })
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn peer(&self) -> io::Result<Peer> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "peer lookup needs Linux",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_profile_refuses_link() {
        assert!(!link_allowed(false, false));
        assert!(link_allowed(false, true));
        assert!(link_allowed(true, false));
        assert_eq!(
            check_enabled(link_allowed(false, false))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported
        );
    }

    #[test]
    fn group_socket_path() {
        let p = group_socket(std::path::Path::new("/Users/u"), "R8352WDJJR");
        assert_eq!(
            p,
            PathBuf::from("/Users/u/Library/Group Containers/R8352WDJJR.io.beebeeb.pass/pass.sock")
        );
    }

    #[cfg(not(any(debug_assertions, feature = "unix-link")))]
    #[test]
    fn release_build_refuses_listen_and_connect() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("s.sock").to_string_lossy().into_owned();
        assert_eq!(
            Unix::listen(&name).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
        assert_eq!(
            Unix::connect(&name).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
    }

    #[cfg(any(debug_assertions, feature = "unix-link"))]
    #[test]
    fn listen_connect_peer_and_single_owner() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let name = dir.path().join("s.sock").to_string_lossy().into_owned();
        let l = Unix::listen(&name).unwrap();
        assert_eq!(
            Unix::listen(&name).err().unwrap().kind(),
            io::ErrorKind::AddrInUse
        );
        drop(l.accept().unwrap()); // the probe the second listen made
        let mut c = Unix::connect(&name).unwrap();
        let mut s = l.accept().unwrap();
        c.write_all(b"hi").unwrap();
        let mut b = [0u8; 2];
        s.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"hi");
        let me = std::env::current_exe().unwrap().canonicalize().unwrap();
        assert_eq!(s.peer().unwrap().exe, me);
        assert_eq!(c.peer().unwrap().pid, std::process::id());
        assert_eq!(
            Unix::unprotect(&Unix::protect(b"k").unwrap()).unwrap(),
            b"k"
        );
    }
}
