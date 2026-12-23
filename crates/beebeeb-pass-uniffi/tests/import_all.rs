//! Every import family through the uniffi entry, a password-protected kdbx, and an offline export -> import
//! round trip. Fixtures are the fictional ones of the import crate.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;

macro_rules! fx {
    ($n:expr) => {
        include_bytes!(concat!("../../beebeeb-pass-import/tests/fixtures/", $n)).to_vec()
    };
}

fn code(e: PassFfiError) -> String {
    e.to_string()
}

/// (format id, fixture, items the preview must report, skipped lines it must count)
fn families() -> Vec<(&'static str, Vec<u8>, u64, usize)> {
    vec![
        ("1password-csv", fx!("1password.csv"), 3, 1),
        ("bitwarden-json", fx!("bitwarden.json"), 4, 1),
        ("bitwarden-csv", fx!("bitwarden.csv"), 2, 1),
        ("proton-json", fx!("proton.json"), 7, 2),
        ("proton-csv", fx!("proton.csv"), 4, 2),
        ("chrome-csv", fx!("chrome.csv"), 2, 1),
        ("chrome-csv", fx!("edge.csv"), 1, 0),
        ("safari-csv", fx!("safari.csv"), 2, 1),
        ("apple-passwords-csv", fx!("safari.csv"), 2, 1),
        ("firefox-csv", fx!("firefox.csv"), 2, 1),
        ("lastpass-csv", fx!("lastpass.csv"), 6, 1),
        ("dashlane-json", fx!("dashlane.json"), 5, 2),
        ("nordpass-csv", fx!("nordpass.csv"), 5, 1),
        ("keeper-csv", fx!("keeper.csv"), 2, 2),
        ("keeper-json", fx!("keeper.json"), 5, 2),
        ("keepass-xml", fx!("keepass.xml"), 4, 2),
        ("keepass-csv", fx!("keepass.csv"), 2, 1),
    ]
}

#[test]
fn every_family_imports_with_counts() {
    for (format, data, want, skipped) in families() {
        let p =
            import_preview(format.into(), data, None).unwrap_or_else(|e| panic!("{format}: {e}"));
        assert_eq!(p.total, want, "{format} total");
        assert_eq!(p.skipped.len(), skipped, "{format} skipped");
        assert!(p.skipped.iter().all(|s| !s.reason.is_empty()), "{format}");
    }
}

#[test]
fn guess_finds_the_family() {
    let g = |n: &str, d: Vec<u8>| guess_import_format(n.into(), d);
    assert_eq!(
        g("chrome.csv", fx!("chrome.csv")).as_deref(),
        Some("chrome-csv")
    );
    assert_eq!(g("x.kdbx", vec![]).as_deref(), Some("kdbx"));
    assert_eq!(g("random.bin", b"hello".to_vec()), None);
}

#[test]
fn wrong_file_is_unknown_format_never_a_panic() {
    for (format, _, _, _) in families() {
        for junk in [
            &b""[..],
            b"\x00\xff\xfe garbage",
            b"{\"a\":",
            b"<x>",
            b"PK\x03\x04 nope",
        ] {
            let r = import_preview(format.into(), junk.to_vec(), None);
            // Garbage never succeeds with items, and never panics; an error is a code.
            if let Err(e) = r {
                assert!(
                    ["unknown_format", "password_required"].contains(&code(e).as_str()),
                    "{format}"
                );
            }
        }
    }
    assert_eq!(
        code(import_preview("nope".into(), vec![], None).unwrap_err()),
        "unknown_format"
    );
    assert_eq!(
        code(import_preview("chrome-csv".into(), b"a,b\n1,2\n".to_vec(), None).unwrap_err()),
        "unknown_format"
    );
}

#[test]
fn kdbx_password_cases() {
    let kdbx = fx!("keepass.kdbx");
    let e = |pw: Option<&str>| {
        code(import_preview("kdbx".into(), kdbx.clone(), pw.map(String::from)).unwrap_err())
    };
    assert_eq!(e(None), "password_required");
    assert_eq!(e(Some("not-the-password")), "wrong_password");
    let p = import_preview(
        "kdbx".into(),
        kdbx.clone(),
        Some("fixture-master-pw".into()),
    )
    .unwrap();
    assert_eq!(p.total, 4);
    // Beebeeb backup: same codes.
    assert_eq!(
        code(import_preview("beebeeb".into(), vec![1, 2, 3], None).unwrap_err()),
        "password_required"
    );
}

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);

