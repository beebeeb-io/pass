//! The app side of the browser link: a listener on the per-user pipe, one thread per connection.
//!
//! The host (`beebeeb-pass-nm`) says `hello` first; the app checks the origin and the caller's image,
//! then either pairs (needs an account and an open app, both sides confirm a 6-digit code) or opens an
//! encrypted channel for a paired browser. Pair keys are sealed by the platform: DPAPI inside
//! `browser-pairs.json` on Windows, the Keychain on macOS, the Secret Service on Linux (none: no pairing). The unlock secrets are fetched through `secrets()` at send time only.
//!
//! Lock order: a connection's writer mutex may be held while taking the state mutex, never the reverse.
// Not wired into the window yet (task 07).
#![allow(dead_code)]

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use beebeeb_pass::pair::{
    AppHandshake, AppState, Channel, Inner, PairRecord, PendingPair, Reason, Side, Wire, new_nonce,
};
use beebeeb_pass_nm::frame;
use beebeeb_pass_nm::ipc::{Ipc, Listener, Platform, Stream};
use beebeeb_pass_nm::{allowed_origin, endpoint, trust};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

pub use beebeeb_pass::pair::Handoff;

#[cfg(test)]
mod peer_tests;
#[cfg(test)]
mod tests;

const PAIRS_FILE: &str = "browser-pairs.json";
const PAIR_TIMEOUT: Duration = Duration::from_secs(120);

