//! Who may be on the other end of the unix socket. The socket sits in a 0700 per-user directory
//! (`secure_dir`), the peer's uid must be ours (`check_uid`), and on macOS a release peer must carry our
//! Apple Team ID (`mac::verify_team`, bound to the peer's audit token so a reused pid cannot pass). On Linux
//! the exe path rule in `trust::check` (/proc/<pid>/exe) only compares paths: any same-uid process can still
//! connect, so the Linux link is not a trust boundary until the pair key is sealed.

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;

/// Team ID every release binary is signed under (Developer ID, Initlabs B.V.).
pub const TEAM_ID: &str = "R8352WDJJR";

/// Release macOS builds demand the Team ID signature; `dev-unsigned` is for local packaging only.
pub fn signature_required() -> bool {
    cfg!(all(
        target_os = "macos",
        not(debug_assertions),
        not(feature = "dev-unsigned")
    ))
}

pub fn own_uid() -> u32 {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() }
}

/// The peer must run as the same user.
pub fn check_uid(peer_uid: u32, own: u32) -> io::Result<()> {
    if peer_uid == own {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "peer runs as another user",
        ))
    }
}

/// The directory that holds the socket: created 0700 when missing; an existing one must be a real
/// directory (no symlink) owned by us with no group/other access.
pub fn secure_dir(dir: &Path, own: u32) -> io::Result<()> {
    if std::fs::symlink_metadata(dir).is_err() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let m = std::fs::symlink_metadata(dir)?;
    check_dir_meta(m.is_dir(), m.uid(), m.mode(), own)
}

fn check_dir_meta(is_dir: bool, uid: u32, mode: u32, own: u32) -> io::Result<()> {
    if !is_dir || uid != own || mode & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "socket directory is not a private per-user directory (needs 0700, owned by this user; found uid {uid} mode {mode:o}, dir {is_dir})"
            ),
        ));
    }
    Ok(())
}

/// Code requirement a peer must satisfy: Apple-anchored and signed under `team`.
pub fn team_requirement(team: &str) -> String {
    format!("anchor apple generic and certificate leaf[subject.OU] = \"{team}\"")
}

#[cfg(target_os = "macos")]
pub mod mac {
    use super::*;
    use std::ffi::{CString, c_char, c_void};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    type Ref = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: u8;
        static kCFTypeDictionaryValueCallBacks: u8;
        fn CFDataCreate(alloc: Ref, bytes: *const u8, len: isize) -> Ref;
        fn CFStringCreateWithCString(alloc: Ref, s: *const c_char, enc: u32) -> Ref;
        fn CFDictionaryCreate(
            alloc: Ref,
            keys: *const Ref,
            values: *const Ref,
            n: isize,
            kcb: *const u8,
            vcb: *const u8,
        ) -> Ref;
        fn CFRelease(r: Ref);
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecGuestAttributeAudit: Ref;
        fn SecCodeCopyGuestWithAttributes(host: Ref, attrs: Ref, flags: u32, out: *mut Ref) -> i32;
        fn SecRequirementCreateWithString(text: Ref, flags: u32, out: *mut Ref) -> i32;
        fn SecCodeCheckValidity(code: Ref, flags: u32, req: Ref) -> i32;
    }

    const UTF8: u32 = 0x0800_0100;

    /// The peer's audit token (LOCAL_PEERTOKEN), 32 bytes.
    pub fn peer_token(s: &UnixStream) -> io::Result<[u8; 32]> {
        let mut tok = [0u8; 32];
        let mut len = 32 as libc::socklen_t;
        // SAFETY: `tok` and `len` are valid for the call; the fd is a live socket.
        let rc = unsafe {
            libc::getsockopt(
                s.as_raw_fd(),
                0,     // SOL_LOCAL
                0x006, // LOCAL_PEERTOKEN
                tok.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if rc != 0 || len != 32 {
            return Err(io::Error::last_os_error());
        }
        Ok(tok)
    }

    pub fn peer_uid(s: &UnixStream) -> io::Result<u32> {
        let (mut uid, mut gid) = (0 as libc::uid_t, 0 as libc::gid_t);
        // SAFETY: out pointers are valid; the fd is a live socket.
        if unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(uid)
    }

    /// Err unless the process behind `token` has a valid signature that satisfies `team_requirement(team)`.
    pub fn verify_team(token: &[u8; 32], team: &str) -> io::Result<()> {
        let denied = |why: &str| io::Error::new(io::ErrorKind::PermissionDenied, why.to_string());
        let req_text = CString::new(team_requirement(team)).map_err(|_| denied("bad team"))?;
        // SAFETY: every CF object created here is released on every path; pointers are valid for the calls.
        unsafe {
            let data = CFDataCreate(std::ptr::null(), token.as_ptr(), 32);
            let (keys, vals) = ([kSecGuestAttributeAudit], [data]);
            let attrs = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                1,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            let text = CFStringCreateWithCString(std::ptr::null(), req_text.as_ptr(), UTF8);
            let (mut code, mut req): (Ref, Ref) = (std::ptr::null(), std::ptr::null());
            let mut res = Err(denied("peer is not signed by our team"));
            if SecCodeCopyGuestWithAttributes(std::ptr::null(), attrs, 0, &mut code) == 0
                && SecRequirementCreateWithString(text, 0, &mut req) == 0
                && SecCodeCheckValidity(code, 0, req) == 0
            {
                res = Ok(());
            }
            for r in [code, req, text, attrs, data] {
                if !r.is_null() {
                    CFRelease(r);
                }
            }
            res
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_uid_is_refused() {
        assert!(check_uid(501, 501).is_ok());
        assert_eq!(
            check_uid(502, 501).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(check_uid(0, 501).is_err());
    }

    #[test]
    fn dir_rules() {
        assert!(check_dir_meta(true, 7, 0o700, 7).is_ok());
        assert!(check_dir_meta(true, 7, 0o755, 7).is_err());
        assert!(check_dir_meta(true, 7, 0o770, 7).is_err());
        assert!(check_dir_meta(true, 8, 0o700, 7).is_err());
        assert!(check_dir_meta(false, 7, 0o700, 7).is_err());
    }

    #[test]
    fn secure_dir_creates_0700_and_refuses_open_or_symlinked() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let t = tempfile::tempdir().unwrap();
        let own = own_uid();
        let d = t.path().join("a/b");
        secure_dir(&d, own).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().mode() & 0o777, 0o700);
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(secure_dir(&d, own).is_err());
        let link = t.path().join("l");
        symlink(t.path(), &link).unwrap();
        assert!(secure_dir(&link, own).is_err());
        assert!(secure_dir(&d, own.wrapping_add(1)).is_err());
    }

    #[test]
    fn requirement_names_team() {
        let r = team_requirement("ABCDE12345");
        assert!(r.contains("anchor apple generic"));
        assert!(r.contains("subject.OU] = \"ABCDE12345\""));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unsigned_peer_is_refused_on_macos() {
        // The test binary is unsigned or ad-hoc signed (no Apple chain, no team): it must not pass.
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        let tok = mac::peer_token(&a).unwrap();
        let e = mac::verify_team(&tok, TEAM_ID).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(mac::peer_uid(&a).unwrap(), own_uid());
    }
}
