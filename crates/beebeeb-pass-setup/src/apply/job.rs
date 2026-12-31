//! What the window does: one install, update or removal, in the folder where Pass is.

use std::path::Path;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::HSTRING;

use super::{Failure, R, apply_steps, in_use, make_folder, remove_paths, resolve_paths, value};
use crate::plan::*;

/// What the window is for: one install, update or removal.
#[derive(Debug)]
pub struct Job {
    pub paths: Paths,
    pub remove: bool,
    /// The version that is on this PC already, in `paths.prefix`.
    pub old: Option<String>,
}

pub fn job(args: &[String]) -> R<Job> {
    let prefix = value(args, "--prefix")?;
    if args.iter().any(|a| a == "--uninstall") {
        return Ok(Job {
            paths: remove_paths(prefix.as_deref())?,
            remove: true,
            old: None,
        });
    }
    let mut paths = resolve_paths(prefix.as_deref())?;
    let there = installed().filter(|(_, folder)| {
        prefix.is_none() || folder.eq_ignore_ascii_case(paths.prefix.trim_end_matches('\\'))
    });
    let old = there.map(|(version, folder)| {
        paths.prefix = folder;
        version
    });
    Ok(Job {
        paths,
        remove: false,
        old,
    })
}

/// The version and the folder of the Pass that Windows lists as installed, when its app is really there.
fn installed() -> Option<(String, String)> {
    let version = reg_text(UNINSTALL_KEY, "DisplayVersion")?;
    let folder = reg_text(UNINSTALL_KEY, "InstallLocation")?;
    let folder = folder.trim_end_matches('\\').to_string();
    let app = join(&folder, APP_FILE);
    (Path::new(&folder).is_absolute() && Path::new(&app).is_file()).then_some((version, folder))
}

fn reg_text(key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut bytes = size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let text = buf.split(|c| *c == 0).next()?;
    Some(String::from_utf16_lossy(text)).filter(|t| !t.is_empty())
}

impl Job {
    /// Pass stands on the desktop now.
    pub fn on_desktop(&self) -> bool {
        desktop_shortcut_path(&self.paths).is_some_and(|p| Path::new(&p).is_file())
    }

    /// The steps; `desktop` is the tick "Put Pass on the desktop".
    pub fn plan(&self, desktop: bool) -> Vec<Action> {
        if self.remove {
            return uninstall_plan(&self.paths);
        }
        let shortcut = match desktop {
            true => OnDesktop::Put,
            false if self.old.is_some() && self.on_desktop() => OnDesktop::TakeAway,
            false => OnDesktop::Leave,
        };
        install_plan_with(&self.paths, shortcut)
    }

    pub fn app_runs(&self) -> bool {
        in_use(&join(&self.paths.prefix, APP_FILE))
    }

    /// Says of a failed install whether the Pass that was there is still there.
    pub fn failed(&self, f: Failure) -> Failure {
        match self.remove {
            true => f,
            false => f.kept_in(&self.paths.prefix),
        }
    }

    /// Runs `plan` on the calling thread; `done` hears how many steps are ready after each one.
    pub fn work(&self, plan: &[Action], done: &mut dyn FnMut(usize)) -> R<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        if !self.remove {
            make_folder(&self.paths.prefix)?;
        }
        apply_steps(plan, done)
    }

    pub fn open_app(&self) -> std::io::Result<()> {
        std::process::Command::new(join(&self.paths.prefix, APP_FILE))
            .current_dir(&self.paths.prefix)
            .spawn()
            .map(|_| ())
    }
}
