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

const AN_EXPORT: &str = "This is an export, not a backup. Open or make a vault first, then choose Import and pick this file. Nothing was restored.";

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

/// Words for a backup that could not be made.
fn backup_words(f: &Fail) -> &'static str {
    match f {
        Fail::Failed => "Beebeeb couldn't read your vault for the backup. No backup was made.",
        Fail::Disk => {
            "Beebeeb couldn't write to that folder. No backup was made. Choose another folder."
        }
        other => other.words(),
    }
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

    /// The system folder chooser; cancel or an error changes nothing.
    pub fn browse_backup_folder(&mut self, tx: &mut rune::Tx) {
        self.touch();
        let options = rune::FileDialogOptions {
            title: "Choose a folder".into(),
            ..Default::default()
        };
        tx.open_folder(options, |s: &mut State, result, _tx| {
            let Ok(Some(path)) = result else {
                return;
            };
            s.touch();
            s.backup
                .folder
                .replace_text(path.to_string_lossy().into_owned());
        });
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
                    Err(f) => s.problem = Some(backup_words(&f)),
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
        let written = prefs
            .last_ms
            .is_some_and(|t| flow::backup::written_since(&self.dir, t));
        let changes = changes.max(usize::from(written));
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

    /// The system file chooser for a backup; cancel or an error changes nothing.
    pub fn browse_backup_file(&mut self, tx: &mut rune::Tx) {
        self.touch();
        let options = rune::FileDialogOptions {
            title: "Choose a backup file".into(),
            ..Default::default()
        };
        tx.open_file(options, |s: &mut State, result, _tx| {
            let Ok(Some(path)) = result else {
                return;
            };
            s.touch();
            s.backup
                .file
                .replace_text(path.to_string_lossy().into_owned());
            s.peek_backup();
        });
    }

    fn backup_file(&self) -> PathBuf {
        PathBuf::from(self.backup.file.text.trim().trim_matches('"'))
    }

    /// Show what the chosen file holds.
    pub fn peek_backup(&mut self) {
        self.problem = None;
        self.backup.info = None;
        if self.backup.file.text.trim().is_empty() {
            self.problem = Some("Choose a backup file first.");
            return;
        }
        let file = self.backup_file();
        if flow::backup::is_export(&file) {
            self.problem = Some(AN_EXPORT);
            return;
        }
        match flow::backup::peek(&file) {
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
        // One that cannot be read is set aside by the restore.
        if crate::local::has_local(&self.dir) && !flow::local::unreadable(&self.dir) {
            self.problem = Some(crate::platform::by_device(
                "This Mac already has an offline vault. A backup can only be restored into an empty Pass.",
                "This PC already has an offline vault. A backup can only be restored into an empty Pass.",
            ));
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
                "Enter the 12 words of your master key."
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
        let session = self.session.clone();
        let generation = self.live_gen;
        self.spawn(move || {
            // Restored and open at once: the password or master key was just given.
            let result = flow::backup::restore(&dir, &file, secret)
                .map(|(file, root)| (file, flow::downgrade::reopen(&session, &dir, root)));
            Done::Apply(Box::new(move |s: &mut State| {
                let (file, opened) = match result {
                    Ok(r) => r,
                    Err(f) => {
                        s.problem = Some(restore_words(&f));
                        return;
                    }
                };
                s.backup.reset_restore();
                s.backup.forget_prefs();
                s.local.file = Some(file);
                s.lock_ui = LockUi::load(&s.dir);
                match opened {
                    _ if s.locked_since(generation) => s.stay_locked(),
                    Ok(o) => s.opened(o),
                    // It is restored; its password opens it from the lock screen.
                    Err(f) => {
                        s.screen = Screen::Locked;
                        s.problem = Some(f.words());
                    }
                }
            }))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fake::Server;

    const PW: &str = "correct horse battery staple 42!";

    fn settle(s: &mut State) {
        for _ in 0..1200 {
            s.drain();
            if !s.busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the worker never finished");
    }

    fn app(hello: bool) -> State {
        let dir = std::env::temp_dir().join(format!("bbpass-open-backup-{}", Uuid::new_v4()));
        let net = Net::new(Server::default());
        State::with(dir, net, "http://test/api".into(), hello)
    }

    #[test]
    fn opening_a_backup_ends_in_the_vault() {
        let mut from = app(false);
        from.test_make_local(PW);
        let out = from.dir.join("out");
        let file = flow::backup::write_now(&from.session, &from.dir, &out, 5_000).unwrap();
        let mut s = app(true);
        s.start_restore();
        s.backup
            .file
            .replace_text(file.to_string_lossy().into_owned());
        s.peek_backup();
        s.backup.password.replace_text(PW.to_string());
        s.restore_backup();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(s.is_local() && s.open.is_some() && s.lock_ui.step.is_none());
        for d in [&from.dir, &s.dir] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn an_export_is_sent_to_import() {
        let mut s = app(false);
        std::fs::create_dir_all(&s.dir).unwrap();
        let file = s.dir.join("vault.beebeeb");
        std::fs::write(&file, b"BEEBPASS and the rest").unwrap();
        s.start_restore();
        s.backup
            .file
            .replace_text(file.to_string_lossy().into_owned());
        s.peek_backup();
        assert_eq!(s.problem, Some(AN_EXPORT));
        assert!(s.backup.info.is_none());
        let _ = std::fs::remove_dir_all(&s.dir);
    }
}
