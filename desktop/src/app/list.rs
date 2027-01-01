//! The list area of the window state.

#[allow(unused_imports)]
use super::*;
use beebeeb_pass::api::Role;
use beebeeb_pass::cache::PassCache;

impl State {
    /// Retry the server from an offline copy.
    pub fn resync(&mut self) {
        if self.busy {
            return;
        }
        if self.plan_offline() {
            self.ask_plan(super::plan::AskPlan::Again);
            return;
        }
        self.touch();
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let select = self.selected_id();
        self.spawn(move || Done::Changed {
            result: flow::resync(&session, &dir),
            note: None,
            select,
            saved: false,
        });
    }

    /// The socket says these vaults changed on another device: pull the ones past the cached revision.
    pub fn refresh_vaults(&mut self, batch: crate::live::Batch) {
        self.live_pull(batch, false);
        self.incoming_changed();
    }

    /// The socket (re)connected: events sent while it was down are lost, so pull every vault.
    pub fn refresh_all(&mut self) {
        self.live_pull(Vec::new(), true);
        self.incoming_changed();
    }

    /// Read the list of vaults again, beside everything else: their data was written here. A vault no session knows makes
    /// `live_job` do that.
    pub(super) fn reload_vaults(&mut self) {
        self.live_pull(vec![(Uuid::nil(), 0)], false);
    }

