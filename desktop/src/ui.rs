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

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = theme(cx.system_dark());
    let body = match s.screen {
        Screen::Welcome => welcome(&t),
        Screen::SignIn => sign_in(s, &t),
        Screen::SecondFactor => second_factor(s, &t),
        Screen::Recovery => recovery(s, &t),
        Screen::Locked => locked(s, &t),
        Screen::Vault if s.quick => quick(s, &t),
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

fn input(key: &str, name: &str, hint: &str, edit: &TextEdit, t: &Theme) -> El {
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
        .child(label("tagline", "Passwords, notes and keys, in one vault.", type_::BODY, t.text_secondary).wrap())
        .child(spacer())
        .child(trust_line("trust-1", "Encrypted on this PC before anything syncs. Beebeeb can't read it.", t))
        .child(trust_line("trust-2", "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.", t))
        .child(trust_line("trust-3", "Stored in Europe.", t))
}

/// First-run screens: brand panel on the left, the form centred on the right.
fn auth_card(t: &Theme, content: El) -> El {
    row().w_full().h_full().child(brand_panel(t)).child(
        col().grow(1.0).h_full().fill(t.surface).center().child(col().w(340.0).gap(14.0).child(content)),
    )
}

/// The lock screen: one centred column with the lockup above the form.
fn lock_card(t: &Theme, content: El) -> El {
    col().w_full().h_full().center().child(col().w(340.0).gap(14.0).child(lockup(t)).child(content))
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
            .child(label("title", "Welcome to Beebeeb Pass", H1, t.text))
            .child(label(
                "lede",
                "Sign in to your Beebeeb account. It works in every Beebeeb app.",
                type_::BODY,
                t.text_secondary,
            ).wrap())
            .child(primary("welcome-sign-in", "Sign in", t).on_press(|s: &mut State| s.go_sign_in())),
    )
}

/// DW-A02: email and password.
fn sign_in(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Sign in to Pass", H1, t.text))
            .child(label("lede", "One Beebeeb account for Drive, Pass, VPN, Chat and Mail.", type_::BODY, t.text_secondary))
            .child(input("signin-email", "Email", "you@example.com", &s.email, t).on_edit(|s: &mut State| &mut s.email))
            .child(
                input("signin-password", "Password", "Your Beebeeb password", &s.password, t)
                    .on_edit(|s: &mut State| &mut s.password)
                    .on_submit(|s: &mut State, _| s.sign_in()),
            )
            .child(problem(s, t))
            .child(primary("signin-submit", if s.busy { "Signing in…" } else { "Sign in" }, t).on_press(|s: &mut State| s.sign_in())),
    )
}

/// The second step when the account has two-factor sign-in on.
fn second_factor(s: &State, t: &Theme) -> El {
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Second step", H1, t.text))
            .child(label("lede", "Enter the code from your authenticator app, or a backup code.", type_::BODY, t.text_secondary))
            .child(
                input("code-input", "Code", "123456", &s.code, t)
                    .on_edit(|s: &mut State| &mut s.code)
                    .on_submit(|s: &mut State, _| s.submit_code()),
            )
            .child(problem(s, t))
            .child(primary("code-submit", if s.busy { "Checking…" } else { "Continue" }, t).on_press(|s: &mut State| s.submit_code())),
    )
}

/// The master key never leaves your devices: the recovery phrase opens it once, on this PC.
fn recovery(s: &State, t: &Theme) -> El {
    let hello_line = if s.hello_ok {
        "Windows Hello will protect the key on this PC; your password stays as the fallback."
    } else {
        "Your password will protect the key on this PC."
    };
    auth_card(
        t,
        col()
            .gap(12.0)
            .child(label("title", "Your recovery phrase", H1, t.text))
            .child(label(
                "lede",
                "Beebeeb can't read your vault, so it can't unlock it for you either. Enter your 12-word recovery phrase once.",
                type_::BODY,
                t.text_secondary,
            ))
            .child(
                input("recovery-input", "Recovery phrase", "twelve words separated by spaces", &s.phrase, t)
                    .on_edit(|s: &mut State| &mut s.phrase)
                    .on_submit(|s: &mut State, _| s.submit_recovery()),
            )
            .child(label("recovery-hello", hello_line, type_::BODY, t.text_secondary))
            .child(problem(s, t))
            .child(primary("recovery-submit", if s.busy { "Unlocking…" } else { "Unlock" }, t).on_press(|s: &mut State| s.submit_recovery())),
    )
}

