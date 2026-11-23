//! State of the offline-vault screens: create (password, platform unlock, recovery phrase, import) and show the phrase.

use beebeeb_pass::local::{LocalRoot, LocalRootFile};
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

    fn reset(&mut self, step: LocalStep) {
        self.clear_words();
        self.pending = None;
        self.password.clear();
        self.confirm.clear();
        self.step = step;
    }

    /// The password gate: long enough, and typed twice the same.
    pub fn password_ok(&self) -> bool {
        LocalRoot::password_check(&self.password.text).meets_minimum
            && self.password.text == self.confirm.text
    }

    /// Why Continue is off, in words (empty when it is on).
    pub fn password_hint(&self) -> String {
        let e = LocalRoot::password_check(&self.password.text);
        if !e.meets_minimum {
            e.hint.as_str().to_string()
        } else if self.password.text != self.confirm.text {
            "The two passwords are different.".to_string()
        } else {
            String::new()
        }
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

    pub fn go_welcome(&mut self) {
        self.problem = None;
        self.local.reset(LocalStep::Password);
        self.screen = Screen::Welcome;
    }

    /// "Use offline": the create steps.
    pub fn start_local(&mut self) {
        self.problem = None;
        self.local.reset(LocalStep::Password);
        self.screen = Screen::Local;
    }

    /// Password step: Continue. Offers the platform unlock when this PC has one, else creates the vault.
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
        self.local.password.clear();
        self.local.confirm.clear();
        if self.hello_ok && hello::availability() == hello::Availability::Available {
            self.local.step = LocalStep::Platform;
        } else {
            self.local_create(false);
        }
    }

    /// Platform step: "Use <platform unlock>" (true) or "Not now" (false).
    pub fn local_create(&mut self, want_hello: bool) {
        if self.busy {
            return;
        }
        let Some(password) = self.local.pending.clone() else {
            return;
        };
        self.problem = None;
        let session = self.session.clone();
        let dir = self.dir.clone();
        self.spawn(move || {
            let result = flow::local::create(&session, &dir, password, want_hello, now_ms())
                .and_then(|o| {
                    let file = flow::local::load_file(&dir).ok_or(Fail::Disk)?;
                    let words = flow::local::phrase_words(&session, &dir)?;
                    Ok((o, file, words))
                });
            Done::Apply(Box::new(move |s: &mut State| s.local_created(result)))
        });
    }

    fn local_created(
        &mut self,
        result: Result<(Opened, LocalRootFile, Zeroizing<Vec<String>>), Fail>,
    ) {
        match result {
            Ok((opened, file, words)) => {
                self.local.pending = None;
                self.local.file = Some(file);
                self.opened(opened);
                // The vault is open behind the card; the card goes on with the phrase.
                self.local.words = words;
                self.local.step = LocalStep::Phrase;
                self.screen = Screen::Local;
            }
            Err(f) => self.problem = Some(f.words()),
        }
    }

    /// Phrase step: "I wrote them down" asks for three of the words.
    pub fn local_phrase_written(&mut self) {
        self.problem = None;
        self.local.check_at = LocalUi::pick_positions();
        for c in &mut self.local.check {
            c.clear();
        }
        self.local.step = LocalStep::Confirm;
    }

    /// Confirm step: the right words mark the phrase saved.
    pub fn local_confirm(&mut self) {
        if self.busy {
            return;
        }
        let right = (0..3).all(|i| {
            self.local
                .words
                .get(self.local.check_at[i])
                .is_some_and(|w| w.eq_ignore_ascii_case(self.local.check[i].text.trim()))
        });
        if !right {
            self.problem = Some("Those words don't match. Check your copy of the phrase.");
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

    /// Welcome → password → phrase, with the vault open behind the card.
    fn created(server: &Server) -> State {
        let mut s = app(server);
        s.start_local();
        s.local.password.replace_text(PW.to_string());
        s.local.confirm.replace_text(PW.to_string());
        s.local_password_next();
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Phrase, "{:?}", s.problem);
        s
    }

    #[test]
    fn create_ends_at_the_vault_without_the_server() {
        let server = Server::default();
        let mut s = created(&server);
        assert_eq!(s.local.words.len(), 12);
        s.local_phrase_later();
        s.local_finish();
        assert_eq!(s.screen, Screen::Vault);
        assert!(crate::local::has_local(&s.dir));
        assert!(s.dir.join("local/root.json").is_file());
        assert!(s.is_local());
        assert_eq!(server.calls(), 0);
    }

    #[test]
    fn the_password_gate_blocks_weak_and_different() {
        let mut s = app(&Server::default());
        s.start_local();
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
    fn confirm_with_wrong_words_stays_and_right_words_save_the_phrase() {
        let mut s = created(&Server::default());
        s.local_phrase_written();
        assert_eq!(s.local.step, LocalStep::Confirm);
        for c in &mut s.local.check {
            c.replace_text("wrong".to_string());
        }
        s.local_confirm();
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Confirm);
        assert!(!s.local.file.as_ref().unwrap().phrase_saved);
        for i in 0..3 {
            let w = s.local.words[s.local.check_at[i]].clone();
            s.local.check[i].replace_text(w);
        }
        s.local_confirm();
        settle(&mut s);
        assert_eq!(s.local.step, LocalStep::Import);
        assert!(s.local.file.as_ref().unwrap().phrase_saved);
        assert!(flow::local::load_file(&s.dir).unwrap().phrase_saved);
        assert!(s.local.words.is_empty());
        assert!(!s.local.phrase_reminder_due(50));
    }

    #[test]
    fn later_leaves_the_phrase_unsaved() {
        let mut s = created(&Server::default());
        s.local_phrase_later();
        assert_eq!(s.local.step, LocalStep::Import);
        assert!(!s.local.file.as_ref().unwrap().phrase_saved);
        assert!(s.local.words.is_empty());
        assert!(!s.local.phrase_reminder_due(9));
        assert!(s.local.phrase_reminder_due(10));
    }

    #[test]
    fn show_phrase_needs_the_password() {
        let mut s = created(&Server::default());
        let words = s.local.words.clone();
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
        let s = created(&Server::default());
        let phrase = s.local.words.join(" ");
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
