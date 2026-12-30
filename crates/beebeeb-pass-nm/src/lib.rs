//! Beebeeb Pass native-messaging host and the per-user IPC layer.
//!
//! The browser starts `beebeeb-pass-nm` (the host) for the extension; the host relays native-messaging
//! frames to the desktop app over a per-user pipe. Nothing here touches keys or frame contents.

pub mod frame;
pub mod ipc;
pub mod trust;

use std::path::PathBuf;

/// Native-messaging host name (the registry key and the manifest `name`).
pub const HOST_NAME: &str = "io.beebeeb.pass";

/// Extension IDs the host serves. `[0]` derives from the pinned `extension/manifest.json` "key"
/// (Chrome and Edge unpacked/dev); a test keeps them in step. The Chrome Web Store ID is `[1]`, the Edge
/// Add-ons ID is `[2]`: `PASS_EXT_EDGE_ID` (32 chars a-p) replaces that one at build time; any other value
/// fails the build.
pub const EXTENSION_IDS: &[&str] = match edge_id(option_env!("PASS_EXT_EDGE_ID")) {
    Some(edge) => &[CHROME_DEV_ID, CHROME_STORE_ID, edge],
    None => &[CHROME_DEV_ID, CHROME_STORE_ID, EDGE_STORE_ID],
};

const CHROME_DEV_ID: &str = "jakpgmdokgefemkokciimljinncamiej";
const CHROME_STORE_ID: &str = "bgeoohifkjnkofoldimneekfmdffebib";
const EDGE_STORE_ID: &str = "hkcbdgjbhpicekpkhdagjpbjbjmneobo";

/// `Some(id)` for a valid Edge ID, `None` for unset or empty; panics (a build error) on anything else.
const fn edge_id(v: Option<&'static str>) -> Option<&'static str> {
    let Some(s) = v else { return None };
    let b = s.as_bytes();
    if b.is_empty() {
        return None;
    }
    if b.len() != 32 {
        panic!("PASS_EXT_EDGE_ID must be 32 characters a-p");
    }
    let mut i = 0;
    while i < b.len() {
        if b[i] < b'a' || b[i] > b'p' {
            panic!("PASS_EXT_EDGE_ID must be 32 characters a-p");
        }
        i += 1;
    }
    Some(s)
}

/// True when `origin` (the host's argv[1]) is exactly `chrome-extension://<allowed id>/`.
pub fn allowed_origin(origin: &str) -> bool {
    origin
        .strip_prefix("chrome-extension://")
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|id| EXTENSION_IDS.contains(&id))
}

/// The host's argv (without argv[0]) -> the caller identity to serve, or None. Chrome/Edge pass
/// `chrome-extension://<id>/` as argv[1]; Firefox passes the manifest path, then the extension id.
pub fn allowed_caller(args: &[String]) -> Option<String> {
    let first = args.first().map(String::as_str).unwrap_or_default();
    if allowed_origin(first) {
        return Some(first.to_string());
    }
    let id = args.get(1).map(String::as_str).unwrap_or_default();
    trust::firefox_id_allowed(id).then(|| id.to_string())
}

/// The other end of a connection: its process id and image path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub pid: u32,
    pub exe: PathBuf,
}

/// Debug/test-only environment override; always `None` in release builds.
pub(crate) fn debug_env(name: &str) -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var(name).ok().filter(|v| !v.is_empty())
    } else {
        None
    }
}

/// Where the app listens and the host connects: `\\.\pipe\io.beebeeb.pass.<user SID>` on Windows, a
/// dev/test socket elsewhere. Debug builds honour `BB_PASS_PIPE`.
pub fn endpoint() -> String {
    debug_env("BB_PASS_PIPE").unwrap_or_else(ipc::default_endpoint)
}

/// First `msedge.exe`/`chrome.exe` in a parent chain (nearest first), else `other`. Display only,
/// never a trust decision.
pub fn browser_from_chain<I, S>(names: I) -> &'static str
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    for n in names {
        let n = n.as_ref().to_ascii_lowercase();
        match n.as_str() {
            "msedge.exe" => return "edge",
            "chrome.exe" => return "chrome",
            "firefox.exe" => return "firefox",
            _ => {}
        }
    }
    "other"
}