/// The lock screen: password, and Windows Hello where the PC has it.
fn locked(s: &State, t: &Theme) -> El {
    let mut c = col()
        .gap(12.0)
        .child(label("title", "Pass is locked", H1, t.text))
        .child(label("lede", "Your vault is encrypted on this device.", type_::BODY, t.text_secondary))
        .child(
            input("unlock-password", "Password", "Your Beebeeb password", &s.password, t)
                .on_edit(|s: &mut State| &mut s.password)
                .on_submit(|s: &mut State, _| s.submit_unlock()),
        )
        .child(problem(s, t))
        .child(primary("unlock-submit", if s.busy { "Unlocking…" } else { "Unlock" }, t).on_press(|s: &mut State| s.submit_unlock()));
    if s.hello_ok && s.keybag.as_ref().is_some_and(|k| k.has_hello()) {
        c = c.child(outline("unlock-hello", "Unlock with Windows Hello", t).on_press(|s: &mut State| s.unlock_hello()));
    }
    c = c.child(outline("unlock-sign-out", "Sign out", t).on_press(|s: &mut State| s.sign_out()));
    lock_card(t, c)
}


const FILTERS: [(&str, Option<ItemType>); 5] = [
    ("All items", None),
    ("Logins", Some(ItemType::Login)),
    ("Secure notes", Some(ItemType::Note)),
    ("Cards", Some(ItemType::Card)),
    ("Identities", Some(ItemType::Identity)),
];

fn nav(key: &str, words: &str, on: bool, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(8.0)
        .radius(7.0)
        .fill(if on { t.selection_row } else { t.sidebar_bg })
        .hover(t.hover)
        .focusable(true)
        .child(label(&format!("{key}-label"), words, type_::LIST_ITEM, t.text))
}

fn lock_label(s: &State) -> String {
    match s.auto_lock_secs() {
        Some(secs) => format!("Auto-lock: {} min", (secs / 60.0).round()),
        None => "Auto-lock: never".to_string(),
    }
}

