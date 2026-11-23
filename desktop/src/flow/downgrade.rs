//! Account to local downgrade jobs (po-08 stubs).
use std::path::Path;

use beebeeb_pass::downgrade::DowngradePlan;
use beebeeb_pass::upgrade::Progress;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::*;

pub fn plan(_s: &Shared) -> Result<DowngradePlan, Fail> {
    Err(Fail::Unavailable)
}

pub fn run(
    _s: &Shared,
    _dir: &Path,
    _password: Zeroizing<String>,
    _vaults: &[Uuid],
    _progress: &mut dyn FnMut(Progress),
) -> Result<Opened, Fail> {
    Err(Fail::Unavailable)
}
