//! One-time codes in emergency access: the owner's yes for a trusted contact, and what the contact's view leaves out.
//!
//! The yes is the grant id in the sealed data of the owner's vaults (`"emergency_codes": ["<grant id>"]` in
//! `encrypted_meta`). Only the owner can write it and the server can't read it. One own vault that has it is a yes for all
//! of them. While travel mode is on, or not known, nothing is said about codes and nothing is written.
use std::collections::BTreeSet;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::api::{PassTransport, Role, UpdateVault, VaultRow, b64, unb64};
use crate::auth::AuthSession;
use crate::cache::PassCache;
use crate::emergency::{Grant, bad, emergency_confirm, emergency_list, grant_id};
use crate::entry_guard::holds_secret;
use crate::entry_move::seal_open_entries;
use crate::envelope::{VaultKey, open_vault_meta_raw, seal_vault_meta_raw, unwrap_vault_key};
use crate::error::{PassError, TransportError};
use crate::http::HttpDriver;
use crate::model::{Field, FieldKind, Item, key_entry_open};
use crate::peers::PeerStore;
use crate::share::has_others;
use crate::sync::SyncClient;
use crate::travel::{TRAVEL_MODE, refuse_travelling};

/// Key in a vault's data: the ids of the grants whose contact may use the one-time codes.
pub const META_CODES: &str = "emergency_codes";
/// How often a vault is read again after another device changed its data.
const READ_AGAIN: u32 = 3;
const HOME: &str = "beebeeb.io";

/// Codes are a question only for an own contact that is confirmed.
fn confirmed(g: &Grant) -> bool {
    g.mine && matches!(g.status.as_str(), "active" | "requested" | "released")
}

/// The ids in the mark of one vault's data.
fn marked(meta: &Map<String, Value>) -> impl Iterator<Item = &str> {
    meta.get(META_CODES)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

pub(crate) fn has_mark(meta: &Map<String, Value>, id: &str) -> bool {
    marked(meta).any(|m| m == id)
}

/// Puts `id` in or takes it out, and drops ids that are no grant of this account any more. False: nothing to write.
fn change_mark(meta: &mut Map<String, Value>, id: &str, own: &BTreeSet<String>, on: bool) -> bool {
    if has_mark(meta, id) == on {
        return false;
    }
    let mut ids: BTreeSet<String> = marked(meta)
        .filter(|m| *m != id && own.contains(*m))
        .map(str::to_string)
        .collect();
    if on {
        ids.insert(id.to_string());
    }
    if ids.is_empty() {
        meta.remove(META_CODES);
    } else {
        meta.insert(META_CODES.into(), ids.into_iter().collect());
    }
    true
}

/// The owner's vaults as the server has them now. None at all is an error: then nothing is known about the mark.
async fn own_rows<T: PassTransport, C: PassCache>(
    client: &SyncClient<T, C>,
) -> Result<Vec<VaultRow>, PassError> {
    let mut rows = client.transport().list_vaults().await?.vaults;
    rows.retain(|r| r.role == Role::Owner);
    if rows.is_empty() {
        return Err(bad("vaults"));
    }
    Ok(rows)
}

fn open_row<D: HttpDriver>(
    auth: &AuthSession<D>,
    row: &VaultRow,
) -> Result<(VaultKey, Map<String, Value>), PassError> {
    let key = unwrap_vault_key(auth.pass_root()?, &row.id, &unb64(&row.wrapped_key)?)?;
    let meta = open_vault_meta_raw(&key, &row.id, &unb64(&row.encrypted_meta)?)?;
    Ok((key, meta))
}

async fn all_marks<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
) -> Result<BTreeSet<String>, PassError> {
    let mut out = BTreeSet::new();
    for row in own_rows(client).await? {
        let (_, meta) = open_row(auth, &row)?;
        out.extend(marked(&meta).map(str::to_string));
    }
    Ok(out)
}

