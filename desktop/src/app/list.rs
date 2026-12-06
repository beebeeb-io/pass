//! The list area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    /// Retry the server from an offline copy.
    pub fn resync(&mut self) {
        if self.busy {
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
    }

    /// The socket (re)connected: events sent while it was down are lost, so pull every vault.
    pub fn refresh_all(&mut self) {
        self.live_pull(Vec::new(), true);
    }

    /// One live pull on a worker, without `busy`: presses keep working and no label changes. Only the open
    /// vault's items are swapped and the selection re-found; notes, revealed fields, a delete confirmation,
    /// an open draft and the chosen vault stay. A vault gone from the server (403/404) or one this session
    /// does not know reloads the whole list, so a removed vault leaves the screen. Waits for a running job.
    pub(super) fn live_pull(&mut self, batch: crate::live::Batch, all: bool) {
        if self.open.is_none() || self.is_local() || (batch.is_empty() && !all) {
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
        let (session, generation) = (self.session.clone(), self.live_gen);
        self.live_running = true;
        let started = self.start_worker(move || {
            let pulled = live_job(&session, open_id, &batch, all);
            Done::Quiet(Box::new(move |s: &mut State| {
                if s.live_gen != generation {
                    return;
                }
                s.live_running = false;
                s.live_landed(open_id, pulled);
            }))
        });
        if !started {
            self.live_running = false;
        }
    }

    /// A live pull came back: swap what it changed into the window.
    fn live_landed(&mut self, open_id: Uuid, pulled: LivePulled) {
        let (vault, snap, gone) = match pulled {
            LivePulled::Nothing => return,
            LivePulled::Items(v, snap) => (v, snap, false),
            LivePulled::Gone(v, snap) => (v, snap, true),
        };
        let Some(open) = &self.open else { return };
        if !open.online {
            // A live pull reached the server: the "offline copy" note no longer holds.
            self.note = None;
        }
        let _ = snap.save(&self.dir);
        self.list.vaults.borrow_mut().0 = None;
        if gone {
            // The open vault is no longer ours: show the first one left and drop what pointed into it.
            self.open = Some(vault);
            self.list.vault = None;
            self.list.view = View::All;
            self.list.menu = None;
            self.selected = None;
            self.pane = Pane::Detail;
            self.draft = Draft::blank();
            self.revealed.clear();
            self.confirm_delete = false;
            return;
        }
        // The person switched vault meanwhile: that switch shows the fresh cache itself.
        if open.vault_id != open_id || vault.vault_id != open_id {
            return;
        }
        let keep = self.selected_id();
        self.selected = keep.and_then(|id| vault.items.iter().position(|(i, _)| *i == id));
        if self.selected.is_none() {
            self.confirm_delete = false;
        }
        self.open = Some(vault);
    }

    pub(super) fn selected_id(&self) -> Option<Uuid> {
        self.open
            .as_ref()?
            .items
            .get(self.selected?)
            .map(|(id, _)| *id)
    }

    /// Writes need the server: an offline copy is read-only.
    pub(super) fn writable(&mut self) -> Option<Uuid> {
        let open = self.open.as_ref()?;
        if !open.online {
            self.problem = Some(Fail::NotSaved.words());
            self.note = Some(Fail::NotSaved.words().to_string());
            return None;
        }
        Some(open.vault_id)
    }
    /// The owned vaults for the sidebar: id, name, item count. Read from the session when the open vault or its
    /// item count changed; while a worker holds the session the last read stays.
    pub fn vault_list(&self) -> Vec<(Uuid, String, usize)> {
        let Some(open) = &self.open else {
            return vec![];
        };
        let key = Some((open.vault_id, open.items.len()));
        let mut cache = self.list.vaults.borrow_mut();
        if cache.0 != key
            && let Ok(sess) = self.session.try_lock()
        {
            let mut vaults = sess.vaults();
            sort_vaults(&mut vaults);
            *cache = (key, vaults);
        }
        cache.1.clone()
    }

    /// Open another owned vault from the sidebar. The choice stays in `list.vault`.
    pub fn switch_vault(&mut self, id: Uuid) {
        self.touch();
        if self.busy || self.open.as_ref().is_none_or(|o| o.vault_id == id) {
            return;
        }
        self.list.vault = Some(id);
        self.list.view = View::All;
        self.list.menu = None;
        self.filter = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
        self.confirm_delete = false;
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

    pub fn set_view(&mut self, view: View) {
        self.touch();
        self.list.view = view;
        self.list.menu = None;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
    }

    /// Right-click (or the Menu key) on a row.
    #[cfg_attr(target_os = "macos", allow(dead_code))] // macOS opens the native menu instead
    pub fn open_menu(&mut self, index: usize) {
        self.touch();
        self.list.menu = Some(index);
    }

    pub fn close_menu(&mut self) {
        self.list.menu = None;
    }

    /// Run one row action on the item at `index`: the change is saved like an edit.
    pub fn row_action(&mut self, index: usize, action: RowAction) {
        self.touch();
        self.list.menu = None;
        if self.busy {
            return;
        }
        let Some((id, item)) = self.open.as_ref().and_then(|o| o.items.get(index)).cloned() else {
            return;
        };
        let Some(vault) = self.writable() else { return };
        let changed = apply(&item, action, now_ms());
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let note = Some(action.done().to_string());
        let keep = matches!(action, RowAction::Favorite | RowAction::Unfavorite).then_some(id);
        self.spawn(move || Done::Changed {
            result: flow::update_item(&session, &dir, vault, id, changed),
            note,
            select: keep,
            saved: false,
        });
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
        if ev.key == rune::Key::Escape && self.list.menu.is_some() {
            self.list.menu = None;
            return true;
        }
        false
    }

    pub fn pick(&mut self, index: usize) {
        self.touch();
        self.revealed.clear();
        self.confirm_delete = false;
        self.selected = Some(index);
        self.pane = Pane::Detail;
    }

    pub fn set_filter(&mut self, kind: Option<ItemType>) {
        self.touch();
        self.filter = kind;
        self.selected = None;
        self.pane = Pane::Detail;
        self.revealed.clear();
    }
}

/// The sidebar's vault order: by name, then id, so it does not follow the order the store happens to return
/// (before and after Go offline, or across restarts).
/// What a live pull hands back: nothing to show, the open vault's fresh items, or (the open vault gone) the
/// vault to show instead. Each with the offline copy to save.
pub(super) enum LivePulled {
    Nothing,
    Items(OpenVault, Snapshot),
    Gone(OpenVault, Snapshot),
}

/// The worker half of a live pull. A failed pull (offline) changes nothing: the offline banner stays driven by
/// the app's own pulls.
fn live_job(session: &Shared, open_id: Uuid, batch: &[(Uuid, u64)], all: bool) -> LivePulled {
    use beebeeb_pass::cache::PassCache;
    use beebeeb_pass::error::{PassError, TransportError};
    use beebeeb_pass::live::{LiveEvent, LiveKind, needs_pull};
    let mut sess = session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let known: Vec<Uuid> = sess.with_parts(|_, c| c.vault_rows().iter().map(|r| r.id).collect());
    let mut reload = batch.iter().any(|(id, _)| !known.contains(id));
    let mut wanted: Vec<Uuid> = if all { known.clone() } else { Vec::new() };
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
    let mut pulled = false;
    for vault_id in wanted {
        match sess.with_parts(|_, c| crate::net::block_on(c.pull(&vault_id))) {
            Ok(_) => pulled = true,
            Err(PassError::Transport(TransportError::Http {
                status: 403 | 404, ..
            }))
            | Err(PassError::UnknownVault(_)) => {
                sess.purge_vault(&vault_id);
                reload = true;
            }
            Err(_) => {}
        }
    }
    if reload {
        let Ok((first, snap)) = sess.load_online() else {
            return LivePulled::Nothing;
        };
        return match sess.view_vault(&open_id) {
            Ok(v) => LivePulled::Items(v, snap),
            Err(_) => LivePulled::Gone(first, snap),
        };
    }
    if !pulled {
        return LivePulled::Nothing;
    }
    match (sess.current(true), sess.view_vault(&open_id)) {
        (Ok((_, snap)), Ok(v)) => LivePulled::Items(v, snap),
        _ => LivePulled::Nothing,
    }
}

pub(super) fn sort_vaults(v: &mut [(Uuid, String, usize)]) {
    v.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
}

/// What the sidebar shows in the list: the vault's items by state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    All,
    Favorites,
    Archive,
    Trash,
    Tag(String),
}

/// (open vault, its item count) the rows were read for, then the rows: id, name, item count.
type VaultCache = (Option<(Uuid, usize)>, Vec<(Uuid, String, usize)>);

/// The list area's own window state.
#[derive(Debug, Default)]
pub struct ListState {
    pub view: View,
    /// The vault the person chose in the sidebar (None: the session's first). Kept over sync and lock.
    pub vault: Option<Uuid>,
    /// The sidebar's vault rows, with the (open vault, its item count) they were read for.
    vaults: RefCell<VaultCache>,
    /// The row whose context menu is open.
    pub menu: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Favorite,
    Unfavorite,
    Archive,
    Unarchive,
    Trash,
    Restore,
}

impl RowAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Favorite => "Add to favourites",
            Self::Unfavorite => "Remove from favourites",
            Self::Archive => "Archive",
            Self::Unarchive => "Unarchive",
            Self::Trash => "Move to trash",
            Self::Restore => "Restore",
        }
    }

    pub fn done(self) -> &'static str {
        match self {
            Self::Favorite => "Added to favourites",
            Self::Unfavorite => "Removed from favourites",
            Self::Archive => "Archived",
            Self::Unarchive => "Unarchived",
            Self::Trash => "Moved to trash",
            Self::Restore => "Restored",
        }
    }
}

