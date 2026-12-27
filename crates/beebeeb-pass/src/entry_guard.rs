//! The rule for the "Beebeeb Pass" entry (the 12 words and the account password): a client holds it with its hidden
//! values taken out ([`withhold`]), gets them only for a fresh confirmation ([`reveal`]), and can never write the
//! blanks back ([`guard_write`]).
use std::sync::Mutex;

use beebeeb_core::kdf::MasterKey;
use beebeeb_core::product_keys::ProductKey;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::step_up_with;
use crate::api::{PassTransport, Role};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::entry_seal::{SEALED, blocks};
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::{
    EARLIER_WORDS, Field, FieldKind, Item, all_key_entry_words, kept_words, key_entry_protected,
    key_entry_words,
};
use crate::share::has_others;
use crate::sync::SyncClient;
use crate::travel::{TRAVEL_MODE, refuse_travelling};
use crate::upgrade::{key_entries_in, words_open};
use crate::{lock, persist};

/// Key in `Item::extra` of a withheld item: the names of the fields whose value was taken out.
pub const WITHHELD: &str = "bb_withheld";
/// Key in `Item::extra` of a withheld item: it holds secrets that this master key does not open.
pub const LOCKED: &str = "bb_locked";
pub const WRONG_PASSWORD: &str = "wrong_password";
pub const CONFIRM_REQUIRED: &str = "confirm_required";

pub(crate) const WORDS_FIELD: &str = "Master key";
pub(crate) const PASSWORD_FIELD: &str = "Password";
/// Wait after a 429 whose body carries no `retry_after`.
const SERVER_WAIT_MS: u64 = 30_000;

fn code(c: impl Into<String>) -> PassError {
    PassError::Auth(c.into())
}

/// The entry itself, or an item of any other type that still carries its `bb_account` mark.
pub fn is_protected(item: &Item) -> bool {
    item.is_key_entry()
}

/// Why the entry of an imported file must not go into the account's vault `vault`; `None` when it may. Travel mode may hide
/// the entry the account has, and others in the vault would read the words.
pub async fn keep_out<D: HttpDriver>(auth: &AuthSession<D>, vault: &Uuid) -> Option<&'static str> {
    match refuse_travelling(auth, TRAVEL_MODE).await {
        Ok(()) => {}
        Err(PassError::Auth(c)) if c == TRAVEL_MODE => return Some("travel mode is on"),
        Err(_) => return Some("couldn't check if travel mode is on"),
    }
    match has_others(auth, vault).await {
        Ok(false) => None,
        Ok(true) => Some("this vault is shared"),
        Err(_) => Some("couldn't check who can see this vault"),
    }
}

/// For each of `entries` (the Beebeeb Pass entries of an imported file) why it must not go into `vault`; `None` when it may.
/// [`keep_out`] in an account (`auth`; `None` for an offline vault), then: its words must open this account or vault
/// (`root`), and no own vault may hold an entry already. At most one may go in. Words that no held entry has are only in
/// the file: the reason says to keep it.
pub async fn keep_entries_out<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: Option<&AuthSession<D>>,
    client: &mut SyncClient<T, C>,
    root: &ProductKey,
    vault: &Uuid,
    entries: &[Item],
) -> Vec<Option<&'static str>> {
    if let Some(auth) = auth
        && let Some(why) = keep_out(auth, vault).await
    {
        return vec![Some(why); entries.len()];
    }
    let Ok(mut held) = own_entries(client, root).await else {
        return vec![Some("couldn't check your vaults"); entries.len()];
    };
    entries
        .iter()
        .map(|e| {
            let mut e = e.clone();
            client.opened_entry(&mut e);
            let words = all_key_entry_words(&e);
            let locked = blocks(&e);
            // Said first: the file may be the only place these words are.
            if !words.is_empty() && !key_entry_words(&e).is_some_and(|w| words_open(&w, root)) {
                return Some("its 12 words are for another account or vault, so keep this file");
            }
            if words.is_empty() && !locked.is_empty() {
                return Some(
                    "its 12 words are locked with another account's key, so keep this file",
                );
            }
            if held.is_empty() {
                held.push((words, locked));
                return None;
            }
            let has_all = |(w, b): &Held| {
                words.iter().all(|x| w.contains(x)) && locked.iter().all(|x| b.contains(x))
            };
            if held.iter().any(has_all) {
                Some("your vault already has it")
            } else {
                Some("the entry in your vault doesn't have these 12 words, so keep this file")
            }
        })
        .collect()
}