type PlatStream = <Platform as Ipc>::Stream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserEvent {
    /// A paired browser locked: lock the app.
    Lock,
    /// A paired browser signed out: sign the app out.
    SignedOut,
    /// A paired browser asks for an unlock while the app is locked: raise the window, ask for Hello.
    RequestUnlock,
    /// A pairing waits for the person's yes or no (see `pending`).
    PairPrompt,
    /// The pending pairing, the paired list or what is connected changed.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairPrompt {
    pub conn: u64,
    pub browser: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedBrowser {
    pub pair_id: Uuid,
    pub browser: String,
    pub created_ms: i64,
}

type Notify = Box<dyn Fn(BrowserEvent) + Send + Sync>;
type Secrets = Box<dyn Fn() -> Option<Handoff> + Send + Sync>;

pub struct Browsers {
    shared: Arc<Shared<PlatStream>>,
}

impl Browsers {
    /// Load the pair records from `dir` and start listening. When another process already owns the
    /// endpoint the service runs without a listener (nothing can connect to this one).
    pub fn start(dir: PathBuf, notify: Notify, secrets: Secrets) -> Browsers {
        #[cfg(test)]
        let store = tests::mem_store(); // no Secret Service on a headless Linux runner
        #[cfg(not(test))]
        let store = platform_store();
        Self::start_with(dir, notify, secrets, store)
    }

    fn start_with(
        dir: PathBuf,
        notify: Notify,
        secrets: Secrets,
        store: Arc<dyn SecretStore>,
    ) -> Browsers {
        let shared = Arc::new(Shared::new(dir, notify, secrets, store));
        match Platform::listen(&endpoint()) {
            Ok(listener) => {
                let s = shared.clone();
                std::thread::spawn(move || s.accept_loop(listener));
            }
            Err(e) => eprintln!("beebeeb-pass: browser link not listening: {e}"),
        }
        Browsers { shared }
    }

    pub fn set_account(&self, email: Option<String>) {
        lock(&self.shared.st).email = email.map(|e| e.trim().to_lowercase());
    }

    /// The app's state changed: tell every open channel. `SignedOut` also deletes every record.
    pub fn set_state(&self, app: AppState) {
        self.shared.set_state(app);
    }

    /// The extension asked for an unlock and the lock screen is the way in: every open channel hears `Locked` once
    /// more, so the browser shows the unlock prompt of the window that just came forward. `st.app` stays as it is.
    pub fn unlock_in_window(&self) {
        self.shared.unlock_in_window();
    }

    /// The pairing waiting for the person, once the code is known.
    pub fn pending(&self) -> Option<PairPrompt> {
        let st = lock(&self.shared.st);
        let p = st.pending.as_ref()?;
        (!p.code.is_empty()).then(|| PairPrompt {
            conn: p.conn,
            browser: p.browser.clone(),
            code: p.code.clone(),
        })
    }

    /// The person's answer in the app. `no` ends the pairing at once; `yes` completes it when the
    /// extension has confirmed too.
    pub fn confirm(&self, conn: u64, yes: bool) {
        self.shared.confirm(conn, yes);
    }

    pub fn paired(&self) -> Vec<PairedBrowser> {
        lock(&self.shared.st)
            .records
            .iter()
            .map(|s| PairedBrowser {
                pair_id: s.record.pair_id,
                browser: s.browser.clone(),
                created_ms: s.record.created_ms,
            })
            .collect()
    }

    /// A paired browser has its channel open now.
    pub fn connected(&self) -> bool {
        let st = lock(&self.shared.st);
        st.open
            .values()
            .any(|p| st.records.iter().any(|s| s.record.pair_id == *p))
    }

    /// A paired browser has no channel open now: a sign-out does not reach it.
    pub fn any_closed(&self) -> bool {
        let st = lock(&self.shared.st);
        st.records
            .iter()
            .any(|s| !st.open.values().any(|p| *p == s.record.pair_id))
    }

    /// End one pairing: tell the browser, delete the record.
    pub fn unpair(&self, pair_id: Uuid) {
        self.shared.unpair(pair_id);
    }
}

// ---- Shared state -------------------------------------------------------------------------------

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Stored {
    record: PairRecord,
    browser: String,
}

struct Pend {
    conn: u64,
    /// Which pairing attempt: the timeout only ends the attempt it was started for.
    gen_: u64,
    browser: String,
    /// Empty until the reveal arrived and the code is known.
    code: String,
    decision: Option<bool>,
}

/// One connection's write side. The channel is here so sealing and writing stay in `seq` order.
struct Writer<S> {
    stream: S,
    chan: Option<Channel>,
    pair_id: Option<Uuid>,
    account: [u8; 32],
}

impl<S: Stream> Writer<S> {
    fn put(&mut self, wire: &Wire) -> io::Result<()> {
        let body = serde_json::to_vec(wire).map_err(io::Error::other)?;
        frame::write(&mut self.stream, &body)
    }

    fn put_inner(&mut self, inner: &Inner) -> io::Result<()> {
        let chan = self
            .chan
            .as_mut()
            .ok_or_else(|| io::Error::other("no channel"))?;
        let wire = chan.seal(inner).map_err(io::Error::other)?;
        self.put(&wire)
    }
}

type Conn<S> = Arc<Mutex<Writer<S>>>;

struct State<S> {
    email: Option<String>,
    app: AppState,
    records: Vec<Stored>,
    conns: HashMap<u64, Conn<S>>,
    /// The pair whose channel is open, per connection: known here without waiting for a writer.
    open: HashMap<u64, Uuid>,
    pending: Option<Pend>,
    /// A lock/sign-out that arrived from this connection: its own broadcast skips it (never echoed).
    skip: Option<(u64, AppState)>,
    next_conn: u64,
    next_gen: u64,
}

struct Shared<S: Stream> {
    st: Mutex<State<S>>,
    cv: Condvar,
    /// Serialises broadcasts so two state changes reach every channel in the same order.
    bcast: Mutex<()>,
    dir: PathBuf,
    notify: Notify,
    secrets: Secrets,
    store: Arc<dyn SecretStore>,
}

impl<S: Stream> Shared<S> {
    fn new(dir: PathBuf, notify: Notify, secrets: Secrets, store: Arc<dyn SecretStore>) -> Self {
        let records = load_records(&dir.join(PAIRS_FILE), store.as_ref());
        Shared {
            st: Mutex::new(State {
                email: None,
                app: AppState::Locked,
                records,
                conns: HashMap::new(),
                open: HashMap::new(),
                pending: None,
                skip: None,
                next_conn: 1,
                next_gen: 1,
            }),
            cv: Condvar::new(),
            bcast: Mutex::new(()),
            dir,
            notify,
            secrets,
            store,
        }
    }

    fn emit(&self, e: BrowserEvent) {
        (self.notify)(e);
    }

    fn save(&self, st: &State<S>) -> io::Result<()> {
        save_records(&self.dir.join(PAIRS_FILE), &st.records, self.store.as_ref())
    }

    /// The unlock message for a record of `account`, built now from the app's live secrets.
    fn unlock_for(&self, account: &[u8; 32]) -> Option<Inner> {
        (self.secrets)()
            .filter(|h| &h.account == account)
            .map(Inner::Unlock)
    }

    fn accept_loop<L: Listener<Stream = S>>(self: Arc<Self>, listener: L) {
        while let Ok(stream) = listener.accept() {
            let id = {
                let mut st = lock(&self.st);
                let id = st.next_conn;
                st.next_conn += 1;
                id
            };
            let s = self.clone();
            std::thread::spawn(move || s.serve(id, stream));
        }
    }

    /// Tell every open channel the app is locked, once more, without changing `st.app`: the extension then knows Pass
    /// asks for the unlock in its own window (the lock screen showed). Same order as `set_state`: the broadcast lock,
    /// then each channel in turn.
    fn unlock_in_window(&self) {
        let _order = lock(&self.bcast);
        let targets: Vec<_> = {
            let st = lock(&self.st);
            st.conns.iter().map(|(id, c)| (*id, c.clone())).collect()
        };
        for (_id, conn) in targets {
            let mut w = lock(&conn);
            if w.chan.is_none() {
                continue;
            }
            let _ = w.put_inner(&Inner::State(AppState::Locked));
        }
    }

    fn set_state(&self, app: AppState) {
        let _order = lock(&self.bcast);
        let (targets, skip, cleared) = {
            let mut st = lock(&self.st);
            st.app = app;
            let skip = st.skip.take().filter(|s| s.1 == app).map(|s| s.0);
            let mut cleared = false;
            if app == AppState::SignedOut && !st.records.is_empty() {
                st.records.clear();
                let _ = self.save(&st);
                cleared = true;
            }
            let targets: Vec<_> = st.conns.iter().map(|(id, c)| (*id, c.clone())).collect();
            (targets, skip, cleared)
        };
        for (id, conn) in targets {
            let mut w = lock(&conn);
            if w.chan.is_none() {
                continue;
            }
            let echo = Some(id) == skip;
            let _ = match app {
                AppState::Open => w.put_inner(&Inner::State(AppState::Open)).and_then(|()| {
                    match self.unlock_for(&w.account) {
                        Some(u) => w.put_inner(&u),
                        None => Ok(()),
                    }
                }),
                AppState::Locked if !echo => w.put_inner(&Inner::Lock),
                AppState::SignedOut if !echo => w.put_inner(&Inner::SignedOut),
                _ => Ok(()),
            };
            if app == AppState::SignedOut {
                w.chan = None;
                w.pair_id = None;
            }
        }
        if cleared {
            self.emit(BrowserEvent::Changed);
        }
    }

    fn confirm(&self, conn: u64, yes: bool) {
        let declined = {
            let mut st = lock(&self.st);
            match st.pending.as_mut() {
                Some(p) if p.conn == conn && !p.code.is_empty() => {
                    if yes {
                        p.decision = Some(true);
                        self.cv.notify_all();
                        return;
                    }
                    st.pending = None;
                    self.cv.notify_all();
                    st.conns.get(&conn).cloned()
                }
                _ => return,
            }
        };
        if let Some(c) = declined {
            let _ = lock(&c).put(&Wire::Refused {
                reason: Reason::Declined,
            });
        }
        self.emit(BrowserEvent::Changed);
    }

    fn unpair(&self, pair_id: Uuid) {
        let targets: Vec<_> = {
            let mut st = lock(&self.st);
            let before = st.records.len();
            st.records.retain(|s| s.record.pair_id != pair_id);
            if st.records.len() == before {
                return;
            }
            let _ = self.save(&st);
            st.conns.values().cloned().collect()
        };
        for c in targets {
            let mut w = lock(&c);
            if w.pair_id == Some(pair_id) {
                let _ = w.put_inner(&Inner::Unpair);
                w.chan = None;
                w.pair_id = None;
            }
        }
        self.emit(BrowserEvent::Changed);
    }

    // ---- One connection ----

    fn serve(self: Arc<Self>, id: u64, mut stream: S) {
        let Ok(write_half) = stream.try_clone() else {
            return;
        };
        let conn: Conn<S> = Arc::new(Mutex::new(Writer {
            stream: write_half,
            chan: None,
            pair_id: None,
            account: [0; 32],
        }));
        let Some(browser) = self.hello(&mut stream) else {
            return;
        };
        lock(&self.st).conns.insert(id, conn.clone());
        self.session(id, &browser, &conn, &mut stream);
        let was_pending = {
            let mut st = lock(&self.st);
            st.conns.remove(&id);
            if st.skip.is_some_and(|s| s.0 == id) {
                st.skip = None;
            }
            let mine = st.pending.as_ref().is_some_and(|p| p.conn == id);
            if mine {
                st.pending = None;
                self.cv.notify_all();
            }
            mine
        };
        if was_pending {
            self.emit(BrowserEvent::Changed);
        }
    }

    /// `hello` first, an allowed origin, a caller that is the host. Anything else: close, say nothing.
    fn hello(&self, stream: &mut S) -> Option<String> {
        let first = frame::read(stream).ok().flatten()?;
        let Wire::Hello {
            v: 1,
            origin,
            browser,
        } = serde_json::from_slice(&first).ok()?
        else {
            return None;
        };
        let app_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let host = app_dir.join(trust::HOST_EXE);
        if !allowed_origin(&origin) && !crate::ext_links::firefox_hello_allowed(&origin, &host) {
            return None;
        }
        let peer = stream.peer().ok()?;
        let trusted = trust::check_host(&peer, &app_dir).is_trusted();
        if trusted && origin == crate::ext_links::FIREFOX_ID {
            crate::ext_links::mark_firefox_paired();
        }
        trusted.then_some(browser)
    }

    fn session(self: &Arc<Self>, id: u64, browser: &str, conn: &Conn<S>, stream: &mut S) {
        enum Step {
            Idle,
            Reveal(AppHandshake),
            Confirm(PendingPair, u64),
        }
        let mut step = Step::Idle;
        loop {
            let Some(wire) = read_wire(stream) else {
                return;
            };
            step = match (step, wire) {
                (Step::Idle, commit @ Wire::PairCommit { .. }) => {
                    match self.begin_pair(id, browser, conn, &commit) {
                        Some((hs, gen_)) => {
                            self.watchdog(id, gen_, conn.clone());
                            Step::Reveal(hs)
                        }
                        None => return,
                    }
                }
                (Step::Reveal(hs), reveal @ Wire::PairReveal { .. }) => {
                    let gen_ = match lock(&self.st).pending.as_ref() {
                        Some(p) if p.conn == id => p.gen_,
                        _ => return,
                    };
                    match hs.on_reveal(&reveal) {
                        Ok(p) => {
                            self.show_code(id, &p.code());
                            Step::Confirm(p, gen_)
                        }
                        Err(_) => {
                            self.drop_pending(id);
                            let _ = lock(conn).put(&Wire::Refused {
                                reason: Reason::Mismatch,
                            });
                            return;
                        }
                    }
                }
                (Step::Confirm(mut p, gen_), Wire::PairConfirm { mac }) => {
                    if p.verify_peer(&mac).is_err() {
                        self.drop_pending(id);
                        let _ = lock(conn).put(&Wire::Refused {
                            reason: Reason::Mismatch,
                        });
                        return;
                    }
                    if !self.finish_pair(id, gen_, browser, conn, p) {
                        return;
                    }
                    Step::Idle
                }
                (Step::Idle, Wire::Open { pair_id, nonce }) => {
                    if !self.open(browser, conn, pair_id, nonce) {
                        return;
                    }
                    // The pair ended (sign-out, unpair): the connection may pair again.
                    lock(&self.st).open.insert(id, pair_id);
                    self.emit(BrowserEvent::Changed);
                    let idle = self.channel_loop(id, conn, stream);
                    lock(&self.st).open.remove(&id);
                    self.emit(BrowserEvent::Changed);
                    if !idle {
                        return;
                    }
                    Step::Idle
                }
                // The extension gave up, or sent something out of turn.
                _ => {
                    self.drop_pending(id);
                    return;
                }
            };
        }
    }

    /// `pair_commit` arrived. Needs an account and an open app, and no other pairing in flight.
    fn begin_pair(
        &self,
        id: u64,
        browser: &str,
        conn: &Conn<S>,
        commit: &Wire,
    ) -> Option<(AppHandshake, u64)> {
        let refuse = |r: Reason| {
            let _ = lock(conn).put(&Wire::Refused { reason: r });
            None
        };
        let (email, gen_) = {
            let mut st = lock(&self.st);
            let Some(email) = st.email.clone().filter(|_| st.app == AppState::Open) else {
                drop(st);
                return refuse(Reason::Locked);
            };
            if st.pending.is_some() {
                drop(st);
                return refuse(Reason::Busy);
            }
            let gen_ = st.next_gen;
            st.next_gen += 1;
            st.pending = Some(Pend {
                conn: id,
                gen_,
                browser: browser.to_string(),
                code: String::new(),
                decision: None,
            });
            (email, gen_)
        };
        match AppHandshake::new(&email, commit) {
            Ok((hs, offer)) => {
                if lock(conn).put(&offer).is_err() {
                    self.drop_pending(id);
                    return None;
                }
                Some((hs, gen_))
            }
            Err(e) => {
                self.drop_pending(id);
                let reason = match e {
                    beebeeb_pass::pair::PairError::Refused(r) => r,
                    _ => Reason::Mismatch,
                };
                refuse(reason)
            }
        }
    }

    /// After `PAIR_TIMEOUT` the attempt ends with `refused{timeout}` unless it finished.
    fn watchdog(self: &Arc<Self>, id: u64, gen_: u64, conn: Conn<S>) {
        // A plain sleeping thread per pairing is enough; it holds the service only weakly.
        let timeout = PAIR_TIMEOUT;
        let shared = Arc::downgrade(self);
        std::thread::spawn(move || {
            std::thread::sleep(timeout);
            if let Some(s) = shared.upgrade() {
                let expired = {
                    let mut st = lock(&s.st);
                    let hit = st
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.conn == id && p.gen_ == gen_);
                    if hit {
                        st.pending = None;
                        s.cv.notify_all();
                    }
                    hit
                };
                if expired {
                    let _ = lock(&conn).put(&Wire::Refused {
                        reason: Reason::Timeout,
                    });
                    s.emit(BrowserEvent::Changed);
                }
            }
        });
    }

    fn drop_pending(&self, id: u64) {
        let mut st = lock(&self.st);
        if st.pending.as_ref().is_some_and(|p| p.conn == id) {
            st.pending = None;
            self.cv.notify_all();
            drop(st);
            self.emit(BrowserEvent::Changed);
        }
    }

    fn show_code(&self, id: u64, code: &str) {
        let auto = {
            let mut st = lock(&self.st);
            let Some(p) = st.pending.as_mut().filter(|p| p.conn == id) else {
                return;
            };
            p.code = code.to_string();
            let auto = test_pair();
            if auto {
                p.decision = Some(true);
            }
            auto
        };
        self.emit(BrowserEvent::Changed);
        if !auto {
            self.emit(BrowserEvent::PairPrompt);
        }
    }

    /// The extension's MAC verified: wait for the person's yes in the app, then store and answer.
    fn finish_pair(
        &self,
        id: u64,
        gen_: u64,
        browser: &str,
        conn: &Conn<S>,
        pair: PendingPair,
    ) -> bool {
        let mut st = lock(&self.st);
        loop {
            match st.pending.as_ref() {
                Some(p) if p.conn == id && p.gen_ == gen_ => match p.decision {
                    Some(_) => break,
                    None => st = self.cv.wait(st).unwrap_or_else(|e| e.into_inner()),
                },
                // Declined or timed out: the refusal has been sent already.
                _ => return false,
            }
        }
        st.pending = None;
        if st.app != AppState::Open || st.email.is_none() {
            drop(st);
            let _ = lock(conn).put(&Wire::Refused {
                reason: Reason::Locked,
            });
            self.emit(BrowserEvent::Changed);
            return false;
        }
        let mac = pair.mac();
        let mut record = pair.finish();
        record.created_ms = now_ms();
        st.records.push(Stored {
            record,
            browser: browser.to_string(),
        });
        if self.save(&st).is_err() {
            st.records.pop();
            return false;
        }
        drop(st);
        let ok = lock(conn).put(&Wire::PairDone { mac }).is_ok();
        self.emit(BrowserEvent::Changed);
        ok
    }

    /// `open` for a pair: answer `opened`, start the channel, then `state` (and `unlock` while open).
    fn open(&self, _browser: &str, conn: &Conn<S>, pair_id: Uuid, ext_nonce: [u8; 16]) -> bool {
        let record = lock(&self.st)
            .records
            .iter()
            .find(|s| s.record.pair_id == pair_id)
            .map(|s| s.record.clone());
        let mut w = lock(conn);
        let Some(record) = record else {
            let _ = w.put(&Wire::Refused {
                reason: Reason::UnknownPair,
            });
            return false;
        };
        let app_nonce = new_nonce();
        if w.put(&Wire::Opened { nonce: app_nonce }).is_err() {
            return false;
        }
        w.chan = Some(Channel::new(&record, Side::App, ext_nonce, app_nonce));
        w.pair_id = Some(pair_id);
        w.account = record.account;
        let app = lock(&self.st).app;
        if w.put_inner(&Inner::State(app)).is_err() {
            return false;
        }
        if app == AppState::Open
            && let Some(u) = self.unlock_for(&record.account)
        {
            return w.put_inner(&u).is_ok();
        }
        true
    }

    /// Returns true when the pair ended cleanly and the connection may carry on idle.
    fn channel_loop(&self, id: u64, conn: &Conn<S>, stream: &mut S) -> bool {
        loop {
            let Some(wire) = read_wire(stream) else {
                return false;
            };
            let inner = {
                let mut w = lock(conn);
                match w.chan.as_mut().map(|c| c.open(&wire)) {
                    Some(Ok(i)) => i,
                    _ => return false,
                }
            };
            match inner {
                Inner::Lock => {
                    {
                        let mut st = lock(&self.st);
                        if st.app == AppState::Open {
                            st.skip = Some((id, AppState::Locked));
                        }
                    }
                    self.emit(BrowserEvent::Lock);
                }
                Inner::SignedOut => {
                    {
                        let mut st = lock(&self.st);
                        st.records.clear();
                        let _ = self.save(&st);
                    }
                    // This connection's pair is gone, so the app's own broadcast skips it: no echo.
                    {
                        let mut w = lock(conn);
                        w.chan = None;
                        w.pair_id = None;
                    }
                    self.emit(BrowserEvent::Changed);
                    self.emit(BrowserEvent::SignedOut);
                    return true;
                }
                Inner::Unpair => {
                    let pair_id = {
                        let mut w = lock(conn);
                        w.chan = None;
                        w.pair_id.take()
                    };
                    if let Some(p) = pair_id {
                        let mut st = lock(&self.st);
                        st.records.retain(|s| s.record.pair_id != p);
                        let _ = self.save(&st);
                    }
                    self.emit(BrowserEvent::Changed);
                    return true;
                }
                Inner::RequestUnlock => {
                    let mut w = lock(conn);
                    let open = lock(&self.st).app == AppState::Open;
                    match open.then(|| self.unlock_for(&w.account)).flatten() {
                        Some(u) => {
                            let _ = w.put_inner(&u);
                        }
                        None => {
                            drop(w);
                            self.emit(BrowserEvent::RequestUnlock);
                        }
                    }
                }
                // Only the app sends these.
                Inner::State(_) | Inner::Unlock(_) => return false,
            }
        }
    }
}

