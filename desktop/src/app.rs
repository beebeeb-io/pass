//! The window: state and what a press does. Screens are drawn in `ui`.
//!
//! Sign-in goes through the session API (`flow`, `session`): email and password (OPAQUE, through core), the second
//! factor when the account has one, then the recovery phrase once, which opens the master key. From then on the
//! keybag (`keybag`) holds that key sealed under Windows Hello and under the password, and the last synced vault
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

pub const FAMILIES: (&str, &str) = ("Inter", "JetBrains Mono");

pub static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/inter-latin-variable-opsz-wght.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono-latin-400-normal.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono-latin-500-normal.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono-latin-600-normal.ttf"),
];

/// How long a copied secret stays on the clipboard.
pub const CLIPBOARD_SECS: u64 = 30;
/// The auto-lock choices the sidebar cycles through (`None`: never).
pub const AUTO_LOCK: [Option<f64>; 4] = [Some(60.0), Some(300.0), Some(900.0), None];
const QUICK_SIZE: (f32, f32) = (520.0, 440.0);
const MAIN_SIZE: (f32, f32) = (960.0, 640.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    SignIn,
    /// The account has two-factor sign-in: the code.
    SecondFactor,
    /// The recovery phrase, once per PC.
    Recovery,
    Locked,
    Vault,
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
    Code(Result<(), Fail>),
    /// A sign-in or unlock finished: the vault opens.
    Opened(Result<Opened, Fail>),
    /// A save, delete, import or sync finished: the open vault is replaced.
    Changed { result: Result<OpenVault, Fail>, note: Option<String>, select: Option<Uuid>, saved: bool },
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
    /// The password typed at sign-in, kept only until the recovery step has sealed it into the keybag.
    pub signin_password: Option<Zeroizing<String>>,
    pub hello_ok: bool,
    /// A job is running on a worker thread.
    pub busy: bool,
    pub inbox: Arc<Mutex<Vec<Done>>>,
    pub waker: Option<Waker>,
    pub filter: Option<ItemType>,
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
    pub quick: bool,
    /// The shortcut was pressed while locked: open the quick panel once unlocked.
    pub quick_pending: bool,
    pub quick_query: TextEdit,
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
    /// Debug demo `hello`: the Hello keybag is made and opened against a sample vault, with no server.
    #[cfg(debug_assertions)]
    pub demo_hello: bool,
}

