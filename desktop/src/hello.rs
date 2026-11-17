//! Windows Hello as the unlock shortcut. Behind `cfg(windows)` this is where the WinRT prompt goes (Drive's
//! `shell/platform/windows_hello.rs` is the model); this scaffold answers "not available" everywhere, so the
//! password is always the way in and nothing pretends a biometric check happened.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable,
}

#[cfg(windows)]
pub fn availability() -> Availability {
    // TODO(pass-desktop): ask `KeyCredentialManager::IsSupportedAsync` through the `windows` crate.
    Availability::Unavailable
}

#[cfg(not(windows))]
pub fn availability() -> Availability {
    Availability::Unavailable
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_stub_never_claims_hello() {
        assert_eq!(super::availability(), super::Availability::Unavailable);
    }
}