/// The words of one entry, and the blocks that are not this master key's.
type Held = (Vec<Zeroizing<String>>, Vec<String>);

/// What each entry in the vaults this root owns holds.
async fn own_entries<T: PassTransport, C: PassCache>(
    client: &mut SyncClient<T, C>,
    root: &ProductKey,
) -> Result<Vec<Held>, PassError> {
    let mut held = Vec::new();
    for v in client.list_vaults_live(root).await? {
        if v.role != Role::Owner {
            continue;
        }
        for e in key_entries_in(client, &v.id).await? {
            held.push((all_key_entry_words(&e), blocks(&e)));
        }
    }
    Ok(held)
}

/// The fields whose value [`withhold`] takes out, and that are stored in their own envelope: hidden ones, and the words
/// (also earlier ones) and password by name too, since an old client may have changed the kind of these.
pub(crate) fn holds_secret(f: &Field) -> bool {
    f.kind == FieldKind::Hidden
        || [WORDS_FIELD, EARLIER_WORDS, PASSWORD_FIELD].contains(&f.name.as_str())
}

/// The item without its hidden values, with their field names under [`WITHHELD`], and [`LOCKED`] in the place of the blocks
/// that this master key does not open. Other items come back unchanged.
pub fn withhold(item: &Item) -> Item {
    let mut out = item.clone();
    if !is_protected(item) {
        return out;
    }
    let mut names = Vec::new();
    let sections = out.sections.iter_mut().flat_map(|s| s.fields.iter_mut());
    for f in out.fields.iter_mut().chain(sections) {
        if holds_secret(f) && !f.value.is_empty() {
            f.value.clear();
            names.push(f.name.clone());
        }
    }
    out.extra.insert(WITHHELD.into(), names.into());
    if !blocks(item).is_empty() {
        out.extra.insert(LOCKED.into(), true.into());
    }
    out.extra.remove(SEALED);
    out
}

/// Did [`withhold`] take the value out of this field of `item`? The names alone don't tell: another field may have the
/// same name, and that one still has its value.
pub fn was_withheld(item: &Item, field: &Field) -> bool {
    field.value.is_empty()
        && holds_secret(field)
        && item
            .extra
            .get(WITHHELD)
            .and_then(|v| v.as_array())
            .is_some_and(|names| {
                names
                    .iter()
                    .any(|n| n.as_str() == Some(field.name.as_str()))
            })
}

/// Proof that the user confirmed for one item, good for one use: private, not `Clone`, consumed by value.
pub struct Confirmed {
    item_id: Uuid,
}

/// For a caller that just opened the master key again (password, Touch ID, Windows Hello): the opened key must be the
/// session's.
pub fn confirm_with_master(
    session_key: &MasterKey,
    opened_key: &MasterKey,
    item_id: Uuid,
) -> Result<Confirmed, PassError> {
    if session_key.to_bytes()[..] != opened_key.to_bytes()[..] {
        return Err(code(WRONG_PASSWORD));
    }
    Ok(Confirmed { item_id })
}

/// A driver without a network, for the throwaway session in [`open_here`].
struct NoNetwork;

impl HttpDriver for NoNetwork {
    async fn request(
        &self,
        _method: &str,
        _path: &str,
        _body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        Err(TransportError::Network("offline".into()))
    }
}

