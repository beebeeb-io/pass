//! What differs per desktop OS: data folder, names shown to the person, the primary modifier and the global
//! quick-access shortcut. Windows code is unchanged behind it; macOS lives behind `cfg(target_os = "macos")`.
#![allow(dead_code)] // wave 2/3 tasks (app wiring, label sweep) consume these

use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(not(target_os = "macos"))]
mod other;
#[cfg(target_os = "macos")]
use mac as imp;
#[cfg(not(target_os = "macos"))]
use other as imp;

/// The OS data folder (without the `BEEBEEB_PASS_DIR` override, which `keybag::data_dir` handles).
pub fn data_dir() -> PathBuf {
    imp::data_dir()
}
/// The unlock method's name: "Touch ID" / "Windows Hello".
pub fn unlock_name() -> &'static str {
    imp::UNLOCK_NAME
}
/// How the device is called in copy: "this Mac" / "this PC".
pub fn device_name() -> &'static str {
    imp::DEVICE_NAME
}
/// One of two fixed texts, for places that hold a `&'static str`: `mac` says "this Mac", `pc` says "this PC".
pub const fn by_device(mac: &'static str, pc: &'static str) -> &'static str {
    if cfg!(target_os = "macos") { mac } else { pc }
}
/// The OS's name in copy: "macOS" / "Windows".
pub fn os_name() -> &'static str {
    imp::OS_NAME
}
/// `device_name` at the start of a sentence: "This Mac" / "This PC".
pub fn device_name_cap() -> String {
    let d = device_name();
    let mut c = d.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}
/// The primary modifier's label: "Cmd" / "Ctrl".
pub fn primary_modifier() -> &'static str {
    imp::PRIMARY_MODIFIER
}
/// The global quick-access shortcut in Rune's syntax: Cmd-Shift-\ on macOS, Ctrl-Shift-\ elsewhere.
pub fn quick_shortcut() -> &'static str {
    imp::QUICK_SHORTCUT
}

/// How many seconds this computer's clock is ahead of UTC at `at_ms` (summer time included); 0 when the system does not
/// say.
pub fn local_offset_secs(at_ms: i64) -> i64 {
    imp::local_offset_secs(at_ms)
}

/// macOS and Linux: `localtime_r`. Both have the same `struct tm`, with the offset in it.
#[cfg(unix)]
fn unix_offset_secs(at_ms: i64) -> i64 {
    use std::ffi::{c_char, c_int, c_long};
    #[repr(C)]
    struct Tm {
        // tm_sec, min, hour, mday, mon, year, wday, yday, isdst
        parts: [c_int; 9],
        gmtoff: c_long,
        zone: *const c_char,
    }
    unsafe extern "C" {
        // `time_t` is 64 bits on everything Pass is built for.
        fn localtime_r(at: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let at = at_ms.div_euclid(1000);
    let mut out = Tm {
        parts: [0; 9],
        gmtoff: 0,
        zone: std::ptr::null(),
    };
    // SAFETY: both pointers are to live values of the C layout; the call keeps neither.
    let ok = unsafe { !localtime_r(&at, &mut out).is_null() };
    if ok { out.gmtoff } else { 0 }
}

pub(crate) fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}
