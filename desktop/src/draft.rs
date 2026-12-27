//! The item editor's working copy: text boxes for every part of an item, checked before it is sealed.

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Section, template};
use beebeeb_pass::totp::Totp;
use rune::TextEdit;
use uuid::Uuid;
use zeroize::Zeroizing;

pub struct DraftField {
    pub id: String,
    pub name: TextEdit,
    pub kind: FieldKind,
    pub value: TextEdit,
    pub requestable: bool,
}

pub struct DraftSection {
    pub id: String,
    pub name: TextEdit,
    pub fields: Vec<DraftField>,
}

/// Where the "add a field" flow is (PM-07h choose a type, PM-07p name it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddStep {
    Closed,
    Choose,
    Name(FieldKind),
}

/// A field in the draft: top level (`None`) or inside a section.
pub type Slot = (Option<usize>, usize);

/// The field kinds a person can add, with their words.
pub const ADDABLE: [(FieldKind, &str); 8] = [
    (FieldKind::Text, "Text"),
    (FieldKind::Hidden, "Secret"),
    (FieldKind::Url, "Website"),
    (FieldKind::Email, "Email"),
    (FieldKind::Phone, "Phone"),
    (FieldKind::Date, "Date"),
    (FieldKind::Pin, "PIN"),
    (FieldKind::Multiline, "Long text"),
];

/// Kinds that are masked by default.
pub fn is_secret(kind: FieldKind) -> bool {
    matches!(
        kind,
        FieldKind::Hidden | FieldKind::Pin | FieldKind::Otp | FieldKind::SshPrivate
    )
}

pub struct Draft {
    /// The item being edited; `None` for a new one.
    pub id: Option<Uuid>,
    /// The vault it was opened in: a save goes nowhere else.
    pub vault: Option<Uuid>,
    pub item_type: ItemType,
    pub title: TextEdit,
    pub fields: Vec<DraftField>,
    pub sections: Vec<DraftSection>,
    pub adding: AddStep,
    /// Where the field being added goes, and the name typed for it.
    pub add_to: Option<usize>,
    pub new_name: TextEdit,
    /// The field waiting for "remove?" confirmation (PM-07j).
    pub confirm_remove: Option<Slot>,
    /// Set when the SSH key could not be made.
    pub keygen_failed: bool,
    pub url: TextEdit,
    pub totp: TextEdit,
    pub notes: TextEdit,
    /// The item as it was when the editor opened: what the editor does not show is kept from it, and a save is
    /// merged against it.
    pub base: Option<Item>,
}

fn edit(text: &str) -> TextEdit {
    let mut e = TextEdit::default();
    e.text = text.to_string();
    e
}

fn draft_field(f: &Field) -> DraftField {
    let mut d = DraftField::new(&f.name, f.kind, &f.value);
    d.id = f.id.clone();
    d.requestable = f.requestable;
    d
}

fn seal(f: &DraftField) -> Field {
    Field {
        id: f.id.clone(),
        name: f.name.text.trim().to_string(),
        kind: f.kind,
        value: f.value.text.clone(),
        requestable: f.requestable,
    }
}

fn same_fields(a: &[DraftField], b: &[DraftField]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.kind == b.kind && a.name.text == b.name.text && a.value.text == b.value.text
        })
}

fn kept(f: &&DraftField) -> bool {
    !f.name.text.trim().is_empty() || !f.value.text.is_empty()
}

impl DraftField {
    pub fn new(name: &str, kind: FieldKind, value: &str) -> Self {
        let mut f = DraftField {
            id: Uuid::new_v4().to_string(),
            name: edit(name),
            kind,
            value: edit(value),
            requestable: false,
        };
        if is_secret(kind) {
            f.value = f.value.secure();
        }
        f
    }
}

impl Draft {
    pub fn blank() -> Self {
        Self::new_of(ItemType::Login)
    }

