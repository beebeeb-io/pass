use std::path::PathBuf;

use super::env_path;

pub const UNLOCK_NAME: &str = "Windows Hello";
pub const OS_NAME: &str = "Windows";
pub const DEVICE_NAME: &str = "this PC";
pub const PRIMARY_MODIFIER: &str = "Ctrl";
pub const QUICK_SHORTCUT: &str = "ctrl+shift+\\";

/// `%APPDATA%\Beebeeb Pass` on Windows, else the XDG data home.
pub fn data_dir() -> PathBuf {
    if cfg!(windows) {
        return env_path("APPDATA")
            .unwrap_or_else(std::env::temp_dir)
            .join("Beebeeb Pass");
    }
    env_path("XDG_DATA_HOME")
        .or_else(|| env_path("HOME").map(|h| h.join(".local").join("share")))
        .unwrap_or_else(std::env::temp_dir)
        .join("beebeeb-pass")
}

#[cfg(unix)]
pub fn local_offset_secs(at_ms: i64) -> i64 {
    super::unix_offset_secs(at_ms)
}

/// `SystemTimeToTzSpecificLocalTime` with this PC's own time zone.
#[cfg(windows)]
pub fn local_offset_secs(at_ms: i64) -> i64 {
    use std::ffi::c_void;
    /// 100 ns steps since 1601, in two halves.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    /// Year, month, day of the week, day, hour, minute, second, milliseconds.
    type SystemTime = [u16; 8];
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToSystemTime(file: *const FileTime, out: *mut SystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const c_void,
            utc: *const SystemTime,
            out: *mut SystemTime,
        ) -> i32;
        fn SystemTimeToFileTime(system: *const SystemTime, out: *mut FileTime) -> i32;
    }
    const SECS_1601_TO_1970: i64 = 11_644_473_600;
    const STEPS: i64 = 10_000_000;
    let secs = at_ms.div_euclid(1000) + SECS_1601_TO_1970;
    let Some(steps) = secs.checked_mul(STEPS).filter(|s| *s >= 0) else {
        return 0;
    };
    let file = FileTime {
        low: steps as u32,
        high: (steps >> 32) as u32,
    };
    let (mut utc, mut local, mut back) = (SystemTime::default(), SystemTime::default(), file);
    // SAFETY: every pointer is to a live value of the C layout; no zone means this PC's own.
    let ok = unsafe {
        FileTimeToSystemTime(&file, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut back) != 0
    };
    if !ok {
        return 0;
    }
    ((i64::from(back.high) << 32) | i64::from(back.low)) / STEPS - secs
}
