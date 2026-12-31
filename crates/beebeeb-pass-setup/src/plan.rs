//! The installer's registry and file writes as a plain list. Paths are Windows strings (`\` joined) so the
//! plan for a given prefix is the same, and testable, on any OS.

use beebeeb_pass_nm::trust::FIREFOX_EXTENSION_ID;
use beebeeb_pass_nm::{EXTENSION_IDS, HOST_NAME};
use serde::Serialize;

pub const APP_FILE: &str = "beebeeb-pass.exe";
pub const HOST_FILE: &str = "beebeeb-pass-nm.exe";
pub const SETUP_FILE: &str = "beebeeb-pass-setup.exe";
pub const MANIFEST_FILE: &str = "io.beebeeb.pass.json";
pub const PAIRS_FILE: &str = "browser-pairs.json";
pub const APP_NAME: &str = "Beebeeb Pass";
pub const CHROME_KEY: &str = r"Software\Google\Chrome\NativeMessagingHosts\io.beebeeb.pass";
pub const EDGE_KEY: &str = r"Software\Microsoft\Edge\NativeMessagingHosts\io.beebeeb.pass";
pub const FIREFOX_KEY: &str = r"Software\Mozilla\NativeMessagingHosts\io.beebeeb.pass";
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BeebeebPass";

/// Every file an install puts in its folder.
pub const OUR_FILES: &[&str] = &[
    APP_FILE,
    HOST_FILE,
    SETUP_FILE,
    MANIFEST_FILE,
    FIREFOX_MANIFEST_FILE_WIN,
];

/// Where things go; resolved from the OS by the caller (known folders), fixed in tests.
#[derive(Debug, Clone)]
pub struct Paths {
    pub prefix: String,
    /// `%APPDATA%\Microsoft\Windows\Start Menu\Programs`
    pub start_programs: String,
    /// The person's desktop; None when Windows doesn't name one.
    pub desktop: Option<String>,
    /// The app's data folder (`%APPDATA%\Beebeeb Pass`).
    pub data_dir: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// A payload exe embedded in this setup, by file name.
    Payload(&'static str),
    /// This running setup exe.
    SelfExe,
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegData {
    Str(String),
    Dword(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    WriteFile {
        path: String,
        content: Content,
    },
    RegSet {
        key: String,
        name: String,
        data: RegData,
    },
    Shortcut {
        path: String,
        target: String,
        description: String,
    },
    RemoveFile {
        path: String,
    },
    RemoveRegKey {
        key: String,
    },
    /// The `.old` and `.new` files beside ours in this folder. What is still in use stays for the next time;
    /// with `away` it is moved out of the folder.
    RemoveOld {
        path: String,
        away: bool,
    },
    RemoveDirIfEmpty {
        path: String,
    },
}

impl Action {
    /// The file, folder or registry key this step is about.
    pub fn target(&self) -> &str {
        match self {
            Action::WriteFile { path, .. }
            | Action::Shortcut { path, .. }
            | Action::RemoveFile { path }
            | Action::RemoveOld { path, .. }
            | Action::RemoveDirIfEmpty { path } => path,
            Action::RegSet { key, .. } | Action::RemoveRegKey { key } => key,
        }
    }
}

/// The three lines the window ticks off during an install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    App,
    Browsers,
    StartMenu,
}

/// The line a step of the install plan belongs to.
pub fn part(a: &Action) -> Part {
    match a {
        Action::WriteFile {
            content: Content::Payload(_) | Content::SelfExe,
            ..
        } => Part::App,
        Action::WriteFile { .. } => Part::Browsers,
        Action::RegSet { key, .. } if key != UNINSTALL_KEY => Part::Browsers,
        _ => Part::StartMenu,
    }
}

/// What an install does with the shortcut on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnDesktop {
    Put,
    /// It was there and the person took the tick off.
    TakeAway,
    Leave,
}

/// Whether version `there` is `ours` or newer. A version that can't be read counts as older.
pub fn at_least(there: &str, ours: &str) -> bool {
    let numbers = |v: &str| -> Option<Vec<u32>> { v.split('.').map(|n| n.parse().ok()).collect() };
    match (numbers(there), numbers(ours)) {
        (Some(there), Some(ours)) => there >= ours,
        _ => false,
    }
}

pub fn join(dir: &str, name: &str) -> String {
    format!(r"{}\{}", dir.trim_end_matches('\\'), name)
}

#[derive(Serialize)]
struct Manifest<'a> {
    name: &'a str,
    description: &'a str,
    path: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    allowed_origins: Vec<String>,
}