fn vault(s: &State, t: &Theme) -> El {
    let Some(open) = &s.open else { return el() };
    debug_assert_eq!(AUTO_LOCK.len(), 4);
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
            let kind = *kind;
            nav(&format!("filter-{i}"), name, s.pane == Pane::Detail && s.filter == kind, t)
                .on_press(move |s: &mut State| s.set_filter(kind))
        }))
        .child(el().h(8.0))
        .child(nav("nav-new", "New item", s.pane == Pane::Edit, t).on_press(|s: &mut State| s.new_item()))
        .child(nav("nav-generator", "Generator", s.pane == Pane::Generator, t).on_press(|s: &mut State| s.open_generator()))
        .child(nav("nav-import", "Import", s.pane == Pane::Import, t).on_press(|s: &mut State| s.open_import()))
        .child(spacer())
        .child(match &s.note {
            Some(words) => label("side-note", words, type_::STATUS, t.text_secondary),
            None => el().h(0.0),
        })
        .child(if open.online {
            el().h(0.0)
        } else {
            outline("sync-now", "Sync now", t).on_press(|s: &mut State| s.resync())
        })
        .child(nav("auto-lock", &lock_label(s), false, t).on_press(|s: &mut State| s.cycle_auto_lock()))
        .child(outline("lock-now", "Lock now", t).on_press(|s: &mut State| s.lock()))
        .child(outline("sign-out", "Sign out", t).on_press(|s: &mut State| s.sign_out()));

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
                row()
                    .key(format!("row-{i}"))
                    .role("button")
                    .label(item.title.clone())
                    .h(48.0)
                    .px(14.0)
                    .fill(if on { t.selection_row } else { t.bg })
                    .hover(t.hover)
                    .focusable(true)
                    .gap(10.0)
                    .items_center()
                    .child(avatar(&format!("row-{i}-initial"), &item.title, 28.0, t))
                    .child(
                        col()
                            .justify_center()
                            .child(label(&format!("row-{i}-title"), &item.title, type_::ITEM_TITLE, t.text))
                            .child(label(&format!("row-{i}-sub"), &subtitle(item), type_::BODY, t.text_secondary)),
                    )
                    .on_press(move |s: &mut State| s.pick(i))
            })),
        );

    let pane = match s.pane {
        Pane::Detail => detail(s, t),
        Pane::Edit => editor(s, t),
        Pane::Generator => generator(s, t),
        Pane::Import => import(s, t),
    };
    let top = row()
        .h(52.0)
        .px(14.0)
        .gap(12.0)
        .items_center()
        .fill(t.bg)
        .child(
            row()
                .grow(1.0)
                .h(32.0)
                .px(10.0)
                .radius(8.0)
                .fill(t.field)
                .child(
                    text_input(&s.search, type_::SEARCH)
                        .key("vault-search".to_string())
                        .label("Search Pass".to_string())
                        .single_line()
                        .color(t.text)
                        .placeholder("Search Pass".to_string(), t.text_tertiary)
                        .grow(1.0)
                        .on_edit(|s: &mut State| &mut s.search),
                ),
        )
        .child(primary("top-new", "New item", t).on_press(|s: &mut State| s.new_item()));
    row().w_full().h_full().child(sidebar).child(col().grow(1.0).h_full().child(top).child(row().w_full().grow(1.0).child(list).child(pane)))
}

/// A square initial tile, as on the board's list rows and detail header.
fn avatar(key: &str, title: &str, size: f32, t: &Theme) -> El {
    let initial: String = title.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    row()
        .w(size)
        .h(size)
        .center()
        .radius(8.0)
        .fill(t.selection_row)
        .child(label(key, &initial, type_::LABEL, t.text_secondary))
}

/// The list's second line: the first plain field, never a secret.
fn subtitle(item: &beebeeb_pass::model::Item) -> String {
    item.fields
        .iter()
        .find(|f| f.kind != FieldKind::Hidden && !f.value.is_empty())
        .map_or_else(|| type_name(item.item_type).to_string(), |f| f.value.clone())
}

fn pane_frame(t: &Theme) -> El {
    col().grow(1.0).h_full().fill(t.surface).px(24.0).py(20.0).gap(12.0)
}

