//! The other app, the shared keychain and the server, all three made up. `app::continue_as` uses them too.

use std::path::PathBuf;

use super::*;
use crate::net::{Backend, fake};

pub const HOST: &str = "drive-tok";
pub const NEW: &str = "pass-tok";
const ACCOUNT: &str = "0b0e7c1a-5a0f-4b7e-9d55-3f1f0c9a7e21";
const API: &str = "http://test/api";
const SECRET: [u8; 32] = [5; 32];
const TYPED: &str = "typed password for the test 1";
const MINT: &str = "/v1/auth/app-session";
const LOGOUT: &str = "/v1/auth/logout";

fn master() -> MasterKey {
    MasterKey::from_bytes([7; 32])
}

fn account() -> Account {
    Account {
        holder: "io.beebeeb.drive".into(),
        app: "Drive".into(),
        user_id: ACCOUNT.into(),
        email: "a@beebeeb.io".into(),
        person_name: None,
        stamp: Uuid::nil(),
    }
}

/// The keychain. `answer`: what the question ends in instead of a yes.
pub struct Fake {
    pub answer: Mutex<Option<Refused>>,
    secret: bool,
    log: Mutex<Vec<String>>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            answer: Mutex::default(),
            secret: true,
            log: Mutex::default(),
        }
    }
}

impl Fake {
    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn say(&self, what: String) {
        self.log.lock().unwrap().push(what);
    }
}

impl Door for Fake {
    fn find(&self, _: &str) -> Option<Account> {
        Some(account())
    }
    fn ask(&self, a: &Account, _: &str, reason: &str, _: &Stop) -> Result<Given, Refused> {
        assert_eq!(reason, format!("sign in to Beebeeb Pass as {}", a.email));
        match *self.answer.lock().unwrap() {
            Some(refused) => Err(refused),
            None => Ok(Given {
                token: Zeroizing::new(HOST.into()),
                master: master(),
            }),
        }
    }
    fn remove(&self, _: &Account) {
        self.say("remove".into());
    }
    fn secret(&self) -> Option<Zeroizing<[u8; 32]>> {
        self.secret.then(|| Zeroizing::new(SECRET))
    }
    fn keep(&self, o: &Own) {
        assert_eq!(*o.master.to_bytes(), [7; 32]);
        assert_eq!(o.user_id, ACCOUNT);
        let session = o.session.unwrap_or("-");
        self.say(format!("keep {} {} {session}", o.email, o.token));
    }
    fn withdraw(&self) {
        self.say("withdraw".into());
    }
}

/// The server: the Pass routes of `fake::Server`, and those of the account.
pub struct Cloud {
    pass: fake::Server,
    /// The answer to the other app's request for a session.
    mint: Mutex<u16>,
    products: Mutex<&'static str>,
    log: Mutex<Vec<(String, Option<String>)>>,
}