/// The browser's native-messaging host manifest for a host exe at an absolute path.
pub fn manifest_json(host_path: &str) -> String {
    let m = Manifest {
        name: HOST_NAME,
        description: "Beebeeb Pass desktop link",
        path: host_path,
        kind: "stdio",
        allowed_origins: EXTENSION_IDS
            .iter()
            .map(|id| format!("chrome-extension://{id}/"))
            .collect(),
    };
    serde_json::to_string_pretty(&m).expect("manifest serializes")
}

#[derive(Serialize)]
struct FirefoxManifest<'a> {
    name: &'a str,
    description: &'a str,
    path: &'a str,
    #[serde(rename = "type")]
    kind: &'a str,
    allowed_extensions: Vec<&'a str>,
}

/// Firefox's host manifest: `allowed_extensions` (the extension id), no `allowed_origins`.
pub fn firefox_manifest_json(host_path: &str) -> String {
    let m = FirefoxManifest {
        name: HOST_NAME,
        description: "Beebeeb Pass desktop link",
        path: host_path,
        kind: "stdio",
        allowed_extensions: vec![FIREFOX_EXTENSION_ID],
    };
    serde_json::to_string_pretty(&m).expect("manifest serializes")
}

pub const FIREFOX_MANIFEST_FILE: &str = "io.beebeeb.pass.json";

/// Firefox manifest location for the user's home (macOS, Linux). Windows uses `FIREFOX_KEY` instead.
pub fn firefox_manifest_path_macos(home: &str) -> String {
    format!(
        "{}/Library/Application Support/Mozilla/NativeMessagingHosts/{FIREFOX_MANIFEST_FILE}",
        home.trim_end_matches('/')
    )
}

pub fn firefox_manifest_path_linux(home: &str) -> String {
    format!(
        "{}/.mozilla/native-messaging-hosts/{FIREFOX_MANIFEST_FILE}",
        home.trim_end_matches('/')
    )
}

/// macOS/Linux: write the Firefox manifest for a host at `host_path`.
pub fn firefox_unix_plan(manifest_path: &str, host_path: &str) -> Vec<Action> {
    vec![Action::WriteFile {
        path: manifest_path.into(),
        content: Content::Text(firefox_manifest_json(host_path)),
    }]
}

/// Chrome's manifest location for the user's home (macOS, Linux).
pub fn chrome_manifest_path_unix(home: &str, macos: bool) -> String {
    let home = home.trim_end_matches('/');
    if macos {
        format!(
            "{home}/Library/Application Support/Google/Chrome/NativeMessagingHosts/{MANIFEST_FILE}"
        )
    } else {
        format!("{home}/.config/google-chrome/NativeMessagingHosts/{MANIFEST_FILE}")
    }
}

