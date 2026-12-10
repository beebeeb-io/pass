//! The window: state and what a press does. Screens are drawn in `ui`.
//!
//! Sign-in goes through the session API (`flow`, `session`): email and password (OPAQUE, through core), the second
//! factor when the account has one, then the master key (12 words) once, which opens the vault. From then on the
//! keybag (`keybag`) holds that key sealed under the platform unlock and under the password, and the last synced vault
//! is kept on disk as ciphertext, so a locked or offline PC still opens it. Everything that touches the network
//! or Argon2 runs on a worker thread and reports back through `inbox`, so the window never freezes. An auto-lock
//! timer, the quick-access panel on Ctrl+Shift+\ and the item editor, generator and importer live in `State`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use beebeeb_pass::auth::SignInOutcome;
use beebeeb_pass::generator::GeneratorOptions;
use beebeeb_pass::model::{FieldKind, Item, ItemType};
use beebeeb_pass::totp::Totp;
use beebeeb_pass_import::Import;
use rune::{App, AppHandle, AppSpec, KeyEvent, TextEdit, Tx, Waker};
use uuid::Uuid;

use zeroize::Zeroizing;

use crate::draft::Draft;
use crate::flow::{self, Fail, How, Opened, Shared};
use crate::hello;
use crate::importer::{self, Format};
use crate::keybag::{self, Keybag};
use crate::net::{self, Net};
use crate::session::{Session, Snapshot};
use crate::store::OpenVault;

mod auth;
mod browser;
mod lock;
pub use downgrade::{DELETE_WORD, DownStep};
pub use local::{LocalStep, LocalUi};
pub use lock::{LockUi, Step, auto_lock_words};
mod list;
pub use list::{View, actions_for, counts, groups, tags};
pub mod account;
mod attachments;
mod backup;
mod downgrade;
mod editor;
pub mod emergency;
mod export;
mod generator;
pub mod health;
mod history;
mod import;
mod item;
pub mod link;
mod local;
#[cfg(test)]
mod local_tests;
#[cfg(target_os = "macos")]
#[path = "../macos/menu.rs"]
pub mod menu;
pub mod quick;
pub mod send;
pub mod settings;
pub mod share;
pub mod travel;
pub mod upgrade;
#[cfg(target_os = "macos")]
#[path = "../macos/window.rs"]
pub mod window;

pub use export::{ExportKind, GenMode};

/// "Get Beebeeb": the pricing page, opened in the browser.
pub const GET_BEEBEEB_URL: &str = "https://beebeeb.io/pricing";

pub const FAMILIES: (&str, &str) = ("Inter", "JetBrains Mono");

pub static FONTS: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/inter-latin-variable-opsz-wght.ttf"),
    include_bytes!("../../assets/fonts/jetbrains-mono-latin-400-normal.ttf"),
    include_bytes!("../../assets/fonts/jetbrains-mono-latin-500-normal.ttf"),
    include_bytes!("../../assets/fonts/jetbrains-mono-latin-600-normal.ttf"),
];

/// How long a copied secret stays on the clipboard.
pub const CLIPBOARD_SECS: u64 = 30;
/// The auto-lock choices the sidebar cycles through (`None`: never).
pub const AUTO_LOCK: [Option<f64>; 6] = [
    Some(60.0),
    Some(300.0),
    Some(900.0),
    Some(1800.0),
    Some(3600.0),
    None,
];
const QUICK_SIZE: (f32, f32) = (520.0, 440.0);
const MAIN_SIZE: (f32, f32) = (960.0, 640.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // wave 2 constructs the new area screens
pub enum Screen {
    Welcome,
    SignIn,
    /// The account has two-factor sign-in: the code.
    SecondFactor,
    /// The master key (12 words), once per PC.
    Recovery,
    /// Pass is off for this account (closed beta): "Check again" or "Sign out".
    NotEnabled,
    /// After the first vault open on this PC: offer the browser extension once.
    ExtOffer,
    Locked,
    Vault,
    /// Export area (wave 2 fills it in).
    Export,
    /// Settings area (wave 2 fills it in).
    Settings,
    /// Account area (wave 2 fills it in).
    Account,
    /// Share area (wave 2 fills it in).
    Share,
    /// Send area (wave 2 fills it in).
    Send,
    /// Emergency area (wave 2 fills it in).
    Emergency,
    /// Travel area (wave 2 fills it in).
    Travel,
    /// Health area (wave 2 fills it in).
    Health,
    /// History area (wave 2 fills it in).
    History,
    /// Attachments area (wave 2 fills it in).
    Attachments,
    /// Link area (wave 2 fills it in).
    Link,
    /// Set up or show the offline vault.
    Local,
    /// Move the offline vault into an account.
    Upgrade,
    /// Move an account vault offline.
    Downgrade,
    /// Backups of the offline vault.
    Backups,
}

/// What the right-hand pane of the vault shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Detail,
    Edit,
    Generator,
    Import,
}

/// What a worker thread hands back.
pub enum Done {
    Auth(Result<SignInOutcome, Fail>),
    /// "Does this account have Pass?" came back.
    Pass(Result<bool, Fail>),
    /// A sign-in or unlock finished: the vault opens.
    Opened(Result<Opened, Fail>),
    /// A save, delete, import or sync finished: the open vault is replaced.
    Changed {
        result: Result<OpenVault, Fail>,
        note: Option<String>,
        select: Option<Uuid>,
        saved: bool,
    },
    /// A link job moved on: redraw.
    Link,
    /// A share or Send job finished: what it hands back changes the window state.
    Share(Box<dyn FnOnce(&mut State) + Send>),
    /// An emergency, travel or health job finished: what it hands back changes the window state.
    Tools(Box<dyn FnOnce(&mut State) + Send>),
    Account(account::AcctDone),
    /// A job that knows how to put its own answer into the window (attachments, history).
    Apply(Box<dyn FnOnce(&mut State) + Send>),
    /// A paired browser extension did something (lock, sign-out, asked for an unlock, a pairing waits).
    /// Not a worker job: it never clears `busy`.
    Browser(crate::browser::BrowserEvent),
    /// A background task (the lock-time backup) reports in. Not a worker job: it never clears `busy`, or it would
    /// end the wait for an unlock that is still running.
    Quiet(Box<dyn FnOnce(&mut State) + Send>),
}

