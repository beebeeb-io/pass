//! The account area of the window state: which settings page is open, the device list, the sign-out confirms
//! and the delete-account steps. What each press does is here; the screens are in `ui/account.rs` and
//! `ui/settings.rs`, the network calls in `flow/account.rs`.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::devices::SessionInfo;

use super::settings::Prefs;

/// A page of the settings window. The first three live on `Screen::Settings`, the rest on `Screen::Account`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    General,
    AutoLock,
    Data,
    Account,
    Security,
    Devices,
    /// Browser extensions paired with this app.
    Browsers,
    /// What deleting the account removes.
    DeleteWarn,
    /// Type DELETE, tick the box.
    DeleteType,
}

impl Section {
    pub fn on_account_screen(self) -> bool {
        !matches!(
            self,
            Section::General | Section::AutoLock | Section::Data | Section::Browsers
        )
    }
}

/// A sign-out waiting for the person to say yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    Device { id: String, name: String },
    ThisApp,
    AllApps,
}

pub enum AcctDone {
    Sessions(Result<Vec<SessionInfo>, Fail>),
    SignedOutEverywhere(Result<(), Fail>),
    Delete(Result<(), Fail>),
}

pub struct Acct {
    pub section: Section,
    pub prefs: Prefs,
    /// None until the list has loaded.
    pub sessions: Option<Vec<SessionInfo>>,
    pub confirm: Option<Confirm>,
    pub problem: Option<&'static str>,
    pub typed: TextEdit,
    pub ack: bool,
    /// The "Confirm it's you" card is open.
    pub step_up: bool,
    pub step_pw: TextEdit,
}

impl Acct {
    pub fn load(dir: &std::path::Path) -> Self {
        let prefs = Prefs::load(dir);
        settings::set_clip_secs(prefs.clip_secs);
        Acct {
            section: Section::General,
            prefs,
            sessions: None,
            confirm: None,
            problem: None,
            typed: TextEdit::default(),
            ack: false,
            step_up: false,
            step_pw: TextEdit::default().secure(),
        }
    }

    /// Forget everything typed or loaded (lock, sign-out, leaving the delete steps).
    pub fn reset(&mut self) {
        self.confirm = None;
        self.problem = None;
        self.typed.clear();
        self.step_pw.clear();
        self.ack = false;
        self.step_up = false;
        self.sessions = None;
        self.section = Section::General;
    }
}

/// The delete button wakes up only when DELETE is typed exactly and the box is ticked.
pub fn delete_ready(typed: &str, ack: bool) -> bool {
    ack && typed.trim() == "DELETE"
}