fn read_wire<S: Stream>(stream: &mut S) -> Option<Wire> {
    let body = frame::read(stream).ok().flatten()?;
    serde_json::from_slice(&body).ok()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// `BEEBEEB_PASS_TEST_PAIR=1` auto-confirms the app side. Debug builds only.
fn test_pair() -> bool {
    cfg!(debug_assertions) && std::env::var("BEEBEEB_PASS_TEST_PAIR").is_ok_and(|v| v == "1")
}

// ---- Records at rest ----------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct FileRec {
    pair_id: String,
    browser: String,
    created_ms: i64,
    /// Windows only: hex of `Ipc::protect(json(PairRecord))`. Elsewhere empty: the key is in the secret store.
    #[serde(default)]
    sealed: String,
}

fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    b.iter()
        .fold(String::with_capacity(b.len() * 2), |mut s, x| {
            let _ = write!(s, "{x:02x}");
            s
        })
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Where the pair keys live off Windows: the platform's own secret store, never the JSON file.
/// Windows keeps DPAPI inside the file (`sealed`), so it needs no store.
pub trait SecretStore: Send + Sync {
    fn put(&self, id: &str, secret: &[u8]) -> io::Result<()>;
    fn get(&self, id: &str) -> io::Result<Option<Vec<u8>>>;
    fn delete(&self, id: &str) -> io::Result<()>;
}

