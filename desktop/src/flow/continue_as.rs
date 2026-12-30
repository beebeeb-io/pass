//! "Continue as": Pass on this Mac takes the account of another Beebeeb app, and leaves its own for them.
//! What the other app left stands in the keychain that our apps share (`beebeeb-continue`), behind Touch ID. Core walks
//! the requests; Pass gets a session of its own, and only keeps it when the vault opened with it.
//! Off macOS there is no such keychain: nothing is found and nothing is left.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::sync::atomic::Ordering;

use beebeeb_continue::{Walked, walk};
use beebeeb_core::auth_flow::continue_as::{ContinueError, end_request};
use beebeeb_core::auth_flow::{HttpRequest, HttpResponse, Method};
use beebeeb_core::kdf::MasterKey;
use beebeeb_pass::http::HttpDriver as _;
use beebeeb_pass::products::{has_pass, products};

use super::*;
use crate::net::{Net, block_on};

/// How the server and the list of devices call this app.
const APP: &str = "pass-macos";

/// The account another app of ours on this Mac is signed in to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    /// The bundle id of that app, and its name as the person knows it.
    pub holder: String,
    pub app: String,
    pub user_id: String,
    pub email: String,
    pub person_name: Option<String>,
    pub stamp: Uuid,
}

impl Account {
    /// What stands behind "Continue as": the name, or the address when the other app has none.
    pub fn who(&self) -> &str {
        self.person_name.as_deref().unwrap_or(&self.email)
    }
}

/// What came out after the person confirmed. No `Debug`.
pub struct Given {
    pub token: Zeroizing<String>,
    pub master: MasterKey,
}

/// Why nobody was signed in. The words are in `app::continue_as`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Cancelled,
    NotRecognized,
    Gone,
    NotOffered,
    NotProven,
    Suspended,
    Deleted,
    TooOften,
    Wrong,
}

/// `None`: a request got no answer.
fn refusal(error: Option<ContinueError>) -> Refused {
    match error {
        Some(ContinueError::SessionRefused) => Refused::Gone,
        Some(ContinueError::ContinueNotOffered | ContinueError::ProductOff) => Refused::NotOffered,
        Some(ContinueError::CallerNotProven) => Refused::NotProven,
        Some(ContinueError::AccountSuspended) => Refused::Suspended,
        Some(ContinueError::AccountDeleted) => Refused::Deleted,
        Some(ContinueError::RateLimited { .. }) => Refused::TooOften,
        _ => Refused::Wrong,
    }
}

/// Takes the question off the screen when the person leaves the page, and remembers that they did.
#[derive(Default)]
pub struct Stop {
    #[cfg(target_os = "macos")]
    question: beebeeb_continue::Stop,
    #[cfg(not(target_os = "macos"))]
    stopped: std::sync::atomic::AtomicBool,
}

impl Stop {
    fn flag(&self) -> &std::sync::atomic::AtomicBool {
        #[cfg(target_os = "macos")]
        return self.question.flag();
        #[cfg(not(target_os = "macos"))]
        return &self.stopped;
    }

    pub fn stop(&self) {
        #[cfg(target_os = "macos")]
        self.question.stop();
        #[cfg(not(target_os = "macos"))]
        self.stopped.store(true, Ordering::SeqCst);
    }

    pub fn is_stopped(&self) -> bool {
        self.flag().load(Ordering::SeqCst)
    }
}

/// The session of Pass that the other apps may continue with. No `Debug`.
pub struct Own<'a> {
    pub api: &'a str,
    pub user_id: &'a str,
    pub email: &'a str,
    pub token: &'a str,
    pub master: &'a MasterKey,
    /// The id of the session in the list of devices, when that is known.
    pub session: Option<&'a str>,
}

/// The keychain that our apps share, with the Touch ID secret of Pass itself: what a test puts a fake in the place of.
/// Everything blocks: call it on a worker.
pub trait Door: Send + Sync {
    /// Whether anything can be left here for other apps.
    fn leaves(&self) -> bool {
        true
    }
    /// The account another app was signed in to last. Asks nobody anything.
    fn find(&self, _api: &str) -> Option<Account> {
        None
    }
    /// Touch ID, once, and then what that app left.
    fn ask(&self, _: &Account, _api: &str, _reason: &str, _: &Stop) -> Result<Given, Refused> {
        Err(Refused::Wrong)
    }
    /// Takes away what that app left: its session is over.
    fn remove(&self, _: &Account) {}
    /// A fresh secret that seals the keybag of Pass.
    fn secret(&self) -> Option<Zeroizing<[u8; 32]>> {
        None
    }
    /// Leaves the session of Pass, unless it stands there already.
    fn keep(&self, _: &Own) {}
    /// Takes away what Pass left.
    fn withdraw(&self) {}
}

