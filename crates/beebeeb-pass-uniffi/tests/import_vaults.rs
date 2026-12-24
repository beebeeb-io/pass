//! Proton Pass vaults kept as Beebeeb vaults (`import_commit_into_vaults`), on an offline session. An import
//! must never lose items or land in a vault someone shared with the account. All data here is synthetic.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use beebeeb_pass_uniffi::*;
use serde_json::{Value, json};

const FIXTURE: &[u8] =
    include_bytes!("../../beebeeb-pass-import/tests/fixtures/proton-3-vaults.json");
const PASSWORD: &str = "correct horse battery staple";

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

/// A fresh offline vault set (it holds one owned vault, "Personal"): the session, its storage, that vault's id.
fn session() -> (Arc<PassSession>, Arc<Mem>, String) {
    let mem = Arc::new(Mem::default());
    let s = PassSession::local_create(mem.clone(), Arc::new(NoNet), PASSWORD.into(), 1).unwrap();
    let personal = vault_named(&s, "Personal").expect("default vault");
    (s, mem, personal)
}

fn vaults(s: &PassSession) -> Vec<Value> {
    let v: Value = serde_json::from_str(&s.list_vaults().unwrap()).unwrap();
    v.as_array().unwrap().clone()
}

fn vault_named(s: &PassSession, name: &str) -> Option<String> {
    vaults(s)
        .into_iter()
        .find(|v| v["name"] == name)
        .map(|v| v["id"].as_str().unwrap().to_string())
}

