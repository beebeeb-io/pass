//! The state of the account's plan, kept with the account: `pass.json` next to `account.json`. An address, a
//! state and a date (no key, no token). Another address on this device never reads it.

use std::path::Path;

use beebeeb_pass::access::PassAccess;
use serde::{Deserialize, Serialize};

use crate::keybag::{wipe_remove, write_atomic};

const FILE: &str = "pass.json";

/// The same address, without spaces around it and without case.
fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

#[derive(Serialize, Deserialize)]
struct Kept {
    email: String,
    #[serde(flatten)]
    access: PassAccess,
}

/// The state last known for `email` on this device. `None` when another address is kept here or there is none.
pub fn load(dir: &Path, email: &str) -> Option<PassAccess> {
    let kept: Kept = serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?;
    same(&kept.email, email).then_some(kept.access)
}

/// Remember the state for `email`; `None` erases what was kept, also for another address.
pub fn save(dir: &Path, email: &str, access: Option<&PassAccess>) {
    let Some(access) = access else {
        erase(dir);
        return;
    };
    let kept = Kept {
        email: email.to_string(),
        access: access.clone(),
    };
    if let Ok(json) = serde_json::to_vec(&kept) {
        let _ = write_atomic(&dir.join(FILE), &json);
    }
}

pub fn erase(dir: &Path) {
    let _ = wipe_remove(&dir.join(FILE));
}