impl Cloud {
    pub fn new() -> Arc<Self> {
        let pass = fake::Server::default();
        pass.seed_proof(&master());
        Arc::new(Self {
            pass,
            mint: Mutex::new(201),
            products: Mutex::new(r#"["drive","pass"]"#),
            log: Mutex::default(),
        })
    }

    pub fn net(self: &Arc<Self>) -> Net {
        Net::new(Via(self.clone(), Mutex::default()))
    }

    fn count(&self, path: &str, token: &str) -> usize {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter(|(p, t)| p == path && t.as_deref() == Some(token))
            .count()
    }

    pub fn used(&self, token: &str) -> bool {
        self.count("/v1/pass/vaults", token) > 0
    }

    /// The new session was ended, once. The app does it on a thread of its own.
    pub fn wait_ended(&self) {
        for _ in 0..250 {
            if self.count(LOGOUT, NEW) > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(self.count(LOGOUT, NEW), 1);
        assert_eq!(self.count(LOGOUT, HOST), 0);
    }
}

/// One client of the server, with its own token.
struct Via(Arc<Cloud>, Mutex<Option<String>>);

impl Backend for Via {
    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let token = self.1.lock().unwrap().clone();
        let cloud = &self.0;
        cloud
            .log
            .lock()
            .unwrap()
            .push((path.to_string(), token.clone()));
        if cloud.pass.offline.load(Ordering::SeqCst) {
            return Err(TransportError::Network("connection refused".into()));
        }
        let json = |v: serde_json::Value| Ok((200, v.to_string()));
        match (method, path) {
            ("POST", MINT) => {
                let status = *cloud.mint.lock().unwrap();
                if status != 201 {
                    return Ok((status, "{}".into()));
                }
                if token.as_deref() != Some(HOST) {
                    return Ok((401, "{}".into()));
                }
                let sent: serde_json::Value = serde_json::from_str(&body.unwrap()).unwrap();
                assert_eq!(sent["app"], "pass-macos");
                Ok((
                    201,
                    serde_json::json!({
                        "session_id": "c4a1f6d2-9b1e-4a55-8f0e-2f6f3f1b7a10", "session_token": NEW,
                        "key_state": "locked", "user_id": ACCOUNT, "email": "a@beebeeb.io",
                    })
                    .to_string(),
                ))
            }
            ("POST", LOGOUT) => json(serde_json::json!({})),
            ("GET", "/v1/auth/me") => {
                let products: serde_json::Value =
                    serde_json::from_str(*cloud.products.lock().unwrap()).unwrap();
                json(serde_json::json!({
                    "user_id": ACCOUNT, "email": "a@beebeeb.io", "products": products,
                }))
            }
            ("GET", "/v1/account/sessions") => json(serde_json::json!({ "sessions": [
                { "id": "another", "is_current": false }, { "id": "own-session", "is_current": true },
            ]})),
            ("GET", "/v1/auth/password-wrap") => {
                let wrap = beebeeb_core::password_wrap::wrap_master_key(&master(), TYPED, ACCOUNT)
                    .unwrap();
                json(serde_json::json!({
                    "stored": true, "password_counter": 1,
                    "password_wrap": beebeeb_pass::api::b64(&wrap.to_bytes()),
                }))
            }
            ("POST", "/v1/auth/key-proof/finish") => {
                let (status, _) = cloud.pass.call(method, path, body)?;
                Ok((status, r#"{"key_state":"proven"}"#.into()))
            }
            _ => cloud.pass.call(method, path, body),
        }
    }

    fn set_token(&self, token: Option<&str>) {
        *self.1.lock().unwrap() = token.map(str::to_string);
    }

    fn apart(&self) -> Option<Net> {
        Some(self.0.net())
    }
}

/// Runs it on a computer without Pass; the folder must be empty again after an error.
fn run(cloud: &Arc<Cloud>, door: &Fake, stop: &Stop) -> (Result<Opened, Refused>, Shared, PathBuf) {
    let dir = std::env::temp_dir().join(format!("bbpass-cf-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let s: Shared = Arc::new(Mutex::new(Session::new(cloud.net())));
    let net = client(&cloud.net()).unwrap();
    let r = continue_as(&s, &net, door, &dir, API, &account(), stop);
    assert_eq!(net.token(), None);
    let open = lock(&s).is_unlocked();
    assert_eq!(open, r.is_ok());
    if r.is_err() {
        assert!(Keybag::load(&dir).is_none() && Snapshot::load(&dir).is_none());
        assert!(!dir.join("pass.json").exists());
        assert_eq!(lock(&s).token(), None);
    }
    (r, s, dir)
}

fn refused(cloud: &Arc<Cloud>, door: &Fake, stop: &Stop) -> Refused {
    let (r, _, dir) = run(cloud, door, stop);
    let _ = std::fs::remove_dir_all(dir);
    r.err().expect("nobody is signed in")
}

#[test]
fn it_opens_with_touch_id_only_and_a_typed_password_gives_it_one() {
    let (cloud, door) = (Cloud::new(), Fake::default());
    let (r, s, dir) = run(&cloud, &door, &Stop::default());
    let bag = r.ok().unwrap().keybag.unwrap();
    assert_eq!(cloud.count(LOGOUT, NEW), 0);
    assert_eq!(cloud.count("/v1/auth/me", HOST), 0);
    let disk = Keybag::load(&dir).unwrap();
    for bag in [&bag, &disk] {
        assert!(!bag.has_password());
        let (m, token) = bag.open_hello(&SECRET).unwrap();
        assert_eq!((*m.to_bytes(), token.as_str()), ([7; 32], NEW));
        assert_eq!(bag.open_password(TYPED).err(), Some(KeyError::Wrong));
    }
    // The server took the typed password: the copy opens, and the new keybag has a password.
    let mut sess = lock(&s);
    sess.lock();
    sess.adopt_session("tok-2");
    let o = crate::flow::lock::reopen_signed_in(&mut sess, &dir, &bag, TYPED, false).ok();
    assert!(o.unwrap().keybag.unwrap().has_password());
    let (m, token) = Keybag::load(&dir).unwrap().open_password(TYPED).unwrap();
    assert_eq!((*m.to_bytes(), token.as_str()), ([7; 32], "tok-2"));
    drop(sess);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn whatever_goes_wrong_after_the_new_session_ends_it_and_writes_nothing() {
    let cloud = Cloud::new();
    *cloud.products.lock().unwrap() = r#"["drive"]"#;
    let r = refused(&cloud, &Fake::default(), &Stop::default());
    assert_eq!(r, Refused::NotOffered);
    cloud.wait_ended();

    let (cloud, door) = (
        Cloud::new(),
        Fake {
            secret: false,
            ..Fake::default()
        },
    );
    assert_eq!(refused(&cloud, &door, &Stop::default()), Refused::Wrong);
    cloud.wait_ended();

    // Another key than the one of the account.
    let cloud = Cloud::new();
    cloud.pass.seed_proof(&MasterKey::from_bytes([8; 32]));
    let r = refused(&cloud, &Fake::default(), &Stop::default());
    assert_eq!(r, Refused::Wrong);
    cloud.wait_ended();

    // The person left the page while it ran.
    let (cloud, stop) = (Cloud::new(), Stop::default());
    stop.stop();
    assert_eq!(refused(&cloud, &Fake::default(), &stop), Refused::Cancelled);
    cloud.wait_ended();
}

#[test]
fn a_no_of_the_person_or_of_the_other_session_makes_nothing() {
    let (cloud, door) = (Cloud::new(), Fake::default());
    *door.answer.lock().unwrap() = Some(Refused::Cancelled);
    assert_eq!(refused(&cloud, &door, &Stop::default()), Refused::Cancelled);
    assert!(cloud.log.lock().unwrap().is_empty() && door.log().is_empty());

    for (status, want) in [
        (401, Refused::Gone),
        (404, Refused::NotOffered),
        (429, Refused::TooOften),
        (500, Refused::Wrong),
    ] {
        let (cloud, door) = (Cloud::new(), Fake::default());
        *cloud.mint.lock().unwrap() = status;
        assert_eq!(refused(&cloud, &door, &Stop::default()), want);
        assert!(!cloud.used(NEW) && cloud.count(LOGOUT, NEW) == 0);
        // What the other app left goes only when its session is over.
        assert_eq!(door.log(), vec!["remove"; usize::from(status == 401)]);
    }
}

#[test]
fn only_a_404_hides_the_card() {
    for (status, shown) in [(401, true), (404, false), (500, true)] {
        let cloud = Cloud::new();
        *cloud.mint.lock().unwrap() = status;
        let net = client(&cloud.net()).unwrap();
        assert_eq!(find(&Fake::default(), &net, API).is_some(), shown);
        assert_eq!(*cloud.log.lock().unwrap(), [(MINT.to_string(), None)]);
    }
    let cloud = Cloud::new();
    cloud.pass.offline.store(true, Ordering::SeqCst);
    let net = client(&cloud.net()).unwrap();
    assert_eq!(find(&Fake::default(), &net, API), Some(account()));
}
