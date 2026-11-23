//! The settings area of the window state: the preferences that outlive a session (theme, how long a copied
//! secret stays on the clipboard), kept as a small plain file next to the keybag. No secret goes in it.

#[allow(unused_imports)]
use super::*;

use std::sync::atomic::{AtomicU64, Ordering};

/// Seconds a copied secret stays on the clipboard; the choices the settings row cycles through.
pub const CLIP_CHOICES: [u64; 4] = [15, 30, 60, 120];

static CLIP_SECS: AtomicU64 = AtomicU64::new(CLIPBOARD_SECS);

pub(super) fn set_clip_secs(secs: u64) {
    CLIP_SECS.store(secs, Ordering::Relaxed);
}

/// What `copy_secret` uses right now.
pub fn clip_secs() -> u64 {
    CLIP_SECS.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub fn name(self) -> &'static str {
        match self {
            ThemePref::System => "Match system",
            ThemePref::Light => "Light",
            ThemePref::Dark => "Dark",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ThemePref::System => ThemePref::Light,
            ThemePref::Light => ThemePref::Dark,
            ThemePref::Dark => ThemePref::System,
        }
    }

    /// Dark or light, given what the system says.
    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            ThemePref::System => system_dark,
            ThemePref::Light => false,
            ThemePref::Dark => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    pub theme: ThemePref,
    pub clip_secs: u64,
    /// The browser-extension offer was answered (Install or Not now) on this PC; it never comes back.
    #[serde(default)]
    pub ext_offer_done: bool,
    /// When the last backup of the offline vault was made, in ms; none yet. The backup screens set it.
    #[serde(default)]
    pub last_backup_ms: Option<i64>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            theme: ThemePref::System,
            clip_secs: CLIPBOARD_SECS,
            ext_offer_done: false,
            last_backup_ms: None,
        }
    }
}

const FILE: &str = "prefs.json";

impl Prefs {
    /// Missing or unreadable file: the defaults. A clipboard time outside the choices is snapped to the default.
    pub fn load(dir: &std::path::Path) -> Self {
        let mut p: Prefs = std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if !CLIP_CHOICES.contains(&p.clip_secs) {
            p.clip_secs = CLIPBOARD_SECS;
        }
        p
    }

    pub fn save(&self, dir: &std::path::Path) {
        if let Ok(json) = serde_json::to_string(self) {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join(FILE), json);
        }
    }

    pub fn next_clip(&self) -> u64 {
        let i = CLIP_CHOICES
            .iter()
            .position(|&c| c == self.clip_secs)
            .unwrap_or(0);
        CLIP_CHOICES[(i + 1) % CLIP_CHOICES.len()]
    }
}

/// A row of the vault card on the General page, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultRow {
    Phrase,
    Backups,
    TurnOnSync,
    GoOffline,
}

impl VaultRow {
    pub fn key(self) -> &'static str {
        match self {
            VaultRow::Phrase => "set-phrase-row",
            VaultRow::Backups => "set-backups-row",
            VaultRow::TurnOnSync => "set-sync-row",
            VaultRow::GoOffline => "set-offline-row",
        }
    }
}

/// Which rows the vault card has: the offline vault's own, or the account's "Go offline".
pub fn vault_rows(local: bool) -> Vec<VaultRow> {
    if local {
        vec![VaultRow::Phrase, VaultRow::Backups, VaultRow::TurnOnSync]
    } else {
        vec![VaultRow::GoOffline]
    }
}

/// Items an offline vault holds before the missing backup is worth a nudge.
pub const BACKUP_NUDGE_ITEMS: usize = 10;

/// "No backup yet" under the Backups row: 10 or more items and no backup made.
pub fn backup_note(items: usize, last_backup_ms: Option<i64>) -> Option<&'static str> {
    (items >= BACKUP_NUDGE_ITEMS && last_backup_ms.is_none()).then_some("No backup yet")
}

pub fn clip_words(secs: u64) -> String {
    if secs < 60 {
        format!("After {secs} seconds")
    } else {
        format!("After {} min", secs / 60)
    }
}

pub fn lock_words(secs: Option<f64>) -> String {
    match secs {
        Some(s) if s < 120.0 => "After 1 minute".to_string(),
        Some(s) => format!("After {} minutes", (s / 60.0).round()),
        None => "Never".to_string(),
    }
}

