//! State of the offline-vault screens: create (master key first, then password, platform unlock, import) and show the master key.

use beebeeb_pass::local::{LocalCreate, LocalRoot, LocalRootFile};
use rune::TextEdit;
use zeroize::Zeroizing;

use super::*;
use crate::flow::local::{Create, CreateFail};

/// Where the person is on the `Screen::Local` card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalStep {
    Password,
    Platform,
    Phrase,
    Import,
    /// "Show my master key": the vault password again.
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

/// A store that can bill a plan: each has its own subscriptions page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Apple,
    Google,
}

/// "Save your master key" shows from this many items on while the 12 words are not saved.
pub const PHRASE_REMINDER_ITEMS: usize = 10;

const ALREADY_LOCAL: &str = crate::platform::by_device(
    "There is already an offline vault on this Mac. Nothing was changed.",
    "There is already an offline vault on this PC. Nothing was changed.",
);
/// Damaged, or written by a newer Pass.
const UNREADABLE: &str = crate::platform::by_device(
    "The offline vault on this Mac can't be read. Nothing was changed. To use a backup instead, choose Open a backup on the first screen; the old files are kept.",
    "The offline vault on this PC can't be read. Nothing was changed. To use a backup instead, choose Open a backup on the first screen; the old files are kept.",
);

/// Why no vault can be made or copied over the one that is here.
pub(super) fn already_local(dir: &std::path::Path) -> &'static str {
    unreadable_words(dir).unwrap_or(ALREADY_LOCAL)
}

/// Said when there is a vault here that this app cannot read.
pub(super) fn unreadable_words(dir: &std::path::Path) -> Option<&'static str> {
    flow::local::unreadable(dir).then_some(UNREADABLE)
}

const OTHER_VAULT: &str = crate::platform::by_device(
    "There is already an offline vault on this Mac, so no new one was made. The 12 words you just saved don't open it.",
    "There is already an offline vault on this PC, so no new one was made. The 12 words you just saved don't open it.",
);
const NEW_WORDS: &str = "The vault wasn't made. These are 12 new words: save these. The ones you saved before don't count anymore.";

pub struct LocalUi {
    pub file: Option<LocalRootFile>,
    pub step: LocalStep,
    pub password: TextEdit,
    pub confirm: TextEdit,
    /// The password waits here while the platform unlock step is shown.
    pub(super) pending: Option<Zeroizing<String>>,
    /// The 12 words; zeroised when a step is left.
    pub words: Zeroizing<Vec<String>>,
    /// A create in progress, master key first. None for a vault that already exists (downgrade) and the reveal.
    pub(crate) create: Option<Create>,
    /// The "I have saved my master key" box.
    pub saved_ack: bool,
    /// "Saved to …" after Save as file.
    pub save_note: Option<String>,
}

/// `YYYY-MM-DD` of a time in milliseconds, on this computer's clock.
fn ymd(ms: i64) -> String {
    ymd_at(ms, crate::platform::local_offset_secs(ms))
}

/// The same on a clock `offset` seconds ahead of UTC.
fn ymd_at(ms: i64, offset: i64) -> String {
    let z = (ms + offset * 1000).div_euclid(86_400_000) + 719_468;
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
            create: None,
            saved_ack: false,
            save_note: None,
        }
    }
}

impl LocalUi {
    /// True from 10 items on while the 12 words are not saved.
    pub fn phrase_reminder_due(&self, items: usize) -> bool {
        items >= PHRASE_REMINDER_ITEMS && self.file.as_ref().is_some_and(|f| !f.phrase_saved)
    }

    fn clear_words(&mut self) {
        self.words = Zeroizing::new(Vec::new());
    }

