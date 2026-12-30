//! The account area of the window state: which settings page is open, the device list, the sign-out confirms
//! and the delete-account steps. What each press does is here; the screens are in `ui/account.rs` and
//! `ui/settings.rs`, the network calls in `flow/account.rs`.

#[allow(unused_imports)]
use super::*;

use beebeeb_pass::devices::SessionInfo;

pub use super::local::Store;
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
    Device {
        id: String,
        name: String,
    },
    /// Every device but this one.
    Others,
    ThisApp,
}

/// The card over the "Type DELETE" page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteStep {
    Password,
    /// Two-factor authentication is on: the authenticator or a backup code. The code sits in `State::code`.
    Code,
    /// Apple or Google Play bills the plan and goes on charging after the delete: the person says that they know.
    StoreRenewal(Store),
    /// A subscription has to be cancelled first; `None` is our own web subscription.
    Subscription(Option<Store>),
    /// The link is on its way. Nothing is deleted and nobody is signed out.
    Emailed,
}

pub enum AcctDone {
    Sessions {
        /// `State::live_gen` when the job started; an answer from before a lock or sign-out changes nothing.
        generation: u64,
        result: Result<Vec<SessionInfo>, Fail>,
    },
    Delete {
        /// The attempt this answers; an old one (locked, left) changes nothing.
        attempt: u64,
        /// The password comes back with the answer: a next try with the code needs it again.
        password: Zeroizing<String>,
        /// A confirm token that was not used, for the next try.
        token: Option<Zeroizing<String>>,
        result: Result<(), flow::NoDelete>,
    },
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
    /// The card of the last delete steps, when open.
    pub step: Option<DeleteStep>,
    pub step_pw: TextEdit,
    /// The eye in the password box of the card.
    pub step_peek: bool,
    /// The password, held only while the code step or the card about the App Store plan is open.
    held_pw: Option<Zeroizing<String>>,
    /// The confirm token that the card about the App Store plan goes on with.
    held_token: Option<Zeroizing<String>>,
    /// "I know, go on" was pressed. Only for this visit to the card.
    renewal_known: bool,
    /// The last try carried a backup code.
    sent_backup: bool,
    /// The request for the link is on its way.
    pub sending: bool,
    /// Goes up each time the delete steps are left.
    attempt: u64,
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
            step: None,
            step_pw: TextEdit::default().secure(),
            step_peek: false,
            held_pw: None,
            held_token: None,
            renewal_known: false,
            sent_backup: false,
            sending: false,
            attempt: 0,
        }
    }

    /// Forget everything typed or loaded (lock, sign-out, leaving the delete steps).
    pub fn reset(&mut self) {
        self.confirm = None;
        self.problem = None;
        self.sessions = None;
        self.section = Section::General;
        self.reset_delete();
    }

    /// The delete steps start over: nothing typed stays, and a late answer is ignored.
    fn reset_delete(&mut self) {
        self.typed.clear();
        self.ack = false;
        self.close_step();
    }

    fn close_step(&mut self) {
        self.step = None;
        self.step_pw.clear();
        self.step_peek = false;
        self.held_pw = None;
        self.held_token = None;
        self.renewal_known = false;
        self.sent_backup = false;
        self.sending = false;
        self.attempt = self.attempt.wrapping_add(1);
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
            self.acct.reset_delete();
            self.clear_delete_code();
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
        self.clear_delete_code();
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    pub fn load_sessions(&mut self) {
        if self.busy {
            return;
        }
        self.sessions_job(flow::list_sessions);
    }

    /// Run a job that ends with a fresh device list.
    fn sessions_job(
        &mut self,
        work: impl FnOnce(&Shared) -> Result<Vec<SessionInfo>, Fail> + Send + 'static,
    ) {
        let (session, generation) = (self.session.clone(), self.live_gen);
        self.spawn(move || {
            Done::Account(AcctDone::Sessions {
                generation,
                result: work(&session),
            })
        });
    }

    pub fn ask_sign_out_device(&mut self, id: String, name: String) {
        self.acct.confirm = Some(Confirm::Device { id, name });
    }

    pub fn ask(&mut self, c: Confirm) {
        self.touch();
        self.acct.problem = None;
        if c == Confirm::ThisApp {
            // Offline, a copy is kept unless the person turns the switch off: they would otherwise lose it here.
            self.downgrade.keep_copy =
                self.plan_offline() && self.open.is_some() && !self.no_copy();
        }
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
        // Signing out here waits for nothing: it ends a job that is running.
        if self.busy && c != Confirm::ThisApp {
            self.acct.confirm = Some(c);
            return;
        }
        match c {
            Confirm::ThisApp => {
                if !self.back_to_editor() {
                    self.sign_out()
                }
            }
            Confirm::Others => self.sessions_job(flow::revoke_others),
            Confirm::Device { id, .. } => self.sessions_job(move |s| flow::revoke_one(s, &id)),
        }
    }

    /// "Continue" on the typed-confirmation page: opens the password step.
    pub fn start_step_up(&mut self) {
        self.touch();
        if delete_ready(&self.acct.typed.text, self.acct.ack) {
            self.acct.problem = None;
            self.acct.close_step();
            self.clear_delete_code();
            self.acct.step = Some(DeleteStep::Password);
        }
    }

    /// Cancel, Done or Escape on the card. After the last step it leads back to Security; while the request is
    /// on its way it does nothing (Cancel is drawn dimmed): the answer, or the network's time limit, ends the wait.
    pub fn close_delete_step(&mut self) {
        self.touch();
        if self.acct.sending {
            return;
        }
        match self.acct.step {
            Some(DeleteStep::Emailed | DeleteStep::Subscription(_)) => {
                self.open_section(Section::Security)
            }
            _ => {
                self.acct.close_step();
                self.clear_delete_code();
                self.acct.problem = None;
            }
        }
    }

    /// The code field is the sign-in's (`State::code`); the delete steps leave nothing in it.
    fn clear_delete_code(&mut self) {
        self.code.clear();
        Self::set_code_backup(false);
    }

    pub fn peek_delete_password(&mut self) {
        self.touch();
        self.acct.step_peek = !self.acct.step_peek;
    }

    pub fn toggle_delete_backup(&mut self) {
        self.touch();
        if self.acct.sending {
            return;
        }
        self.code.clear();
        self.acct.problem = None;
        Self::set_code_backup(!Self::code_backup());
    }

    /// "Delete account": the password step, or the code step with the password still held.
    pub fn submit_delete(&mut self) {
        self.touch();
        if self.busy || !delete_ready(&self.acct.typed.text, self.acct.ack) {
            return;
        }
        let (password, code) = match self.acct.step {
            Some(DeleteStep::Password) if !self.acct.step_pw.text.is_empty() => {
                let pw = Zeroizing::new(std::mem::take(&mut self.acct.step_pw.text));
                self.acct.step_pw.clear();
                self.acct.step_peek = false;
                (pw, None)
            }
            Some(DeleteStep::Code) => {
                let backup = Self::code_backup();
                let code = Zeroizing::new(if backup {
                    self.code.text.trim().to_string()
                } else {
                    Self::code_digits(&self.code.text)
                });
                if code.is_empty() {
                    self.acct.problem = Some("Enter the code.");
                    return;
                }
                if !backup && code.len() < Self::CODE_LEN {
                    self.acct.problem = Some("Enter all 6 digits.");
                    return;
                }
                let Some(pw) = self.acct.held_pw.take() else {
                    self.acct.step = Some(DeleteStep::Password);
                    return;
                };
                self.code.clear();
                (pw, Some(code))
            }
            _ => return,
        };
        self.send_delete(password, code, None);
    }

    /// "I know, go on" on the card about the App Store plan: the same request again, with the token that was not used.
    pub fn go_on_with_store_plan(&mut self) {
        self.touch();
        if self.busy || !matches!(self.acct.step, Some(DeleteStep::StoreRenewal(_))) {
            return;
        }
        self.acct.renewal_known = true;
        let token = self.acct.held_token.take();
        let Some(password) = self.acct.held_pw.take() else {
            self.acct.step = Some(DeleteStep::Password);
            return;
        };
        self.send_delete(password, None, token);
    }

    fn send_delete(
        &mut self,
        password: Zeroizing<String>,
        code: Option<Zeroizing<String>>,
        token: Option<Zeroizing<String>>,
    ) {
        self.acct.problem = None;
        self.acct.sent_backup = code.is_some() && Self::code_backup();
        let (session, attempt) = (self.session.clone(), self.acct.attempt);
        let mut ask = flow::DeleteTry {
            code,
            store_renewal_known: self.acct.renewal_known,
            token,
        };
        self.spawn(move || {
            let result = flow::request_delete(&session, &password, &mut ask);
            Done::Account(AcctDone::Delete {
                attempt,
                password,
                token: ask.token,
                result,
            })
        });
        self.acct.sending = self.busy;
        if !self.busy {
            // No worker could start, and the password went with it.
            self.acct.problem = self.problem.take();
            self.acct.step = Some(DeleteStep::Password);
        }
    }

    fn delete_done(
        &mut self,
        password: Zeroizing<String>,
        token: Option<Zeroizing<String>>,
        result: Result<(), flow::NoDelete>,
    ) {
        use flow::NoDelete;
        self.acct.sending = false;
        let refused = match result {
            Ok(()) => {
                self.clear_delete_code();
                self.acct.step = Some(DeleteStep::Emailed);
                return;
            }
            Err(r) => r,
        };
        let step = match refused {
            NoDelete::NeedsCode => DeleteStep::Code,
            NoDelete::StoreRenewal => DeleteStep::StoreRenewal(Store::Apple),
            NoDelete::StoreRenewalGoogle => DeleteStep::StoreRenewal(Store::Google),
            NoDelete::AppleSubscription => DeleteStep::Subscription(Some(Store::Apple)),
            NoDelete::GoogleSubscription => DeleteStep::Subscription(Some(Store::Google)),
            NoDelete::Subscription => DeleteStep::Subscription(None),
            NoDelete::WrongPassword | NoDelete::AskAgain => DeleteStep::Password,
            // The token of the store card is used now, unless it never left.
            _ if matches!(self.acct.step, Some(DeleteStep::StoreRenewal(_)))
                && token.is_none() =>
            {
                DeleteStep::Password
            }
            // The rest leaves the person on the step they are on.
            _ => self.acct.step.unwrap_or(DeleteStep::Password),
        };
        if matches!(
            step,
            DeleteStep::Code | DeleteStep::StoreRenewal(_)
        ) {
            self.acct.held_pw = Some(password);
        }
        if step != DeleteStep::Code {
            self.clear_delete_code();
        }
        self.acct.held_token =
            token.filter(|_| matches!(step, DeleteStep::StoreRenewal(_)));
        self.acct.step = Some(step);
        // The code step and the cards about a plan say it themselves.
        self.acct.problem = match refused {
            NoDelete::NeedsCode
            | NoDelete::StoreRenewal
            | NoDelete::StoreRenewalGoogle
            | NoDelete::AppleSubscription
            | NoDelete::GoogleSubscription
            | NoDelete::Subscription => None,
            r if self.acct.sent_backup => Some(r.words_after_backup()),
            r => Some(r.words()),
        };
    }

    pub(super) fn account_done(&mut self, d: AcctDone) {
        match d {
            AcctDone::Sessions { generation, .. } if generation != self.live_gen => {}
            AcctDone::Sessions {
                result: Ok(list), ..
            } => {
                self.acct.sessions = Some(list);
                self.acct.problem = None;
            }
            AcctDone::Sessions { result: Err(f), .. } => self.acct.problem = Some(f.words()),
            AcctDone::Delete {
                attempt,
                password,
                token,
                result,
            } => {
                if attempt == self.acct.attempt {
                    self.delete_done(password, token, result);
                }
            }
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
        "security" | "signout" | "signout-device" => (Section::Security, ""),
        "devices" | "devices-confirm" => (Section::Devices, ""),
        "delete" => (Section::DeleteWarn, ""),
        "delete-type"
        | "delete-step"
        | "delete-wrong"
        | "delete-code"
        | "delete-backup"
        | "delete-code-wrong"
        | "delete-store-plan"
        | "delete-store-plan-google"
        | "delete-subscription"
        | "delete-subscription-apple"
        | "delete-emailed" => (Section::DeleteType, "DELETE"),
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
            s.acct.step = Some(DeleteStep::Password);
            s.acct.step_pw.text = "correct horse".into();
        }
        "delete-code" | "delete-backup" | "delete-code-wrong" => {
            s.acct.step = Some(DeleteStep::Code);
            State::set_code_backup(page == "delete-backup");
        }
        "delete-store-plan" => s.acct.step = Some(DeleteStep::StoreRenewal(Store::Apple)),
        "delete-store-plan-google" => s.acct.step = Some(DeleteStep::StoreRenewal(Store::Google)),
        "delete-subscription" => s.acct.step = Some(DeleteStep::Subscription(None)),
        "delete-subscription-apple" => {
            s.acct.step = Some(DeleteStep::Subscription(Some(Store::Apple)))
        }
        "delete-emailed" => s.acct.step = Some(DeleteStep::Emailed),
        "signout" => s.acct.confirm = Some(Confirm::ThisApp),
        "signout-device" | "devices-confirm" => {
            s.acct.confirm = Some(Confirm::Device {
                id: "a2".into(),
                name: "Anna's iPhone".into(),
            })
        }
        _ => {}
    }
    match page {
        "delete-wrong" => s.acct.problem = Some(flow::NoDelete::WrongPassword.words()),
        "delete-code-wrong" => s.acct.problem = Some(flow::NoDelete::WrongCode.words()),
        _ => {}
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
        a.step = Some(DeleteStep::Code);
        a.held_pw = Some(Zeroizing::new("hunter2".into()));
        a.held_token = Some(Zeroizing::new("token".into()));
        a.renewal_known = true;
        a.sending = true;
        let before = a.attempt;
        a.reset();
        assert!(a.typed.text.is_empty() && a.step_pw.text.is_empty() && !a.ack);
        assert!(a.step.is_none() && a.held_pw.is_none() && !a.sending);
        assert!(a.held_token.is_none() && !a.renewal_known);
        assert_ne!(a.attempt, before, "a late answer is ignored");
    }
}
