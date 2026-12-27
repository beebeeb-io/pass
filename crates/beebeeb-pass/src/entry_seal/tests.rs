use serde_json::json;

use super::*;
use crate::model::{FieldKind, ItemType, KEY_ENTRY_TITLE, KeyEntrySummary, Section};

fn key(b: u8) -> EntryKey {
    EntryKey::of(&MasterKey::from_bytes([b; 32]))
}

fn field(id: &str, name: &str, kind: FieldKind, value: &str) -> Field {
    let mut f = Field::new(name, kind, value);
    f.id = id.into();
    f
}

/// An entry with these own fields, as every app makes it.
fn entry(fields: Vec<Field>) -> Item {
    let mut it = Item::new(ItemType::Account, KEY_ENTRY_TITLE, 5);
    it.fields = fields;
    settle_type(&mut it);
    assert!(it.is_key_entry());
    it
}

fn full() -> Item {
    let mut it = entry(vec![
        field("e", "Email", FieldKind::Text, "a@beebeeb.io"),
        field("w", WORDS_FIELD, FieldKind::Hidden, "own words"),
        field("p", PASSWORD_FIELD, FieldKind::Hidden, "a \"password\"\n"),
        field("1", EARLIER_WORDS, FieldKind::Hidden, "first earlier"),
        field("m", "Mine", FieldKind::Text, "seen"),
        field("2", EARLIER_WORDS, FieldKind::Hidden, "second earlier"),
    ]);
    it.notes = "a note".into();
    it.sections = vec![Section {
        id: "s".into(),
        name: "More".into(),
        fields: vec![
            field("sc", "Code", FieldKind::Hidden, "sealed code"),
            field("st", "Place", FieldKind::Text, "Utrecht"),
        ],
    }];
    settle_type(&mut it);
    it
}

fn opened(wire: &Item, key: Option<&EntryKey>) -> (Item, EntryForm) {
    let mut it = wire.clone();
    let form = open_in_place(&mut it, key);
    (it, form)
}

fn named<'a>(it: &'a Item, name: &str) -> Vec<&'a str> {
    let all = it.fields.iter().filter(|f| f.name == name);
    all.map(|f| f.value.as_str()).collect()
}

#[test]
fn an_entry_comes_back_as_it_was() {
    let it = full();
    let wire = to_wire(&it, Some(&key(1))).unwrap();
    assert_eq!(opened(&wire, Some(&key(1))), (it.clone(), EntryForm::Clean));
    let earlier = named(&it, EARLIER_WORDS);
    assert_eq!(earlier, ["first earlier", "second earlier"]);
    // Again, from what was opened: the same.
    let again = to_wire(&opened(&wire, Some(&key(1))).0, Some(&key(1))).unwrap();
    assert_eq!(opened(&again, Some(&key(1))).0, it);
}

#[test]
fn the_wire_json_has_no_secret() {
    let wire = to_wire(&full(), Some(&key(1))).unwrap();
    let text = serde_json::to_string(&wire).unwrap();
    for secret in ["own words", "password\\\"", "earlier", "sealed code"] {
        assert!(!text.contains(secret), "{secret}");
    }
    for seen in ["a@beebeeb.io", "Utrecht", "a note"] {
        assert!(text.contains(seen), "{seen}");
    }
    // The length says nothing about the words.
    let mut other = full();
    other.fields[1].value = "own words but longer".into();
    let other = to_wire(&other, Some(&key(1))).unwrap();
    assert_eq!(blocks(&wire)[0].len(), blocks(&other)[0].len());
}

#[test]
fn another_master_key_leaves_the_block() {
    let it = entry(vec![field(
        "w",
        WORDS_FIELD,
        FieldKind::Hidden,
        "own words",
    )]);
    let wire = to_wire(&it, Some(&key(1))).unwrap();
    let (theirs, form) = opened(&wire, Some(&key(2)));
    assert_eq!(form, EntryForm::Clean);
    assert_eq!(blocks(&theirs), blocks(&wire));
    let s = KeyEntrySummary::of(&theirs).unwrap();
    assert!(s.locked && !s.has_words);

    // They add words of their own: both blocks stay, each for its own key.
    let mut both = theirs;
    both.fields
        .push(field("x", WORDS_FIELD, FieldKind::Hidden, "their words"));
    let both = to_wire(&both, Some(&key(2))).unwrap();
    assert_eq!(blocks(&both).len(), 2);
    assert_eq!(
        named(&opened(&both, Some(&key(1))).0, WORDS_FIELD),
        ["own words"]
    );
    assert_eq!(
        named(&opened(&both, Some(&key(2))).0, WORDS_FIELD),
        ["their words"]
    );
}

#[test]
fn without_a_key_nothing_is_written() {
    let wire = to_wire(&full(), Some(&key(1))).unwrap();
    assert!(matches!(to_wire(&full(), None), Err(PassError::Locked)));
    // Closed, it goes as it is.
    let (closed, form) = opened(&wire, None);
    assert_eq!((form, &closed), (EntryForm::Clean, &wire));
    assert_eq!(to_wire(&closed, None).unwrap(), wire);
}