    pub(super) fn reset(&mut self, step: LocalStep) {
        self.clear_words();
        self.pending = None;
        self.create = None;
        self.saved_ack = false;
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

    /// "Open App Store subscriptions" or "Open Google Play subscriptions": the store's own page, in the browser.
    pub fn open_store_subscriptions(&mut self, store: Store) {
        self.touch();
        open_url(match store {
            Store::Apple => "https://apps.apple.com/account/subscriptions",
            Store::Google => "https://play.google.com/store/account/subscriptions",
        });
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
        if self.meet_local_vault() {
            self.problem = Some(already_local(&self.dir));
            return;
        }
        self.begin_master_key(LocalStep::Phrase);
    }

    /// A vault is on this computer that this window does not know of (another window made it): go to its lock screen.
    /// False when there is none.
    fn meet_local_vault(&mut self) -> bool {
        if !crate::local::has_local(&self.dir) {
            return false;
        }
        self.local.reset(LocalStep::Password);
        self.local.file = flow::local::load_file(&self.dir);
        self.screen = if self.is_local() {
            Screen::Locked
        } else {
            Screen::Welcome
        };
        true
    }

    /// The vault was locked (or signed out) after `generation` (`live_gen`) was read. A worker that ends then must not
    /// bring a vault back on screen.
    pub(super) fn locked_since(&self, generation: u64) -> bool {
        self.live_gen != generation
    }

    /// The end of such a worker: it may have put keys in the session after the lock took them out, so they go again.
    pub(super) fn stay_locked(&mut self) {
        if !flow::try_lock_session(&self.session) {
            let session = self.session.clone();
            let _ = rune::task::spawn("pass-lock", move || flow::lock_session(&session));
        }
        self.open = None;
        self.screen = Screen::Locked;
    }

    /// A fresh `LocalCreate` and its words on the first step; on failure the card stays where it was.
    fn begin_master_key(&mut self, step: LocalStep) {
        self.local.reset(step);
        match LocalCreate::begin() {
            Ok(c) => {
                self.local.words =
                    Zeroizing::new(c.words().iter().map(|w| w.to_string()).collect());
                self.local.create = Some(Create::Words(c));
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

    /// Whether the platform unlock can be offered on this computer.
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

    /// Platform step: "Use <platform unlock>" (true) or "Not now" (false). Seals the master key under the password.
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
        let generation = self.live_gen;
        self.spawn(move || {
            let result = flow::local::create_master_first(
                &session,
                &dir,
                create,
                password,
                want_hello,
                now_ms(),
            );
            Done::Apply(Box::new(move |s: &mut State| {
                s.local_created(s.locked_since(generation), result)
            }))
        });
    }

    fn local_created(&mut self, locked: bool, result: Result<(Opened, LocalRootFile), CreateFail>) {
        match result {
            Ok((_, file)) if locked => {
                self.local.file = Some(file);
                self.stay_locked();
            }
            Ok((opened, file)) => {
                self.local.reset(LocalStep::Import);
                self.local.file = Some(file);
                self.opened(opened);
                // The vault is open behind the card; the card goes on with the import offer.
                self.screen = Screen::Local;
            }
            Err(CreateFail::Again(f, create)) if !locked => {
                self.local.create = Some(create);
                self.problem = Some(f.words());
            }
            // The words are spent, or went with the lock: a fresh master key, from the first step, and it says so.
            Err(CreateFail::Again(..) | CreateFail::Spent) => {
                self.begin_master_key(LocalStep::Phrase);
                if self.local.create.is_some() {
                    self.problem = Some(NEW_WORDS);
                }
            }
            Err(CreateFail::Exists) => {
                self.meet_local_vault();
                self.problem = Some(OTHER_VAULT);
            }
            Err(CreateFail::Unopened(f)) => {
                self.meet_local_vault();
                self.problem = Some(f.words());
            }
        }
    }

    /// Master key step: Continue, once the box is ticked. Create: on to the password. Existing vault: the words are noted
    /// as saved.
    pub fn local_phrase_written(&mut self) {
        if self.busy {
            return;
        }
        if !self.local.saved_ack {
            self.problem = Some("Tick the box once your master key is saved.");
            return;
        }
        self.problem = None;
        if let Some(create) = self.local.create.as_mut() {
            if let Create::Words(c) = create
                && c.acknowledge_saved().is_err()
            {
                self.problem = Some(Fail::Failed.words());
                return;
            }
            self.local.step = LocalStep::Password;
            return;
        }
        // The vault that is here was filled before ("Go offline"): there is nothing left to set up.
        self.note_phrase_saved(|s| s.local_finish());
    }

    /// Writes down that the person saved the 12 words of the vault that is here, then `then`.
    fn note_phrase_saved(&mut self, then: impl FnOnce(&mut State) + Send + 'static) {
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
                    then(s);
                }
                Err(f) => s.problem = Some(f.words()),
            }))
        });
    }

    /// The shown words: Done. With the box ticked they are noted as saved first.
    pub fn local_shown_done(&mut self) {
        if self.busy {
            return;
        }
        let unsaved = self.local.file.as_ref().is_some_and(|f| !f.phrase_saved);
        if unsaved && self.local.saved_ack {
            self.problem = None;
            self.note_phrase_saved(|s| s.local_finish());
        } else {
            self.local_finish();
        }
    }

    /// Back from the password to the words.
    pub fn local_back_to_phrase(&mut self) {
        self.problem = None;
        self.local.step = LocalStep::Phrase;
    }

    /// Import step: "Skip", or the end of the shown words.
    pub fn local_finish(&mut self) {
        self.problem = None;
        self.local.reset(LocalStep::Password);
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// Import step: open the existing import pane in the vault, with the manager of the pressed row chosen.
    pub fn local_import(&mut self, source_id: &str) {
        self.local_finish();
        if self.screen == Screen::Vault {
            self.open_import_source(source_id);
        }
    }

    pub fn start_upgrade(&mut self) {
        if self.back_to_editor() {
            return;
        }
        // The visit before was left half signed in. While a step of that sign-in runs, its answer ends it.
        if self.upgrade.active && !self.busy {
            self.code.clear();
            self.drop_sign_in();
        }
        self.upgrade.reset();
        self.check_pending_upgrade();
        self.problem = None;
        self.screen = Screen::Upgrade;
    }

    pub fn start_downgrade(&mut self) {
        if self.back_to_editor() {
            return;
        }
        self.problem = None;
        self.screen = Screen::Downgrade;
        self.begin_downgrade();
    }

    pub fn open_backups(&mut self) {
        self.problem = None;
        self.screen = Screen::Backups;
    }

    /// Show the master key of the local vault: the vault password first.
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
        let generation = self.live_gen;
        self.spawn(move || {
            let result = flow::local::phrase_words_with_password(&session, &dir, &password);
            Done::Apply(Box::new(move |s: &mut State| match result {
                _ if s.locked_since(generation) => {}
                Ok(words) => {
                    s.local.words = words;
                    s.local.step = LocalStep::Shown;
                }
                Err(f) => s.problem = Some(f.words()),
            }))
        });
    }
}