/// macOS/Linux `--unregister`: remove the Chrome and Firefox manifests for this home. A missing file is fine.
/// Returns the paths removed.
pub fn unregister_unix(home: &str, macos: bool) -> std::io::Result<Vec<String>> {
    let (chrome, firefox) = (
        chrome_manifest_path_unix(home, macos),
        if macos {
            firefox_manifest_path_macos(home)
        } else {
            firefox_manifest_path_linux(home)
        },
    );
    let mut removed = Vec::new();
    for p in [chrome, firefox] {
        match std::fs::remove_file(&p) {
            Ok(()) => removed.push(p),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(removed)
}

fn registration(manifest_path: &str) -> Vec<Action> {
    [CHROME_KEY, EDGE_KEY]
        .iter()
        .map(|k| Action::RegSet {
            key: (*k).into(),
            name: String::new(),
            data: RegData::Str(manifest_path.into()),
        })
        .collect()
}

pub fn shortcut_path(p: &Paths) -> String {
    join(&p.start_programs, &format!("{APP_NAME}.lnk"))
}

pub fn desktop_shortcut_path(p: &Paths) -> Option<String> {
    let desktop = p.desktop.as_deref()?;
    Some(join(desktop, &format!("{APP_NAME}.lnk")))
}

/// `--register-only <dir>`: the manifest and the two keys for a dev build whose host sits in `dir`.
pub fn register_only_plan(dir: &str) -> Vec<Action> {
    let manifest = join(dir, MANIFEST_FILE);
    let mut v = vec![
        Action::WriteFile {
            path: manifest.clone(),
            content: Content::Text(manifest_json(&join(dir, HOST_FILE))),
        },
        Action::WriteFile {
            path: join(dir, FIREFOX_MANIFEST_FILE_WIN),
            content: Content::Text(firefox_manifest_json(&join(dir, HOST_FILE))),
        },
    ];
    v.extend(registration(&manifest));
    v.push(firefox_reg(&join(dir, FIREFOX_MANIFEST_FILE_WIN)));
    v
}

/// Windows keeps the Firefox manifest beside the Chrome one under another name (a key points at each).
pub const FIREFOX_MANIFEST_FILE_WIN: &str = "io.beebeeb.pass.firefox.json";

fn firefox_reg(manifest_path: &str) -> Action {
    Action::RegSet {
        key: FIREFOX_KEY.into(),
        name: String::new(),
        data: RegData::Str(manifest_path.into()),
    }
}

pub fn unregister_only_plan(dir: &str) -> Vec<Action> {
    vec![
        Action::RemoveRegKey {
            key: CHROME_KEY.into(),
        },
        Action::RemoveRegKey {
            key: EDGE_KEY.into(),
        },
        Action::RemoveRegKey {
            key: FIREFOX_KEY.into(),
        },
        Action::RemoveFile {
            path: join(dir, MANIFEST_FILE),
        },
        Action::RemoveFile {
            path: join(dir, FIREFOX_MANIFEST_FILE_WIN),
        },
    ]
}

pub fn install_plan(p: &Paths) -> Vec<Action> {
    let manifest = join(&p.prefix, MANIFEST_FILE);
    let app = join(&p.prefix, APP_FILE);
    let setup = join(&p.prefix, SETUP_FILE);
    let q = |s: &str| format!("\"{s}\"");
    let uninstall = format!("{} --uninstall --prefix {}", q(&setup), q(&p.prefix));
    let mut v = vec![
        Action::WriteFile {
            path: app.clone(),
            content: Content::Payload(APP_FILE),
        },
        Action::WriteFile {
            path: join(&p.prefix, HOST_FILE),
            content: Content::Payload(HOST_FILE),
        },
        Action::WriteFile {
            path: setup,
            content: Content::SelfExe,
        },
        Action::WriteFile {
            path: manifest.clone(),
            content: Content::Text(manifest_json(&join(&p.prefix, HOST_FILE))),
        },
    ];
    v.extend(registration(&manifest));
    let ff_manifest = join(&p.prefix, FIREFOX_MANIFEST_FILE_WIN);
    v.push(Action::WriteFile {
        path: ff_manifest.clone(),
        content: Content::Text(firefox_manifest_json(&join(&p.prefix, HOST_FILE))),
    });
    v.push(firefox_reg(&ff_manifest));
    v.push(Action::Shortcut {
        path: shortcut_path(p),
        target: app.clone(),
        description: APP_NAME.into(),
    });
    let s = |name: &str, val: String| Action::RegSet {
        key: UNINSTALL_KEY.into(),
        name: name.into(),
        data: RegData::Str(val),
    };
    v.extend([
        s("DisplayName", APP_NAME.into()),
        s("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        s("Publisher", "Initlabs B.V.".into()),
        s("InstallLocation", p.prefix.clone()),
        s("DisplayIcon", app),
        s("UninstallString", uninstall.clone()),
        s("QuietUninstallString", format!("{uninstall} --quiet")),
        Action::RegSet {
            key: UNINSTALL_KEY.into(),
            name: "NoModify".into(),
            data: RegData::Dword(1),
        },
        Action::RegSet {
            key: UNINSTALL_KEY.into(),
            name: "NoRepair".into(),
            data: RegData::Dword(1),
        },
        // Last: until here everything can go back.
        Action::RemoveOld {
            path: p.prefix.clone(),
            away: false,
        },
    ]);
    v
}

/// `install_plan` with the shortcut on the desktop, right after the one in the Start menu: Windows lists Pass as
/// installed only once both are there.
pub fn install_plan_with(p: &Paths, desktop: OnDesktop) -> Vec<Action> {
    let mut v = install_plan(p);
    let Some(path) = desktop_shortcut_path(p) else {
        return v;
    };
    let step = match desktop {
        OnDesktop::Leave => return v,
        OnDesktop::TakeAway => Action::RemoveFile { path },
        OnDesktop::Put => Action::Shortcut {
            path,
            target: join(&p.prefix, APP_FILE),
            description: APP_NAME.into(),
        },
    };
    let at = v
        .iter()
        .position(|a| matches!(a, Action::Shortcut { .. }))
        .map_or(v.len(), |i| i + 1);
    v.insert(at, step);
    v
}

/// Removes everything `install_plan_with` adds, plus `browser-pairs.json`; the sealed keybag stays.
pub fn uninstall_plan(p: &Paths) -> Vec<Action> {
    let mut v = vec![
        Action::RemoveRegKey {
            key: CHROME_KEY.into(),
        },
        Action::RemoveRegKey {
            key: EDGE_KEY.into(),
        },
        Action::RemoveRegKey {
            key: FIREFOX_KEY.into(),
        },
        Action::RemoveFile {
            path: join(&p.prefix, FIREFOX_MANIFEST_FILE_WIN),
        },
        Action::RemoveFile {
            path: shortcut_path(p),
        },
        Action::RemoveFile {
            path: join(&p.data_dir, PAIRS_FILE),
        },
        Action::RemoveFile {
            path: join(&p.prefix, MANIFEST_FILE),
        },
        Action::RemoveFile {
            path: join(&p.prefix, HOST_FILE),
        },
        Action::RemoveFile {
            path: join(&p.prefix, APP_FILE),
        },
        // Only now out of Windows' list: a removal that stopped before can be started there again.
        Action::RemoveRegKey {
            key: UNINSTALL_KEY.into(),
        },
        // The running setup exe goes last; apply deletes it with POSIX semantics.
        Action::RemoveFile {
            path: join(&p.prefix, SETUP_FILE),
        },
        Action::RemoveOld {
            path: p.prefix.clone(),
            away: true,
        },
        Action::RemoveDirIfEmpty {
            path: p.prefix.clone(),
        },
    ];
    if let Some(path) = desktop_shortcut_path(p) {
        let at = v
            .iter()
            .position(|a| a.target() == shortcut_path(p))
            .map_or(0, |i| i + 1);
        v.insert(at, Action::RemoveFile { path });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unregister_removes_both_unix_manifests_in_a_temp_home() {
        let home = std::env::temp_dir().join(format!("bb-unreg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.to_string_lossy().into_owned();
        for macos in [true, false] {
            let paths = [
                chrome_manifest_path_unix(&h, macos),
                if macos {
                    firefox_manifest_path_macos(&h)
                } else {
                    firefox_manifest_path_linux(&h)
                },
            ];
            for p in &paths {
                std::fs::create_dir_all(std::path::Path::new(p).parent().unwrap()).unwrap();
                std::fs::write(p, "{}").unwrap();
            }
            assert_eq!(unregister_unix(&h, macos).unwrap(), paths);
            assert!(paths.iter().all(|p| !std::path::Path::new(p).exists()));
            // Second run: nothing left, no error.
            assert!(unregister_unix(&h, macos).unwrap().is_empty());
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    use beebeeb_pass_nm::trust::HOST_EXE;

    fn paths() -> Paths {
        Paths {
            prefix: r"C:\Users\u\AppData\Local\Programs\Beebeeb Pass".into(),
            start_programs: r"C:\Users\u\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"
                .into(),
            desktop: Some(r"C:\Users\u\Desktop".into()),
            data_dir: r"C:\Users\u\AppData\Roaming\Beebeeb Pass".into(),
        }
    }

    #[test]
    fn manifest_is_exact() {
        let json = manifest_json(r"C:\x y\beebeeb-pass-nm.exe");
        let want = format!(
            "{{\n  \"name\": \"io.beebeeb.pass\",\n  \"description\": \"Beebeeb Pass desktop link\",\n  \"path\": \"C:\\\\x y\\\\beebeeb-pass-nm.exe\",\n  \"type\": \"stdio\",\n  \"allowed_origins\": [\n{}\n  ]\n}}",
            EXTENSION_IDS
                .iter()
                .map(|id| format!("    \"chrome-extension://{id}/\""))
                .collect::<Vec<_>>()
                .join(",\n")
        );
        assert_eq!(json, want);
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 5);
    }

    #[test]
    fn install_plan_has_manifest_and_both_keys() {
        let p = paths();
        let plan = install_plan(&p);
        let manifest = r"C:\Users\u\AppData\Local\Programs\Beebeeb Pass\io.beebeeb.pass.json";
        let host = r"C:\Users\u\AppData\Local\Programs\Beebeeb Pass\beebeeb-pass-nm.exe";
        assert!(plan.contains(&Action::WriteFile {
            path: manifest.into(),
            content: Content::Text(manifest_json(host)),
        }));
        for key in [CHROME_KEY, EDGE_KEY] {
            assert!(plan.contains(&Action::RegSet {
                key: key.into(),
                name: String::new(),
                data: RegData::Str(manifest.into()),
            }));
        }
        assert!(CHROME_KEY.starts_with(r"Software\Google\Chrome\NativeMessagingHosts\"));
        assert!(EDGE_KEY.starts_with(r"Software\Microsoft\Edge\NativeMessagingHosts\"));
    }

    #[test]
    fn firefox_manifest_is_exact() {
        let json = firefox_manifest_json("/x/beebeeb-pass-nm");
        let want = "{\n  \"name\": \"io.beebeeb.pass\",\n  \"description\": \"Beebeeb Pass desktop link\",\n  \"path\": \"/x/beebeeb-pass-nm\",\n  \"type\": \"stdio\",\n  \"allowed_extensions\": [\n    \"pass@beebeeb.io\"\n  ]\n}";
        assert_eq!(json, want);
        assert!(!json.contains("allowed_origins"));
    }

    #[test]
    fn plan_has_firefox_manifest_at_each_os_path() {
        // Windows: install plan writes the manifest and points HKCU\Software\Mozilla at it
        let p = paths();
        let plan = install_plan(&p);
        let ff = r"C:\Users\u\AppData\Local\Programs\Beebeeb Pass\io.beebeeb.pass.firefox.json";
        let host = r"C:\Users\u\AppData\Local\Programs\Beebeeb Pass\beebeeb-pass-nm.exe";
        assert!(plan.contains(&Action::WriteFile {
            path: ff.into(),
            content: Content::Text(firefox_manifest_json(host)),
        }));
        assert!(plan.contains(&Action::RegSet {
            key: FIREFOX_KEY.into(),
            name: String::new(),
            data: RegData::Str(ff.into()),
        }));
        assert_eq!(
            FIREFOX_KEY,
            r"Software\Mozilla\NativeMessagingHosts\io.beebeeb.pass"
        );
        // macOS and Linux
        assert_eq!(
            firefox_manifest_path_macos("/Users/u"),
            "/Users/u/Library/Application Support/Mozilla/NativeMessagingHosts/io.beebeeb.pass.json"
        );
        assert_eq!(
            firefox_manifest_path_linux("/home/u/"),
            "/home/u/.mozilla/native-messaging-hosts/io.beebeeb.pass.json"
        );
        let up = firefox_unix_plan(
            &firefox_manifest_path_linux("/home/u"),
            "/opt/bb/beebeeb-pass-nm",
        );
        assert_eq!(
            up,
            vec![Action::WriteFile {
                path: "/home/u/.mozilla/native-messaging-hosts/io.beebeeb.pass.json".into(),
                content: Content::Text(firefox_manifest_json("/opt/bb/beebeeb-pass-nm")),
            }]
        );
    }

    #[test]
    fn uninstall_removes_everything_install_adds() {
        let p = paths();
        let un = uninstall_plan(&p);
        for a in install_plan_with(&p, OnDesktop::Put) {
            let covered = match &a {
                Action::WriteFile { path, .. } => {
                    un.contains(&Action::RemoveFile { path: path.clone() })
                }
                Action::Shortcut { path, .. } => {
                    un.contains(&Action::RemoveFile { path: path.clone() })
                }
                Action::RegSet { key, .. } => {
                    un.contains(&Action::RemoveRegKey { key: key.clone() })
                }
                _ => true,
            };
            assert!(covered, "uninstall does not undo {a:?}");
        }
        assert!(un.contains(&Action::RemoveFile {
            path: join(&p.data_dir, PAIRS_FILE)
        }));
        assert!(un.contains(&Action::RemoveDirIfEmpty {
            path: p.prefix.clone()
        }));
        // the sealed keybag is not ours to remove
        assert!(!format!("{un:?}").to_lowercase().contains("keybag"));
    }

    #[test]
    fn old_files_go_last_and_windows_lists_pass_while_it_is_there() {
        let p = paths();
        let plan = install_plan_with(&p, OnDesktop::Put);
        assert!(matches!(
            plan.last(),
            Some(Action::RemoveOld { away: false, .. })
        ));
        for a in &plan {
            if let Action::WriteFile { path, .. } = a {
                assert!(OUR_FILES.iter().any(|f| *path == join(&p.prefix, f)));
            }
        }
        let un = uninstall_plan(&p);
        let at = |path: &str| un.iter().position(|a| a.target() == path).unwrap();
        assert!(at(&join(&p.prefix, APP_FILE)) < at(UNINSTALL_KEY));
    }

    #[test]
    fn the_desktop_shortcut_follows_the_tick() {
        let p = paths();
        let lnk = r"C:\Users\u\Desktop\Beebeeb Pass.lnk";
        let put = install_plan_with(&p, OnDesktop::Put);
        assert!(
            put.iter()
                .any(|a| matches!(a, Action::Shortcut { path, .. } if path == lnk))
        );
        let away = install_plan_with(&p, OnDesktop::TakeAway);
        assert!(away.contains(&Action::RemoveFile { path: lnk.into() }));
        assert_eq!(install_plan_with(&p, OnDesktop::Leave), install_plan(&p));
        // The lines of the window are ticked off from top to bottom.
        let parts: Vec<u8> = put.iter().map(|a| part(a) as u8).collect();
        assert!(parts.is_sorted());
        assert_eq!((parts.first(), parts.last()), (Some(&0), Some(&2)));
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(at_least("0.2.3", "0.2.3"));
        assert!(at_least("0.2.10", "0.2.9"));
        assert!(!at_least("0.2.2", "0.2.3"));
        assert!(!at_least("unknown", "0.2.3"));
    }

    #[test]
    fn uninstall_entry_runs_installed_setup() {
        let plan = install_plan(&paths());
        let ok = plan.iter().any(|a| matches!(a, Action::RegSet { name, data: RegData::Str(s), .. }
            if name == "UninstallString" && s.starts_with("\"C:\\Users\\u\\AppData\\Local\\Programs\\Beebeeb Pass\\beebeeb-pass-setup.exe\" --uninstall")));
        assert!(ok);
    }

    #[test]
    fn register_only_writes_only_manifest_and_keys() {
        let plan = register_only_plan(r"D:\dev\target\debug");
        assert_eq!(plan.len(), 5);
        assert!(
            matches!(&plan[0], Action::WriteFile { path, .. } if path == r"D:\dev\target\debug\io.beebeeb.pass.json")
        );
    }

    #[test]
    fn file_names_match_the_host_crate() {
        if cfg!(windows) {
            assert_eq!(HOST_FILE, HOST_EXE);
            assert_eq!(APP_FILE, beebeeb_pass_nm::trust::APP_EXE);
        }
        assert!(crate::PAYLOAD.is_empty() || crate::PAYLOAD.len() == 2);
    }
}