/// "now", "12 min ago", "3 days ago".
pub fn ago(now_ms: i64, then_ms: i64) -> String {
    if then_ms <= 0 {
        return String::new();
    }
    let secs = ((now_ms - then_ms) / 1000).max(0);
    let plural = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    match secs {
        0..=59 => "now".to_string(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86399 => plural(secs / 3600, "hour"),
        86400..=2_591_999 => plural(secs / 86400, "day"),
        _ => plural(secs / 2_592_000, "month"),
    }
}

/// Two letters for the avatar, from the part of the address before the `@`.
pub fn initials(email: &str) -> String {
    let local = email.split('@').next().unwrap_or("");
    let parts: Vec<&str> = local
        .split(['.', '_', '-', '+'])
        .filter(|p| !p.is_empty())
        .collect();
    let mut out = String::new();
    match parts.as_slice() {
        [] => out.push('?'),
        [one] => out.extend(one.chars().take(2)),
        [first, .., last] => {
            out.extend(first.chars().take(1));
            out.extend(last.chars().take(1));
        }
    }
    out.to_uppercase()
}

impl State {
    /// Open a page of the settings window (from the vault sidebar, or from a row inside it).
    pub fn open_section(&mut self, section: Section) {
        self.touch();
        let leaving_delete = matches!(self.acct.section, Section::DeleteWarn | Section::DeleteType)
            && !matches!(section, Section::DeleteWarn | Section::DeleteType);
        if leaving_delete {
            self.acct.typed.clear();
            self.acct.ack = false;
            self.acct.step_up = false;
            self.acct.step_pw.clear();
        }
        self.acct.confirm = None;
        self.acct.problem = None;
        self.acct.section = section;
        self.screen = if section.on_account_screen() {
            Screen::Account
        } else {
            Screen::Settings
        };
        if section == Section::Devices {
            self.load_sessions();
        }
    }

    pub fn open_settings(&mut self) {
        self.open_section(Section::General);
    }

    /// Back to the vault (or the lock screen if it locked meanwhile).
    pub fn leave_settings(&mut self) {
        self.touch();
        self.acct.reset();
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    pub fn data_go(&mut self, to: Screen) {
        self.touch();
        self.screen = to;
    }

    pub fn load_sessions(&mut self) {
        if self.busy {
            return;
        }
        let session = self.session.clone();
        self.spawn(move || Done::Account(AcctDone::Sessions(flow::list_sessions(&session))));
    }

    pub fn ask_sign_out_device(&mut self, id: String, name: String) {
        self.acct.confirm = Some(Confirm::Device { id, name });
    }

    pub fn ask(&mut self, c: Confirm) {
        self.touch();
        self.acct.problem = None;
        self.acct.confirm = Some(c);
    }

    pub fn cancel_confirm(&mut self) {
        self.acct.confirm = None;
    }

    /// The person said yes to the pending sign-out.
    pub fn accept_confirm(&mut self) {
        self.touch();
        let Some(c) = self.acct.confirm.take() else {
            return;
        };
        if self.busy {
            self.acct.confirm = Some(c);
            return;
        }
        let session = self.session.clone();
        match c {
            Confirm::ThisApp => self.sign_out(),
            Confirm::Device { id, .. } => self
                .spawn(move || Done::Account(AcctDone::Sessions(flow::revoke_one(&session, &id)))),
            Confirm::AllApps => self.spawn(move || {
                Done::Account(AcctDone::SignedOutEverywhere(flow::revoke_everywhere(
                    &session,
                )))
            }),
        }
    }

    pub fn sign_out_others(&mut self) {
        self.touch();
        if self.busy {
            return;
        }
        let session = self.session.clone();
        self.spawn(move || Done::Account(AcctDone::Sessions(flow::revoke_others(&session))));
    }

    /// "Delete account" on the typed-confirmation page: opens the password step.
    pub fn start_step_up(&mut self) {
        self.touch();
        if delete_ready(&self.acct.typed.text, self.acct.ack) {
            self.acct.problem = None;
            self.acct.step_up = true;
        }
    }

    pub fn cancel_step_up(&mut self) {
        self.acct.step_up = false;
        self.acct.step_pw.clear();
        self.acct.problem = None;
    }

    pub fn submit_step_up(&mut self) {
        self.touch();
        if self.busy
            || !delete_ready(&self.acct.typed.text, self.acct.ack)
            || self.acct.step_pw.text.is_empty()
        {
            return;
        }
        let password = Zeroizing::new(std::mem::take(&mut self.acct.step_pw.text));
        self.acct.step_pw.clear();
        self.acct.problem = None;
        let session = self.session.clone();
        self.spawn(move || {
            Done::Account(AcctDone::Delete(flow::confirm_delete(&session, password)))
        });
    }

    pub(super) fn account_done(&mut self, d: AcctDone) {
        match d {
            AcctDone::Sessions(Ok(list)) => {
                self.acct.sessions = Some(list);
                self.acct.problem = None;
            }
            AcctDone::Sessions(Err(f)) => self.acct.problem = Some(f.words()),
            AcctDone::SignedOutEverywhere(Ok(())) => self.sign_out(),
            AcctDone::SignedOutEverywhere(Err(f)) | AcctDone::Delete(Err(f)) => {
                self.acct.problem = Some(f.words())
            }
            // Not reachable until the crate can send the delete call; see `flow::confirm_delete`.
            AcctDone::Delete(Ok(())) => self.sign_out(),
        }
    }

    /// The account's address, for the Account page.
    pub fn account_email(&self) -> &str {
        match &self.keybag {
            Some(k) => &k.email,
            None => &self.email.text,
        }
    }
}

/// Screenshot states (`BEEBEEB_PASS_DEMO=acct-<page>`, debug builds): a sample vault, no network.
#[cfg(debug_assertions)]
pub fn demo(s: &mut State, page: &str, vault: crate::store::OpenVault) {
    use beebeeb_pass::devices::SessionInfo;
    let now = now_ms();
    let dev = |id: &str, name: &str, client: &str, mins: i64, current: bool| SessionInfo {
        id: id.into(),
        device_name: name.into(),
        client: client.into(),
        created_at: now - 86_400_000,
        last_seen_at: now - mins * 60_000,
        current,
    };
    s.open = Some(vault);
    s.email.text = "anna@northwind.studio".into();
    s.acct.sessions = Some(vec![
        dev("a1", "Anna's laptop", "Pass", 0, true),
        dev("a2", "Anna's iPhone", "Drive, Pass", 12, false),
        dev("a3", "Studio-Mac (bb)", "Command line", 3 * 24 * 60, false),
        dev("a4", "Firefox on Linux", "Drive web", 9 * 24 * 60, false),
    ]);
    let (section, typed) = match page {
        "settings" => (Section::General, ""),
        "autolock" => (Section::AutoLock, ""),
        "data" => (Section::Data, ""),
        "security" | "signout" | "signout-all" | "signout-device" => (Section::Security, ""),
        "devices" | "devices-confirm" => (Section::Devices, ""),
        "delete" => (Section::DeleteWarn, ""),
        "delete-type" | "delete-step" | "delete-wrong" => (Section::DeleteType, "DELETE"),
        _ => (Section::Account, ""),
    };
    s.acct.section = section;
    s.screen = if section.on_account_screen() {
        Screen::Account
    } else {
        Screen::Settings
    };
    s.acct.typed.text = typed.into();
    s.acct.ack = !typed.is_empty();
    match page {
        "delete-step" | "delete-wrong" => {
            s.acct.step_up = true;
            s.acct.step_pw.text = "correct horse".into();
        }
        "signout" => s.acct.confirm = Some(Confirm::ThisApp),
        "signout-all" => s.acct.confirm = Some(Confirm::AllApps),
        "signout-device" | "devices-confirm" => {
            s.acct.confirm = Some(Confirm::Device {
                id: "a2".into(),
                name: "Anna's iPhone".into(),
            })
        }
        _ => {}
    }
    if page == "delete-wrong" {
        s.acct.problem = Some(Fail::WrongPassword.words());
    }
}

#[cfg(not(debug_assertions))]
pub fn demo(_: &mut State, _: &str, _: crate::store::OpenVault) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_wakes_up_only_with_the_word_and_the_box() {
        assert!(delete_ready("DELETE", true));
        assert!(delete_ready(" DELETE ", true));
        assert!(!delete_ready("DELETE", false));
        assert!(!delete_ready("delete", true));
        assert!(!delete_ready("DELET", true));
        assert!(!delete_ready("", true));
    }

    #[test]
    fn relative_times() {
        let now = 1_000_000_000_000;
        assert_eq!(ago(now, now - 5_000), "now");
        assert_eq!(ago(now, now - 12 * 60_000), "12 min ago");
        assert_eq!(ago(now, now - 3_600_000), "1 hour ago");
        assert_eq!(ago(now, now - 3 * 86_400_000), "3 days ago");
        assert_eq!(ago(now, now - 40 * 86_400_000), "1 month ago");
        assert_eq!(
            ago(now, now + 9_000),
            "now",
            "a clock a little ahead is still now"
        );
        assert_eq!(ago(now, 0), "");
    }

    #[test]
    fn initials_from_the_address() {
        assert_eq!(initials("anna.visser@northwind.studio"), "AV");
        assert_eq!(initials("guus@beebeeb.io"), "GU");
        assert_eq!(initials("x@y.z"), "X");
        assert_eq!(initials("@y.z"), "?");
    }

    #[test]
    fn reset_wipes_what_was_typed() {
        let mut a = Acct::load(&std::env::temp_dir().join("bbpass-none"));
        a.typed.text = "DELETE".into();
        a.step_pw.text = "hunter2".into();
        a.ack = true;
        a.step_up = true;
        a.reset();
        assert!(a.typed.text.is_empty() && a.step_pw.text.is_empty() && !a.ack && !a.step_up);
    }
}
