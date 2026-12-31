//! Applies a plan to the real machine (HKCU, files, Start menu). Windows only.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_SHARING_VIOLATION};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MB_OK, MessageBoxW};
use windows::core::{GUID, HSTRING, Interface};

use crate::plan::*;

mod job;
mod registry;
mod remove;
mod undo;
pub use job::{Job, job};
pub use remove::delete_left_behind;
use undo::Undo;

#[derive(Debug, Clone)]
pub struct Failure {
    pub code: u8,
    pub message: String,
    /// The same in short, for the window: the file or key and what Windows said.
    pub reason: String,
    /// The folder Windows did not let us write in, when that was it.
    pub denied: Option<String>,
    /// The Pass that was there before is still there: it was an update.
    pub kept: bool,
}

pub fn fail(code: u8, m: impl Into<String>) -> Failure {
    let message = m.into();
    Failure {
        code,
        reason: message.clone(),
        message,
        denied: None,
        kept: false,
    }
}

impl Failure {
    fn during(self, a: &Action) -> Failure {
        Failure {
            message: format!("{a:?}: {}", self.message),
            reason: format!("{}: {}", a.target(), self.message),
            ..self
        }
    }

    /// An install in `prefix` failed and everything went back: is there a Pass?
    fn kept_in(mut self, prefix: &str) -> Failure {
        self.kept = Path::new(&join(prefix, APP_FILE)).is_file();
        self
    }

    /// Windows refused to write `path` when `denied` holds.
    fn at(mut self, denied: bool, path: &str) -> Failure {
        if denied {
            let folder = Path::new(path).parent().unwrap_or(Path::new(path));
            self.denied = Some(folder.to_string_lossy().into_owned());
        }
        self
    }
}

fn io_fail(path: &str, e: std::io::Error) -> Failure {
    let denied = e.kind() == std::io::ErrorKind::PermissionDenied;
    fail(1, e.to_string()).at(denied, path)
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
        desktop: known_folder(&FOLDERID_Desktop).ok(),
        data_dir: data_dir()?,
    })
}

fn value(args: &[String], flag: &str) -> R<Option<String>> {
    match args.iter().position(|a| a == flag) {
        None => Ok(None),
        Some(i) => args
            .get(i + 1)
            .cloned()
            .map(Some)
            .ok_or_else(|| fail(64, format!("{flag} needs a value"))),
    }
}

fn make_folder(prefix: &str) -> R<()> {
    if crate::PAYLOAD.is_empty() {
        return Err(fail(
            1,
            "this setup has no payload (built without BB_PASS_PAYLOAD_DIR); only --register-only works",
        ));
    }
    fs::create_dir_all(prefix).map_err(|e| {
        let denied = e.kind() == std::io::ErrorKind::PermissionDenied;
        let mut f = fail(1, format!("create {prefix}: {e}"));
        f.denied = denied.then(|| prefix.to_string());
        f
    })
}

/// Where to remove from: `--prefix`, else the folder of the installed copy this was started from.
fn remove_paths(prefix: Option<&str>) -> R<Paths> {
    let mut paths = resolve_paths(prefix)?;
    if prefix.is_none()
        && let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
        && dir.join(MANIFEST_FILE).is_file()
    {
        paths.prefix = dir.to_string_lossy().into_owned();
    }
    Ok(paths)
}

pub fn run(args: &[String], _quiet: bool) -> R<String> {
    let val = |flag: &str| value(args, flag);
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
        let paths = remove_paths(prefix.as_deref())?;
        refuse_if_running(&paths.prefix)?;
        apply(&uninstall_plan(&paths))?;
        return Ok("Beebeeb Pass was removed (your sealed vault key stays on this PC).".into());
    }
    let paths = resolve_paths(prefix.as_deref())?;
    refuse_if_running(&paths.prefix)?;
    make_folder(&paths.prefix)
        .and_then(|()| apply(&install_plan(&paths)))
        .map_err(|f| f.kept_in(&paths.prefix))?;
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

const RUNNING: &str = "Beebeeb Pass is running: close it and run setup again";

/// Windows keeps the exe of a running program from being written. A folder we may not write in is no running app.
fn in_use(exe: &str) -> bool {
    OpenOptions::new()
        .write(true)
        .open(exe)
        .is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32))
}

fn refuse_if_running(prefix: &str) -> R<()> {
    match in_use(&join(prefix, APP_FILE)) {
        true => Err(fail(2, RUNNING)),
        false => Ok(()),
    }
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
    apply_steps(plan, &mut |_| {})
}

fn apply_steps(plan: &[Action], done: &mut dyn FnMut(usize)) -> R<()> {
    // Only a plan that brings files goes back when it stops; a removal is done again.
    let brings = plan.iter().any(|a| matches!(a, Action::WriteFile { .. }));
    let mut undo = Undo::default();
    if brings {
        undo.files(plan)?;
    }
    for (i, a) in plan.iter().enumerate() {
        if brings {
            undo.note(a);
        }
        step(a).map_err(|e| e.during(a))?;
        done(i + 1);
    }
    undo.keep();
    if plan.iter().any(|a| {
        matches!(a, Action::Shortcut { .. })
            || matches!(a, Action::RemoveFile { path } if path.ends_with(".lnk"))
    }) {
        // Windows keeps the placeholder it drew before the exe carried an icon.
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED,
                SHCNF_IDLIST,
                Some(std::ptr::null()),
                Some(std::ptr::null()),
            );
        }
    }
    Ok(())
}

fn step(a: &Action) -> R<()> {
    match a {
        // `Undo::files` has put all of them in place, before the first step.
        Action::WriteFile { .. } => Ok(()),
        Action::RegSet { key, name, data } => registry::set(key, name, &registry::raw(data)),
        Action::Shortcut {
            path,
            target,
            description,
        } => shortcut(path, target, description),
        Action::RemoveFile { path } => remove::file(path),
        Action::RemoveRegKey { key } => registry::remove(key),
        Action::RemoveOld { path, away } => {
            remove::old_files(Path::new(path), *away);
            Ok(())
        }
        Action::RemoveDirIfEmpty { path } => {
            let _ = fs::remove_dir(path); // non-empty (user files) or already gone: leave it
            Ok(())
        }
    }
}

fn shortcut(path: &str, target: &str, description: &str) -> R<()> {
    let e = |e: windows::core::Error| {
        fail(1, format!("shortcut: {e}")).at(e.code() == E_ACCESSDENIED, path)
    };
    if let Some(parent) = Path::new(path).parent() {
        fs::create_dir_all(parent).map_err(|e| io_fail(path, e))?;
    }
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(e)?;
        link.SetPath(&HSTRING::from(target)).map_err(e)?;
        link.SetDescription(&HSTRING::from(description))
            .map_err(e)?;
        link.SetIconLocation(&HSTRING::from(target), 0).map_err(e)?;
        if let Some(dir) = Path::new(target).parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                .map_err(e)?;
        }
        let file: IPersistFile = link.cast().map_err(e)?;
        file.Save(&HSTRING::from(path), true).map_err(e)
    }
}
