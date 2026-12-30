//! The default browser and the Beebeeb Pass browser extension: which browser the person uses, whether the
//! extension is already in it, and where its store page is. Nothing here reads a page, a profile's data or a secret;
//! it looks at one registry value and at folder names.
//!
//! Do not call this module `browsers`: XProtect on the Mac looks for words in a program, and its older rules (seen in
//! 5287, gone in 5380) took that name, together with a module of the file dialog library and a word of the word list,
//! for known malware and moved the app to the trash.

use std::path::{Path, PathBuf};

/// The dev/unpacked extension ID pinned by the manifest `key`; the default in debug builds.
const DEV_ID: &str = "jakpgmdokgefemkokciimljinncamiej";
/// The Chrome Web Store ID; the default Chrome ID in release builds.
const CHROME_STORE_ID: &str = "bgeoohifkjnkofoldimneekfmdffebib";
/// The Edge Add-ons ID; the default Edge ID in release builds.
const EDGE_STORE_ID: &str = "hkcbdgjbhpicekpkhdagjpbjbjmneobo";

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
pub const EDGE_ID: &str = or(
    option_env!("PASS_EXT_EDGE_ID"),
    if cfg!(debug_assertions) {
        DEV_ID
    } else {
        EDGE_STORE_ID
    },
);
pub const EDGE_URL: &str = or(
    option_env!("PASS_EXT_EDGE_URL"),
    "https://microsoftedge.microsoft.com/addons/detail/hkcbdgjbhpicekpkhdagjpbjbjmneobo",
);
/// Firefox has no store ID the app checks; the add-on id is fixed by the extension's manifest.
pub const FIREFOX_ID: &str = beebeeb_pass_nm::trust::FIREFOX_EXTENSION_ID;
/// The Firefox add-on page (placeholder until the listing exists; set `PASS_EXT_FIREFOX_URL` at build time).
pub const FIREFOX_URL: &str = or(
    option_env!("PASS_EXT_FIREFOX_URL"),
    "https://addons.mozilla.org/firefox/addon/beebeeb-pass/",
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Edge,
    Firefox,
    Other,
}

impl Browser {
    pub fn name(self) -> &'static str {
        match self {
            Browser::Chrome => "Chrome",
            Browser::Edge => "Edge",
            Browser::Firefox => "Firefox",
            Browser::Other => "your browser",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Browser::Chrome => CHROME_ID,
            Browser::Edge => EDGE_ID,
            Browser::Firefox => FIREFOX_ID,
            Browser::Other => "",
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            Browser::Chrome => CHROME_URL,
            Browser::Edge => EDGE_URL,
            Browser::Firefox => FIREFOX_URL,
            Browser::Other => "",
        }
    }
}

/// The ProgId of the https URL association to a browser (read on Windows only).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn from_prog_id(prog_id: &str) -> Browser {
    let id = prog_id.trim();
    match id {
        "ChromeHTML" => Browser::Chrome,
        "MSEdgeHTM" => Browser::Edge,
        _ if id.starts_with("FirefoxURL-") => Browser::Firefox,
        _ => Browser::Other,
    }
}

/// The macOS bundle id of the https handler to a browser.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn from_bundle_id(bundle: &str) -> Browser {
    match bundle.trim().to_ascii_lowercase().as_str() {
        "com.google.chrome" => Browser::Chrome,
        "com.microsoft.edgemac" => Browser::Edge,
        "org.mozilla.firefox" => Browser::Firefox,
        _ => Browser::Other,
    }
}

/// The Linux desktop file of the default web browser to a browser.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn from_desktop_file(name: &str) -> Browser {
    match name.trim() {
        "firefox.desktop" => Browser::Firefox,
        "google-chrome.desktop" => Browser::Chrome,
        "microsoft-edge.desktop" => Browser::Edge,
        _ => Browser::Other,
    }
}

