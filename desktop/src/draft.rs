//! The item editor's working copy: text boxes for every part of an item, checked before it is sealed.

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use beebeeb_pass::totp::Totp;
use rune::TextEdit;
use uuid::Uuid;

pub struct DraftField {
    pub id: String,
    pub name: TextEdit,
    pub kind: FieldKind,
    pub value: TextEdit,
}

pub struct Draft {
    /// The item being edited; `None` for a new one.
    pub id: Option<Uuid>,
    pub item_type: ItemType,
    pub title: TextEdit,
    pub fields: Vec<DraftField>,
    pub url: TextEdit,
    pub totp: TextEdit,
    pub notes: TextEdit,
    /// Fields and times the editor does not show but must keep.
    base: Option<Item>,
}

fn edit(text: &str) -> TextEdit {
    let mut e = TextEdit::default();
    e.text = text.to_string();
    e
}

impl DraftField {
    pub fn new(name: &str, kind: FieldKind, value: &str) -> Self {
        let mut f = DraftField { id: Uuid::new_v4().to_string(), name: edit(name), kind, value: edit(value) };
        if kind == FieldKind::Hidden {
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
        let fields = match item_type {
            ItemType::Login => vec![
                DraftField::new("Username", FieldKind::Text, ""),
                DraftField::new("Password", FieldKind::Hidden, ""),
            ],
            ItemType::Card => vec![
                DraftField::new("Cardholder", FieldKind::Text, ""),
                DraftField::new("Number", FieldKind::Hidden, ""),
                DraftField::new("Expiry", FieldKind::Text, ""),
            ],
            ItemType::Identity => vec![DraftField::new("Email", FieldKind::Email, "")],
            _ => vec![],
        };
        Draft {
            id: None,
            item_type,
            title: TextEdit::default(),
            fields,
            url: TextEdit::default(),
            totp: TextEdit::default(),
            notes: TextEdit::default(),
            base: None,
        }
    }

    pub fn from_item(id: Uuid, item: &Item) -> Self {
        Draft {
            id: Some(id),
            item_type: item.item_type,
            title: edit(&item.title),
            fields: item.fields.iter().map(|f| {
                let mut d = DraftField::new(&f.name, f.kind, &f.value);
                d.id = f.id.clone();
                d
            }).collect(),
            url: edit(item.urls.first().map_or("", String::as_str)),
            totp: edit(item.totp.as_deref().unwrap_or("")),
            notes: edit(&item.notes),
            base: Some(item.clone()),
        }
    }

    pub fn add_field(&mut self, kind: FieldKind) {
        self.fields.push(DraftField::new("", kind, ""));
    }

    pub fn remove_field(&mut self, n: usize) {
        if n < self.fields.len() {
            self.fields.remove(n);
        }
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
        let mut item = self.base.clone().unwrap_or_else(|| Item::new(self.item_type, title, now_ms));
        item.title = title.to_string();
        item.fields = self
            .fields
            .iter()
            .filter(|f| !f.name.text.trim().is_empty() || !f.value.text.is_empty())
            .map(|f| Field { id: f.id.clone(), name: f.name.text.trim().to_string(), kind: f.kind, value: f.value.text.clone(), requestable: false })
            .collect();
        let url = self.url.text.trim();
        // The editor shows the first website; further ones on an imported item stay.
        let rest = item.urls.split_off(item.urls.len().min(1));
        item.urls = if url.is_empty() { vec![] } else { vec![url.to_string()] };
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
        item.fields = vec![Field { id: "f1".into(), name: "PIN".into(), kind: FieldKind::Hidden, value: "1234".into(), requestable: false }];
        let mut d = Draft::from_item(Uuid::new_v4(), &item);
        d.title.text = "New".into();
        d.add_field(FieldKind::Text);
        d.fields[1].name.text = "Site".into();
        d.fields[1].value.text = "x".into();
        d.add_field(FieldKind::Text); // left empty: dropped
        let out = d.to_item(9).unwrap();
        assert_eq!((out.title.as_str(), out.created, out.updated), ("New", 5, 9));
        assert_eq!(out.fields.len(), 2);
        assert_eq!(out.fields[0].id, "f1");
        assert_eq!(out.fields[0].value, "1234");
    }
}