#[test]
fn other_items_are_left_alone() {
    let mut it = Item::new(ItemType::Login, "Mail", 1);
    it.fields = vec![field("p", PASSWORD_FIELD, FieldKind::Hidden, "pw")];
    it.extra.insert(SEALED.into(), json!(["bbk1.x"]));
    let mut same = it.clone();
    assert_eq!(open_in_place(&mut same, Some(&key(1))), EntryForm::Clean);
    assert_eq!(same, it);
    assert_eq!(to_wire(&it, None).unwrap(), it);
}

/// The wire form of `full`, with `readable` fields beside the block.
fn beside(readable: Vec<Field>) -> (Item, EntryForm) {
    let mut wire = to_wire(&full(), Some(&key(1))).unwrap();
    wire.fields.extend(readable);
    opened(&wire, Some(&key(1)))
}

#[test]
fn the_same_words_beside_the_block_go() {
    let words = "legal winner thank year wave sausage worth useful legal winner thank yellow";
    let one = |id: &str, w: &str| field(id, WORDS_FIELD, FieldKind::Hidden, w);
    let it = entry(vec![one("w", words)]);
    let mut wire = to_wire(&it, Some(&key(1))).unwrap();
    let typed = words.to_uppercase().replacen(' ', "  ", 1);
    wire.fields.push(one("n", &typed));
    assert_eq!(opened(&wire, Some(&key(1))), (it, EntryForm::Open));
}

#[test]
fn what_is_no_12_words_is_kept_as_it_was_typed() {
    let one = |id: &str, w: &str| field(id, EARLIER_WORDS, FieldKind::Hidden, w);
    let it = entry(vec![one("a", "My  Phrase"), one("b", "my phrase")]);
    let wire = to_wire(&it, Some(&key(1))).unwrap();
    assert_eq!(opened(&wire, Some(&key(1))), (it, EntryForm::Clean));
}

#[test]
fn other_words_beside_the_block_become_earlier_ones() {
    let (it, form) = beside(vec![field(
        "w",
        WORDS_FIELD,
        FieldKind::Hidden,
        "new words",
    )]);
    assert_eq!(form, EntryForm::Open);
    assert_eq!(named(&it, WORDS_FIELD), ["own words"]);
    let earlier = named(&it, EARLIER_WORDS);
    assert!(earlier.contains(&"new words") && earlier.len() == 3);
    let mut ids: Vec<_> = it.fields.iter().map(|f| &f.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), it.fields.len());
    // It can be written again, and then stands in one block.
    let wire = to_wire(&it, Some(&key(1))).unwrap();
    assert_eq!(opened(&wire, Some(&key(1))), (it, EntryForm::Clean));
}

#[test]
fn a_password_beside_the_block_is_the_newer_one() {
    let (it, form) = beside(vec![field("n", PASSWORD_FIELD, FieldKind::Hidden, "new")]);
    assert_eq!(form, EntryForm::Open);
    assert_eq!(named(&it, PASSWORD_FIELD), ["new"]);
    assert_eq!(named(&it, WORDS_FIELD), ["own words"]);
}

#[test]
fn an_empty_field_beside_the_block_is_filled() {
    let (it, form) = beside(vec![field("n", WORDS_FIELD, FieldKind::Hidden, "")]);
    assert_eq!(form, EntryForm::Clean);
    assert_eq!(named(&it, WORDS_FIELD), ["own words"]);
}

#[test]
fn a_field_of_a_section_that_is_gone_is_kept() {
    let mut wire = to_wire(&full(), Some(&key(1))).unwrap();
    wire.sections.clear();
    let (it, _) = opened(&wire, Some(&key(1)));
    assert_eq!(it.fields.last().unwrap().value, "sealed code");
}

#[test]
fn two_blocks_of_one_key_are_joined() {
    let words = |w: &str| {
        let it = entry(vec![field("w", WORDS_FIELD, FieldKind::Hidden, w)]);
        to_wire(&it, Some(&key(1))).unwrap()
    };
    let mut one = words("own words");
    assert!(keep_blocks(&mut one, &blocks(&words("other words"))));
    assert!(!keep_blocks(&mut one.clone(), &blocks(&one)));
    let (it, form) = opened(&one, Some(&key(1)));
    assert_eq!(form, EntryForm::Clean);
    assert_eq!(named(&it, WORDS_FIELD), ["own words"]);
    assert_eq!(named(&it, EARLIER_WORDS), ["other words"]);
    assert!(blocks(&it).is_empty());
}

#[test]
fn a_block_that_is_not_known_stays() {
    let mut it = entry(vec![field(
        "w",
        WORDS_FIELD,
        FieldKind::Hidden,
        "own words",
    )]);
    it.extra
        .insert(SEALED.into(), json!(["bbk2.new", "bbk1.!", 7]));
    let wire = to_wire(&it, Some(&key(1))).unwrap();
    assert_eq!(opened(&wire, Some(&key(1))), (it, EntryForm::Clean));
}

#[test]
fn a_slot_is_shared() {
    let slot = EntryKeySlot::default();
    let other = slot.clone();
    assert!(!other.is_set());
    slot.set(&MasterKey::from_bytes([1; 32]));
    assert!(other.is_set());
    slot.clear();
    assert!(!other.is_set());
}
