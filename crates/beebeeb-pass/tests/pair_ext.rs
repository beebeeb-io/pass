//! `ExtPeer` against an app side built from `pair`'s handshake and channel, and `resume_from_handoff`
//! against a fake driver.

use std::cell::RefCell;
use std::rc::Rc;

use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::TransportError;
use beebeeb_pass::auth::AuthSession;
use beebeeb_pass::http::HttpDriver;
use beebeeb_pass::lock::{LockState, lock_state};
use beebeeb_pass::pair::{
    AppHandshake, AppState, Channel, Handoff, Inner, PairError, PairRecord, PendingPair, Reason,
    Side, Wire, account_tag, new_nonce,
};
use beebeeb_pass::pair_ext::*;
use beebeeb_pass::persist::seal_session;
use zeroize::Zeroizing;

const EMAIL: &str = "ada@example.org";
const DEV: &str = "dev-1";

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Clone)]
struct Fake {
    token: Rc<RefCell<Option<String>>>,
    status: Rc<RefCell<u16>>,
    /// token at call time of every request
    seen: Rc<RefCell<Vec<Option<String>>>>,
}

impl Fake {
    fn new(status: u16) -> Self {
        Self {
            token: Default::default(),
            status: Rc::new(RefCell::new(status)),
            seen: Default::default(),
        }
    }
}

impl HttpDriver for Fake {
    async fn request(
        &self,
        _m: &str,
        _p: &str,
        _b: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        self.seen.borrow_mut().push(self.token.borrow().clone());
        Ok((*self.status.borrow(), "{}".into()))
    }
    fn set_session_token(&self, t: Option<&str>) {
        *self.token.borrow_mut() = t.map(String::from);
    }
}

fn master() -> MasterKey {
    MasterKey::from_bytes([7; 32])
}

fn handoff(email: &str, token: &str) -> Handoff {
    Handoff {
        master: master(),
        token: Zeroizing::new(token.into()),
        account: account_tag(email),
    }
}

/// The app's half of a connection.
struct App {
    hs: Option<AppHandshake>,
    pending: Option<PendingPair>,
    record: Option<PairRecord>,
    chan: Option<Channel>,
}

impl App {
    fn new() -> Self {
        Self {
            hs: None,
            pending: None,
            record: None,
            chan: None,
        }
    }
    fn on(&mut self, w: &Wire) -> Vec<Wire> {
        match w {
            Wire::PairCommit { .. } => {
                let (hs, offer) = AppHandshake::new(EMAIL, w).unwrap();
                self.hs = Some(hs);
                vec![offer]
            }
            Wire::PairReveal { .. } => {
                self.pending = Some(self.hs.take().unwrap().on_reveal(w).unwrap());
                vec![]
            }
            Wire::PairConfirm { mac } => {
                let mut p = self.pending.take().unwrap();
                p.verify_peer(mac).unwrap();
                let done = Wire::PairDone { mac: p.mac() };
                self.record = Some(p.finish());
                vec![done]
            }
            Wire::Open { pair_id, nonce } => {
                let rec = self.record.as_ref().unwrap();
                assert_eq!(*pair_id, rec.pair_id);
                let an = new_nonce();
                self.chan = Some(Channel::new(rec, Side::App, *nonce, an));
                vec![Wire::Opened { nonce: an }]
            }
            _ => panic!("app got {w:?}"),
        }
    }
    fn seal(&mut self, i: Inner) -> Wire {
        self.chan.as_mut().unwrap().seal(&i).unwrap()
    }
}

/// Pair, then open a session; returns both sides with the channel up.
fn connected() -> (ExtPeer, App) {
    let mut ext = ExtPeer::new(EMAIL);
    let mut app = App::new();
    let offer = app.on(&ext.begin()).remove(0);
    let step = ext.receive_at(&offer, 0);
    let Some(ExtEvent::Code(code)) = step.event else {
        panic!("no code")
    };
    assert_eq!(code.len(), 6);
    for w in &step.send {
        app.on(w);
    }
    let done = app.on(&ext.confirm()).remove(0);
    assert_eq!(ext.receive_at(&done, 0).event, Some(ExtEvent::Paired));
    let rec = ext.record().expect("record after pairing");

    let mut ext = ExtPeer::from_record(&rec, EMAIL).unwrap();
    let opened = app.on(&ext.begin()).remove(0);
    assert_eq!(ext.receive_at(&opened, 0).event, Some(ExtEvent::Opened));
    (ext, app)
}