/// Opens `sealed` with the password and returns the key. It unlocks a throwaway session, so a wrong password counts in
/// the same back-off as the lock screen's.
async fn open_here(
    session_key: &MasterKey,
    sealed: &[u8],
    password: &str,
    now_ms: u64,
) -> Result<MasterKey, PassError> {
    const DEVICE: &str = "confirm";
    let sealed_session = persist::seal_session(session_key, DEVICE, "none")?;
    let mut probe = AuthSession::new(NoNetwork);
    lock::unlock_password(
        &mut probe,
        sealed,
        password,
        &sealed_session,
        DEVICE,
        now_ms,
    )
    .await
    .map_err(|e| match e {
        // The password opened a key, but not this session's.
        PassError::Decrypt => code(WRONG_PASSWORD),
        e => e,
    })?;
    let opened = probe.master_key().ok_or(PassError::Locked)?;
    Ok(MasterKey::from_bytes(*opened.to_bytes()))
}

/// Passes requests on and keeps the last answer when it was a refusal: the step-up only returns core's code, which is
/// the same for a wrong password and for any 401, and drops the server's `retry_after`.
struct KeepRefusal<'a, D> {
    driver: &'a D,
    last: Mutex<Option<(u16, String)>>,
}

impl<D: HttpDriver> HttpDriver for KeepRefusal<'_, D> {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let answer = self.driver.request(method, path, body).await;
        let refusal = match &answer {
            Ok((status, body)) | Err(TransportError::Http { status, body }) if *status >= 400 => {
                Some((*status, body.clone()))
            }
            _ => None,
        };
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = refusal;
        answer
    }
}

/// Asks the server whether this is the account password.
async fn check_with_server<D: HttpDriver>(
    auth: &AuthSession<D>,
    password: &str,
    now_ms: u64,
) -> Result<(), PassError> {
    if password.is_empty() {
        return Err(code(WRONG_PASSWORD));
    }
    let driver = KeepRefusal {
        driver: auth.driver(),
        last: Mutex::new(None),
    };
    let result = step_up_with(&driver, password).await;
    let refusal = driver.last.into_inner().unwrap_or_else(|e| e.into_inner());
    match (result, refusal) {
        (Ok(_), _) => {
            lock::reset_attempts();
            Ok(())
        }
        // Not about the password: the session ended, or the account's sign-in is locked for a while.
        (Err(_), Some((401, _))) => Err(refused_401(auth).await),
        (Err(_), Some((429, body))) => {
            let wait_ms = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v["retry_after"].as_u64())
                .map_or(SERVER_WAIT_MS, |secs| secs.saturating_mul(1000));
            let until = now_ms.saturating_add(wait_ms);
            Err(code(format!("rate_limited:{until}")))
        }
        // The server answered the start and the password failed on that answer.
        (Err(PassError::Auth(c)), _) if c == "invalid_credentials" => Err(code(WRONG_PASSWORD)),
        (Err(e), _) => Err(e),
    }
}

/// What a 401 on the step-up means, asked with a plain read as [`lock::resume`] does: that read refused too is the ended
/// session, returned as the 401 that ends it in the client. Otherwise `server`: no verdict on the password.
async fn refused_401<D: HttpDriver>(auth: &AuthSession<D>) -> PassError {
    match auth.driver().request("GET", "/v1/pass/vaults", None).await {
        Ok((401, body)) | Err(TransportError::Http { status: 401, body }) => {
            TransportError::Http { status: 401, body }.into()
        }
        _ => code("server"),
    }
}

/// The server gave no verdict on the password: not reached, down, the account's sign-in is locked, or it has
/// no password check there.
fn server_cannot_tell(e: &PassError) -> bool {
    match e {
        PassError::Transport(TransportError::Network(_)) => true,
        PassError::Auth(c) => c == "server" || c == "opaque_unavailable",
        _ => false,
    }
}