/// Live (not deleted) items of a vault.
fn items(s: &PassSession, vid: &str) -> Vec<Value> {
    let pulled: Value = serde_json::from_str(&s.pull_items(vid.into(), 0).unwrap()).unwrap();
    pulled["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| !i["deleted"].as_bool().unwrap_or(false))
        .cloned()
        .collect()
}

fn tags(row: &Value) -> Vec<String> {
    row["item"]["tags"]
        .as_array()
        .map(|a| a.iter().map(|t| t.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

fn commit(s: &PassSession, fallback: &str, update: bool) -> ImportVaultsOutcome {
    s.import_commit_into_vaults(
        fallback.into(),
        "proton-json".into(),
        FIXTURE.to_vec(),
        None,
        update,
    )
    .unwrap()
}

fn result<'a>(out: &'a ImportVaultsOutcome, name: &str) -> &'a ImportVaultResult {
    out.vaults
        .iter()
        .find(|v| v.name.trim().eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no result for {name}: {out:?}"))
}

/// Makes the vault look shared with this account (role editor) in the offline store, then reopens.
fn share_with_me(mem: &Arc<Mem>, vid: &str) -> Arc<PassSession> {
    {
        let mut m = mem.0.lock().unwrap();
        let mut store: Value =
            serde_json::from_slice(m.get("store.json").expect("store file")).unwrap();
        let mut hit = false;
        for v in store["vaults"].as_array_mut().unwrap() {
            if v["row"]["id"] == vid {
                v["row"]["role"] = json!("editor");
                hit = true;
            }
        }
        assert!(hit, "vault {vid} not in the store");
        m.insert("store.json".into(), serde_json::to_vec(&store).unwrap());
    }
    PassSession::local_open_password(mem.clone(), Arc::new(NoNet), PASSWORD.into()).unwrap()
}

#[test]
fn preview_lists_the_three_source_vaults() {
    let p = import_preview("proton-json".into(), FIXTURE.to_vec(), None).unwrap();
    let mut got: Vec<(String, u64)> = p.vaults.iter().map(|v| (v.name.clone(), v.items)).collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("Family".to_string(), 2),
            ("Personal".to_string(), 4),
            ("Work".to_string(), 3)
        ]
    );
    assert_eq!(p.vaults.iter().map(|v| v.items).sum::<u64>(), p.total);
    // Sources without vaults list none.
    let csv = b"name,url,username,password\nSite,https://a.example.test,u,p\n".to_vec();
    assert!(
        import_preview("chrome-csv".into(), csv, None)
            .unwrap()
            .vaults
            .is_empty()
    );
}

#[test]
fn three_source_vaults_become_three_vaults_and_nothing_is_lost() {
    let (s, _mem, personal) = session();
    let preview = import_preview("proton-json".into(), FIXTURE.to_vec(), None).unwrap();
    let out = commit(&s, &personal, false);
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    assert_eq!(out.vaults.len(), 3, "{out:?}");
    for (name, n) in [("Personal", 4), ("Work", 3), ("Family", 2)] {
        let r = result(&out, name);
        assert_eq!(r.imported, n, "{name}");
        assert_eq!(
            items(&s, &r.vault_id).len() as u64,
            n,
            "{name} holds its items"
        );
    }
    // "Personal" already existed and is owned: reused. The other two are new.
    assert_eq!(result(&out, "Personal").vault_id, personal);
    assert!(!result(&out, "Personal").created);
    assert!(result(&out, "Work").created && result(&out, "Family").created);
    assert_eq!(
        out.vaults.iter().map(|v| v.imported).sum::<u64>(),
        preview.total
    );
    let listed = vaults(&s);
    assert_eq!(listed.len(), 3);
    for v in &listed {
        let c = v["color"].as_str().unwrap();
        if v["name"] != "Personal" {
            assert!(c.starts_with("vault-"), "new vault colour {c}");
        }
    }
    let colors: Vec<&str> = listed
        .iter()
        .filter(|v| v["name"] != "Personal")
        .map(|v| v["color"].as_str().unwrap())
        .collect();
    assert_ne!(colors[0], colors[1], "each new vault gets the next colour");
}

#[test]
fn an_owned_vault_with_the_same_name_is_reused() {
    let (s, _mem, personal) = session();
    let work = s
        .create_vault_with_color("  work ".into(), "".into(), "vault-3".into())
        .unwrap()
        .id;
    let out = commit(&s, &personal, false);
    let r = result(&out, "Work");
    assert_eq!(r.vault_id, work);
    assert!(!r.created);
    assert_eq!(items(&s, &work).len(), 3);
    assert_eq!(vaults(&s).len(), 3, "only Family was created");
}

#[test]
fn a_shared_vault_with_the_same_name_is_never_written() {
    let (s, mem, _) = session();
    let work = s
        .create_vault_with_color("Work".into(), "".into(), "vault-2".into())
        .unwrap()
        .id;
    drop(s);
    let s = share_with_me(&mem, &work);
    let personal = vault_named(&s, "Personal").unwrap();
    let shared = vaults(&s)
        .into_iter()
        .find(|v| v["id"] == work.as_str())
        .unwrap();
    assert_eq!(shared["role"], "editor");

    let out = commit(&s, &personal, false);
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    let r = result(&out, "Work");
    assert_ne!(r.vault_id, work, "the shared vault was picked");
    assert!(r.created);
    assert_eq!(items(&s, &work).len(), 0, "the shared vault was written");
    assert_eq!(items(&s, &r.vault_id).len(), 3);
    assert_eq!(out.vaults.iter().map(|v| v.imported).sum::<u64>(), 9);
}

#[test]
fn a_second_run_with_update_matching_adds_nothing() {
    let (s, _mem, personal) = session();
    let first = commit(&s, &personal, true);
    assert_eq!(first.vaults.iter().map(|v| v.imported).sum::<u64>(), 9);
    let second = commit(&s, &personal, true);
    assert!(second.failed.is_empty(), "{:?}", second.failed);
    assert_eq!(second.vaults.len(), 3);
    for (name, n) in [("Personal", 4), ("Work", 3), ("Family", 2)] {
        let r = result(&second, name);
        assert!(!r.created, "{name} was created again");
        assert_eq!((r.imported, r.updated, r.unchanged), (0, 0, n), "{name}");
        assert_eq!(r.vault_id, result(&first, name).vault_id);
        assert_eq!(items(&s, &r.vault_id).len() as u64, n);
    }
    assert_eq!(vaults(&s).len(), 3);
}

#[test]
fn the_vault_tag_goes_and_other_tags_stay() {
    let (s, _mem, personal) = session();
    let out = commit(&s, &personal, true);
    for r in &out.vaults {
        for row in items(&s, &r.vault_id) {
            assert!(
                !tags(&row).iter().any(|t| t.eq_ignore_ascii_case(&r.name)),
                "{} still carries its vault tag: {:?}",
                r.name,
                tags(&row)
            );
        }
    }
    // A tag the user adds survives a re-import, which still adds no vault tag.
    let work = result(&out, "Work").vault_id.clone();
    let row = items(&s, &work).into_iter().next().unwrap();
    let (id, rev) = (
        row["id"].as_str().unwrap().to_string(),
        row["revision"].as_u64().unwrap(),
    );
    let mut item = row["item"].clone();
    item["tags"] = json!(["keep"]);
    s.save_item(work.clone(), id.clone(), item.to_string(), rev)
        .unwrap();
    let again = commit(&s, &personal, true);
    assert_eq!(result(&again, "Work").imported, 0);
    let row = items(&s, &work)
        .into_iter()
        .find(|r| r["id"] == id.as_str())
        .unwrap();
    assert_eq!(tags(&row), vec!["keep".to_string()]);
}

#[test]
fn items_outside_a_source_vault_go_to_the_fallback() {
    let (s, _mem, personal) = session();
    let csv = b"type,name,url,email,username,password,note,totp,createTime,modifyTime,vault\n\
login,In work,https://a.example.test,,u1,p1,,,,,Work\n\
login,Loose,https://b.example.test,,u2,p2,,,,,\n"
        .to_vec();
    let out = s
        .import_commit_into_vaults(personal.clone(), "proton-csv".into(), csv, None, false)
        .unwrap();
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    assert_eq!(result(&out, "Work").imported, 1);
    let fb = out.vaults.iter().find(|v| v.vault_id == personal).unwrap();
    assert_eq!((fb.imported, fb.created), (1, false));
    assert_eq!(items(&s, &personal).len(), 1);
}

#[test]
fn the_single_vault_commit_is_unchanged() {
    let (s, _mem, personal) = session();
    let out = s
        .import_commit_mode(
            personal.clone(),
            "proton-json".into(),
            FIXTURE.to_vec(),
            None,
            false,
        )
        .unwrap();
    assert_eq!((out.imported, out.failed.len()), (9, 0));
    assert_eq!(vaults(&s).len(), 1, "no vault was created");
    let rows = items(&s, &personal);
    assert_eq!(rows.len(), 9);
    for (name, n) in [("Personal", 4), ("Work", 3), ("Family", 2)] {
        let tagged = rows
            .iter()
            .filter(|r| tags(r) == vec![name.to_string()])
            .count();
        assert_eq!(tagged, n, "{name} tag kept");
    }
}

/// TestFlight 2064: an earlier build imported the Proton file into one vault; the same file again with
/// "keep vaults" and "Update matching items" on added every item a second time into new named vaults.
#[test]
fn a_keep_vaults_reimport_updates_an_earlier_single_vault_import_in_place() {
    let (s, _mem, personal) = session();
    let first = s
        .import_commit_mode(
            personal.clone(),
            "proton-json".into(),
            FIXTURE.to_vec(),
            None,
            false,
        )
        .unwrap();
    assert_eq!(first.imported, 9);
    let plan = s
        .import_plan_into_vaults(
            personal.clone(),
            "proton-json".into(),
            FIXTURE.to_vec(),
            None,
        )
        .unwrap();
    assert_eq!((plan.existing, plan.added), (9, 0), "{plan:?}");
    assert_eq!(plan.updated + plan.unchanged, 9);

    let again = commit(&s, &personal, true);
    assert!(again.failed.is_empty(), "{:?}", again.failed);
    assert_eq!(
        again.vaults.iter().map(|v| v.imported).sum::<u64>(),
        0,
        "{again:?}"
    );
    assert_eq!(
        again
            .vaults
            .iter()
            .map(|v| v.updated + v.unchanged)
            .sum::<u64>(),
        9
    );
    assert_eq!(again.duplicates_found, 0);
    assert!(
        again
            .vaults
            .iter()
            .all(|v| !v.created && v.vault_id == personal)
    );
    assert_eq!(vaults(&s).len(), 1, "no empty vault was made");
    assert_eq!(items(&s, &personal).len(), 9);
    // And once more: nothing changes.
    let third = commit(&s, &personal, true);
    assert_eq!(
        third
            .vaults
            .iter()
            .map(|v| (v.imported, v.updated))
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)),
        (0, 0)
    );
    assert_eq!(items(&s, &personal).len(), 9);
}

