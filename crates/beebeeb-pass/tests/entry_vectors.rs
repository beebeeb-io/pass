//! `key_entry_v2.json`, the same file as in beebeeb core's `test-vectors/`: the Beebeeb Pass entry with its fields in an
//! envelope of their own, written by this crate and by core. Both open here to the same item. The words are throwaway ones.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD};
use beebeeb_core::encrypt::open_raw_with_aad;
use beebeeb_core::kdf::{FileKey, MasterKey, derive_file_subkey};
use beebeeb_core::product_keys::{Product, derive_product_key};
use beebeeb_core::recovery::recover_from_phrase;
use beebeeb_pass::entry_seal::{EntryForm, EntryKey, blocks, open_in_place, to_wire};
use beebeeb_pass::envelope::{VaultKey, decrypt_item, encrypt_item, unwrap_vault_key};
use beebeeb_pass::model::Item;
use serde_json::Value;
use uuid::Uuid;

const LABEL: &[u8] = b"beebeeb/pass/key-entry/v1";

struct Vectors {
    doc: Value,
    master: MasterKey,
    vault: Uuid,
    key: VaultKey,
}

fn text(v: &Value) -> &str {
    v.as_str().expect("string")
}

fn vectors() -> Vectors {
    let doc: Value = serde_json::from_str(include_str!("key_entry_v2.json")).unwrap();
    let master = recover_from_phrase(text(&doc["words"])).unwrap();
    let root = derive_product_key(&master, Product::Pass).unwrap();
    let vault = text(&doc["vault_id"]).parse().unwrap();
    let wrapped = B64.decode(text(&doc["wrapped_vault_key_b64"])).unwrap();
    let key = unwrap_vault_key(&root, &vault, &wrapped).unwrap();
    Vectors {
        doc,
        master,
        vault,
        key,
    }
}

/// The text inside a block, read without `entry_seal`.
fn block_text(master: &MasterKey, block: &str) -> String {
    let key = derive_file_subkey(&FileKey::from_bytes(*master.to_bytes()), LABEL);
    let raw = URL_SAFE_NO_PAD
        .decode(block.strip_prefix("bbk1.").unwrap())
        .unwrap();
    String::from_utf8(open_raw_with_aad(&key, &raw, LABEL).unwrap()).unwrap()
}

#[test]
fn an_entry_of_pass_and_one_of_core_open_to_the_same_fields() {
    let v = vectors();
    let whole: Item = serde_json::from_str(text(&v.doc["item_json"])).unwrap();
    let mut texts = Vec::new();
    for (e, by) in v.doc["entries"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["pass", "core"])
    {
        assert_eq!(e["written_by"], by);
        let id = text(&e["item_id"]).parse().unwrap();
        let envelope = B64.decode(text(&e["envelope_b64"])).unwrap();
        let wire = decrypt_item(&v.key, &v.vault, &id, &envelope).unwrap();
        let shown = serde_json::to_string(&wire).unwrap();
        assert!(!shown.contains(text(&v.doc["words"])) && !shown.contains("Master key"));
        let all = blocks(&wire);
        assert_eq!(all.len(), 2, "{by}");

        let mut item = wire;
        let form = open_in_place(&mut item, Some(&EntryKey::of(&v.master)));
        assert_eq!(form, EntryForm::Clean);
        assert!(item == whole, "{by}: another item");
        let json = serde_json::to_string(&item).unwrap();
        assert!(json == text(&v.doc["item_json"]), "{by}: another order");
        texts.push(block_text(&v.master, &all[0]));
    }
    assert_eq!(texts.len(), 2);
    assert!(texts[0] == texts[1], "the text in the block differs");
    assert_eq!(texts[0].len() % 512, 0);
    let now = to_wire(&whole, Some(&EntryKey::of(&v.master))).unwrap();
    assert!(block_text(&v.master, &blocks(&now)[0]) == texts[0]);
}

/// Prints this crate's envelope for the file: run with `--ignored --nocapture`.
#[test]
#[ignore = "prints an envelope for the vector file"]
fn write_the_entry_of_pass() {
    let v = vectors();
    let id = text(&v.doc["entries"][0]["item_id"]).parse().unwrap();
    let whole: Item = serde_json::from_str(text(&v.doc["item_json"])).unwrap();
    let wire = to_wire(&whole, Some(&EntryKey::of(&v.master))).unwrap();
    let sealed = encrypt_item(&v.key, &v.vault, &id, &wire).unwrap();
    println!("envelope_b64={}", B64.encode(sealed));
}
