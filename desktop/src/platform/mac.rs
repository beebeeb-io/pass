use std::path::PathBuf;

use super::env_path;

pub const UNLOCK_NAME: &str = "Touch ID";
pub const OS_NAME: &str = "macOS";
pub const DEVICE_NAME: &str = "this Mac";
pub const PRIMARY_MODIFIER: &str = "Cmd";
pub const QUICK_SHORTCUT: &str = "cmd+shift+\\";

/// `~/Library/Application Support/Beebeeb Pass`.
pub fn data_dir() -> PathBuf {
    env_path("HOME")
        .map(|h| h.join("Library").join("Application Support"))
        .unwrap_or_else(std::env::temp_dir)
        .join("Beebeeb Pass")
}

pub fn local_offset_secs(at_ms: i64) -> i64 {
    super::unix_offset_secs(at_ms)
}
