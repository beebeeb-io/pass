//! The desktop service against the real extension state machine (`beebeeb_pass::pair_ext::ExtPeer`), in process:
//! no host exe, the test binary is both ends of the pipe. Then the window (`State`) wired to the same service.
//! `BB_PASS_PIPE` and `BB_PASS_EXPECT_PEER` are process-wide, so these share `tests::SERIAL`.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::pair::{account_tag, AppState, Wire};
use beebeeb_pass::pair_ext::{Event, ExtEvent, ExtPeer};
use beebeeb_pass_nm::frame;
use beebeeb_pass_nm::ipc::{Ipc, Platform, Stream};
use beebeeb_pass_nm::EXTENSION_IDS;

use super::tests::SERIAL;
use super::*;

const EMAIL: &str = "Ann@Example.com";
const T: Duration = Duration::from_secs(5);

fn setup(tag: &str) -> (MutexGuard<'static, ()>, PathBuf, String) {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("bb-pass-peer-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let sock = if cfg!(windows) {
        format!(r"\\.\pipe\bb-pass-test-peer-{tag}-{}", std::process::id())
    } else {
        d.join("pipe.sock").to_string_lossy().into_owned()
    };
    // SAFETY: SERIAL is held, so nothing else touches the environment meanwhile.
    unsafe {
        std::env::set_var("BB_PASS_PIPE", &sock);
        std::env::set_var("BB_PASS_EXPECT_PEER", std::env::current_exe().unwrap());
    }
    (g, d, sock)
}

fn secrets() -> Secrets {
    Box::new(|| {
        Some(Handoff {
            master: MasterKey::from_bytes([7; 32]),
            token: Zeroizing::new("tok".to_string()),
            account: account_tag(EMAIL),
        })
    })
}

/// One connection played by a real `ExtPeer`.
struct Conn {
    out: PlatStream,
    rx: Receiver<Wire>,
    peer: ExtPeer,
}

impl Conn {
    fn new(sock: &str, peer: ExtPeer) -> Conn {
        let out = Platform::connect(sock).unwrap();
        let mut from = out.try_clone().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            while let Ok(Some(f)) = frame::read(&mut from) {
                if let Ok(w) = serde_json::from_slice(&f) {
                    let _ = tx.send(w);
                }
            }
        });
        let mut c = Conn { out, rx, peer };
        let hello = Wire::Hello {
            v: 1,
            origin: format!("chrome-extension://{}/", EXTENSION_IDS[0]),
            browser: "edge".into(),
        };
        c.send(&hello);
        c
    }

    fn send(&mut self, w: &Wire) {
        frame::write(&mut self.out, &serde_json::to_vec(w).unwrap()).unwrap();
    }

    /// The next frame, run through the peer; what the peer wants to send goes out.
    fn expect(&mut self) -> ExtEvent {
        let w = self.rx.recv_timeout(T).expect("no frame from the app");
        let step = self.peer.receive(&w);
        for s in &step.send {
            self.send(s);
        }
        step.event.expect("a frame with no event")
    }

    fn silent(&self) -> bool {
        self.rx.recv_timeout(Duration::from_millis(400)).is_err()
    }

    /// Pair; `app_yes` gets the code the extension shows and answers in the app.
    fn pair(&mut self, app_yes: impl FnOnce(&str)) {
        let w = self.peer.begin();
        self.send(&w);
        let ExtEvent::Code(code) = self.expect() else {
            panic!("no code")
        };
        let w = self.peer.confirm();
        self.send(&w);
        app_yes(&code);
        assert_eq!(self.expect(), ExtEvent::Paired);
    }

    /// Open the paired session on this connection (a fresh peer over the stored record).
    fn open(&mut self) {
        let rec = self.peer.record().expect("a record");
        self.peer = ExtPeer::from_record(&rec, EMAIL).unwrap();
        let w = self.peer.begin();
        self.send(&w);
        assert_eq!(self.expect(), ExtEvent::Opened);
    }

    fn ev(&mut self, e: Event) {
        let w = self.peer.send(e);
        self.send(&w);
    }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + T;
    while !f() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn records(dir: &std::path::Path) -> usize {
    let s = std::fs::read_to_string(dir.join(PAIRS_FILE)).unwrap_or_else(|_| "[]".into());
    serde_json::from_str::<Vec<serde_json::Value>>(&s)
        .unwrap()
        .len()
}

