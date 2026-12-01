//! Reads an account and compares it with the fixture manifest (offline epic, real check). Ignored; localhost API only.
//!
//! Env: BB_E2E_API, BB_VERIFY_EMAIL, BB_VERIFY_PASSWORD, BB_VERIFY_PHRASE, BB_VERIFY_VAULT (name or `*`),
//! BB_VERIFY_EXPECT (item count), BB_OFFLINE_OUT (holds manifest.json), BB_VERIFY_ATT_FILES (comma list of the manifest's
//! attachment files the account must hold; default `att-9m.bin` = the pilot, `att-1k.bin,att-300k.bin,att-9m.bin` later).
//! Run: `cargo test -p beebeeb-pass-e2e --locked --test offline_verify -- --ignored --nocapture`.
//! Prints one line, `items N/M totp N/40 passkeys N/3 attachments N/K`, and fails on any mismatch. It never prints
//! a secret, a title or a field value.
//!
//! Of several vaults with the name BB_VERIFY_VAULT the verifier reads the ones that hold BB_VERIFY_EXPECT items. Items titled `web-seed-*`
//! (offline-web.mjs seed) count toward BB_VERIFY_EXPECT but not toward N/M (they are not in the manifest); a second line prints their number.
//! items N/M: N found items whose canonical hash equals the manifest entry of their title, M = BB_VERIFY_EXPECT.
//! totp / passkeys: N matched items with TOTP / passkeys, over the manifest total. attachments N/K: K attachments
//! K = the number of files in BB_VERIFY_ATT_FILES (from the manifest, not from the account), N = those files found
//! on the account items with identical downloaded bytes (each file counted once). Missing attachments fail the run.
//! BB_VERIFY_MODE=merge (step E, Merge into Personal + Keep newer): BB_VERIFY_EXPECT is the total (303). The vault must hold the fixture items
//! except dup-a/dup-b matching the manifest (298), dup-a/dup-b with step B's values (the web seed: username dup@example.com, the fixture url,
//! no password: Keep newer kept them), step B's 3 other items (`web-seed-*`), totp/passkeys as the manifest, and the attachments of
//! BB_VERIFY_ATT_FILES (step E: att-1k.bin only). Line: `items 303/303 merge fixture 298/298 dups 2/2 seed 3/3 totp 40/40 passkeys 3/3 attachments 1/1`.
//! `canon` and `item_hash` are the ones of offline_fixture.rs: keep the two in step.

use std::collections::{BTreeMap, HashSet};

use beebeeb_pass::attach::attach_download;
use beebeeb_pass::auth::{AuthSession, SignInOutcome};
use beebeeb_pass::cache::{MemoryCache, PassCache};
use beebeeb_pass::http::{HttpTransport, native::UreqDriver};
use beebeeb_pass::merge::MergePolicy;
use beebeeb_pass::model::Item;
use beebeeb_pass::sync::SyncClient;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"))
}

fn api() -> String {
    let url = env("BB_E2E_API");
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split([':', '/'])
        .next()
        .unwrap_or("");
    assert!(
        matches!(host, "localhost" | "127.0.0.1"),
        "verify runs against localhost only, got {url}"
    );
    url
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

fn canon(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let sorted: BTreeMap<_, _> = m.iter().collect();
            let parts: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| format!("{}:{}", Value::String(k.clone()), canon(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canon).collect::<Vec<_>>().join(",")),
        other => other.to_string(),
    }
}

fn strip_field_ids(v: &mut Value) {
    if let Some(fs) = v.as_array_mut() {
        for f in fs {
            if let Some(o) = f.as_object_mut() {
                o.remove("id");
            }
        }
    }
}

fn item_hash(item: &Item) -> String {
    let mut v = serde_json::to_value(item).unwrap();
    let o = v.as_object_mut().unwrap();
    for k in [
        "id",
        "created",
        "modified",
        "updated",
        "tags",
        "passkeys",
        "attachments",
    ] {
        o.remove(k);
    }
    if let Some(f) = o.get_mut("fields") {
        strip_field_ids(f);
    }
    if let Some(secs) = o.get_mut("sections").and_then(|s| s.as_array_mut()) {
        for s in secs {
            let so = s.as_object_mut().unwrap();
            so.remove("id");
            if let Some(f) = so.get_mut("fields") {
                strip_field_ids(f);
            }
        }
    }
    sha(canon(&v).as_bytes())
}