/// The actions the right-click menu offers for an item, by where it is now.
pub fn actions_for(item: &Item) -> Vec<RowAction> {
    if item.trashed.is_some() {
        return vec![RowAction::Restore];
    }
    vec![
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
        RowAction::Trash,
    ]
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
            .any(|f| f.kind != FieldKind::Hidden && f.value.to_lowercase().contains(q))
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

/// How many items each sidebar view holds: (all, favourites, archive, trash).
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
        for k in [
            "nav-health",
            "nav-emergency",
            "nav-travel",
            "nav-export",
            "nav-settings",
            "auto-lock",
            "lock-now",
        ] {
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
        let mut names: Vec<_> = s.vault_list().into_iter().map(|(_, n, c)| (n, c)).collect();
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
        rt.state.row_action(0, RowAction::Favorite);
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
            (c, "Personal".to_string(), 303),
            (a, "Personal".to_string(), 300),
            (b, "Archive".to_string(), 1),
        ];
        let mut second = vec![first[1].clone(), first[2].clone(), first[0].clone()];
        let mut first = first;
        sort_vaults(&mut first);
        sort_vaults(&mut second);
        assert_eq!(first, second);
        let ids: Vec<_> = first.iter().map(|v| v.0).collect();
        assert_eq!(ids, [b, a, c]);
    }

    #[test]
    fn one_vault_has_no_switcher_and_fits() {
        let (s, ..) = account(false);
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
        assert_eq!(actions_for(&i), vec![RowAction::Restore]);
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
        s.confirm_delete = true;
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
        assert!(s.revealed.contains("field-1") && s.confirm_delete);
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
}
