//! Type a login into the app that was in front when the quick-access popover opened (macOS).
//!
//! Typing into another app needs the Accessibility permission. It is asked once (System Settings opens at the
//! right pane); until it is granted the popover falls back to copying. The text is posted as Unicode keyboard
//! events, so no keyboard layout matters. Nothing here logs or keeps a value: the strings live only in the
//! worker thread's `Zeroizing` buffers.

use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, sel};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;
use zeroize::Zeroizing;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventKeyboardSetUnicodeString(event: *mut c_void, len: usize, s: *const u16);
    fn CGEventPost(tap: u32, event: *mut c_void);
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

const HID_TAP: u32 = 0;
const KEY_TAB: u16 = 48;
const KEY_RETURN: u16 = 36;

/// The pid of the app in front before the popover took over; 0 when unknown.
static FRONT_PID: AtomicI32 = AtomicI32::new(0);
/// The permission prompt was shown once this run.
static ASKED: AtomicBool = AtomicBool::new(false);
/// The last fill needed the permission: the popover shows the notice.
static NEEDS_PERMISSION: AtomicBool = AtomicBool::new(false);

pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// The popover shows "Allow Accessibility to type into other apps" while this is true.
pub fn needs_permission() -> bool {
    NEEDS_PERMISSION.load(Ordering::Relaxed) && !trusted()
}

fn shared<'a>(class: &str, sel_name: objc2::runtime::Sel) -> Option<&'a AnyObject> {
    let c =
        AnyClass::get(std::ffi::CStr::from_bytes_with_nul(format!("{class}\0").as_bytes()).ok()?)?;
    unsafe { msg_send![c, performSelector: sel_name] }
}

/// Remember the app in front now. Call when the popover opens, before Beebeeb activates.
pub fn remember_front_app() {
    let me = std::process::id() as i32;
    let ws = shared("NSWorkspace", sel!(sharedWorkspace));
    let Some(ws) = ws else { return };
    let app: Option<&AnyObject> = unsafe { msg_send![ws, frontmostApplication] };
    let Some(app) = app else { return };
    let pid: i32 = unsafe { msg_send![app, processIdentifier] };
    if pid != me && pid > 0 {
        FRONT_PID.store(pid, Ordering::Relaxed);
    }
}

fn hide_ourselves() {
    if let Some(app) = shared("NSApplication", sel!(sharedApplication)) {
        let _: () = unsafe { msg_send![app, hide: std::ptr::null::<AnyObject>()] };
    }
}

fn activate_front_app() {
    let pid = FRONT_PID.load(Ordering::Relaxed);
    if pid <= 0 {
        return;
    }
    if let Some(c) = AnyClass::get(c"NSRunningApplication") {
        let app: Option<&AnyObject> =
            unsafe { msg_send![c, runningApplicationWithProcessIdentifier: pid] };
        if let Some(app) = app {
            // NSApplicationActivateIgnoringOtherApps
            let _: bool = unsafe { msg_send![app, activateWithOptions: 2usize] };
        }
    }
}

/// Open System Settings at Privacy > Accessibility (the one-time ask).
pub fn ask_permission() {
    ASKED.store(true, Ordering::Relaxed);
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
}

fn post_key(key: u16, text: Option<&[u16]>) {
    unsafe {
        for down in [true, false] {
            let e = CGEventCreateKeyboardEvent(std::ptr::null(), key, down);
            if e.is_null() {
                return;
            }
            if let Some(t) = text {
                CGEventKeyboardSetUnicodeString(e, t.len(), t.as_ptr());
            }
            CGEventPost(HID_TAP, e);
            CFRelease(e);
        }
    }
}

fn type_text(s: &str) {
    for ch in s.chars() {
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        post_key(0, Some(units));
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// What a fill sends: user, Tab, password (and Return when asked). `Err(())` means Accessibility is missing:
/// the permission is asked once and the caller falls back to copying.
pub fn fill(user: Option<String>, password: Option<String>, submit: bool) -> Result<(), ()> {
    if !trusted() {
        NEEDS_PERMISSION.store(true, Ordering::Relaxed);
        if !ASKED.load(Ordering::Relaxed) {
            ask_permission();
        }
        return Err(());
    }
    NEEDS_PERMISSION.store(false, Ordering::Relaxed);
    hide_ourselves();
    let user = user.map(Zeroizing::new);
    let password = password.map(Zeroizing::new);
    std::thread::spawn(move || {
        activate_front_app();
        std::thread::sleep(Duration::from_millis(300));
        if let Some(u) = &user {
            type_text(u);
        }
        if user.is_some() && password.is_some() {
            post_key(KEY_TAB, None);
            std::thread::sleep(Duration::from_millis(40));
        }
        if let Some(p) = &password {
            type_text(p);
        }
        if submit {
            post_key(KEY_RETURN, None);
        }
    });
    Ok(())
}