pub struct State {
    pub screen: Screen,
    pub email: TextEdit,
    pub password: TextEdit,
    pub code: TextEdit,
    pub phrase: TextEdit,
    pub open: Option<OpenVault>,
    pub problem: Option<&'static str>,
    /// A line for the sidebar: offline copy, a failed delete or import.
    pub note: Option<String>,
    /// The signed-in session, shared with the worker threads.
    pub session: Shared,
    pub dir: PathBuf,
    pub api: String,
    /// What is on disk for this account: present once the first sign-in finished.
    pub keybag: Option<Keybag>,
    /// The password typed at sign-in, kept only until the master key step has sealed it into the keybag.
    pub signin_password: Option<Zeroizing<String>>,
    pub hello_ok: bool,
    /// The browser the extension offer is for (set while `Screen::ExtOffer` shows).
    pub ext_browser: Option<crate::browsers::Browser>,
    /// Who decides whether the offer applies; tests swap it.
    pub ext_probe: fn() -> Option<crate::browsers::Browser>,
    /// A job is running on a worker thread.
    pub busy: bool,
    /// The live socket while an account vault is unlocked (never for the local vault, never in tests).
    pub live: Option<crate::live::Live>,
    /// Vault changes the socket announced while a job was running; pulled when it ends.
    pub live_deferred: crate::live::Batch,
    /// A (re)connect asked for a full pull while a job was running; done when it ends.
    pub live_resync: bool,
    /// A live pull is running on a worker (it never sets `busy`, so presses and labels stay as they are).
    pub live_running: bool,
    /// Bumped on lock and sign-out: a live pull started before it lands as a no-op.
    pub live_gen: u64,
    pub inbox: Arc<Mutex<Vec<Done>>>,
    pub waker: Option<Waker>,
    /// The same waker, for the browser service's threads (set once in `setup`).
    pub wake: Arc<std::sync::OnceLock<Waker>>,
    /// The paired-browser service; started by `State::new` (not by `with`, so tests open no socket).
    pub browsers: Option<crate::browser::Browsers>,
    /// The signed-in account's email while the vault is open: the browser service builds unlock handoffs from it.
    pub acct_email: Arc<Mutex<Option<String>>>,
    pub filter: Option<ItemType>,
    pub list: list::ListState,
    pub selected: Option<usize>,
    pub pane: Pane,
    /// Ids of hidden fields the person revealed; cleared on lock and when another item is picked.
    pub revealed: HashSet<String>,
    pub draft: Draft,
    pub confirm_delete: bool,
    pub gen_opts: GeneratorOptions,
    pub gen_out: String,
    pub import_format: Format,
    pub import_path: TextEdit,
    pub import_preview: Option<Import>,
    pub import_note: Option<String>,
    pub link: link::LinkState,
    pub share: share::ShareState,
    pub send: send::SendState,
    pub emergency: emergency::EmergencyState,
    pub travel: travel::TravelState,
    pub health: health::HealthState,
    /// Generator modes, import password and the export form (the data area).
    pub data: export::DataState,
    pub acct: account::Acct,
    pub files: attachments::Files,
    pub hist: history::Hist,
    pub quick: bool,
    /// The shortcut was pressed while locked: open the quick panel once unlocked.
    pub quick_pending: bool,
    pub quick_query: TextEdit,
    /// The password drawn in the quick panel, empty until asked.
    pub quick_gen: String,
    /// The vault search field (top bar): filters the list by title and visible fields.
    pub search: TextEdit,
    /// Index into `AUTO_LOCK`.
    pub auto_lock: usize,
    /// Seconds on the frame clock at the last sign of the person, and now.
    pub last_activity: f64,
    pub now: f64,
    /// Wall-clock seconds, refreshed every frame the vault shows a one-time code.
    pub unix: u64,
    /// A secret copy may still be on the clipboard: clear it at the next frame.
    pub clear_clip: bool,
    print: u64,
    /// The lock screen's own state: notice, Hello tries, PIN.
    pub lock_ui: LockUi,
    /// The offline vault on this PC, if any.
    pub local: local::LocalUi,
    pub upgrade: upgrade::UpgradeUi,
    pub downgrade: downgrade::DowngradeUi,
    pub backup: backup::BackupUi,
    /// Debug demo `hello`: the Hello keybag is made and opened against a sample vault, with no server.
    #[cfg(debug_assertions)]
    pub demo_hello: bool,
}

