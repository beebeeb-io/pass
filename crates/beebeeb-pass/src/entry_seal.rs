//! The secrets of the "Beebeeb Pass" entry in an envelope of their own, under a key from the master key.
//!
//! On the wire the entry's secret fields leave the lists and stand together in one block in `bb_sealed` (an array of
//! strings, `bbk1.<base64url>`). A client with the key puts them back in their places when it opens the item, so everything
//! above the envelope works on the whole entry. A block of another master key, or of a newer app, is kept as it is.
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use beebeeb_core::encrypt::{open_raw_with_aad, seal_raw_with_aad};
use beebeeb_core::kdf::{FileKey, MasterKey, derive_file_subkey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::entry_guard::{PASSWORD_FIELD, WORDS_FIELD, holds_secret};
use crate::error::PassError;
use crate::model::{EARLIER_WORDS, Field, Item, kept_words, settle_type};

/// Key in `Item::extra` with the blocks: the one of this master key first, then the ones it does not open.
pub const SEALED: &str = "bb_sealed";
/// The key label, and the additional data of every block. Not the item id: the envelope around it binds that already, and a
/// block has to stay openable when its entry gets another id.
const LABEL: &[u8] = b"beebeeb/pass/key-entry/v1";
const MARK: &str = "bbk1.";
const VERSION: u32 = 1;
/// The plaintext is filled up with spaces to a multiple of this: the length of 12 words says something about them.
const PAD: usize = 512;

/// Opens and seals the block of one master key. Wiped on drop, no `Debug`, no `Clone`.
pub struct EntryKey(FileKey);

impl EntryKey {
    pub fn of(master: &MasterKey) -> Self {
        let root = FileKey::from_bytes(*master.to_bytes());
        Self(derive_file_subkey(&root, LABEL))
    }
}

/// Shared by an `AuthSession` and its clients: gone the moment the session locks.
#[derive(Clone, Default)]
pub struct EntryKeySlot(Arc<Mutex<Option<EntryKey>>>);

impl EntryKeySlot {
    pub fn of(master: &MasterKey) -> Self {
        let slot = Self::default();
        slot.set(master);
        slot
    }

    /// Changes what is in the shared slot, so a client that was made before the unlock has the key too.
    pub(crate) fn set(&self, master: &MasterKey) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(EntryKey::of(master));
    }

    pub(crate) fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn is_set(&self) -> bool {
        self.with(|k| k.is_some())
    }

    /// `f` must not ask this slot again: it is held while `f` runs.
    pub(crate) fn with<R>(&self, f: impl FnOnce(Option<&EntryKey>) -> R) -> R {
        f(self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref())
    }
}

/// How an entry stood in its envelope.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum EntryForm {
    Clean,
    /// A secret stood in the envelope itself.
    Open,
}

/// One sealed field: `at` is its place in the whole list, `section` the section it is in.
#[derive(Serialize, Deserialize)]
struct Placed {
    at: usize,
    section: Option<String>,
    field: Field,
}

#[derive(Serialize, Deserialize)]
struct Block {
    v: u32,
    fields: Vec<Placed>,
}

fn is_secret(f: &Field) -> bool {
    holds_secret(f) && !f.value.is_empty()
}

fn is_words(f: &Field) -> bool {
    f.name == WORDS_FIELD || f.name == EARLIER_WORDS
}

/// Two fields that say the same: the same 12 words under either name, or the same name and value.
fn same_secret(a: &Field, b: &Field) -> bool {
    if is_words(a) && is_words(b) {
        return kept_words(&a.value) == kept_words(&b.value);
    }
    a.name == b.name && a.value == b.value
}

pub(crate) fn has_secrets(item: &Item) -> bool {
    let sections = item.sections.iter().flat_map(|s| &s.fields);
    item.fields.iter().chain(sections).any(is_secret)
}

fn raw_blocks(item: &Item) -> Vec<Value> {
    match item.extra.get(SEALED) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(all)) => all.clone(),
        Some(one) => vec![one.clone()],
    }
}

fn set_blocks(item: &mut Item, blocks: Vec<Value>) {
    if blocks.is_empty() {
        item.extra.remove(SEALED);
    } else {
        item.extra.insert(SEALED.into(), Value::Array(blocks));
    }
}

/// The fields of a block, or `None`: another key's, damaged, or something this version does not know.
fn open_block(key: &EntryKey, block: &Value) -> Option<Vec<Placed>> {
    let raw = URL_SAFE_NO_PAD
        .decode(block.as_str()?.strip_prefix(MARK)?)
        .ok()?;
    let json = Zeroizing::new(open_raw_with_aad(&key.0, &raw, LABEL).ok()?);
    let block: Block = serde_json::from_slice(&json).ok()?;
    // A field that is no secret here would be written readable at the next save.
    let known = block.v == VERSION && block.fields.iter().all(|p| is_secret(&p.field));
    known.then_some(block.fields)
}

