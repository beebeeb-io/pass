//! The screens: Drive's sign-in frames (email and password, second factor, master key, lock screen) and the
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
mod backup;
mod browser;
mod code_input;
mod downgrade;
mod editor;
mod emergency;
mod emergency_contact;
mod export;
mod gate;
mod generator;
mod health;
mod history;
mod icons;
mod import;
mod item;
mod key_entry;
mod link;
mod list;
mod local;
mod lock;
mod onboard;
mod plan;
mod quick;
mod send;
mod settings;
mod share;
mod syncbar;
mod travel;
mod upgrade;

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

/// Hide revealed words when leaving the 12-words step.
pub(crate) fn hide_phrase() {
    local::set_shown(false);
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = theme(s.dark(cx.system_dark()));
    // Quick access is the whole window, whatever screen was left open; closing it shows that screen again.
    let quick_on = s.quick && s.open.is_some();
    if !quick_on && s.is_local() && gate::needs_account(s.screen) {
        return gate::view(s, &t);
    }
    let body = match s.screen {
        _ if quick_on => quick(s, &t),
        Screen::Welcome => welcome(s, &t),
        Screen::SignIn => sign_in(s, &t),
        Screen::ContinueAs => continue_as(s, &t),
        Screen::SecondFactor => second_factor(s, &t),
        Screen::Recovery => recovery(s, &t),
        Screen::NotEnabled => not_enabled(s, &t),
        Screen::ExtOffer => onboard::view(s, &t),
        Screen::Locked => locked(s, &t),
        Screen::Vault if s.no_copy() => plan::no_copy(s, &t),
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
    let mut page = col().w_full().h_full().min_h(0.0).fill(t.bg);
    if let Some(card) = browser::pair_card(s, &t) {
        page = page.child(card);
    }
    // The page takes what the pairing card above it leaves.
    page = page.child(body.grow(1.0).min_h(0.0));
    if s.screen == Screen::Vault && s.key_ui.asking() {
        page = page.child(key_entry::confirm_card(s, &t));
    }
    if !quick_on && let Some(question) = account::sign_out_dialog(s, &t) {
        page = page.child(question);
    }
    if !quick_on && let Some(question) = browser::sign_out_question(s, &t) {
        page = page.child(question);
    }
    if !quick_on && let Some(question) = emergency_contact::question(s, &t) {
        page = page.child(question);
    }
    if let Some(question) = attachments::remove_dialog(s, &t) {
        page = page.child(question);
    }
    if let Some(sheet) = export::missing_dialog(s, &t) {
        page = page.child(sheet);
    }
    page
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
        .radius(crate::tokens::radius::LG)
        .fill(t.accent)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::BUTTON,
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
        .radius(crate::tokens::radius::LG)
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
    let field_row = row().h(28.0).px(10.0);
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
                .focus_within_ring(2.0, 0.0, crate::tokens::amber())
                .child(
                    input
                        .caret(t.text, t.accent_wash)
                        .key(key.to_string())
                        .label(name.to_string())
                        .single_line()
                        .color(t.text)
                        .placeholder(hint.to_string(), t.text_tertiary)
                        .w(0.0)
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
                .child(
                    row()
                        .child(label("wordmark", "beebeeb", type_::WORDMARK, t.text))
                        .child(label(
                            "wordmark-io",
                            ".io",
                            type_::WORDMARK,
                            crate::tokens::amber(),
                        )),
                )
                .child(label(
                    "product",
                    "PASS",
                    type_::CAPTION_MONO_SM,
                    t.text_secondary,
                )),
        )
}

const H1: TextStyle = TextStyle::new(22.0, 650.0).lh(27.0).tracking(-0.4);

/// The auth screens' lockup: a 34 px tile, "beebeeb" 22 px bold with a yellow ".io", PASS under it.
fn lockup_brand(t: &Theme) -> El {
    let wm = TextStyle::new(22.0, 700.0).lh(24.0).tracking(-0.6);
    row()
        .gap(10.0)
        .items_center()
        .child(auth::logo_mark(34.0))
        .child(
            col()
                .gap(1.0)
                .child(
                    row()
                        .child(label("wordmark", "beebeeb", wm, t.text))
                        .child(label("wordmark-io", ".io", wm, crate::tokens::amber())),
                )
                .child(label(
                    "product",
                    "PASS",
                    type_::CAPTION_MONO_SM,
                    t.text_secondary,
                )),
        )
}

/// A small outline icon for the trust lines (PW-K10, PW-K13, PW-O27b, PW-O70b): 0 lock, 1 people, 2 globe,
/// 3 key. Drawn as 1.75 px outline icons in the tertiary ink, exported at 3x for light and dark.
fn trust_icon(kind: usize, t: &Theme) -> El {
    use std::sync::OnceLock;
    type Slot = OnceLock<(rune::ImageCache, rune::Image)>;
    static SLOTS: [Slot; 8] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let bytes: [&[u8]; 8] = [
        include_bytes!("../../assets/trust-lock.png"),
        include_bytes!("../../assets/trust-lock-dark.png"),
        include_bytes!("../../assets/trust-users.png"),
        include_bytes!("../../assets/trust-users-dark.png"),
        include_bytes!("../../assets/trust-globe.png"),
        include_bytes!("../../assets/trust-globe-dark.png"),
        include_bytes!("../../assets/trust-key.png"),
        include_bytes!("../../assets/trust-key-dark.png"),
    ];
    if kind > 3 {
        return el();
    }
    let n = kind * 2 + usize::from(t.dark);
    let (_, image) = SLOTS[n].get_or_init(|| {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.load(bytes[n]);
        let _ = image.wait();
        (cache, image)
    });
    el().w(16.0).h(16.0).pixels(image.pixels())
}

fn trust_line(key: &str, icon: usize, words: &str, t: &Theme) -> El {
    row()
        .gap(14.0)
        .child(
            col()
                .w(24.0)
                .child(el().h(2.0))
                .child(row().w(24.0).items_center().child(trust_icon(icon, t))),
        )
        .child(
            label(key, words, type_::BODY, t.text_secondary)
                .wrap()
                .grow(1.0),
        )
}

/// The left brand panel of the first-run screens: lockup, tagline, and what the app promises. Lighter than
/// the content side, with a 1 px divider (PW-K frames).
fn brand_panel(t: &Theme) -> El {
    row()
        .h_full()
        .child(
            col()
                .w(319.0)
                .h_full()
                .fill(t.card)
                .px(26.0)
                .py(28.0)
                .gap(14.0)
                .child(lockup_brand(t))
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
                    0,
                    &format!(
                        "Encrypted on {} before anything syncs. Beebeeb can't read it.",
                        crate::platform::device_name()
                    ),
                    t,
                ))
                .child(trust_line(
                    "trust-2",
                    1,
                    "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.",
                    t,
                ))
                .child(trust_line("trust-3", 2, "Stored in Europe.", t)),
        )
        .child(el().w(1.0).h_full().fill(t.card_border))
}