    /// A new item of a type, with the fields people expect for it.
    pub fn new_of(item_type: ItemType) -> Self {
        let fields = template(item_type)
            .into_iter()
            .map(|f| DraftField::new(f.name, f.kind, ""))
            .collect();
        Draft {
            id: None,
            vault: None,
            item_type,
            title: TextEdit::default(),
            fields,
            sections: vec![],
            adding: AddStep::Closed,
            add_to: None,
            new_name: TextEdit::default(),
            confirm_remove: None,
            keygen_failed: false,
            url: TextEdit::default(),
            totp: TextEdit::default(),
            notes: TextEdit::default(),
            base: None,
        }
    }

    /// Nothing was typed, added, moved or removed since the editor opened.
    pub fn is_untouched(&self) -> bool {
        let start = match (self.id, &self.base) {
            (Some(id), Some(base)) => Draft::from_item(id, base),
            _ => Draft::new_of(self.item_type),
        };
        let texts = |d: &Draft| {
            [&d.title, &d.url, &d.totp, &d.notes].map(|e| Zeroizing::new(e.text.clone()))
        };
        self.adding == AddStep::Closed
            && texts(self) == texts(&start)
            && same_fields(&self.fields, &start.fields)
            && self.sections.len() == start.sections.len()
            && self
                .sections
                .iter()
                .zip(&start.sections)
                .all(|(a, b)| a.name.text == b.name.text && same_fields(&a.fields, &b.fields))
    }

    pub fn from_item(id: Uuid, item: &Item) -> Self {
        Draft {
            id: Some(id),
            vault: None,
            item_type: item.item_type,
            title: edit(&item.title),
            fields: item.fields.iter().map(draft_field).collect(),
            sections: item
                .sections
                .iter()
                .map(|sec| DraftSection {
                    id: sec.id.clone(),
                    name: edit(&sec.name),
                    fields: sec.fields.iter().map(draft_field).collect(),
                })
                .collect(),
            adding: AddStep::Closed,
            add_to: None,
            new_name: TextEdit::default(),
            confirm_remove: None,
            keygen_failed: false,
            url: edit(item.urls.first().map_or("", String::as_str)),
            totp: edit(item.totp.as_deref().unwrap_or("")),
            notes: edit(&item.notes),
            base: Some(item.clone()),
        }
    }

    #[cfg(test)]
    pub fn add_field(&mut self, kind: FieldKind) {
        self.fields.push(DraftField::new("", kind, ""));
    }

    /// Add a named field of a kind to the top level (`None`) or to a section (PM-07p).
    pub fn add_named(&mut self, section: Option<usize>, kind: FieldKind, name: &str) {
        let f = DraftField::new(name.trim(), kind, "");
        match section.and_then(|i| self.sections.get_mut(i)) {
            Some(sec) => sec.fields.push(f),
            None => self.fields.push(f),
        }
    }

    /// Finish the "name it" step: the field is added only with a name.
    pub fn finish_add(&mut self) -> bool {
        let AddStep::Name(kind) = self.adding else {
            return false;
        };
        let name = self.new_name.text.trim().to_string();
        if name.is_empty() {
            return false;
        }
        self.add_named(self.add_to, kind, &name);
        self.cancel_add();
        true
    }

    pub fn cancel_add(&mut self) {
        self.adding = AddStep::Closed;
        self.add_to = None;
        self.new_name = TextEdit::default();
    }

    pub fn add_section(&mut self, name: &str) {
        self.sections.push(DraftSection {
            id: Uuid::new_v4().to_string(),
            name: edit(name),
            fields: vec![],
        });
    }

    pub fn remove_section(&mut self, i: usize) {
        if i < self.sections.len() {
            self.sections.remove(i);
        }
    }

    fn list_mut(&mut self, section: Option<usize>) -> Option<&mut Vec<DraftField>> {
        match section {
            None => Some(&mut self.fields),
            Some(i) => self.sections.get_mut(i).map(|s| &mut s.fields),
        }
    }

    pub fn field_mut(&mut self, (section, n): Slot) -> Option<&mut DraftField> {
        self.list_mut(section)?.get_mut(n)
    }

