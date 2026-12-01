//! c2: the account entry is a sealed vault item that never holds the master key or the words.
use beebeeb_core::recovery::generate_recovery_phrase;
use beebeeb_pass::envelope::{VaultKey, decrypt_item_keyed, encrypt_item};
use beebeeb_pass::model::{AccountEntry, Item, ItemType};
use beebeeb_pass::upgrade::find_account_entry;
use uuid::Uuid;

fn entry(password: Option<&str>) -> AccountEntry {
    AccountEntry {
        email: "a@example.org".into(),
        api_base: "https://api.example.org".into(),
        user_id: "u-1".into(),
        created_ms: 1_700_000_000_000,
        password: password.map(str::to_string),
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn entry_round_trips_and_wire_type_is_account() {
    let e = entry(Some("pw"));
    let item = e.to_item();
    assert_eq!(item.item_type, ItemType::Account);
    let json = serde_json::to_value(&item).unwrap();
    assert_eq!(json["type"], "account");
    assert_eq!(AccountEntry::from_item(&item), Some(e));
    assert_eq!(
        AccountEntry::from_item(&entry(None).to_item())
            .unwrap()
            .password,
        None
    );
    let note = Item::new(ItemType::Note, "n", 1);
    assert_eq!(find_account_entry([&note]), None);
}

#[test]
fn sealed_entry_never_holds_master_key_or_words() {
    let (phrase, master) = generate_recovery_phrase().unwrap();
    let vault = Uuid::new_v4();
    let id = Uuid::new_v4();
    let vk = VaultKey::generate();
    let item = entry(None).to_item();
    let sealed = encrypt_item(&vk, &vault, &id, &item).unwrap();
    // The plaintext the envelope carries is exactly the item JSON: scan it for the key and the words.
    let (opened, _) = decrypt_item_keyed(&vk, &vault, &id, &sealed).unwrap();
    assert_eq!(opened, item);
    let plain = serde_json::to_vec(&opened).unwrap();
    assert!(!contains(&plain, &*master.to_bytes()));
    assert!(!contains(&plain, hex(&*master.to_bytes()).as_bytes()));
    // Single words are 3-8 letter dictionary words ("account", "example", ...) and legitimately occur
    // in the entry's own field names and values, so a per-word scan flakes on the random phrase.
    // Adjacent word pairs cannot occur by chance in the fixture; the whole phrase is checked below.
    let words: Vec<&str> = phrase.split_whitespace().collect();
    for pair in words.windows(2) {
        let joined = pair.join(" ");
        assert!(
            !contains(&plain, joined.as_bytes()),
            "words {joined} in the entry"
        );
    }
    assert!(!contains(&plain, phrase.as_bytes()));
}

#[test]
fn unknown_keys_of_a_newer_entry_survive_a_round_trip() {
    let mut json = serde_json::to_value(entry(None).to_item()).unwrap();
    json["future_key"] = serde_json::json!({"a": 1});
    let item: Item = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(&item).unwrap(), json);
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