/// The bundle id of the https handler in the text of `defaults read com.apple.LaunchServices/com.apple.launchservices.secure LSHandlers`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn https_bundle_in(text: &str) -> Option<String> {
    // Entries are `{ ... }` blocks; the one with LSHandlerURLScheme = https names the handler.
    text.split('{').find_map(|block| {
        let block = block.split('}').next()?;
        let get = |key: &str| {
            block.lines().find_map(|l| {
                let l = l.trim();
                let rest = l.strip_prefix(key)?.trim_start().strip_prefix('=')?;
                Some(
                    rest.trim()
                        .trim_end_matches(';')
                        .trim_matches('"')
                        .to_string(),
                )
            })
        };
        (get("LSHandlerURLScheme")? == "https")
            .then(|| get("LSHandlerRoleAll"))
            .flatten()
    })
}

/// Where Firefox looks for our native-messaging host manifest (macOS, Linux). None on Windows (registry).
#[cfg(any(not(windows), test))]
pub fn firefox_manifest_path(home: &Path, macos: bool) -> PathBuf {
    if macos {
        home.join("Library/Application Support/Mozilla/NativeMessagingHosts/io.beebeeb.pass.json")
    } else {
        home.join(".mozilla/native-messaging-hosts/io.beebeeb.pass.json")
    }
}

/// Where Chrome looks for our native-messaging host manifest (macOS, Linux).
#[cfg(any(not(windows), test))]
pub fn chrome_manifest_path(home: &Path, macos: bool) -> PathBuf {
    if macos {
        home.join(
            "Library/Application Support/Google/Chrome/NativeMessagingHosts/io.beebeeb.pass.json",
        )
    } else {
        home.join(".config/google-chrome/NativeMessagingHosts/io.beebeeb.pass.json")
    }
}

/// The person's real home. In the macOS sandbox HOME is `<home>/Library/Containers/<id>/Data`, but the
/// home-relative-path entitlements and both browsers use `<home>`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn real_home(home: &Path) -> PathBuf {
    let s = home.to_string_lossy();
    match s.find("/Library/Containers/") {
        Some(i) if i > 0 => PathBuf::from(&s[..i]),
        _ => home.to_path_buf(),
    }
}

/// The host manifests (Chrome-style with `allowed_origins`, Firefox-style with `allowed_extensions`) for a host at `host`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn host_manifests(host: &Path) -> Option<(String, String)> {
    let host = host.to_str()?;
    let base = |k: &str, v: serde_json::Value| {
        let mut m = serde_json::json!({
            "name": beebeeb_pass_nm::HOST_NAME,
            "description": "Beebeeb Pass desktop link",
            "path": host,
            "type": "stdio",
        });
        m[k] = v;
        serde_json::to_string_pretty(&m).ok()
    };
    let origins: Vec<String> = beebeeb_pass_nm::EXTENSION_IDS
        .iter()
        .map(|id| format!("chrome-extension://{id}/"))
        .collect();
    Some((
        base("allowed_origins", origins.into())?,
        base("allowed_extensions", vec![FIREFOX_ID].into())?,
    ))
}

/// Write `text` to `path` unless it is already there. Errors are ignored by the caller: no browser, no manifest.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

/// Point both browsers' manifests at `host` (rewrites a stale path after the app moved or updated).
#[cfg(any(not(windows), test))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn register_host(home: &Path, host: &Path) -> std::io::Result<()> {
    let (chrome, firefox) = host_manifests(host)
        .ok_or_else(|| std::io::Error::other("host path is not valid UTF-8"))?;
    let c = write_if_changed(&chrome_manifest_path(home, true), &chrome);
    let f = write_if_changed(&firefox_manifest_path(home, true), &firefox);
    c.and(f)
}

/// macOS: on start, write the Chrome and Firefox manifests for the host bundled next to this executable.
#[cfg(target_os = "macos")]
fn register_bundled_host() {
    let (Some(home), Ok(exe)) = (std::env::var_os("HOME"), std::env::current_exe()) else {
        return;
    };
    let Some(host) = exe
        .parent()
        .map(|d| d.join(beebeeb_pass_nm::trust::HOST_EXE))
    else {
        return;
    };
    if host.is_file() {
        let _ = register_host(&real_home(Path::new(&home)), &host);
    }
}