    /// One live pull on a worker, without `busy`: presses keep working and no label changes. Only the open
    /// vault's items are swapped and the selection re-found; notes, revealed fields, a delete confirmation,
    /// an open draft and the chosen vault stay. A vault gone from the server (403/404) or one this session
    /// does not know reloads the whole list, so a removed vault leaves the screen. Waits for a running job.
    pub(super) fn live_pull(&mut self, batch: crate::live::Batch, all: bool) {
        if self.open.is_none()
            || self.is_local()
            || self.plan_offline()
            || (batch.is_empty() && !all)
        {
            return;
        }
        if self.busy || self.live_running {
            self.live_deferred.extend(batch);
            self.live_resync |= all;
            return;
        }
        let Some(open_id) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let fresh = all && std::mem::take(&mut self.plan.fresh);
        // Somebody else's vault that nobody chose was shown for want of one of your own: that one comes as soon as it can.
        let unchosen = !self.plan_ended()
            && self.list.vault != Some(open_id)
            && self.open.as_ref().is_some_and(|o| o.received);
        let away = self.open.as_ref().is_some_and(|o| !o.online);
        let (session, dir, generation) = (self.session.clone(), self.dir.clone(), self.live_gen);
        self.live_running = true;
        let started = self.start_worker(move || {
            let pulled = live_job(&session, &dir, open_id, &batch, all, fresh, unchosen, away);
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.live_gen != generation {
                    s.left_behind();
                    return;
                }
                s.live_running = false;
                if fresh && matches!(pulled, LivePulled::Nothing) {
                    s.plan.fresh = true;
                }
                s.live_landed(open_id, pulled);
            }))
        });
        if !started {
            self.live_running = false;
        }
    }

    /// Empty the trash of what has been in it for 30 days: shortly after the vault opened and then every few hours. Runs
    /// beside everything else, like a live pull. Not on an offline copy, and not while "Turn on sync" is half done:
    /// that compares both sides item by item. Nor while "Go offline" is open: a change in the account after the copy was
    /// checked refuses the last step.
    pub(super) fn trash_sweep(&mut self) {
        if self.trash_next == TRASH_JUST_OPENED {
            // Counted from here: the clock stood still while the vault was opening.
            self.trash_next = self.now + TRASH_FIRST_SECS;
            return;
        }
        if self.now < self.trash_next
            || self.busy
            || self.live_running
            || self.screen == Screen::Downgrade
        {
            return;
        }
        let Some(open) = self.open.as_ref().filter(|o| o.online) else {
            return;
        };
        self.trash_next = self.now + TRASH_EVERY_SECS;
        let open_id = open.vault_id;
        // An item open in the editor holds a change that is not saved yet.
        let keep: Vec<Uuid> = self.draft.id.into_iter().collect();
        let (session, dir, generation) = (self.session.clone(), self.dir.clone(), self.live_gen);
        self.live_running = true;
        let started = self.start_worker(move || {
            let (swept, more) = sweep_job(&session, &dir, open_id, &keep);
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.live_gen != generation {
                    s.left_behind();
                    return;
                }
                s.live_running = false;
                if more {
                    s.trash_next = s.now + TRASH_MORE_SECS;
                }
                s.live_landed(open_id, swept);
            }))
        });
        if !started {
            self.live_running = false;
        }
    }

    /// A live pull came back: swap what it changed into the window.
    pub(super) fn live_landed(&mut self, open_id: Uuid, pulled: LivePulled) {
        let (vault, gone) = match pulled {
            LivePulled::Nothing => return,
            LivePulled::Items(v) => (v, false),
            LivePulled::Gone(v) => (v, true),
        };
        let Some(open) = &self.open else { return };
        if !open.online {
            // A live pull reached the server: the "offline copy" note no longer holds.
            self.note = None;
        }
        self.list.vaults.borrow_mut().0 = None;
        if gone {
            // The open vault is no longer ours: show the first one left and drop what pointed into it.
            self.open = Some(vault);
            self.list.vault = None;
            self.list.view = View::All;
            self.list.menu = None;
            self.selected = None;
            // What is typed and not saved stays, to copy: `save_item` never writes it into the vault shown now.
            let typed = self.pane == Pane::Edit && !self.draft.is_untouched();
            if !typed {
                self.pane = Pane::Detail;
                self.draft = Draft::blank();
            }
            self.revealed.clear();
            self.confirm_delete = None;
            // The pages about who has access, Export and a Send link name the vault that went: nothing on them may be
            // about the one shown now.
            let sharing = self.screen == Screen::Share && self.share.mode != share::Mode::Incoming;
            if sharing {
                self.close_share();
            }
            let export = self.screen == Screen::Export;
            if export {
                self.close_export();
            }
            let send = self.screen == Screen::Send && self.send.mode == send::Mode::Form;
            if send {
                self.close_send();
            }
            // The vault went, or Travel mode hides it: the item itself may still be there.
            if self.left_without_item() || sharing || export || send || typed {
                self.note = Some(crate::flow::Fail::VaultGone.words().into());
            }
            return;
        }
        // The person switched vault meanwhile: read the vault shown now, so it does not stay behind.
        if open.vault_id != open_id || vault.vault_id != open_id {
            self.look_again(vault);
            return;
        }
        let place = |id: Uuid| vault.items.iter().position(|(i, _)| *i == id);
        // The open row menu stays with its item too.
        let menu = self.list.menu.filter(|id| place(*id).is_some());
        let selected = self.selected_id().and_then(place);
        self.list.menu = menu;
        self.selected = selected;
        if self.selected.is_none() {
            self.confirm_delete = None;
        }
        self.open = Some(vault);
        self.left_without_item();
    }

    /// A copy on disk belongs to an account that is signed in: with no keybag and nothing running, erase it.
    pub(super) fn left_behind(&mut self) {
        if self.keybag.is_none() && !self.busy {
            Snapshot::erase(&self.dir);
        }
    }

    /// The answer was for a vault that is no longer the one shown: read the vault shown now (`first` is shown when that
    /// vault, too, is gone).
    fn look_again(&mut self, first: OpenVault) {
        let Some(now) = self.open.as_ref().map(|o| o.vault_id) else {
            return;
        };
        let (session, generation) = (self.session.clone(), self.live_gen);
        self.live_running = true;
        let started = self.start_worker(move || {
            let pulled = {
                let sess = session
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match sess.view_vault(&now) {
                    Ok(v) => LivePulled::Items(v),
                    Err(_) => LivePulled::Gone(first),
                }
            };
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.live_gen != generation {
                    s.left_behind();
                    return;
                }
                s.live_running = false;
                s.live_landed(now, pulled);
            }))
        });
        if !started {
            self.live_running = false;
        }
    }

    /// Forget the line above the list: the person went on to something else. The banner of an offline copy goes back to
    /// `offline_why`.
    pub(super) fn drop_note(&mut self) {
        self.note = None;
    }

    pub(super) fn selected_id(&self) -> Option<Uuid> {
        self.open
            .as_ref()?
            .items
            .get(self.selected?)
            .map(|(id, _)| *id)
    }

    /// Where the open vault's list has this item now.
    pub fn place_of(&self, id: Uuid) -> Option<usize> {
        let items = &self.open.as_ref()?.items;
        items.iter().position(|(i, _)| *i == id)
    }

    /// Everything was loaded again and `vault` is what is open now: the sidebar reads its rows again and marks this one,
    /// so the next write does not go back to a vault that was chosen before.
    pub(super) fn open_reloaded(&mut self, vault: OpenVault) {
        self.list.vaults.replace(Default::default());
        self.list.vault = Some(vault.vault_id).filter(|id| !id.is_nil());
        self.open = Some(vault);
    }

    /// Travel mode turned off: the selection and an open editor stay.
    pub(super) fn show_reloaded(&mut self, vault: OpenVault) {
        if self.open.is_none() || self.screen == Screen::Locked {
            return;
        }
        let selected = self.selected_id();
        self.open_reloaded(vault);
        self.selected = selected.and_then(|id| self.place_of(id));
    }

    /// The open vault is somebody else's, and this account may only look at it.
    pub fn only_look(&self) -> bool {
        self.open.as_ref().is_some_and(OpenVault::only_look)
    }

    /// Before a page or an editor that ends in a write: in a vault that may only be looked at it says so and does not open.
    pub(super) fn not_in_a_viewed_vault(&mut self) -> bool {
        self.only_look() && self.writable().is_none()
    }

    /// Writes need the server: an offline copy is read-only. So is a vault that this account may only look at.
    pub(super) fn writable(&mut self) -> Option<Uuid> {
        let (vault_id, online) = {
            let open = self.open.as_ref()?;
            (open.vault_id, open.online)
        };
        if self.only_look() {
            // Said on the page that asked.
            match self.screen {
                Screen::History => self.hist.failed = Some(ONLY_LOOK.into()),
                Screen::Attachments => {
                    self.files.failed = true;
                    self.files.status = Some(ONLY_LOOK.into());
                }
                _ if self.pane == Pane::Edit => self.problem = Some(ONLY_LOOK),
                _ => self.note = Some(ONLY_LOOK.into()),
            }
            return None;
        }
        if !online {
            if self.plan_offline() {
                if self.pane == Pane::Edit {
                    self.problem = Some(super::plan::SAVE_REFUSED);
                } else {
                    self.note = Some(Fail::PlanEnded.words().to_string());
                }
                self.ask_plan(super::plan::AskPlan::Quiet);
                return None;
            }
            self.problem = Some(Fail::NotSaved.words());
            self.note = Some(Fail::NotSaved.words().to_string());
            return None;
        }
        Some(vault_id)
    }
    /// The vaults for the sidebar, your own first: id, name, item count, role. Read from the session when the open vault or its
    /// item count changed; while a worker holds the session the last read stays.
    pub fn vault_list(&self) -> Vec<(Uuid, String, usize, Role)> {
        let Some(open) = &self.open else {
            return vec![];
        };
        let live = open.items.iter().filter(|(_, i)| i.trashed.is_none());
        let key = Some((open.vault_id, live.count()));
        let mut cache = self.list.vaults.borrow_mut();
        if cache.0 != key
            && let Ok(sess) = self.session.try_lock()
        {
            let mut vaults = sess.vaults_shown();
            sort_vaults(&mut vaults);
            *cache = (key, vaults);
        }
        cache.1.clone()
    }

    /// Items of the open vault that this version can't read yet; the foot of the list says so.
    pub fn unread_items(&self) -> usize {
        let Some(open) = &self.open else {
            return 0;
        };
        match self.session.try_lock() {
            Ok(sess) => {
                let n = sess.sync.unread(&open.vault_id);
                self.list.unread.set(n);
                n
            }
            Err(_) => self.list.unread.get(),
        }
    }

    /// Open another vault from the sidebar. The choice stays in `list.vault`.
    pub fn switch_vault(&mut self, id: Uuid) {
        self.touch();
        if self.busy || self.open.as_ref().is_none_or(|o| o.vault_id == id) {
            return;
        }
        if self.still_editing() {
            return;
        }
        self.list.vault = Some(id);
        self.list.epoch = self.list.epoch.wrapping_add(1);
        self.list.unread.set(0);
        self.list.view = View::All;
        self.list.menu = None;
        self.filter = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
        self.confirm_delete = None;
        let session = self.session.clone();
        self.spawn(move || Done::Changed {
            result: session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .view_vault(&id)
                .map_err(|_| Fail::Failed),
            note: None,
            select: None,
            saved: false,
        });
    }

    /// After a sync or a write the session shows its first vault: put the chosen one back. Nothing happens when
    /// the choice is open already, gone, or the session is busy.
    pub(super) fn keep_vault(&mut self) {
        let Some(id) = self.list.vault else { return };
        if self.open.as_ref().is_none_or(|o| o.vault_id == id) {
            return;
        }
        let Ok(sess) = self.session.try_lock() else {
            return;
        };
        if let Ok(v) = sess.view_vault(&id) {
            drop(sess);
            self.open = Some(v);
            self.selected = None;
        } else {
            drop(sess);
            self.list.vault = None;
        }
    }

    // -- list ---------------------------------------------------------------------------------------------

    /// Indices into the open vault's items that pass the view, the type filter and the search.
    pub fn visible(&self) -> Vec<usize> {
        let Some(open) = &self.open else {
            return vec![];
        };
        let q = self.search.text.trim().to_lowercase();
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, item))| in_view(item, &self.list.view))
            .filter(|(_, (_, item))| self.filter.is_none_or(|f| f == item.item_type))
            .filter(|(_, (_, item))| matches_query(item, &q))
            .map(|(i, _)| i)
            .collect()
    }

    /// What the list is narrowed to, in words: "Passkeys", "Favorites", a tag, a type filter, or "All items".
    pub fn view_title(&self) -> String {
        match &self.list.view {
            View::Passkeys => "Passkeys".into(),
            View::Favorites => "Favorites".into(),
            View::Tag(t) => t.clone(),
            View::Archive => "Archive".into(),
            View::Trash => "Trash".into(),
            View::All => match self.filter {
                Some(ItemType::Login) => "Logins".into(),
                Some(ItemType::Note) => "Notes".into(),
                Some(ItemType::Ssh) => "Servers".into(),
                Some(ItemType::Card) => "Cards".into(),
                Some(ItemType::Identity) => "Identities".into(),
                _ => "All items".into(),
            },
        }
    }

    /// The search shows nothing in the view shown, but finds items in All items: how many. Never looks in Trash.
    pub fn search_elsewhere(&self) -> Option<usize> {
        let open = self.open.as_ref()?;
        if open.vault_id.is_nil() && !open.nothing {
            return None;
        }
        let q = self.search.text.trim().to_lowercase();
        if q.is_empty()
            || self.list.view == View::Trash
            || (self.list.view == View::All && self.filter.is_none())
        {
            return None;
        }
        if !self.visible().is_empty() {
            return None;
        }
        let n = open
            .items
            .iter()
            .filter(|(_, item)| in_view(item, &View::All) && matches_query(item, &q))
            .count();
        (n > 0).then_some(n)
    }

    /// Show the search results in All items: the view and the type filter are dropped, the words stay.
    pub fn search_in_all(&mut self) {
        self.touch();
        self.list.view = View::All;
        self.filter = None;
        self.list.menu = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
    }

    pub fn set_view(&mut self, view: View) {
        self.touch();
        if self.still_editing() {
            return;
        }
        self.drop_note();
        self.confirm_delete = None;
        self.list.view = view;
        self.list.menu = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
    }

    /// Right-click (or the Menu key) on a row.
    #[cfg_attr(target_os = "macos", allow(dead_code))] // macOS opens the native menu instead
    pub fn open_menu(&mut self, id: Uuid) {
        // Every entry of the menu changes the item.
        if self.plan_ended() || self.only_look() {
            return;
        }
        self.touch();
        self.list.menu = Some(id);
    }

    pub fn close_menu(&mut self) {
        self.list.menu = None;
    }

    /// Run one row action on this item: the change is saved like an edit. By id, so a list that was refreshed under the
    /// press never makes it land on another item.
    pub fn row_action(&mut self, id: Uuid, action: RowAction) {
        self.touch();
        self.list.menu = None;
        if self.busy {
            return;
        }
        let Some(index) = self.place_of(id) else {
            return;
        };
        let Some((_, item)) = self.open.as_ref().and_then(|o| o.items.get(index)).cloned() else {
            return;
        };
        if action == RowAction::DeleteForever {
            // Shows the item and asks; the button in the question deletes.
            self.pick(index);
            self.delete_item();
            return;
        }
        let Some(vault) = self.writable() else { return };
        if action == RowAction::Trash && beebeeb_pass::entry_guard::is_protected(&item) {
            self.note = Some(item::ENTRY_STAYS.into());
            return;
        }
        self.move_item(vault, id, item, action);
    }

    /// Ctrl+K opens quick search. True when the key was taken.
    pub fn list_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.screen == Screen::Vault
            && "mod+k"
                .parse::<rune::Chord>()
                .is_ok_and(|c| c.matches_tx(ev, tx))
        {
            self.open_quick(tx);
            return true;
        }
        if ev.key == rune::Key::Escape && self.confirm_delete.is_some() {
            self.delete_keep();
            return true;
        }
        if ev.key == rune::Key::Escape && self.list.menu.is_some() {
            self.list.menu = None;
            return true;
        }
        if ev.key == rune::Key::Escape && self.plan.menu {
            self.plan.menu = false;
            return true;
        }
        false
    }

    /// `pick` for a row or a letter of the list, which may have been refreshed under the press.
    pub fn pick_id(&mut self, id: Uuid) {
        if let Some(index) = self.place_of(id) {
            self.pick(index);
        }
    }

    pub fn pick(&mut self, index: usize) {
        self.touch();
        if self.still_editing() {
            return;
        }
        self.drop_note();
        self.revealed.clear();
        self.confirm_delete = None;
        self.selected = Some(index);
        self.pane = Pane::Detail;
    }

    pub fn set_filter(&mut self, kind: Option<ItemType>) {
        self.touch();
        if self.still_editing() {
            return;
        }
        self.drop_note();
        self.confirm_delete = None;
        self.filter = kind;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
    }
}