const STORE_SERVICE: &str = "io.beebeeb.pass.browser-pairs";

/// macOS: a generic-password Keychain item per pair, owned by this app, no biometry (pairing must
/// work while the app is locked).
#[cfg(target_os = "macos")]
struct Keychain;

#[cfg(target_os = "macos")]
impl SecretStore for Keychain {
    fn put(&self, id: &str, secret: &[u8]) -> io::Result<()> {
        security_framework::passwords::set_generic_password(STORE_SERVICE, id, secret)
            .map_err(io::Error::other)
    }
    fn get(&self, id: &str) -> io::Result<Option<Vec<u8>>> {
        match security_framework::passwords::get_generic_password(STORE_SERVICE, id) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.code() == -25300 => Ok(None), // errSecItemNotFound
            Err(e) => Err(io::Error::other(e)),
        }
    }
    fn delete(&self, id: &str) -> io::Result<()> {
        match security_framework::passwords::delete_generic_password(STORE_SERVICE, id) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()),
            Err(e) => Err(io::Error::other(e)),
        }
    }
}

/// Linux: the Secret Service (GNOME Keyring, KWallet). Without one every call fails and the link
/// stays off.
#[cfg(target_os = "linux")]
struct SecretService;

#[cfg(target_os = "linux")]
impl SecretService {
    fn entry(id: &str) -> io::Result<keyring::Entry> {
        keyring::Entry::new(STORE_SERVICE, id).map_err(io::Error::other)
    }
}

