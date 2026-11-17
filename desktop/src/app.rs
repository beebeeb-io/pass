//! The window: state, screens and what a press does. One window, four screens.
//!
//! Welcome and sign-in are Drive's frames (DW-A01, DW-A02) reduced to what exists before sync: the account
//! email and password are taken and the password seals a local vault (`store`); no server is called. Unlock is
//! the lock screen (password; Windows Hello behind `hello`). The vault is the macOS board's window minus its
//! native parts: a type sidebar, the item list and the detail pane.

use std::collections::HashSet;

use rune::{AppSpec, Cx, El, TextEdit, TextStyle, col, el, row, spacer, text, text_input};

use crate::hello;
use crate::store::{OpenVault, SealedVault, UnlockError, sample_items, type_name};
use crate::tokens::{Theme, theme, type_};

const FAMILIES: (&str, &str) = ("Inter", "JetBrains Mono");
use beebeeb_pass::model::{FieldKind, ItemType};

pub static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/inter-latin-variable-opsz-wght.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono-latin-400-normal.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono-latin-500-normal.ttf"),
    include_bytes!("../assets/fonts/jetbrains-mono-latin-600-normal.ttf"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Welcome,
    SignIn,
    Locked,
    Vault,
}

pub struct State {
    pub screen: Screen,
    pub email: TextEdit,
    pub password: TextEdit,
    pub sealed: Option<SealedVault>,
    pub open: Option<OpenVault>,
    pub problem: Option<&'static str>,
    pub filter: Option<ItemType>,
    pub selected: Option<usize>,
    /// Ids of hidden fields the person revealed; cleared on lock and when another item is picked.
    pub revealed: HashSet<String>,
}

impl State {
    pub fn new() -> Self {
        State {
            screen: Screen::Welcome,
            email: TextEdit::default(),
            password: TextEdit::default().secure(),
            sealed: None,
            open: None,
            problem: None,
            filter: None,
            selected: None,
            revealed: HashSet::new(),
        }
    }

    pub fn go_sign_in(&mut self) {
        self.problem = None;
        self.screen = Screen::SignIn;
    }

    /// Sign-in: the password seals the scaffold's local vault, then the vault opens with it.
    pub fn sign_in(&mut self) {
        if self.email.text.trim().is_empty() || self.password.text.is_empty() {
            self.problem = Some("Enter your email and password.");
            return;
        }
        let now = now_ms();
        match SealedVault::create(&self.password.text, "Personal", sample_items(now)) {
            Ok(sealed) => {
                self.sealed = Some(sealed);
                self.problem = None;
                self.submit_unlock();
            }
            Err(_) => self.problem = Some("Beebeeb couldn't set up your vault. Nothing was saved."),
        }
    }

    /// Unlock: the typed password is tried against the sealed vault and wiped at once.
    pub fn submit_unlock(&mut self) {
        let Some(sealed) = &self.sealed else { return };
        let result = sealed.unlock(&self.password.text);
        self.password.clear();
        match result {
            Ok(open) => {
                self.open = Some(open);
                self.selected = None;
                self.filter = None;
                self.problem = None;
                self.screen = Screen::Vault;
            }
            Err(UnlockError::WrongPassword) => self.problem = Some("That password isn't right."),
            Err(UnlockError::Failed) => self.problem = Some("Beebeeb couldn't open the vault. Nothing was unlocked."),
        }
    }

    /// Lock now: the plaintext goes, the sealed vault stays.
    pub fn lock(&mut self) {
        self.open = None;
        self.selected = None;
        self.revealed.clear();
        self.password.clear();
        self.problem = None;
        self.screen = Screen::Locked;
    }

    /// Indices into the open vault's items that pass the type filter.
    pub fn visible(&self) -> Vec<usize> {
        let Some(open) = &self.open else { return vec![] };
        open.items
            .iter()
            .enumerate()
            .filter(|(_, (_, item))| self.filter.is_none_or(|f| f == item.item_type))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn pick(&mut self, index: usize) {
        self.revealed.clear();
        self.selected = Some(index);
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0))
}

pub fn run() {
    rune::run(AppSpec::<State> {
        fonts: FONTS,
        families: FAMILIES,
        min_size: Some((720.0, 480.0)),
        ..AppSpec::new("Beebeeb Pass", (960.0, 640.0), State::new, view)
    });
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = theme(cx.system_dark());
    let body = match s.screen {
        Screen::Welcome => welcome(&t),
        Screen::SignIn => sign_in(s, &t),
        Screen::Locked => locked(s, &t),
        Screen::Vault => vault(s, &t),
    };
    col().w_full().h_full().fill(t.bg).child(body)
}

// ---------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------

fn label(key: &str, words: &str, style: TextStyle, color: rune::Color) -> El {
    text(words.to_string()).key(key.to_string()).font(style).color(color)
}

/// The one amber primary action.
fn primary(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(6.0)
        .fill(t.accent)
        .focusable(true)
        .child(label(&format!("{key}-label"), words, type_::LABEL, t.accent_text_on))
}