#[test]
fn the_real_extension_peer_pairs_unlocks_locks_and_signs_out_with_the_service() {
    let (_g, dir, sock) = setup("svc");
    let (tx, events) = channel();
    let tx = Mutex::new(tx);
    let svc = Browsers::start(
        dir.clone(),
        Box::new(move |e| drop(tx.lock().unwrap().send(e))),
        secrets(),
    );
    svc.set_account(Some(EMAIL.into()));
    svc.set_state(AppState::Open);

    let mut c = Conn::new(&sock, ExtPeer::new(EMAIL));
    c.pair(|code| {
        wait_for("prompt", || svc.pending().is_some());
        let p = svc.pending().unwrap();
        assert_eq!((p.code.as_str(), p.browser.as_str()), (code, "edge"));
        svc.confirm(p.conn, true);
    });
    assert_eq!(svc.paired().len(), 1);

    // Open while the app is open: state, then the unlock, taken once.
    c.open();
    assert_eq!(c.expect(), ExtEvent::State(AppState::Open));
    assert_eq!(c.expect(), ExtEvent::Unlock);
    let h = c.peer.take_handoff().expect("handoff");
    assert_eq!(h.master.to_bytes().as_slice(), &[7u8; 32]);
    assert_eq!((h.token.as_str(), h.account), ("tok", account_tag(EMAIL)));
    assert!(c.peer.take_handoff().is_none(), "taken once");

    // request_unlock while open is answered with `unlock`; the app neither locks nor prompts.
    while events.try_recv().is_ok() {}
    c.ev(Event::RequestUnlock);
    assert_eq!(c.expect(), ExtEvent::Unlock);
    assert!(c.peer.take_handoff().is_some());
    while let Ok(e) = events.recv_timeout(Duration::from_millis(300)) {
        assert!(
            !matches!(
                e,
                BrowserEvent::Lock | BrowserEvent::RequestUnlock | BrowserEvent::PairPrompt
            ),
            "{e:?}"
        );
    }

    // Lock, extension -> app: the app is told; its own broadcast does not echo it back.
    c.ev(Event::Lock);
    wait_for("lock event", || {
        matches!(events.try_recv(), Ok(BrowserEvent::Lock))
    });
    svc.set_state(AppState::Locked);
    assert!(c.silent(), "lock echoed");

    // Lock, app -> extension.
    svc.set_state(AppState::Open);
    assert_eq!(c.expect(), ExtEvent::State(AppState::Open));
    assert_eq!(c.expect(), ExtEvent::Unlock);
    svc.set_state(AppState::Locked);
    assert_eq!(c.expect(), ExtEvent::Lock);
    assert!(c.peer.take_handoff().is_none(), "a lock drops the handoff");

    // Sign-out, extension -> app: no echo, no records left.
    svc.set_state(AppState::Open);
    assert_eq!(c.expect(), ExtEvent::State(AppState::Open));
    assert_eq!(c.expect(), ExtEvent::Unlock);
    c.ev(Event::SignedOut);
    wait_for("signed-out event", || {
        matches!(events.try_recv(), Ok(BrowserEvent::SignedOut))
    });
    svc.set_state(AppState::SignedOut);
    assert!(c.silent(), "sign-out echoed");
    assert!(svc.paired().is_empty());
    assert_eq!(records(&dir), 0);
    assert!(c.peer.record().is_none());

    // Sign-out, app -> extension.
    svc.set_account(Some(EMAIL.into()));
    svc.set_state(AppState::Open);
    let mut c2 = Conn::new(&sock, ExtPeer::new(EMAIL));
    c2.pair(|_| {
        wait_for("prompt", || svc.pending().is_some());
        svc.confirm(svc.pending().unwrap().conn, true);
    });
    c2.open();
    assert_eq!(c2.expect(), ExtEvent::State(AppState::Open));
    assert_eq!(c2.expect(), ExtEvent::Unlock);
    svc.set_state(AppState::SignedOut);
    assert_eq!(c2.expect(), ExtEvent::SignedOut);
    assert!(c2.peer.record().is_none());
    assert!(svc.paired().is_empty());
    assert_eq!(records(&dir), 0);
}

#[test]
fn the_window_follows_a_browser_and_leads_it() {
    use crate::app::{Screen, State};
    use crate::net::{fake::Server, Net};
    use crate::store::OpenVault;

    let (_g, dir, sock) = setup("win");
    let mut s = State::with(
        dir.clone(),
        Net::new(Server::default()),
        "http://test/api".into(),
        false,
    );
    s.email.text = EMAIL.into();
    s.start_browsers(dir.clone());
    let open = |s: &mut State| {
        s.open = Some(OpenVault::new(
            "Personal".into(),
            Uuid::nil(),
            Vec::new(),
            true,
        ));
        s.screen = Screen::Vault;
        s.browsers_open();
    };
    let settle = |s: &mut State, f: &dyn Fn(&State) -> bool| {
        wait_for("window", || {
            s.drain();
            f(s)
        })
    };
    open(&mut s);

    // A pairing shows a prompt in the window; Confirm completes it.
    let mut c = Conn::new(&sock, ExtPeer::new(EMAIL));
    c.pair(|code| {
        settle(&mut s, &|s| s.pair_prompt().is_some());
        assert_eq!(s.pair_prompt().unwrap().code, code);
        s.browser_confirm(true);
    });
    assert_eq!(s.browsers.as_ref().unwrap().paired().len(), 1);
    c.open();
    assert_eq!(c.expect(), ExtEvent::State(AppState::Open));

    // Lock from the window: one `lock` goes out, and nothing else follows.
    s.lock();
    assert_eq!(c.expect(), ExtEvent::Lock);
    assert!(c.silent(), "a second lock was sent");

    // A received lock locks the window and is not sent back.
    open(&mut s);
    assert_eq!(c.expect(), ExtEvent::State(AppState::Open));
    c.ev(Event::Lock);
    settle(&mut s, &|s| s.open.is_none());
    assert_eq!(s.screen, Screen::Locked);
    assert!(c.silent(), "the received lock was echoed");

    // A request_unlock while the window is open neither locks nor prompts.
    open(&mut s);
    assert_eq!(c.expect(), ExtEvent::State(AppState::Open));
    c.ev(Event::RequestUnlock);
    for _ in 0..10 {
        s.drain();
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(s.open.is_some() && !s.busy && s.lock_ui.step.is_none());
    assert!(c.silent(), "the open window answered with a lock");

    // Sign-out from the window: the browser hears `signed_out`, no record is left.
    s.sign_out();
    assert_eq!(c.expect(), ExtEvent::SignedOut);
    assert!(s.browsers.as_ref().unwrap().paired().is_empty());
    assert_eq!(records(&dir), 0);
    assert!(c.peer.record().is_none());
}
