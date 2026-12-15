//! The app side against the real host exe (round trip) and against hand-played clients (refusals).
//! `BB_PASS_PIPE` and `BB_PASS_EXPECT_PEER` are process-wide, so the tests run one at a time.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::pair::{
    account_tag, new_nonce, AppState, Channel, ExtHandshake, Inner, PairRecord, Reason, Side, Wire,
};
use beebeeb_pass_nm::frame;
use beebeeb_pass_nm::ipc::{Ipc, Platform, Stream};
use beebeeb_pass_nm::EXTENSION_IDS;

use super::*;

pub(super) static SERIAL: Mutex<()> = Mutex::new(());
const EMAIL: &str = "Ann@Example.com";
const T: Duration = Duration::from_secs(5);

fn origin() -> String {
    format!("chrome-extension://{}/", EXTENSION_IDS[0])
}

fn host_exe() -> Option<PathBuf> {
    std::env::var_os("BB_PASS_NM_EXE").map(PathBuf::from)
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bb-pass-browser-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    d
}

fn secrets_fn() -> Secrets {
    Box::new(|| {
        Some(Handoff {
            master: MasterKey::from_bytes([7; 32]),
            token: Zeroizing::new("tok".to_string()),
            account: account_tag(EMAIL),
        })
    })
}

/// One process-wide in-memory store (pair ids are unique), so a second service over the same folder
/// finds what the first sealed, as the Keychain would.
struct Mem(Mutex<std::collections::HashMap<String, Vec<u8>>>);

impl SecretStore for Mem {
    fn put(&self, id: &str, s: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().insert(id.into(), s.to_vec());
        Ok(())
    }
    fn get(&self, id: &str) -> io::Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap().get(id).cloned())
    }
    fn delete(&self, id: &str) -> io::Result<()> {
        self.0.lock().unwrap().remove(id);
        Ok(())
    }
}

static MEM: std::sync::OnceLock<Arc<Mem>> = std::sync::OnceLock::new();

pub(super) fn mem_store() -> Arc<dyn SecretStore> {
    MEM.get_or_init(|| Arc::new(Mem(Mutex::default()))).clone()
}

struct Fx {
    _g: MutexGuard<'static, ()>,
    dir: PathBuf,
    sock: String,
    svc: Browsers,
    events: Receiver<BrowserEvent>,
}

/// A service on its own endpoint. `expect` is the image the app accepts as the host.
fn fx(tag: &str, expect: PathBuf, dir: Option<PathBuf>) -> Fx {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir.unwrap_or_else(|| tmp(tag));
    let sock = if cfg!(windows) {
        format!(r"\\.\pipe\bb-pass-test-{tag}-{}", std::process::id())
    } else {
        d.join("pipe.sock").to_string_lossy().into_owned()
    };
    // SAFETY: the tests hold SERIAL, so nothing else reads or writes the environment meanwhile.
    unsafe {
        std::env::set_var("BB_PASS_PIPE", &sock);
        std::env::set_var("BB_PASS_EXPECT_PEER", &expect);
    }
    let (tx, events) = channel();
    let tx = Mutex::new(tx);
    let svc = Browsers::start_with(
        d.clone(),
        Box::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
        secrets_fn(),
        mem_store(),
    );
    svc.set_account(Some(EMAIL.into()));
    Fx {
        _g: g,
        dir: d,
        sock,
        svc,
        events,
    }
}

impl Fx {
    fn event(&self, want: BrowserEvent) {
        let end = Instant::now() + T;
        while let Ok(e) = self
            .events
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            if e == want {
                return;
            }
        }
        panic!("no {want:?}");
    }

    fn no_event(&self, not: BrowserEvent) {
        while let Ok(e) = self.events.recv_timeout(Duration::from_millis(300)) {
            assert_ne!(e, not);
        }
    }

    fn pending(&self) -> PairPrompt {
        let end = Instant::now() + T;
        loop {
            if let Some(p) = self.svc.pending() {
                return p;
            }
            assert!(Instant::now() < end, "no pending pairing");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.join(PAIRS_FILE)).unwrap_or_default()
    }
}

