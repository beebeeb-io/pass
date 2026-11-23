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
