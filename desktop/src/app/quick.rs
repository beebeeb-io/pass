//! The quick area of the window state.

#[allow(unused_imports)]
use super::*;

#[cfg(target_os = "macos")]
#[path = "../macos/typing.rs"]
pub mod typing;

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

/// The copy buttons an item gets: user, password and code for logins; the filled fields for cards and identities.
pub fn quick_actions(item: &Item) -> Vec<(QuickCopy, String)> {
    let mut out = Vec::new();
    if matches!(item.item_type, ItemType::Card | ItemType::Identity) {
        for (n, f) in item.fields.iter().enumerate().filter(|(_, f)| !f.value.is_empty()).take(3) {
            out.push((QuickCopy::Field(n), format!("Copy {}", f.name.to_lowercase())));
        }
    } else {
        if item.fields.iter().any(|f| f.kind != FieldKind::Hidden) {
            out.push((QuickCopy::User, "Copy user".to_string()));
        }
        if item.fields.iter().any(|f| f.kind == FieldKind::Hidden) {
            out.push((QuickCopy::Password, "Copy password".to_string()));
        }
    }
    if item.totp.as_deref().is_some_and(|u| Totp::parse(u).is_ok()) {
        out.push((QuickCopy::Totp, "Copy code".to_string()));
    }
    out
}

impl State {
    // -- quick access --------------------------------------------------------------------------------------

    pub fn quick_matches(&self) -> Vec<usize> {
        let Some(open) = &self.open else { return vec![] };
        let q = self.quick_query.text.trim().to_lowercase();
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, it))| {
                q.is_empty()
                    || it.title.to_lowercase().contains(&q)
                    || it.urls.iter().any(|u| u.to_lowercase().contains(&q))
            })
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
            tx.resize_window(QUICK_SIZE);
        } else {
            self.quick_pending = true;
        }
    }

    pub fn close_quick(&mut self, tx: &mut Tx) {
        if self.quick {
            self.quick = false;
            self.quick_query.clear();
            self.quick_gen.clear();
            tx.resize_window(MAIN_SIZE);
        }
        self.quick_pending = false;
    }

    /// Copy a field of an item for the clipboard timer; `hidden` picks the first hidden field, else the first plain one.
    pub fn copy_value(&self, index: usize, hidden: bool) -> Option<String> {
        let item = &self.open.as_ref()?.items.get(index)?.1;
        item.fields.iter().find(|f| (f.kind == FieldKind::Hidden) == hidden).map(|f| f.value.clone())
    }

    /// The value a quick button copies, as of the clock in `self.unix`.
    pub fn quick_value(&self, index: usize, what: QuickCopy) -> Option<String> {
        let item = &self.open.as_ref()?.items.get(index)?.1;
        match what {
            QuickCopy::User => self.copy_value(index, false),
            QuickCopy::Password => self.copy_value(index, true),
            QuickCopy::Totp => Some(Totp::parse(item.totp.as_deref()?).ok()?.code_at(self.unix)),
            QuickCopy::Field(n) => item.fields.get(n).map(|f| f.value.clone()),
        }
    }

    /// Type the login at `index` into the app that was in front (macOS). Without the Accessibility permission the
    /// password is copied instead and the popover stays open with the notice. Returns whether it typed.
    #[cfg(target_os = "macos")]
    pub fn quick_fill(&mut self, index: usize, tx: &mut Tx) -> bool {
        self.touch();
        let user = self.copy_value(index, false);
        let pw = self.copy_value(index, true);
        if typing::fill(user, pw.clone(), false).is_ok() {
            self.close_quick(tx);
            true
        } else {
            if let Some(v) = pw {
                copy_secret(tx, v);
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
            vec![Field::new("User", FieldKind::Text, "a"), Field::new("Password", FieldKind::Hidden, "b")],
            Some("JBSWY3DPEHPK3PXP"),
        );
        let a: Vec<_> = quick_actions(&i).into_iter().map(|x| x.0).collect();
        assert_eq!(a, vec![QuickCopy::User, QuickCopy::Password, QuickCopy::Totp]);
    }

    #[test]
    fn card_lists_filled_fields_and_bad_totp_is_dropped() {
        let i = item(
            ItemType::Card,
            vec![Field::new("Number", FieldKind::Hidden, "4"), Field::new("Name", FieldKind::Text, "")],
            Some("!!!"),
        );
        let a = quick_actions(&i);
        assert_eq!(a, vec![(QuickCopy::Field(0), "Copy number".to_string())]);
    }
}