    pub fn remove_at(&mut self, (section, n): Slot) {
        if let Some(list) = self.list_mut(section)
            && n < list.len()
        {
            list.remove(n);
        }
        self.confirm_remove = None;
    }

    /// Move a field up (-1) or down (+1) inside its list; false when it is at the edge.
    pub fn move_field(&mut self, (section, n): Slot, delta: isize) -> bool {
        let Some(list) = self.list_mut(section) else {
            return false;
        };
        let to = n as isize + delta;
        if n >= list.len() || to < 0 || to as usize >= list.len() {
            return false;
        }
        list.swap(n, to as usize);
        true
    }

    /// Start a new item over as another type (the type menu, PM-07g). Only for items not yet saved.
    pub fn retype(&mut self, item_type: ItemType) {
        if self.id.is_none() {
            let (title, notes) = (self.title.text.clone(), self.notes.text.clone());
            *self = Draft::new_of(item_type);
            self.title.text = title;
            self.notes.text = notes;
        }
    }

    /// Make an ed25519 key on this device and fill the SSH fields (the key never leaves the device until the item is
    /// sealed). Missing fields are added. Returns false when key generation failed.
    pub fn generate_ssh(&mut self) -> bool {
        let comment = self.title.text.trim().to_string();
        let Ok(pair) = beebeeb_pass::ssh::ssh_keygen(&comment) else {
            self.keygen_failed = true;
            return false;
        };
        self.keygen_failed = false;
        for (name, kind, value) in [
            ("Private key", FieldKind::SshPrivate, pair.private),
            ("Public key", FieldKind::SshPublic, pair.public),
            ("Fingerprint", FieldKind::Text, pair.fingerprint),
        ] {
            let at = self
                .fields
                .iter()
                .position(|f| f.kind == kind && (kind != FieldKind::Text || f.name.text == name));
            match at {
                Some(i) => self.fields[i].value.replace_text(value),
                None => self.fields.push(DraftField::new(name, kind, &value)),
            }
        }
        true
    }

