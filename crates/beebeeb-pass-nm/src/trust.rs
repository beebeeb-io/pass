//! Who may be on the other end of the pipe: the right executable at the right path and, in release
//! builds on Windows, an Authenticode signature from our publisher.

use std::path::{Path, PathBuf};

use crate::Peer;

/// Authenticode signer subject every release binary carries (CI signs with Azure Artifact Signing).
pub const PUBLISHER: &str = "CN=Initlabs B.V., O=Initlabs B.V., L=Wijchen, C=NL";

/// File name of the desktop app next to the host.
pub const APP_EXE: &str = if cfg!(windows) {
    "beebeeb-pass.exe"
} else {
    "beebeeb-pass"
};
/// File name of the host next to the app.
pub const HOST_EXE: &str = if cfg!(windows) {
    "beebeeb-pass-nm.exe"
} else {
    "beebeeb-pass-nm"
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    Trusted,
    /// Not the expected executable path (the reason is for logs, never frame contents).
    WrongPath(String),
    /// Unsigned, signed by someone else, or the chain is not trusted.
    BadSignature(String),
}

impl Trust {
    pub fn is_trusted(&self) -> bool {
        matches!(self, Trust::Trusted)
    }
}

/// Firefox passes the extension id (not a `chrome-extension://` origin) as argv[2]; only ours is served.
pub const FIREFOX_EXTENSION_ID: &str = "pass@beebeeb.io";

/// True when `id` is exactly our Firefox extension id.
pub fn firefox_id_allowed(id: &str) -> bool {
    id == FIREFOX_EXTENSION_ID
}

/// Whether releases must carry the publisher's Authenticode signature.
pub fn signature_required() -> bool {
    cfg!(all(
        windows,
        not(debug_assertions),
        not(feature = "dev-unsigned")
    ))
}

/// App side: the pipe client must be `<app dir>/beebeeb-pass-nm(.exe)`.
pub fn check_host(peer: &Peer, app_dir: &Path) -> Trust {
    check(peer, &app_dir.join(HOST_EXE))
}

/// Host side: the pipe server must be `<host dir>/beebeeb-pass(.exe)`.
pub fn check_app(peer: &Peer, host_dir: &Path) -> Trust {
    check(peer, &host_dir.join(APP_EXE))
}

fn check(peer: &Peer, expected: &Path) -> Trust {
    // Debug-only: tests whose other end is a cargo test binary name the path it must have.
    let expected = crate::debug_env("BB_PASS_EXPECT_PEER")
        .map_or_else(|| expected.to_path_buf(), PathBuf::from);
    if !same_path(&peer.exe, &expected) {
        return Trust::WrongPath(format!("pid {} runs another image than expected", peer.pid));
    }
    if signature_required() {
        return verify(&peer.exe, PUBLISHER);
    }
    Trust::Trusted
}

fn norm(p: &Path) -> PathBuf {
    let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let s = p.to_string_lossy();
    // Windows: strip the \\?\ prefix canonicalize adds and compare case-insensitively.
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    if cfg!(windows) {
        PathBuf::from(s.to_lowercase())
    } else {
        PathBuf::from(s.to_string())
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    norm(a) == norm(b)
}

/// Does the signer's subject contain every RDN of `publisher` (`CN=..., O=..., L=..., C=...`)?
/// Extra RDNs in the subject (state, serial) are tolerated; a missing or different one is not.
pub fn subject_matches(subject: &str, publisher: &str) -> bool {
    fn rdns(s: &str) -> Vec<(String, String)> {
        s.split(", ")
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| {
                (
                    k.trim().to_ascii_uppercase(),
                    v.trim().trim_matches('"').to_string(),
                )
            })
            .collect()
    }
    let have = rdns(subject);
    let want = rdns(publisher);
    !want.is_empty() && want.iter().all(|w| have.contains(w))
}