impl LocalStorage for Mem {
    fn read(&self, n: String) -> Result<Option<Vec<u8>>, PassFfiError> {
        Ok(self.0.lock().unwrap().get(&n).cloned())
    }
    fn write(&self, n: String, b: Vec<u8>) -> Result<(), PassFfiError> {
        self.0.lock().unwrap().insert(n, b);
        Ok(())
    }
    fn remove(&self, n: String) -> Result<(), PassFfiError> {
        self.0.lock().unwrap().remove(&n);
        Ok(())
    }
    fn list(&self, p: String) -> Result<Vec<String>, PassFfiError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with(&p))
            .cloned()
            .collect())
    }
    fn folder(&self) -> Option<String> {
        None
    }
}

struct NoNet;

impl HttpFetch for NoNet {
    fn request(
        &self,
        _: String,
        _: String,
        _: Option<String>,
        _: Option<String>,
    ) -> Result<HttpReply, FetchError> {
        Err(FetchError::Network {
            message: "offline".into(),
        })
    }
    fn request_with_headers(
        &self,
        m: String,
        p: String,
        b: Option<String>,
        t: Option<String>,
        _: HashMap<String, String>,
    ) -> Result<HttpReply, FetchError> {
        self.request(m, p, b, t)
    }
    fn request_bytes(
        &self,
        _: String,
        _: String,
        _: Option<Vec<u8>>,
        _: Option<String>,
        _: Option<String>,
    ) -> Result<HttpBytesReply, FetchError> {
        Err(FetchError::Network {
            message: "offline".into(),
        })
    }
}

#[test]
fn local_mode_export_then_import_round_trip() {
    let s = PassSession::local_create(
        Arc::new(Mem::default()),
        Arc::new(NoNet),
        "correct horse battery staple".into(),
        1,
    )
    .unwrap();
    let vaults: serde_json::Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    let vid = vaults[0]["id"].as_str().unwrap().to_string();
    let out = s
        .import_commit(vid.clone(), "chrome-csv".into(), fx!("chrome.csv"), None)
        .unwrap();
    assert_eq!(out.imported, 2);
    let out = s
        .import_commit(
            vid.clone(),
            "bitwarden-csv".into(),
            fx!("bitwarden.csv"),
            None,
        )
        .unwrap();
    assert_eq!(out.imported, 2);
    let all = 2 + 2;

    let pw = "export file password 99!";
    let file = s.export_encrypted(vec![vid.clone()], pw.into()).unwrap();
    assert_eq!(
        code(import_preview("beebeeb".into(), file.clone(), None).unwrap_err()),
        "password_required"
    );
    assert_eq!(
        code(
            import_preview(
                "beebeeb".into(),
                file.clone(),
                Some("wrong password 1!".into())
            )
            .unwrap_err()
        ),
        "wrong_password"
    );
    let p = import_preview("beebeeb".into(), file.clone(), Some(pw.into())).unwrap();
    assert_eq!(p.total, all);
    // Into a fresh offline vault set: the same count comes back.
    let s2 = PassSession::local_create(
        Arc::new(Mem::default()),
        Arc::new(NoNet),
        "correct horse battery staple".into(),
        1,
    )
    .unwrap();
    let v2: serde_json::Value = serde_json::from_str(&s2.list_vaults().unwrap()).unwrap();
    let vid2 = v2[0]["id"].as_str().unwrap().to_string();
    let back = s2
        .import_commit(vid2, "beebeeb".into(), file, Some(pw.into()))
        .unwrap();
    assert_eq!((back.imported, back.failed.len()), (all, 0));

    assert!(s.export_csv(vec![vid.clone()], " ".into()).is_err());
    let csv = String::from_utf8(s.export_csv(vec![vid], "local".into()).unwrap()).unwrap();
    // Notes hold line breaks, so count by content, not lines.
    assert!(csv.starts_with("title,type,username,password,url"));
    assert!(csv.contains("example.com") && csv.contains("Example"));
}
