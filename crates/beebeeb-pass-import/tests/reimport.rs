//! "Update matching items": an import never removes a value the file lacks, and never replaces a password without
//! keeping the old one. All data here is synthetic.

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType, Passkey, Section};
use beebeeb_pass_import::{Action, Format, Import, Plan, import, plan};
use uuid::Uuid;

type Vault = Vec<(Uuid, Item)>;

fn chrome(pass: &str, note: &str, at: i64) -> Import {
    let csv = format!(
        "name,url,username,password,note\nGitHub,https://github.example/login,anna,{pass},{note}\n"
    );
    import(Format::ChromeCsv, csv.as_bytes(), at, None).unwrap()
}

/// Bitwarden json: a format that knows when the item was last changed.
fn bitwarden(pass: &str, revised: &str, at: i64) -> Import {
    let doc = format!(
        r#"{{"encrypted":false,"folders":[],"items":[{{"id":"b1","type":1,"name":"GitHub","creationDate":"2020-01-01T00:00:00Z","revisionDate":"{revised}","login":{{"username":"anna","password":"{pass}","uris":[{{"uri":"https://github.example/login"}}]}}}}]}}"#
    );
    import(Format::BitwardenJson, doc.as_bytes(), at, None).unwrap()
}

/// Bitwarden json with this one item, without dates.
fn bitwarden_one(item: &str, at: i64) -> Import {
    let doc = format!(r#"{{"encrypted":false,"folders":[],"items":[{item}]}}"#);
    import(Format::BitwardenJson, doc.as_bytes(), at, None).unwrap()
}

/// LastPass csv with this one secure note.
fn lastpass_one(name: &str, extra: &str, at: i64) -> Import {
    let csv = format!(
        "url,username,password,totp,extra,name,grouping,fav\nhttp://sn,,,,\"{extra}\",{name},,0\n"
    );
    import(Format::LastpassCsv, csv.as_bytes(), at, None).unwrap()
}

/// What the session writes: new items are stamped now, updates go in place.
fn run(v: &mut Vault, i: &Import, at: i64) -> Plan {
    let p = plan(v, i, true, at);
    for a in &p.actions {
        match a {
            Action::Add(it) => {
                let mut it = it.clone();
                (it.created, it.updated) = (at, at);
                v.push((Uuid::new_v4(), it));
            }
            Action::Update { id, item } => {
                v.iter_mut().find(|(i, _)| i == id).unwrap().1 = item.clone()
            }
            Action::Unchanged(_) => {}
        }
    }
    p
}

fn values(it: &Item, name: &str) -> Vec<String> {
    it.fields
        .iter()
        .filter(|f| f.name == name)
        .map(|f| f.value.clone())
        .collect()
}

fn set(it: &mut Item, name: &str, value: &str) {
    it.fields.iter_mut().find(|f| f.name == name).unwrap().value = value.into();
}

const TOTP: &str = "otpauth://totp/GitHub:anna?secret=JBSWY3DPEHPK3PXP&issuer=GitHub";

#[test]
fn a_reimport_keeps_what_was_added_in_pass() {
    let mut v = Vault::new();
    run(&mut v, &chrome("first", "from chrome", 1_000), 1_000);
    {
        let i = &mut v[0].1;
        i.totp = Some(TOTP.into());
        i.notes = "from chrome\nrecovery: 1234".into();
        i.urls.push("https://gist.github.example".into());
        i.fields
            .push(Field::new("Support PIN", FieldKind::Pin, "4711"));
        i.sections.push(Section {
            id: "s1".into(),
            name: "Work".into(),
            fields: vec![Field::new("Team", FieldKind::Text, "Core")],
        });
        i.expires = Some("2030-01".into());
        i.updated = 2_000;
    }
    let before = v[0].1.clone();
    let p = run(&mut v, &chrome("first", "from chrome", 3_000), 3_000);
    assert_eq!((p.added, p.updated, p.unchanged), (0, 0, 1));
    assert_eq!(v[0].1, before);

    // Also when the file does bring something: the note column is empty and the password differs.
    let p = run(&mut v, &chrome("second", "", 4_000), 4_000);
    assert_eq!(p.updated, 1);
    let i = &v[0].1;
    assert_eq!(i.totp, before.totp);
    assert_eq!(i.notes, before.notes);
    assert_eq!(i.urls, before.urls);
    assert_eq!(i.sections, before.sections);
    assert_eq!(i.expires, before.expires);
    assert_eq!(values(i, "Support PIN"), ["4711"]);
}

#[test]
fn a_password_changed_in_pass_stays_and_the_files_one_is_kept_as_old() {
    let mut v = Vault::new();
    run(&mut v, &chrome("first", "", 1_000), 1_000);
    set(&mut v[0].1, "Password", "changed-in-pass");
    v[0].1.updated = 2_000;
    run(&mut v, &chrome("first", "", 3_000), 3_000);
    assert_eq!(values(&v[0].1, "Password"), ["changed-in-pass"]);
    assert_eq!(values(&v[0].1, "Old password"), ["first"]);
    // The same file again adds nothing more.
    let p = run(&mut v, &chrome("first", "", 4_000), 4_000);
    assert_eq!((p.updated, p.unchanged), (0, 1));
}

#[test]
fn a_password_the_file_replaces_is_kept_as_old() {
    let mut v = Vault::new();
    run(&mut v, &chrome("first", "", 1_000), 1_000);
    // Never edited in Pass: the file's new password is the current one, twice in a row.
    run(&mut v, &chrome("second", "", 2_000), 2_000);
    assert_eq!(values(&v[0].1, "Password"), ["second"]);
    assert_eq!(values(&v[0].1, "Old password"), ["first"]);
    run(&mut v, &chrome("third", "", 3_000), 3_000);
    assert_eq!(values(&v[0].1, "Password"), ["third"]);
    assert_eq!(values(&v[0].1, "Old password"), ["first", "second"]);
    // An older file does not bring a replaced password back.
    let p = run(&mut v, &chrome("second", "", 4_000), 4_000);
    assert_eq!((p.updated, p.unchanged), (0, 1));
    // Edited in Pass after an import updated it: Pass wins again.
    set(&mut v[0].1, "Password", "mine");
    v[0].1.updated = 5_000;
    run(&mut v, &chrome("fourth", "", 6_000), 6_000);
    assert_eq!(values(&v[0].1, "Password"), ["mine"]);
    assert!(values(&v[0].1, "Old password").contains(&"fourth".to_string()));
}

#[test]
fn a_file_that_says_it_is_newer_than_the_edit_sets_the_password() {
    let day = 86_400_000;
    let edited = 1_700_000_000_000i64;
    for (revised, current, old) in [
        ("2030-01-01T00:00:00Z", "from-file", "mine"),
        ("2021-01-01T00:00:00Z", "mine", "from-file"),
    ] {
        let mut v = Vault::new();
        run(
            &mut v,
            &bitwarden("first", "2020-06-01T00:00:00Z", edited - day),
            edited - day,
        );
        set(&mut v[0].1, "Password", "mine");
        v[0].1.updated = edited;
        run(
            &mut v,
            &bitwarden("from-file", revised, edited + day),
            edited + day,
        );
        assert_eq!(values(&v[0].1, "Password"), [current], "{revised}");
        assert_eq!(values(&v[0].1, "Old password"), [old], "{revised}");
    }
}

#[test]
fn a_different_one_time_code_and_passkeys_are_kept() {
    let safari = |totp: &str, at: i64| {
        let csv = format!(
            "Title,URL,Username,Password,Notes,OTPAuth\nGitHub,https://github.example/login,anna,first,,{totp}\n"
        );
        import(Format::SafariCsv, csv.as_bytes(), at, None).unwrap()
    };
    let mut v = Vault::new();
    run(&mut v, &safari(TOTP, 1_000), 1_000);
    v[0].1.passkeys.push(Passkey {
        id: "p1".into(),
        rp_id: "github.example".into(),
        user_name: "anna".into(),
        user_handle: "dQ".into(),
        credential_id: "Yw".into(),
        key: "aw".into(),
        alg: -7,
        created: 1,
    });
    // The same secret typed bare is the same code.
    v[0].1.totp = Some("JBSW Y3DP EHPK 3PXP".into());
    v[0].1.updated = 2_000;
    let p = run(&mut v, &safari(TOTP, 3_000), 3_000);
    assert_eq!((p.updated, p.unchanged), (0, 1));
    let other = "otpauth://totp/GitHub:anna?secret=KRSXG5CTMVRXEZLU";
    run(&mut v, &safari(other, 4_000), 4_000);
    let i = &v[0].1;
    assert_eq!(i.totp.as_deref(), Some("JBSW Y3DP EHPK 3PXP"));
    assert_eq!(values(i, "Old one-time code"), [other]);
    assert_eq!(i.passkeys.len(), 1);
}

#[test]
fn an_item_made_by_hand_that_matches_keeps_its_password_and_tags() {
    let mut mine = chrome("typed-in-pass", "", 1_000).items.remove(0);
    mine.extra.clear();
    mine.tags = vec!["bank".into()];
    let mut v = vec![(Uuid::new_v4(), mine)];
    for at in [2_000, 3_000] {
        run(&mut v, &chrome("from-chrome", "", at), at);
        assert_eq!(values(&v[0].1, "Password"), ["typed-in-pass"]);
        assert_eq!(values(&v[0].1, "Old password"), ["from-chrome"]);
        assert_eq!(v[0].1.tags, ["bank"]);
    }
}

#[test]
fn the_notes_of_another_app_go_under_the_ones_that_are_there_once() {
    let bitwarden = |text: &str, at: i64| {
        bitwarden_one(
            &format!(r#"{{"id":"n1","type":2,"name":"WiFi","notes":"{text}"}}"#),
            at,
        )
    };
    let mut mine = Item::new(ItemType::Note, "WiFi", 500);
    mine.notes = "text A".into();
    // Typed in Pass, and brought in by an import and not changed since.
    let mut imported = Vault::new();
    run(&mut imported, &lastpass_one("WiFi", "text A", 500), 500);
    for mut v in [vec![(Uuid::new_v4(), mine)], imported] {
        // The same file a second and a third time adds nothing, also with other line ends.
        for (at, text, updated) in [
            (1_000, r"text B\nline two", 1),
            (2_000, r"text B\nline two", 0),
            (3_000, r"text B\r\nline two", 0),
        ] {
            let p = run(&mut v, &bitwarden(text, at), at);
            assert_eq!((p.added, p.updated), (0, updated), "at {at}");
            assert_eq!(v[0].1.notes, "text A\n\ntext B\nline two");
        }
        // A second app.
        for (at, updated) in [(4_000, 1), (5_000, 0)] {
            let p = run(&mut v, &lastpass_one("WiFi", "text C", at), at);
            assert_eq!((p.added, p.updated), (0, updated), "at {at}");
            assert_eq!(v[0].1.notes, "text A\n\ntext B\nline two\n\ntext C");
        }
    }
}

#[test]
fn a_card_of_another_app_with_the_same_name_keeps_its_plain_fields_too() {
    let mut mine = Item::new(ItemType::Card, "Visa", 500);
    mine.fields = vec![
        Field::new("Cardholder", FieldKind::Text, "A Tester"),
        Field::new("Number", FieldKind::Hidden, "4111111111111111"),
        Field::new("Expiry", FieldKind::Month, "2028-01"),
    ];
    let mut v = vec![(Uuid::new_v4(), mine)];
    for (at, updated) in [(1_000, 1), (2_000, 0), (3_000, 0)] {
        let file = bitwarden_one(
            r#"{"id":"c1","type":3,"name":"Visa","card":{"cardholderName":"B Tester","number":"5555555555554444","expMonth":"3","expYear":"2030"}}"#,
            at,
        );
        let p = run(&mut v, &file, at);
        assert_eq!((p.added, p.updated), (0, updated), "at {at}");
        let i = &v[0].1;
        assert_eq!(values(i, "Cardholder"), ["A Tester", "B Tester"]);
        assert_eq!(values(i, "Expiry"), ["2028-01", "3/2030"]);
        assert_eq!(values(i, "Number"), ["4111111111111111"]);
        assert_eq!(values(i, "Old Number"), ["5555555555554444"]);
    }
    // A second app. A name that differs only in capitals is the same name.
    for (at, updated) in [(4_000, 1), (5_000, 0)] {
        let file = lastpass_one(
            "Visa",
            "NoteType:Credit Card\nName on Card:a tester\nNumber:378282246310005\nExpiration Date:March,2031",
            at,
        );
        let p = run(&mut v, &file, at);
        assert_eq!((p.added, p.updated), (0, updated), "at {at}");
        let i = &v[0].1;
        assert_eq!(values(i, "Cardholder"), ["A Tester", "B Tester"]);
        assert_eq!(values(i, "Expiry"), ["2028-01", "3/2030", "2031-03"]);
        assert_eq!(
            values(i, "Old Number"),
            ["5555555555554444", "378282246310005"]
        );
    }
}

/// An own backup of Pass, as the export writes it.
fn own_backup(items: &[(Uuid, Item)]) -> Import {
    let json = beebeeb_pass::export::document(&[(Uuid::new_v4(), "", "", items)]).unwrap();
    let file = beebeeb_pass::export::ArchiveWriter::new("backup-pass-word", &json)
        .unwrap()
        .finish()
        .unwrap();
    import(Format::Beebeeb, &file, 1_000, Some("backup-pass-word")).unwrap()
}

#[test]
fn a_renamed_field_and_the_one_of_the_backup_stay_two() {
    let mut v = Vault::new();
    let mut it = Item::new(ItemType::Login, "Club", 500);
    it.fields.push(Field::new("Username", FieldKind::Text, "anna"));
    let member = Field::new("Member no", FieldKind::Text, "12");
    let member_id = member.id.clone();
    it.fields.push(member);
    let section = Section {
        id: "s1".into(),
        name: "Work".into(),
        fields: vec![Field::new("Team", FieldKind::Text, "Core")],
    };
    it.sections.push(section);
    v.push((Uuid::new_v4(), it));
    // The backup was made before the rename.
    let backup = own_backup(&[(Uuid::new_v4(), v[0].1.clone())]);
    // In Pass the field is renamed and its value changed; the section is renamed too.
    {
        let i = &mut v[0].1;
        let f = i.fields.iter_mut().find(|f| f.name == "Member no").unwrap();
        f.name = "Member number".into();
        f.value = "13".into();
        i.sections[0].name = "Job".into();
        i.updated = 1_000;
    }
    let p = run(&mut v, &backup, 2_000);
    assert_eq!(p.updated, 1);
    let i = &v[0].1;
    assert_eq!(values(i, "Member number"), ["13"]);
    assert_eq!(values(i, "Member no"), ["12"]);
    let renamed = i.fields.iter().find(|f| f.name == "Member number").unwrap();
    let old = i.fields.iter().find(|f| f.name == "Member no").unwrap();
    assert_eq!(renamed.id, member_id);
    assert_ne!(renamed.id, old.id);
    // Both sections are there under their own ids; the renamed one keeps its first id.
    assert_eq!(i.sections.len(), 2);
    assert_eq!(i.sections[0].name, "Job");
    assert_eq!(i.sections[0].id, "s1");
    assert_eq!(i.sections[1].name, "Work");
    assert_ne!(i.sections[0].id, i.sections[1].id);
    // The same backup once more changes nothing.
    let before = v[0].1.clone();
    let p = run(&mut v, &backup, 3_000);
    assert_eq!((p.updated, p.unchanged), (0, 1));
    assert_eq!(v[0].1, before);
}

#[test]
fn a_renamed_item_is_found_by_the_same_file() {
    let mut v = Vault::new();
    run(&mut v, &chrome("first", "", 1_000), 1_000);
    v[0].1.title = "Work GitHub".into();
    set(&mut v[0].1, "Username", "anna-at-work");
    v[0].1.updated = 2_000;
    let p = run(&mut v, &chrome("first", "", 3_000), 3_000);
    assert_eq!((p.added, p.updated, p.unchanged), (0, 0, 1));
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].1.title, "Work GitHub");
    assert_eq!(values(&v[0].1, "Username"), ["anna-at-work"]);
}