/// Authenticode: `path` verifies with WinVerifyTrust to a trusted root and its signer subject matches
/// `publisher`. Only Windows can say yes.
pub fn verify(path: &Path, publisher: &str) -> Trust {
    #[cfg(windows)]
    {
        crate::ipc::windows::verify_authenticode(path, publisher)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, publisher);
        Trust::BadSignature("Authenticode verification needs Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(exe: &Path) -> Peer {
        Peer {
            pid: 1,
            exe: exe.to_path_buf(),
        }
    }

    #[test]
    fn signature_not_required_in_debug() {
        if cfg!(debug_assertions) {
            assert!(!signature_required());
        }
    }

    #[test]
    fn host_and_app_must_sit_at_the_expected_path() {
        if std::env::var_os("BB_PASS_EXPECT_PEER").is_some() {
            return; // the override replaces the path rule
        }
        if signature_required() {
            return; // release builds also demand a signature; this test uses unsigned files
        }
        let d = tempfile::tempdir().unwrap();
        let (host, app) = (d.path().join(HOST_EXE), d.path().join(APP_EXE));
        std::fs::write(&host, b"").unwrap();
        std::fs::write(&app, b"").unwrap();
        let other = tempfile::tempdir().unwrap();
        let elsewhere = other.path().join(HOST_EXE);
        std::fs::write(&elsewhere, b"").unwrap();
        assert!(check_host(&peer(&host), d.path()).is_trusted());
        assert!(check_app(&peer(&app), d.path()).is_trusted());
        assert!(matches!(
            check_host(&peer(&elsewhere), d.path()),
            Trust::WrongPath(_)
        ));
        assert!(matches!(
            check_host(&peer(&app), d.path()),
            Trust::WrongPath(_)
        ));
        assert!(matches!(
            check_app(&peer(&host), d.path()),
            Trust::WrongPath(_)
        ));
    }

    #[test]
    fn firefox_id_rules() {
        assert!(firefox_id_allowed("pass@beebeeb.io"));
        for bad in [
            "",
            "other@beebeeb.io",
            "PASS@beebeeb.io",
            "pass@beebeeb.io ",
            "pass@beebeeb.io/",
        ] {
            assert!(!firefox_id_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn subject_match() {
        assert!(subject_matches(PUBLISHER, PUBLISHER));
        assert!(subject_matches(
            "C=NL, S=Gelderland, L=Wijchen, O=Initlabs B.V., CN=Initlabs B.V.",
            PUBLISHER
        ));
        assert!(subject_matches(
            "CN=\"Initlabs B.V.\", O=Initlabs B.V., L=Wijchen, C=NL",
            PUBLISHER
        ));
        assert!(!subject_matches(
            "CN=Mallory, O=Initlabs B.V., L=Wijchen, C=NL",
            PUBLISHER
        ));
        assert!(!subject_matches(
            "CN=Initlabs B.V., O=Initlabs B.V., C=NL",
            PUBLISHER
        ));
        assert!(!subject_matches("", PUBLISHER));
        assert!(!subject_matches(PUBLISHER, ""));
    }

    #[cfg(not(windows))]
    #[test]
    fn verify_cannot_pass_off_windows() {
        assert!(!verify(Path::new("/bin/sh"), PUBLISHER).is_trusted());
    }

    /// Fixtures from task 11: a dir with unsigned.exe, wrong.exe, signed.exe and publisher.txt.
    #[cfg(windows)]
    #[test]
    fn authenticode_fixtures() {
        let Some(dir) = std::env::var_os("BB_PASS_SIGN_FIXTURES") else {
            eprintln!("BB_PASS_SIGN_FIXTURES unset: skipped");
            return;
        };
        let dir = PathBuf::from(dir);
        let publisher = std::fs::read_to_string(dir.join("publisher.txt")).unwrap();
        let publisher = publisher.trim();
        assert!(!verify(&dir.join("unsigned.exe"), publisher).is_trusted());
        assert!(!verify(&dir.join("wrong.exe"), publisher).is_trusted());
        assert!(verify(&dir.join("signed.exe"), publisher).is_trusted());
    }
}