#[test]
fn a_single_vault_reimport_finds_the_items_in_their_kept_vaults() {
    let (s, _mem, personal) = session();
    let first = commit(&s, &personal, true);
    assert_eq!(first.vaults.iter().map(|v| v.imported).sum::<u64>(), 9);
    let again = s
        .import_commit_mode(
            personal.clone(),
            "proton-json".into(),
            FIXTURE.to_vec(),
            None,
            true,
        )
        .unwrap();
    assert!(again.failed.is_empty(), "{:?}", again.failed);
    assert_eq!(again.imported, 0);
    assert_eq!(again.updated + again.unchanged, 9);
    let total: usize = first
        .vaults
        .iter()
        .map(|v| items(&s, &v.vault_id).len())
        .sum();
    assert_eq!(total, 9);
    assert_eq!(items(&s, &personal).len(), 4);
}

#[test]
fn erase_deletes_every_item_of_the_scope_and_keeps_the_vaults() {
    let (s, _mem, personal) = session();
    let out = commit(&s, &personal, false);
    let work = result(&out, "Work").vault_id.clone();
    let scan = s.erase_scan(None).unwrap();
    assert_eq!((scan.items, scan.vaults, scan.synced), (9, 3, false));
    assert_eq!(s.erase_scan(Some(work.clone())).unwrap().items, 3);

    let one = s
        .erase_items(Some(work.clone()), Arc::new(Count::default()))
        .unwrap();
    assert_eq!(
        (one.deleted, one.failed.len(), one.pending.len()),
        (3, 0, 0)
    );
    assert!(items(&s, &work).is_empty());
    assert_eq!(items(&s, &personal).len(), 4, "another vault is untouched");

    let log = Arc::new(Count::default());
    let all = s.erase_items(None, log.clone()).unwrap();
    assert_eq!(
        (all.deleted, all.failed.len(), all.pending.len()),
        (6, 0, 0)
    );
    assert_eq!(log.0.lock().unwrap().last(), Some(&(6, 6)));
    for v in vaults(&s) {
        assert!(items(&s, v["id"].as_str().unwrap()).is_empty());
    }
    assert_eq!(vaults(&s).len(), 3, "the vaults stay");
    assert_eq!(s.erase_scan(None).unwrap().items, 0);
    // A re-import after the erase adds everything again.
    let back = commit(&s, &personal, true);
    assert_eq!(back.vaults.iter().map(|v| v.imported).sum::<u64>(), 9);
}

#[test]
fn erase_never_touches_a_vault_shared_with_the_account() {
    let (s, mem, personal) = session();
    let work = s
        .create_vault_with_color("Work".into(), "".into(), "vault-2".into())
        .unwrap()
        .id;
    s.import_commit_mode(
        work.clone(),
        "proton-json".into(),
        FIXTURE.to_vec(),
        None,
        false,
    )
    .unwrap();
    s.import_commit_mode(
        personal,
        "proton-json".into(),
        FIXTURE.to_vec(),
        None,
        false,
    )
    .unwrap();
    drop(s);
    let s = share_with_me(&mem, &work);
    assert!(
        s.erase_items(Some(work.clone()), Arc::new(Count::default()))
            .is_err()
    );
    let all = s.erase_items(None, Arc::new(Count::default())).unwrap();
    assert_eq!(all.deleted, 9);
    assert_eq!(
        items(&s, &work).len(),
        9,
        "the shared vault keeps its items"
    );
}

#[derive(Default)]
struct Count(Mutex<Vec<(u64, u64)>>);

impl ImportProgress for Count {
    fn on_progress(&self, done: u64, total: u64, _: u64) {
        self.0.lock().unwrap().push((done, total));
    }
}