/// Why nothing can be changed in a vault that this account may only look at.
const ONLY_LOOK: &str = "You can only view this vault. Nothing was changed.";

/// What the window shows once the session's vaults changed: the vault that was open, or the first one left (`first`, when the
/// caller has it). The copy on this computer was saved already.
pub(super) fn shown_now(session: &Shared, open_id: Uuid, first: Option<OpenVault>) -> LivePulled {
    let sess = session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Ok(v) = sess.view_vault(&open_id) {
        return LivePulled::Items(v);
    }
    let first = first
        .or_else(|| sess.current(sess.is_online()).ok().map(|(v, _)| v))
        .unwrap_or_else(OpenVault::nothing);
    LivePulled::Gone(first)
}

/// The sidebar's vault order: your own first, then by name and id, so it does not follow the order the store happens to return
/// (before and after Go offline, or across restarts).
/// What a live pull hands back: nothing to show, the open vault's fresh items, or (the open vault gone) the
/// vault to show instead. The offline copy is written on the worker, before this lands.
pub(super) enum LivePulled {
    Nothing,
    Items(OpenVault),
    Gone(OpenVault),
}

/// How often the trash is looked at while the vault stays open: every six hours.
const TRASH_EVERY_SECS: f64 = 6.0 * 3600.0;
/// `State::trash_next` when the vault has just opened: the first look follows `TRASH_FIRST_SECS` later, so it does not hold
/// the session while the window is first drawn.
pub(super) const TRASH_JUST_OPENED: f64 = f64::NEG_INFINITY;
const TRASH_FIRST_SECS: f64 = 10.0;
/// After a look that erased as much as one look may: five minutes, so saves keep room under the server's write limit.
const TRASH_MORE_SECS: f64 = 300.0;

