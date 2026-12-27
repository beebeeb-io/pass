//! The Beebeeb Pass entry on the JS boundary (`beebeeb_pass::entry_guard`). JavaScript gets it withheld and with type
//! `account`; the full one stays here until lock and is what the cache, the snapshot and the server get.

use std::cell::RefCell;
use std::collections::HashMap;

use beebeeb_pass::TransportError;
use beebeeb_pass::api::Role;
use beebeeb_pass::cache::{CachedItem, PassCache};
use beebeeb_pass::entry_guard::{self, Confirmed, is_protected, withhold};
use beebeeb_pass::entry_move::{MOVE_BY_ITSELF, seal_open_entries};
use beebeeb_pass::model::Item;
use beebeeb_pass::sync::RemoteItem;
use js_sys::{Array, Object, Reflect};
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::session::{PassSession, code_err, err, now_ms, pe, to_js, uuid};

/// Full entries by (vault id, item id), as last handed out. A `RefCell` because `pullItems` and `saveItem` borrow the
/// session shared; no borrow is held across an await.
pub(crate) type Entries = RefCell<HashMap<(Uuid, Uuid), CachedItem>>;

/// An item as JavaScript gets it. Every method that returns one goes through here.
pub(crate) fn item_json(item: &Item) -> Result<serde_json::Value, JsError> {
    if !is_protected(item) {
        return serde_json::to_value(item).map_err(err);
    }
    let mut v = serde_json::to_value(withhold(item)).map_err(err)?;
    v["type"] = "account".into(); // stored as `login`: no `type === 'login'` test may match it
    Ok(v)
}

impl PassSession {
    /// Keeps the full entry; an item that is not (or no longer) the entry is dropped.
    pub(crate) fn keep_entry(&self, vault_id: &Uuid, item_id: &Uuid, revision: u64, item: &Item) {
        let mut entries = self.entries.borrow_mut();
        if is_protected(item) {
            let item = item.clone();
            entries.insert((*vault_id, *item_id), CachedItem { revision, item });
        } else {
            entries.remove(&(*vault_id, *item_id));
        }
    }

    /// The rows of a pull for JavaScript; the full entry stays here.
    pub(crate) fn rows_to_js(
        &self,
        vault_id: &Uuid,
        rows: &[RemoteItem],
    ) -> Result<Vec<serde_json::Value>, JsError> {
        rows.iter()
            .map(|r| {
                let item = match &r.item {
                    Some(item) => {
                        self.keep_entry(vault_id, &r.id, r.revision, item);
                        Some(item_json(item)?)
                    }
                    None => {
                        self.entries.borrow_mut().remove(&(*vault_id, r.id));
                        None
                    }
                };
                Ok(serde_json::json!({
                    "id": r.id, "revision": r.revision, "deleted": r.deleted, "item": item,
                }))
            })
            .collect()
    }

    /// A row that comes back from JavaScript for the cache: the entry's stored values replace the withheld ones. Fails when
    /// this session does not hold that revision, so blanks never reach the cache.
    pub(crate) fn put_back(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        revision: u64,
        item: Item,
    ) -> Result<Item, JsError> {
        match self.entries.borrow().get(&(*vault_id, *item_id)) {
            Some(e) if e.revision == revision => Ok(e.item.clone()),
            Some(_) => Err(err("unknown item")),
            None => entry_guard::guard_write(None, item).map_err(pe),
        }
    }

    /// The item as stored at `base_revision`, from this session or else from the server; `None` for a new item (0).
    /// Anything else than that exact revision is an error: a save is never built on a guess.
    pub(crate) async fn stored_at(
        &self,
        vault_id: &Uuid,
        item_id: &Uuid,
        base_revision: u64,
    ) -> Result<Option<Item>, JsError> {
        if base_revision == 0 {
            return Ok(None);
        }
        let kept = self.entries.borrow().get(&(*vault_id, *item_id)).cloned();
        let cached = self
            .client
            .cache()
            .get_item(vault_id, item_id)
            .map_err(pe)?;
        if let Some(c) = [kept, cached]
            .into_iter()
            .flatten()
            .find(|c| c.revision == base_revision)
        {
            return Ok(Some(c.item));
        }
        let (_, rows) = self
            .client
            .fetch_live(vault_id, base_revision - 1)
            .await
            .map_err(pe)?;
        let row = rows
            .into_iter()
            .find(|r| r.id == *item_id)
            .ok_or_else(|| err("item does not exist"))?;
        match row.item {
            Some(item) if row.revision == base_revision => Ok(Some(item)),
            _ => Err(pe(TransportError::Conflict {
                current_revision: row.revision,
            }
            .into())),
        }
    }

    /// The item as it is now: from the cache, else read from the server into the cache. `None`: there is no such item.
    pub(crate) async fn current(
        &mut self,
        vault_id: &Uuid,
        item_id: &Uuid,
    ) -> Result<Option<CachedItem>, JsError> {
        if let Some(c) = self
            .client
            .cache()
            .get_item(vault_id, item_id)
            .map_err(pe)?
        {
            return Ok(Some(c));
        }
        let (_, rows) = self.client.fetch_live(vault_id, 0).await.map_err(pe)?;
        let Some((revision, item)) = rows
            .into_iter()
            .find(|r| r.id == *item_id)
            .and_then(|r| Some((r.revision, r.item?)))
        else {
            return Ok(None);
        };
        let found = CachedItem { revision, item };
        self.client
            .cache_mut()
            .put_item(vault_id, item_id, found.clone())
            .map_err(pe)?;
        Ok(Some(found))
    }