/// What the merge check counts (step E).
#[derive(Debug, Default, PartialEq)]
struct MergeCounts {
    found: usize,
    fixture: usize,
    dups: usize,
    seed: usize,
    totp: usize,
    pk: u64,
    bad: usize,
}

/// Step B's dup-a / dup-b as the web seed saved them (offline-web.mjs): the fixture's username and url, an empty password.
fn is_step_b_dup(it: &Item) -> bool {
    let url = match it.title.as_str() {
        "dup-a" => "https://dup.example/a",
        "dup-b" => "https://dup.example/b",
        _ => return false,
    };
    it.urls == [url]
        && it.fields.first().map(|f| f.value.as_str()) == Some("dup@example.com")
        && it.fields.get(1).map(|f| f.value.as_str()) == Some("")
        && it.totp.is_none()
        && it.passkeys.is_empty()
}

fn merge_counts<'a>(
    items: impl Iterator<Item = &'a Item>,
    manifest_items: &serde_json::Map<String, Value>,
) -> MergeCounts {
    let mut c = MergeCounts::default();
    for it in items {
        c.found += 1;
        if is_step_b_dup(it) {
            c.dups += 1;
        } else if it.title.starts_with("web-seed-") {
            c.seed += 1;
        } else if matches!(manifest_items.get(&it.title),
            Some(m) if it.title != "dup-a" && it.title != "dup-b"
                && m["sha256"] == item_hash(it).as_str()
                && m["has_totp"] == it.totp.is_some()
                && m["passkeys"].as_u64() == Some(it.passkeys.len() as u64))
        {
            c.fixture += 1;
            c.totp += it.totp.is_some() as usize;
            c.pk += it.passkeys.len() as u64;
        } else {
            c.bad += 1;
        }
    }
    c
}

/// Err when the merged vault is not: every non-dup fixture item, both dups with step B's values, step B's 3 other items.
fn merge_check(
    c: &MergeCounts,
    expect: usize,
    manifest_items: &serde_json::Map<String, Value>,
) -> Result<(), String> {
    let want_fixture = manifest_items.len() - 2;
    let want_totp = manifest_items
        .iter()
        .filter(|(k, v)| *k != "dup-a" && *k != "dup-b" && v["has_totp"] == true)
        .count();
    let want_pk: u64 = manifest_items
        .iter()
        .filter(|(k, _)| *k != "dup-a" && *k != "dup-b")
        .map(|(_, v)| v["passkeys"].as_u64().unwrap())
        .sum();
    if c.found != expect {
        return Err(format!("item count {} differs from {expect}", c.found));
    }
    if c.bad != 0 {
        return Err(format!(
            "{} items differ from the manifest or are not in it",
            c.bad
        ));
    }
    if c.fixture != want_fixture {
        return Err(format!("fixture items {}/{want_fixture}", c.fixture));
    }
    if c.dups != 2 {
        return Err(format!("dup-a/dup-b with step B's values {}/2", c.dups));
    }
    if c.seed != 3 {
        return Err(format!("step B's other items {}/3", c.seed));
    }
    if c.totp != want_totp {
        return Err(format!("totp {}/{want_totp}", c.totp));
    }
    if c.pk != want_pk {
        return Err(format!("passkeys {}/{want_pk}", c.pk));
    }
    Ok(())
}

