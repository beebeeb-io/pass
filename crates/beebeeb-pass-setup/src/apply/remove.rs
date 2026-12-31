//! Takes files away, also those that are in use, and what an earlier setup had to leave behind.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::core::PCWSTR;

use super::{R, fail, wide};
use crate::plan::OUR_FILES;
use crate::swap;

/// Files that ran when Pass was removed are moved away under this name.
const AWAY: &str = "beebeeb-pass-removed-";

/// The `.old` and `.new` files in `dir`. One that is still in use stays for the next setup, or with `away` is moved
/// out, so that the folder can go. Also what an earlier removal moved away.
pub(super) fn old_files(dir: &Path, away: bool) {
    for path in swap::leftovers(dir, OUR_FILES) {
        let text = path.to_string_lossy();
        if away {
            let _ = file(&text);
        } else if fs::remove_file(&path).is_err() {
            let _ = posix_delete(&text);
        }
    }
    for dir in [Some(std::env::temp_dir().as_path()), dir.parent()]
        .into_iter()
        .flatten()
    {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(AWAY) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

pub(super) fn file(path: &str) -> R<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => {
            // The running setup exe: NTFS lets it be deleted with POSIX semantics (Windows 10 1709+).
            if posix_delete(path).is_ok() {
                return Ok(());
            }
            // A running exe cannot be deleted (even with POSIX semantics) but can be renamed: move
            // it out of the install folder; `delete_left_behind` has it deleted once we exit.
            move_away(path).map_err(|_| {
                let denied = e.kind() == std::io::ErrorKind::PermissionDenied;
                fail(1, format!("remove {path}: {e}")).at(denied, path)
            })
        }
    }
}

/// Exes that were moved out of the install folder while they ran.
static LEFT_BEHIND: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn move_away(path: &str) -> std::io::Result<()> {
    let mut left = LEFT_BEHIND.lock().unwrap_or_else(PoisonError::into_inner);
    let name = format!("{AWAY}{}-{}.exe", std::process::id(), left.len());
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
    left.push(dest);
    Ok(())
}

/// The last thing before this process ends: a detached helper deletes what was moved away. Earlier it would find
/// this setup still running, because its window stays open until the person closes it.
pub fn delete_left_behind() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    for exe in LEFT_BEHIND
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
    {
        let _ = std::process::Command::new("cmd")
            .raw_arg(format!(
                "/c ping -n 4 127.0.0.1 >nul & del /f /q \"{}\"",
                exe.display()
            ))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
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