#[cfg(target_os = "linux")]
impl SecretStore for SecretService {
    fn put(&self, id: &str, secret: &[u8]) -> io::Result<()> {
        Self::entry(id)?
            .set_secret(secret)
            .map_err(io::Error::other)
    }
    fn get(&self, id: &str) -> io::Result<Option<Vec<u8>>> {
        match Self::entry(id)?.get_secret() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(io::Error::other(e)),
        }
    }
    fn delete(&self, id: &str) -> io::Result<()> {
        match Self::entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(io::Error::other(e)),
        }
    }
}

/// No store on this platform (Windows uses DPAPI in the file; other unixes have none): every call fails.
struct NoStore;

impl SecretStore for NoStore {
    fn put(&self, _: &str, _: &[u8]) -> io::Result<()> {
        Err(io::Error::other("no secret store"))
    }
    fn get(&self, _: &str) -> io::Result<Option<Vec<u8>>> {
        Err(io::Error::other("no secret store"))
    }
    fn delete(&self, _: &str) -> io::Result<()> {
        Err(io::Error::other("no secret store"))
    }
}

fn platform_store() -> Arc<dyn SecretStore> {
    #[cfg(target_os = "macos")]
    return Arc::new(Keychain);
    #[cfg(target_os = "linux")]
    return Arc::new(SecretService);
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return Arc::new(NoStore);
}

