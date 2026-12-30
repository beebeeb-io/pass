//! What an import says about what stayed out, as the apps show it.

use beebeeb_pass::export::{ArchiveWriter, document};
use beebeeb_pass::model::{Attachment, Item, ItemType};
use beebeeb_pass_import::{Format, import};
use serde_json::json;
use uuid::Uuid;

const NOW: i64 = 1_700_000_000_000;

#[test]
fn a_bitwarden_login_with_a_passkey_names_it_and_comes_in() {
    let file = json!({"encrypted": false, "items": [
        {"type": 1, "name": "Shop", "login": {
            "username": "ann",
            "password": "pw-fake",
            "uris": [{"uri": "https://shop.example.test"}],
            "fido2Credentials": [{"rpId": "shop.example.test"}, {"rpId": "shop.example.test"}]}},
        {"type": 5, "name": "Server key"},
    ]});
    let r = import(
        Format::BitwardenJson,
        file.to_string().as_bytes(),
        NOW,
        None,
    )
    .unwrap();
    assert_eq!(r.items.len(), 1);
    assert_eq!(r.items[0].title, "Shop");
    assert_eq!(r.items[0].urls, ["https://shop.example.test"]);
    let lines: Vec<_> = r
        .preview
        .skipped
        .iter()
        .map(|s| (s.label.as_str(), s.reason.as_str(), s.kept))
        .collect();
    assert_eq!(
        lines,
        [
            (
                "Shop",
                "Its passkey did not come in. Add a new one on the website",
                true
            ),
            ("Server key", "Pass can't import this kind of item", false),
        ]
    );
}

#[test]
fn our_own_backup_lines_stay_as_they_are() {
    let file = |name: &str| Attachment {
        id: Uuid::new_v4().to_string(),
        name: name.into(),
        mime: "text/plain".into(),
        size: 3,
        chunks: 1,
        key: "b2Jz".into(),
    };
    let mut one = Item::new(ItemType::Login, "One file", NOW);
    one.attachments = vec![file("a.txt")];
    let mut two = Item::new(ItemType::Login, "Two files", NOW);
    two.attachments = vec![file("a.txt"), file("b.txt")];
    let items = [(Uuid::new_v4(), one), (Uuid::new_v4(), two)];
    let json = document(&[(Uuid::new_v4(), "Personal", "key", &items)]).unwrap();
    let backup = ArchiveWriter::new("pw", &json).unwrap().finish().unwrap();
    let r = import(Format::Beebeeb, &backup, NOW, Some("pw")).unwrap();
    let lines: Vec<_> = r
        .preview
        .skipped
        .iter()
        .map(|s| (s.label.as_str(), s.reason.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (
                "One file",
                "1 file was not imported. Add it to the item again."
            ),
            (
                "Two files",
                "2 files were not imported. Add them to the item again."
            ),
        ]
    );
}
