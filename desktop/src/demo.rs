//! Screenshot states for design checks (debug builds only): `BEEBEEB_PASS_DEMO=<name>` opens the window straight
//! on one screen with sample data and no network. Nothing here is compiled into a release build.

use beebeeb_pass::access::{PassAccess, PassState};
use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use uuid::Uuid;

use crate::app::{Done, Screen, State};
use crate::flow::{Fail, Opened};
use crate::hello;
use crate::keybag::{KeyError, Keybag};
use crate::store::OpenVault;
use beebeeb_core::kdf::MasterKey;

fn field(name: &str, kind: FieldKind, value: &str) -> Field {
    Field {
        id: Uuid::new_v4().to_string(),
        name: name.into(),
        kind,
        value: value.into(),
        requestable: false,
    }
}

fn sample() -> OpenVault {
    let mut crm = Item::new(ItemType::Login, "Northwind CRM", 1);
    crm.fields = vec![
        field("Username", FieldKind::Text, "anna@northwind.studio"),
        field("Password", FieldKind::Hidden, "correct-horse-battery"),
        field("Website", FieldKind::Url, "crm.northwind.studio"),
    ];
    crm.totp = Some("otpauth://totp/Northwind?secret=JBSWY3DPEHPK3PXP".into());
    crm.notes = "Ask Mara for the staging seat. Rotate in March.".into();
    let mut billing = Item::new(ItemType::Login, "Billing portal", 1);
    billing.fields = vec![
        field("Username", FieldKind::Text, "anna@northwind.studio"),
        field("Password", FieldKind::Hidden, "x9-yellow-bee"),
    ];
    let mut card = Item::new(ItemType::Card, "Studio card", 1);
    card.fields = vec![field("Number", FieldKind::Hidden, "4242 4242 4242 4242")];
    let mut note = Item::new(ItemType::Note, "Office network", 1);
    note.notes = "SSID northwind-staff. Router in the closet.".into();
    let items = [crm, billing, card, note]
        .into_iter()
        .map(|i| (Uuid::new_v4(), i))
        .collect();
    OpenVault::new("Personal".into(), Uuid::new_v4(), items, true)
}

/// The offline state of an ended plan: reads work for an hour, nothing syncs, and the open vault is an offline copy.
fn plan_offline(s: &mut State) {
    if let Some(o) = s.open.as_mut() {
        o.online = false;
    }
    s.wire.set_access(Some(PassAccess {
        state: PassState::Offline,
        sync_ends_at: Some("2027-02-19T10:00:00Z".into()),
    }));
}