/// The worker half of `trash_sweep`: what to show, and whether there may be more to erase.
fn sweep_job(
    session: &Shared,
    dir: &std::path::Path,
    open_id: Uuid,
    keep: &[Uuid],
) -> (LivePulled, bool) {
    let mut sess = session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if flow::upgrade::underway(dir) {
        return (LivePulled::Nothing, false);
    }
    let swept = sess.empty_old_trash(dir, keep);
    if !swept.changed {
        return (LivePulled::Nothing, false);
    }
    let shown = match (sess.current(true), sess.view_vault(&open_id)) {
        (Ok((_, snap)), Ok(v)) => {
            let _ = snap.save(dir);
            LivePulled::Items(v)
        }
        _ => LivePulled::Nothing,
    };
    (shown, swept.more)
}

/// The worker half of a live pull. A failed pull (offline) changes nothing: the offline banner stays driven by
/// the app's own pulls. `unchosen`: the open vault is somebody else's and gives way to one of your own. `away`: the
/// shown vault is an offline copy. `dir`: where the copy is written, while the session is held.
#[allow(clippy::too_many_arguments)]
fn live_job(
    session: &Shared,
    dir: &std::path::Path,
    open_id: Uuid,
    batch: &[(Uuid, u64)],
    all: bool,
    fresh: bool,
    unchosen: bool,
    away: bool,
) -> LivePulled {
    use beebeeb_pass::live::{LiveEvent, LiveKind, needs_pull};

    // What the batch asks for, without holding the session during the requests.
    let known: Vec<Uuid> = {
        let mut sess = session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if fresh {
            // The plan is back (or no longer offline): start over from nothing, as the first load does.
            let Ok((first, snap)) = sess.load_from_start() else {
                return LivePulled::Nothing;
            };
            let _ = snap.save(dir);
            return match sess.view_vault(&open_id) {
                Ok(v) if !unchosen || first.received => LivePulled::Items(v),
                _ => LivePulled::Gone(first),
            };
        }
        sess.with_parts(|_, c| c.vault_rows().iter().map(|r| r.id).collect())
    };
    if unchosen || batch.iter().any(|(id, _)| !known.contains(id)) {
        return load_long_way(session, dir, open_id, unchosen);
    }
    let mut wanted: Vec<Uuid> = if all { known.clone() } else { Vec::new() };
    {
        let mut sess = session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for &(vault_id, revision) in batch {
            let cached = sess.with_parts(|_, c| c.cache().vault_revision(&vault_id).unwrap_or(0));
            let ev = LiveEvent {
                vault_id,
                kind: LiveKind::Vault { revision },
            };
            if known.contains(&vault_id) && needs_pull(cached, &ev) && !wanted.contains(&vault_id) {
                wanted.push(vault_id);
            }
        }
    }
    match flow::pull::read_beside(session, Some(&wanted), all) {
        flow::pull::Read::Same if !away => LivePulled::Nothing,
        flow::pull::Read::Same | flow::pull::Read::New => {
            let sess = session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match sess.current_of(&open_id, true) {
                Ok((v, snap)) => {
                    let _ = snap.save(dir);
                    LivePulled::Items(v)
                }
                Err(_) => LivePulled::Nothing,
            }
        }
        flow::pull::Read::LongWay => load_long_way(session, dir, open_id, unchosen),
        flow::pull::Read::Away(_) | flow::pull::Read::Over => LivePulled::Nothing,
    }
}

/// The whole list and every vault read again, as the first load does (`load_online`). `unchosen`: the open vault is
/// somebody else's and gives way to one of your own.
fn load_long_way(
    session: &Shared,
    dir: &std::path::Path,
    open_id: Uuid,
    unchosen: bool,
) -> LivePulled {
    let mut sess = session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Ok((first, snap)) = sess.load_online() else {
        return LivePulled::Nothing;
    };
    let _ = snap.save(dir);
    match sess.view_vault(&open_id) {
        Ok(v) if !unchosen || first.received => LivePulled::Items(v),
        _ => LivePulled::Gone(first),
    }
}

pub(super) fn sort_vaults(v: &mut [(Uuid, String, usize, Role)]) {
    let shared = |r: Role| r != Role::Owner;
    v.sort_by(|a, b| {
        shared(a.3)
            .cmp(&shared(b.3))
            .then_with(|| a.1.cmp(&b.1))
            .then(a.0.cmp(&b.0))
    });
}

/// What the sidebar shows in the list: the vault's items by state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    All,
    Favorites,
    Passkeys,
    Archive,
    Trash,
    Tag(String),
}

/// (open vault, its items not in Trash) the rows were read for, then the rows: id, name, item count, role.
type VaultCache = (Option<(Uuid, usize)>, Vec<(Uuid, String, usize, Role)>);

/// The list area's own window state.
#[derive(Debug, Default)]
pub struct ListState {
    pub view: View,
    /// The vault the person chose in the sidebar (None: the session's first). Kept over sync and lock.
    pub vault: Option<Uuid>,
    /// The sidebar's vault rows, with the (open vault, its items not in Trash) they were read for.
    pub(super) vaults: RefCell<VaultCache>,
    /// The item whose context menu is open.
    pub menu: Option<Uuid>,
    /// Goes up when another vault is chosen: its list opens at the top.
    pub epoch: u64,
    /// The last unread count read from the session, kept while a worker holds it.
    pub(crate) unread: std::cell::Cell<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Favorite,
    Unfavorite,
    Archive,
    Unarchive,
    Trash,
    Restore,
    /// For an item in Trash: selects it and opens the question.
    DeleteForever,
}

impl RowAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Favorite => "Add to favorites",
            Self::Unfavorite => "Remove from favorites",
            Self::Archive => "Archive",
            Self::Unarchive => "Unarchive",
            Self::Trash => "Move to Trash",
            Self::Restore => "Restore",
            Self::DeleteForever => "Delete forever",
        }
    }

    pub fn done(self) -> &'static str {
        match self {
            Self::Favorite => "Added to favorites",
            Self::Unfavorite => "Removed from favorites",
            Self::Archive => "Archived",
            Self::Unarchive => "Unarchived",
            Self::Trash => "Moved to Trash",
            Self::Restore => "Restored",
            Self::DeleteForever => "Deleted forever",
        }
    }
}

