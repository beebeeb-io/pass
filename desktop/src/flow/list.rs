//! The list jobs.

#[allow(unused_imports)]
use super::*;

/// Retry the server from an offline copy.
pub fn resync(s: &Shared, dir: &Path) -> Result<OpenVault, Fail> {
    let mut sess = lock(s);
    let (vault, snap) = sess.load_online().map_err(|e| fail(&e))?;
    let _ = snap.save(dir);
    Ok(vault)
}