/// [`emergency_list`], with `codes` for own grants that are active, requested or released. Not known: `None`, and the
/// list still comes; `travel` says that it is because travel mode is on.
pub async fn list_with_codes<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
) -> Result<Vec<Grant>, PassError> {
    let mut list = emergency_list(auth).await?;
    if !list.iter().any(confirmed) {
        return Ok(list);
    }
    let travel = refuse_travelling(auth, TRAVEL_MODE).await;
    let travelling = matches!(&travel, Err(PassError::Auth(c)) if c == TRAVEL_MODE);
    let marks = match travel {
        Ok(()) => all_marks(auth, client).await.ok(),
        Err(_) => None,
    };
    for g in list.iter_mut().filter(|g| confirmed(g)) {
        g.codes = marks.as_ref().map(|m| m.contains(&g.id));
        g.travel = travelling;
    }
    Ok(list)
}

/// Writes the mark of one vault. Changed by another device in between: read again and tried again.
async fn write_mark<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    row: &VaultRow,
    id: &str,
    own: &BTreeSet<String>,
    on: bool,
) -> Result<(), PassError> {
    let mut row = row.clone();
    let mut again = READ_AGAIN;
    loop {
        let (key, mut meta) = open_row(auth, &row)?;
        if !change_mark(&mut meta, id, own, on) {
            return Ok(());
        }
        let body = UpdateVault {
            encrypted_meta: b64(&seal_vault_meta_raw(&key, &row.id, &meta)?),
            base_revision: row.revision,
        };
        match client.transport().update_vault(&row.id, &body).await {
            Ok(_) => return Ok(()),
            Err(TransportError::Conflict { .. }) if again > 0 => again -= 1,
            Err(e) => return Err(e.into()),
        }
        let vault = row.id;
        row = match own_rows(client).await?.into_iter().find(|r| r.id == vault) {
            Some(r) => r,
            None if on => return Err(PassError::UnknownVault(vault)),
            // Deleted: its mark is gone too. Not when travel mode only hides it.
            None => return refuse_travelling(auth, TRAVEL_MODE).await,
        };
    }
}

/// Writes or removes the mark. Only for an own grant that is active, requested or released.
///
/// On: into every own vault without others (none: the first own one), and one of them is enough. Off: out of every own
/// vault, and one that fails is an error, so nobody reads "left out" when it is not.
pub async fn set_codes<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &SyncClient<T, C>,
    id: &str,
    allow: bool,
) -> Result<(), PassError> {
    let id = grant_id(id)?;
    refuse_travelling(auth, TRAVEL_MODE).await?;
    let grants = emergency_list(auth).await?;
    if !grants.iter().any(|g| g.id == id && confirmed(g)) {
        return Err(PassError::Format("not a confirmed contact".into()));
    }
    let own: BTreeSet<String> = grants
        .into_iter()
        .filter(|g| g.mine)
        .map(|g| g.id)
        .collect();
    let rows = own_rows(client).await?;
    let mut failed = None;
    let mut into: Vec<&VaultRow> = Vec::new();
    for row in &rows {
        if !allow {
            into.push(row);
            continue;
        }
        match has_others(auth, &row.id).await {
            Ok(false) => into.push(row),
            Ok(true) => {}
            Err(e) => failed = Some(e),
        }
    }
    if into.is_empty() && failed.is_none() {
        into.extend(rows.first());
    }
    let mut written = false;
    for row in into {
        match write_mark(auth, client, row, id, &own, allow).await {
            Ok(()) => written = true,
            Err(e) => failed = Some(e),
        }
    }
    match failed {
        Some(e) if !(allow && written) => Err(e),
        _ => Ok(()),
    }
}

