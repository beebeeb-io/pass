//! The data area of the window state: generator modes, the import password and the export form.

#[allow(unused_imports)]
use super::*;
use beebeeb_pass::generator::{GeneratorError, PassphraseOptions, generate_pin, pin_entropy_bits};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenMode {
    Password,
    Passphrase,
    Pin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportKind {
    /// The encrypted Pass file: everything, protected by a file password.
    Encrypted,
    /// Plain CSV: logins only, readable by anyone; needs the account password again.
    Csv,
}

pub struct DataState {
    pub gen_mode: GenMode,
    pub phrase: PassphraseOptions,
    pub pin_len: usize,
    /// The generated value was just copied (the button says so until the next one).
    pub gen_copied: bool,
    /// Password of a protected import file (KeePass database, Beebeeb export).
    pub import_password: TextEdit,
    pub export_kind: ExportKind,
    pub export_path: TextEdit,
    pub file_password: TextEdit,
    pub account_password: TextEdit,
    /// Under the account password: why the key entry was not exported.
    pub account_problem: Option<String>,
    pub export_note: Option<String>,
    /// Attachments the last export could not fetch (the sheet names them).
    pub missing: Vec<String>,
}

impl Default for DataState {
    fn default() -> Self {
        Self {
            gen_mode: GenMode::Password,
            phrase: PassphraseOptions::default(),
            pin_len: 6,
            gen_copied: false,
            import_password: TextEdit::default(),
            export_kind: ExportKind::Encrypted,
            export_path: TextEdit::default(),
            file_password: TextEdit::default().secure(),
            account_password: TextEdit::default().secure(),
            account_problem: None,
            export_note: None,
            missing: Vec::new(),
        }
    }
}

impl DataState {
    /// On lock: every password typed here goes.
    pub fn wipe(&mut self) {
        self.gen_copied = false;
        self.import_password.clear();
        self.file_password.clear();
        self.account_password.clear();
        self.account_problem = None;
        self.export_note = None;
        self.missing.clear();
    }
}

/// One generated secret for `mode` and its entropy in bits.
pub fn make(
    mode: GenMode,
    pw: &GeneratorOptions,
    phrase: &PassphraseOptions,
    pin_len: usize,
) -> (Result<String, GeneratorError>, Result<f64, GeneratorError>) {
    match mode {
        GenMode::Password => (pw.generate(), pw.entropy_bits()),
        GenMode::Passphrase => (phrase.generate(), phrase.entropy_bits()),
        GenMode::Pin => (generate_pin(pin_len), pin_entropy_bits(pin_len)),
    }
}

impl State {
    // -- export --------------------------------------------------------------------------------------------

    pub fn open_export(&mut self) {
        self.touch();
        // The page shows the note as the result of an export.
        self.drop_note();
        self.lock_ui.show_file_password = false;
        self.data.export_note = None;
        self.data.account_problem = None;
        self.data.account_password.clear();
        self.data.missing.clear();
        self.screen = Screen::Export;
    }

    /// Switch between the two files. What was typed to confirm one does not carry over to the other.
    pub fn set_export_kind(&mut self, kind: ExportKind) {
        self.touch();
        self.drop_note();
        self.data.export_kind = kind;
        self.data.export_note = None;
        self.data.account_problem = None;
        self.data.account_password.clear();
    }

    pub fn close_export(&mut self) {
        self.touch();
        self.data.wipe();
        self.lock_ui.show_file_password = false;
        self.screen = Screen::Vault;
    }

    /// The system save dialog, with the name the export has now. Cancel or an error changes nothing.
    pub fn browse_export(&mut self, tx: &mut rune::Tx) {
        self.touch();
        let name = if self.data.export_kind == ExportKind::Csv {
            "beebeeb-pass.csv"
        } else {
            "beebeeb-pass.bbpass"
        };
        let options = rune::FileDialogOptions {
            title: "Save the export".into(),
            file_name: Some(name.into()),
            ..Default::default()
        };
        tx.save_file(options, |s: &mut State, result, _tx| {
            let Ok(Some(path)) = result else {
                return;
            };
            s.touch();
            s.data
                .export_path
                .replace_text(path.to_string_lossy().into_owned());
        });
    }

    /// The encrypted export asks the account (or vault) password when the vault holds the key entry, and in the
    /// offline state always: the server opens reads with it first.
    pub fn export_asks_password(&self) -> bool {
        self.data.export_kind == ExportKind::Encrypted
            && (self.plan_offline()
                || self.open.as_ref().is_some_and(|o| {
                    o.items
                        .iter()
                        .any(|(_, i)| beebeeb_pass::entry_guard::is_protected(i))
                }))
    }

    /// The sheet that names the files an export could not fetch is closed.
    pub fn export_missing_ok(&mut self) {
        self.data.missing.clear();
    }

    /// Write the export for the open vault to the chosen file, on a worker.
    pub fn run_export(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        // The result of the export before this one.
        self.drop_note();
        let path = self
            .data
            .export_path
            .text
            .trim()
            .trim_matches('"')
            .to_string();
        let kind = self.data.export_kind;
        let secret = match kind {
            ExportKind::Encrypted => self.data.file_password.text.clone(),
            ExportKind::Csv => self.data.account_password.text.clone(),
        };
        if path.is_empty() {
            self.data.export_note = Some("Choose where to save the file.".into());
            return;
        }
        if secret.is_empty() && !(self.is_local() && kind == ExportKind::Csv) {
            self.data.export_note = Some(
                match kind {
                    ExportKind::Encrypted => "Choose a password for the file.",
                    ExportKind::Csv => "Enter your Beebeeb password to confirm.",
                }
                .into(),
            );
            return;
        }
        // Before the account password is taken: a refusal must not ask for that one again.
        if kind == ExportKind::Encrypted
            && beebeeb_pass::export::check_file_password(&secret).is_err()
        {
            self.data.export_note = Some(
                "That file password is too easy to guess. Use a longer one, such as four unrelated words."
                    .into(),
            );
            return;
        }
        // Read above: a password given for the CSV file must not stay to confirm the encrypted one.
        if kind == ExportKind::Csv {
            self.data.account_password.clear();
        }
        let account = if self.export_asks_password() {
            if self.data.account_password.text.is_empty() {
                self.data.account_problem = Some(
                    if self.is_local() {
                        "Enter your vault password."
                    } else {
                        "Enter your account password."
                    }
                    .into(),
                );
                return;
            }
            let password = Zeroizing::new(self.data.account_password.text.clone());
            self.data.account_password.clear();
            Some(password)
        } else {
            None
        };
        self.data.account_problem = None;
        self.data.missing.clear();
        let Some(vault) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let bag = self.keybag.clone();
        self.data.export_note = Some("Exporting…".into());
        self.spawn(move || {
            let done = flow::export(
                &session,
                &dir,
                vault,
                kind,
                &secret,
                std::path::Path::new(&path),
                bag.as_ref(),
                account,
            );
            Done::Apply(Box::new(move |s: &mut State| {
                if let Some(words) = done.refused {
                    s.data.export_note = None;
                    s.data.account_problem = Some(words);
                    return;
                }
                s.data.export_note = None;
                s.data.missing = done.missing;
                s.changed(done.vault, Some(done.note), None, false);
            }))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::generator::{MAX_PIN, MAX_WORDS, MIN_PIN, MIN_WORDS};

    #[test]
    fn each_mode_makes_its_kind_of_secret() {
        let (pw, ph) = (GeneratorOptions::default(), PassphraseOptions::default());
        let (p, b) = make(GenMode::Password, &pw, &ph, 6);
        assert_eq!(p.unwrap().chars().count(), pw.length);
        assert!(b.unwrap() > 60.0);
        let (p, b) = make(GenMode::Passphrase, &pw, &ph, 6);
        assert_eq!(p.unwrap().split('-').count(), ph.words);
        assert!(b.unwrap() > 60.0);
        let (p, b) = make(GenMode::Pin, &pw, &ph, 6);
        let p = p.unwrap();
        assert!(p.len() == 6 && p.chars().all(|c| c.is_ascii_digit()));
        assert!((b.unwrap() - 19.93).abs() < 0.1);
        assert!(make(GenMode::Pin, &pw, &ph, MAX_PIN + 1).0.is_err());
        assert!(make(GenMode::Pin, &pw, &ph, MIN_PIN - 1).1.is_err());
        assert!((MIN_WORDS..=MAX_WORDS).contains(&ph.words));
    }
}
