//! State of the local screens (po-08 stub; a later item fills it in).

#[derive(Default)]
pub struct LocalUi {
    pub file: Option<beebeeb_pass::local::LocalRootFile>,
}

use super::{Screen, State};

impl State {
    pub fn is_local(&self) -> bool {
        self.local.file.is_some()
    }

    /// "Get Beebeeb": open the pricing page in the browser.
    pub fn open_get_beebeeb(&mut self) {
        self.touch();
        open_url(super::GET_BEEBEEB_URL);
    }

    pub fn start_local(&mut self) {
        self.problem = None;
        self.screen = Screen::Local;
    }

    pub fn start_upgrade(&mut self) {
        self.problem = None;
        self.screen = Screen::Upgrade;
    }

    pub fn start_downgrade(&mut self) {
        self.problem = None;
        self.screen = Screen::Downgrade;
    }

    pub fn open_backups(&mut self) {
        self.problem = None;
        self.screen = Screen::Backups;
    }

    /// Show the recovery phrase of the local vault (the screen comes with the local-vault item).
    pub fn show_phrase(&mut self) {
        self.problem = None;
        self.screen = Screen::Local;
    }
}

/// Open an https URL in the default browser (`browsers.rs` only knows the extension store pages).
fn open_url(url: &str) {
    if !url.starts_with("https://")
        || url
            .chars()
            .any(|c| c.is_whitespace() || "\"^%<>|".contains(c))
    {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .raw_arg(format!("/c start \"\" \"{url}\""))
            .creation_flags(NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = url;
}