/// The Firefox host sends the bare id as `origin`. Accept it only when the Firefox host manifest (text) names
/// `host` as its host executable, lists our id, and carries no `allowed_origins`.
pub fn firefox_origin_ok(origin: &str, manifest: &str, host: &Path) -> bool {
    if origin != FIREFOX_ID {
        return false;
    }
    let Ok(m) = serde_json::from_str::<serde_json::Value>(manifest) else {
        return false;
    };
    let path_ok = m["path"].as_str().is_some_and(|p| {
        let (a, b) = (Path::new(p), host);
        a == b
            || a.canonicalize()
                .ok()
                .zip(b.canonicalize().ok())
                .is_some_and(|(x, y)| x == y)
    });
    let ids_ok = m["allowed_extensions"]
        .as_array()
        .is_some_and(|a| a.len() == 1 && a[0].as_str() == Some(FIREFOX_ID));
    path_ok && ids_ok && m.get("allowed_origins").is_none()
}

/// Where the Windows installer registers the Firefox host: the key's default value is the manifest path.
#[cfg_attr(not(windows), allow(dead_code))]
pub const FIREFOX_REG_KEY: &str = r"HKCU\Software\Mozilla\NativeMessagingHosts\io.beebeeb.pass";

/// Lookup of the Firefox manifest path in the registry (a trait so tests need no Windows).
#[cfg_attr(not(windows), allow(dead_code))]
pub trait ManifestRegistry {
    fn manifest_path(&self) -> Option<PathBuf>;
}

/// Turns the UTF-16 data of a REG_SZ value (as RegGetValueW returns it, with or without the trailing NUL)
/// into a path. Empty or invalid UTF-16 gives None.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn reg_sz_to_path(data: &[u16]) -> Option<PathBuf> {
    let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
    let s = String::from_utf16(&data[..end]).ok()?;
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// Windows decision. With a manifest in the registry it must pass [`firefox_origin_ok`]; read errors fail.
/// Without a registry entry the bare id is accepted, because the Authenticode `check_host` that follows
/// still has to pass.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn firefox_hello_allowed_win(
    origin: &str,
    host: &Path,
    reg: &dyn ManifestRegistry,
    read: &dyn Fn(&Path) -> Option<String>,
) -> bool {
    if origin != FIREFOX_ID {
        return false;
    }
    match reg.manifest_path() {
        Some(p) => read(&p).is_some_and(|t| firefox_origin_ok(origin, &t, host)),
        None => true,
    }
}

#[cfg(windows)]
struct WinRegistry;

#[cfg(windows)]
impl ManifestRegistry for WinRegistry {
    fn manifest_path(&self) -> Option<PathBuf> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
        use windows::core::HSTRING;
        let sub = HSTRING::from(FIREFOX_REG_KEY.strip_prefix(r"HKCU\")?);
        let mut bytes = 0u32;
        // SAFETY: plain size query, then a read into a buffer of exactly that size.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &sub,
                None,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut bytes),
            )
            .ok()
            .ok()?;
            let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
            RegGetValueW(
                HKEY_CURRENT_USER,
                &sub,
                None,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
            .ok()
            .ok()?;
            buf.truncate((bytes as usize / 2).min(buf.len()));
            reg_sz_to_path(&buf)
        }
    }
}

/// Reads the Firefox manifest of this user and applies [`firefox_origin_ok`] (Windows: via the registry path).
pub fn firefox_hello_allowed(origin: &str, host: &Path) -> bool {
    if origin != FIREFOX_ID {
        return false;
    }
    #[cfg(windows)]
    let ok = firefox_hello_allowed_win(origin, host, &WinRegistry, &|p| {
        std::fs::read_to_string(p).ok()
    });
    #[cfg(not(windows))]
    let ok = firefox_hello_allowed_unix(origin, host);
    ok
}