/// The actions the right-click menu offers for an item, by where it is now.
pub fn actions_for(item: &Item) -> Vec<RowAction> {
    let entry = beebeeb_pass::entry_guard::is_protected(item);
    if item.trashed.is_some() {
        // An older app could put the Beebeeb Pass entry in Trash: it only comes back.
        return if entry {
            vec![RowAction::Restore]
        } else {
            vec![RowAction::Restore, RowAction::DeleteForever]
        };
    }
    let mut out = vec![
        if item.favorite {
            RowAction::Unfavorite
        } else {
            RowAction::Favorite
        },
        if item.archived.is_some() {
            RowAction::Unarchive
        } else {
            RowAction::Archive
        },
    ];
    if !entry {
        out.push(RowAction::Trash);
    }
    out
}

/// The item after `action`: a copy, so the caller saves it as a new revision.
pub fn apply(item: &Item, action: RowAction, now_ms: i64) -> Item {
    let mut i = item.clone();
    match action {
        RowAction::Favorite => i.favorite = true,
        RowAction::Unfavorite => i.favorite = false,
        RowAction::Archive => i.archived = Some(now_ms),
        RowAction::Unarchive => i.archived = None,
        RowAction::Trash => i.trashed = Some(now_ms),
        RowAction::Restore => {
            i.trashed = None;
            i.archived = None;
        }
        // Not an edit: `State::delete_confirmed`.
        RowAction::DeleteForever => return i,
    }
    i.updated = now_ms;
    i
}

/// Trash and archive hide an item from every other view.
pub fn in_view(item: &Item, view: &View) -> bool {
    match view {
        View::Trash => item.trashed.is_some(),
        _ if item.trashed.is_some() => false,
        View::Archive => item.archived.is_some(),
        _ if item.archived.is_some() => false,
        View::All => true,
        View::Favorites => item.favorite,
        View::Passkeys => item.has_passkey(),
        View::Tag(t) => item.tags.iter().any(|x| x == t),
    }
}

/// `q` is already trimmed and lowercased.
pub fn matches_query(item: &Item, q: &str) -> bool {
    q.is_empty()
        || item.title.to_lowercase().contains(q)
        || item.tags.iter().any(|t| t.to_lowercase().contains(q))
        || item
            .fields
            .iter()
            .any(|f| !crate::draft::is_secret(f.kind) && f.value.to_lowercase().contains(q))
        || item.urls.iter().any(|u| u.to_lowercase().contains(q))
        || item.passkeys.iter().any(|p| p.rp_id.to_lowercase().contains(q))
}

/// The group letter of a title: its first letter upper-cased, `#` for anything else.
pub fn letter_of(title: &str) -> char {
    match title.trim().chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or('#'),
        _ => '#',
    }
}

/// Visible indices (already sorted by title) grouped by letter, `#` last.
pub fn groups(items: &[(Uuid, Item)], visible: &[usize]) -> Vec<(char, Vec<usize>)> {
    let mut out: Vec<(char, Vec<usize>)> = Vec::new();
    for &i in visible {
        let l = letter_of(&items[i].1.title);
        match out.iter_mut().find(|(c, _)| *c == l) {
            Some((_, v)) => v.push(i),
            None => out.push((l, vec![i])),
        }
    }
    out.sort_by_key(|(c, _)| (*c == '#', *c));
    out
}

/// Every tag in use on live items, sorted, with how many items carry it.
pub fn tags(items: &[(Uuid, Item)]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for (_, item) in items
        .iter()
        .filter(|(_, i)| i.trashed.is_none() && i.archived.is_none())
    {
        for t in &item.tags {
            match out.iter_mut().find(|(n, _)| n == t) {
                Some((_, n)) => *n += 1,
                None => out.push((t.clone(), 1)),
            }
        }
    }
    out.sort();
    out
}

