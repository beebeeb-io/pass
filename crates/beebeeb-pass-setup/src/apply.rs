//! Applies a plan to the real machine (HKCU, files, Start menu). Windows only.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MB_OK, MessageBoxW};
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

use crate::plan::*;

#[derive(Debug)]
pub struct Failure {
    pub code: u8,
    pub message: String,
}

fn fail(code: u8, m: impl Into<String>) -> Failure {
    Failure {
        code,
        message: m.into(),
    }
}

type R<T> = Result<T, Failure>;

pub fn message_box(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP_NAME), MB_OK);
    }
}

fn known_folder(id: &GUID) -> R<String> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)
            .map_err(|e| fail(1, format!("known folder: {e}")))?;
        let s = p.to_string().map_err(|e| fail(1, e.to_string()));
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn data_dir() -> R<String> {
    if let Some(d) = std::env::var_os("BEEBEEB_PASS_DIR") {
        return Ok(d.to_string_lossy().into_owned());
    }
    Ok(join(&known_folder(&FOLDERID_RoamingAppData)?, APP_NAME))
}

fn resolve_paths(prefix: Option<&str>) -> R<Paths> {
    let prefix = match prefix {
        Some(p) => std::path::absolute(p)
            .map_err(|e| fail(1, e.to_string()))?
            .to_string_lossy()
            .into_owned(),
        None => join(
            &join(&known_folder(&FOLDERID_LocalAppData)?, "Programs"),
            APP_NAME,
        ),
    };
    Ok(Paths {
        prefix,
        start_programs: known_folder(&FOLDERID_Programs)?,
        data_dir: data_dir()?,
    })
}

pub fn run(args: &[String], _quiet: bool) -> R<String> {
    let val = |flag: &str| -> R<Option<String>> {
        match args.iter().position(|a| a == flag) {
            None => Ok(None),
            Some(i) => args
                .get(i + 1)
                .cloned()
                .map(Some)
                .ok_or_else(|| fail(64, format!("{flag} needs a value"))),
        }
    };
    let has = |flag: &str| args.iter().any(|a| a == flag);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    if let Some(dir) = val("--extract")? {
        return extract(&dir);
    }
    if let Some(dir) = val("--register-only")? {
        let dir = std::path::absolute(&dir).map_err(|e| fail(1, e.to_string()))?;
        let dir = dir.to_string_lossy().into_owned();
        apply(&register_only_plan(&dir))?;
        return Ok(format!("registered the native-messaging host from {dir}"));
    }
    let prefix = val("--prefix")?;
    if has("--unregister") {
        // Drop the browser registrations and manifests, keep the installed files.
        let dir = unregister_dir(prefix.as_deref())?;
        apply(&unregister_only_plan(&dir))?;
        return Ok(format!("unregistered the native-messaging host in {dir}"));
    }
    if has("--uninstall") {
        let mut paths = resolve_paths(prefix.as_deref())?;
        if prefix.is_none() {
            // Started from an installed copy: that copy's folder is the prefix.
            if let Some(dir) = std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(Path::to_path_buf))
            {
                if dir.join(MANIFEST_FILE).is_file() {
                    paths.prefix = dir.to_string_lossy().into_owned();
                }
            }
        }
        refuse_if_running(&paths.prefix)?;
        apply(&uninstall_plan(&paths))?;
        return Ok("Beebeeb Pass was removed (your sealed vault key stays on this PC).".into());
    }
    if crate::PAYLOAD.is_empty() {
        return Err(fail(
            1,
            "this setup has no payload (built without BB_PASS_PAYLOAD_DIR); only --register-only works",
        ));
    }
    let paths = resolve_paths(prefix.as_deref())?;
    refuse_if_running(&paths.prefix)?;
    fs::create_dir_all(&paths.prefix)
        .map_err(|e| fail(1, format!("create {}: {e}", paths.prefix)))?;
    apply(&install_plan(&paths))?;
    Ok(format!("Beebeeb Pass is installed in {}", paths.prefix))
}

/// The folder whose manifests `--unregister` removes: `--prefix`, else the folder of this exe.
fn unregister_dir(prefix: Option<&str>) -> R<String> {
    match prefix {
        Some(p) => Ok(std::path::absolute(p)
            .map_err(|e| fail(1, e.to_string()))?
            .to_string_lossy()
            .into_owned()),
        None => std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.to_string_lossy().into_owned()))
            .ok_or_else(|| fail(1, "cannot find this setup's folder; pass --prefix <dir>")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unregister_plan_removes_keys_and_manifests_only() {
        let plan = unregister_only_plan(r"C:\App");
        assert!(
            plan.iter()
                .all(|a| matches!(a, Action::RemoveRegKey { .. } | Action::RemoveFile { .. }))
        );
        assert_eq!(plan.len(), 5);
        assert!(unregister_dir(Some(r"C:\App")).unwrap().ends_with("App"));
    }
}

/// The app's exe cannot be opened for writing while it runs: refuse then, with a clear message.
fn refuse_if_running(prefix: &str) -> R<()> {
    let app = PathBuf::from(join(prefix, APP_FILE));
    if app.is_file() && OpenOptions::new().write(true).open(&app).is_err() {
        return Err(fail(
            2,
            "Beebeeb Pass is running: close it and run setup again",
        ));
    }
    Ok(())
}