/// Call once the Firefox host also passed `check_host`: the extension is installed and paired.
pub fn mark_firefox_paired() {
    FIREFOX_PAIRED.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(not(windows))]
fn firefox_hello_allowed_unix(origin: &str, host: &Path) -> bool {
    let Some(home) = std::env::var_os("HOME") else {
        return false;
    };
    // A sandboxed macOS app's $HOME is its container; the manifest is in the real home (as register_host writes it).
    let path = firefox_manifest_path(&real_home(Path::new(&home)), cfg!(target_os = "macos"));
    std::fs::read_to_string(path).is_ok_and(|t| firefox_origin_ok(origin, &t, host))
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
        // Firefox keeps profiles elsewhere and the add-on page is the only step; no folder scan.
        Browser::Firefox | Browser::Other => None,
    }
}

/// Is the extension in this browser on this device.
pub fn installed(b: Browser) -> bool {
    user_data(b).is_some_and(|root| installed_in(&root, b.id()))
}

/// The default browser for https links (asked once per run): registry on Windows, LaunchServices on macOS,
/// xdg-settings on Linux.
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
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("defaults")
            .args([
                "read",
                "com.apple.LaunchServices/com.apple.launchservices.secure",
                "LSHandlers",
            ])
            .output();
        if let Ok(out) = out
            && let Some(b) = https_bundle_in(&String::from_utf8_lossy(&out.stdout))
        {
            return from_bundle_id(&b);
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("xdg-settings")
            .args(["get", "default-web-browser"])
            .output()
        {
            return from_desktop_file(&String::from_utf8_lossy(&out.stdout));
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

/// Set once a Firefox hello passed [`firefox_hello_allowed`]: the extension is installed and paired.
static FIREFOX_PAIRED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn firefox_paired() -> bool {
    FIREFOX_PAIRED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Start the probe if it has not started; never blocks. Called at startup so the answer is ready by the first
/// vault open and by every Settings render.
pub fn warm() {
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            #[cfg(target_os = "macos")]
            register_bundled_host();
            let default = default_browser();
            let all = if default == Browser::Other {
                vec![Browser::Chrome, Browser::Edge, Browser::Firefox]
            } else {
                vec![default]
            };
            let links = all
                .into_iter()
                .filter(|b| !b.url().is_empty() && (*b == Browser::Firefox || !installed(*b)))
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
    p.links
        .iter()
        .copied()
        .find(|b| *b == p.default && !(*b == Browser::Firefox && firefox_paired()))
}

/// The browsers the Settings row offers: the default one when it is Chrome or Edge, both when it is something
/// else; only those with a store URL and without the extension. Called on every frame, so it only reads the
/// cache; empty until the probe has finished.
pub fn settings_links() -> Vec<Browser> {
    warm();
    let paired = firefox_paired();
    PROBE
        .get()
        .map(|p| {
            p.links
                .iter()
                .copied()
                .filter(|b| !(paired && *b == Browser::Firefox))
                .collect()
        })
        .unwrap_or_default()
}

/// A store URL safe to put on a command line.
fn safe_url(url: &str) -> bool {
    url.starts_with("https://")
        && !url
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '^' | '%' | '<' | '>' | '|'))
}

/// Open the store page in `b`; on a Mac without that browser, in the one it has. Linux: Firefox only.
pub fn open_store(b: Browser) {
    #[cfg(target_os = "macos")]
    {
        let bundle = match b {
            Browser::Chrome => "com.google.chrome",
            Browser::Edge => "com.microsoft.edgemac",
            Browser::Firefox => "org.mozilla.firefox",
            Browser::Other => return,
        };
        let url = b.url();
        if !safe_url(url) {
            return;
        }
        std::thread::spawn(move || {
            let open = |args: &[&str]| {
                std::process::Command::new("open")
                    .args(args)
                    .status()
                    .is_ok_and(|s| s.success())
            };
            if !open(&["-b", bundle, url]) {
                open(&[url]);
            }
        });
    }
    #[cfg(target_os = "linux")]
    if b == Browser::Firefox && safe_url(b.url()) {
        let _ = std::process::Command::new("firefox").arg(b.url()).spawn();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let url = b.url();
        if !safe_url(url) {
            return;
        }
        let exe = match b {
            Browser::Edge => "msedge",
            Browser::Firefox => "firefox",
            _ => "chrome",
        };
        let _ = std::process::Command::new("cmd")
            .raw_arg(format!("/c start \"\" {exe} \"{url}\""))
            .creation_flags(NO_WINDOW)
            .spawn();
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    let _ = (b, safe_url(""));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prog_ids_map_to_browsers() {
        assert_eq!(from_prog_id("ChromeHTML"), Browser::Chrome);
        assert_eq!(from_prog_id(" MSEdgeHTM "), Browser::Edge);
        assert_eq!(
            from_prog_id("FirefoxURL-308046B0AF4A39CB"),
            Browser::Firefox
        );
        assert_eq!(from_prog_id("BraveHTML"), Browser::Other);
        assert_eq!(from_prog_id(""), Browser::Other);
    }

    #[test]
    fn macos_and_linux_ids_map_to_browsers() {
        assert_eq!(from_bundle_id("org.mozilla.firefox"), Browser::Firefox);
        assert_eq!(from_bundle_id("com.google.Chrome"), Browser::Chrome);
        assert_eq!(from_bundle_id("com.apple.Safari"), Browser::Other);
        assert_eq!(from_desktop_file("firefox.desktop\n"), Browser::Firefox);
        assert_eq!(from_desktop_file("brave-browser.desktop"), Browser::Other);
        let t = "(\n {\n LSHandlerContentType = \"public.html\";\n LSHandlerRoleAll = \"com.apple.safari\";\n },\n {\n LSHandlerRoleAll = \"org.mozilla.firefox\";\n LSHandlerURLScheme = https;\n }\n)";
        assert_eq!(https_bundle_in(t).as_deref(), Some("org.mozilla.firefox"));
        assert_eq!(https_bundle_in("()"), None);
        assert_eq!(Browser::Firefox.name(), "Firefox");
        assert!(Browser::Firefox.url().starts_with("https://"));
    }

    #[test]
    fn firefox_origin_needs_its_manifest() {
        let host = Path::new("/Apps/Pass/beebeeb-pass-nm");
        let good = r#"{"name":"io.beebeeb.pass","path":"/Apps/Pass/beebeeb-pass-nm","type":"stdio","allowed_extensions":["pass@beebeeb.io"]}"#;
        assert!(firefox_origin_ok("pass@beebeeb.io", good, host));
        assert!(!firefox_origin_ok("other@x.io", good, host));
        assert!(!firefox_origin_ok(
            "pass@beebeeb.io",
            good,
            Path::new("/Evil/beebeeb-pass-nm")
        ));
        assert!(!firefox_origin_ok("pass@beebeeb.io", "{}", host));
        assert!(!firefox_origin_ok("pass@beebeeb.io", "nope", host));
        let two = good.replace("[\"pass@beebeeb.io\"]", "[\"pass@beebeeb.io\",\"x@y\"]");
        assert!(!firefox_origin_ok("pass@beebeeb.io", &two, host));
    }

    struct Reg(Option<PathBuf>);
    impl ManifestRegistry for Reg {
        fn manifest_path(&self) -> Option<PathBuf> {
            self.0.clone()
        }
    }

    #[test]
    fn windows_firefox_hello_registry() {
        let host = Path::new(r"C:\App\beebeeb-pass-nm.exe");
        let good = format!(
            r#"{{"path":{:?},"allowed_extensions":["{}"]}}"#,
            host.to_str().unwrap(),
            FIREFOX_ID
        );
        let read_good = |_: &Path| Some(good.clone());
        let read_none = |_: &Path| None;
        let reg = Reg(Some(PathBuf::from("m.json")));
        assert!(firefox_hello_allowed_win(
            FIREFOX_ID, host, &reg, &read_good
        ));
        assert!(!firefox_hello_allowed_win("x@y.io", host, &reg, &read_good));
        // registered but unreadable or pointing at another host: refuse
        assert!(!firefox_hello_allowed_win(
            FIREFOX_ID, host, &reg, &read_none
        ));
        let other = Path::new(r"C:\Evil\h.exe");
        assert!(!firefox_hello_allowed_win(
            FIREFOX_ID, other, &reg, &read_good
        ));
        // no registry entry: bare id accepted (check_host follows)
        let none = Reg(None);
        assert!(firefox_hello_allowed_win(
            FIREFOX_ID, host, &none, &read_none
        ));
        assert!(!firefox_hello_allowed_win(
            "x@y.io", host, &none, &read_none
        ));
    }

    #[test]
    fn non_ascii_manifest_path_through_registry() {
        let p = r"C:\Users\Zoë Ünal\AppData\m.json";
        let mut wide: Vec<u16> = p.encode_utf16().collect();
        wide.push(0);
        assert_eq!(reg_sz_to_path(&wide), Some(PathBuf::from(p)));
        assert_eq!(reg_sz_to_path(&[0]), None);
        assert_eq!(reg_sz_to_path(&[0xD800]), None);
        let host = Path::new(r"C:\App\beebeeb-pass-nm.exe");
        let good = format!(
            r#"{{"path":{:?},"allowed_extensions":["{}"]}}"#,
            host.to_str().unwrap(),
            FIREFOX_ID
        );
        let reg = Reg(reg_sz_to_path(&wide));
        let seen = std::cell::RefCell::new(None);
        let read = |q: &Path| {
            *seen.borrow_mut() = Some(q.to_path_buf());
            Some(good.clone())
        };
        assert!(firefox_hello_allowed_win(FIREFOX_ID, host, &reg, &read));
        assert_eq!(seen.into_inner(), Some(PathBuf::from(p)));
    }

    #[test]
    fn host_manifests_are_registered_and_rewritten_on_a_move() {
        let home = std::env::temp_dir().join(format!("bbpass-home-{}", uuid::Uuid::new_v4()));
        let a = Path::new("/Apps/A.app/Contents/MacOS/beebeeb-pass-nm");
        register_host(&home, a).unwrap();
        let ff = std::fs::read_to_string(firefox_manifest_path(&home, true)).unwrap();
        assert!(firefox_origin_ok(FIREFOX_ID, &ff, a));
        let ch = std::fs::read_to_string(chrome_manifest_path(&home, true)).unwrap();
        assert!(
            ch.contains("chrome-extension://")
                && ch.contains("A.app")
                && !ch.contains("allowed_extensions")
        );
        let b = Path::new("/Apps/B.app/Contents/MacOS/beebeeb-pass-nm");
        register_host(&home, b).unwrap();
        let ch = std::fs::read_to_string(chrome_manifest_path(&home, true)).unwrap();
        assert!(ch.contains("B.app") && !ch.contains("A.app"));
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn sandbox_home_maps_to_the_real_home() {
        assert_eq!(
            real_home(Path::new(
                "/Users/x/Library/Containers/io.beebeeb.pass/Data"
            )),
            PathBuf::from("/Users/x")
        );
        assert_eq!(real_home(Path::new("/Users/x")), PathBuf::from("/Users/x"));
    }

    #[test]
    fn firefox_manifest_paths() {
        assert!(
            firefox_manifest_path(Path::new("/h"), true)
                .ends_with("Mozilla/NativeMessagingHosts/io.beebeeb.pass.json")
        );
        assert!(firefox_manifest_path(Path::new("/h"), false).starts_with("/h/.mozilla"));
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