fn detail(s: &State, t: &Theme) -> El {
    let pane = pane_frame(t);
    let (Some(item), Some(i)) = (s.shown_item(), s.selected) else {
        return pane.center().child(label("detail-empty", "Select an item", type_::BODY, t.text_secondary));
    };
    let mut pane = pane
        .child(
            row()
                .gap(12.0)
                .items_center()
                .child(avatar("detail-initial", &item.title, 40.0, t))
                .child(label("detail-title", &item.title, type_::TITLE, t.text))
                .child(spacer())
                .child(outline("item-edit", "Edit", t).on_press(|s: &mut State| s.edit_item()))
                .child(
                    outline("item-delete", if s.confirm_delete { "Press again to delete" } else { "Delete" }, t)
                        .on_press(|s: &mut State| s.delete_item()),
                ),
        )
        .child(label("detail-type", type_name(item.item_type), type_::CAPTION, t.text_secondary));
    for (n, f) in item.fields.iter().enumerate() {
        let hidden = f.kind == FieldKind::Hidden && !s.revealed.contains(&f.id);
        let shown = if hidden { "••••••••••••".to_string() } else { f.value.clone() };
        let id = f.id.clone();
        let value = f.value.clone();
        let mut line = row()
            .gap(8.0)
            .items_center()
            .px(10.0)
            .py(5.0)
            .radius(6.0)
            .fill(t.field)
            .child(label(&format!("field-{n}-value"), &shown, if f.kind == FieldKind::Hidden { type_::META_MONO } else { type_::LIST_ITEM }, t.text))
            .child(spacer());
        if f.kind == FieldKind::Hidden {
            let words = if hidden { "Reveal" } else { "Hide" };
            line = line.child(outline(&format!("field-{n}-toggle"), words, t).on_press(move |s: &mut State| {
                s.touch();
                if !s.revealed.remove(&id) {
                    s.revealed.insert(id.clone());
                }
            }));
        }
        line = line.child(outline(&format!("field-{n}-copy"), "Copy", t).on_press_tx(move |s: &mut State, tx| {
            s.touch();
            copy_secret(tx, value.clone());
        }));
        pane = pane.child(
            col().gap(2.0).child(label(&format!("field-{n}-name"), &f.name, type_::CAPTION, t.text_secondary)).child(line),
        );
    }
    if let Some((code, left)) = s.totp_now() {
        let spaced = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code.clone() };
        pane = pane.child(
            col()
                .gap(2.0)
                .child(label("totp-name", "One-time password", type_::CAPTION, t.text_secondary))
                .child(
                    row()
                        .gap(12.0)
                        .child(label("totp-code", &spaced, type_::TITLE, t.text))
                        .child(label("totp-left", &format!("{left}s"), type_::BODY, t.text_secondary))
                        .child(spacer())
                        .child(outline("totp-copy", "Copy", t).on_press_tx(move |s: &mut State, tx| {
                            s.touch();
                            copy_secret(tx, code.clone());
                        })),
                ),
        );
    } else if item.totp.is_some() {
        pane = pane.child(label("totp-bad", "The one-time password secret can't be read.", type_::STATUS, crate::tokens::red_text(t.dark)));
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
    let _ = i;
    pane
}

fn editor(s: &State, t: &Theme) -> El {
    let d: &Draft = &s.draft;
    let mut body = col()
        .gap(10.0)
        .child(label(
            "edit-heading",
            if d.id.is_some() { "Edit item" } else { "New item" },
            type_::TITLE,
            t.text,
        ))
        .child(input("edit-title", "Title", "Name this item", &d.title, t).on_edit(|s: &mut State| &mut s.draft.title));
    for (n, f) in d.fields.iter().enumerate() {
        let hidden = f.kind == FieldKind::Hidden;
        let mut line = row()
            .gap(8.0)
            .child(
                col().w(150.0).child(
                    input(&format!("edit-f{n}-name"), "Name", "Name this field", &f.name, t)
                        .on_edit(move |s: &mut State| &mut s.draft.fields[n].name),
                ),
            )
            .child(
                col().grow(1.0).child(
                    input(&format!("edit-f{n}-value"), if hidden { "Secret" } else { "Value" }, "Value", &f.value, t)
                        .on_edit(move |s: &mut State| &mut s.draft.fields[n].value),
                ),
            );
        if hidden {
            line = line.child(outline(&format!("edit-f{n}-gen"), "Generate", t).on_press(move |s: &mut State| s.generate_into(n)));
        }
        line = line.child(outline(&format!("edit-f{n}-remove"), "Remove", t).on_press(move |s: &mut State| {
            s.touch();
            s.draft.remove_field(n);
        }));
        body = body.child(line);
    }
    body = body
        .child(
            row()
                .gap(8.0)
                .child(outline("edit-add-text", "Add field", t).on_press(|s: &mut State| s.draft.add_field(FieldKind::Text)))
                .child(outline("edit-add-secret", "Add secret", t).on_press(|s: &mut State| s.draft.add_field(FieldKind::Hidden))),
        )
        .child(input("edit-url", "Website", "https://", &d.url, t).on_edit(|s: &mut State| &mut s.draft.url))
        .child(
            input("edit-totp", "One-time password", "Base32 secret or otpauth:// link", &d.totp, t)
                .on_edit(|s: &mut State| &mut s.draft.totp),
        )
        .child(input("edit-notes", "Notes", "Anything else", &d.notes, t).on_edit(|s: &mut State| &mut s.draft.notes))
        .child(problem(s, t))
        .child(
            row()
                .gap(8.0)
                .child(primary("edit-save", "Save", t).on_press(|s: &mut State| s.save_item()))
                .child(outline("edit-cancel", "Cancel", t).on_press(|s: &mut State| s.cancel_edit())),
        );
    pane_frame(t).scroll(rune::ScrollSpec { stick_bottom: false }).child(body)
}