/// Confirms with the account password. The server decides, because `sealed` (this device's sealed master key) stays under
/// the old password after a change on another device. Only when the server cannot tell does the password have to open
/// `sealed`. Errors: `wrong_password`, `rate_limited:<until ms>`, `Transport` with status 401 when the session ended, or
/// the server's error when `sealed` is of no use either.
pub async fn confirm_with_password<D: HttpDriver>(
    auth: &AuthSession<D>,
    sealed: Option<&[u8]>,
    password: &str,
    item_id: Uuid,
    now_ms: u64,
) -> Result<Confirmed, PassError> {
    auth.pass_root()?; // locked or ended: nothing to confirm
    let session_key = auth.master_key().ok_or(PassError::Locked)?;
    let server_error = match check_with_server(auth, password, now_ms).await {
        Ok(()) => return Ok(Confirmed { item_id }),
        Err(e) if server_cannot_tell(&e) => e,
        Err(e) => return Err(e),
    };
    let Some(sealed) = sealed else {
        return Err(server_error);
    };
    match open_here(session_key, sealed, password, now_ms).await {
        Ok(opened) => confirm_with_master(session_key, &opened, item_id),
        // Too many wrong tries here: only the server can confirm now.
        Err(PassError::Auth(c)) if c == "local_check_off" => Err(server_error),
        Err(e) => Err(e),
    }
}

/// The entry's secrets. `words` is empty when the entry holds none.
pub struct KeyEntrySecrets {
    pub words: Zeroizing<String>,
    pub password: Option<Zeroizing<String>>,
    /// The words it held before ([`EARLIER_WORDS`]), in their order.
    pub earlier: Vec<Zeroizing<String>>,
}

/// The secrets of the full `item` with id `item_id`, for a proof made for that item.
pub fn reveal(
    confirmed: Confirmed,
    item_id: &Uuid,
    item: &Item,
) -> Result<KeyEntrySecrets, PassError> {
    if confirmed.item_id != *item_id {
        return Err(code(CONFIRM_REQUIRED));
    }
    if !is_protected(item) {
        return Err(PassError::Format("not the Beebeeb Pass entry".into()));
    }
    Ok(KeyEntrySecrets {
        words: key_entry_words(item).unwrap_or_default(),
        password: item
            .fields
            .iter()
            .find(|f| f.name == PASSWORD_FIELD && !f.value.is_empty())
            .map(|f| Zeroizing::new(f.value.clone())),
        earlier: item
            .fields
            .iter()
            .filter(|f| f.name == EARLIER_WORDS && !f.value.is_empty())
            .map(|f| kept_words(&f.value))
            .collect(),
    })
}

/// What a client save may write over `stored` (`None`: a new item). Of the entry only trashed, archived, favourite, pinned
/// and tags change; everything else stays as stored. A save that drops the entry's mark, makes an entry, or carries
/// withheld blanks for another item is refused. A caller that cannot find the stored item must fail, not pass `None`.
pub fn guard_write(stored: Option<&Item>, incoming: Item) -> Result<Item, PassError> {
    match stored {
        Some(stored) if is_protected(stored) => {
            if !is_protected(&incoming) {
                return Err(key_entry_protected());
            }
            Ok(Item {
                trashed: incoming.trashed,
                archived: incoming.archived,
                favorite: incoming.favorite,
                pinned: incoming.pinned,
                tags: incoming.tags,
                ..stored.clone()
            })
        }
        _ if is_protected(&incoming) || incoming.extra.contains_key(WITHHELD) => {
            Err(key_entry_protected())
        }
        _ => Ok(incoming),
    }
}

/// The encrypted export of vaults that hold the entry needs a confirmation (`confirm_required` without one).
pub fn check_export(holds_entry: bool, confirmed: Option<Confirmed>) -> Result<(), PassError> {
    if holds_entry && confirmed.is_none() {
        return Err(code(CONFIRM_REQUIRED));
    }
    Ok(())
}
