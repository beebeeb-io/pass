//! Local-vault jobs (po-08 stubs; the local-vault item fills them in).
use std::path::Path;

use zeroize::Zeroizing;

use super::*;

pub fn create(
    _s: &Shared,
    _dir: &Path,
    _password: Zeroizing<String>,
    _want_hello: bool,
    _now_ms: i64,
) -> Result<Opened, Fail> {
    Err(Fail::Unavailable)
}

pub fn phrase_words(_s: &Shared, _dir: &Path) -> Result<Zeroizing<Vec<String>>, Fail> {
    Err(Fail::Unavailable)
}

pub fn mark_phrase_saved(_s: &Shared, _dir: &Path) -> Result<(), Fail> {
    Err(Fail::Unavailable)
}

pub fn recover(
    _s: &Shared,
    _dir: &Path,
    _phrase: &str,
    _new_password: Zeroizing<String>,
) -> Result<Opened, Fail> {
    Err(Fail::Unavailable)
}