    /// Lists the vaults when a key of `vault_ids` is missing: a session restored in the background has no keys yet, and
    /// without them nothing of a vault opens.
    pub(crate) async fn load_keys(&mut self, vault_ids: &[Uuid]) -> Result<(), JsError> {
        let missing = |id| self.client.vault_key(id).is_none();
        if vault_ids.iter().any(missing) {
            let root = self.auth.pass_root().map_err(pe)?;
            self.client.list_vaults(root).await.map_err(pe)?;
        }
        Ok(())
    }

    /// Pulls the vaults and returns the id of the entry one of them holds.
    pub(crate) async fn pull_for_entry(
        &mut self,
        vault_ids: &[Uuid],
    ) -> Result<Option<Uuid>, JsError> {
        self.load_keys(vault_ids).await?;
        let mut entry = None;
        for vault_id in vault_ids {
            self.client.pull(vault_id).await.map_err(pe)?;
            let items = self.client.cache().list_items(vault_id).map_err(pe)?;
            let held = items.iter().find(|(_, c)| is_protected(&c.item));
            entry = entry.or(held.map(|(id, _)| *id));
        }
        Ok(entry)
    }

    pub(crate) async fn confirm(
        &self,
        item_id: Uuid,
        password: &str,
        sealed: Option<&[u8]>,
    ) -> Result<Confirmed, JsError> {
        let now = now_ms() as u64;
        entry_guard::confirm_with_password(&self.auth, sealed, password, item_id, now)
            .await
            .map_err(code_err)
    }
}

#[wasm_bindgen]
impl PassSession {
    /// `{words, password?, earlier: string[]}` of the Beebeeb Pass entry, after checking the account `password`: with the
    /// server, or against `sealed` (this device's sealed master key) when the server cannot be reached. `earlier`: the 12
    /// words it held before. Rejects `wrong_password` or `rate_limited:<untilMs>`.
    #[wasm_bindgen(js_name = revealKeyEntry)]
    pub async fn reveal_key_entry(
        &mut self,
        vault_id: &str,
        item_id: &str,
        password: &str,
        sealed: Option<Vec<u8>>,
    ) -> Result<Object, JsError> {
        let (vid, iid) = (uuid(vault_id)?, uuid(item_id)?);
        let unknown = || err("unknown item");
        let listed = self.entries.borrow().contains_key(&(vid, iid));
        if !listed {
            self.load_keys(&[vid]).await?;
            let found = self.current(&vid, &iid).await?.ok_or_else(unknown)?;
            if !is_protected(&found.item) {
                return Err(unknown());
            }
            self.keep_entry(&vid, &iid, found.revision, &found.item);
        }
        let confirmed = self.confirm(iid, password, sealed.as_deref()).await?;
        let entries = self.entries.borrow();
        let entry = entries.get(&(vid, iid)).ok_or_else(unknown)?;
        let secrets = entry_guard::reveal(confirmed, &iid, &entry.item).map_err(code_err)?;
        let out = Object::new();
        let set = |key: &str, value: JsValue| {
            Reflect::set(&out, &key.into(), &value)
                .map(|_| ())
                .map_err(|_| err("reveal failed"))
        };
        set("words", secrets.words.as_str().into())?;
        if let Some(p) = &secrets.password {
            set("password", p.as_str().into())?;
        }
        let earlier: Array = secrets
            .earlier
            .iter()
            .map(|w| JsValue::from_str(w))
            .collect();
        set("earlier", earlier.into())?;
        Ok(out)
    }

    /// Stores the own Beebeeb Pass entries the session has seen in their own envelope, where that is still to be done. Returns
    /// `{sealed: [{vault_id, item_id, revision}], left}`; `left` counts what did not work and can be tried again. Without
    /// anything to do no request is made. It rejects only when the session is locked.
    #[wasm_bindgen(js_name = sealKeyEntries)]
    pub async fn seal_key_entries(&mut self) -> Result<JsValue, JsError> {
        if !MOVE_BY_ITSELF {
            return to_js(&serde_json::json!({ "sealed": [], "left": 0 }));
        }
        let root = self.auth.pass_root().map_err(pe)?;
        let owned: Vec<Uuid> = self
            .client
            .vault_rows()
            .iter()
            .filter(|r| r.role == Role::Owner)
            .map(|r| r.id)
            .collect();
        let auth = Some(&self.auth);
        let done = seal_open_entries(auth, &mut self.client, root, &owned, false).await;
        for (vault_id, item_id, revision) in &done.done {
            let held = self
                .client
                .cache()
                .get_item(vault_id, item_id)
                .map_err(pe)?;
            if let Some(c) = held {
                self.keep_entry(vault_id, item_id, *revision, &c.item);
            }
        }
        let sealed: Vec<_> = done
            .done
            .iter()
            .map(|(v, i, r)| serde_json::json!({ "vault_id": v, "item_id": i, "revision": r }))
            .collect();
        to_js(&serde_json::json!({ "sealed": sealed, "left": done.left }))
    }
}