fn read_list(path: &Path) -> Vec<FileRec> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<FileRec>>(&b).ok())
        .unwrap_or_default()
}

fn save_records(path: &Path, records: &[Stored], store: &dyn SecretStore) -> io::Result<()> {
    let old = read_list(path);
    let mut out = Vec::new();
    for s in records {
        let plain = Zeroizing::new(serde_json::to_vec(&s.record).map_err(io::Error::other)?);
        let id = s.record.pair_id.to_string();
        let sealed = if cfg!(windows) {
            hex(&Platform::protect(&plain)?)
        } else {
            store.put(&id, &plain)?;
            String::new()
        };
        out.push(FileRec {
            pair_id: id,
            browser: s.browser.clone(),
            created_ms: s.record.created_ms,
            sealed,
        });
    }
    let json = serde_json::to_vec_pretty(&out).map_err(io::Error::other)?;
    crate::keybag::write_atomic(path, &json)?;
    if !cfg!(windows) {
        for o in old {
            if !out.iter().any(|n| n.pair_id == o.pair_id) {
                let _ = store.delete(&o.pair_id);
            }
        }
    }
    Ok(())
}

/// A missing, unreadable or foreign-user file loads as no records; a bad entry is skipped. Off
/// Windows a record still holding its key in `sealed` (the old clear format) moves into the store
/// and the file is rewritten without it; with no usable store those entries are left alone and not loaded.
fn load_records(path: &Path, store: &dyn SecretStore) -> Vec<Stored> {
    let list = read_list(path);
    let mut migrated = false;
    let mut blocked = false;
    let records: Vec<Stored> = list
        .iter()
        .filter_map(|f| {
            let plain = if cfg!(windows) {
                Zeroizing::new(Platform::unprotect(&unhex(&f.sealed)?).ok()?)
            } else if f.sealed.is_empty() {
                Zeroizing::new(store.get(&f.pair_id).ok().flatten()?)
            } else {
                let plain = Zeroizing::new(unhex(&f.sealed)?);
                if store.put(&f.pair_id, &plain).is_err() {
                    blocked = true;
                    return None;
                }
                migrated = true;
                plain
            };
            let mut record: PairRecord = serde_json::from_slice(&plain).ok()?;
            if record.pair_id.to_string() != f.pair_id {
                return None;
            }
            record.created_ms = f.created_ms;
            Some(Stored {
                record,
                browser: f.browser.clone(),
            })
        })
        .collect();
    if migrated && !blocked {
        let _ = save_records(path, &records, store);
    }
    records
}
