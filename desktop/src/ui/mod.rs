//! The screens: Drive's sign-in frames (email and password, second factor, recovery phrase, lock screen) and the
//! vault's list, editor, generator, importer and quick-access panel.

use rune::{Cx, El, TextEdit, TextStyle, col, el, row, spacer, text, text_input};

use crate::app::{AUTO_LOCK, Pane, Screen, State, copy_secret};
use crate::draft::Draft;
use crate::importer::FORMATS;
use crate::store::type_name;
use crate::tokens::{Theme, theme, type_};
use beebeeb_pass::generator::{MAX_LEN, MIN_LEN};
use beebeeb_pass::model::{FieldKind, ItemType};

mod account;
mod attachments;
mod auth;
mod browser;
mod code_input;
mod editor;
mod emergency;
mod export;
mod generator;
mod health;
mod history;
mod import;
mod item;
mod link;
mod list;
mod lock;
mod backup;
mod downgrade;
mod gate;
mod local;
mod upgrade;
mod onboard;
mod quick;
mod send;
mod settings;
mod share;
mod syncbar;
mod travel;

use crate::app::quick::{QuickCopy, quick_actions};
use auth::*;
use editor::*;
use generator::*;
use import::*;
use item::*;
use list::*;
use lock::*;
use quick::*;
use syncbar::*;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = theme(s.dark(cx.system_dark()));
    if s.is_local() && gate::needs_account(s.screen) {
        return gate::view(s, &t);
    }
    let body = match s.screen {
        Screen::Welcome => welcome(&t),
        Screen::SignIn => sign_in(s, &t),
        Screen::SecondFactor => second_factor(s, &t),
        Screen::Recovery => recovery(s, &t),
        Screen::NotEnabled => not_enabled(s, &t),
        Screen::ExtOffer => onboard::view(s, &t),
        Screen::Locked => locked(s, &t),
        Screen::Vault if s.quick => quick(s, &t),
        Screen::Vault => vault(s, &t),
        Screen::Export => export::view(s, &t),
        Screen::Settings => settings::view(s, &t),
        Screen::Account => account::view(s, &t),
        Screen::Share => share::view(s, &t),
        Screen::Send => send::view(s, &t),
        Screen::Emergency => emergency::view(s, &t),
        Screen::Travel => travel::view(s, &t),
        Screen::Health => health::view(s, &t),
        Screen::History => history::view(s, &t),
        Screen::Attachments => attachments::view(s, &t),
        Screen::Link => link::view(s, &t),
        Screen::Local => local::view(s, &t),
        Screen::Upgrade => upgrade::view(s, &t),
        Screen::Downgrade => downgrade::view(s, &t),
        Screen::Backups => backup::view(s, &t),
    };
    let mut page = col().w_full().h_full().fill(t.bg);
    if let Some(card) = browser::pair_card(s, &t) {
        page = page.child(card);
    }
    page.child(body)
}

// ---------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------

fn label(key: &str, words: &str, style: TextStyle, color: rune::Color) -> El {
    text(words.to_string())
        .key(key.to_string())
        .font(style)
        .color(color)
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
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LABEL,
            t.accent_text_on,
        ))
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
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LIST_ITEM,
            t.text,
        ))
}

/// The closure type `El::on_edit` takes: a borrow of one `TextEdit` inside the state.
trait Access: for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static {}
impl<F: for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static> Access for F {}

/// A labelled field. The binding to the state goes on the `text_input` itself (`access`): Rune only lets a
/// text input take focus and keys when it has one, and the wrapper column around it cannot carry it.
fn input(key: &str, name: &str, hint: &str, edit: &TextEdit, t: &Theme, access: impl Access) -> El {
    field(
        text_input(edit, type_::LIST_ITEM).on_edit(access),
        key,
        name,
        hint,
        t,
    )
}

/// `input` that also submits on Return.
fn input_submit(
    key: &str,
    name: &str,
    hint: &str,
    edit: &TextEdit,
    t: &Theme,
    access: impl Access,
    submit: impl Fn(&mut State, &mut rune::Tx) + 'static,
) -> El {
    field(
        text_input(edit, type_::LIST_ITEM)
            .on_edit(access)
            .on_submit(submit),
        key,
        name,
        hint,
        t,
    )
}

fn field(input: El, key: &str, name: &str, hint: &str, t: &Theme) -> El {
    let field_row = row().h(36.0).px(10.0);
    #[cfg(target_os = "macos")]
    let field_row = field_row.center_y();
    col()
        .gap(4.0)
        .child(label(
            &format!("{key}-name"),
            name,
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(
            field_row
                .radius(6.0)
                .fill(t.field)
                .border(1.0, t.card_border)
                .child(
                    input
                        .key(key.to_string())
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
        Some(words) => label(
            "problem",
            words,
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        )
        .wrap(),
        None => el().h(0.0),
    }
}

/// The lockup tile on the auth screens (PM frames: 52 px).
const LOCKUP_MARK: f32 = 52.0;

fn lockup(t: &Theme) -> El {
    row()
        .gap(9.0)
        .items_center()
        .child(auth::logo_mark(LOCKUP_MARK))
        .child(
            col()
                .gap(2.0)
                .child(label("wordmark", "beebeeb.io", type_::WORDMARK, t.text))
                .child(label(
                    "product",
                    "PASS",
                    type_::CAPTION_MONO_SM,
                    t.text_secondary,
                )),
        )
}

const H1: TextStyle = TextStyle::new(22.0, 650.0).lh(27.0).tracking(-0.4);

fn trust_line(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, type_::BODY, t.text_secondary).wrap()
}

/// The left brand panel of the first-run screens: lockup, tagline, and what the app promises.
fn brand_panel(t: &Theme) -> El {
    col()
        .w(300.0)
        .h_full()
        .fill(t.sidebar_bg)
        .px(26.0)
        .py(28.0)
        .gap(14.0)
        .child(lockup(t))
        .child(
            label(
                "tagline",
                "Passwords, notes and keys, in one vault.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        )
        .child(spacer())
        .child(trust_line(
            "trust-1",
            &format!(
                "Encrypted on {} before anything syncs. Beebeeb can't read it.",
                crate::platform::device_name()
            ),
            t,
        ))
        .child(trust_line(
            "trust-2",
            "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.",
            t,
        ))
        .child(trust_line("trust-3", "Stored in Europe.", t))
}