pub struct NoDoor;

impl Door for NoDoor {
    fn leaves(&self) -> bool {
        false
    }
}

/// The door of this computer.
pub fn door() -> Arc<dyn Door> {
    #[cfg(target_os = "macos")]
    return Arc::new(mac::Keychain);
    #[cfg(not(target_os = "macos"))]
    return Arc::new(NoDoor);
}

#[cfg(target_os = "macos")]
mod mac {
    use beebeeb_continue::{Asked, Found};

    use super::*;

    const ID: &str = "io.beebeeb.pass";
    const NAME: &str = "Pass";

    pub struct Keychain;

    fn found(a: &Account) -> Found {
        Found {
            holder: a.holder.clone(),
            holder_name: a.app.clone(),
            user_id: a.user_id.clone(),
            email: a.email.clone(),
            person_name: a.person_name.clone(),
            stamp: a.stamp,
        }
    }

    impl Door for Keychain {
        fn find(&self, api: &str) -> Option<Account> {
            beebeeb_continue::find(ID, api).map(|f| Account {
                holder: f.holder,
                app: f.holder_name,
                user_id: f.user_id,
                email: f.email,
                person_name: f.person_name.filter(|n| !n.trim().is_empty()),
                stamp: f.stamp,
            })
        }

        fn ask(&self, a: &Account, api: &str, reason: &str, stop: &Stop) -> Result<Given, Refused> {
            match beebeeb_continue::ask(&found(a), api, reason, &stop.question) {
                Ok(o) => Ok(Given {
                    token: o.token,
                    master: o.master,
                }),
                Err(Asked::Cancelled) => Err(Refused::Cancelled),
                Err(Asked::NotConfirmed) => Err(Refused::NotRecognized),
                Err(Asked::Gone) => Err(Refused::Gone),
                Err(Asked::Failed) => Err(Refused::Wrong),
            }
        }

        fn remove(&self, a: &Account) {
            beebeeb_continue::remove(&found(a));
        }

        fn secret(&self) -> Option<Zeroizing<[u8; 32]>> {
            hello::secret(true).ok()
        }

        fn keep(&self, o: &Own) {
            let (api, id, email, token) = (o.api, o.user_id, o.email, o.token);
            let left = beebeeb_continue::is_left(ID, NAME, api, id, email, None, token)
                || beebeeb_continue::leave(ID, NAME, api, id, email, None, token, o.master);
            if let Some(session) = o.session.filter(|_| left) {
                beebeeb_continue::note_session(ID, token, session);
            }
        }

        fn withdraw(&self) {
            beebeeb_continue::withdraw(ID);
        }
    }
}

/// A client of its own for the requests around the session of Pass: it holds no token until a request gives it one.
pub fn client(wire: &Net) -> Option<Net> {
    let net = wire.apart("")?;
    net.set_token(None);
    Some(net)
}

/// A request of core on the session of `token`. `None`: no answer came. Core's paths are `/api/v1/...`, the driver's
/// address already ends at the API root.
fn send(net: &Net, req: &HttpRequest, token: &str) -> Option<HttpResponse> {
    let method = match req.method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Delete => "DELETE",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
    };
    let path = req.path.strip_prefix("/api").unwrap_or(&req.path);
    let body = req.body.as_ref().map(|b| b.to_string());
    net.set_token(Some(token));
    let answer = block_on(net.request(method, path, body));
    net.set_token(None);
    let (status, text) = answer.ok()?;
    Some(HttpResponse::from_text(status, &Zeroizing::new(text), None))
}

/// The account that can be continued with here. Only the server's 404 is a no: without an answer the person still sees
/// the card, and pressing it says what is wrong.
pub fn find(door: &dyn Door, net: &Net, api: &str) -> Option<Account> {
    let account = door.find(api)?;
    let body = serde_json::json!({ "account_id": account.user_id }).to_string();
    let answer = block_on(net.request("POST", "/v1/auth/app-session", Some(body)));
    (!matches!(answer, Ok((404, _)))).then_some(account)
}

