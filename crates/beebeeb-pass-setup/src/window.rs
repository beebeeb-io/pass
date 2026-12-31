//! The window of the setup (design/pass-setup-windows-2026-12): ask, wait for Pass, work, ready or failed.
//! The work runs on a thread of its own and tells the window after each step of the plan.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use beebeeb_pass_setup::apply::{Failure, Job, fail};
use beebeeb_pass_setup::plan::{self, Part};
use rune::raw_window_handle::RawWindowHandle;
use rune::{App, AppSpec, Key, KeyEvent, Tx, Waker, WindowOptions};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    EnableMenuItem, GetSystemMenu, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED, SC_CLOSE, WM_CLOSE,
};

#[path = "../../../desktop/src/tokens.rs"]
mod tokens;

mod icons;
mod page;

/// Below Windows' own title bar of 32 points.
const SIZE: (f32, f32) = (600.0, 328.0);
/// The page of the work stays this long, also when the work is done sooner.
const LEAST: Duration = Duration::from_secs(1);
/// How often the setup looks whether Pass was closed.
const LOOK: Duration = Duration::from_millis(500);

static LOGO: &[u8] = include_bytes!("../../../desktop/assets/pass-logo.png");
static FONTS: &[&[u8]] = &[
    include_bytes!("../../../desktop/assets/fonts/inter-latin-variable-opsz-wght.ttf"),
    include_bytes!("../../../desktop/assets/fonts/jetbrains-mono-latin-500-normal.ttf"),
];

/// How the window ended.
pub enum Shown {
    /// The person closed it; the exit code.
    Closed(u8),
    /// It never opened and nothing was done.
    NoWindow,
    /// It went away by itself; what came of the work.
    Broke(Result<(), Failure>),
}

enum Told {
    Step(usize),
    End(Result<(), Failure>),
}

enum Page {
    Ask,
    /// Pass still runs; when we last looked.
    Waiting(Instant),
    Working(Instant),
    Ready,
    Failed(Failure),
}

struct State {
    job: &'static Job,
    page: Page,
    desktop: bool,
    /// The line each step of the plan belongs to, and how many steps are done.
    parts: Vec<Part>,
    done: usize,
    ended: Option<Result<(), Failure>>,
    /// Windows did not start Pass.
    note: Option<String>,
    waker: Option<Waker>,
}

static JOB: OnceLock<Job> = OnceLock::new();
static TOLD: Mutex<Vec<Told>> = Mutex::new(Vec::new());
static WORKER: Mutex<Option<JoinHandle<Result<(), Failure>>>> = Mutex::new(None);
static OPENED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shows the window until it is closed. Called once.
pub fn show(job: Job) -> Shown {
    let job = JOB.get_or_init(|| job);
    let ran = catch_unwind(AssertUnwindSafe(|| run(job)))
        .unwrap_or_else(|_| Err("the window stopped".into()));
    // Windows signs out during the work: the files are finished first.
    let worked = lock(&WORKER).take().map(|w| {
        w.join()
            .unwrap_or_else(|_| Err(fail(1, "the work stopped")))
    });
    match (ran, worked) {
        (Ok(()), Some(Ok(()))) => Shown::Closed(0),
        (Ok(()), Some(Err(f))) => Shown::Closed(f.code),
        (Ok(()), None) => Shown::Closed(1),
        (Err(_), Some(result)) => Shown::Broke(result),
        (Err(e), None) if OPENED.load(Relaxed) => Shown::Broke(Err(fail(1, e))),
        (Err(_), None) => Shown::NoWindow,
    }
}

fn run(job: &'static Job) -> Result<(), String> {
    let _ = rune::set_app_icon(LOGO);
    let spec = AppSpec::<State> {
        fonts: FONTS,
        families: ("Inter", "JetBrains Mono"),
        min_size: Some(SIZE),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Beebeeb Pass Setup", SIZE, first, page::view)
    };
    let app = App::new(spec)
        .init(move || State::new(job))
        // Our own flags are none of Rune's.
        .args(Vec::new())
        .tab_visits_controls(true)
        .window_options(WindowOptions {
            resizable: false,
            min_size: Some(SIZE),
            max_size: Some(SIZE),
            ..WindowOptions::default()
        })
        .on_window(|window| {
            if let Ok(RawWindowHandle::Win32(h)) = window.with_raw_handle(|h| h.as_raw()) {
                let hwnd = h.hwnd.get();
                WINDOW.store(hwnd, Relaxed);
                let _ = unsafe { SetWindowSubclass(HWND(hwnd as *mut _), Some(keep_open), 1, 0) };
            }
        })
        .on_ready(|_| OPENED.store(true, Relaxed));
    let handle = app.handle();
    let watch = handle.clone();
    // A window that can't be made, or lost its graphics card for good, leaves Rune running without one.
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(100));
            if watch.window_error().is_some() {
                watch.quit();
            }
        }
    });
    app.try_run()?;
    handle.window_error().map_or(Ok(()), Err)
}