/// Apply the named screen to a fresh state. Unknown names leave it alone.
pub fn apply(s: &mut State, name: &str) {
    let vault = |s: &mut State| {
        s.open = Some(sample());
        s.screen = Screen::Vault;
        s.pick(0);
    };
    match name {
        n if n.starts_with("link-") => s.demo_link(n),
        n if n.starts_with("acct-") => crate::app::account::demo(s, &n[5..], sample()),
        "welcome" => s.screen = Screen::Welcome,
        "signin" => s.screen = Screen::SignIn,
        "signin-bad" => {
            s.screen = Screen::SignIn;
            s.email.text = "anna@northwind.studio".into();
            s.problem = Some("That email or password isn't right.");
        }
        "2fa" => s.screen = Screen::SecondFactor,
        "recovery" => s.screen = Screen::Recovery,
        "not-enabled" => {
            s.email.text = "anna@northwind.studio".into();
            s.screen = Screen::NotEnabled;
        }
        "locked" => s.screen = Screen::Locked,
        // the platform unlock (Hello / Touch ID) without a server: enrolling asks Hello for a credential and seals a throwaway key under
        // it; the vault opens on a sample. "Lock now", then the unlock button asks again.
        "hello" => {
            hello::DEMO_CREDENTIAL.store(true, std::sync::atomic::Ordering::Relaxed);
            s.demo_hello = true;
            s.hello_ok = true;
            // Never touch the real data folder or the keybag already loaded from it.
            let dir =
                std::env::temp_dir().join(format!("beebeeb-pass-demo-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            s.dir = dir.clone();
            s.keybag = None;
            s.spawn(move || Done::Opened(enroll_hello(&dir)));
        }
        "vault" => vault(s),
        "vault-revealed" => {
            vault(s);
            s.revealed
                .insert(s.open.as_ref().unwrap().items[0].1.fields[1].id.clone());
        }
        "vault-empty" => {
            vault(s);
            s.open.as_mut().unwrap().items.clear();
            s.selected = None;
        }
        "vault-offline" => {
            vault(s);
            let o = s.open.as_mut().unwrap();
            o.online = false;
            // A real last sync (12 min ago), not 0, so the banner reads "Last synced 12 min ago".
            o.last_synced = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64)
                .saturating_sub(12 * 60_000);
            s.note = Some("Offline copy from your last sync.".into());
        }
        "vault-confirm-delete" => {
            vault(s);
            s.delete_item();
        }
        "edit" => {
            vault(s);
            s.edit_item();
        }
        "new" => {
            vault(s);
            s.new_item();
        }
        "generator" => {
            vault(s);
            s.open_generator();
        }
        "import" => {
            vault(s);
            s.open_import();
        }
        // Emergency, travel and health (PM-24..26): sample data in the state, no network and no job.
        "emergency" | "emergency-request" | "emergency-contact" | "emergency-released" => {
            vault(s);
            let ms = |d: i64| 1_793_609_400_000 + d * 86_400_000;
            let g = |id: &str, email: &str, status: &str, req: Option<i64>| {
                beebeeb_pass::emergency::Grant {
                    id: id.into(),
                    email: email.into(),
                    mine: true,
                    wait_days: 7,
                    status: status.into(),
                    requested_at: req,
                    wait_started_at: None,
                    release_at: None,
                    mail_pending: false,
                    codes: Some(false),
                    travel: false,
                }
            };
            s.emergency.grants = vec![
                g("g1", "mara.jansen@northwind.studio", "active", None),
                g("g2", "jonas.meier@northwind.studio", "invited", None),
            ];
            if name == "emergency-request" {
                s.emergency.grants[0].status = "requested".into();
                s.emergency.grants[0].requested_at =
                    Some(crate::app::now_ms() - ms(0) % 86_400_000 - 2 * 86_400_000);
                s.emergency.mode = crate::app::emergency::Mode::Request("g1".into());
            }
            if name == "emergency-contact" || name == "emergency-released" {
                if name == "emergency-released" {
                    s.emergency.grants[0].status = "released".into();
                    s.emergency.grants[0].codes = Some(true);
                }
                s.emergency.mode = crate::app::emergency::Mode::Contact("g1".into());
            }
            s.emergency.loaded = true;
            s.screen = Screen::Emergency;
        }
        "health" | "health-reused" => {
            vault(s);
            let items = &s.open.as_ref().unwrap().items;
            let vid = s.open.as_ref().unwrap().vault_id;
            let flag = |i: usize| beebeeb_pass::health::Flag {
                vault_id: vid,
                item_id: items[i].0,
            };
            s.health.report = Some(beebeeb_pass::health::HealthReport {
                weak: vec![flag(1)],
                reused: vec![vec![flag(0), flag(1)]],
                ..Default::default()
            });
            s.health.total = items.len();
            s.health.at_ms = crate::app::now_ms();
            if name == "health-reused" {
                s.health.detail = Some(crate::flow::health::Kind::Reused);
            }
            s.screen = Screen::Health;
        }
        "travel-on" => {
            vault(s);
            let v = s.open.as_ref().unwrap().vault_id;
            s.travel.vaults = vec![
                (v, "Personal".into(), beebeeb_pass::api::Role::Owner),
                (
                    Uuid::new_v4(),
                    "Studio team".into(),
                    beebeeb_pass::api::Role::Owner,
                ),
                (
                    Uuid::new_v4(),
                    "Northwind Studio".into(),
                    beebeeb_pass::api::Role::Owner,
                ),
            ];
            s.travel.safe.insert(v);
            s.travel.on = true;
            s.travel.loaded = true;
            s.screen = Screen::Travel;
        }
        "quick" => {
            vault(s);
            s.quick = true;
        }
        // A plan that has ended (PM-X01..X06): the access is set directly, no network and no job.
        "plan-read-only" => {
            vault(s);
            s.wire.set_access(Some(PassAccess {
                state: PassState::ReadOnly,
                sync_ends_at: Some("2027-02-19T10:00:00Z".into()),
            }));
        }
        "plan-offline" => {
            vault(s);
            plan_offline(s);
        }
        "plan-offline-menu" => {
            vault(s);
            plan_offline(s);
            s.plan_menu();
        }
        "plan-refused" => {
            vault(s);
            s.edit_item();
            s.wire.set_access(Some(PassAccess {
                state: PassState::ReadOnly,
                sync_ends_at: Some("2027-02-19T10:00:00Z".into()),
            }));
            s.problem = Some(crate::app::SAVE_REFUSED);
        }
        "plan-no-copy" => {
            s.open = Some(OpenVault::nothing());
            s.screen = Screen::Vault;
            s.selected = None;
            s.wire.set_access(Some(PassAccess {
                state: PassState::Offline,
                sync_ends_at: Some("2027-02-19T10:00:00Z".into()),
            }));
        }
        "plan-export-missing" => {
            vault(s);
            plan_offline(s);
            s.open_export();
            s.data.export_kind = crate::app::ExportKind::Encrypted;
            s.data.missing = vec!["Lease.pdf".into(), "Floorplan.png".into()];
        }
        "plan-sign-out" => {
            vault(s);
            plan_offline(s);
            s.ask(crate::app::account::Confirm::ThisApp);
        }
        _ => {}
    }
}

/// Debug trail next to the demo keybag, so a screenshot run can tell a refused prompt from a bug.
fn note(dir: &std::path::Path, line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("hello-demo.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}

const DEMO_MASTER: [u8; 32] = [42u8; 32];

fn enroll_hello(dir: &std::path::Path) -> Result<Opened, Fail> {
    let secret = hello::secret(true)
        .inspect_err(|e| note(dir, &format!("enroll: {e:?} {}", hello::detail())))
        .map_err(Fail::Hello)?;
    note(dir, "enroll: Hello gave a secret");
    let bag = Keybag::create(
        "http://127.0.0.1:1/api",
        "demo@beebeeb.io",
        &MasterKey::from_bytes(DEMO_MASTER),
        "demo-token",
        "demo-password-for-the-hello-run",
        Some(&secret),
    )
    .inspect_err(|e| note(dir, &format!("keybag: {e:?}")))
    .map_err(|_| Fail::Failed)?;
    bag.save(dir)
        .inspect_err(|e| note(dir, &format!("save: {e}")))
        .map_err(|_| Fail::Disk)?;
    Ok(Opened {
        vault: sample(),
        keybag: Some(bag),
        note: Some(crate::flow::interned(format!(
            "{} enrolled (demo).",
            crate::platform::unlock_name()
        ))),
    })
}

/// The Hello half of an unlock: the credential signs, the keybag opens. No network.
pub fn unlock_hello(dir: &std::path::Path, bag: &Keybag) -> Result<Opened, Fail> {
    let secret = hello::secret(false)
        .inspect_err(|e| note(dir, &format!("unlock: {e:?} {}", hello::detail())))
        .map_err(Fail::Hello)?;
    note(dir, "unlock: Hello gave a secret");
    bag.open_hello(&secret).map_err(|e| {
        if e == KeyError::Wrong {
            Fail::WrongPassword
        } else {
            Fail::Failed
        }
    })?;
    Ok(Opened {
        vault: sample(),
        keybag: None,
        note: Some(crate::flow::interned(format!(
            "Unlocked with {} (demo).",
            crate::platform::unlock_name()
        ))),
    })
}
