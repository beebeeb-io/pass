//! The quick area of the screens.

#[allow(unused_imports)]
use super::*;

/// A compact action for a quick-access row: short visible words, the full action as its accessible label.
fn chip(key: &str, name: &str, t: &Theme) -> El {
    let short = name.strip_prefix("Copy ").map(|w| {
        let mut c = w.chars();
        c.next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or_default()
    });
    let short = short.as_deref().unwrap_or(name);
    row()
        .key(key.to_string())
        .role("button")
        .label(name.to_string())
        .h(24.0)
        .px(8.0)
        .center()
        .radius(5.0)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            short,
            type_::CAPTION,
            t.text,
        ))
}

/// The quick-access panel: search, then copy a password or username without leaving the keyboard.
pub(super) fn quick(s: &State, t: &Theme) -> El {
    #[cfg(target_os = "macos")]
    super::super::app::quick::place_panel();
    let matches = s.quick_matches();
    let locked = s.open.is_none();
    let mut list = col().gap(2.0);
    for &i in &matches {
        let Some((id, item)) = s.open.as_ref().and_then(|o| o.items.get(i)) else {
            continue;
        };
        // The buttons keep the item's id: a refresh can move the list under the press.
        let id = *id;
        let mut line = row()
            .key(format!("quick-{i}"))
            .h(40.0)
            .px(8.0)
            .gap(8.0)
            .radius(7.0)
            .fill(t.bg)
            .child(
                col()
                    .grow(1.0)
                    .justify_center()
                    .child(label(
                        &format!("quick-{i}-title"),
                        &item.title,
                        type_::ITEM_TITLE,
                        t.text,
                    ))
                    .child(label(
                        &format!("quick-{i}-sub"),
                        &subtitle(item),
                        type_::BODY,
                        t.text_secondary,
                    )),
            );
        for (what, name) in quick_actions(item) {
            let key = match what {
                QuickCopy::User => "user".to_string(),
                QuickCopy::Password => "pw".to_string(),
                QuickCopy::Totp => "totp".to_string(),
                QuickCopy::Field(n) => format!("f{n}"),
            };
            line = line.child(chip(&format!("quick-{i}-{key}"), &name, t).on_press_tx(
                move |s: &mut State, tx| {
                    s.touch();
                    let Some(i) = s.place_of(id) else { return };
                    if what == QuickCopy::Password && s.is_entry(i) {
                        s.close_quick(tx);
                        return s.ask_for_entry(i);
                    }
                    if let Some(v) = s.quick_value(i, what) {
                        copy_secret(tx, v);
                        crate::usage::record(s, i);
                    }
                    if what != QuickCopy::User {
                        s.close_quick(tx);
                    }
                },
            ));
        }
        #[cfg(target_os = "macos")]
        if matches!(item.item_type, ItemType::Login)
            && !beebeeb_pass::entry_guard::is_protected(item)
        {
            line = line.child(chip(&format!("quick-{i}-fill"), "Fill", t).on_press_tx(
                move |s: &mut State, tx| {
                    if let Some(i) = s.place_of(id) {
                        s.quick_fill(i, tx);
                    }
                },
            ));
        }
        list = list.child(line);
    }
    if locked {
        list = list.child(label(
            "quick-locked",
            "Your vault is locked. Unlock it to search.",
            type_::BODY,
            t.text_secondary,
        ));
    } else if matches.is_empty() {
        list = list.child(label(
            "quick-none",
            "Nothing matches.",
            type_::BODY,
            t.text_secondary,
        ));
    }
    #[cfg(target_os = "macos")]
    let notice = super::super::app::quick::typing::needs_permission().then(|| {
        row()
            .gap(8.0)
            .child(label(
                "quick-ax",
                "Allow Accessibility to type into other apps. The password was copied instead.",
                type_::CAPTION,
                t.text_secondary,
            ))
            .child(
                chip("quick-ax-open", "Open Settings", t)
                    .on_press(|_s: &mut State| super::super::app::quick::typing::ask_permission()),
            )
    });
    #[cfg(not(target_os = "macos"))]
    let notice: Option<El> = None;
    col()
        .w_full()
        .h_full()
        .fill(t.surface)
        .px(12.0)
        .py(12.0)
        .gap(8.0)
        .child(
            field(
                text_input(&s.quick_query, type_::LIST_ITEM)
                    .on_edit(|s: &mut State| &mut s.quick_query)
                    .on_submit(|s: &mut State, tx: &mut rune::Tx| {
                        // Enter on the key entry opens it and asks who you are; nothing is copied.
                        if let Some(&i) = s.quick_matches().first()
                            && s.is_entry(i)
                        {
                            s.close_quick(tx);
                            return s.ask_for_entry(i);
                        }
                        #[cfg(target_os = "macos")]
                        if let Some(&i) = s.quick_matches().first()
                            && s.open
                                .as_ref()
                                .and_then(|o| o.items.get(i))
                                .is_some_and(|(_, it)| matches!(it.item_type, ItemType::Login))
                            && s.quick_fill(i, tx)
                        {
                            return;
                        }
                        let first = s
                            .quick_matches()
                            .first()
                            .and_then(|&i| s.copy_value(i, true));
                        if let Some(v) = first {
                            copy_secret(tx, v);
                            if let Some(&i) = s.quick_matches().first() {
                                crate::usage::record(s, i);
                            }
                            s.close_quick(tx);
                        }
                    })
                    .on_key(|s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
                        if ev.key == rune::Key::Escape {
                            s.close_quick(tx);
                            return true;
                        }
                        false
                    }),
                "quick-search",
                "Search",
                "Title, user name or website",
                t,
            )
            .autofocus(),
        )
        .child(list)
        .child(
            row()
                .gap(8.0)
                .child(
                    chip("quick-generate", "Generate a password", t)
                        .on_press(|s: &mut State| s.quick_generate()),
                )
                .children((!s.quick_gen.is_empty()).then(|| {
                    row()
                        .gap(8.0)
                        .child(label("quick-gen-out", &s.quick_gen, type_::BODY, t.text))
                        .child(chip("quick-gen-copy", "Copy", t).on_press_tx(
                            |s: &mut State, tx| {
                                copy_secret(tx, s.quick_gen.clone());
                                s.close_quick(tx);
                            },
                        ))
                })),
        )
        .child(spacer())
        // The notice sits in the footer, below the rows, so it never moves the click targets.
        .children(notice)
        .child(
            row()
                .child(label(
                    "quick-hint",
                    if cfg!(target_os = "macos") {
                        "Enter fills the first login · Esc closes"
                    } else {
                        "Enter copies the first password · Esc closes"
                    },
                    type_::CAPTION,
                    t.text_secondary,
                ))
                .child(spacer())
                .child(
                    chip("quick-close", "Close", t)
                        .on_press_tx(|s: &mut State, tx| s.close_quick(tx)),
                ),
        )
}