/// The extension's end: through the real host (child stdio) or straight onto the pipe.
struct Ext {
    out: Box<dyn Write + Send>,
    rx: Receiver<Wire>,
    child: Option<Child>,
}

impl Ext {
    fn via_host(host: &PathBuf, sock: &str, origin: &str) -> Ext {
        let mut child = Command::new(host)
            .arg(origin)
            .env("BB_PASS_PIPE", sock)
            .env("BB_PASS_EXPECT_PEER", std::env::current_exe().unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let out = child.stdin.take().unwrap();
        let mut from = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            while let Ok(Some(f)) = frame::read(&mut from) {
                if let Ok(w) = serde_json::from_slice(&f) {
                    let _ = tx.send(w);
                }
            }
        });
        Ext {
            out: Box::new(out),
            rx,
            child: Some(child),
        }
    }

    /// No host: this test binary plays host and extension at once.
    fn direct(sock: &str, hello: &Wire) -> Ext {
        let s = Platform::connect(sock).unwrap();
        let mut from = s.try_clone().unwrap();
        let mut out = s;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            while let Ok(Some(f)) = frame::read(&mut from) {
                if let Ok(w) = serde_json::from_slice(&f) {
                    let _ = tx.send(w);
                }
            }
        });
        let mut e = Ext {
            out: Box::new(std::io::sink()),
            rx,
            child: None,
        };
        frame::write(&mut out, &serde_json::to_vec(hello).unwrap()).unwrap();
        e.out = Box::new(out);
        e
    }

    fn send(&mut self, w: &Wire) {
        frame::write(&mut self.out, &serde_json::to_vec(w).unwrap()).unwrap();
    }

    fn recv(&self) -> Option<Wire> {
        self.rx.recv_timeout(T).ok()
    }

    fn silent(&self) -> bool {
        self.rx.recv_timeout(Duration::from_millis(400)).is_err()
    }
}