fn toggle(key: &str, words: &str, on: bool, t: &Theme) -> El {
    let el = if on { primary(key, words, t) } else { outline(key, words, t) };
    el.label(format!("{words}: {}", if on { "on" } else { "off" }))
}

fn generator(s: &State, t: &Theme) -> El {
    let o = s.gen_opts;
    let entropy = o.entropy_bits().map_or_else(|_| "Pick at least one kind of character.".to_string(), |b| format!("{b:.0} bits of entropy"));
    let out = if s.gen_out.is_empty() { "—".to_string() } else { s.gen_out.clone() };
    pane_frame(t)
        .child(label("gen-title", "Password generator", type_::TITLE, t.text))
        .child(label("gen-output", &out, type_::LIST_ITEM, t.text))
        .child(label("gen-entropy", &entropy, type_::CAPTION, t.text_secondary))
        .child(
            row()
                .gap(8.0)
                .child(label("gen-length", &format!("Length {}", o.length), type_::LIST_ITEM, t.text))
                .child(outline("gen-shorter", "−", t).on_press(|s: &mut State| {
                    s.gen_opts.length = s.gen_opts.length.saturating_sub(1).max(MIN_LEN);
                    s.regenerate();
                }))
                .child(outline("gen-longer", "+", t).on_press(|s: &mut State| {
                    s.gen_opts.length = (s.gen_opts.length + 1).min(MAX_LEN);
                    s.regenerate();
                })),
        )
        .child(
            row()
                .gap(8.0)
                .child(toggle("gen-lower", "a–z", o.lowercase, t).on_press(|s: &mut State| {
                    s.gen_opts.lowercase = !s.gen_opts.lowercase;
                    s.regenerate();
                }))
                .child(toggle("gen-upper", "A–Z", o.uppercase, t).on_press(|s: &mut State| {
                    s.gen_opts.uppercase = !s.gen_opts.uppercase;
                    s.regenerate();
                }))
                .child(toggle("gen-digits", "0–9", o.digits, t).on_press(|s: &mut State| {
                    s.gen_opts.digits = !s.gen_opts.digits;
                    s.regenerate();
                }))
                .child(toggle("gen-symbols", "#$%", o.symbols, t).on_press(|s: &mut State| {
                    s.gen_opts.symbols = !s.gen_opts.symbols;
                    s.regenerate();
                })),
        )
        .child(
            row()
                .gap(8.0)
                .child(primary("gen-again", "Generate", t).on_press(|s: &mut State| s.regenerate()))
                .child(outline("gen-copy", "Copy", t).on_press_tx(|s: &mut State, tx| {
                    s.touch();
                    if !s.gen_out.is_empty() {
                        copy_secret(tx, s.gen_out.clone());
                    }
                })),
        )
}