/// The name of this computer in the list of devices.
fn this_computer() -> String {
    let name = host_name().unwrap_or_default();
    let name = name.split('.').next().unwrap_or("").trim();
    if name.is_empty() || name == "localhost" || name.chars().any(char::is_control) {
        return crate::platform::os_name().to_string();
    }
    name.to_string()
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    use std::ffi::{CStr, c_char, c_int};
    unsafe extern "C" {
        fn gethostname(name: *mut c_char, len: usize) -> c_int;
    }
    let mut buf = [0u8; 256];
    // SAFETY: the pointer and the length are those of a live buffer; the call keeps neither.
    let ok = unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    let name = CStr::from_bytes_until_nul(&buf).ok()?;
    ok.then(|| name.to_string_lossy().into_owned())
}

#[cfg(not(unix))]
fn host_name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

/// Signs Pass in to `account`, the one the person saw, after their yes. `net`: see [`client`]. Whatever goes wrong once
/// there is a new session ends that session, and nothing of it stays on this computer.
pub fn continue_as(
    s: &Shared,
    net: &Net,
    door: &dyn Door,
    dir: &Path,
    api: &str,
    account: &Account,
    stop: &Stop,
) -> Result<Opened, Refused> {
    let reason = format!("sign in to Beebeeb Pass as {}", account.email);
    let r = door
        .ask(account, api, &reason, stop)
        .and_then(|given| take(s, net, door, dir, api, account, stop, &given));
    if r.as_ref().is_err_and(|e| *e == Refused::Gone) {
        door.remove(account);
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn take(
    s: &Shared,
    net: &Net,
    door: &dyn Door,
    dir: &Path,
    api: &str,
    account: &Account,
    stop: &Stop,
    given: &Given,
) -> Result<Opened, Refused> {
    let walked = walk(
        APP,
        &this_computer(),
        &account.user_id,
        &given.token,
        &given.master,
        &mut |req, token| send(net, req, token),
    );
    let new = match walked {
        Ok(new) => new,
        Err(Walked { error, still_open }) => {
            if let Some(token) = still_open {
                // Once more; without an answer again it stays in the list of devices until it runs out.
                let _ = send(net, &end_request(), &token);
            }
            return Err(refusal(error));
        }
    };
    if stop.is_stopped() {
        let _ = send(net, &end_request(), &new.token);
        return Err(Refused::Cancelled);
    }
    let email = if new.email.trim().is_empty() {
        &account.email
    } else {
        &new.email
    };
    let mut sess = lock(s);
    // A sign-in that was left half way in here ends first.
    sess.sign_out().tell();
    sess.adopt_session(&new.token);
    let r = open(&mut sess, door, dir, api, email, stop, &given.master);
    if r.is_err() {
        let ended = sess.sign_out();
        sess.auth().driver().set_access(None);
        drop(sess);
        ended.tell();
        // Loading the vault wrote the state of the plan down, with the address.
        crate::access::erase(dir);
    }
    r
}

/// The new session is in `sess`. The vaults open before anything is written, as at a first sign-in (`recover_finish`).
fn open(
    sess: &mut Session,
    door: &dyn Door,
    dir: &Path,
    api: &str,
    email: &str,
    stop: &Stop,
    master: &MasterKey,
) -> Result<Opened, Refused> {
    let refused = |e: PassError| match fail(&e) {
        Fail::NotEnabled => Refused::NotOffered,
        _ => Refused::Wrong,
    };
    if !has_pass(&block_on(products(sess.auth())).map_err(refused)?) {
        return Err(Refused::NotOffered);
    }
    sess.unlock(master).map_err(refused)?;
    let loaded = super::plan::load_vault(sess, dir, email).map_err(refused)?;
    let token = Zeroizing::new(sess.token().ok_or(Refused::Wrong)?);
    if stop.is_stopped() {
        return Err(Refused::Cancelled);
    }
    // Nobody typed a password, so without this secret nothing would open Pass again.
    let secret = door.secret().ok_or(Refused::Wrong)?;
    let bag = Keybag::create_with_hello(api, email, master, &token, &secret)
        .map_err(|_| Refused::Wrong)?;
    crate::pins::erase_unless_account(dir, email);
    let saved = bag
        .save(dir)
        .and_then(|()| loaded.snap.as_ref().map_or(Ok(()), |snap| snap.save(dir)));
    if saved.is_err() {
        Keybag::erase(dir);
        Snapshot::erase(dir);
        return Err(Refused::Wrong);
    }
    Ok(Opened {
        vault: loaded.vault,
        keybag: Some(bag),
        note: loaded.note,
    })
}

#[cfg(test)]
#[path = "continue_as_tests.rs"]
pub(crate) mod tests;