impl Drop for Ext {
    fn drop(&mut self) {
        if let Some(c) = self.child.as_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn hello() -> Wire {
    Wire::Hello {
        v: 1,
        origin: origin(),
        browser: "other".into(),
    }
}

/// Pair: commit, offer, reveal, confirm on both sides. Returns the extension's record.
fn pair(fx: &Fx, ext: &mut Ext) -> PairRecord {
    let (hs, commit) = ExtHandshake::new(EMAIL);
    ext.send(&commit);
    let offer = ext.recv().expect("offer");
    let (mut pending, reveal) = hs.on_offer(&offer).unwrap();
    ext.send(&reveal);
    let prompt = fx.pending();
    assert_eq!(prompt.code, pending.code());
    fx.event(BrowserEvent::PairPrompt);
    ext.send(&Wire::PairConfirm { mac: pending.mac() });
    fx.svc.confirm(prompt.conn, true);
    let Some(Wire::PairDone { mac }) = ext.recv() else {
        panic!("no pair_done")
    };
    pending.verify_peer(&mac).unwrap();
    let mut rec = pending.finish();
    rec.created_ms = 1;
    rec
}

/// Open on the same connection; returns the extension's channel after `opened`.
fn open(ext: &mut Ext, rec: &PairRecord) -> Channel {
    let nonce = new_nonce();
    ext.send(&Wire::Open {
        pair_id: rec.pair_id,
        nonce,
    });
    let Some(Wire::Opened { nonce: app_nonce }) = ext.recv() else {
        panic!("no opened")
    };
    Channel::new(rec, Side::Ext, nonce, app_nonce)
}

fn inner(ext: &Ext, ch: &mut Channel) -> Option<Inner> {
    ext.recv().map(|w| ch.open(&w).unwrap())
}

fn seal(ext: &mut Ext, ch: &mut Channel, m: &Inner) {
    ext.send(&ch.seal(m).unwrap());
}

#[test]
fn round_trip_through_the_real_host() {
    let Some(host) = host_exe() else {
        eprintln!("BB_PASS_NM_EXE unset: skipping");
        return;
    };
    let fx = fx("rt", host.clone(), None);
    fx.svc.set_state(AppState::Open);
    let mut ext = Ext::via_host(&host, &fx.sock, &origin());

    let rec = pair(&fx, &mut ext);
    assert_eq!(fx.svc.paired().len(), 1);
    assert_eq!(fx.svc.paired()[0].pair_id, rec.pair_id);
    let mut ch = open(&mut ext, &rec);
    assert!(matches!(
        inner(&ext, &mut ch),
        Some(Inner::State(AppState::Open))
    ));
    // Unlock arrives with the secrets given, fetched at send time.
    let Some(Inner::Unlock(h)) = inner(&ext, &mut ch) else {
        panic!("no unlock")
    };
    assert_eq!(h.master.to_bytes().as_slice(), &[7u8; 32]);
    assert_eq!(h.token.as_str(), "tok");
    assert_eq!(h.account, account_tag(EMAIL));

    // Lock, extension -> app: the app is told, and its own broadcast does not echo.
    seal(&mut ext, &mut ch, &Inner::Lock);
    fx.event(BrowserEvent::Lock);
    fx.svc.set_state(AppState::Locked);
    assert!(ext.silent(), "lock echoed");
    // Lock, app -> extension.
    fx.svc.set_state(AppState::Open);
    assert!(matches!(
        inner(&ext, &mut ch),
        Some(Inner::State(AppState::Open))
    ));
    assert!(matches!(inner(&ext, &mut ch), Some(Inner::Unlock(_))));
    fx.svc.set_state(AppState::Locked);
    assert!(matches!(inner(&ext, &mut ch), Some(Inner::Lock)));
    // request_unlock while locked goes to the app; while open it is answered at once.
    seal(&mut ext, &mut ch, &Inner::RequestUnlock);
    fx.event(BrowserEvent::RequestUnlock);
    fx.svc.set_state(AppState::Open);
    inner(&ext, &mut ch);
    inner(&ext, &mut ch);
    seal(&mut ext, &mut ch, &Inner::RequestUnlock);
    assert!(matches!(inner(&ext, &mut ch), Some(Inner::Unlock(_))));
    fx.no_event(BrowserEvent::RequestUnlock);

    // Sign-out, extension -> app: the record is gone, no echo.
    seal(&mut ext, &mut ch, &Inner::SignedOut);
    fx.event(BrowserEvent::SignedOut);
    assert!(fx.svc.paired().is_empty());
    fx.svc.set_state(AppState::SignedOut);
    assert!(ext.silent(), "sign-out echoed");
    assert!(!fx.file().contains(&rec.pair_id.to_string()));

    // Sign-out, app -> extension: it arrives and the record goes.
    fx.svc.set_state(AppState::Open);
    let rec = pair(&fx, &mut ext);
    let mut ch = open(&mut ext, &rec);
    inner(&ext, &mut ch);
    inner(&ext, &mut ch);
    fx.svc.set_state(AppState::SignedOut);
    assert!(matches!(inner(&ext, &mut ch), Some(Inner::SignedOut)));
    assert!(fx.svc.paired().is_empty());

    // unknown pair on a new connection
    let mut other = Ext::via_host(&host, &fx.sock, &origin());
    other.send(&Wire::Open {
        pair_id: rec.pair_id,
        nonce: new_nonce(),
    });
    assert_eq!(
        other.recv(),
        Some(Wire::Refused {
            reason: Reason::UnknownPair
        })
    );
}

#[test]
fn record_is_sealed_and_survives_a_reload() {
    let fx1 = fx("seal", std::env::current_exe().unwrap(), None);
    fx1.svc.set_state(AppState::Open);
    let mut ext = Ext::direct(&fx1.sock, &hello());
    let rec = pair(&fx1, &mut ext);
    let key_b64 = serde_json::to_value(&rec).unwrap()["key"]
        .as_str()
        .unwrap()
        .to_string();
    let file = fx1.file();
    assert!(file.contains(&rec.pair_id.to_string()));
    assert!(!file.contains(&key_b64), "key in the clear");
    assert!(!file.contains(&hex(key_b64.as_bytes())), "key in the file");
    let dir = fx1.dir.clone();
    drop(ext);
    drop(fx1);
    // A fresh service over the same folder (the first one's listener thread stays parked on its
    // old endpoint) loads the record, key included.
    let fx2 = fx("seal2", std::env::current_exe().unwrap(), Some(dir));
    let paired = fx2.svc.paired();
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].pair_id, rec.pair_id);
    fx2.svc.set_state(AppState::Open);
    let mut ext = Ext::direct(&fx2.sock, &hello());
    let mut ch = open(&mut ext, &rec);
    assert!(matches!(
        inner(&ext, &mut ch),
        Some(Inner::State(AppState::Open))
    ));
    assert!(matches!(inner(&ext, &mut ch), Some(Inner::Unlock(_))));
}