fn extract(dir: &str) -> R<String> {
    if crate::PAYLOAD.is_empty() {
        return Err(fail(1, "this setup has no payload"));
    }
    fs::create_dir_all(dir).map_err(|e| fail(1, e.to_string()))?;
    for (name, bytes) in crate::PAYLOAD {
        fs::write(Path::new(dir).join(name), bytes).map_err(|e| fail(1, format!("{name}: {e}")))?;
    }
    Ok(format!("extracted {} files to {dir}", crate::PAYLOAD.len()))
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn apply(plan: &[Action]) -> R<()> {
    for a in plan {
        step(a).map_err(|e| fail(1, format!("{a:?}: {}", e.message)))?;
    }
    Ok(())
}

fn step(a: &Action) -> R<()> {
    let io = |e: std::io::Error| fail(1, e.to_string());
    match a {
        Action::WriteFile { path, content } => {
            if let Some(parent) = Path::new(path).parent() {
                fs::create_dir_all(parent).map_err(io)?;
            }
            match content {
                Content::Text(t) => fs::write(path, t).map_err(io),
                Content::Payload(name) => {
                    let bytes = crate::PAYLOAD
                        .iter()
                        .find(|(n, _)| n == name)
                        .map(|(_, b)| *b)
                        .ok_or_else(|| fail(1, format!("payload lacks {name}")))?;
                    fs::write(path, bytes).map_err(io)
                }
                Content::SelfExe => {
                    let me = std::env::current_exe().map_err(io)?;
                    if me == Path::new(path) {
                        Ok(())
                    } else {
                        fs::copy(me, path).map(|_| ()).map_err(io)
                    }
                }
            }
        }
        Action::RegSet { key, name, data } => reg_set(key, name, data),
        Action::Shortcut {
            path,
            target,
            description,
        } => shortcut(path, target, description),
        Action::RemoveFile { path } => remove_file(path),
        Action::RemoveRegKey { key } => unsafe {
            let r = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(key).as_ptr()));
            if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(fail(1, format!("registry {r:?}")))
            }
        },
        Action::RemoveDirIfEmpty { path } => {
            let _ = fs::remove_dir(path); // non-empty (user files) or already gone: leave it
            Ok(())
        }
    }
}

fn reg_set(key: &str, name: &str, data: &RegData) -> R<()> {
    unsafe {
        let mut h = HKEY::default();
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(key).as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut h,
            None,
        );
        if r != ERROR_SUCCESS {
            return Err(fail(1, format!("create key {key}: {r:?}")));
        }
        let (kind, bytes): (REG_VALUE_TYPE, Vec<u8>) = match data {
            RegData::Str(s) => (
                REG_SZ,
                wide(s).iter().flat_map(|c| c.to_le_bytes()).collect(),
            ),
            RegData::Dword(d) => (REG_DWORD, d.to_le_bytes().to_vec()),
        };
        let r = RegSetValueExW(h, PCWSTR(wide(name).as_ptr()), None, kind, Some(&bytes));
        let _ = RegCloseKey(h);
        if r != ERROR_SUCCESS {
            return Err(fail(1, format!("set value {key}\\{name}: {r:?}")));
        }
        Ok(())
    }
}

fn shortcut(path: &str, target: &str, description: &str) -> R<()> {
    let e = |e: windows::core::Error| fail(1, format!("shortcut: {e}"));
    if let Some(parent) = Path::new(path).parent() {
        fs::create_dir_all(parent).map_err(|e| fail(1, e.to_string()))?;
    }
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(e)?;
        link.SetPath(&HSTRING::from(target)).map_err(e)?;
        link.SetDescription(&HSTRING::from(description))
            .map_err(e)?;
        if let Some(dir) = Path::new(target).parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                .map_err(e)?;
        }
        let file: IPersistFile = link.cast().map_err(e)?;
        file.Save(&HSTRING::from(path), true).map_err(e)
    }
}

fn remove_file(path: &str) -> R<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => {
            // The running setup exe: NTFS lets it be deleted with POSIX semantics (Windows 10 1709+).
            if posix_delete(path).is_ok() {
                return Ok(());
            }
            // A running exe cannot be deleted (even with POSIX semantics) but can be renamed: move
            // it out of the install folder, then let a detached helper delete it once we exit.
            move_away_and_delete_later(path).map_err(|_| fail(1, format!("remove {path}: {e}")))
        }
    }
}

fn move_away_and_delete_later(path: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let name = format!("beebeeb-pass-removed-{}.exe", std::process::id());
    let dest = std::env::temp_dir().join(&name);
    // TEMP on another drive: rename fails across volumes; fall back to the folder above the install.
    let dest = match fs::rename(path, &dest) {
        Ok(()) => dest,
        Err(_) => {
            let beside = Path::new(path)
                .parent()
                .and_then(Path::parent)
                .map(|p| p.join(&name))
                .ok_or_else(|| std::io::Error::other("no parent"))?;
            fs::rename(path, &beside)?;
            beside
        }
    };
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("cmd")
        .raw_arg(format!(
            "/c ping -n 4 127.0.0.1 >nul & del /f /q \"{}\"",
            dest.display()
        ))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    Ok(())
}

fn posix_delete(path: &str) -> windows::core::Result<()> {
    unsafe {
        let h: HANDLE = CreateFileW(
            PCWSTR(wide(path).as_ptr()),
            DELETE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )?;
        let info = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
                FILE_DISPOSITION_FLAG_DELETE.0
                    | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                    | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
            ),
        };
        let r = SetFileInformationByHandle(
            h,
            FileDispositionInfoEx,
            &info as *const _ as *const _,
            std::mem::size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        );
        let _ = CloseHandle(h);
        r
    }
}