fn outline(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(6.0)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(&format!("{key}-label"), words, type_::LIST_ITEM, t.text))
}

fn input(key: &'static str, name: &str, hint: &str, edit: &TextEdit, t: &Theme) -> El {
    col()
        .gap(4.0)
        .child(label(&format!("{key}-name"), name, type_::CAPTION, t.text_secondary))
        .child(
            row()
                .h(36.0)
                .px(10.0)
                .radius(6.0)
                .fill(t.field)
                .border(1.0, t.card_border)
                .child(
                    text_input(edit, type_::LIST_ITEM)
                        .key(key)
                        .label(name.to_string())
                        .single_line()
                        .color(t.text)
                        .placeholder(hint.to_string(), t.text_tertiary)
                        .grow(1.0),
                ),
        )
}

fn problem(s: &State, t: &Theme) -> El {
    match s.problem {
        Some(words) => label("problem", words, type_::STATUS, crate::tokens::red_text(t.dark)),
        None => el().h(0.0),
    }
}

fn lockup(t: &Theme) -> El {
    col()
        .gap(2.0)
        .child(label("wordmark", "beebeeb.io", type_::WORDMARK, t.text))
        .child(label("product", "PASS", type_::CAPTION_MONO_SM, t.text_secondary))
}

fn auth_card(t: &Theme, content: El) -> El {
    col()
        .w_full()
        .h_full()
        .center()
        .child(col().w(360.0).gap(18.0).child(lockup(t)).child(content))
}

// ---------------------------------------------------------------------------
// Screens
// ---------------------------------------------------------------------------

/// DW-A01.
fn welcome(t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Every password, end-to-end encrypted.", type_::TITLE, t.text))
            .child(label(
                "lede",
                "Beebeeb can't read your vault. Sign in with your Beebeeb account to begin.",
                type_::BODY,
                t.text_secondary,
            ))
            .child(primary("welcome-sign-in", "Sign in", t).on_press(|s: &mut State| s.go_sign_in())),
    )
}

/// DW-A02: email and password.
fn sign_in(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Sign in", type_::TITLE, t.text))
            .child(input("signin-email", "Email", "you@example.com", &s.email, t).on_edit(|s: &mut State| &mut s.email))
            .child(
                input("signin-password", "Password", "Your Beebeeb password", &s.password, t)
                    .on_edit(|s: &mut State| &mut s.password)
                    .on_submit(|s: &mut State, _| s.sign_in()),
            )
            .child(problem(s, t))
            .child(primary("signin-submit", "Sign in", t).on_press(|s: &mut State| s.sign_in())),
    )
}

/// The lock screen: password, and Windows Hello where the PC has it.
fn locked(s: &State, t: &Theme) -> El {
    let mut c = col()
        .gap(12.0)
        .child(label("title", "Pass is locked", type_::TITLE, t.text))
        .child(
            input("unlock-password", "Password", "Your Beebeeb password", &s.password, t)
                .on_edit(|s: &mut State| &mut s.password)
                .on_submit(|s: &mut State, _| s.submit_unlock()),
        )
        .child(problem(s, t))
        .child(primary("unlock-submit", "Unlock", t).on_press(|s: &mut State| s.submit_unlock()));
    if hello::availability() == hello::Availability::Available {
        c = c.child(outline("unlock-hello", "Use Windows Hello", t));
    }
    auth_card(t, c)
}

const FILTERS: [(&str, Option<ItemType>); 5] = [
    ("All items", None),
    ("Logins", Some(ItemType::Login)),
    ("Secure notes", Some(ItemType::Note)),
    ("Cards", Some(ItemType::Card)),
    ("Identities", Some(ItemType::Identity)),
];

