//! The quick area of the screens.

#[allow(unused_imports)]
use super::*;

/// The quick-access panel: search, then copy a password or username without leaving the keyboard.
pub(super) fn quick(s: &State, t: &Theme) -> El {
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
        for (what, name) in quick_actions(item) {
            let key = match what {
                QuickCopy::User => "user".to_string(),
                QuickCopy::Password => "pw".to_string(),
                QuickCopy::Totp => "totp".to_string(),
                QuickCopy::Field(n) => format!("f{n}"),
            };
            line = line.child(outline(&format!("quick-{i}-{key}"), &name, t).on_press_tx(move |s: &mut State, tx| {
                s.touch();
                if let Some(v) = s.quick_value(i, what) {
                    copy_secret(tx, v);
                }
                if what != QuickCopy::User {
                    s.close_quick(tx);
                }
            }));
        }
        #[cfg(target_os = "macos")]
        if matches!(item.item_type, ItemType::Login) {
            line = line.child(outline(&format!("quick-{i}-fill"), "Fill", t).on_press_tx(move |s: &mut State, tx| {
                s.quick_fill(i, tx);
            }));
        }
        list = list.child(line);
    }
    if matches.is_empty() {
        list = list.child(label("quick-none", "Nothing matches.", type_::BODY, t.text_secondary));
    }
    #[cfg(target_os = "macos")]
    let notice = super::super::app::quick::typing::needs_permission().then(|| {
        row()
            .gap(8.0)
            .child(label("quick-ax", "Allow Accessibility to type into other apps. The password was copied instead.", type_::CAPTION, t.text_secondary))
            .child(outline("quick-ax-open", "Open Settings", t).on_press(|_s: &mut State| super::super::app::quick::typing::ask_permission()))
    });
    #[cfg(not(target_os = "macos"))]
    let notice: Option<El> = None;
    col().w_full().h_full().fill(t.surface).px(16.0).py(16.0).gap(12.0)
        .child(label("quick-title", "Quick access", type_::TITLE, t.text))
        .children(notice)
        .child(
            input("quick-search", "Search", "Title or website", &s.quick_query, t)
                .on_edit(|s: &mut State| &mut s.quick_query)
                .on_submit(|s: &mut State, tx| {
                    #[cfg(target_os = "macos")]
                    if let Some(&i) = s.quick_matches().first() {
                        if s.open.as_ref().and_then(|o| o.items.get(i)).is_some_and(|(_, it)| matches!(it.item_type, ItemType::Login))
                            && s.quick_fill(i, tx)
                        {
                            return;
                        }
                    }
                    let first = s.quick_matches().first().and_then(|&i| s.copy_value(i, true));
                    if let Some(v) = first {
                        copy_secret(tx, v);
                        s.close_quick(tx);
                    }
                })
                .autofocus(),
        )
        .child(list)
        .child(
            row()
                .gap(8.0)
                .child(outline("quick-generate", "Generate a password", t).on_press(|s: &mut State| s.quick_generate()))
                .children((!s.quick_gen.is_empty()).then(|| {
                    row()
                        .gap(8.0)
                        .child(label("quick-gen-out", &s.quick_gen, type_::BODY, t.text))
                        .child(outline("quick-gen-copy", "Copy", t).on_press_tx(|s: &mut State, tx| {
                            copy_secret(tx, s.quick_gen.clone());
                            s.close_quick(tx);
                        }))
                })),
        )
        .child(spacer())
        .child(
            row()
                .child(label("quick-hint", if cfg!(target_os = "macos") { "Enter fills the first login · Esc closes" } else { "Enter copies the first password · Esc closes" }, type_::CAPTION, t.text_secondary))
                .child(spacer())
                .child(outline("quick-close", "Close", t).on_press_tx(|s: &mut State, tx| s.close_quick(tx))),
        )
}
