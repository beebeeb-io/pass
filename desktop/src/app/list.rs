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

/// The list area's own window state.
#[derive(Debug, Default)]
pub struct ListState {
    pub view: View,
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
}
