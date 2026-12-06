//! Dev/test transport: a plain Unix socket. Debug builds only: in release it refuses to listen or
//! connect. `protect` is the identity (macOS replaces this module).

use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use super::{Ipc, Listener, Stream};
use crate::Peer;

pub struct Unix;

pub struct UnixAcceptor(UnixListener);

pub struct UnixConn(UnixStream);

fn refuse_in_release() -> io::Result<()> {
    if cfg!(debug_assertions) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the unix socket transport is for debug builds only",
        ))
    }
}

pub(crate) fn default_endpoint() -> String {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d).join("io.beebeeb.pass.sock"),
        None => {
            // SAFETY: getuid has no preconditions.
            let uid = unsafe { libc::getuid() };
            std::env::temp_dir().join(format!("io.beebeeb.pass.{uid}.sock"))
        }
    }
    .to_string_lossy()
    .into_owned()
}

impl Ipc for Unix {
    type Stream = UnixConn;
    type Listener = UnixAcceptor;

    fn listen(name: &str) -> io::Result<UnixAcceptor> {
        refuse_in_release()?;
        // Dev only: a leftover socket file from a crashed run is replaced, a live one is not.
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
        refuse_in_release()?;
        UnixStream::connect(name).map(UnixConn)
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
        refuse_in_release()?;
        self.0.accept().map(|(s, _)| UnixConn(s))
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

    #[cfg(not(debug_assertions))]
    #[test]
    fn refuses_in_release() {
        let dir = std::env::temp_dir().join("bb-pass-nm-release-test.sock");
        let name = dir.to_string_lossy().into_owned();
        assert_eq!(
            Unix::listen(&name).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
        assert_eq!(
            Unix::connect(&name).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
        assert!(!dir.exists());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn listen_connect_peer_and_single_owner() {
        let dir = tempfile::tempdir().unwrap();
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
