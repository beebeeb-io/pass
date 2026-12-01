//! Envelope v2 and item model v2: the properties that protect user data and keys.

use beebeeb_pass::PassError;
use beebeeb_pass::envelope::*;
use beebeeb_pass::model::*;
use uuid::Uuid;

fn sample() -> Item {
    let mut it = Item::new(ItemType::Login, "Example", 1_700_000_000_000);
    let mut f = Field::new("Username", FieldKind::Text, "guus");
    f.id = "f1".into();
    it.fields.push(f);
    it.tags = vec!["work".into()];
    it.favorite = true;
    it
}

#[test]
fn v1_envelope_still_opens_and_save_writes_v2() {
    let vk = VaultKey::generate();
    let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
    let v1 = encrypt_item_v1(&vk, &v, &i, &sample()).unwrap();
    assert_eq!(v1[0], VERSION_V1);
    let (item, key) = decrypt_item_keyed(&vk, &v, &i, &v1).unwrap();
    assert_eq!(item, sample());
    assert!(key.is_none());
    assert_eq!(encrypt_item(&vk, &v, &i, &item).unwrap()[0], VERSION_V2);
}

#[test]
fn v1_json_reads_as_v2_with_defaults() {
    let it: Item = serde_json::from_str(
        r#"{"type":"note","title":"t","fields":[{"id":"a","name":"n","kind":"text","value":"x"}],"created":1,"updated":2}"#,
    )
    .unwrap();
    assert_eq!(it.v, 2);
    assert!(it.tags.is_empty() && !it.favorite && it.trashed.is_none() && it.extra.is_empty());
    assert!(!it.fields[0].requestable);
}

#[test]
fn v2_roundtrip_and_key_is_returned() {
    let vk = VaultKey::generate();
    let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
    let env = encrypt_item(&vk, &v, &i, &sample()).unwrap();
    assert_eq!(env[0], VERSION_V2);
    let (item, key) = decrypt_item_keyed(&vk, &v, &i, &env).unwrap();
    assert_eq!(item, sample());
    assert!(key.is_some());
}

#[test]
fn edit_keeps_item_key() {
    let vk = VaultKey::generate();
    let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
    let env = encrypt_item(&vk, &v, &i, &sample()).unwrap();
    let (mut item, key) = decrypt_item_keyed(&vk, &v, &i, &env).unwrap();
    let key = key.unwrap();
    item.title = "Edited".into();
    let env2 = encrypt_item_with_key(&vk, &key, &v, &i, &item).unwrap();
    let (back, key2) = decrypt_item_keyed(&vk, &v, &i, &env2).unwrap();
    assert_eq!(back.title, "Edited");
    assert_eq!(key2.unwrap().as_bytes(), key.as_bytes());
    // The item key alone opens the body (attachments / share use it).
    let wrapped_len = u16::from_be_bytes([env2[1], env2[2]]) as usize;
    assert!(wrapped_len > 32);
}

#[test]
fn wrong_vault_key_or_swapped_ids_fail() {
    let vk = VaultKey::generate();
    let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
    let env = encrypt_item(&vk, &v, &i, &sample()).unwrap();
    assert!(matches!(
        decrypt_item(&VaultKey::generate(), &v, &i, &env),
        Err(PassError::Decrypt)
    ));
    assert!(matches!(
        decrypt_item(&vk, &v, &Uuid::new_v4(), &env),
        Err(PassError::Decrypt)
    ));
    assert!(matches!(
        decrypt_item(&vk, &Uuid::new_v4(), &i, &env),
        Err(PassError::Decrypt)
    ));
    // A body copied under another item's wrapped key does not open either.
    let other = encrypt_item(&vk, &v, &Uuid::new_v4(), &sample()).unwrap();
    assert!(decrypt_item(&vk, &v, &i, &other).is_err());
    let mut t = env.clone();
    *t.last_mut().unwrap() ^= 1;
    assert!(decrypt_item(&vk, &v, &i, &t).is_err());
    assert!(decrypt_item(&vk, &v, &i, &env[..2]).is_err());
    assert!(decrypt_item(&vk, &v, &i, &env[..40]).is_err());
}

#[test]
fn unknown_keys_survive_open_then_save() {
    let vk = VaultKey::generate();
    let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
    let json = r#"{"v":3,"type":"login","title":"t","created":1,"updated":2,"future":{"a":[1,2]},"x":"y"}"#;
    let item: Item = serde_json::from_str(json).unwrap();
    assert_eq!(item.extra["x"], "y");
    let env = encrypt_item(&vk, &v, &i, &item).unwrap();
    let back = decrypt_item(&vk, &v, &i, &env).unwrap();
    let val = serde_json::to_value(&back).unwrap();
    assert_eq!(val["future"], serde_json::json!({"a":[1,2]}));
    assert_eq!(val["x"], "y");
}

#[test]
fn every_template_type_serialises() {
    for t in ItemType::ALL {
        let it = Item::from_template(t, "x", 1);
        let val = serde_json::to_value(&it).unwrap();
        // The account entry travels as a marked login (see model.rs).
        let wire = if t == ItemType::Account {
            "login".into()
        } else {
            t.name()
        };
        assert_eq!(val["type"], wire);
        let back: Item = serde_json::from_value(val).unwrap();
        assert_eq!(back, it);
        for f in &it.fields {
            let k = serde_json::to_value(f.kind).unwrap();
            assert_eq!(serde_json::from_value::<FieldKind>(k).unwrap(), f.kind);
        }
        let vk = VaultKey::generate();
        let (v, i) = (Uuid::new_v4(), Uuid::new_v4());
        assert_eq!(
            decrypt_item(&vk, &v, &i, &encrypt_item(&vk, &v, &i, &it).unwrap()).unwrap(),
            it
        );
    }
    assert_eq!(ItemType::DriverLicence.name(), "driver_licence");
    assert_eq!(
        serde_json::to_value(FieldKind::SshPrivate).unwrap(),
        "ssh_private"
    );
}
