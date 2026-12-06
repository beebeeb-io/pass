//! c1: a create with only the "I saved it" tick yields a root that opens with the same 12 words;
//! the key proof still refuses wrong words. One Argon2 create (256 MiB), so a single test.
use beebeeb_pass::PassError;
use beebeeb_pass::local::{LocalCreate, LocalRoot};

const PW: &str = "Correct-Horse-9-Battery";

#[test]
fn acknowledge_only_create_opens_with_the_same_words_and_wrong_words_are_refused() {
    let mut c = LocalCreate::begin().unwrap();
    let phrase = c
        .words()
        .iter()
        .map(|w| w.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    // Nothing acknowledged or confirmed yet: refused, and the create stays usable.
    assert!(matches!(c.finish(PW, 1), Err(PassError::Auth(s)) if s == "phrase_not_confirmed"));
    assert!(!c.can_finish());

    c.acknowledge_saved().unwrap();
    assert!(c.can_finish() && !c.is_confirmed());
    let (root, file) = c.finish(PW, 1).unwrap();

    LocalRoot::open_password(&file, PW).unwrap();
    let opened = LocalRoot::open_phrase(&file, &phrase).unwrap();
    assert_eq!(opened.store_id(), root.store_id());
    assert_eq!(root.phrase(&file).unwrap().as_str(), phrase);

    LocalRoot::check_master_key(&file, &phrase).unwrap();
    let mut wrong: Vec<&str> = phrase.split_whitespace().collect();
    wrong.swap(0, 1);
    if wrong.join(" ") == phrase {
        wrong[0] = "abandon";
    }
    assert!(matches!(
        LocalRoot::check_master_key(&file, &wrong.join(" ")),
        Err(PassError::Auth(s)) if s == "wrong_words"
    ));
}