thread_local! {
    static APP: RefCell<Option<AppHandle<State>>> = const { RefCell::new(None) };
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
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
        let mut s = Self::with(keybag::data_dir(), Net::live(&api), api, hello::availability() == hello::Availability::Available);
        #[cfg(debug_assertions)]
        if let Ok(name) = std::env::var("BEEBEEB_PASS_DEMO") {
            crate::demo::apply(&mut s, &name);
        }
        s
    }

    /// The app over `dir` (keybag and offline copy) and a server behind `net`. `hello_ok` says whether to use
    /// Windows Hello: tests pass false, since a real Hello prompt never gets answered there and its worker blocks.
    pub fn with(dir: PathBuf, net: Net, api: String, hello_ok: bool) -> Self {
        let keybag = Keybag::load(&dir);
        let mut email = TextEdit::default();
        if let Some(k) = &keybag {
            email.text = k.email.clone();
        }
        State {
            screen: if keybag.is_some() { Screen::Locked } else { Screen::Welcome },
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
            busy: false,
            inbox: Arc::new(Mutex::new(Vec::new())),
            waker: None,
            filter: None,
            selected: None,
            pane: Pane::Detail,
            revealed: HashSet::new(),
            draft: Draft::blank(),
            confirm_delete: false,
            gen_opts: GeneratorOptions::default(),
            gen_out: String::new(),
            import_format: Format::Bitwarden,
            import_path: TextEdit::default(),
            import_preview: None,
            import_note: None,
            quick: false,
            quick_pending: false,
            quick_query: TextEdit::default(),
            search: TextEdit::default(),
            auto_lock: 1,
            last_activity: 0.0,
            now: 0.0,
            unix: unix_now(),
            clear_clip: false,
            print: 0,
            #[cfg(debug_assertions)]
            demo_hello: false,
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
        let inbox = self.inbox.clone();
        let waker = self.waker.clone();
        let started = rune::task::spawn("pass-job", move || {
            let done = work();
            inbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(done);
            if let Some(w) = waker {
                w();
            }
        });
        if started.is_err() {
            self.busy = false;
            self.problem = Some("Beebeeb couldn't start that. Try again.");
        }
    }

    /// Sign-in: email and password go to the server (OPAQUE, through core); the password never leaves this call
    /// except to be sealed into the keybag once the recovery step finishes.
    pub fn sign_in(&mut self) {
        if self.busy {
            return;
        }
        let email = self.email.text.trim().to_string();
        if email.is_empty() || self.password.text.is_empty() {
            self.problem = Some("Enter your email and password.");
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        self.signin_password = Some(pw.clone());
        let session = self.session.clone();
        self.spawn(move || Done::Auth(flow::sign_in(&session, &email, &pw)));
    }

    pub fn submit_code(&mut self) {
        if self.busy {
            return;
        }
        let code = self.code.text.trim().to_string();
        if code.is_empty() {
            self.problem = Some("Enter the code.");
            return;
        }
        self.code.clear();
        self.problem = None;
        let session = self.session.clone();
        self.spawn(move || Done::Code(flow::second_factor(&session, &code)));
    }

    /// The recovery phrase opens the master key; the vault loads; the keybag is written.
    pub fn submit_recovery(&mut self) {
        if self.busy {
            return;
        }
        let Some(password) = self.signin_password.clone() else {
            self.problem = Some("Sign in again to continue.");
            self.screen = Screen::SignIn;
            return;
        };
        let phrase = Zeroizing::new(self.phrase.text.clone());
        if phrase.trim().is_empty() {
            self.problem = Some("Enter your recovery phrase.");
            return;
        }
        self.phrase.clear();
        self.problem = None;
        let (session, dir, api, email, hello) =
            (self.session.clone(), self.dir.clone(), self.api.clone(), self.email.text.clone(), self.hello_ok);
        self.spawn(move || Done::Opened(flow::recover(&session, &dir, &api, &email, &password, &phrase, hello)));
    }

    /// Unlock: the typed password opens the keybag and is wiped at once.
    pub fn submit_unlock(&mut self) {
        let Some(bag) = self.keybag.clone() else { return };
        if self.busy {
            return;
        }
        let pw = Zeroizing::new(self.password.text.clone());
        self.password.clear();
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Opened(flow::unlock(&session, &dir, &bag, How::Password(pw))));
    }

    /// Unlock with Windows Hello: the prompt runs on the worker, the key is bound to the credential.
    pub fn unlock_hello(&mut self) {
        let Some(bag) = self.keybag.clone() else { return };
        if self.busy {
            return;
        }
        self.problem = None;
        #[cfg(debug_assertions)]
        if self.demo_hello {
            let dir = self.dir.clone();
            self.spawn(move || Done::Opened(crate::demo::unlock_hello(&dir, &bag)));
            return;
        }
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Opened(flow::unlock(&session, &dir, &bag, How::Hello)));
    }

    /// Take what workers finished. True when state changed.
    pub fn drain(&mut self) -> bool {
        let done: Vec<Done> = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        let changed = !done.is_empty();
        for d in done {
            self.busy = false;
            match d {
                Done::Auth(Ok(SignInOutcome::SignedIn)) | Done::Code(Ok(())) => {
                    self.problem = None;
                    self.screen = Screen::Recovery;
                }
                Done::Auth(Ok(SignInOutcome::SecondFactor)) => {
                    self.problem = None;
                    self.screen = Screen::SecondFactor;
                }
                Done::Auth(Err(f)) => {
                    self.signin_password = None;
                    self.problem = Some(f.words());
                }
                Done::Code(Err(f)) => self.problem = Some(f.words()),
                Done::Opened(Ok(o)) => self.opened(o),
                Done::Opened(Err(f)) => self.problem = Some(f.words()),
                Done::Changed { result, note, select, saved } => self.changed(result, note, select, saved),
            }
        }
        changed
    }

    fn opened(&mut self, o: Opened) {
        if o.keybag.is_some() {
            self.keybag = o.keybag;
        }
        self.signin_password = None;
        self.phrase.clear();
        self.code.clear();
        self.open = Some(o.vault);
        self.note = o.note.map(str::to_string);
        self.selected = None;
        self.filter = None;
        self.pane = Pane::Detail;
        self.problem = None;
        self.screen = Screen::Vault;
        self.touch();
        if std::mem::take(&mut self.quick_pending) {
            self.quick = true;
            self.quick_query.clear();
        }
    }

    /// A write or sync came back. Dropped when the vault locked meanwhile: nothing to show it in.
    fn changed(&mut self, result: Result<OpenVault, Fail>, note: Option<String>, select: Option<Uuid>, saved: bool) {
        if self.open.is_none() {
            return;
        }
        match result {
            Ok(vault) => {
                self.selected = select.and_then(|id| vault.items.iter().position(|(i, _)| *i == id));
                self.open = Some(vault);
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
            Err(f) => {
                // An edit stays open with the reason; anything else is a line in the sidebar.
                if self.pane == Pane::Edit {
                    self.problem = Some(f.words());
                } else {
                    self.note = Some(f.words().to_string());
                }
                self.confirm_delete = false;
            }
        }
    }

    /// Lock now: the plaintext goes from the window and, on a worker, from the session; the keybag stays.
    pub fn lock(&mut self) {
        // The window only shows "locked" once the session has really let go of its keys. A worker does it
        // (the session may be busy with the network); when none can start, try it here; when neither works the
        // vault stays open with the reason.
        let session = self.session.clone();
        let started = rune::task::spawn("pass-lock", move || flow::lock_session(&session)).is_ok();
        if !started && !flow::try_lock_session(&self.session) {
            self.problem = Some("Beebeeb couldn't lock the vault. It is still open; close the app to be safe.");
            return;
        }
        self.open = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.draft = Draft::blank();
        self.confirm_delete = false;
        self.gen_out.clear();
        self.import_preview = None;
        self.import_note = None;
        self.quick = false;
        self.quick_query.clear();
        self.search.clear();
        self.revealed.clear();
        self.password.clear();
        self.problem = None;
        self.note = None;
        self.clear_clip = true;
        self.screen = Screen::Locked;
    }

    /// Forget this account on this PC: the keybag and the offline copy go, the session ends.
    pub fn sign_out(&mut self) {
        Keybag::erase(&self.dir);
        Snapshot::erase(&self.dir);
        self.keybag = None;
        self.signin_password = None;
        self.open = None;
        self.selected = None;
        self.quick = false;
        self.search.clear();
        self.password.clear();
        self.phrase.clear();
        self.code.clear();
        self.problem = None;
        self.note = None;
        self.clear_clip = true;
        self.screen = Screen::Welcome;
        let session = self.session.clone();
        let _ = rune::task::spawn("pass-sign-out", move || flow::sign_out_session(&session));
    }

    /// Retry the server from an offline copy.
    pub fn resync(&mut self) {
        if self.busy {
            return;
        }
        self.touch();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let select = self.selected_id();
        self.spawn(move || {
            Done::Changed { result: flow::resync(&session, &dir), note: None, select, saved: false }
        });
    }

    fn selected_id(&self) -> Option<Uuid> {
        self.open.as_ref()?.items.get(self.selected?).map(|(id, _)| *id)
    }

    /// Writes need the server: an offline copy is read-only.
    fn writable(&mut self) -> Option<Uuid> {
        let open = self.open.as_ref()?;
        if !open.online {
            self.problem = Some(Fail::NotSaved.words());
            self.note = Some(Fail::NotSaved.words().to_string());
            return None;
        }
        Some(open.vault_id)
    }

    // -- auto-lock and the frame clock --------------------------------------------------------------------

    pub fn auto_lock_secs(&self) -> Option<f64> {
        AUTO_LOCK[self.auto_lock % AUTO_LOCK.len()]
    }

    pub fn cycle_auto_lock(&mut self) {
        self.auto_lock = (self.auto_lock + 1) % AUTO_LOCK.len();
        self.touch();
    }

    /// Everything the person can edit, folded to a number: a change means they are still here.
    fn fingerprint(&self) -> u64 {
        let mut n = self.selected.map_or(0, |i| i as u64 + 1) + (self.pane as u64) * 7 + u64::from(self.quick) * 11;
        let mut add = |e: &TextEdit| n = n.wrapping_mul(31).wrapping_add(e.text.len() as u64 * 17 + e.focus as u64);
        for e in [&self.search, &self.quick_query, &self.import_path, &self.draft.title, &self.draft.url, &self.draft.totp, &self.draft.notes] {
            add(e);
        }
        for f in &self.draft.fields {
            add(&f.name);
            add(&f.value);
        }
        n
    }

    /// One step of the clock: lock when idle for too long, note the wall clock for one-time codes.
    /// True when something the screen shows changed.
    pub fn tick(&mut self, now: f64, unix: u64) -> bool {
        self.now = now;
        let print = self.fingerprint();
        if print != self.print {
            self.print = print;
            self.touch();
        }
        if self.open.is_some() && self.auto_lock_secs().is_some_and(|limit| now - self.last_activity >= limit) {
            self.lock();
            return true;
        }
        let rolled = unix != self.unix;
        self.unix = unix;
        rolled && self.totp_shown()
    }

    /// Seconds until the clock must run again, or `None` when nothing is due.
    pub fn next_due(&self) -> Option<f64> {
        self.open.as_ref()?;
        let lock = self.auto_lock_secs().map(|l| (l - (self.now - self.last_activity)).max(0.1));
        let code = self.totp_shown().then_some(1.0);
        [lock, code].into_iter().flatten().reduce(f64::min)
    }

    fn totp_shown(&self) -> bool {
        self.pane == Pane::Detail && self.shown_item().is_some_and(|i| i.totp.is_some())
    }

    pub fn shown_item(&self) -> Option<&Item> {
        self.open.as_ref()?.items.get(self.selected?).map(|(_, i)| i)
    }

    /// The current one-time code and the seconds it has left, for the shown item.
    pub fn totp_now(&self) -> Option<(String, u64)> {
        let t = Totp::parse(self.shown_item()?.totp.as_deref()?).ok()?;
        Some((t.code_at(self.unix), t.remaining(self.unix)))
    }

    // -- list ----------------------------------------------------------------------------------------------

    /// Indices into the open vault's items that pass the type filter.
    pub fn visible(&self) -> Vec<usize> {
        let Some(open) = &self.open else { return vec![] };
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, item))| self.filter.is_none_or(|f| f == item.item_type))
            .filter(|(_, (_, item))| {
                let q = self.search.text.trim().to_lowercase();
                q.is_empty()
                    || item.title.to_lowercase().contains(&q)
                    || item.fields.iter().any(|f| f.kind != FieldKind::Hidden && f.value.to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn pick(&mut self, index: usize) {
        self.touch();
        self.revealed.clear();
        self.confirm_delete = false;
        self.selected = Some(index);
        self.pane = Pane::Detail;
    }

    pub fn set_filter(&mut self, kind: Option<ItemType>) {
        self.touch();
        self.filter = kind;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
    }

    // -- create, edit, delete ------------------------------------------------------------------------------

    pub fn new_item(&mut self) {
        self.touch();
        self.draft = Draft::new_of(self.filter.unwrap_or(ItemType::Login));
        self.problem = None;
        self.pane = Pane::Edit;
    }

    pub fn edit_item(&mut self) {
        let Some(open) = &self.open else { return };
        let Some((id, item)) = self.selected.and_then(|i| open.items.get(i)) else { return };
        self.draft = Draft::from_item(*id, item);
        self.touch();
        self.problem = None;
        self.pane = Pane::Edit;
    }

    pub fn cancel_edit(&mut self) {
        self.touch();
        self.draft = Draft::blank();
        self.problem = None;
        self.pane = Pane::Detail;
    }

    pub fn save_item(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let item = match self.draft.to_item(now_ms()) {
            Ok(i) => i,
            Err(words) => {
                self.problem = Some(words);
                return;
            }
        };
        let Some(vault) = self.writable() else { return };
        let id = self.draft.id.unwrap_or_else(Uuid::new_v4);
        self.problem = None;
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Changed {
            result: flow::save(&session, &dir, vault, id, item),
            note: None,
            select: Some(id),
            saved: true,
        });
    }

    /// Delete asks twice: the first press arms it, the second removes the item.
    pub fn delete_item(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        if !self.confirm_delete {
            self.confirm_delete = true;
            return;
        }
        let Some(id) = self.selected_id() else { return };
        let Some(vault) = self.writable() else { return };
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.spawn(move || Done::Changed {
            result: flow::delete(&session, &dir, vault, id),
            note: None,
            select: None,
            saved: false,
        });
    }

    // -- generator -----------------------------------------------------------------------------------------

    pub fn regenerate(&mut self) {
        self.touch();
        self.gen_out = self.gen_opts.generate().unwrap_or_default();
    }

    pub fn open_generator(&mut self) {
        self.pane = Pane::Generator;
        self.regenerate();
    }

    /// Put a fresh password in the editor's nth field.
    pub fn generate_into(&mut self, n: usize) {
        self.touch();
        if let (Ok(pw), Some(f)) = (self.gen_opts.generate(), self.draft.fields.get_mut(n)) {
            f.value.replace_text(pw);
        }
    }

    // -- import --------------------------------------------------------------------------------------------

    pub fn open_import(&mut self) {
        self.touch();
        self.import_preview = None;
        self.import_note = None;
        self.pane = Pane::Import;
    }

    pub fn preview_import(&mut self) {
        self.touch();
        match importer::read_and_parse(self.import_format, &self.import_path.text) {
            Ok(i) => {
                self.import_note = None;
                self.import_preview = Some(i);
            }
            Err(words) => {
                self.import_note = Some(words.to_string());
                self.import_preview = None;
            }
        }
    }

    pub fn confirm_import(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let Some(vault) = self.writable() else { return };
        let Some(import) = self.import_preview.take() else { return };
        let total = import.items.len();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        self.import_note = Some(format!("Importing {total} items…"));
        self.spawn(move || {
            let done = flow::import(&session, &dir, vault, import.items);
            let (added, failed) = (done.added, done.failed);
            let note = if failed == 0 {
                format!("Imported {added} items.")
            } else {
                format!("Imported {added} of {total} items; {failed} couldn't be saved. Import the file again to add them.")
            };
            Done::Changed { result: done.vault, note: Some(note), select: None, saved: false }
        });
    }

    // -- quick access --------------------------------------------------------------------------------------

    pub fn quick_matches(&self) -> Vec<usize> {
        let Some(open) = &self.open else { return vec![] };
        let q = self.quick_query.text.trim().to_lowercase();
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, it))| {
                q.is_empty()
                    || it.title.to_lowercase().contains(&q)
                    || it.urls.iter().any(|u| u.to_lowercase().contains(&q))
            })
            .map(|(i, _)| i)
            .take(8)
            .collect()
    }

    pub fn open_quick(&mut self, tx: &mut Tx) {
        if self.open.is_some() {
            self.touch();
            self.quick = true;
            self.quick_query.clear();
            tx.resize_window(QUICK_SIZE);
        } else {
            self.quick_pending = true;
        }
    }

    pub fn close_quick(&mut self, tx: &mut Tx) {
        if self.quick {
            self.quick = false;
            self.quick_query.clear();
            tx.resize_window(MAIN_SIZE);
        }
        self.quick_pending = false;
    }

    /// Copy a field of an item for the clipboard timer; `hidden` picks the first hidden field, else the first plain one.
    pub fn copy_value(&self, index: usize, hidden: bool) -> Option<String> {
        let item = &self.open.as_ref()?.items.get(index)?.1;
        item.fields.iter().find(|f| (f.kind == FieldKind::Hidden) == hidden).map(|f| f.value.clone())
    }
}

