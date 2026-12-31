//! The registry of this person (HKCU): read, set, remove.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::core::PCWSTR;

use super::{R, fail, wide};
use crate::plan::RegData;

/// A value as Windows keeps it.
pub(super) type Raw = (REG_VALUE_TYPE, Vec<u8>);

pub(super) fn raw(data: &RegData) -> Raw {
    match data {
        RegData::Str(s) => (
            REG_SZ,
            wide(s).iter().flat_map(|c| c.to_le_bytes()).collect(),
        ),
        RegData::Dword(d) => (REG_DWORD, d.to_le_bytes().to_vec()),
    }
}

pub(super) fn set(key: &str, name: &str, (kind, bytes): &Raw) -> R<()> {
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
        let r = RegSetValueExW(h, PCWSTR(wide(name).as_ptr()), None, *kind, Some(bytes));
        let _ = RegCloseKey(h);
        if r != ERROR_SUCCESS {
            return Err(fail(1, format!("set value {key}\\{name}: {r:?}")));
        }
        Ok(())
    }
}

/// None when the value is not there.
pub(super) fn read(key: &str, name: &str) -> Option<Raw> {
    let h = open(key, KEY_READ)?;
    let name = wide(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut len = 0u32;
    unsafe {
        let mut r = RegQueryValueExW(
            h,
            PCWSTR(name.as_ptr()),
            None,
            Some(&raw mut kind),
            None,
            Some(&raw mut len),
        );
        let mut bytes = vec![0u8; len as usize];
        if r == ERROR_SUCCESS {
            r = RegQueryValueExW(
                h,
                PCWSTR(name.as_ptr()),
                None,
                Some(&raw mut kind),
                Some(bytes.as_mut_ptr()),
                Some(&raw mut len),
            );
        }
        let _ = RegCloseKey(h);
        bytes.truncate(len as usize);
        (r == ERROR_SUCCESS).then_some((kind, bytes))
    }
}

pub(super) fn there(key: &str) -> bool {
    open(key, KEY_READ).is_some_and(|h| unsafe {
        let _ = RegCloseKey(h);
        true
    })
}

pub(super) fn remove_value(key: &str, name: &str) {
    if let Some(h) = open(key, KEY_WRITE) {
        unsafe {
            let _ = RegDeleteValueW(h, PCWSTR(wide(name).as_ptr()));
            let _ = RegCloseKey(h);
        }
    }
}

pub(super) fn remove(key: &str) -> R<()> {
    let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(key).as_ptr())) };
    if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(fail(1, format!("registry {r:?}")))
    }
}

fn open(key: &str, access: REG_SAM_FLAGS) -> Option<HKEY> {
    let mut h = HKEY::default();
    let r = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(key).as_ptr()),
            None,
            access,
            &mut h,
        )
    };
    (r == ERROR_SUCCESS).then_some(h)
}
