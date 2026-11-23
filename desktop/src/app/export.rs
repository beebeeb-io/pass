//! The data area of the window state: generator modes, the import password and the export form.

#[allow(unused_imports)]
use super::*;
use beebeeb_pass::generator::{generate_pin, pin_entropy_bits, GeneratorError, PassphraseOptions};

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
    pub export_note: Option<String>,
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
            file_password: TextEdit::default(),
            account_password: TextEdit::default(),
            export_note: None,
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
        self.export_note = None;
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
        self.data.export_note = None;
        self.screen = Screen::Export;
    }

    pub fn close_export(&mut self) {
        self.touch();
        self.data.wipe();
        self.screen = Screen::Vault;
    }

    pub fn browse_export(&mut self) {
        self.touch();
        let name = if self.data.export_kind == ExportKind::Csv {
            "beebeeb-pass.csv"
        } else {
            "beebeeb-pass.bbpass"
        };
        if let Some(p) = importer::pick_file(true, name) {
            self.data.export_path.replace_text(p);
        }
    }

    /// Write the export for the open vault to the chosen file, on a worker.
    pub fn run_export(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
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
        let Some(vault) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.data.export_note = Some("Exporting…".into());
        self.spawn(move || {
            let done = flow::export(
                &session,
                &dir,
                vault,
                kind,
                &secret,
                std::path::Path::new(&path),
            );
            Done::Changed {
                result: done.vault,
                note: Some(done.note),
                select: None,
                saved: false,
            }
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