impl State {
    pub fn dark(&self, system_dark: bool) -> bool {
        self.acct.prefs.theme.dark(system_dark)
    }

    pub fn cycle_theme(&mut self) {
        self.touch();
        self.acct.prefs.theme = self.acct.prefs.theme.next();
        self.acct.prefs.save(&self.dir);
    }

    pub fn cycle_clipboard(&mut self) {
        self.touch();
        self.acct.prefs.clip_secs = self.acct.prefs.next_clip();
        set_clip_secs(self.acct.prefs.clip_secs);
        self.acct.prefs.save(&self.dir);
    }

    /// After the first vault open on this PC: go to the extension offer when it applies (not asked yet, a default
    /// browser with a store page and without the extension). Only reached from a successful open, so an account
    /// without Pass never gets here.
    pub(super) fn offer_extension(&mut self) {
        if self.acct.prefs.ext_offer_done {
            return;
        }
        if let Some(b) = (self.ext_probe)() {
            self.ext_browser = Some(b);
            self.screen = Screen::ExtOffer;
        }
    }

    fn finish_ext_offer(&mut self) {
        self.acct.prefs.ext_offer_done = true;
        self.acct.prefs.save(&self.dir);
        self.ext_browser = None;
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// "Install": the store page opens in that browser, and the offer is done.
    pub fn ext_install(&mut self) {
        if let Some(b) = self.ext_browser {
            crate::browsers::open_store(b);
        }
        self.finish_ext_offer();
    }

    /// "Not now": the offer is done, the vault shows.
    pub fn ext_not_now(&mut self) {
        self.finish_ext_offer();
    }

    /// The Settings link: open the store page in `b`.
    pub fn ext_open_store(&mut self, b: crate::browsers::Browser) {
        self.touch();
        crate::browsers::open_store(b);
    }

    /// Data area rows: where each one goes.
    pub fn data_import(&mut self) {
        self.screen = Screen::Vault;
        self.open_import();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip_and_bad_files_fall_back() {
        let dir = std::env::temp_dir().join(format!("bbpass-prefs-{}", Uuid::new_v4()));
        assert_eq!(Prefs::load(&dir), Prefs::default());
        let p = Prefs {
            theme: ThemePref::Dark,
            clip_secs: 60,
            ext_offer_done: true,
            last_backup_ms: Some(5),
        };
        p.save(&dir);
        assert_eq!(Prefs::load(&dir), p);
        std::fs::write(dir.join(FILE), r#"{"theme":"Dark","clip_secs":7}"#).unwrap();
        assert_eq!(
            Prefs::load(&dir).clip_secs,
            CLIPBOARD_SECS,
            "an odd clipboard time snaps to the default"
        );
        std::fs::write(dir.join(FILE), "not json").unwrap();
        assert_eq!(Prefs::load(&dir), Prefs::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn theme_and_clipboard_cycle_through_their_choices() {
        let mut t = ThemePref::System;
        let seen: Vec<_> = (0..3)
            .map(|_| {
                t = t.next();
                t
            })
            .collect();
        assert_eq!(seen, [ThemePref::Light, ThemePref::Dark, ThemePref::System]);
        assert!(
            ThemePref::Dark.dark(false)
                && !ThemePref::Light.dark(true)
                && ThemePref::System.dark(true)
        );
        let mut p = Prefs::default();
        for _ in 0..CLIP_CHOICES.len() {
            p.clip_secs = p.next_clip();
        }
        assert_eq!(p.clip_secs, CLIPBOARD_SECS);
    }

    #[test]
    fn settings_rows_per_mode() {
        let keys = |local| -> Vec<_> { vault_rows(local).into_iter().map(VaultRow::key).collect() };
        assert_eq!(
            keys(true),
            ["set-phrase-row", "set-backups-row", "set-sync-row"]
        );
        assert_eq!(keys(false), ["set-offline-row"]);
        assert_eq!(backup_note(10, None), Some("No backup yet"));
        assert_eq!(backup_note(9, None), None);
        assert_eq!(backup_note(50, Some(1)), None);
    }

    #[test]
    fn the_words_for_a_time() {
        assert_eq!(lock_words(Some(60.0)), "After 1 minute");
        assert_eq!(lock_words(Some(900.0)), "After 15 minutes");
        assert_eq!(lock_words(None), "Never");
        assert_eq!(clip_words(30), "After 30 seconds");
        assert_eq!(clip_words(120), "After 2 min");
    }
}