fn seal_block(key: &EntryKey, fields: Vec<Placed>) -> Result<Value, PassError> {
    // Large enough for any escaping, so the buffer never moves and leaves an unwiped copy behind.
    let room = |p: &Placed| {
        let f = &p.field;
        let section = p.section.as_ref().map_or(0, String::len);
        (f.id.len() + f.name.len() + f.value.len() + section) * 6 + 256
    };
    let size = fields.iter().map(room).sum::<usize>() + 2 * PAD;
    let mut json = Zeroizing::new(Vec::with_capacity(size));
    let block = Block { v: VERSION, fields };
    serde_json::to_writer(&mut *json, &block).map_err(|e| crate::error::json_err(&e))?;
    let padded = json.len().next_multiple_of(PAD);
    json.resize(padded, b' ');
    let raw =
        seal_raw_with_aad(&key.0, &json, LABEL).map_err(|e| PassError::Encrypt(e.to_string()))?;
    Ok(format!("{MARK}{}", URL_SAFE_NO_PAD.encode(raw)).into())
}

/// `id`, or the first of `id~`, `id~~`, ... that `taken` does not have.
fn free_id(id: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut id = id.to_string();
    while taken(&id) {
        id.push('~');
    }
    id
}

/// All fields of the first block; of a later one only what is not there yet.
fn join(blocks: Vec<Vec<Placed>>) -> Vec<Placed> {
    let mut out: Vec<Placed> = Vec::new();
    for (n, block) in blocks.into_iter().enumerate() {
        for mut p in block {
            if n > 0 {
                let here = |o: &&Placed| o.section == p.section;
                if out
                    .iter()
                    .filter(here)
                    .any(|o| same_secret(&o.field, &p.field))
                {
                    continue;
                }
                if p.field.name == WORDS_FIELD
                    && out.iter().filter(here).any(|o| o.field.name == WORDS_FIELD)
                {
                    p.field.name = EARLIER_WORDS.into();
                }
                p.field.id = free_id(&p.field.id, |id| out.iter().any(|o| o.field.id == id));
            }
            out.push(p);
        }
    }
    out
}

/// Puts the sealed fields of one list back between what stood readable in it.
fn put_back(list: &mut Vec<Field>, mut sealed: Vec<Placed>) {
    // What the envelope says already goes; another password in it is the newer one.
    list.retain(|f| !is_secret(f) || !sealed.iter().any(|p| same_secret(&p.field, f)));
    if list
        .iter()
        .any(|f| is_secret(f) && f.name == PASSWORD_FIELD)
    {
        sealed.retain(|p| p.field.name != PASSWORD_FIELD);
    }
    let has_words = sealed.iter().any(|p| p.field.name == WORDS_FIELD);
    for n in 0..list.len() {
        if !is_secret(&list[n]) {
            continue;
        }
        if has_words && list[n].name == WORDS_FIELD {
            list[n].name = EARLIER_WORDS.into();
        }
        if sealed.iter().any(|p| p.field.id == list[n].id) {
            list[n].id = free_id(&list[n].id, |id| {
                sealed.iter().any(|p| p.field.id == id) || list.iter().any(|f| f.id == id)
            });
        }
    }
    sealed.sort_by_key(|p| p.at);
    for p in sealed {
        let empty = list.iter().position(|f| {
            holds_secret(f) && f.value.is_empty() && (f.id == p.field.id || f.name == p.field.name)
        });
        match empty {
            Some(at) => list[at] = p.field,
            None => list.insert(p.at.min(list.len()), p.field),
        }
    }
}

/// Puts the secrets that `key` opens back into the entry, and says how it stood in its envelope. Blocks it does not open
/// stay in [`SEALED`]. Any other item is left alone.
pub fn open_in_place(item: &mut Item, key: Option<&EntryKey>) -> EntryForm {
    if !item.is_key_entry() {
        return EntryForm::Clean;
    }
    let form = if has_secrets(item) {
        EntryForm::Open
    } else {
        EntryForm::Clean
    };
    let mut own = Vec::new();
    let mut rest = Vec::new();
    for b in raw_blocks(item) {
        match key.and_then(|k| open_block(k, &b)) {
            Some(fields) => own.push(fields),
            None => rest.push(b),
        }
    }
    set_blocks(item, rest);
    let mut lists: Vec<Vec<Placed>> = (0..=item.sections.len()).map(|_| Vec::new()).collect();
    for p in own.iter_mut().flatten() {
        // The section is gone: at the end of the entry's own fields.
        if let Some(id) = &p.section
            && !item.sections.iter().any(|s| s.id == *id)
        {
            (p.section, p.at) = (None, usize::MAX);
        }
    }
    for p in join(own) {
        let at = p
            .section
            .as_ref()
            .and_then(|id| item.sections.iter().position(|s| s.id == *id));
        lists[at.map_or(0, |n| n + 1)].push(p);
    }
    let sections = item.sections.iter_mut().map(|s| &mut s.fields);
    for (list, sealed) in std::iter::once(&mut item.fields).chain(sections).zip(lists) {
        if !sealed.is_empty() {
            put_back(list, sealed);
        }
    }
    form
}

