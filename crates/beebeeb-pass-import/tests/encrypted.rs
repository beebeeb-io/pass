//! Password-protected Bitwarden json (openssl-built fixture) and PGP-encrypted Proton Pass exports
//! (gpg-built fixtures). Fictional data, password "correct horse battery".

use beebeeb_pass_import::*;

const NOW: i64 = 1_700_000_000_000;
const PW: &str = "correct horse battery";

fn fx(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn count(f: Format, file: &str, pw: Option<&str>) -> Result<usize, ImportError> {
    import(f, &fx(file), NOW, pw).map(|r| r.items.len())
}

#[test]
fn bitwarden_password_protected() {
    let plain = count(Format::BitwardenJson, "bitwarden.json", None).unwrap();
    let f = "bitwarden-password.json";
    assert_eq!(count(Format::BitwardenJson, f, Some(PW)).unwrap(), plain);
    assert!(matches!(
        count(Format::BitwardenJson, f, None),
        Err(ImportError::PasswordRequired)
    ));
    assert!(matches!(
        count(Format::BitwardenJson, f, Some("nope")),
        Err(ImportError::WrongPassword)
    ));
}

#[test]
fn bitwarden_account_encrypted_still_unsupported() {
    assert!(matches!(
        count(Format::BitwardenJson, "bitwarden-encrypted.json", Some(PW)),
        Err(ImportError::Encrypted)
    ));
}

#[test]
fn proton_pgp_encrypted() {
    let plain = count(Format::ProtonJson, "proton.json", None).unwrap();
    // Binary, compressed json; and armored, zip-wrapped.
    for f in ["proton-encrypted.pgp", "proton-encrypted-zip.asc"] {
        assert_eq!(
            count(Format::ProtonJson, f, Some(PW)).unwrap(),
            plain,
            "{f}"
        );
        assert!(matches!(
            count(Format::ProtonJson, f, None),
            Err(ImportError::PasswordRequired)
        ));
        assert!(matches!(
            count(Format::ProtonJson, f, Some("nope")),
            Err(ImportError::WrongPassword)
        ));
    }
}

#[test]
fn bitwarden_kdf_cost_above_the_bound_is_refused() {
    use beebeeb_pass_import::{Format, import};
    for doc in [
        r#"{"encrypted":true,"passwordProtected":true,"salt":"s","kdfType":0,"kdfIterations":4000000000,"encKeyValidation_DO_NOT_EDIT":"x","data":"x"}"#,
        r#"{"encrypted":true,"passwordProtected":true,"salt":"s","kdfType":1,"kdfIterations":3,"kdfMemory":100000,"kdfParallelism":4,"encKeyValidation_DO_NOT_EDIT":"x","data":"x"}"#,
        r#"{"encrypted":true,"passwordProtected":true,"salt":"s","kdfType":1,"kdfIterations":100000,"kdfMemory":64,"kdfParallelism":4,"encKeyValidation_DO_NOT_EDIT":"x","data":"x"}"#,
    ] {
        let r = import(Format::BitwardenJson, doc.as_bytes(), 0, Some("pw"));
        assert!(
            matches!(r, Err(beebeeb_pass_import::ImportError::Format(_, ref m)) if m.contains("above what")),
            "{r:?}"
        );
    }
}
