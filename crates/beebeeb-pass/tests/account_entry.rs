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
fn entry_round_trips_and_wire_type_is_a_marked_login() {
    let e = entry(Some("pw"));
    let item = e.to_item();
    assert_eq!(item.item_type, ItemType::Account);
    let json = serde_json::to_value(&item).unwrap();
    // Older builds have no "account" type: it travels as a login with a marker key.
    assert_eq!(json["type"], "login");
    assert_eq!(json["bb_account"], true);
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

/// The Item/ItemType structs of the last released schema (origin/main model.rs: no `Account`, no catch-all,
/// no custom serde). A vault with an account entry must still parse there: it is what shipped clients run.
mod released {
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ItemType {
        Login,
        Note,
        Card,
        Identity,
        Password,
        Custom,
        Wifi,
        Ssh,
        Passport,
        DriverLicence,
        ApiCredential,
        Document,
        Passkey,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Field {
        pub id: String,
        pub name: String,
        pub kind: String,
        pub value: String,
        #[serde(default)]
        pub requestable: bool,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct Item {
        #[serde(default)]
        pub v: u8,
        #[serde(rename = "type")]
        pub item_type: ItemType,
        pub title: String,
        #[serde(default)]
        pub fields: Vec<Field>,
        #[serde(default)]
        pub sections: Vec<serde_json::Value>,
        #[serde(default)]
        pub urls: Vec<String>,
        #[serde(default)]
        pub totp: Option<String>,
        #[serde(default)]
        pub notes: String,
        #[serde(default)]
        pub tags: Vec<String>,
        #[serde(default)]
        pub favorite: bool,
        #[serde(default)]
        pub pinned: bool,
        #[serde(default)]
        pub passkeys: Vec<serde_json::Value>,
        #[serde(default)]
        pub attachments: Vec<serde_json::Value>,
        pub created: i64,
        pub updated: i64,
        #[serde(flatten)]
        pub extra: serde_json::Map<String, serde_json::Value>,
    }
}

#[test]
fn a_released_client_parses_a_vault_with_an_account_entry() {
    let vault = vec![
        Item::new(ItemType::Note, "n", 1).clone(),
        entry(Some("pw")).to_item(),
    ];
    let wire = serde_json::to_string(&vault).unwrap();
    let old: Vec<released::Item> = serde_json::from_str(&wire).unwrap();
    assert_eq!(old[1].item_type, released::ItemType::Login);
    // The key entry's title (epic Interfaces "Key entry", 12-13; it was the email under c2).
    assert_eq!(old[1].title, "Beebeeb Pass");
    // And a new build maps it back to the account entry.
    let new: Vec<Item> = serde_json::from_str(&wire).unwrap();
    assert_eq!(new[1].item_type, ItemType::Account);
    assert_eq!(AccountEntry::from_item(&new[1]), Some(entry(Some("pw"))));
    // A released client that edits and saves the entry keeps the marker, so it stays an account entry.
    let resaved = serde_json::to_string(&old[1]).unwrap();
    let back: Item = serde_json::from_str(&resaved).unwrap();
    assert_eq!(back.item_type, ItemType::Account);
}

#[test]
fn an_unknown_type_never_fails_a_parse_and_is_written_back_unchanged() {
    let mut json = serde_json::to_value(Item::new(ItemType::Note, "n", 1)).unwrap();
    json["type"] = serde_json::json!("hologram");
    let item: Item = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(item.item_type, ItemType::Unknown);
    assert_eq!(serde_json::to_value(&item).unwrap(), json);
}
