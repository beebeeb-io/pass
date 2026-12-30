//! Windows: the lowest size of the app window, while quick access has its own smaller one.
//!
//! Rune gives the window one floor (`min_size`, 480x400). The app window needs more room than quick
//! access, so a subclass on the window raises `ptMinTrackSize` on `WM_GETMINMAXINFO` whenever quick
//! access is not open. Loaded only on Windows (`main.rs`).

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, SUBCLASSPROC};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, MINMAXINFO, WM_GETMINMAXINFO,
};

use crate::app::MIN_SIZE;

/// The quick-access panel is open: the window may be smaller than the app window's floor.
pub static QUICK: AtomicBool = AtomicBool::new(false);

/// Subclass the app's window once, so its smallest size follows quick access. Takes the active window.
pub fn install() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::Relaxed) {
        return;
    }
    let hwnd = unsafe { GetActiveWindow() };
    if hwnd.is_invalid() {
        // No window of this thread yet: the next poll asks again.
        INSTALLED.store(false, Ordering::Relaxed);
        return;
    }
    // Our own subclass id, beside Rune's own subclasses on the same window.
    let _ = unsafe { SetWindowSubclass(hwnd, Some(min_max_info), 0x5041 as usize, 0) };
}

unsafe extern "system" fn min_max_info(
    hwnd: HWND,
    umsg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let result = unsafe { DefSubclassProc(hwnd, umsg, wparam, lparam) };
    if umsg == WM_GETMINMAXINFO && !QUICK.load(Ordering::Relaxed) {
        let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
        let scale = f64::from(unsafe { GetDpiForWindow(hwnd) }.max(1)) / 96.0;
        let mut win = RECT::default();
        let mut client = RECT::default();
        let _ = unsafe { GetWindowRect(hwnd, &raw mut win) };
        let _ = unsafe { GetClientRect(hwnd, &raw mut client) };
        let frame_w = (win.right - win.left) - (client.right - client.left);
        let frame_h = (win.bottom - win.top) - (client.bottom - client.top);
        let w = (f64::from(MIN_SIZE.0) * scale).round() as i32 + frame_w;
        let h = (f64::from(MIN_SIZE.1) * scale).round() as i32 + frame_h;
        info.ptMinTrackSize.x = info.ptMinTrackSize.x.max(w);
        info.ptMinTrackSize.y = info.ptMinTrackSize.y.max(h);
    }
    result
}
