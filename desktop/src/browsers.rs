//! The default browser and the Beebeeb Pass browser extension: which browser the person uses, whether the
//! extension is already in it, and where its store page is. Nothing here reads a page, a profile's data or a secret;
//! it looks at one registry value and at folder names.

use std::path::{Path, PathBuf};

/// The dev/unpacked extension ID pinned by the manifest `key`; the default in debug builds.
const DEV_ID: &str = "jakpgmdokgefemkokciimljinncamiej";
/// The Chrome Web Store ID; the default Chrome ID in release builds.
const CHROME_STORE_ID: &str = "bgeoohifkjnkofoldimneekfmdffebib";

const fn or(v: Option<&'static str>, d: &'static str) -> &'static str {
    match v {
        Some(s) => s,
        None => d,
    }
}

/// The four store values, set at build time (the same names the web build reads). An empty URL means the browser
/// gets no step and no Settings link.
pub const CHROME_ID: &str = or(
    option_env!("PASS_EXT_CHROME_ID"),
    if cfg!(debug_assertions) {
        DEV_ID
    } else {
        CHROME_STORE_ID
    },
);
pub const CHROME_URL: &str = or(
    option_env!("PASS_EXT_CHROME_URL"),
    "https://chromewebstore.google.com/detail/bgeoohifkjnkofoldimneekfmdffebib",
);
pub const EDGE_ID: &str = or(option_env!("PASS_EXT_EDGE_ID"), DEV_ID);
pub const EDGE_URL: &str = or(option_env!("PASS_EXT_EDGE_URL"), "");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Edge,
    Other,
}

impl Browser {
    pub fn name(self) -> &'static str {
        match self {
            Browser::Chrome => "Chrome",
            Browser::Edge => "Edge",
            Browser::Other => "your browser",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Browser::Chrome => CHROME_ID,
            Browser::Edge => EDGE_ID,
            Browser::Other => "",
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            Browser::Chrome => CHROME_URL,
            Browser::Edge => EDGE_URL,
            Browser::Other => "",
        }
    }
}

/// The ProgId of the https URL association to a browser (read on Windows only).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn from_prog_id(prog_id: &str) -> Browser {
    match prog_id.trim() {
        "ChromeHTML" => Browser::Chrome,
        "MSEdgeHTM" => Browser::Edge,
        _ => Browser::Other,
    }
}

/// Whether `root` (a `User Data` folder) has the extension in the Default or a `Profile *` profile.
pub fn installed_in(root: &Path, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    let Ok(dir) = std::fs::read_dir(root) else {
        return false;
    };
    dir.flatten().any(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        (name == "Default" || name.starts_with("Profile "))
            && e.path().join("Extensions").join(id).is_dir()
    })
}

fn user_data(b: Browser) -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    match b {
        Browser::Chrome => Some(local.join("Google").join("Chrome").join("User Data")),
        Browser::Edge => Some(local.join("Microsoft").join("Edge").join("User Data")),
        Browser::Other => None,
    }
}

/// Is the extension in this browser on this PC.
pub fn installed(b: Browser) -> bool {
    user_data(b).is_some_and(|root| installed_in(&root, b.id()))
}

/// The default browser for https links (asked once per run). Other builds than Windows answer Other.
pub fn default_browser() -> Browser {
    static DEFAULT: std::sync::OnceLock<Browser> = std::sync::OnceLock::new();
    *DEFAULT.get_or_init(read_default_browser)
}

fn read_default_browser() -> Browser {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("reg")
            .args(["query", r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice", "/v", "ProgId"])
            .creation_flags(NO_WINDOW)
            .output();
        if let Ok(out) = out {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(v) = text.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("ProgId")
                    .and_then(|r| r.trim().strip_prefix("REG_SZ"))
            }) {
                return from_prog_id(v);
            }
        }
    }
    Browser::Other
}

/// What the registry call and the folder scans found, computed once on a background thread.
struct Probe {
    default: Browser,
    links: Vec<Browser>,
}

static PROBE: std::sync::OnceLock<Probe> = std::sync::OnceLock::new();
static STARTED: std::sync::Once = std::sync::Once::new();

/// Start the probe if it has not started; never blocks. Called at startup so the answer is ready by the first
/// vault open and by every Settings render.
pub fn warm() {
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let default = default_browser();
            let all = if default == Browser::Other {
                vec![Browser::Chrome, Browser::Edge]
            } else {
                vec![default]
            };
            let links = all
                .into_iter()
                .filter(|b| !b.url().is_empty() && !installed(*b))
                .collect();
            let _ = PROBE.set(Probe { default, links });
        });
    });
}

/// The browser the first-open step is for: Chrome or Edge as the default, with a store URL, extension not there.
/// None until the probe has finished.
pub fn offer_target() -> Option<Browser> {
    warm();
    let p = PROBE.get()?;
    p.links.iter().copied().find(|b| *b == p.default)
}

/// The browsers the Settings row offers: the default one when it is Chrome or Edge, both when it is something
/// else; only those with a store URL and without the extension. Called on every frame, so it only reads the
/// cache; empty until the probe has finished.
pub fn settings_links() -> Vec<Browser> {
    warm();
    PROBE.get().map(|p| p.links.clone()).unwrap_or_default()
}

/// A store URL safe to put on a command line.
fn safe_url(url: &str) -> bool {
    url.starts_with("https://")
        && !url
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '^' | '%' | '<' | '>' | '|'))
}

/// Open the store page in `b`. Windows only; elsewhere nothing happens.
pub fn open_store(b: Browser) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let url = b.url();
        if !safe_url(url) {
            return;
        }
        let exe = if b == Browser::Edge {
            "msedge"
        } else {
            "chrome"
        };
        let _ = std::process::Command::new("cmd")
            .raw_arg(format!("/c start \"\" {exe} \"{url}\""))
            .creation_flags(NO_WINDOW)
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = (b, safe_url(""));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prog_ids_map_to_browsers() {
        assert_eq!(from_prog_id("ChromeHTML"), Browser::Chrome);
        assert_eq!(from_prog_id(" MSEdgeHTM "), Browser::Edge);
        assert_eq!(from_prog_id("FirefoxURL-308046B0AF4A39CB"), Browser::Other);
        assert_eq!(from_prog_id("BraveHTML"), Browser::Other);
        assert_eq!(from_prog_id(""), Browser::Other);
    }

    #[test]
    fn the_extension_folder_is_found_in_default_and_profiles_only() {
        let root = std::env::temp_dir().join(format!("bbpass-ud-{}", uuid::Uuid::new_v4()));
        assert!(!installed_in(&root, "abc"));
        std::fs::create_dir_all(root.join("Profile 2").join("Extensions").join("abc")).unwrap();
        std::fs::create_dir_all(root.join("System Profile").join("Extensions").join("zzz"))
            .unwrap();
        assert!(installed_in(&root, "abc"));
        assert!(
            !installed_in(&root, "zzz"),
            "only Default and Profile * count"
        );
        assert!(!installed_in(&root, ""));
        let _ = std::fs::remove_dir_all(root);
    }
}
