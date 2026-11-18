//! Screenshot states for design checks (debug builds only): `BEEBEEB_PASS_DEMO=<name>` opens the window straight
//! on one screen with sample data and no network. Nothing here is compiled into a release build.

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use uuid::Uuid;

use crate::app::{Done, Screen, State};
use crate::flow::{Fail, Opened};
use crate::hello;
use crate::keybag::{Keybag, KeyError};
use beebeeb_core::kdf::MasterKey;
use crate::store::OpenVault;

fn field(name: &str, kind: FieldKind, value: &str) -> Field {
    Field { id: Uuid::new_v4().to_string(), name: name.into(), kind, value: value.into(), requestable: false }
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
    billing.fields = vec![field("Username", FieldKind::Text, "anna@northwind.studio"), field("Password", FieldKind::Hidden, "x9-yellow-bee")];
    let mut card = Item::new(ItemType::Card, "Studio card", 1);
    card.fields = vec![field("Number", FieldKind::Hidden, "4242 4242 4242 4242")];
    let mut note = Item::new(ItemType::Note, "Office network", 1);
    note.notes = "SSID northwind-staff. Router in the closet.".into();
    let items = [crm, billing, card, note].into_iter().map(|i| (Uuid::new_v4(), i)).collect();
    OpenVault::new("Personal".into(), Uuid::new_v4(), items, true)
}

/// Apply the named screen to a fresh state. Unknown names leave it alone.
pub fn apply(s: &mut State, name: &str) {
    let vault = |s: &mut State| {
        s.open = Some(sample());
        s.screen = Screen::Vault;
        s.pick(0);
    };
    match name {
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
        "locked" => s.screen = Screen::Locked,
        // Windows Hello without a server: enrolling asks Hello for a credential and seals a throwaway key under
        // it; the vault opens on a sample. "Lock now", then "Unlock with Windows Hello" asks Hello again.
        "hello" => {
            hello::DEMO_CREDENTIAL.store(true, std::sync::atomic::Ordering::Relaxed);
            s.demo_hello = true;
            s.hello_ok = true;
            // Never touch the real data folder or the keybag already loaded from it.
            let dir = std::env::temp_dir().join(format!("beebeeb-pass-demo-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            s.dir = dir.clone();
            s.keybag = None;
            s.spawn(move || Done::Opened(enroll_hello(&dir)));
        }
        "vault" => vault(s),
        "vault-revealed" => {
            vault(s);
            s.revealed.insert(s.open.as_ref().unwrap().items[0].1.fields[1].id.clone());
        }
        "vault-empty" => {
            vault(s);
            s.open.as_mut().unwrap().items.clear();
            s.selected = None;
        }
        "vault-offline" => {
            vault(s);
            s.open.as_mut().unwrap().online = false;
            s.note = Some("Offline copy from your last sync.".into());
        }
        "vault-confirm-delete" => {
            vault(s);
            s.confirm_delete = true;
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
        "quick" => {
            vault(s);
            s.quick = true;
        }
        _ => {}
    }
}

/// Debug trail next to the demo keybag, so a screenshot run can tell a refused prompt from a bug.
fn note(dir: &std::path::Path, line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("hello-demo.log")) {
        let _ = writeln!(f, "{line}");
    }
}

const DEMO_MASTER: [u8; 32] = [42u8; 32];

fn enroll_hello(dir: &std::path::Path) -> Result<Opened, Fail> {
    let secret = hello::secret(true).inspect_err(|e| note(dir, &format!("enroll: {e:?} {}", hello::detail()))).map_err(Fail::Hello)?;
    note(dir, "enroll: Hello gave a secret");
    let bag = Keybag::create("http://127.0.0.1:1/api", "demo@beebeeb.io", &MasterKey::from_bytes(DEMO_MASTER), "demo-token", "demo-password-for-the-hello-run", Some(&secret))
        .inspect_err(|e| note(dir, &format!("keybag: {e:?}")))
        .map_err(|_| Fail::Failed)?;
    bag.save(dir).inspect_err(|e| note(dir, &format!("save: {e}"))).map_err(|_| Fail::Disk)?;
    Ok(Opened { vault: sample(), keybag: Some(bag), note: Some("Windows Hello enrolled (demo).") })
}

/// The Hello half of an unlock: the credential signs, the keybag opens. No network.
pub fn unlock_hello(dir: &std::path::Path, bag: &Keybag) -> Result<Opened, Fail> {
    let secret = hello::secret(false).inspect_err(|e| note(dir, &format!("unlock: {e:?} {}", hello::detail()))).map_err(Fail::Hello)?;
    note(dir, "unlock: Hello gave a secret");
    bag.open_hello(&secret).map_err(|e| if e == KeyError::Wrong { Fail::WrongPassword } else { Fail::Failed })?;
    Ok(Opened { vault: sample(), keybag: None, note: Some("Unlocked with Windows Hello (demo).") })
}