/// Names of the processes above this one, nearest first. Empty where the platform has no lookup.
pub fn parent_chain() -> Vec<String> {
    #[cfg(windows)]
    {
        ipc::windows::parent_chain_names()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    /// Chrome's extension ID from the manifest "key": SHA-256 of the DER public key, first 16 bytes,
    /// each hex digit mapped 0-f -> a-p.
    fn id_from_key(b64: &str) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let (mut bits, mut n, mut der) = (0u32, 0, Vec::new());
        for c in b64.bytes().filter(|c| *c != b'=') {
            bits = (bits << 6) | T.iter().position(|t| *t == c).expect("base64") as u32;
            n += 6;
            if n >= 8 {
                n -= 8;
                der.push((bits >> n) as u8);
                bits &= (1 << n) - 1;
            }
        }
        Sha256::digest(&der)[..16]
            .iter()
            .flat_map(|b| [b >> 4, b & 15])
            .map(|d| (b'a' + d) as char)
            .collect()
    }

    #[test]
    fn extension_id_matches_manifest_key() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../extension/manifest.json");
        let text = std::fs::read_to_string(path).expect("extension/manifest.json");
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let key = v["key"].as_str().expect("manifest key");
        assert_eq!(EXTENSION_IDS[0], id_from_key(key));
    }

    #[test]
    fn origin_rules() {
        let ok = format!("chrome-extension://{}/", EXTENSION_IDS[0]);
        assert!(allowed_origin(&ok));
        for bad in [
            "",
            "chrome-extension://",
            "chrome-extension:///",
            &ok[..ok.len() - 1],
            &format!("{ok}x"),
            &format!("{ok}/"),
            &format!("moz-extension://{}/", EXTENSION_IDS[0]),
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/",
            &ok.to_uppercase(),
        ] {
            assert!(!allowed_origin(bad), "{bad}");
        }
    }

    #[test]
    fn caller_rules() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let ok = format!("chrome-extension://{}/", EXTENSION_IDS[0]);
        assert_eq!(allowed_caller(&s(&[&ok])), Some(ok.clone()));
        assert_eq!(
            allowed_caller(&s(&["/p/io.beebeeb.pass.json", "pass@beebeeb.io"])),
            Some("pass@beebeeb.io".into())
        );
        assert_eq!(allowed_caller(&s(&["/p/m.json", "evil@x.io"])), None);
        assert_eq!(allowed_caller(&s(&["/p/m.json"])), None);
        assert_eq!(allowed_caller(&[]), None);
    }

    #[test]
    fn edge_id_is_build_time_input() {
        let edge = option_env!("PASS_EXT_EDGE_ID")
            .filter(|v| !v.is_empty())
            .unwrap_or("hkcbdgjbhpicekpkhdagjpbjbjmneobo");
        assert_eq!(EXTENSION_IDS.len(), 3);
        assert_eq!(EXTENSION_IDS[1], "bgeoohifkjnkofoldimneekfmdffebib");
        assert_eq!(EXTENSION_IDS[2], edge);
        assert!(allowed_origin(&format!("chrome-extension://{edge}/")));
        assert_eq!(edge_id(None), None);
        assert_eq!(edge_id(Some("")), None);
        assert!(edge_id(Some("abcdefghijklmnopabcdefghijklmnop")).is_some());
    }

    #[test]
    fn browser_chain() {
        assert_eq!(
            browser_from_chain(["cmd.exe", "MSEdge.exe", "chrome.exe"]),
            "edge"
        );
        assert_eq!(browser_from_chain(["chrome.exe"]), "chrome");
        assert_eq!(browser_from_chain(["cmd.exe", "Firefox.exe"]), "firefox");
        assert_eq!(browser_from_chain(["cmd.exe", "explorer.exe"]), "other");
        assert_eq!(browser_from_chain(Vec::<String>::new()), "other");
    }
}