/// During the work the cross, Alt+F4 and the taskbar don't close the window.
unsafe extern "system" fn keep_open(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_CLOSE && BUSY.load(Relaxed) {
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Also greys the cross. Called on the window's own thread.
fn set_busy(busy: bool) {
    BUSY.store(busy, Relaxed);
    let hwnd = HWND(WINDOW.load(Relaxed) as *mut _);
    if !hwnd.is_invalid() {
        let look = if busy { MF_GRAYED } else { MF_ENABLED };
        let _ =
            unsafe { EnableMenuItem(GetSystemMenu(hwnd, false), SC_CLOSE, MF_BYCOMMAND | look) };
    }
}

/// `AppSpec` wants a plain function; `App::init` gives the state itself.
fn first() -> State {
    State::new(JOB.get().expect("show() sets the job first"))
}

fn setup(s: &mut State, waker: Waker) {
    s.waker = Some(waker);
}

impl State {
    fn new(job: &'static Job) -> State {
        State {
            job,
            page: Page::Ask,
            desktop: job.old.is_none() || job.on_desktop(),
            parts: Vec::new(),
            done: 0,
            ended: None,
            note: None,
            waker: None,
        }
    }

    /// Install, Update, Remove and Try again.
    fn go(&mut self) {
        if self.job.app_runs() {
            self.page = Page::Waiting(Instant::now());
        } else {
            self.work();
        }
    }

    fn work(&mut self) {
        let (job, waker) = (self.job, self.waker.clone());
        let plan = job.plan(self.desktop);
        self.parts = plan.iter().map(plan::part).collect();
        self.done = 0;
        self.ended = None;
        self.page = Page::Working(Instant::now());
        set_busy(true);
        let worker = thread::spawn(move || {
            let tell = |told: Told| {
                lock(&TOLD).push(told);
                if let Some(wake) = &waker {
                    wake();
                }
            };
            let result = catch_unwind(AssertUnwindSafe(|| {
                job.work(&plan, &mut |n| tell(Told::Step(n)))
            }))
            .unwrap_or_else(|_| Err(fail(1, "the work stopped")))
            .map_err(|f| job.failed(f));
            tell(Told::End(result.clone()));
            result
        });
        *lock(&WORKER) = Some(worker);
    }

    /// Windows keeps us off the desktop: back to the tick, so the person can take it off.
    fn again(&mut self) {
        let desktop = self.job.paths.desktop.as_deref();
        match &self.page {
            Page::Failed(f)
                if !self.job.remove && f.denied.is_some() && f.denied.as_deref() == desktop =>
            {
                self.page = Page::Ask;
            }
            _ => self.go(),
        }
    }

    fn open_pass(&mut self, tx: &mut Tx) {
        match self.job.open_app() {
            Ok(()) => tx.close_window(),
            Err(e) => self.note = Some(format!("Windows did not start Pass: {e}")),
        }
    }

    /// The three lines: is every step of this one done?
    fn ready(&self, part: Part) -> bool {
        !self.parts.iter().skip(self.done).any(|p| *p == part)
    }
}

fn poll(s: &mut State, _now: f64, tx: &mut Tx) -> bool {
    let told = std::mem::take(&mut *lock(&TOLD));
    let mut changed = !told.is_empty();
    for t in told {
        match t {
            Told::Step(n) => s.done = n,
            Told::End(result) => s.ended = Some(result),
        }
    }
    match s.page {
        Page::Waiting(looked) => {
            let left = LOOK.saturating_sub(looked.elapsed());
            if !left.is_zero() {
                tx.wake_after(left);
            } else if s.job.app_runs() {
                s.page = Page::Waiting(Instant::now());
                tx.wake_after(LOOK);
            } else {
                s.work();
                changed = true;
            }
        }
        Page::Working(since) if s.ended.is_some() => {
            let left = LEAST.saturating_sub(since.elapsed());
            if !left.is_zero() {
                tx.wake_after(left);
            } else if let Some(result) = s.ended.take() {
                set_busy(false);
                s.page = match result {
                    Ok(()) => Page::Ready,
                    Err(f) => Page::Failed(f),
                };
                changed = true;
            }
        }
        _ => {}
    }
    changed
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key != Key::Escape || matches!(s.page, Page::Working(_)) {
        return false;
    }
    tx.close_window();
    true
}
