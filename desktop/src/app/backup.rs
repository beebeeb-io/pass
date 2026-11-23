//! State of the backup screens: back up now, the folder, and restore from the Welcome screen.

use std::cell::RefCell;
use std::path::PathBuf;

use beebeeb_pass::backup::BackupInfo;
use rune::TextEdit;
use zeroize::Zeroizing;

use super::*;
use crate::flow::backup::{BackupPrefs, Secret};

pub struct BackupUi {
    /// Empty means the saved (or default) folder.
    pub folder: TextEdit,
    /// The backup file being restored.
    pub file: TextEdit,
    pub info: Option<BackupInfo>,
    pub use_phrase: bool,
    pub password: TextEdit,
    pub phrase: TextEdit,
    /// A line under the buttons ("Backed up to …").
    pub note: Option<String>,
    prefs: RefCell<Option<BackupPrefs>>,
}

impl Default for BackupUi {
    fn default() -> Self {
        Self {
            folder: TextEdit::default(),
            file: TextEdit::default(),
            info: None,
            use_phrase: false,
            password: TextEdit::default().secure(),
            phrase: TextEdit::default(),
            note: None,
            prefs: RefCell::new(None),
        }
    }
}

impl BackupUi {
    /// `local/backup-prefs.json`, read once and again after a backup.
    pub fn prefs(&self, dir: &std::path::Path) -> BackupPrefs {
        self.prefs
            .borrow_mut()
            .get_or_insert_with(|| BackupPrefs::load(dir))
            .clone()
    }

    pub(super) fn forget_prefs(&self) {
        *self.prefs.borrow_mut() = None;
    }

    fn reset_restore(&mut self) {
        self.file.clear();
        self.info = None;
        self.use_phrase = false;
        self.password.clear();
        self.phrase.clear();
        self.note = None;
    }

    /// The folder typed, else the saved one, else the default.
    pub fn folder_path(&self, dir: &std::path::Path) -> PathBuf {
        let typed = self.folder.text.trim().trim_matches('"');
        if typed.is_empty() {
            self.prefs(dir).folder_or_default()
        } else {
            PathBuf::from(typed)
        }
    }
}

/// Words for a failed restore.
pub fn restore_words(f: &Fail) -> &'static str {
    match f {
        Fail::Failed => {
            "That isn't a Beebeeb Pass backup, or the file is damaged. Nothing was restored."
        }
        Fail::Disk => "Beebeeb couldn't read that file or write the vault. Nothing was restored.",
        other => other.words(),
    }
}

/// The macOS folder panel; `None` when cancelled or elsewhere (the path field still works).
fn pick_folder() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
        let panel = NSOpenPanel::openPanel(MainThreadMarker::new()?);
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setCanCreateDirectories(true);
        panel.setAllowsMultipleSelection(false);
        let url = (panel.runModal() == NSModalResponseOK)
            .then(|| panel.URL())
            .flatten()?;
        url.path().map(|p| p.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    None
}

impl State {
    /// "Open a backup" on Welcome.
    pub fn start_restore(&mut self) {
        self.problem = None;
        self.backup.reset_restore();
        self.screen = Screen::Backups;
    }

    pub fn backup_back(&mut self) {
        self.backup.reset_restore();
        if self.is_local() {
            self.local_finish();
        } else {
            self.go_welcome();
        }
    }

    pub fn browse_backup_folder(&mut self) {
        self.touch();
        if let Some(p) = pick_folder() {
            self.backup.folder.replace_text(p);
        }
    }

    /// "Back up now": the file is ciphertext, so it needs only the data folder, not an open vault.
    pub fn backup_now(&mut self) {
        if self.busy || !self.is_local() {
            return;
        }
        self.touch();
        self.problem = None;
        self.backup.note = None;
        let folder = self.backup.folder_path(&self.dir);
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let at = now_ms();
        let typed = !self.backup.folder.text.trim().is_empty();
        self.spawn(move || {
            let result = flow::backup::write_now(&session, &dir, &folder, at);
            if typed && result.is_ok() {
                let mut p = BackupPrefs::load(&dir);
                p.folder = Some(folder.to_string_lossy().into_owned());
                p.save(&dir);
            }
            Done::Apply(Box::new(move |s: &mut State| {
                s.backup.forget_prefs();
                match result {
                    Ok(path) => {
                        s.backed_up(at);
                        s.backup.note = Some(format!("Backed up to {}", path.display()));
                    }
                    Err(f) => s.problem = Some(restore_words(&f)),
                }
            }))
        });
    }