#[test]
fn pair_open_unlock_resumes_the_session() {
    let (mut ext, mut app) = connected();
    let w = app.seal(Inner::State(AppState::Open));
    assert_eq!(
        ext.receive_at(&w, 1).event,
        Some(ExtEvent::State(AppState::Open))
    );
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "app-tok")));
    assert_eq!(ext.receive_at(&w, 2).event, Some(ExtEvent::Unlock));

    let h = ext.take_handoff_at(3).expect("handoff held");
    assert!(ext.take_handoff_at(3).is_none(), "taken once");
    let fake = Fake::new(200);
    let mut auth = AuthSession::new(fake.clone());
    block_on(resume_from_handoff(&mut auth, &h, None, DEV, EMAIL)).unwrap();
    assert_eq!(lock_state(&auth), LockState::Open);
    assert!(auth.is_unlocked());

    // the extension's own lock reaches the app
    let w = ext.send(Event::Lock);
    assert!(matches!(
        app.chan.as_mut().unwrap().open(&w).unwrap(),
        Inner::Lock
    ));
}

#[test]
fn other_account_is_refused_and_session_stays_locked() {
    let h = handoff("grace@example.org", "app-tok");
    let fake = Fake::new(200);
    let mut auth = AuthSession::new(fake.clone());
    let r = block_on(resume_from_handoff(&mut auth, &h, None, DEV, EMAIL));
    assert!(r.is_err());
    assert_ne!(lock_state(&auth), LockState::Open);
    assert!(!auth.is_unlocked());
    assert!(fake.seen.borrow().is_empty(), "no request made");
    assert_eq!(*fake.token.borrow(), None);
}

#[test]
fn own_session_wins_else_the_apps_token() {
    let own = seal_session(&master(), DEV, "own-tok").unwrap();

    let fake = Fake::new(200);
    let mut auth = AuthSession::new(fake.clone());
    block_on(resume_from_handoff(
        &mut auth,
        &handoff(EMAIL, "app-tok"),
        Some(&own),
        DEV,
        EMAIL,
    ))
    .unwrap();
    assert_eq!(auth.session_token(), Some("own-tok"));
    assert_eq!(*fake.token.borrow(), Some("own-tok".into()));

    let fake = Fake::new(200);
    let mut auth = AuthSession::new(fake.clone());
    block_on(resume_from_handoff(
        &mut auth,
        &handoff(EMAIL, "app-tok"),
        None,
        DEV,
        EMAIL,
    ))
    .unwrap();
    assert_eq!(auth.session_token(), Some("app-tok"));
}

#[test]
fn unopened_own_session_is_refused_without_falling_back_to_the_apps_token() {
    let wrong = seal_session(&MasterKey::from_bytes([1; 32]), DEV, "stale").unwrap();
    for sealed in [
        &wrong[..],
        &seal_session(&master(), "dev-2", "stale").unwrap()[..],
    ] {
        let fake = Fake::new(200);
        let mut auth = AuthSession::new(fake.clone());
        let r = block_on(resume_from_handoff(
            &mut auth,
            &handoff(EMAIL, "app-tok"),
            Some(sealed),
            DEV,
            EMAIL,
        ));
        assert!(r.is_err());
        assert!(fake.seen.borrow().is_empty(), "no request made");
        assert_eq!(auth.session_token(), None);
        assert!(!auth.is_unlocked());
    }
}

#[test]
fn signed_out_and_unpair_clear_handoff_and_record_without_an_open_channel() {
    for ev in [Event::SignedOut, Event::Unpair] {
        let (mut ext, mut app) = connected();
        let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
        ext.receive_at(&w, 1);
        ext.begin(); // reopening: the channel is no longer open, the handoff is still held
        let w = ext.send(ev);
        assert!(matches!(
            w,
            Wire::Refused {
                reason: Reason::Declined
            }
        ));
        assert!(ext.record().is_none(), "{ev:?} drops the record");
        assert!(ext.take_handoff_at(1).is_none(), "{ev:?} drops the handoff");
    }
}