thread_local! {
    static APP: RefCell<Option<AppHandle<State>>> = const { RefCell::new(None) };
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

impl State {
    pub fn new() -> Self {
        let api = net::api_base();
        #[allow(unused_mut)] // only the debug demo hook below mutates it
        let mut s = Self::with(
            keybag::data_dir(),
            Net::live(&api),
            api,
            hello::availability() == hello::Availability::Available,
        );
        #[cfg(debug_assertions)]
        if let Ok(name) = std::env::var("BEEBEEB_PASS_DEMO") {
            crate::demo::apply(&mut s, &name);
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        s.start_browsers(s.dir.clone());
        s
    }

    /// The app over `dir` (keybag and offline copy) and a server behind `net`. `hello_ok` says whether to use
    /// The platform unlock: tests pass false, since a real Hello prompt never gets answered there and its worker blocks.
    pub fn with(dir: PathBuf, net: Net, api: String, hello_ok: bool) -> Self {
        let keybag = Keybag::load(&dir);
        let acct = account::Acct::load(&dir);
        let mut email = TextEdit::default();
        if let Some(k) = &keybag {
            email.text = k.email.clone();
        }
        let lock_ui = LockUi::load(&dir);
        let upgrade = upgrade::UpgradeUi::default();
        let _ = upgrade.pending(&dir);
        let local_file = if crate::local::has_local(&dir) {
            crate::net::block_on(beebeeb_pass::local::LocalRootFile::load(
                &crate::local::FsBackend::new(&dir),
            ))
            .ok()
            .flatten()
        } else {
            None
        };
        State {
            screen: if keybag.is_some() || local_file.is_some() {
                Screen::Locked
            } else {
                Screen::Welcome
            },
            email,
            password: TextEdit::default().secure(),
            code: TextEdit::default(),
            phrase: TextEdit::default(),
            open: None,
            problem: None,
            note: None,
            session: Arc::new(Mutex::new(Session::new(net))),
            dir,
            api,
            keybag,
            signin_password: None,
            hello_ok,
            ext_browser: None,
            ext_probe: {
                crate::browsers::warm();
                crate::browsers::offer_target
            },
            busy: false,
            inbox: Arc::new(Mutex::new(Vec::new())),
            waker: None,
            wake: Arc::new(std::sync::OnceLock::new()),
            browsers: None,
            acct_email: Arc::new(Mutex::new(None)),
            filter: None,
            list: list::ListState::default(),
            selected: None,
            pane: Pane::Detail,
            revealed: HashSet::new(),
            draft: Draft::blank(),
            confirm_delete: false,
            gen_opts: GeneratorOptions::default(),
            gen_out: String::new(),
            import_format: Format::BitwardenJson,
            import_path: TextEdit::default(),
            import_preview: None,
            import_note: None,
            link: link::LinkState::new(),
            share: share::ShareState::new(),
            send: send::SendState::new(),
            emergency: emergency::EmergencyState::new(),
            travel: travel::TravelState::new(),
            health: health::HealthState::new(),
            data: export::DataState::default(),
            acct,
            quick: false,
            quick_pending: false,
            quick_query: TextEdit::default(),
            quick_gen: String::new(),
            search: TextEdit::default(),
            auto_lock: 1,
            last_activity: 0.0,
            now: 0.0,
            unix: unix_now(),
            files: attachments::Files::default(),
            hist: history::Hist::default(),
            clear_clip: false,
            print: 0,
            lock_ui,
            local: local::LocalUi {
                file: local_file,
                ..Default::default()
            },
            upgrade,
            downgrade: downgrade::DowngradeUi::default(),
            backup: backup::BackupUi::default(),
            #[cfg(debug_assertions)]
            demo_hello: false,
            live: None,
            live_deferred: Vec::new(),
            live_resync: false,
            live_running: false,
            live_gen: 0,
        }
    }

    pub fn touch(&mut self) {
        self.last_activity = self.now;
    }

    pub fn go_sign_in(&mut self) {
        self.problem = None;
        self.screen = Screen::SignIn;
    }

    // -- sign-in and unlock, off the UI thread --------------------------------------------------------------

    pub(crate) fn spawn(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        self.busy = true;
        if !self.start_worker(work) {
            self.busy = false;
            self.problem = Some("Beebeeb couldn't start that. Try again.");
        }
    }

    /// Run `work` on a worker and post its answer to the inbox. False when no worker could start.
    pub(crate) fn start_worker(&mut self, work: impl FnOnce() -> Done + Send + 'static) -> bool {
        let inbox = self.inbox.clone();
        let waker = self.waker.clone();
        let started = rune::task::spawn("pass-job", move || {
            let done = work();
            inbox
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(done);
            if let Some(w) = waker {
                w();
            }
        });
        started.is_ok()
    }

    /// Take what workers finished. True when state changed.
    pub fn drain(&mut self) -> bool {
        let done: Vec<Done> = std::mem::take(
            &mut *self
                .inbox
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let changed = !done.is_empty();
        for d in done {
            if !matches!(d, Done::Browser(_) | Done::Quiet(_)) {
                self.busy = false;
            }
            match d {
                Done::Auth(Ok(SignInOutcome::SignedIn)) => {
                    self.problem = None;
                    self.check_pass();
                }
                Done::Pass(Ok(true)) => self.pass_on(),
                Done::Pass(Ok(false)) => self.not_enabled(),
                Done::Pass(Err(f)) => self.problem = Some(f.words()),
                Done::Auth(Ok(SignInOutcome::SecondFactor)) => {
                    self.problem = None;
                    self.screen = Screen::SecondFactor;
                }
                Done::Auth(Err(f)) => {
                    self.signin_password = None;
                    self.problem = Some(f.words());
                }
                Done::Opened(Ok(o)) => self.opened(o),
                Done::Opened(Err(f)) => self.unlock_failed(&f),
                Done::Changed {
                    result,
                    note,
                    select,
                    saved,
                } => self.changed(result, note, select, saved),
                Done::Link => {}
                Done::Share(apply) => apply(self),
                Done::Tools(apply) => apply(self),
                Done::Account(a) => self.account_done(a),
                Done::Apply(f) => f(self),
                Done::Browser(e) => self.on_browser(e),
                Done::Quiet(f) => f(self),
            }
        }
        if changed
            && !self.busy
            && !self.live_running
            && (self.live_resync || !self.live_deferred.is_empty())
        {
            let batch = std::mem::take(&mut self.live_deferred);
            let all = std::mem::take(&mut self.live_resync);
            self.live_pull(batch, all);
        }
        changed
    }

    /// Keep one socket open while an account vault is unlocked; the local vault never opens one.
    pub(crate) fn live_start(&mut self) {
        if self.is_local() || self.live.is_some() || cfg!(test) {
            return;
        }
        let (session, inbox, wake) = (self.session.clone(), self.inbox.clone(), self.wake.clone());
        let (inbox2, wake2) = (self.inbox.clone(), self.wake.clone());
        let hooks = crate::live::Hooks {
            token: Box::new(move || {
                session
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .token()
            }),
            deliver: Box::new(move |batch| {
                inbox
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(Done::Quiet(Box::new(move |s: &mut State| {
                        s.refresh_vaults(batch)
                    })));
                if let Some(w) = wake.get() {
                    w();
                }
            }),
            connected: Box::new(move || {
                inbox2
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(Done::Quiet(Box::new(|s: &mut State| s.refresh_all())));
                if let Some(w) = wake2.get() {
                    w();
                }
            }),
        };
        self.live = crate::live::Live::start(&self.api, hooks);
    }

    /// Close the socket (its thread ends on its own; never waited for here) and forget pending pulls (lock,
    /// sign-out). A live pull still running lands as a no-op.
    pub(crate) fn live_stop(&mut self) {
        self.live = None;
        self.live_deferred.clear();
        self.live_resync = false;
        self.live_running = false;
        self.live_gen = self.live_gen.wrapping_add(1);
    }

    fn opened(&mut self, o: Opened) {
        // The real first open: a keybag is written where this app had none. A token refresh or turning on Windows
        // Hello also returns a keybag, but over one already held, and must not raise the offer on a routine unlock.
        let first_open = o.keybag.is_some() && self.keybag.is_none();
        if o.keybag.is_some() {
            self.keybag = o.keybag;
        }
        self.signin_password = None;
        self.lock_ui.opened();
        self.phrase.clear();
        self.code.clear();
        self.open = Some(o.vault);
        self.note = o.note.map(str::to_string);
        self.selected = None;
        self.filter = None;
        let chosen = self.list.vault;
        self.list = list::ListState::default();
        self.list.vault = chosen;
        self.keep_vault();
        self.pane = Pane::Detail;
        self.problem = None;
        self.screen = Screen::Vault;
        if first_open {
            self.offer_extension();
        }
        self.touch();
        self.live_start();
        self.browsers_open();
        self.land_pending_upgrade();
        if std::mem::take(&mut self.quick_pending) {
            self.quick = true;
            self.quick_query.clear();
        }
    }

    /// A write or sync came back. Dropped when the vault locked meanwhile: nothing to show it in.
    fn changed(
        &mut self,
        result: Result<OpenVault, Fail>,
        note: Option<String>,
        select: Option<Uuid>,
        saved: bool,
    ) {
        if self.open.is_none() {
            return;
        }
        match result {
            Ok(vault) => {
                self.selected =
                    select.and_then(|id| vault.items.iter().position(|(i, _)| *i == id));
                self.open = Some(vault);
                self.keep_vault();
                if self.pane == Pane::Import {
                    // The import pane shows its own line ("Importing N items…"); it must end on the result too.
                    self.import_note = note.clone();
                }
                self.note = note;
                self.problem = None;
                self.confirm_delete = false;
                self.revealed.clear();
                if saved || self.pane == Pane::Import {
                    self.draft = Draft::blank();
                    if saved {
                        self.pane = Pane::Detail;
                    }
                }
            }
            Err(Fail::NotEnabled) => self.not_enabled(),
            Err(f) => {
                // An edit stays open with the reason; anything else is a line in the sidebar.
                if self.pane == Pane::Edit {
                    self.problem = Some(f.words());
                } else {
                    if self.pane == Pane::Import {
                        self.import_note = Some(f.words().to_string());
                    }
                    self.note = Some(f.words().to_string());
                }
                self.confirm_delete = false;
            }
        }
    }
}

pub fn copy_secret(tx: &mut Tx, value: String) {
    let _ = tx.copy_secret(value, Duration::from_secs(settings::clip_secs()));
}

fn on_global_shortcut(s: &mut State, tx: &mut Tx) {
    s.open_quick(tx);
    let token = tx.activation_token().map(str::to_string);
    APP.with(|a| {
        if let Some(h) = a.borrow().as_ref() {
            match token {
                Some(t) => h.activate(t),
                None => h.open(),
            }
        }
    });
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    s.touch();
    if s.list_key(ev, tx) {
        return true;
    }
    if s.quick && ev.key == rune::Key::Escape {
        s.close_quick(tx);
        return true;
    }
    false
}

fn setup(s: &mut State, waker: Waker) {
    let _ = s.wake.set(waker.clone());
    s.waker = Some(waker);
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.drain();
    changed |= s.tick(now, unix_now());
    #[cfg(target_os = "macos")]
    sync_panel(s, tx);
    if std::mem::take(&mut s.clear_clip) {
        tx.clear_secret_clipboard();
        tx.resize_window(MAIN_SIZE);
    }
    if let Some(secs) = s.next_due() {
        tx.wake_after(Duration::from_secs_f64(secs));
    }
    changed
}

/// macOS: the window is the compact floating panel while quick access is open (or waiting on the unlock).
#[cfg(target_os = "macos")]
fn sync_panel(s: &State, tx: &mut Tx) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static PANEL: AtomicBool = AtomicBool::new(false);
    let want = window::panel_wanted(s);
    if PANEL.swap(want, Ordering::Relaxed) != want {
        tx.resize_window(if want { QUICK_SIZE } else { MAIN_SIZE });
        window::set_panel(want);
    }
}

pub fn run() {
    #[cfg(target_os = "macos")]
    let view: fn(&State, &mut rune::Cx<State>) -> rune::El = window::view;
    #[cfg(not(target_os = "macos"))]
    let view: fn(&State, &mut rune::Cx<State>) -> rune::El = crate::ui::view;
    let spec = AppSpec::<State> {
        fonts: FONTS,
        families: FAMILIES,
        // Sidebar 200 + list 300 + a pane of 220 on Windows; macOS keeps its smaller floor.
        min_size: Some(if cfg!(target_os = "macos") {
            (480.0, 400.0)
        } else {
            (720.0, 480.0)
        }),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Beebeeb Pass", MAIN_SIZE, State::new, view)
    };
    let app = App::new(spec);
    #[cfg(target_os = "macos")]
    let app = menu::install(app);
    let app = app.global_shortcut(crate::platform::quick_shortcut(), on_global_shortcut);
    APP.with(|a| *a.borrow_mut() = Some(app.handle()));
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fake::Server;
    use beebeeb_core::recovery::generate_recovery_phrase;
    use beebeeb_pass::model::Field;
    use rune::{Env, Runtime};
    use std::sync::atomic::Ordering;

    /// Wait for the worker thread, as the frame loop would.
    fn settle(s: &mut State) {
        for _ in 0..1200 {
            if !s.busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
            s.drain();
        }
        panic!("the worker never finished");
    }

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("bbpass-app-{}", Uuid::new_v4()))
    }

    fn app(server: &Server, dir: &std::path::Path) -> State {
        State::with(
            dir.to_path_buf(),
            Net::new(server.clone()),
            "http://test/api".into(),
            false,
        )
    }

    #[test]
    fn starts_at_welcome_on_an_empty_dir() {
        let dir = temp_dir();
        let s = app(&Server::default(), &dir);
        assert_eq!(s.screen, Screen::Welcome);
        assert!(!s.is_local());
    }

    /// Counts every request that reaches the transport.
    #[derive(Clone)]
    struct Counting(Server, Arc<std::sync::atomic::AtomicUsize>);

    impl crate::net::Backend for Counting {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), beebeeb_pass::error::TransportError> {
            self.1.fetch_add(1, Ordering::SeqCst);
            self.0.call(method, path, body)
        }
        fn set_token(&self, t: Option<&str>) {
            self.0.set_token(t)
        }
    }

    #[test]
    fn a_local_vault_starts_no_job_from_the_account_only_rows() {
        let dir = temp_dir();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut s = State::with(
            dir,
            Net::new(Counting(Server::default(), calls.clone())),
            "http://test/api".into(),
            false,
        );
        s.test_make_local("correct horse battery staple 42!");
        assert!(s.is_local() && s.open.is_some());
        settle(&mut s);
        calls.store(0, Ordering::SeqCst);
        s.open_send();
        assert_eq!(s.screen, Screen::Send);
        s.open_incoming();
        assert_eq!(s.screen, Screen::Share);
        s.open_emergency();
        assert_eq!(s.screen, Screen::Emergency);
        s.open_travel();
        assert_eq!(s.screen, Screen::Travel);
        s.open_share();
        assert_eq!(s.screen, Screen::Share);
        assert!(!s.busy, "a job was started");
        settle(&mut s);
        assert_eq!(calls.load(Ordering::SeqCst), 0, "a local vault made a call");
    }

    #[test]
    fn local_health_runs_without_the_breach_switch() {
        let dir = temp_dir();
        let mut s = app(&Server::default(), &dir);
        s.test_make_local("correct horse battery staple 42!");
        s.health.breach_on = false;
        s.health_run();
        assert!(s.busy, "health did not start");
        settle(&mut s);
    }

    #[test]
    fn a_local_vault_starts_locked() {
        use beebeeb_pass::local::LocalRoot;
        let dir = temp_dir();
        let (_root, file) = LocalRoot::create("correct horse battery staple 42!", 0).unwrap();
        let b = crate::local::FsBackend::new(&dir);
        crate::net::block_on(file.save(&b)).unwrap();
        assert!(crate::local::has_local(&dir));
        let s = app(&Server::default(), &dir);
        assert_eq!(s.screen, Screen::Locked);
        assert!(s.is_local());
    }

    fn field(name: &str, kind: FieldKind, value: &str) -> Field {
        Field {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind,
            value: value.into(),
            requestable: false,
        }
    }

    /// Five items, as the old sample vault had, saved through the server.
    fn seed(s: &mut State) {
        let mut github = Item::new(ItemType::Login, "GitHub", 1);
        github.fields = vec![
            field("Username", FieldKind::Text, "guus@beebeeb.io"),
            field("Password", FieldKind::Hidden, "correct-horse"),
        ];
        github.totp = Some("otpauth://totp/GitHub".into());
        let mut hetzner = Item::new(ItemType::Login, "Hetzner Cloud", 1);
        hetzner.fields = vec![
            field("Username", FieldKind::Text, "ops"),
            field("Password", FieldKind::Hidden, "tr0ub4dor&3-xkcd-936"),
        ];
        let mut note = Item::new(ItemType::Note, "Server room door code", 1);
        note.notes = "Rack 4".into();
        let mut card = Item::new(ItemType::Card, "Company card", 1);
        card.fields = vec![field("Number", FieldKind::Hidden, "4111 1111 1111 1111")];
        let ident = Item::new(ItemType::Identity, "Guus", 1);
        let vault = s.open.as_ref().unwrap().vault_id;
        for item in [github, hetzner, note, card, ident] {
            s.open = Some(flow::save(&s.session, &s.dir, vault, Uuid::new_v4(), item).unwrap());
        }
    }

    /// First sign-in on a PC: the OPAQUE step is skipped (a session token is adopted), the master key step is real.
    fn sign_in_with(server: &Server, dir: &std::path::Path, phrase: &str) -> State {
        let mut s = app(server, dir);
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase.into();
        s.submit_recovery();
        assert!(
            s.busy,
            "the master key step runs on a worker and returns at once"
        );
        settle(&mut s);
        s
    }

    fn signed_in() -> (State, Server, PathBuf, String) {
        let server = Server::default();
        let dir = temp_dir();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let mut s = sign_in_with(&server, &dir, &phrase);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        seed(&mut s);
        (s, server, dir, phrase)
    }

    fn unlock_with(s: &mut State, pw: &str) {
        s.password.text = pw.into();
        s.submit_unlock();
        assert!(s.password.text.is_empty());
        settle(s);
    }

    /// The fake server behind a Pass switch: `/v1/auth/me` lists `pass` or not, and `/v1/pass/**` answers 403
    /// `pass_not_enabled` while it is off.
    #[derive(Clone)]
    struct Gate(Server, Arc<std::sync::atomic::AtomicBool>);

    impl crate::net::Backend for Gate {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), beebeeb_pass::error::TransportError> {
            let on = self.1.load(Ordering::SeqCst);
            if path.starts_with("/v1/auth/me") {
                let products = if on {
                    r#"["drive","pass"]"#
                } else {
                    r#"["drive"]"#
                };
                return Ok((200, format!(r#"{{"products":{products}}}"#)));
            }
            if !on && path.starts_with("/v1/pass") {
                return Ok((403, r#"{"error":"pass_not_enabled","message":"Pass isn't enabled for your account yet."}"#.into()));
            }
            self.0.call(method, path, body)
        }
        fn set_token(&self, t: Option<&str>) {
            self.0.set_token(t)
        }
    }

    fn gated(dir: &std::path::Path, on: bool) -> (State, Gate) {
        let gate = Gate(
            Server::default(),
            Arc::new(std::sync::atomic::AtomicBool::new(on)),
        );
        let s = State::with(
            dir.to_path_buf(),
            Net::new(gate.clone()),
            "http://test/api".into(),
            false,
        );
        (s, gate)
    }

    #[test]
    fn sign_in_without_pass_shows_not_enabled_and_check_again_continues_to_recovery() {
        let dir = temp_dir();
        let (mut s, gate) = gated(&dir, false);
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "anna@northwind.studio".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::SignIn;
        s.spawn(|| Done::Auth(Ok(SignInOutcome::SignedIn)));
        settle(&mut s);
        assert_eq!(s.screen, Screen::NotEnabled, "{:?}", s.problem);
        assert_eq!(s.account_email(), "anna@northwind.studio");
        gate.1.store(true, Ordering::SeqCst);
        s.check_pass();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Recovery, "{:?}", s.problem);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_403_pass_not_enabled_on_a_write_shows_not_enabled_and_keeps_the_keybag() {
        let dir = temp_dir();
        let (mut s, gate) = gated(&dir, true);
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        let (phrase, _) = generate_recovery_phrase().unwrap();
        gate.0.seed_phrase(&phrase);
        s.phrase.text = phrase;
        s.submit_recovery();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(s.keybag.is_some());
        gate.1.store(false, Ordering::SeqCst);
        let vault = s.open.as_ref().unwrap().vault_id;
        let r = flow::save(
            &s.session,
            &s.dir,
            vault,
            Uuid::new_v4(),
            Item::new(ItemType::Note, "n", 1),
        );
        assert_eq!(r.err(), Some(Fail::NotEnabled));
        s.spawn(move || Done::Changed {
            result: Err(Fail::NotEnabled),
            note: None,
            select: None,
            saved: false,
        });
        settle(&mut s);
        assert_eq!(s.screen, Screen::NotEnabled);
        assert!(s.open.is_none());
        assert!(
            s.keybag.is_some() && Keybag::load(&dir).is_some() && Snapshot::load(&dir).is_some()
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn first_sign_in_creates_personal_writes_the_keybag_and_keeps_secrets_off_disk_and_server() {
        let (s, server, dir, _) = signed_in();
        assert_eq!(s.open.as_ref().unwrap().name, "Personal");
        assert_eq!(s.visible().len(), 5);
        assert!(
            s.password.text.is_empty() && s.signin_password.is_none() && s.phrase.text.is_empty()
        );
        assert!(s.keybag.is_some());
        let mut on_disk = String::new();
        for f in ["account.json", "cache.json"] {
            on_disk += &std::fs::read_to_string(dir.join(f)).unwrap();
        }
        for secret in [
            "GitHub",
            "Hetzner",
            "tr0ub4dor",
            "4111",
            "Personal",
            "tok-1",
            "hunter2",
        ] {
            assert!(!on_disk.contains(secret), "{secret} reached the disk");
            assert!(
                !server.stored_text().contains(secret),
                "{secret} reached the server"
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_master_key_of_another_account_opens_nothing_and_writes_nothing() {
        let (_s, server, dir, _) = signed_in();
        let other = temp_dir();
        let (wrong, _) = generate_recovery_phrase().unwrap();
        let s2 = sign_in_with(&server, &other, &wrong);
        assert_eq!(s2.screen, Screen::Recovery);
        assert_eq!(s2.problem, Some(Fail::WrongKey.words()));
        assert!(Keybag::load(&other).is_none() && Snapshot::load(&other).is_none());
        let mut s3 = sign_in_with(&server, &other, "not twelve real words");
        settle(&mut s3);
        assert_eq!(s3.problem, Some(Fail::BadPhrase.words()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn lock_drops_plaintext_and_the_session_keys_and_a_wrong_password_stays_locked() {
        let (mut s, _server, dir, _) = signed_in();
        s.pick(0);
        s.lock();
        assert!(s.open.is_none() && s.selected.is_none() && s.clear_clip);
        assert!(s.search.text.is_empty(), "lock must clear the search box");
        for _ in 0..100 {
            if !s.session.lock().unwrap().is_unlocked() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            !s.session.lock().unwrap().is_unlocked(),
            "the session still holds the keys"
        );
        unlock_with(&mut s, "nope");
        assert_eq!(s.screen, Screen::Locked);
        assert_eq!(s.problem, Some(Fail::WrongPassword.words()));
        unlock_with(&mut s, "hunter2");
        assert_eq!(s.screen, Screen::Vault);
        assert_eq!(s.visible().len(), 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_restarted_app_opens_from_the_server_and_then_from_the_offline_copy() {
        let (s, server, dir, _) = signed_in();
        drop(s);
        // New process: only the data folder survives.
        let mut s = app(&server, &dir);
        assert_eq!(s.screen, Screen::Locked);
        assert_eq!(s.email.text, "guus@beebeeb.io");
        unlock_with(&mut s, "hunter2");
        assert!(s.open.as_ref().unwrap().online && s.visible().len() == 5);

        // The network goes away: the same unlock opens the last copy, read-only.
        let mut s = app(&server, &dir);
        server.offline.store(true, Ordering::SeqCst);
        unlock_with(&mut s, "hunter2");
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(!s.open.as_ref().unwrap().online && s.note.is_some());
        assert_eq!(s.visible().len(), 5);
        let calls = server.calls();
        s.new_item();
        s.draft.title.text = "Offline edit".into();
        s.save_item();
        assert_eq!(s.problem, Some(Fail::NotSaved.words()));
        assert!(
            !s.busy && server.calls() == calls,
            "an offline edit must not pretend to save"
        );

        // Back online: "Sync now" brings the vault up to date.
        server.offline.store(false, Ordering::SeqCst);
        s.resync();
        settle(&mut s);
        assert!(s.open.as_ref().unwrap().online);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_ended_session_still_opens_the_offline_copy() {
        let (s, server, dir, _) = signed_in();
        drop(s);
        server.session_gone.store(true, Ordering::SeqCst);
        let mut s = app(&server, &dir);
        unlock_with(&mut s, "hunter2");
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(!s.open.as_ref().unwrap().online);
        assert!(s.note.as_deref().unwrap().contains("session ended"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sign_out_forgets_the_account_on_this_pc() {
        let (mut s, _server, dir, _) = signed_in();
        s.search.text = "bank".into();
        let before = s.fingerprint();
        s.search.text = "bankx".into();
        assert_ne!(
            s.fingerprint(),
            before,
            "typing in search counts as activity"
        );
        s.sign_out();
        assert!(
            s.search.text.is_empty(),
            "sign out must clear the search box"
        );
        assert_eq!(s.screen, Screen::Welcome);
        assert!(s.keybag.is_none() && s.open.is_none());
        assert!(Keybag::load(&dir).is_none() && Snapshot::load(&dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sign_out_deletes_the_pin_store() {
        let (mut s, _server, dir, _) = signed_in();
        std::fs::write(dir.join("peers.json"), b"sealed").unwrap();
        s.sign_out();
        assert!(!dir.join("peers.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn link_entry_points_reach_their_screens() {
        let (mut s, _server, dir, _) = signed_in();
        s.open_link_approve();
        assert_eq!(s.screen, Screen::Link);
        s.close_link();
        assert_eq!(s.screen, Screen::Vault);
        s.sign_out();
        assert_eq!(s.screen, Screen::Welcome);
        s.go_link_sign_in();
        assert_eq!(s.screen, Screen::SignIn);
        // After a password sign-in the master key step starts the device link.
        s.signin_password = Some(Zeroizing::new("pw".to_string()));
        s.screen = Screen::Recovery;
        s.start_link_new();
        assert_eq!(s.screen, Screen::Link);
        s.close_link();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn filter_narrows_the_list() {
        let (mut s, _server, dir, _) = signed_in();
        s.set_filter(Some(ItemType::Login));
        assert_eq!(s.visible().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn create_edit_delete_round_trip_through_the_server_and_a_relock() {
        let (mut s, server, dir, _) = signed_in();
        s.new_item();
        s.draft.title.text = "Router".into();
        s.draft.fields[1].value.text = "s3cret".into();
        s.draft.add_field(FieldKind::Hidden);
        s.draft.fields[2].name.text = "PIN".into();
        s.draft.fields[2].value.text = "0000".into();
        s.draft.totp.text = "JBSWY3DPEHPK3PXP".into();
        s.save_item();
        assert!(s.busy);
        settle(&mut s);
        assert_eq!(s.pane, Pane::Detail);
        assert_eq!(s.shown_item().unwrap().title, "Router");
        assert!(
            !server.stored_text().contains("Router") && !server.stored_text().contains("s3cret")
        );
        s.edit_item();
        s.draft.title.text = "Router (office)".into();
        s.save_item();
        settle(&mut s);
        s.lock();
        unlock_with(&mut s, "hunter2");
        let titles: Vec<_> = s
            .open
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|(_, i)| i.title.clone())
            .collect();
        assert!(
            titles.contains(&"Router (office)".to_string())
                && !titles.contains(&"Router".to_string())
        );
        s.selected = titles.iter().position(|t| t.starts_with("Router"));
        s.delete_item();
        assert_eq!(
            s.open.as_ref().unwrap().items.len(),
            6,
            "the first press only arms the delete"
        );
        s.delete_item();
        settle(&mut s);
        assert_eq!(s.open.as_ref().unwrap().items.len(), 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn totp_shows_a_code_and_a_countdown() {
        let (mut s, _server, dir, _) = signed_in();
        s.new_item();
        s.draft.title.text = "Z".into();
        // RFC 6238 test secret: at t=59 the 6-digit SHA-1 code is 287082.
        s.draft.totp.text = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
        s.save_item();
        settle(&mut s);
        s.unix = 59;
        assert_eq!(s.totp_now(), Some(("287082".to_string(), 1)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn idle_vault_locks_itself_and_activity_defers_it() {
        let (mut s, _server, dir, _) = signed_in();
        s.auto_lock = 0; // 60 s
        s.tick(10.0, 1);
        s.pick(0); // activity at now = 10
        s.tick(11.0, 1);
        s.last_activity = 10.0;
        assert!(!s.tick(69.0, 2) && s.open.is_some());
        assert!(s.tick(71.0, 3));
        assert!(s.open.is_none() && s.screen == Screen::Locked);
        s.auto_lock = AUTO_LOCK.len() - 1; // never
        assert_eq!(s.auto_lock_secs(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn typing_counts_as_activity() {
        let (mut s, _server, dir, _) = signed_in();
        s.auto_lock = 0;
        s.new_item();
        s.tick(50.0, 1);
        s.draft.title.text.push('a');
        s.tick(100.0, 2); // 50 s since the last change: still open
        assert!(s.open.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn generator_and_import_flow() {
        let (mut s, _server, dir, _) = signed_in();
        s.open_generator();
        assert_eq!(s.gen_out.len(), s.gen_opts.length);
        let files = temp_dir();
        std::fs::create_dir_all(&files).unwrap();
        let file = files.join("bw.json");
        std::fs::write(&file, r#"{"encrypted":false,"items":[{"type":2,"name":"Imported note","notes":"x"},{"type":9,"name":"Odd"}]}"#).unwrap();
        s.open_import();
        s.import_path.text = file.to_string_lossy().into_owned();
        s.preview_import();
        let p = &s.import_preview.as_ref().expect("preview").preview;
        assert_eq!((p.note, p.skipped.len()), (1, 1));
        assert!(!p.skipped[0].reason.is_empty());
        s.confirm_import();
        settle(&mut s);
        assert_eq!(s.open.as_ref().unwrap().items.len(), 6);
        std::fs::remove_dir_all(files).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quick_search_and_pending_open_after_unlock() {
        let (mut s, _server, dir, _) = signed_in();
        s.quick_query.text = "hetz".into();
        assert_eq!(s.quick_matches().len(), 1);
        let i = s.quick_matches()[0];
        assert_eq!(
            s.copy_value(i, true).as_deref(),
            Some("tr0ub4dor&3-xkcd-936")
        );
        s.lock();
        s.quick_pending = true;
        unlock_with(&mut s, "hunter2");
        assert!(s.quick && !s.quick_pending);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn chrome() -> Option<crate::browsers::Browser> {
        Some(crate::browsers::Browser::Chrome)
    }

    fn none() -> Option<crate::browsers::Browser> {
        None
    }

    /// A first sign-in on a PC with `probe` deciding whether the extension offer applies.
    fn first_open(
        server: &Server,
        dir: &std::path::Path,
        probe: fn() -> Option<crate::browsers::Browser>,
        phrase: &str,
    ) -> State {
        let mut s = app(server, dir);
        s.ext_probe = probe;
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase.into();
        s.submit_recovery();
        settle(&mut s);
        s
    }

    #[test]
    fn the_first_open_offers_the_extension_once_and_not_now_persists() {
        let server = Server::default();
        let dir = temp_dir();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let mut s = first_open(&server, &dir, chrome, &phrase);
        assert_eq!(s.screen, Screen::ExtOffer, "{:?}", s.problem);
        assert!(s.open.is_some());
        s.ext_not_now();
        assert_eq!(s.screen, Screen::Vault);
        assert!(s.acct.prefs.ext_offer_done);
        assert!(
            std::fs::read_to_string(dir.join("prefs.json"))
                .unwrap()
                .contains("\"ext_offer_done\":true")
        );
        // A second first open on this PC (the keybag is gone, the prefs stay) does not ask again.
        Keybag::erase(&dir);
        let again = first_open(&server, &dir, chrome, &phrase);
        assert_eq!(again.screen, Screen::Vault, "{:?}", again.problem);
        assert!(settings::Prefs::load(&dir).ext_offer_done);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_keybag_returned_over_a_held_one_is_not_a_first_open() {
        let dir = temp_dir();
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let mut s = first_open(&server, &dir, chrome, &phrase);
        assert_eq!(s.screen, Screen::ExtOffer);
        // The offer is unanswered. A token refresh or turning on Hello hands back a fresh keybag over the held one.
        s.screen = Screen::Locked;
        let o = Opened {
            vault: s.open.take().unwrap(),
            keybag: s.keybag.clone(),
            note: None,
        };
        s.opened(o);
        assert_eq!(
            s.screen,
            Screen::Vault,
            "a routine unlock must not raise the offer"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn install_also_finishes_the_offer() {
        let dir = temp_dir();
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let mut s = first_open(&server, &dir, chrome, &phrase);
        assert_eq!(s.screen, Screen::ExtOffer);
        s.ext_install();
        assert_eq!(s.screen, Screen::Vault);
        assert!(settings::Prefs::load(&dir).ext_offer_done);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_installed_extension_or_no_store_url_skips_the_offer() {
        let dir = temp_dir();
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let s = first_open(&server, &dir, none, &phrase);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        assert!(!s.acct.prefs.ext_offer_done, "skipping is not answering");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn not_enabled_never_reaches_the_offer() {
        let dir = temp_dir();
        let (mut s, _gate) = gated(&dir, false);
        s.ext_probe = chrome;
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "anna@northwind.studio".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::SignIn;
        s.spawn(|| Done::Auth(Ok(SignInOutcome::SignedIn)));
        settle(&mut s);
        assert_eq!(s.screen, Screen::NotEnabled);
        assert!(s.ext_browser.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_screen_lays_out() {
        let (s, _server, dir, _) = signed_in();
        let mut rt = Runtime::new(
            s,
            crate::ui::view,
            MAIN_SIZE,
            Env {
                system_dark: false,
                scale: 1.0,
            },
        );
        for (screen, pane, quick) in [
            (Screen::Welcome, Pane::Detail, false),
            (Screen::SignIn, Pane::Detail, false),
            (Screen::SecondFactor, Pane::Detail, false),
            (Screen::Recovery, Pane::Detail, false),
            (Screen::NotEnabled, Pane::Detail, false),
            (Screen::ExtOffer, Pane::Detail, false),
            (Screen::Vault, Pane::Detail, false),
            (Screen::Vault, Pane::Edit, false),
            (Screen::Vault, Pane::Generator, false),
            (Screen::Vault, Pane::Import, false),
            (Screen::Vault, Pane::Detail, true),
            (Screen::Locked, Pane::Detail, false),
        ] {
            let s = &mut rt.state;
            s.screen = screen;
            s.pane = pane;
            s.quick = quick;
            if screen == Screen::Vault {
                s.pick(0);
                s.pane = pane;
            }
            if pane == Pane::Edit {
                s.edit_item();
            }
            if pane == Pane::Generator {
                s.open_generator();
            }
            if screen == Screen::Locked {
                s.lock();
            }
            rt.frame(0.0);
        }
        rt.state.open_section(account::Section::Browsers);
        rt.frame(0.0);
        rt.state.open = None;
        rt.state.screen = Screen::Locked;
        rt.frame(0.0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