fn vault(s: &State, t: &Theme) -> El {
    let Some(open) = &s.open else { return el() };
    let sidebar = col()
        .w(200.0)
        .h_full()
        .px(8.0)
        .py(12.0)
        .gap(2.0)
        .fill(t.sidebar_bg)
        .child(lockup(t))
        .child(el().h(12.0))
        .child(label("side-vault", &open.name, type_::SECTION_LABEL, t.text_secondary))
        .children(FILTERS.iter().enumerate().map(|(i, (name, kind))| {
            let on = s.filter == *kind;
            let kind = *kind;
            row()
                .key(format!("filter-{i}"))
                .role("button")
                .label(name.to_string())
                .h(28.0)
                .px(8.0)
                .radius(7.0)
                .fill(if on { t.selection_row } else { t.sidebar_bg })
                .hover(t.hover)
                .focusable(true)
                .child(label(&format!("filter-{i}-label"), name, type_::LIST_ITEM, t.text))
                .on_press(move |s: &mut State| {
                    s.filter = kind;
                    s.selected = None;
                    s.revealed.clear();
                })
        }))
        .child(spacer())
        .child(outline("lock-now", "Lock now", t).on_press(|s: &mut State| s.lock()));

    let visible = s.visible();
    let list = col()
        .w(300.0)
        .h_full()
        .fill(t.bg)
        .child(
            row().h(44.0).px(14.0).child(label(
                "list-title",
                &format!("{} items", visible.len()),
                type_::TITLE,
                t.text,
            )),
        )
        .child(
            col().grow(1.0).scroll(rune::ScrollSpec { stick_bottom: false }).children(visible.iter().map(|&i| {
                let item = &open.items[i].1;
                let on = s.selected == Some(i);
                let sub = item.fields.first().map_or_else(|| type_name(item.item_type).to_string(), |f| f.value.clone());
                let sub = if item.fields.first().is_some_and(|f| f.kind == FieldKind::Hidden) {
                    type_name(item.item_type).to_string()
                } else {
                    sub
                };
                row()
                    .key(format!("row-{i}"))
                    .role("button")
                    .label(item.title.clone())
                    .h(48.0)
                    .px(14.0)
                    .fill(if on { t.selection_row } else { t.bg })
                    .hover(t.hover)
                    .focusable(true)
                    .child(
                        col()
                            .justify_center()
                            .child(label(&format!("row-{i}-title"), &item.title, type_::ITEM_TITLE, t.text))
                            .child(label(&format!("row-{i}-sub"), &sub, type_::BODY, t.text_secondary)),
                    )
                    .on_press(move |s: &mut State| s.pick(i))
            })),
        );

    row().w_full().h_full().child(sidebar).child(list).child(detail(s, t))
}

fn detail(s: &State, t: &Theme) -> El {
    let pane = col().grow(1.0).h_full().fill(t.surface).px(24.0).py(20.0).gap(12.0);
    let (Some(open), Some(i)) = (&s.open, s.selected) else {
        return pane.center().child(label("detail-empty", "Select an item", type_::BODY, t.text_secondary));
    };
    let item = &open.items[i].1;
    let mut pane = pane
        .child(label("detail-title", &item.title, type_::TITLE, t.text))
        .child(label("detail-type", type_name(item.item_type), type_::CAPTION, t.text_secondary));
    for (n, f) in item.fields.iter().enumerate() {
        let hidden = f.kind == FieldKind::Hidden && !s.revealed.contains(&f.id);
        let shown = if hidden { "••••••••••••".to_string() } else { f.value.clone() };
        let id = f.id.clone();
        let mut line = row().gap(12.0).child(label(&format!("field-{n}-value"), &shown, type_::LIST_ITEM, t.text));
        if f.kind == FieldKind::Hidden {
            let words = if hidden { "Reveal" } else { "Hide" };
            line = line.child(spacer()).child(outline(&format!("field-{n}-toggle"), words, t).on_press(
                move |s: &mut State| {
                    if !s.revealed.remove(&id) {
                        s.revealed.insert(id.clone());
                    }
                },
            ));
        }
        pane = pane.child(
            col().gap(2.0).child(label(&format!("field-{n}-name"), &f.name, type_::CAPTION, t.text_secondary)).child(line),
        );
    }
    for (n, url) in item.urls.iter().enumerate() {
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label(&format!("url-{n}-name"), "Website", type_::CAPTION, t.text_secondary))
                .child(label(&format!("url-{n}"), url, type_::META_MONO, t.text)),
        );
    }
    if !item.notes.is_empty() {
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label("notes-name", "Notes", type_::CAPTION, t.text_secondary))
                .child(label("notes", &item.notes, type_::BODY, t.text).wrap()),
        );
    }
    pane
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn signed_in() -> State {
        let mut s = State::new();
        s.email.text = "guus@beebeeb.io".into();
        s.password.text = "hunter2".into();
        s.sign_in();
        s
    }

    #[test]
    fn sign_in_opens_the_vault_and_wipes_the_password() {
        let s = signed_in();
        assert_eq!(s.screen, Screen::Vault);
        assert!(s.password.text.is_empty());
        assert_eq!(s.visible().len(), 5);
    }

    #[test]
    fn lock_drops_plaintext_and_a_wrong_password_stays_locked() {
        let mut s = signed_in();
        s.pick(0);
        s.lock();
        assert!(s.open.is_none() && s.selected.is_none());
        s.password.text = "nope".into();
        s.submit_unlock();
        assert_eq!(s.screen, Screen::Locked);
        assert!(s.problem.is_some() && s.password.text.is_empty());
        s.password.text = "hunter2".into();
        s.submit_unlock();
        assert_eq!(s.screen, Screen::Vault);
    }

    #[test]
    fn filter_narrows_the_list() {
        let mut s = signed_in();
        s.filter = Some(ItemType::Login);
        assert_eq!(s.visible().len(), 2);
    }

    #[test]
    fn every_screen_lays_out() {
        for screen in [Screen::Welcome, Screen::SignIn, Screen::Locked, Screen::Vault] {
            let mut s = signed_in();
            s.pick(0);
            if screen == Screen::Locked {
                s.lock();
            } else {
                s.screen = screen;
            }
            let mut rt = Runtime::new(s, view, (960.0, 640.0), Env { system_dark: false, scale: 1.0 });
            rt.frame(0.0);
        }
    }
}
