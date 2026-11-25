//! State of the offline-vault screens: create (master key first, then password, platform unlock, import) and show the master key.

use beebeeb_pass::local::{LocalCreate, LocalRoot, LocalRootFile};
use rune::TextEdit;
use zeroize::Zeroizing;

use super::*;

/// Where the person is on the `Screen::Local` card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalStep {
    Password,
    Platform,
    Phrase,
    Confirm,
    Import,
    /// "Show recovery phrase": the vault password again.
    Reveal,
    /// The words, after the password.
    Shown,
}

// Tests only, per test thread: what `platform_unlock_available` answers (None: ask the platform), so both drawings of the
// platform step can be pressed, and how often `open_unlock_settings` ran (a test never starts the system's settings app).
#[cfg(test)]
thread_local! {
    pub(crate) static TEST_UNLOCK_AVAILABLE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(crate) static TEST_SETTINGS_OPENED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The phrase reminder shows from this many items on while the phrase is not saved.
pub const PHRASE_REMINDER_ITEMS: usize = 10;

pub struct LocalUi {
    pub file: Option<LocalRootFile>,
    pub step: LocalStep,
    pub password: TextEdit,
    pub confirm: TextEdit,
    /// The password waits here while the platform unlock step is shown.
    pub(super) pending: Option<Zeroizing<String>>,
    /// The 12 words; zeroised when a step is left.
    pub words: Zeroizing<Vec<String>>,
    /// The three word positions (0-based) the confirm asks for.
    pub check_at: [usize; 3],
    pub check: [TextEdit; 3],
    /// A create in progress, master key first. None for a vault that already exists (downgrade) and the reveal.
    pub(crate) create: Option<LocalCreate>,
    /// The "I have saved my master key" box.
    pub saved_ack: bool,
    /// Which confirm fields did not match on the last try.
    pub wrong: [bool; 3],
    /// "Saved to …" after Save as file.
    pub save_note: Option<String>,
}

/// `YYYY-MM-DD` (UTC) of a time in milliseconds.
fn ymd(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

impl Default for LocalUi {
    fn default() -> Self {
        Self {
            file: None,
            step: LocalStep::Password,
            password: TextEdit::default().secure(),
            confirm: TextEdit::default().secure(),
            pending: None,
            words: Zeroizing::new(Vec::new()),
            check_at: [0, 1, 2],
            check: Default::default(),
            create: None,
            saved_ack: false,
            wrong: [false; 3],
            save_note: None,
        }
    }
}

impl LocalUi {
    /// True from 10 items on while the phrase is not saved.
    pub fn phrase_reminder_due(&self, items: usize) -> bool {
        items >= PHRASE_REMINDER_ITEMS && self.file.as_ref().is_some_and(|f| !f.phrase_saved)
    }

    fn clear_words(&mut self) {
        self.words = Zeroizing::new(Vec::new());
        for c in &mut self.check {
            c.clear();
        }
    }

    pub(super) fn reset(&mut self, step: LocalStep) {
        self.clear_words();
        self.pending = None;
        self.create = None;
        self.saved_ack = false;
        self.wrong = [false; 3];
        self.save_note = None;
        self.password.clear();
        self.confirm.clear();
        self.step = step;
    }

    /// The password gate: long enough, and typed twice the same.
    pub fn password_ok(&self) -> bool {
        LocalRoot::password_check(&self.password.text).meets_minimum
            && self.password.text == self.confirm.text
    }

    /// Three distinct positions out of 12, in order.
    fn pick_positions() -> [usize; 3] {
        let b = *Uuid::new_v4().as_bytes();
        let mut at = Vec::new();
        for x in b {
            let n = usize::from(x) % 12;
            if !at.contains(&n) {
                at.push(n);
            }
            if at.len() == 3 {
                break;
            }
        }
        for n in 0..12 {
            if at.len() == 3 {
                break;
            }
            if !at.contains(&n) {
                at.push(n);
            }
        }
        at.sort_unstable();
        [at[0], at[1], at[2]]
    }
}

impl State {
    pub fn is_local(&self) -> bool {
        self.local.file.is_some()
    }

    /// "Get Beebeeb": open the pricing page in the browser.
    pub fn open_get_beebeeb(&mut self) {
        self.touch();
        open_url(super::GET_BEEBEEB_URL);
    }

    /// The one call into `remove_from_device`: checks the 12 words, then deletes this vault's local files.
    /// Wrong words leave everything as it was.
    pub(super) fn remove_local_files(
        &self,
        words: &str,
    ) -> Result<(), beebeeb_pass::error::PassError> {
        let Some(file) = self.local.file.as_ref() else {
            return Err(beebeeb_pass::error::PassError::Auth("wrong_words".into()));
        };
        crate::net::block_on(LocalRoot::remove_from_device(
            file,
            words,
            &crate::local::FsBackend::new(&self.dir),
        ))
    }

    pub fn go_welcome(&mut self) {
        self.problem = None;
        self.local.reset(LocalStep::Password);
        self.screen = Screen::Welcome;
    }

    /// "Use offline": the create steps, master key first: the 12 words exist before any password does.
    pub fn start_local(&mut self) {
        self.problem = None;
        self.begin_master_key(LocalStep::Phrase);
    }

    /// A fresh `LocalCreate` and its words on the first step; on failure the card stays where it was.
    fn begin_master_key(&mut self, step: LocalStep) {
        self.local.reset(step);
        match LocalCreate::begin() {
            Ok(c) => {
                self.local.words =
                    Zeroizing::new(c.words().iter().map(|w| w.to_string()).collect());
                self.local.create = Some(c);
                self.screen = Screen::Local;
            }
            Err(_) => {
                self.local.reset(LocalStep::Password);
                self.problem = Some(Fail::Failed.words());
            }
        }
    }

    /// The master key step: the box for "I have saved it".
    pub fn local_toggle_saved(&mut self) {
        self.local.saved_ack = !self.local.saved_ack;
    }

    /// Save as file: the words as a plain text file in the Downloads folder.
    pub fn local_save_key(&mut self) {
        self.local_save_key_in(&flow::downloads_dir());
    }

    /// The file is a secret: a name of its own (store id and date, never over an earlier file), mode 0600 on Unix,
    /// written through `write_atomic`.
    pub(crate) fn local_save_key_in(&mut self, dir: &std::path::Path) {
        let id = self
            .local
            .file
            .as_ref()
            .map(|f| f.store_id)
            .unwrap_or_else(Uuid::new_v4);
        let id = id.simple().to_string();
        let base = format!("beebeeb-master-key-{}-{}", &id[..8], ymd(now_ms()));
        let body = format!(
            "Beebeeb master key\n\nThis is a secret file. Anyone with these 12 words and your vault files can open your vault. Keep it private.\n\n{}\n",
            self.local.words.join(" ")
        );
        let mut path = dir.join(format!("{base}.txt"));
        let mut n = 1;
        while path.exists() {
            n += 1;
            path = dir.join(format!("{base}-{n}.txt"));
        }
        self.local.save_note = Some(match crate::keybag::write_atomic(&path, body.as_bytes()) {
            Ok(()) => format!(
                "Saved to {}. This file is a secret: keep it private.",
                path.display()
            ),
            Err(_) => "Couldn't save the file. Write the words on paper instead.".to_string(),
        });
    }

    /// Back from the platform step to the password.
    pub fn local_back_to_password(&mut self) {
        self.problem = None;
        self.local.pending = None;
        self.local.step = LocalStep::Password;
    }

    /// "Open System Settings" on the unavailable platform step.
    pub fn open_unlock_settings(&mut self) {
        self.touch();
        #[cfg(test)]
        TEST_SETTINGS_OPENED.with(|n| n.set(n.get() + 1));
        #[cfg(all(windows, not(test)))]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("cmd")
                .raw_arg("/c start ms-settings:signinoptions")
                .creation_flags(0x0800_0000)
                .spawn();
        }
        #[cfg(all(target_os = "macos", not(test)))]
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security")
            .spawn();
    }

    /// Test helper: the whole create journey, master key first, without the platform unlock. Ends on the import step
    /// with the vault open; returns the 12 words.
    #[cfg(test)]
    pub(crate) fn test_make_local(&mut self, password: &str) -> Vec<String> {
        self.start_local();
        let words: Vec<String> = self.local.words.iter().cloned().collect();
        self.local_toggle_saved();
        self.local_phrase_written();
        for i in 0..3 {
            let w = words[self.local.check_at[i]].clone();
            self.local.check[i].replace_text(w);
        }
        self.local_confirm();
        self.local.password.replace_text(password.to_string());
        self.local.confirm.replace_text(password.to_string());
        self.local_password_next();
        self.local_create(false);
        for _ in 0..1200 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            self.drain();
            if !self.busy {
                break;
            }
        }
        words
    }

    /// Whether the platform unlock can be offered on this PC.
    pub fn platform_unlock_available(&self) -> bool {
        #[cfg(test)]
        if let Some(answer) = TEST_UNLOCK_AVAILABLE.with(|a| a.get()) {
            return answer;
        }
        // Debug builds only: BB_FORCE_NO_UNLOCK=1 shows the "isn't available" state for the design check.
        if cfg!(debug_assertions) && std::env::var_os("BB_FORCE_NO_UNLOCK").is_some() {
            return false;
        }
        self.hello_ok && hello::availability() == hello::Availability::Available
    }

    /// Password step: Continue. The platform step comes next, available or not.
    pub fn local_password_next(&mut self) {
        if self.busy {
            return;
        }
        if !self.local.password_ok() {
            self.problem = Some("Choose a password that passes, and type it twice.");
            return;
        }
        self.problem = None;
        self.local.pending = Some(Zeroizing::new(self.local.password.text.clone()));
        self.local.step = LocalStep::Platform;
    }

    /// Platform step: "Use <platform unlock>" (true) or "Not now" (false). Seals the confirmed master key under the password.
    pub fn local_create(&mut self, want_hello: bool) {
        if self.busy {
            return;
        }
        let Some(password) = self.local.pending.clone() else {
            return;
        };
        let Some(create) = self.local.create.take() else {
            return;
        };
        self.problem = None;
        let session = self.session.clone();
        let dir = self.dir.clone();
        self.spawn(move || {
            let result = flow::local::create_master_first(
                &session,
                &dir,
                create,
                password,
                want_hello,
                now_ms(),
            )
            .and_then(|o| {
                let file = flow::local::load_file(&dir).ok_or((Fail::Disk, None))?;
                Ok((o, file))
            });
            Done::Apply(Box::new(move |s: &mut State| s.local_created(result)))
        });
    }

    fn local_created(
        &mut self,
        result: Result<(Opened, LocalRootFile), (Fail, Option<LocalCreate>)>,
    ) {
        match result {
            Ok((opened, file)) => {
                self.local.reset(LocalStep::Import);
                self.local.file = Some(file);
                self.opened(opened);
                // The vault is open behind the card; the card goes on with the import offer.
                self.screen = Screen::Local;
            }
            Err((f, Some(create))) => {
                self.local.create = Some(create);
                self.problem = Some(f.words());
            }
            Err((f, None)) => {
                // The words are spent: a fresh master key, from the first step.
                self.begin_master_key(LocalStep::Phrase);
                self.problem = Some(f.words());
            }
        }
    }

    /// Master key step: "I saved it, verify" asks for three of the words.
    pub fn local_phrase_written(&mut self) {
        if self.local.create.is_some() && !self.local.saved_ack {
            self.problem = Some("Tick the box once your master key is saved.");
            return;
        }
        self.problem = None;
        self.local.check_at = match &self.local.create {
            Some(c) => {
                let p = c.challenge_positions();
                [p[0] - 1, p[1] - 1, p[2] - 1]
            }
            None => LocalUi::pick_positions(),
        };
        self.local.wrong = [false; 3];
        for c in &mut self.local.check {
            c.clear();
        }
        self.local.step = LocalStep::Confirm;
    }

    /// Confirm step. Create: right words go on to the password. Existing vault: they mark the phrase saved.
    pub fn local_confirm(&mut self) {
        if self.busy {
            return;
        }
        let right: [bool; 3] = std::array::from_fn(|i| {
            self.local
                .words
                .get(self.local.check_at[i])
                .is_some_and(|w| w.eq_ignore_ascii_case(self.local.check[i].text.trim()))
        });
        if self.local.create.is_some() {
            let answers: Vec<String> = self.local.check.iter().map(|c| c.text.clone()).collect();
            let ok = self
                .local
                .create
                .as_mut()
                .is_some_and(|c| c.confirm_words(&answers).is_ok());
            if !ok {
                self.local.wrong = right.map(|r| !r);
                self.problem = Some(
                    "These words don't match your master key. Check them against what you saved.",
                );
                return;
            }
            self.problem = None;
            self.local.wrong = [false; 3];
            for c in &mut self.local.check {
                c.clear();
            }
            self.local.step = LocalStep::Password;
            return;
        }
        if !right.iter().all(|r| *r) {
            self.local.wrong = right.map(|r| !r);
            self.problem =
                Some("These words don't match your master key. Check them against what you saved.");
            return;
        }
        self.problem = None;
        let session = self.session.clone();
        let dir = self.dir.clone();
        self.spawn(move || {
            let result = flow::local::mark_phrase_saved(&session, &dir)
                .map(|()| flow::local::load_file(&dir));
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(file) => {
                    if let Some(f) = file {
                        s.local.file = Some(f);
                    }
                    s.local.clear_words();
                    s.local.step = LocalStep::Import;
                }
                Err(f) => s.problem = Some(f.words()),
            }))
        });
    }

    /// Phrase step: "Later". The phrase stays unsaved; the reminder comes back at 10 items.
    pub fn local_phrase_later(&mut self) {
        self.problem = None;
        self.local.clear_words();
        self.local.step = LocalStep::Import;
    }

    /// Back from the confirm to the words.
    pub fn local_back_to_phrase(&mut self) {
        self.problem = None;
        self.local.step = LocalStep::Phrase;
    }

    /// Import step: "Skip", or the done button of the shown phrase.
    pub fn local_finish(&mut self) {
        self.problem = None;
        self.local.reset(LocalStep::Password);
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// Import step: open the existing import pane in the vault.
    pub fn local_import(&mut self) {
        self.local_finish();
        if self.screen == Screen::Vault {
            self.open_import();
        }
    }

    pub fn start_upgrade(&mut self) {
        self.upgrade.reset();
        self.check_pending_upgrade();
        self.problem = None;
        self.screen = Screen::Upgrade;
    }

    pub fn start_downgrade(&mut self) {
        self.problem = None;
        self.screen = Screen::Downgrade;
        self.begin_downgrade();
    }

    pub fn open_backups(&mut self) {
        self.problem = None;
        self.screen = Screen::Backups;
    }

    /// Show the recovery phrase of the local vault: the vault password first.
    pub fn show_phrase(&mut self) {
        self.problem = None;
        self.local.reset(LocalStep::Reveal);
        self.screen = Screen::Local;
    }

    /// Reveal step: check the password, then show the words.
    pub fn local_reveal(&mut self) {
        if self.busy {
            return;
        }
        let password = Zeroizing::new(self.local.password.text.clone());
        if password.is_empty() {
            self.problem = Some("Enter your vault password.");
            return;
        }
        self.problem = None;
        self.local.password.clear();
        let session = self.session.clone();
        let dir = self.dir.clone();
        self.spawn(move || {
            let result = flow::local::phrase_words_with_password(&session, &dir, &password);
            Done::Apply(Box::new(move |s: &mut State| match result {
                Ok(words) => {
                    s.local.words = words;
                    s.local.step = LocalStep::Shown;
                }
                Err(f) => s.problem = Some(f.words()),
            }))
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fake::Server;
    use std::time::Duration;

    const PW: &str = "correct horse battery staple 42!";

    fn settle(s: &mut State) {
        for _ in 0..1200 {
            std::thread::sleep(Duration::from_millis(50));
            s.drain();
            if !s.busy {
                return;
            }
        }
        panic!("the worker never finished");
    }

    fn app(server: &Server) -> State {
        let dir = std::env::temp_dir().join(format!("bbpass-local-app-{}", Uuid::new_v4()));
        State::with(
            dir,
            Net::new(server.clone()),
            "http://test/api".into(),
            false,
        )
    }

    /// Welcome → master key → confirm → password → create, with the vault open behind the card.
    fn created(server: &Server) -> State {
        let mut s = app(server);
        s.test_make_local(PW);
        assert_eq!(s.local.step, LocalStep::Import, "{:?}", s.problem);
        s
    }

    /// The words of a create in progress, to have them for the reveal test.
    fn confirmed_words(s: &mut State) -> Vec<String> {
        let words: Vec<String> = s.local.words.iter().cloned().collect();
        for i in 0..3 {
            let w = words[s.local.check_at[i]].clone();
            s.local.check[i].replace_text(w);
        }
        words
    }

    #[test]
    fn create_goes_master_key_first_and_ends_at_the_vault_without_the_server() {
        let server = Server::default();
        let mut s = app(&server);
        s.start_local();
        assert_eq!(s.local.step, LocalStep::Phrase);
        assert_eq!(s.local.words.len(), 12);
        // No vault exists until the password step is done.
        assert!(!crate::local::has_local(&s.dir));
        // The box must be ticked.
        s.local_phrase_written();
        assert_eq!(s.local.step, LocalStep::Phrase);
        s.local_toggle_saved();
        s.local_phrase_written();
        assert_eq!(s.local.step, LocalStep::Confirm);
        let words = confirmed_words(&mut s);
        s.local_confirm();
        assert_eq!(s.local.step, LocalStep::Password, "{:?}", s.problem);
        assert!(!crate::local::has_local(&s.dir));
        s.local.password.replace_text(PW.to_string());
        s.local.confirm.replace_text(PW.to_string());
        s.local_password_next();
        assert_eq!(s.local.step, LocalStep::Platform);
        s.local_create(false);
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Import, "{:?}", s.problem);
        assert!(s.local.words.is_empty());
        assert!(s.local.file.as_ref().unwrap().phrase_saved);
        s.local_finish();
        assert_eq!(s.screen, Screen::Vault);
        assert!(s.dir.join("local/root.json").is_file());
        assert!(s.is_local());
        assert_eq!(server.calls(), 0);
        // The words made first are the ones that open the vault.
        let file = flow::local::load_file(&s.dir).unwrap();
        assert!(LocalRoot::open_phrase(&file, &words.join(" ")).is_ok());
    }

    #[test]
    fn the_password_gate_blocks_weak_and_different() {
        let mut s = app(&Server::default());
        s.start_local();
        s.local.step = LocalStep::Password;
        s.local.password.replace_text("short".to_string());
        s.local.confirm.replace_text("short".to_string());
        s.local_password_next();
        assert_eq!(s.local.step, LocalStep::Password);
        assert!(!s.busy);
        s.local.password.replace_text(PW.to_string());
        s.local.confirm.replace_text("other".to_string());
        assert!(!s.local.password_ok());
    }

    #[test]
    fn wrong_confirm_words_stay_and_flag_the_field() {
        let mut s = app(&Server::default());
        s.start_local();
        s.local_toggle_saved();
        s.local_phrase_written();
        let words = confirmed_words(&mut s);
        s.local.check[1].replace_text("wrong".to_string());
        s.local_confirm();
        assert_eq!(s.local.step, LocalStep::Confirm);
        assert_eq!(s.local.wrong, [false, true, false]);
        assert!(s.problem.is_some());
        // Case and outer spaces do not matter; a retry works.
        s.local.check[1].replace_text(format!("  {}  ", words[s.local.check_at[1]].to_uppercase()));
        s.local_confirm();
        assert_eq!(s.local.step, LocalStep::Password);
        assert_eq!(s.local.wrong, [false; 3]);
    }

    #[test]
    fn back_to_the_words_and_on_again_keeps_the_same_master_key() {
        let mut s = app(&Server::default());
        s.start_local();
        let words = s.local.words.clone();
        s.local_toggle_saved();
        s.local_phrase_written();
        s.local_back_to_phrase();
        assert_eq!(s.local.step, LocalStep::Phrase);
        assert_eq!(*s.local.words, *words);
    }

    #[test]
    fn an_existing_vault_confirm_marks_the_phrase_saved() {
        let mut s = created(&Server::default());
        let words = flow::local::phrase_words(&s.session, &s.dir).unwrap();
        s.local.words = words;
        s.local.step = LocalStep::Phrase;
        s.local_phrase_written();
        assert_eq!(s.local.step, LocalStep::Confirm);
        for c in &mut s.local.check {
            c.replace_text("wrong".to_string());
        }
        s.local_confirm();
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Confirm);
        for i in 0..3 {
            let w = s.local.words[s.local.check_at[i]].clone();
            s.local.check[i].replace_text(w);
        }
        s.local_confirm();
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Import);
        assert!(flow::local::load_file(&s.dir).unwrap().phrase_saved);
        assert!(s.local.words.is_empty());
    }

    #[test]
    fn later_leaves_the_phrase_unsaved() {
        let mut s = created(&Server::default());
        // A vault made some other way (downgrade) whose phrase is not saved yet.
        let mut file = flow::local::load_file(&s.dir).unwrap();
        file.phrase_saved = false;
        s.local.file = Some(file);
        s.local_phrase_later();
        assert_eq!(s.local.step, LocalStep::Import);
        assert!(s.local.words.is_empty());
        assert!(!s.local.phrase_reminder_due(9));
        assert!(s.local.phrase_reminder_due(10));
    }

    #[test]
    fn show_phrase_needs_the_password() {
        let mut s = app(&Server::default());
        let made = s.test_make_local(PW);
        let words = Zeroizing::new(made);
        s.local_finish();
        s.show_phrase();
        s.local
            .password
            .replace_text("not the password".to_string());
        s.local_reveal();
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Reveal);
        assert!(s.local.words.is_empty());
        s.local.password.replace_text(PW.to_string());
        s.local_reveal();
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Shown);
        assert_eq!(*s.local.words, *words);
    }

    #[test]
    fn recover_with_the_phrase_replaces_the_password() {
        let mut s = app(&Server::default());
        let phrase = s.test_make_local(PW).join(" ");
        let new_pw = "a brand new long password 77?";
        let opened = flow::local::recover(
            &s.session,
            &s.dir,
            &phrase,
            Zeroizing::new(new_pw.to_string()),
        );
        assert!(opened.is_ok());
        let file = flow::local::load_file(&s.dir).unwrap();
        assert!(LocalRoot::open_password(&file, new_pw).is_ok());
        assert!(LocalRoot::open_password(&file, PW).is_err());
        let bad = flow::local::recover(
            &s.session,
            &s.dir,
            "one two three",
            Zeroizing::new(PW.into()),
        );
        assert_eq!(bad.err(), Some(Fail::BadPhrase));
    }
}