/// The one form an entry has when it comes back from the wire: the same 12 words once, no empty field where a secret of that
/// name or id is, and no two sections with one id.
fn normal_form(item: &Item, key: Option<&EntryKey>) -> Item {
    let mut n = item.clone();
    open_in_place(&mut n, key);
    settle_type(&mut n);
    for at in 1..n.sections.len() {
        let id = &n.sections[at].id;
        if n.sections[..at].iter().any(|s| s.id == *id) {
            n.sections[at].id = free_id(id, |id| n.sections.iter().any(|s| s.id == id));
        }
    }
    // The one called "Master key" stays, wherever it stands.
    let words: Vec<usize> = (0..n.fields.len())
        .filter(|at| is_secret(&n.fields[*at]) && is_words(&n.fields[*at]))
        .collect();
    let rank = |at: &usize| (n.fields[*at].name != WORDS_FIELD, *at);
    let twice: Vec<usize> = words
        .iter()
        .filter(|a| {
            words
                .iter()
                .any(|b| rank(b) < rank(a) && same_secret(&n.fields[**a], &n.fields[*b]))
        })
        .copied()
        .collect();
    for at in twice.into_iter().rev() {
        n.fields.remove(at);
    }
    let sections = n.sections.iter_mut().map(|s| &mut s.fields);
    for list in std::iter::once(&mut n.fields).chain(sections) {
        let filled: Vec<(String, String)> = list
            .iter()
            .filter(|f| is_secret(f))
            .map(|f| (f.id.clone(), f.name.clone()))
            .collect();
        list.retain(|f| {
            !holds_secret(f)
                || !f.value.is_empty()
                || !filled
                    .iter()
                    .any(|(id, name)| *id == f.id || *name == f.name)
        });
    }
    n
}

/// Takes the secrets out of the lists, each with its place.
fn take_secrets(item: &mut Item) -> Vec<Placed> {
    let mut out = Vec::new();
    let mut take = |list: &mut Vec<Field>, section: Option<&String>| {
        let mut rest = Vec::with_capacity(list.len());
        for (at, field) in std::mem::take(list).into_iter().enumerate() {
            if is_secret(&field) {
                let section = section.cloned();
                out.push(Placed { at, section, field });
            } else {
                rest.push(field);
            }
        }
        *list = rest;
    };
    take(&mut item.fields, None);
    for s in &mut item.sections {
        take(&mut s.fields, Some(&s.id));
    }
    out
}

/// The item as it goes into its envelope: an entry with its secrets in the block of `key`. [`PassError::Locked`] for an entry
/// that holds secrets when there is no key: they are never written readable. What comes out was opened again and is the same
/// entry; else it is `Encrypt("key_entry_check")` and nothing may be sent.
pub fn to_wire(item: &Item, key: Option<&EntryKey>) -> Result<Item, PassError> {
    if !item.is_key_entry() {
        return Ok(item.clone());
    }
    let whole = normal_form(item, key);
    if !has_secrets(&whole) {
        return Ok(whole);
    }
    let key = key.ok_or(PassError::Locked)?;
    let mut wire = whole.clone();
    let mut all = vec![seal_block(key, take_secrets(&mut wire))?];
    all.extend(raw_blocks(&wire));
    set_blocks(&mut wire, all);

    let json = serde_json::to_vec(&wire).map_err(|e| crate::error::json_err(&e))?;
    let mut back: Item = serde_json::from_slice(&json).map_err(|e| crate::error::json_err(&e))?;
    if open_in_place(&mut back, Some(key)) != EntryForm::Clean || back != whole {
        return Err(PassError::Encrypt("key_entry_check".into()));
    }
    Ok(wire)
}

/// What is left in [`SEALED`]: for an opened entry the blocks of other master keys.
pub fn blocks(item: &Item) -> Vec<String> {
    raw_blocks(item)
        .iter()
        .filter_map(|b| b.as_str().map(str::to_string))
        .collect()
}

/// Adds the blocks the item does not have yet; `true` when it changed.
pub fn keep_blocks(item: &mut Item, more: &[String]) -> bool {
    let mut all = raw_blocks(item);
    let before = all.len();
    for b in more {
        if !all.iter().any(|a| a.as_str() == Some(b)) {
            all.push(b.as_str().into());
        }
    }
    let changed = all.len() != before;
    if changed {
        set_blocks(item, all);
    }
    changed
}

#[cfg(test)]
mod tests;
