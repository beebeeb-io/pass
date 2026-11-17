//! The window: state and what a press does. Screens are drawn in `ui`.
//!
//! Welcome and sign-in are Drive's frames (DW-A01, DW-A02) reduced to what exists before sync: the account
//! email and password are taken and the password seals a local vault (`store`); no server is called. Unlock is
//! the lock screen. The key derivation (Argon2) runs on a worker thread and reports back through `inbox`, so
//! the window never freezes on it. An auto-lock timer, the quick-access panel on Ctrl+Shift+\ and the item
//! editor, generator and importer all live in `State`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use beebeeb_pass::generator::GeneratorOptions;
use beebeeb_pass::model::{FieldKind, Item, ItemType};
use beebeeb_pass::totp::Totp;
use beebeeb_pass_import::Import;
use rune::{App, AppHandle, AppSpec, KeyEvent, TextEdit, Tx, Waker};
use uuid::Uuid;

use crate::draft::Draft;
use crate::importer::{self, Format};
use crate::store::{OpenVault, SealedVault, UnlockError, sample_items};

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
    Opened { sealed: Option<SealedVault>, result: Result<OpenVault, UnlockError> },
}

pub struct State {
    pub screen: Screen,
    pub email: TextEdit,
    pub password: TextEdit,
    pub sealed: Option<Arc<SealedVault>>,
    pub open: Option<OpenVault>,
    pub problem: Option<&'static str>,
    /// A derivation is running on a worker thread.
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
        State {
            screen: Screen::Welcome,
            email: TextEdit::default(),
            password: TextEdit::default().secure(),
            sealed: None,
            open: None,
            problem: None,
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
            auto_lock: 1,
            last_activity: 0.0,
            now: 0.0,
            unix: unix_now(),
            clear_clip: false,
            print: 0,
        }
    }

    pub fn touch(&mut self) {
        self.last_activity = self.now;
    }

    pub fn go_sign_in(&mut self) {
        self.problem = None;
        self.screen = Screen::SignIn;
    }

    // -- unlock, off the UI thread ------------------------------------------------------------------------

    fn spawn_derive(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        self.busy = true;
        let inbox = self.inbox.clone();
        let waker = self.waker.clone();
        let started = rune::task::spawn("pass-derive", move || {
            let done = work();
            inbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(done);
            if let Some(w) = waker {
                w();
            }
        });
        if started.is_err() {
            self.busy = false;
            self.problem = Some("Beebeeb couldn't start the unlock. Try again.");
        }
    }

    /// Sign-in: the password seals the scaffold's local vault, then the vault opens with it.
    pub fn sign_in(&mut self) {
        if self.busy {
            return;
        }
        if self.email.text.trim().is_empty() || self.password.text.is_empty() {
            self.problem = Some("Enter your email and password.");
            return;
        }
        let mut pw = self.password.text.clone();
        self.password.clear();
        self.problem = None;
        let now = now_ms();
        self.spawn_derive(move || {
            let out = match SealedVault::create(&pw, "Personal", sample_items(now)) {
                Ok(sealed) => {
                    let result = sealed.unlock(&pw);
                    Done::Opened { sealed: Some(sealed), result }
                }
                Err(_) => Done::Opened { sealed: None, result: Err(UnlockError::Failed) },
            };
            zeroize::Zeroize::zeroize(&mut pw);
            out
        });
    }

    /// Unlock: the typed password is tried against the sealed vault and wiped at once.
    pub fn submit_unlock(&mut self) {
        let Some(sealed) = self.sealed.clone() else { return };
        if self.busy {
            return;
        }
        let mut pw = self.password.text.clone();
        self.password.clear();
        self.problem = None;
        self.spawn_derive(move || {
            let result = sealed.unlock(&pw);
            zeroize::Zeroize::zeroize(&mut pw);
            Done::Opened { sealed: None, result }
        });
    }

    /// Take what workers finished. True when state changed.
    pub fn drain(&mut self) -> bool {
        let done: Vec<Done> = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        let changed = !done.is_empty();
        for d in done {
            self.busy = false;
            let Done::Opened { sealed, result } = d;
            if let Some(s) = sealed {
                self.sealed = Some(Arc::new(s));
            }
            match result {
                Ok(open) => {
                    self.open = Some(open);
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
                Err(UnlockError::WrongPassword) => self.problem = Some("That password isn't right."),
                Err(UnlockError::Failed) => {
                    self.problem = Some("Beebeeb couldn't open the vault. Nothing was unlocked.");
                }
            }
        }
        changed
    }

    /// Lock now: the plaintext goes, the sealed vault stays.
    pub fn lock(&mut self) {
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
        self.revealed.clear();
        self.password.clear();
        self.problem = None;
        self.clear_clip = true;
        self.screen = Screen::Locked;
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
        for e in [&self.quick_query, &self.import_path, &self.draft.title, &self.draft.url, &self.draft.totp, &self.draft.notes] {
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
        let item = match self.draft.to_item(now_ms()) {
            Ok(i) => i,
            Err(words) => {
                self.problem = Some(words);
                return;
            }
        };
        let (Some(open), Some(sealed)) = (&mut self.open, &mut self.sealed) else { return };
        let id = self.draft.id.unwrap_or_else(Uuid::new_v4);
        if open.put(Arc::make_mut(sealed), id, item).is_err() {
            self.problem = Some("Beebeeb couldn't seal that item. Nothing was saved.");
            return;
        }
        self.selected = open.items.iter().position(|(i, _)| *i == id);
        self.draft = Draft::blank();
        self.problem = None;
        self.revealed.clear();
        self.pane = Pane::Detail;
    }

    /// Delete asks twice: the first press arms it, the second removes the item.
    pub fn delete_item(&mut self) {
        self.touch();
        if !self.confirm_delete {
            self.confirm_delete = true;
            return;
        }
        let (Some(open), Some(sealed)) = (&mut self.open, &mut self.sealed) else { return };
        if let Some(id) = self.selected.and_then(|i| open.items.get(i)).map(|(id, _)| *id) {
            open.delete(Arc::make_mut(sealed), id);
        }
        self.confirm_delete = false;
        self.selected = None;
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
        let Some(import) = self.import_preview.take() else { return };
        let (Some(open), Some(sealed)) = (&mut self.open, &mut self.sealed) else { return };
        let sealed = Arc::make_mut(sealed);
        let total = import.items.len();
        let mut added = 0;
        for item in import.items {
            if open.put(sealed, Uuid::new_v4(), item).is_ok() {
                added += 1;
            }
        }
        self.import_note = Some(if added == total {
            format!("Imported {added} items.")
        } else {
            format!("Imported {added} of {total} items; {} couldn't be sealed.", total - added)
        });
        self.selected = None;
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
    use rune::{Env, Runtime};

    /// Wait for the worker thread, as the frame loop would.
    fn settle(s: &mut State) {
        for _ in 0..600 {
            if !s.busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
            s.drain();
        }
        panic!("the worker never finished");
    }

    fn signed_in() -> State {
        let mut s = State::new();
        s.email.text = "guus@beebeeb.io".into();
        s.password.text = "hunter2".into();
        s.sign_in();
        assert!(s.busy, "sign-in starts a worker and returns at once");
        settle(&mut s);
        s
    }

    #[test]
    fn sign_in_opens_the_vault_and_wipes_the_password() {
        let s = signed_in();
        assert_eq!(s.screen, Screen::Vault);
        assert!(s.password.text.is_empty());
        assert_eq!(s.visible().len(), 5);
    }

    #[test]
    fn lock_drops_plaintext_and_a_wrong_password_stays_locked() {
        let mut s = signed_in();
        s.pick(0);
        s.lock();
        assert!(s.open.is_none() && s.selected.is_none() && s.clear_clip);
        s.password.text = "nope".into();
        s.submit_unlock();
        assert!(s.password.text.is_empty());
        settle(&mut s);
        assert_eq!(s.screen, Screen::Locked);
        assert!(s.problem.is_some());
        s.password.text = "hunter2".into();
        s.submit_unlock();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault);
    }

    #[test]
    fn filter_narrows_the_list() {
        let mut s = signed_in();
        s.set_filter(Some(ItemType::Login));
        assert_eq!(s.visible().len(), 2);
    }

    #[test]
    fn create_edit_delete_round_trip_through_a_relock() {
        let mut s = signed_in();
        s.new_item();
        s.draft.title.text = "Router".into();
        s.draft.fields[1].value.text = "s3cret".into();
        s.draft.add_field(FieldKind::Hidden);
        s.draft.fields[2].name.text = "PIN".into();
        s.draft.fields[2].value.text = "0000".into();
        s.draft.totp.text = "JBSWY3DPEHPK3PXP".into();
        s.save_item();
        assert_eq!(s.pane, Pane::Detail);
        assert_eq!(s.shown_item().unwrap().title, "Router");
        s.edit_item();
        s.draft.title.text = "Router (office)".into();
        s.save_item();
        s.lock();
        s.password.text = "hunter2".into();
        s.submit_unlock();
        settle(&mut s);
        let titles: Vec<_> = s.open.as_ref().unwrap().items.iter().map(|(_, i)| i.title.clone()).collect();
        assert!(titles.contains(&"Router (office)".to_string()) && !titles.contains(&"Router".to_string()));
        s.selected = titles.iter().position(|t| t.starts_with("Router"));
        s.delete_item();
        assert_eq!(s.open.as_ref().unwrap().items.len(), 6, "the first press only arms the delete");
        s.delete_item();
        assert_eq!(s.open.as_ref().unwrap().items.len(), 5);
    }

    #[test]
    fn totp_shows_a_code_and_a_countdown() {
        let mut s = signed_in();
        s.new_item();
        s.draft.title.text = "Z".into();
        // RFC 6238 test secret: at t=59 the 6-digit SHA-1 code is 287082.
        s.draft.totp.text = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
        s.save_item();
        s.unix = 59;
        assert_eq!(s.totp_now(), Some(("287082".to_string(), 1)));
    }

    #[test]
    fn idle_vault_locks_itself_and_activity_defers_it() {
        let mut s = signed_in();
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
    }

    #[test]
    fn typing_counts_as_activity() {
        let mut s = signed_in();
        s.auto_lock = 0;
        s.new_item();
        s.tick(50.0, 1);
        s.draft.title.text.push('a');
        s.tick(100.0, 2); // 50 s since the last change: still open
        assert!(s.open.is_some());
    }

    #[test]
    fn generator_and_import_flow() {
        let mut s = signed_in();
        s.open_generator();
        assert_eq!(s.gen_out.len(), s.gen_opts.length);
        let dir = std::env::temp_dir().join(format!("bbpass-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("bw.json");
        std::fs::write(&file, r#"{"encrypted":false,"items":[{"type":2,"name":"Imported note","notes":"x"},{"type":9,"name":"Odd"}]}"#).unwrap();
        s.open_import();
        s.import_path.text = file.to_string_lossy().into_owned();
        s.preview_import();
        let p = &s.import_preview.as_ref().expect("preview").preview;
        assert_eq!((p.note, p.skipped.len()), (1, 1));
        assert!(!p.skipped[0].reason.is_empty());
        s.confirm_import();
        assert_eq!(s.open.as_ref().unwrap().items.len(), 6);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quick_search_and_pending_open_after_unlock() {
        let mut s = signed_in();
        s.quick_query.text = "hetz".into();
        assert_eq!(s.quick_matches().len(), 1);
        let i = s.quick_matches()[0];
        assert_eq!(s.copy_value(i, true).as_deref(), Some("tr0ub4dor&3-xkcd-936"));
        s.lock();
        s.quick_pending = true;
        s.password.text = "hunter2".into();
        s.submit_unlock();
        settle(&mut s);
        assert!(s.quick && !s.quick_pending);
    }

    #[test]
    fn every_screen_lays_out() {
        // One Argon2 run; every screen is then laid out from the same runtime.
        let mut rt = Runtime::new(signed_in(), crate::ui::view, MAIN_SIZE, Env { system_dark: false, scale: 1.0 });
        for (screen, pane, quick) in [
            (Screen::Welcome, Pane::Detail, false),
            (Screen::SignIn, Pane::Detail, false),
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
    }
}
