//! The quick area of the window state.

#[allow(unused_imports)]
use super::*;
use beebeeb_pass::entry_guard::is_protected;

#[cfg(target_os = "macos")]
#[path = "../macos/typing.rs"]
pub mod typing;

/// Put the floating panel in the upper third of the screen the mouse is on, centred (like Spotlight), once per
/// opening. `placed` is reset when the panel closes.
#[cfg(target_os = "macos")]
pub fn place_panel() {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use std::sync::atomic::Ordering;
    if PLACED.load(Ordering::Relaxed) {
        return;
    }
    let Some(c) = AnyClass::get(c"NSApplication") else {
        return;
    };
    let app: Option<&AnyObject> = unsafe { msg_send![c, sharedApplication] };
    let Some(app) = app else { return };
    let win: Option<&AnyObject> = unsafe { msg_send![app, keyWindow] };
    let win = match win {
        Some(w) => Some(w),
        None => unsafe { msg_send![app, mainWindow] },
    };
    let Some(win) = win else { return };
    let Some(sc) = AnyClass::get(c"NSScreen") else {
        return;
    };
    let screen: Option<&AnyObject> = unsafe { msg_send![sc, mainScreen] };
    let Some(screen) = screen else { return };
    let vis: NSRect = unsafe { msg_send![screen, visibleFrame] };
    let (w, h) = (QUICK_SIZE.0 as f64, QUICK_SIZE.1 as f64);
    let x = vis.origin.x + (vis.size.width - w) / 2.0;
    // Top of the panel a third of the way down the usable area.
    let top = vis.origin.y + vis.size.height - vis.size.height / 6.0;
    let frame = NSRect::new(NSPoint::new(x, top - h), NSSize::new(w, h));
    // No traffic lights over the search box: the panel has none.
    super::window::set_panel(true);
    let _: () = unsafe { msg_send![win, setFrame: frame, display: true] };
    PLACED.store(true, Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
static PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What one quick-access button copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCopy {
    User,
    Password,
    /// The current one-time code.
    Totp,
    /// The nth field of a card or identity.
    Field(usize),
}

/// What "Copy user" copies: the first field that is filled in and not a secret.
fn user_field(item: &Item) -> Option<&beebeeb_pass::model::Field> {
    item.fields
        .iter()
        .find(|f| !crate::draft::is_secret(f.kind) && !f.value.is_empty())
}

/// The copy buttons an item gets: user, password and code for logins; the filled fields for cards and identities.
pub fn quick_actions(item: &Item) -> Vec<(QuickCopy, String)> {
    let mut out = Vec::new();
    if matches!(item.item_type, ItemType::Card | ItemType::Identity) {
        for (n, f) in item
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.value.is_empty() && f.kind != FieldKind::Otp)
            .take(3)
        {
            out.push((
                QuickCopy::Field(n),
                format!("Copy {}", f.name.to_lowercase()),
            ));
        }
    } else {
        if user_field(item).is_some() {
            out.push((QuickCopy::User, "Copy user".to_string()));
        }
        if item.fields.iter().any(|f| f.kind == FieldKind::Hidden) {
            out.push((QuickCopy::Password, "Copy password".to_string()));
        }
    }
    if item.first_code().is_some_and(|u| Totp::parse(u).is_ok()) {
        out.push((QuickCopy::Totp, "Copy code".to_string()));
    }
    out
}

impl State {
    // -- quick access --------------------------------------------------------------------------------------

    pub fn quick_matches(&self) -> Vec<usize> {
        let Some(open) = &self.open else {
            return vec![];
        };
        let q = self.quick_query.text.trim().to_lowercase();
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, it))| it.trashed.is_none())
            .filter(|(_, (_, it))| list::matches_query(it, &q))
            .map(|(i, _)| i)
            .take(8)
            .collect()
    }

    pub fn open_quick(&mut self, tx: &mut Tx) {
        #[cfg(target_os = "macos")]
        if !self.quick {
            typing::remember_front_app();
        }
        if self.open.is_some() {
            self.touch();
            self.quick = true;
            self.quick_query.clear();
            self.quick_sized = true;
            #[cfg(windows)]
            {
                crate::floor::QUICK.store(true, std::sync::atomic::Ordering::Relaxed);
                // Bring the panel forward before the frame is drawn, so the search box that asks for the cursor gets it.
                super::APP.with(|a| {
                    if let Some(h) = a.borrow().as_ref() {
                        h.open();
                    }
                });
            }
            tx.resize_window(QUICK_SIZE);
        } else {
            self.quick_pending = true;
        }
    }

    pub fn close_quick(&mut self, tx: &mut Tx) {
        #[cfg(target_os = "macos")]
        PLACED.store(false, std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        crate::floor::QUICK.store(false, std::sync::atomic::Ordering::Relaxed);
        if self.quick {
            self.quick = false;
            self.quick_query.clear();
            self.quick_gen.clear();
            self.quick_sized = false;
            tx.resize_window(main_size());
        }
        self.quick_pending = false;
    }

    /// Copy a field of an item for the clipboard timer; `hidden` picks the first hidden field, else `user_field`.
    pub fn copy_value(&self, index: usize, hidden: bool) -> Option<String> {
        let item = &self.open.as_ref()?.items.get(index)?.1;
        // The key entry's hidden values are not here: nothing to copy (not an empty string either).
        if hidden && is_protected(item) {
            return None;
        }
        let field = if hidden {
            item.fields.iter().find(|f| f.kind == FieldKind::Hidden)
        } else {
            user_field(item)
        };
        field.map(|f| f.value.clone())
    }

    /// The value a quick button copies, as of the clock in `self.unix`.
    pub fn quick_value(&self, index: usize, what: QuickCopy) -> Option<String> {
        let item = &self.open.as_ref()?.items.get(index)?.1;
        match what {
            QuickCopy::User => self.copy_value(index, false),
            QuickCopy::Password => self.copy_value(index, true),
            QuickCopy::Totp => {
                Some(Totp::parse(item.first_code()?).ok()?.code_at(self.unix))
            }
            QuickCopy::Field(n) => item.fields.get(n).map(|f| f.value.clone()),
        }
    }

    /// Type the login at `index` into the app that was in front (macOS). Without the Accessibility permission the
    /// password is copied instead and the popover stays open with the notice. Returns whether it typed.
    #[cfg(target_os = "macos")]
    pub fn quick_fill(&mut self, index: usize, tx: &mut Tx) -> bool {
        self.touch();
        if self.is_entry(index) {
            self.close_quick(tx);
            self.ask_for_entry(index);
            return true;
        }
        // An empty user name stays one: the password still goes after the Tab, never into the user field.
        let user = self
            .open
            .as_ref()
            .and_then(|o| o.items.get(index))
            .and_then(|(_, it)| {
                let mut fields = it.fields.iter();
                fields.find(|f| !crate::draft::is_secret(f.kind))
            })
            .map(|f| f.value.clone());
        let pw = self.copy_value(index, true);
        if typing::fill(user, pw.clone(), false).is_ok() {
            crate::usage::record(self, index);
            self.close_quick(tx);
            true
        } else {
            if let Some(v) = pw {
                copy_secret(tx, v);
                crate::usage::record(self, index);
            }
            false
        }
    }

    /// Draw a fresh password for the quick panel.
    pub fn quick_generate(&mut self) {
        self.touch();
        self.quick_gen = GeneratorOptions::default().generate().unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beebeeb_pass::model::Field;

    fn item(t: ItemType, fields: Vec<Field>, totp: Option<&str>) -> Item {
        let mut i = Item::new(t, "x", 0);
        i.fields = fields;
        i.totp = totp.map(str::to_string);
        i
    }

    #[test]
    fn login_gets_user_password_and_code() {
        let i = item(
            ItemType::Login,
            vec![
                Field::new("User", FieldKind::Text, "a"),
                Field::new("Password", FieldKind::Hidden, "b"),
            ],
            Some("JBSWY3DPEHPK3PXP"),
        );
        let a: Vec<_> = quick_actions(&i).into_iter().map(|x| x.0).collect();
        assert_eq!(
            a,
            vec![QuickCopy::User, QuickCopy::Password, QuickCopy::Totp]
        );
    }

    #[test]
    fn a_code_field_offers_copy_code() {
        let i = item(
            ItemType::Login,
            vec![
                Field::new("User", FieldKind::Text, "a"),
                Field::new("Work code", FieldKind::Otp, "JBSWY3DPEHPK3PXP"),
            ],
            None,
        );
        let a: Vec<_> = quick_actions(&i).into_iter().map(|x| x.0).collect();
        assert!(a.contains(&QuickCopy::Totp));
    }

    #[test]
    fn card_lists_filled_fields_and_bad_totp_is_dropped() {
        let i = item(
            ItemType::Card,
            vec![
                Field::new("Number", FieldKind::Hidden, "4"),
                Field::new("Name", FieldKind::Text, ""),
            ],
            Some("!!!"),
        );
        let a = quick_actions(&i);
        assert_eq!(a, vec![(QuickCopy::Field(0), "Copy number".to_string())]);
    }

    #[test]
    fn quick_finds_by_user_name_and_tag() {
        let dir = std::env::temp_dir().join(format!("bbpass-quick-{}", Uuid::new_v4()));
        let server = crate::net::fake::Server::default();
        let mut s = State::with(
            dir.clone(),
            Net::new(server),
            "http://test/api".into(),
            false,
        );
        let mut hetzner = Item::new(ItemType::Login, "Hetzner Cloud", 1);
        hetzner.fields = vec![
            Field::new("Username", FieldKind::Text, "ops-user"),
            Field::new("Password", FieldKind::Hidden, "tr0ub4dor&3-xkcd-936"),
        ];
        hetzner.urls = vec!["https://console.example".into()];
        hetzner.tags = vec!["work".into()];
        let mut note = Item::new(ItemType::Note, "Door code", 1);
        note.tags = vec!["home".into()];
        let vault = Uuid::new_v4();
        s.open = Some(OpenVault::new(
            "Personal".into(),
            vault,
            vec![(Uuid::new_v4(), hetzner), (Uuid::new_v4(), note)],
            true,
        ));
        for q in ["ops-user", "work", "hetzner", "console.example"] {
            s.quick_query.replace_text(q);
            assert_eq!(s.quick_matches().len(), 1, "{q}");
        }
        s.quick_query.replace_text("home");
        assert_eq!(s.quick_matches().len(), 1);
        // A secret value is not searched.
        s.quick_query.replace_text("tr0ub4dor");
        assert!(s.quick_matches().is_empty());
        s.quick_query.replace_text("");
        assert_eq!(s.quick_matches().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