#[test]
fn refused_token_ends_the_session() {
    let mut auth = AuthSession::new(Fake::new(401));
    let r = block_on(resume_from_handoff(
        &mut auth,
        &handoff(EMAIL, "app-tok"),
        None,
        DEV,
        EMAIL,
    ));
    assert!(r.is_err());
    assert_eq!(lock_state(&auth), LockState::VaultClosed);
    assert!(!auth.is_unlocked());
    assert!(!auth.is_signed_in());
}

#[test]
fn lock_drops_a_held_handoff() {
    let (mut ext, mut app) = connected();
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    ext.receive_at(&w, 1);
    let w = app.seal(Inner::Lock);
    assert_eq!(ext.receive_at(&w, 2).event, Some(ExtEvent::Lock));
    assert!(ext.take_handoff_at(2).is_none());
    assert!(ext.record().is_some(), "lock keeps the pair");

    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    ext.receive_at(&w, 3);
    let w = app.seal(Inner::SignedOut);
    assert_eq!(ext.receive_at(&w, 4).event, Some(ExtEvent::SignedOut));
    assert!(ext.take_handoff_at(4).is_none());
    assert!(ext.record().is_none(), "signed_out drops the record");
}

#[test]
fn handoff_expires_after_sixty_seconds() {
    let (mut ext, mut app) = connected();
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    ext.receive_at(&w, 1_000);
    assert!(ext.take_handoff_at(1_000 + HANDOFF_TTL_MS + 1).is_none());
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    ext.receive_at(&w, 1_000);
    assert!(ext.take_handoff_at(1_000 + HANDOFF_TTL_MS).is_some());
}

#[test]
fn expired_handoff_is_dropped_on_receive_and_tick_not_only_on_take() {
    let (mut ext, mut app) = connected();
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    ext.receive_at(&w, 1_000);
    // a later frame drops it
    let w = app.seal(Inner::State(AppState::Open));
    ext.receive_at(&w, 1_000 + HANDOFF_TTL_MS + 1);
    assert!(ext.take_handoff_at(1_000 + HANDOFF_TTL_MS + 1).is_none());

    // a timer tick drops it; a take with a clock gone backwards would otherwise still hand it out
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    ext.receive_at(&w, 5_000);
    ext.tick(5_000 + HANDOFF_TTL_MS + 1);
    assert!(ext.take_handoff_at(5_000).is_none());
}

#[test]
fn unauthenticated_unknown_pair_is_ignored_on_an_open_channel() {
    let (mut ext, mut app) = connected();
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    ext.receive_at(&w, 1);
    let step = ext.receive_at(
        &Wire::Refused {
            reason: Reason::UnknownPair,
        },
        2,
    );
    assert_eq!(step.event, None);
    assert!(ext.record().is_some(), "record kept");
    // the channel still works and the handoff is still held
    let w = app.seal(Inner::State(AppState::Open));
    assert_eq!(
        ext.receive_at(&w, 3).event,
        Some(ExtEvent::State(AppState::Open))
    );
    assert!(ext.take_handoff_at(3).is_some());
}

#[test]
fn unknown_pair_makes_record_none() {
    let (mut ext, _) = connected();
    let rec = ext.record().unwrap();
    let mut ext2 = ExtPeer::from_record(&rec, EMAIL).unwrap();
    ext2.begin();
    let step = ext2.receive_at(
        &Wire::Refused {
            reason: Reason::UnknownPair,
        },
        0,
    );
    assert_eq!(step.event, Some(ExtEvent::Refused(Reason::UnknownPair)));
    assert!(ext2.record().is_none());
    // the first peer is untouched
    assert!(ext.record().is_some());
    let _ = &mut ext;
}

#[test]
fn record_for_another_account_is_refused() {
    let (ext, _) = connected();
    let rec = ext.record().unwrap();
    assert!(matches!(
        ExtPeer::from_record(&rec, "grace@example.org"),
        Err(PairError::Refused(Reason::OtherAccount))
    ));
}

#[test]
fn tampered_or_replayed_frames_end_the_connection() {
    let (mut ext, mut app) = connected();
    let w = app.seal(Inner::Unlock(handoff(EMAIL, "t")));
    assert_eq!(ext.receive_at(&w, 1).event, Some(ExtEvent::Unlock));
    let step = ext.receive_at(&w, 2); // replay
    assert_eq!(step.event, Some(ExtEvent::Refused(Reason::Mismatch)));
    assert!(ext.take_handoff_at(2).is_none());
}