#[test]
fn two_entries_of_one_look_keep_their_own_item_after_a_rename() {
    let csv = "name,url,username,password,note\n\
               GitHub Work,https://github.example/login,anna,one,first\n\
               GitHub Personal,https://github.example/login,anna,two,second\n";
    let file = || import(Format::ChromeCsv, csv.as_bytes(), 1_000, None).unwrap();
    let mut v = Vault::new();
    run(&mut v, &file(), 1_000);
    assert_eq!(v.len(), 2);
    v[0].1.title = "Work".into();
    v[0].1.updated = 2_000;
    let p = run(&mut v, &file(), 3_000);
    assert_eq!((p.added, p.updated, p.unchanged), (0, 0, 2));
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].1.title, "Work");
    assert_eq!(values(&v[0].1, "Password"), ["one"]);
    assert_eq!(v[1].1.title, "GitHub Personal");
    assert_eq!(values(&v[1].1, "Password"), ["two"]);
}

#[test]
fn a_file_with_a_new_password_updates_the_renamed_item() {
    let mut v = Vault::new();
    run(&mut v, &chrome("first", "", 1_000), 1_000);
    v[0].1.title = "Work GitHub".into();
    v[0].1.updated = 2_000;
    let p = run(&mut v, &chrome("second", "", 3_000), 3_000);
    assert_eq!((p.added, p.updated, p.unchanged), (0, 1, 0));
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].1.title, "Work GitHub");
    assert_eq!(values(&v[0].1, "Password"), ["first"]);
    assert_eq!(values(&v[0].1, "Old password"), ["second"]);
}