/// The real Keychain: put, get, replace, delete, and a missing item reads as None.
#[cfg(target_os = "macos")]
#[test]
fn keychain_store_round_trips() {
    let id = format!("test-{}", Uuid::new_v4());
    assert_eq!(Keychain.get(&id).unwrap(), None);
    Keychain.put(&id, b"one").unwrap();
    Keychain.put(&id, b"two").unwrap();
    assert_eq!(Keychain.get(&id).unwrap().as_deref(), Some(&b"two"[..]));
    Keychain.delete(&id).unwrap();
    assert_eq!(Keychain.get(&id).unwrap(), None);
    Keychain.delete(&id).unwrap();
}

#[test]
fn clear_records_move_into_the_store_once() {
    let dir = tmp("migrate");
    let rec = PairRecord {
        pair_id: Uuid::new_v4(),
        account: [1; 32],
        key: Zeroizing::new([9; 32]),
        created_ms: 5,
    };
    let plain = serde_json::to_vec(&rec).unwrap();
    let key_b64 = serde_json::to_value(&rec).unwrap()["key"]
        .as_str()
        .unwrap()
        .to_string();
    let path = dir.join(PAIRS_FILE);
    let old = vec![FileRec {
        pair_id: rec.pair_id.to_string(),
        browser: "Firefox".into(),
        created_ms: 5,
        sealed: hex(&plain),
    }];
    std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
    let store = Mem(Mutex::default());
    let got = load_records(&path, &store);
    if cfg!(windows) {
        return;
    }
    assert_eq!(got.len(), 1);
    assert!(store.get(&rec.pair_id.to_string()).unwrap().is_some());
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(!file.contains(&key_b64) && !file.contains(&hex(&plain)));
    // A second load reads from the store.
    assert_eq!(load_records(&path, &store).len(), 1);
    // No usable store: nothing loads and the file is left alone.
    let dir2 = tmp("migrate2");
    let p2 = dir2.join(PAIRS_FILE);
    std::fs::write(&p2, serde_json::to_vec(&old).unwrap()).unwrap();
    assert!(load_records(&p2, &NoStore).is_empty());
    assert!(std::fs::read_to_string(&p2).unwrap().contains(&hex(&plain)));
}

#[test]
fn refuses_origin_not_allowed() {
    let fx = fx("origin", std::env::current_exe().unwrap(), None);
    fx.svc.set_state(AppState::Open);
    let bad = Wire::Hello {
        v: 1,
        origin: "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/".into(),
        browser: "other".into(),
    };
    let mut ext = Ext::direct(&fx.sock, &bad);
    let (_, commit) = ExtHandshake::new(EMAIL);
    let _ = frame::write(&mut ext.out, &serde_json::to_vec(&commit).unwrap());
    assert!(ext.silent());
    assert!(fx.svc.pending().is_none());
}