/// Locks every own entry first, then [`emergency_confirm`], then the mark. While an own entry is not locked nothing is
/// confirmed. False: confirmed, but without codes.
pub async fn confirm_with_codes<D: HttpDriver, T: PassTransport, C: PassCache>(
    auth: &AuthSession<D>,
    client: &mut SyncClient<T, C>,
    store: &mut PeerStore,
    id: &str,
    compared: bool,
    key_fp: &str,
) -> Result<bool, PassError> {
    let id = grant_id(id)?;
    refuse_travelling(auth, TRAVEL_MODE).await?;
    let root = auth.pass_root()?;
    let vaults = client.list_vaults_live(root).await?;
    let owned: Vec<Uuid> = vaults
        .iter()
        .filter(|v| v.role == Role::Owner)
        .map(|v| v.id)
        .collect();
    let sealed = seal_open_entries(Some(auth), client, root, &owned, true).await;
    if sealed.left > 0 {
        return Err(sealed.last.unwrap_or_else(key_entry_open));
    }
    emergency_confirm(auth, store, id, compared, key_fp).await?;
    Ok(set_codes(auth, client, id, true).await.is_ok())
}

fn all_fields(item: &mut Item) -> impl Iterator<Item = &mut Field> {
    let sections = item.sections.iter_mut().flat_map(|s| s.fields.iter_mut());
    item.fields.iter_mut().chain(sections)
}

/// Takes every one-time secret out of an item; true when there was one.
pub(crate) fn hold_codes(item: &mut Item) -> bool {
    let mut held = item.totp.take().is_some_and(|t| !t.trim().is_empty());
    for f in all_fields(item) {
        // `otpauth://`, and the `otpauth-migration://` of an export from an authenticator app.
        let uri = f.value.trim_start().get(..7);
        let secret =
            f.kind == FieldKind::Otp || uri.is_some_and(|u| u.eq_ignore_ascii_case("otpauth"));
        if secret && !f.value.is_empty() {
            f.value.clear();
            held = true;
        }
    }
    held
}

/// The host of a website as a browser reads it: also without a scheme, with a name before `@`, a port or a dot at the end.
fn site_host(url: &str) -> String {
    let url = url.trim().to_ascii_lowercase();
    let end = |c: char| matches!(c, '/' | '\\' | '?' | '#');
    // A scheme counts only before the first end: "a.com/?to=https://b.com" is on a.com.
    let head = url.find(end).unwrap_or(url.len());
    let rest = match url[..head].split_once(':') {
        Some((scheme, after))
            if matches!(scheme, "http" | "https")
                || (after.is_empty() && !scheme.contains('.')) =>
        {
            &url[scheme.len() + 1..]
        }
        _ => &url[..],
    };
    let rest = rest.trim_start_matches(['/', '\\']);
    let place = rest.split(end).next().unwrap_or_default();
    let host = place.rsplit('@').next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default();
    host.trim().trim_end_matches('.').to_string()
}

fn is_home(host: &str) -> bool {
    host.strip_suffix(HOME)
        .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
}

/// What a Beebeeb login still shows: an email, a username or a website. A field is secret by its kind or name first.
fn may_stay(f: &Field) -> bool {
    let name = f.name.trim().to_lowercase();
    !holds_secret(f)
        && match f.kind {
            FieldKind::Email | FieldKind::Url => name != "password",
            FieldKind::Text => ["username", "user", "email", "website"].contains(&name.as_str()),
            _ => false,
        }
}

/// A login for Beebeeb itself: of its fields the contact's view shows only an email, a username and a website, and no notes,
/// code or passkey. True for an item that is one: a website, a link field or a passkey of `beebeeb.io`. The entry has its own
/// rule and is never one.
pub(crate) fn hold_account_login(item: &mut Item) -> bool {
    let site = |u: &str| is_home(&site_host(u));
    let home_key = |rp: &str| is_home(&site_host(rp));
    if item.is_key_entry()
        || !(item.urls.iter().any(|u| site(u))
            || all_fields(item).any(|f| f.kind == FieldKind::Url && site(&f.value))
            || item.passkeys.iter().any(|p| home_key(&p.rp_id)))
    {
        return false;
    }
    for f in all_fields(item) {
        if !may_stay(f) {
            f.value.clear();
        }
    }
    item.notes.clear();
    hold_codes(item);
    item.passkeys.retain(|p| !home_key(&p.rp_id));
    true
}

#[cfg(test)]
mod tests;
