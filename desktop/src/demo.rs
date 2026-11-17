//! Screenshot states for design checks (debug builds only): `BEEBEEB_PASS_DEMO=<name>` opens the window straight
//! on one screen with sample data and no network. Nothing here is compiled into a release build.

use beebeeb_pass::model::{Field, FieldKind, Item, ItemType};
use uuid::Uuid;

use crate::app::{Screen, State};
use crate::store::OpenVault;

fn field(name: &str, kind: FieldKind, value: &str) -> Field {
    Field { id: Uuid::new_v4().to_string(), name: name.into(), kind, value: value.into() }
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