pub fn copy_secret(tx: &mut Tx, value: String) {
    let _ = tx.copy_secret(value, Duration::from_secs(CLIPBOARD_SECS));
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
    if s.quick && ev.key == rune::Key::Escape {
        s.close_quick(tx);
        return true;
    }
    false
}

fn setup(s: &mut State, waker: Waker) {
    s.waker = Some(waker);
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.drain();
    changed |= s.tick(now, unix_now());
    if std::mem::take(&mut s.clear_clip) {
        tx.clear_secret_clipboard();
        tx.resize_window(MAIN_SIZE);
    }
    if let Some(secs) = s.next_due() {
        tx.wake_after(Duration::from_secs_f64(secs));
    }
    changed
}

pub fn run() {
    let spec = AppSpec::<State> {
        fonts: FONTS,
        families: FAMILIES,
        min_size: Some((480.0, 400.0)),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Beebeeb Pass", MAIN_SIZE, State::new, crate::ui::view)
    };
    let app = App::new(spec).global_shortcut("ctrl+shift+\\", on_global_shortcut);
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
        State::with(dir.to_path_buf(), Net::new(server.clone()), "http://test/api".into(), false)
    }

    fn field(name: &str, kind: FieldKind, value: &str) -> Field {
        Field { id: Uuid::new_v4().to_string(), name: name.into(), kind, value: value.into(), requestable: false }
    }

    /// Five items, as the old sample vault had, saved through the server.
    fn seed(s: &mut State) {
        let mut github = Item::new(ItemType::Login, "GitHub", 1);
        github.fields = vec![field("Username", FieldKind::Text, "guus@beebeeb.io"), field("Password", FieldKind::Hidden, "correct-horse")];
        github.totp = Some("otpauth://totp/GitHub".into());
        let mut hetzner = Item::new(ItemType::Login, "Hetzner Cloud", 1);
        hetzner.fields = vec![field("Username", FieldKind::Text, "ops"), field("Password", FieldKind::Hidden, "tr0ub4dor&3-xkcd-936")];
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

    /// First sign-in on a PC: the OPAQUE step is skipped (a session token is adopted), the recovery step is real.
    fn sign_in_with(server: &Server, dir: &std::path::Path, phrase: &str) -> State {
        let mut s = app(server, dir);
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase.into();
        s.submit_recovery();
        assert!(s.busy, "the recovery step runs on a worker and returns at once");
        settle(&mut s);
        s
    }

    fn signed_in() -> (State, Server, PathBuf, String) {
        let server = Server::default();
        let dir = temp_dir();
        let (phrase, _) = generate_recovery_phrase().unwrap();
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

    #[test]
    fn first_sign_in_creates_personal_writes_the_keybag_and_keeps_secrets_off_disk_and_server() {
        let (s, server, dir, _) = signed_in();
        assert_eq!(s.open.as_ref().unwrap().name, "Personal");
        assert_eq!(s.visible().len(), 5);
        assert!(s.password.text.is_empty() && s.signin_password.is_none() && s.phrase.text.is_empty());
        assert!(s.keybag.is_some());
        let mut on_disk = String::new();
        for f in ["account.json", "cache.json"] {
            on_disk += &std::fs::read_to_string(dir.join(f)).unwrap();
        }
        for secret in ["GitHub", "Hetzner", "tr0ub4dor", "4111", "Personal", "tok-1", "hunter2"] {
            assert!(!on_disk.contains(secret), "{secret} reached the disk");
            assert!(!server.stored_text().contains(secret), "{secret} reached the server");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_recovery_phrase_of_another_account_opens_nothing_and_writes_nothing() {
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
        assert!(!s.session.lock().unwrap().is_unlocked(), "the session still holds the keys");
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
        assert!(!s.busy && server.calls() == calls, "an offline edit must not pretend to save");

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
        assert_ne!(s.fingerprint(), before, "typing in search counts as activity");
        s.sign_out();
        assert!(s.search.text.is_empty(), "sign out must clear the search box");
        assert_eq!(s.screen, Screen::Welcome);
        assert!(s.keybag.is_none() && s.open.is_none());
        assert!(Keybag::load(&dir).is_none() && Snapshot::load(&dir).is_none());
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
        assert!(!server.stored_text().contains("Router") && !server.stored_text().contains("s3cret"));
        s.edit_item();
        s.draft.title.text = "Router (office)".into();
        s.save_item();
        settle(&mut s);
        s.lock();
        unlock_with(&mut s, "hunter2");
        let titles: Vec<_> = s.open.as_ref().unwrap().items.iter().map(|(_, i)| i.title.clone()).collect();
        assert!(titles.contains(&"Router (office)".to_string()) && !titles.contains(&"Router".to_string()));
        s.selected = titles.iter().position(|t| t.starts_with("Router"));
        s.delete_item();
        assert_eq!(s.open.as_ref().unwrap().items.len(), 6, "the first press only arms the delete");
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
        s.auto_lock = 3; // never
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
        assert_eq!(s.copy_value(i, true).as_deref(), Some("tr0ub4dor&3-xkcd-936"));
        s.lock();
        s.quick_pending = true;
        unlock_with(&mut s, "hunter2");
        assert!(s.quick && !s.quick_pending);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_screen_lays_out() {
        let (s, _server, dir, _) = signed_in();
        let mut rt = Runtime::new(s, crate::ui::view, MAIN_SIZE, Env { system_dark: false, scale: 1.0 });
        for (screen, pane, quick) in [
            (Screen::Welcome, Pane::Detail, false),
            (Screen::SignIn, Pane::Detail, false),
            (Screen::SecondFactor, Pane::Detail, false),
            (Screen::Recovery, Pane::Detail, false),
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
        rt.state.open = None;
        rt.state.screen = Screen::Locked;
        rt.frame(0.0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