    /// The item to seal, or the sentence that says what to fix.
    pub fn to_item(&self, now_ms: i64) -> Result<Item, &'static str> {
        let title = self.title.text.trim();
        if title.is_empty() {
            return Err("Give the item a title.");
        }
        let totp = self.totp.text.trim();
        if !totp.is_empty() && Totp::parse(totp).is_err() {
            return Err("The one-time password isn't a valid secret or otpauth link.");
        }
        let mut item = self
            .base
            .clone()
            .unwrap_or_else(|| Item::new(self.item_type, title, now_ms));
        item.title = title.to_string();
        item.fields = self.fields.iter().filter(kept).map(seal).collect();
        item.sections = self
            .sections
            .iter()
            .map(|s| Section {
                id: s.id.clone(),
                name: s.name.text.trim().to_string(),
                fields: s.fields.iter().filter(kept).map(seal).collect(),
            })
            .collect();
        let url = self.url.text.trim();
        // The editor shows the first website; further ones on an imported item stay.
        let rest = item.urls.split_off(item.urls.len().min(1));
        item.urls = if url.is_empty() {
            vec![]
        } else {
            vec![url.to_string()]
        };
        item.urls.extend(rest);
        item.totp = (!totp.is_empty()).then(|| totp.to_string());
        item.notes = self.notes.text.clone();
        item.updated = now_ms;
        Ok(item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_required_and_a_bad_totp_is_refused() {
        let mut d = Draft::blank();
        assert!(d.to_item(1).is_err());
        d.title.text = "Mail".into();
        d.totp.text = "not base32 !!".into();
        assert!(d.to_item(1).is_err());
        d.totp.text = "JBSWY3DPEHPK3PXP".into();
        assert!(d.to_item(1).is_ok());
    }

    #[test]
    fn editing_keeps_ids_created_time_and_custom_fields() {
        let mut item = Item::new(ItemType::Login, "Old", 5);
        item.fields = vec![Field {
            id: "f1".into(),
            name: "PIN".into(),
            kind: FieldKind::Hidden,
            value: "1234".into(),
            requestable: false,
        }];
        let mut d = Draft::from_item(Uuid::new_v4(), &item);
        d.title.text = "New".into();
        d.add_field(FieldKind::Text);
        d.fields[1].name.text = "Site".into();
        d.fields[1].value.text = "x".into();
        d.add_field(FieldKind::Text); // left empty: dropped
        let out = d.to_item(9).unwrap();
        assert_eq!(
            (out.title.as_str(), out.created, out.updated),
            ("New", 5, 9)
        );
        assert_eq!(out.fields.len(), 2);
        assert_eq!(out.fields[0].id, "f1");
        assert_eq!(out.fields[0].value, "1234");
    }

    #[test]
    fn sections_reorder_and_remove_round_trip() {
        let mut d = Draft::new_of(ItemType::Login);
        d.title.text = "Bank".into();
        d.add_section("Recovery");
        d.add_named(Some(0), FieldKind::Hidden, " Code A ");
        d.add_named(Some(0), FieldKind::Text, "Code B");
        d.add_named(None, FieldKind::Text, "Branch");
        assert!(d.move_field((Some(0), 1), -1));
        assert!(!d.move_field((Some(0), 0), -1));
        assert!(!d.move_field((None, 99), 1));
        // empty fields drop on save, filled ones keep their order
        d.field_mut((Some(0), 0)).unwrap().value.text = "b".into();
        d.field_mut((Some(0), 1)).unwrap().value.text = "a".into();
        let item = d.to_item(1).unwrap();
        assert_eq!(item.sections[0].fields[0].name, "Code B");
        assert_eq!(item.sections[0].fields[1].name, "Code A");
        assert_eq!(item.sections[0].fields[1].kind, FieldKind::Hidden);
        let mut again = Draft::from_item(Uuid::new_v4(), &item);
        again.remove_at((Some(0), 0));
        again.remove_section(0);
        let out = again.to_item(2).unwrap();
        assert!(out.sections.is_empty());
    }

    #[test]
    fn ssh_key_is_made_locally_and_fills_the_fields() {
        let mut d = Draft::new_of(ItemType::Ssh);
        d.title.text = "box".into();
        assert!(d.generate_ssh());
        let item = d.to_item(1).unwrap();
        let get = |k| {
            item.fields
                .iter()
                .find(|f| f.kind == k)
                .unwrap()
                .value
                .clone()
        };
        assert!(get(FieldKind::SshPrivate).contains("OPENSSH PRIVATE KEY"));
        assert!(get(FieldKind::SshPublic).starts_with("ssh-ed25519 "));
        let n = item.fields.len();
        assert!(d.generate_ssh()); // again replaces, never duplicates
        assert_eq!(d.to_item(1).unwrap().fields.len(), n);
    }

    #[test]
    fn a_new_field_needs_a_name() {
        let mut d = Draft::blank();
        d.add_to = None;
        d.adding = AddStep::Name(FieldKind::Pin);
        assert!(!d.finish_add());
        d.new_name.text = " PIN ".into();
        assert!(d.finish_add());
        assert_eq!(d.adding, AddStep::Closed);
        assert_eq!(d.fields.last().unwrap().name.text, "PIN");
        assert_eq!(d.fields.last().unwrap().kind, FieldKind::Pin);
    }

    #[test]
    fn retype_only_before_the_first_save() {
        let mut d = Draft::new_of(ItemType::Login);
        d.title.text = "X".into();
        d.retype(ItemType::Card);
        assert_eq!(d.item_type, ItemType::Card);
        assert_eq!(d.title.text, "X");
        assert_eq!(d.fields.len(), 5);
        let mut e = Draft::from_item(Uuid::new_v4(), &Item::new(ItemType::Note, "n", 1));
        e.retype(ItemType::Card);
        assert_eq!(e.item_type, ItemType::Note);
    }
}