#[test]
#[ignore]
fn verify_offline_account() {
    let api = api();
    let expect: usize = env("BB_VERIFY_EXPECT")
        .parse()
        .expect("BB_VERIFY_EXPECT is a number");
    let want_vault = env("BB_VERIFY_VAULT");
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(format!("{}/manifest.json", env("BB_OFFLINE_OUT"))).expect("manifest.json"),
    )
    .expect("manifest json");
    let items = manifest["items"].as_object().expect("manifest items");
    let att_files = manifest["attachment_files"]
        .as_object()
        .expect("attachment_files");
    let want_att: Vec<String> = std::env::var("BB_VERIFY_ATT_FILES")
        .unwrap_or_else(|_| "att-9m.bin".into())
        .split(',')
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    let att_hashes: HashSet<String> = want_att
        .iter()
        .map(|n| {
            att_files
                .get(n)
                .unwrap_or_else(|| panic!("{n} is not in the manifest"))["sha256"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(
        att_hashes.len(),
        want_att.len(),
        "duplicate files in BB_VERIFY_ATT_FILES"
    );
    let want_totp = items.values().filter(|v| v["has_totp"] == true).count();
    let want_pk: u64 = items
        .values()
        .map(|v| v["passkeys"].as_u64().unwrap())
        .sum();

    let mut auth = AuthSession::new(UreqDriver::new(format!("{api}/api"), ""));
    let out = block_on(auth.sign_in(&env("BB_VERIFY_EMAIL"), &env("BB_VERIFY_PASSWORD")))
        .unwrap_or_else(|e| panic!("sign-in failed: {e}"));
    assert!(
        matches!(out, SignInOutcome::SignedIn),
        "second factor needed"
    );
    auth.unlock_with_recovery_phrase(&env("BB_VERIFY_PHRASE"))
        .unwrap_or_else(|e| panic!("unlock failed: {e}"));
    let token = auth.session_token().expect("session token").to_string();
    let mut client = SyncClient::new(
        HttpTransport(UreqDriver::new(format!("{api}/api"), token)),
        MemoryCache::new(),
        MergePolicy::LastWriterWins,
    );

    let vaults = block_on(client.list_vaults(auth.pass_root().unwrap())).expect("list vaults");
    let (mut found, mut matched, mut totp, mut pk) = (0usize, 0usize, 0usize, 0u64);
    let (mut att_total, mut att_found) = (0usize, HashSet::new());
    let merge = std::env::var("BB_VERIFY_MODE").as_deref() == Ok("merge");
    let mut all: Vec<Item> = Vec::new();
    let mut bad = 0usize;
    let mut extra = 0usize;
    // Several vaults of one name can share an account (the separate vault of a "Keep separate" and the web's Personal): of the
    // vaults with the wanted name, read the ones holding exactly BB_VERIFY_EXPECT items; none of those -> all of that name (the count assert then fails).
    let named: Vec<_> = vaults
        .iter()
        .filter(|v| want_vault == "*" || v.name == want_vault)
        .collect();
    let mut counts = Vec::new();
    for v in &named {
        block_on(client.pull(&v.id)).expect("pull");
        counts.push(client.cache().list_items(&v.id).expect("list items").len());
    }
    let picked: Vec<_> = named
        .iter()
        .zip(&counts)
        .filter(|(_, n)| **n == expect)
        .map(|(v, _)| *v)
        .collect();
    let picked = if picked.is_empty() { named } else { picked };
    for v in picked {
        for (item_id, c) in client.cache().list_items(&v.id).expect("list items") {
            found += 1;
            let it = &c.item;
            if merge {
                all.push(it.clone());
            } else {
                if it.title.starts_with("web-seed-") {
                    extra += 1; // items the web seed (offline-web.mjs seed) adds to Personal: not in the manifest, counted apart
                    continue;
                }
                match items.get(&it.title) {
                    Some(m)
                        if m["sha256"] == item_hash(it).as_str()
                            && m["has_totp"] == it.totp.is_some()
                            && m["passkeys"].as_u64() == Some(it.passkeys.len() as u64) =>
                    {
                        matched += 1;
                        totp += it.totp.is_some() as usize;
                        pk += it.passkeys.len() as u64;
                    }
                    _ => bad += 1,
                }
            }
            for a in &it.attachments {
                att_total += 1;
                match block_on(attach_download(&auth, &mut client, &v.id, &item_id, &a.id)) {
                    Ok(bytes) if att_hashes.contains(&sha(&bytes)) => {
                        att_found.insert(sha(&bytes));
                    }
                    _ => {}
                }
            }
        }
    }
    let (att_ok, att_want) = (att_found.len(), att_hashes.len());
    if merge {
        let c = merge_counts(all.iter(), items);
        println!(
            "items {}/{expect} merge fixture {}/{} dups {}/2 seed {}/3 totp {}/{} passkeys {}/{} attachments {att_ok}/{att_want}",
            c.found,
            c.fixture,
            items.len() - 2,
            c.dups,
            c.seed,
            c.totp,
            want_totp,
            c.pk,
            want_pk
        );
        if let Err(e) = merge_check(&c, expect, items) {
            panic!("merge check: {e}");
        }
        assert_eq!(
            att_ok, att_want,
            "expected attachments missing or their bytes differ"
        );
        assert_eq!(
            att_total, att_want,
            "the account holds other attachments than expected"
        );
        return;
    }
    println!(
        "items {matched}/{} totp {totp}/{want_totp} passkeys {pk}/{want_pk} attachments {att_ok}/{att_want}",
        expect - extra
    );
    println!("extra {extra} web-seed items (not in the manifest)");
    assert_eq!(found, expect, "item count differs from BB_VERIFY_EXPECT");
    assert_eq!(
        bad, 0,
        "{bad} items differ from the manifest or are not in it"
    );
    assert_eq!(matched + extra, expect);
    assert_eq!(totp, want_totp, "totp count");
    assert_eq!(pk, want_pk, "passkey count");
    assert_eq!(
        att_ok, att_want,
        "expected attachments missing or their bytes differ"
    );
    assert_eq!(
        att_total, att_want,
        "the account holds other attachments than expected"
    );
}

// --- the merge mode's own tests, on a synthetic vault (no account, no network): `cargo test -p beebeeb-pass-e2e --test offline_verify`

use beebeeb_pass::model::ItemType;

fn login(title: &str, user: &str, pw: &str, url: &str) -> Item {
    let mut it = Item::from_template(ItemType::Login, title, 1_700_000_000_000);
    it.fields[0].value = user.into();
    it.fields[1].value = pw.into();
    it.urls = vec![url.into()];
    it
}

/// A synthetic fixture: 6 plain items (one with TOTP) + dup-a + dup-b, and the manifest of it.
fn synthetic() -> (Vec<Item>, serde_json::Map<String, Value>) {
    let mut fixture: Vec<Item> = (1..=6)
        .map(|i| {
            login(
                &format!("login-{i:03}"),
                &format!("u{i}@example.com"),
                &format!("pw-{i}"),
                &format!("https://x{i}.example"),
            )
        })
        .collect();
    fixture[0].totp = Some("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into());
    for (t, u) in [
        ("dup-a", "https://dup.example/a"),
        ("dup-b", "https://dup.example/b"),
    ] {
        fixture.push(login(t, "dup@example.com", "dup-password-1", u));
    }
    let manifest = fixture
        .iter()
        .map(|it| {
            (
                it.title.clone(),
                serde_json::json!({"sha256": item_hash(it), "has_totp": it.totp.is_some(), "passkeys": it.passkeys.len()}),
            )
        })
        .collect();
    (fixture, manifest)
}

/// The vault after step E: the fixture, but dup-a/dup-b as step B saved them (Keep newer), plus step B's 3 other items.
fn merged_vault(fixture: &[Item]) -> Vec<Item> {
    let mut v: Vec<Item> = fixture
        .iter()
        .filter(|i| !i.title.starts_with("dup-"))
        .cloned()
        .collect();
    v.push(login(
        "dup-a",
        "dup@example.com",
        "",
        "https://dup.example/a",
    ));
    v.push(login(
        "dup-b",
        "dup@example.com",
        "",
        "https://dup.example/b",
    ));
    for n in 1..=3 {
        v.push(login(
            &format!("web-seed-x-{n}"),
            "s@example.com",
            "",
            &format!("https://web-seed-{n}.example/login"),
        ));
    }
    v
}

#[test]
fn merge_mode_passes_on_a_merged_vault() {
    let (fixture, manifest) = synthetic();
    let v = merged_vault(&fixture);
    let c = merge_counts(v.iter(), &manifest);
    assert_eq!(
        (c.found, c.fixture, c.dups, c.seed, c.bad),
        (11, 6, 2, 3, 0)
    );
    merge_check(&c, 11, &manifest).expect("a merged vault passes");
}

#[test]
fn merge_mode_fails_when_one_item_is_missing() {
    let (fixture, manifest) = synthetic();
    for drop in ["login-003", "dup-b", "web-seed-x-2"] {
        let mut v = merged_vault(&fixture);
        v.retain(|i| i.title != drop);
        let c = merge_counts(v.iter(), &manifest);
        assert!(
            merge_check(&c, 11, &manifest).is_err(),
            "missing {drop} must fail"
        );
    }
}

#[test]
fn merge_mode_fails_on_the_wrong_dup_or_a_changed_item() {
    let (fixture, manifest) = synthetic();
    // the fixture's dup-a (Keep newer did not keep step B's) must fail
    let mut v = merged_vault(&fixture);
    v.retain(|i| i.title != "dup-a");
    v.push(fixture.iter().find(|i| i.title == "dup-a").unwrap().clone());
    assert!(merge_check(&merge_counts(v.iter(), &manifest), 11, &manifest).is_err());
    // a fixture item with another password must fail
    let mut v = merged_vault(&fixture);
    v[1].fields[1].value = "changed".into();
    assert!(merge_check(&merge_counts(v.iter(), &manifest), 11, &manifest).is_err());
}