/// How many items each sidebar view holds: (all, favorites, archive, trash).
pub fn counts(items: &[(Uuid, Item)]) -> (usize, usize, usize, usize) {
    let n = |v: &View| items.iter().filter(|(_, i)| in_view(i, v)).count();
    (
        n(&View::All),
        n(&View::Favorites),
        n(&View::Archive),
        n(&View::Trash),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::fake::Server;
    use beebeeb_core::recovery::generate_recovery_phrase;
    use beebeeb_pass::model::VaultMeta;
    use rune::{Env, Runtime};

    /// Polls until the worker is done; ceiling 120 s, override with BB_TEST_WORKER_WAIT_SECS.
    fn settle(s: &mut State) {
        let secs = std::env::var("BB_TEST_WORKER_WAIT_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(120);
        let end = std::time::Instant::now() + Duration::from_secs(secs);
        loop {
            s.drain();
            if !s.busy {
                return;
            }
            if std::time::Instant::now() >= end {
                panic!("the worker never finished within {secs} s");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Signed in on the fake server, with "Personal" (one item) and, when `second`, "Work" (one item).
    fn account(second: bool) -> (State, Uuid, Uuid) {
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        account_on(Net::new(server), &phrase, second)
    }

    /// A first sign-in with `phrase` over `net` (the fake server already knows the phrase).
    fn device(net: Net, phrase: &str) -> State {
        let dir = std::env::temp_dir().join(format!("bbpass-po19-{}", Uuid::new_v4()));
        let mut s = State::with(dir, net, "http://test/api".into(), false);
        s.session.lock().unwrap().adopt_session("tok-1");
        s.email.text = "guus@beebeeb.io".into();
        s.signin_password = Some(Zeroizing::new("hunter2".into()));
        s.screen = Screen::Recovery;
        s.phrase.text = phrase.into();
        s.submit_recovery();
        settle(&mut s);
        assert_eq!(s.screen, Screen::Vault, "{:?}", s.problem);
        s
    }

    fn account_on(net: Net, phrase: &str, second: bool) -> (State, Uuid, Uuid) {
        let mut s = device(net, phrase);
        let personal = s.open.as_ref().unwrap().vault_id;
        flow::save(
            &s.session,
            &s.dir,
            personal,
            Uuid::new_v4(),
            Item::new(ItemType::Login, "GitHub", 1),
        )
        .unwrap();
        let mut work = personal;
        if second {
            work = s.session.lock().unwrap().with_parts(|auth, c| {
                crate::net::block_on(c.create_new_vault(
                    auth.pass_root().unwrap(),
                    &VaultMeta {
                        name: "Work".into(),
                        icon: String::new(),
                        color: String::new(),
                    },
                ))
                .unwrap()
                .0
            });
            flow::save(
                &s.session,
                &s.dir,
                work,
                Uuid::new_v4(),
                Item::new(ItemType::Login, "Wiki", 1),
            )
            .unwrap();
            s.resync();
            settle(&mut s);
        }
        (s, personal, work)
    }

    fn titles(s: &State) -> Vec<String> {
        s.open
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|(_, i)| i.title.clone())
            .collect()
    }

    /// Lay the window out at the VM size and return (key, top, bottom) of every keyed element.
    fn layout(s: State) -> (Runtime<State>, Vec<(String, f32, f32)>) {
        let mut rt = Runtime::new(
            s,
            crate::ui::view,
            (962.0, 672.0),
            Env {
                system_dark: false,
                scale: 1.0,
            },
        );
        rt.frame(0.0);
        let keys = rt
            .elements()
            .into_iter()
            .filter_map(|e| Some((e.key?, e.rect[1], e.rect[1] + e.rect[3])))
            .collect();
        (rt, keys)
    }

    fn at<'a>(keys: &'a [(String, f32, f32)], key: &str) -> Option<&'a (String, f32, f32)> {
        keys.iter().find(|(k, ..)| k == key)
    }

    fn fits(keys: &[(String, f32, f32)]) {
        // The tools stand in the scrolling middle: drawn is enough. The foot never leaves the window.
        for k in ["nav-health", "nav-emergency", "nav-travel", "nav-export"] {
            assert!(at(keys, k).is_some(), "{k} is not drawn");
        }
        for k in ["nav-settings", "auto-lock", "lock-now"] {
            let (_, top, bottom) = at(keys, k).unwrap_or_else(|| panic!("{k} is not drawn"));
            assert!(
                *top >= 0.0 && *bottom <= 672.0,
                "{k} is cut off: {top}..{bottom}"
            );
        }
    }

    #[test]
    fn two_vaults_are_listed_and_each_opens_its_items() {
        let (mut s, personal, work) = account(true);
        assert_eq!(titles(&s), ["GitHub"]);
        let mut names: Vec<_> = s
            .vault_list()
            .into_iter()
            .map(|(_, n, c, _)| (n, c))
            .collect();
        names.sort();
        assert_eq!(
            names,
            [("Personal".to_string(), 1), ("Work".to_string(), 1)]
        );
        s.switch_vault(work);
        settle(&mut s);
        assert_eq!(titles(&s), ["Wiki"]);
        assert_eq!(s.list.vault, Some(work));
        let (mut rt, keys) = layout(s);
        assert!(at(&keys, "side-vault-0").is_some() && at(&keys, "side-vault-1").is_some());
        fits(&keys);
        assert!(at(&keys, "sign-out").is_some());
        // A sync shows the session's first vault; `keep_vault` puts the choice back.
        rt.state.resync();
        settle(&mut rt.state);
        assert_eq!(titles(&rt.state), ["Wiki"]);
        // A write in the chosen vault shows that vault again, not the first.
        let wiki = rt.state.open.as_ref().unwrap().items[0].0;
        rt.state.row_action(wiki, RowAction::Favorite);
        settle(&mut rt.state);
        assert_eq!(titles(&rt.state), ["Wiki"]);
        // Lock and unlock keep the choice.
        rt.state.lock();
        settle(&mut rt.state);
        assert!(rt.state.open.is_none());
        rt.state.password.text = "hunter2".into();
        rt.state.submit_unlock();
        settle(&mut rt.state);
        assert!(rt.state.open.is_some(), "{:?}", rt.state.problem);
        assert_eq!(titles(&rt.state), ["Wiki"]);
        rt.state.switch_vault(personal);
        settle(&mut rt.state);
        assert_eq!(titles(&rt.state), ["GitHub"]);
    }

    #[test]
    fn vault_order_is_by_name_then_id_whatever_the_storage_order() {
        let (a, b, c) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let first = vec![
            (c, "Personal".to_string(), 303, Role::Owner),
            (a, "Personal".to_string(), 300, Role::Owner),
            (b, "Archive".to_string(), 1, Role::Owner),
        ];
        let mut second = vec![first[1].clone(), first[2].clone(), first[0].clone()];
        let mut first = first;
        sort_vaults(&mut first);
        sort_vaults(&mut second);
        assert_eq!(first, second);
        let ids: Vec<_> = first.iter().map(|v| v.0).collect();
        assert_eq!(ids, [b, a, c]);
        // A vault of somebody else stands under your own, whatever its name.
        first[0].3 = Role::Editor;
        sort_vaults(&mut first);
        let ids: Vec<_> = first.iter().map(|v| v.0).collect();
        assert_eq!(ids, [a, c, b]);
    }

    #[test]
    fn a_vault_you_may_only_look_at_takes_no_write() {
        let (mut s, personal, _) = account(true);
        assert_eq!(s.writable(), Some(personal));
        s.open.as_mut().unwrap().role = Role::Viewer;
        assert_eq!(s.writable(), None);
        assert_eq!(s.note.as_deref(), Some(ONLY_LOOK));
        let id = s.open.as_ref().unwrap().items[0].0;
        s.open_menu(id);
        assert!(s.list.menu.is_none());
        s.row_action(id, RowAction::Favorite);
        assert!(!s.busy, "a write was started");
        // The shortcuts for New and Edit, and the import, open nothing either.
        s.selected = Some(0);
        s.new_item();
        s.edit_item();
        s.open_import();
        assert_eq!(s.pane, Pane::Detail);
        for role in [Role::Editor, Role::Manager, Role::Owner] {
            s.open.as_mut().unwrap().role = role;
            assert_eq!(s.writable(), Some(personal), "{role:?}");
        }
    }

    #[test]
    fn a_vault_that_goes_takes_its_share_page_along() {
        let (mut s, personal, work) = account(true);
        let first = || s.session.lock().unwrap().view_vault(&personal).unwrap();
        let (one, two) = (first(), first());
        s.screen = Screen::Share;
        s.share.mode = share::Mode::Incoming;
        s.live_landed(work, LivePulled::Gone(one));
        assert_eq!(s.screen, Screen::Share, "that page is about no one vault");
        s.share.mode = share::Mode::Compose;
        s.live_landed(work, LivePulled::Gone(two));
        assert_eq!(s.screen, Screen::Vault);
    }

    #[test]
    fn one_vault_has_no_switcher_and_fits() {
        let (s, ..) = account(false);
        // Right after the sign-in a worker may still hold the session: then the list comes a frame later.
        for _ in 0..500 {
            if !s.vault_list().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(s.vault_list().len(), 1);
        let (_rt, keys) = layout(s);
        assert!(at(&keys, "side-vault-0").is_none());
        assert!(at(&keys, "side-vault").is_some());
        assert!(at(&keys, "side-local-label").is_none());
        fits(&keys);
        assert!(at(&keys, "sign-out").is_some());
    }

    #[test]
    fn local_mode_shows_the_offline_label_and_turn_on_sync() {
        let dir = std::env::temp_dir().join(format!("bbpass-po19-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(Server::default()),
            "http://127.0.0.1:9".into(),
            false,
        );
        s.test_make_local("a long local test password 42");
        s.local_finish();
        assert_eq!(s.screen, Screen::Vault);
        let (_rt, keys) = layout(s);
        assert!(at(&keys, "side-local-label").is_some());
        assert!(at(&keys, "side-sync").is_some());
        assert!(
            at(&keys, "side-phrase").is_none(),
            "no reminder under 10 items"
        );
        fits(&keys);
        assert!(at(&keys, "lock-now").is_some());
        assert!(
            at(&keys, "sign-out").is_none(),
            "a local vault has Lock now only"
        );
    }

    fn it(title: &str) -> Item {
        Item::new(ItemType::Login, title, 1)
    }

    /// More items than fit: the letters stay in the window, and the wheel moves the list to its last item.
    #[test]
    fn a_long_list_moves_under_the_wheel() {
        let dir = std::env::temp_dir().join(format!("bbpass-scroll-{}", Uuid::new_v4()));
        let mut s = State::with(
            dir,
            Net::new(Server::default()),
            "http://127.0.0.1:9".into(),
            false,
        );
        s.test_make_local("a long local test password 42");
        s.local_finish();
        let open = s.open.as_mut().unwrap();
        for i in 0..104u8 {
            let title = format!("{}item {i}", (b'A' + i % 26) as char);
            open.items.push((Uuid::new_v4(), it(&title)));
        }
        open.items.sort_by(|a, b| a.1.title.cmp(&b.1.title));
        let (mut rt, keys) = layout(s);
        assert!(at(&keys, "rail-Z").unwrap().2 <= 672.0);
        let turn = |rt: &mut Runtime<State>| {
            rt.wheel_event(rune::WheelEvent::new(0.0, -300.0).at(400.0, 400.0));
            rt.frame(1.0);
        };
        let top = |rt: &Runtime<State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect[1])
        };
        rt.pointer_move(400.0, 400.0);
        turn(&mut rt);
        assert_eq!(top(&rt, "group-B"), Some(at(&keys, "group-B").unwrap().1 - 300.0));
        for _ in 0..40 {
            turn(&mut rt);
        }
        assert!(top(&rt, "group-Z").unwrap() < 672.0);
    }

    #[test]
    fn letters_group_and_hash_last() {
        assert_eq!(letter_of("amazon"), 'A');
        assert_eq!(letter_of("  éclair"), 'É');
        assert_eq!(letter_of("1Password"), '#');
        assert_eq!(letter_of(""), '#');
        let items: Vec<(Uuid, Item)> = ["1x", "apple", "Avast", "bank"]
            .iter()
            .map(|t| (Uuid::new_v4(), it(t)))
            .collect();
        let g = groups(&items, &[0, 1, 2, 3]);
        assert_eq!(
            g.iter().map(|(c, v)| (*c, v.len())).collect::<Vec<_>>(),
            vec![('A', 2), ('B', 1), ('#', 1)]
        );
    }

    #[test]
    fn views_keep_trash_and_archive_apart() {
        let mut fav = it("a");
        fav.favorite = true;
        let mut tagged = it("b");
        tagged.tags = vec!["work".into()];
        let archived = apply(&fav, RowAction::Archive, 5);
        let trashed = apply(&tagged, RowAction::Trash, 5);
        assert!(in_view(&fav, &View::All) && in_view(&fav, &View::Favorites));
        assert!(in_view(&tagged, &View::Tag("work".into())) && !in_view(&tagged, &View::Favorites));
        assert!(
            !in_view(&archived, &View::All)
                && !in_view(&archived, &View::Favorites)
                && in_view(&archived, &View::Archive)
        );
        assert!(!in_view(&trashed, &View::Tag("work".into())) && in_view(&trashed, &View::Trash));
        let back = apply(&trashed, RowAction::Restore, 9);
        assert!(in_view(&back, &View::All) && back.updated == 9);
    }

    #[test]
    fn menu_offers_by_state() {
        let mut i = it("a");
        assert_eq!(
            actions_for(&i),
            vec![RowAction::Favorite, RowAction::Archive, RowAction::Trash]
        );
        i.trashed = Some(1);
        assert_eq!(
            actions_for(&i),
            vec![RowAction::Restore, RowAction::DeleteForever]
        );
    }

    #[test]
    fn tags_count_live_items_only() {
        let mut a = it("a");
        a.tags = vec!["x".into(), "y".into()];
        let mut b = it("b");
        b.tags = vec!["x".into()];
        b.trashed = Some(1);
        let items = vec![(Uuid::new_v4(), a), (Uuid::new_v4(), b)];
        assert_eq!(
            tags(&items),
            vec![("x".to_string(), 1), ("y".to_string(), 1)]
        );
    }

    /// Polls until the live pull has landed.
    fn settle_live(s: &mut State) {
        let end = std::time::Instant::now() + Duration::from_secs(120);
        loop {
            s.drain();
            if !s.live_running && !s.busy {
                return;
            }
            assert!(
                std::time::Instant::now() < end,
                "the live pull never landed"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Another PC on the same account and server writes `title` into `vault`.
    fn other_device_writes(server: &Server, phrase: &str, vault: Uuid, title: &str) {
        let o = device(Net::new(server.clone()), phrase);
        flow::save(
            &o.session,
            &o.dir,
            vault,
            Uuid::new_v4(),
            Item::new(ItemType::Login, title, 1),
        )
        .unwrap();
    }

    fn two_devices(second: bool) -> (State, Server, String, Uuid, Uuid) {
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let (s, personal, work) = account_on(Net::new(server.clone()), &phrase, second);
        (s, server, phrase, personal, work)
    }

    #[test]
    fn a_reconnect_pulls_every_vault_so_a_missed_change_shows() {
        let (mut s, server, phrase, personal, _) = two_devices(false);
        assert_eq!(s.open.as_ref().unwrap().vault_id, personal);
        // Written while the socket was down: no event for it ever arrives.
        other_device_writes(&server, &phrase, personal, "Missed while asleep");
        s.refresh_all();
        assert!(!s.busy, "a live pull must not set busy");
        settle_live(&mut s);
        assert!(titles(&s).contains(&"Missed while asleep".to_string()));
    }

    #[test]
    fn a_live_refresh_swaps_items_only_and_keeps_notes_selection_and_the_chosen_vault() {
        let (mut s, server, phrase, _, work) = two_devices(true);
        s.switch_vault(work);
        settle(&mut s);
        assert_eq!(s.open.as_ref().unwrap().vault_id, work);
        s.pick(0);
        let wiki = s.selected_id().unwrap();
        s.pane = Pane::Import;
        s.note = Some("Imported 3 items".into());
        s.import_note = Some("Imported 3 items".into());
        s.revealed.insert("field-1".into());
        let ask = item::DeleteAsk {
            vault: work,
            item: wiki,
            forever: false,
        };
        s.confirm_delete = Some(ask);
        s.problem = Some("kept");
        other_device_writes(&server, &phrase, work, "Another wiki");
        s.refresh_vaults(vec![(work, u64::MAX)]);
        assert!(!s.busy, "a live pull must not set busy");
        settle_live(&mut s);
        assert_eq!(
            s.open.as_ref().unwrap().vault_id,
            work,
            "the vault switched"
        );
        assert!(titles(&s).contains(&"Another wiki".to_string()));
        assert_eq!(s.selected_id(), Some(wiki), "the selection moved");
        assert_eq!(s.note.as_deref(), Some("Imported 3 items"));
        assert_eq!(s.import_note.as_deref(), Some("Imported 3 items"));
        assert!(s.revealed.contains("field-1") && s.confirm_delete == Some(ask));
        assert_eq!((s.problem, s.pane), (Some("kept"), Pane::Import));
    }

    /// The fake server with one vault taken away: it is no longer listed and its routes answer 404.
    #[derive(Clone)]
    struct Removed(Server, Arc<Mutex<Option<Uuid>>>);

    impl crate::net::Backend for Removed {
        fn call(
            &self,
            method: &str,
            path: &str,
            body: Option<String>,
        ) -> Result<(u16, String), beebeeb_pass::error::TransportError> {
            let Some(gone) = *self.1.lock().unwrap() else {
                return self.0.call(method, path, body);
            };
            let id = gone.to_string();
            if path.contains(&id) {
                return Ok((
                    404,
                    r#"{"error":"not_found","message":"Not found."}"#.into(),
                ));
            }
            let (status, text) = self.0.call(method, path, body)?;
            if method != "GET" || path.split('?').next() != Some("/v1/pass/vaults") {
                return Ok((status, text));
            }
            let mut list: serde_json::Value = serde_json::from_str(&text).unwrap();
            list["vaults"]
                .as_array_mut()
                .unwrap()
                .retain(|v| v["id"].as_str() != Some(id.as_str()));
            Ok((status, list.to_string()))
        }
        fn set_token(&self, t: Option<&str>) {
            self.0.set_token(t)
        }
    }

    #[test]
    fn a_vault_removed_on_the_server_leaves_the_screen_on_a_live_refresh() {
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let removed = Removed(server, Arc::new(Mutex::new(None)));
        let (mut s, personal, work) = account_on(Net::new(removed.clone()), &phrase, true);
        s.switch_vault(work);
        settle(&mut s);
        assert_eq!(s.vault_list().len(), 2);
        *removed.1.lock().unwrap() = Some(work);
        s.refresh_vaults(vec![(work, u64::MAX)]);
        settle_live(&mut s);
        assert_eq!(s.open.as_ref().unwrap().vault_id, personal);
        assert!(!titles(&s).contains(&"Wiki".to_string()));
        assert_eq!(s.list.vault, None);
        let ids: Vec<Uuid> = s.vault_list().into_iter().map(|(id, ..)| id).collect();
        assert_eq!(ids, vec![personal]);
        // Gone from the in-memory cache and from the saved offline copy too.
        use beebeeb_pass::cache::PassCache;
        let left = s
            .session
            .lock()
            .unwrap()
            .with_parts(|_, c| c.cache().list_items(&work).unwrap().len());
        assert_eq!(left, 0, "the removed vault's items left the cache");
        let snap = crate::session::Snapshot::load(&s.dir).expect("an offline copy");
        let text = String::from_utf8_lossy(&snap.0);
        assert!(
            !text.contains(&work.to_string()),
            "the removed vault left the offline copy"
        );
        assert!(text.contains(&personal.to_string()));
    }

    #[test]
    fn a_live_pull_clears_the_offline_note() {
        let server = Server::default();
        let (phrase, _) = generate_recovery_phrase().unwrap();
        server.seed_phrase(&phrase);
        let (mut s, personal, _) = account_on(Net::new(server), &phrase, false);
        s.note = Some("You're offline. This is your last synced copy.".into());
        s.open.as_mut().unwrap().online = false;
        s.refresh_vaults(vec![(personal, u64::MAX)]);
        settle_live(&mut s);
        assert!(s.open.as_ref().unwrap().online);
        assert_eq!(s.note, None);
    }

    #[test]
    fn an_own_save_coming_back_shows_nothing_new() {
        let (mut s, personal, _) = account(false);
        flow::save(
            &s.session,
            &s.dir,
            personal,
            Uuid::new_v4(),
            Item::new(ItemType::Login, "Own save", 1),
        )
        .unwrap();
        s.resync();
        settle(&mut s);
        let shown = titles(&s);
        // The save's answer is already in the cache: the listing since its revision is empty.
        let read = flow::pull::read_beside(&s.session, None, true);
        assert!(matches!(read, flow::pull::Read::Same), "an own save read as new");
        s.refresh_vaults(vec![(personal, u64::MAX)]);
        settle_live(&mut s);
        s.refresh_all();
        settle_live(&mut s);
        assert_eq!(titles(&s), shown);
        assert_eq!(s.open.as_ref().unwrap().vault_id, personal);
    }

    #[test]
    fn a_change_lands_after_switching_vault() {
        let (mut s, server, phrase, personal, work) = two_devices(true);
        other_device_writes(&server, &phrase, personal, "Changed personal");
        s.switch_vault(work);
        settle(&mut s);
        assert_eq!(s.open.as_ref().unwrap().vault_id, work);
        // The answer for Personal arrives while Work is shown: Work is read again, not left behind.
        let view = s.session.lock().unwrap().view_vault(&personal).unwrap();
        s.live_landed(personal, LivePulled::Items(view));
        settle_live(&mut s);
        assert_eq!(s.open.as_ref().unwrap().vault_id, work);
        // Switching to Personal shows the change written on the other device once the pull lands.
        s.switch_vault(personal);
        settle(&mut s);
        s.refresh_all();
        settle_live(&mut s);
        assert!(titles(&s).contains(&"Changed personal".to_string()));
    }

    #[test]
    fn search_finds_a_website() {
        let mut a = it("Bank");
        a.urls = vec!["https://MyBank.example/login".into()];
        assert!(matches_query(&a, "mybank"));
        assert!(matches_query(&a, "example/login"));
        assert!(!matches_query(&a, "not-there"));
    }

    #[test]
    fn nothing_lands_after_a_lock() {
        let (mut s, personal, _) = account(false);
        let open = s.open.clone().unwrap();
        s.lock();
        settle(&mut s);
        assert!(matches!(
            flow::pull::read_beside(&s.session, None, true),
            flow::pull::Read::Over
        ));
        // A live pull that was on its way lands after the lock: the screen stays locked.
        s.live_landed(personal, LivePulled::Items(open));
        assert!(s.open.is_none());
        assert_eq!(s.screen, Screen::Locked);
    }
}