/// Open an https URL in the default browser (`ext_links.rs` only knows the extension store pages).
pub(super) fn open_url(url: &str) {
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
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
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

    #[test]
    fn the_day_in_a_file_name_is_the_day_here() {
        // 2026-11-02 22:30 UTC: past midnight on a clock two hours ahead.
        let at = 1_793_658_600_000;
        assert_eq!(ymd_at(at, 0), "2026-11-02");
        assert_eq!(ymd_at(at, 2 * 3600), "2026-11-03");
    }

    /// Welcome → master key → password → create, with the vault open behind the card.
    fn created(server: &Server) -> State {
        let mut s = app(server);
        s.test_make_local(PW);
        assert_eq!(s.local.step, LocalStep::Import, "{:?}", s.problem);
        s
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
        let words: Vec<String> = s.local.words.iter().cloned().collect();
        // The box must be ticked.
        s.local_phrase_written();
        assert_eq!(s.local.step, LocalStep::Phrase);
        s.local_toggle_saved();
        s.local_phrase_written();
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
    fn an_existing_vaults_tick_marks_the_words_saved() {
        let mut s = created(&Server::default());
        // A vault made some other way ("Go offline") whose words are not saved yet.
        let mut file = flow::local::load_file(&s.dir).unwrap();
        file.phrase_saved = false;
        crate::net::block_on(file.save(&crate::local::FsBackend::new(&s.dir))).unwrap();
        s.local.file = Some(file);
        s.local.words = flow::local::phrase_words(&s.session, &s.dir).unwrap();
        s.local.step = LocalStep::Phrase;
        assert!(!s.local.phrase_reminder_due(9));
        assert!(s.local.phrase_reminder_due(10));
        s.local_phrase_written();
        assert_eq!(s.local.step, LocalStep::Phrase);
        s.local_toggle_saved();
        s.local_phrase_written();
        settle(&mut s);
        assert_eq!(
            s.screen,
            Screen::Vault,
            "in the vault, not at the import offer"
        );
        assert!(flow::local::load_file(&s.dir).unwrap().phrase_saved);
        assert!(!s.local.phrase_reminder_due(10));
        assert!(s.local.words.is_empty());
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
