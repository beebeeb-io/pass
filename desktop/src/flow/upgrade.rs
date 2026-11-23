//! Local to account upgrade jobs (po-08 stubs).
use std::path::Path;

use beebeeb_pass::upgrade::{DuplicateRule, Journal, Progress, Target, UpgradePlan, VerifyReport};
use zeroize::Zeroizing;

use super::*;

pub fn prove(_s: &Shared, _account_phrase: Option<&str>) -> Result<bool, Fail> {
    Err(Fail::Unavailable)
}

pub fn plan(_s: &Shared, _target: Option<&Target>) -> Result<UpgradePlan, Fail> {
    Err(Fail::Unavailable)
}

pub fn run(
    _s: &Shared,
    _dir: &Path,
    _target: Target,
    _rule: DuplicateRule,
    _progress: &mut dyn FnMut(Progress),
) -> Result<VerifyReport, Fail> {
    Err(Fail::Unavailable)
}

pub fn pending(_dir: &Path) -> Option<Journal> {
    None
}

pub fn finalize(
    _s: &Shared,
    _dir: &Path,
    _api: &str,
    _email: &str,
    _password: Zeroizing<String>,
    _want_hello: bool,
) -> Result<Opened, Fail> {
    Err(Fail::Unavailable)
}