fn import(s: &State, t: &Theme) -> El {
    let mut body = pane_frame(t)
        .child(label("imp-title", "Import", type_::TITLE, t.text))
        .child(label(
            "imp-lede",
            "Choose the export file's format and where it is. It is read on this PC and nothing is sent anywhere.",
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(row().gap(8.0).children(FORMATS.iter().enumerate().map(|(i, (f, name))| {
            let f = *f;
            toggle(&format!("imp-fmt-{i}"), name, s.import_format == f, t).on_press(move |s: &mut State| {
                s.touch();
                s.import_format = f;
                s.import_preview = None;
            })
        })))
        .child(
            input("imp-path", "File", "C:\\Users\\you\\Downloads\\export.json", &s.import_path, t)
                .on_edit(|s: &mut State| &mut s.import_path)
                .on_submit(|s: &mut State, _| s.preview_import()),
        )
        .child(primary("imp-preview", "Preview", t).on_press(|s: &mut State| s.preview_import()));
    if let Some(note) = &s.import_note {
        body = body.child(label("imp-note", note, type_::STATUS, t.text_secondary));
    }
    if let Some(p) = &s.import_preview {
        let pv = &p.preview;
        body = body
            .child(label(
                "imp-counts",
                &format!(
                    "{} to import: {} logins, {} notes, {} cards, {} identities",
                    pv.total(),
                    pv.login,
                    pv.note,
                    pv.card,
                    pv.identity
                ),
                type_::LIST_ITEM,
                t.text,
            ))
            .child(label("imp-skipped", &format!("{} skipped", pv.skipped.len()), type_::CAPTION, t.text_secondary));
        body = body.child(
            col().gap(2.0).children(pv.skipped.iter().take(20).enumerate().map(|(n, k)| {
                label(&format!("imp-skip-{n}"), &format!("{}: {}", k.label, k.reason), type_::BODY, t.text_secondary)
            })),
        );
        if pv.total() > 0 {
            body = body.child(
                primary("imp-confirm", &format!("Import {} items", pv.total()), t).on_press(|s: &mut State| s.confirm_import()),
            );
        }
    }
    body.scroll(rune::ScrollSpec { stick_bottom: false })
}

/// The quick-access panel: search, then copy a password or username without leaving the keyboard.
fn quick(s: &State, t: &Theme) -> El {
    let matches = s.quick_matches();
    let mut list = col().gap(2.0);
    for &i in &matches {
        let Some((_, item)) = s.open.as_ref().and_then(|o| o.items.get(i)) else { continue };
        let mut line = row()
            .key(format!("quick-{i}"))
            .h(44.0)
            .px(10.0)
            .gap(8.0)
            .radius(7.0)
            .fill(t.bg)
            .child(
                col()
                    .grow(1.0)
                    .justify_center()
                    .child(label(&format!("quick-{i}-title"), &item.title, type_::ITEM_TITLE, t.text))
                    .child(label(&format!("quick-{i}-sub"), &subtitle(item), type_::BODY, t.text_secondary)),
            );
        if s.copy_value(i, false).is_some() {
            line = line.child(outline(&format!("quick-{i}-user"), "Copy user", t).on_press_tx(move |s: &mut State, tx| {
                s.touch();
                if let Some(v) = s.copy_value(i, false) {
                    copy_secret(tx, v);
                }
            }));
        }
        if s.copy_value(i, true).is_some() {
            line = line.child(outline(&format!("quick-{i}-pw"), "Copy password", t).on_press_tx(move |s: &mut State, tx| {
                s.touch();
                if let Some(v) = s.copy_value(i, true) {
                    copy_secret(tx, v);
                }
                s.close_quick(tx);
            }));
        }
        list = list.child(line);
    }
    if matches.is_empty() {
        list = list.child(label("quick-none", "Nothing matches.", type_::BODY, t.text_secondary));
    }
    col().w_full().h_full().fill(t.surface).px(16.0).py(16.0).gap(12.0)
        .child(label("quick-title", "Quick access", type_::TITLE, t.text))
        .child(
            input("quick-search", "Search", "Title or website", &s.quick_query, t)
                .on_edit(|s: &mut State| &mut s.quick_query)
                .on_submit(|s: &mut State, tx| {
                    let first = s.quick_matches().first().and_then(|&i| s.copy_value(i, true));
                    if let Some(v) = first {
                        copy_secret(tx, v);
                        s.close_quick(tx);
                    }
                })
                .autofocus(),
        )
        .child(list)
        .child(spacer())
        .child(
            row()
                .child(label("quick-hint", "Enter copies the first password · Esc closes", type_::CAPTION, t.text_secondary))
                .child(spacer())
                .child(outline("quick-close", "Close", t).on_press_tx(|s: &mut State, tx| s.close_quick(tx))),
        )
}
