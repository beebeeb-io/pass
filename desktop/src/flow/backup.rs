//! Backup jobs (po-08 stubs).
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::*;
use crate::app::settings::Prefs;

/// What opens a backup being restored.
pub enum Secret {
    Password(Zeroizing<String>),
    Phrase(Zeroizing<String>),
}

pub fn write_now(_s: &Shared, _dir: &Path, _folder: &Path, _now_ms: i64) -> Result<PathBuf, Fail> {
    Err(Fail::Unavailable)
}

pub fn due(_prefs: &Prefs, _now_ms: i64, _changes: usize) -> bool {
    false
}

pub fn restore(_dir: &Path, _file: &Path, _secret: Secret) -> Result<Opened, Fail> {
    Err(Fail::Unavailable)
}