    /// Remember the time where the settings row reads it.
    fn backed_up(&mut self, at: i64) {
        self.acct.prefs.last_backup_ms = Some(at);
        self.acct.prefs.save(&self.dir);
    }

    /// On lock, with the vault still open: back up when a day passed (or 25 changes), without waiting.
    pub fn backup_if_due(&mut self) {
        let Some(open) = self.open.as_ref().filter(|_| self.is_local()) else {
            return;
        };
        let prefs = self.backup.prefs(&self.dir);
        let changes = open
            .items
            .iter()
            .filter(|(_, i)| prefs.last_ms.is_none_or(|t| i.updated > t))
            .count();
        let at = now_ms();
        if !flow::backup::due(&prefs, at, changes) {
            return;
        }
        let (session, dir, folder) = (
            self.session.clone(),
            self.dir.clone(),
            prefs.folder_or_default(),
        );
        let (inbox, waker) = (self.inbox.clone(), self.waker.clone());
        let _ = rune::task::spawn("pass-backup", move || {
            if flow::backup::write_now(&session, &dir, &folder, at).is_err() {
                return;
            }
            let done = Done::Quiet(Box::new(move |s: &mut State| {
                s.backup.forget_prefs();
                s.backed_up(at);
            }));
            inbox
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(done);
            if let Some(w) = waker {
                w();
            }
        });
    }

    // -- restore -------------------------------------------------------------------------------------------

    pub fn browse_backup_file(&mut self) {
        self.touch();
        if let Some(p) = importer::pick_file(false, "") {
            self.backup.file.replace_text(p);
            self.peek_backup();
        }
    }

    fn backup_file(&self) -> PathBuf {
        PathBuf::from(self.backup.file.text.trim().trim_matches('"'))
    }

    /// Show what the chosen file holds.
    pub fn peek_backup(&mut self) {
        self.problem = None;
        self.backup.info = None;
        if self.backup.file.text.trim().is_empty() {
            return;
        }
        match flow::backup::peek(&self.backup_file()) {
            Ok(info) => self.backup.info = Some(info),
            Err(f) => self.problem = Some(restore_words(&f)),
        }
    }

    pub fn toggle_backup_phrase(&mut self) {
        self.backup.use_phrase = !self.backup.use_phrase;
        self.backup.password.clear();
        self.backup.phrase.clear();
        self.problem = None;
    }

    pub fn restore_backup(&mut self) {
        if self.busy || self.backup.info.is_none() {
            return;
        }
        if crate::local::has_local(&self.dir) {
            self.problem = Some(
                "This computer already has an offline vault. A backup can only be restored into an empty Pass.",
            );
            return;
        }
        let typed = if self.backup.use_phrase {
            &mut self.backup.phrase
        } else {
            &mut self.backup.password
        };
        let text = Zeroizing::new(typed.text.clone());
        if text.trim().is_empty() {
            self.problem = Some(if self.backup.use_phrase {
                "Enter the 12 words of your recovery phrase."
            } else {
                "Enter your vault password."
            });
            return;
        }
        let secret = if self.backup.use_phrase {
            Secret::Phrase(text)
        } else {
            Secret::Password(text)
        };
        self.problem = None;
        let (file, dir) = (self.backup_file(), self.dir.clone());
        self.spawn(move || {
            let result = flow::backup::restore(&dir, &file, secret);
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(root) => {
                    s.backup.reset_restore();
                    s.backup.forget_prefs();
                    s.local.file = Some(root);
                    s.lock_ui = LockUi::load(&s.dir);
                    if s.hello_ok {
                        s.lock_ui.step = Some(Step::Offer);
                    }
                    s.screen = Screen::Locked;
                }
                Err(f) => s.problem = Some(restore_words(&f)),
            }))
        });
    }
}