#[test]
fn refuses_a_client_that_is_not_the_host() {
    // The app expects another image than this test binary, which is the one connecting.
    let fx = fx("peer", PathBuf::from("/nonexistent/beebeeb-pass-nm"), None);
    fx.svc.set_state(AppState::Open);
    let mut ext = Ext::direct(&fx.sock, &hello());
    let (_, commit) = ExtHandshake::new(EMAIL);
    let _ = frame::write(&mut ext.out, &serde_json::to_vec(&commit).unwrap());
    assert!(ext.silent());
    assert!(fx.svc.pending().is_none());
}

#[test]
fn refuses_hello_that_is_not_first() {
    let fx = fx("first", std::env::current_exe().unwrap(), None);
    fx.svc.set_state(AppState::Open);
    let (_, commit) = ExtHandshake::new(EMAIL);
    let mut ext = Ext::direct(&fx.sock, &commit);
    assert!(ext.silent());
    let _ = frame::write(&mut ext.out, &serde_json::to_vec(&hello()).unwrap());
    assert!(ext.silent());
}

#[test]
fn refuses_unknown_pair_id() {
    let fx = fx("unknown", std::env::current_exe().unwrap(), None);
    fx.svc.set_state(AppState::Open);
    let mut ext = Ext::direct(&fx.sock, &hello());
    ext.send(&Wire::Open {
        pair_id: Uuid::new_v4(),
        nonce: new_nonce(),
    });
    assert_eq!(
        ext.recv(),
        Some(Wire::Refused {
            reason: Reason::UnknownPair
        })
    );
}

#[test]
fn refuses_pairing_while_locked_or_signed_out_or_other_account() {
    let fx = fx("locked", std::env::current_exe().unwrap(), None);
    let (_, commit) = ExtHandshake::new(EMAIL);
    let mut ext = Ext::direct(&fx.sock, &hello());
    ext.send(&commit);
    assert_eq!(
        ext.recv(),
        Some(Wire::Refused {
            reason: Reason::Locked
        })
    );

    fx.svc.set_state(AppState::Open);
    fx.svc.set_account(None);
    let mut ext = Ext::direct(&fx.sock, &hello());
    ext.send(&commit);
    assert_eq!(
        ext.recv(),
        Some(Wire::Refused {
            reason: Reason::Locked
        })
    );

    fx.svc.set_account(Some(EMAIL.into()));
    let (_, other) = ExtHandshake::new("bob@example.com");
    let mut ext = Ext::direct(&fx.sock, &hello());
    ext.send(&other);
    assert_eq!(
        ext.recv(),
        Some(Wire::Refused {
            reason: Reason::OtherAccount
        })
    );
    assert!(fx.svc.pending().is_none());
}

#[test]
fn declined_in_the_app_refuses_and_stores_nothing() {
    let fx = fx("declined", std::env::current_exe().unwrap(), None);
    fx.svc.set_state(AppState::Open);
    let mut ext = Ext::direct(&fx.sock, &hello());
    let (hs, commit) = ExtHandshake::new(EMAIL);
    ext.send(&commit);
    let offer = ext.recv().unwrap();
    let (_p, reveal) = hs.on_offer(&offer).unwrap();
    ext.send(&reveal);
    let prompt = fx.pending();
    fx.svc.confirm(prompt.conn, false);
    assert_eq!(
        ext.recv(),
        Some(Wire::Refused {
            reason: Reason::Declined
        })
    );
    assert!(fx.svc.paired().is_empty());
    assert!(fx.svc.pending().is_none());
}

#[test]
fn unpair_tells_the_browser_and_deletes_the_record() {
    let fx = fx("unpair", std::env::current_exe().unwrap(), None);
    fx.svc.set_state(AppState::Open);
    let mut ext = Ext::direct(&fx.sock, &hello());
    let rec = pair(&fx, &mut ext);
    let mut ch = open(&mut ext, &rec);
    inner(&ext, &mut ch);
    inner(&ext, &mut ch);
    fx.svc.unpair(rec.pair_id);
    assert!(matches!(inner(&ext, &mut ch), Some(Inner::Unpair)));
    assert!(fx.svc.paired().is_empty());
}
