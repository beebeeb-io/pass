//! The browser extension area of the screens: the pairing prompt (over any unlocked screen) and the
//! Settings page listing the paired browsers.

#[allow(unused_imports)]
use super::*;

use super::settings::{group, item_row, page_title};

/// The name of the browser an extension says it runs in; None for one we do not know.
fn browser_title(id: &str) -> Option<&'static str> {
    match id {
        "edge" => Some("Microsoft Edge"),
        "chrome" => Some("Google Chrome"),
        "firefox" => Some("Firefox"),
        _ => None,
    }
}

/// The prompt a browser's pairing raises: its name, the 6-digit code to compare, Confirm or Not me.
pub(super) fn pair_card(s: &State, t: &Theme) -> Option<El> {
    let p = s.pair_prompt()?;
    let spaced = format!(
        "{} {}",
        &p.code[..p.code.len().min(3)],
        p.code.get(3..).unwrap_or("")
    );
    let title = match browser_title(&p.browser) {
        Some(name) => format!("Pair the browser extension in {name}?"),
        None => "Pair the browser extension?".to_string(),
    };
    Some(
        col()
            .w_full()
            .px(16.0)
            .py(12.0)
            .gap(8.0)
            .fill(t.paper)
            .border(1.0, t.card_border)
            .child(label("pair-title", &title, type_::LABEL, t.text))
            .child(
                label("pair-lede", "Check that this code is the one shown in the browser extension. Only confirm if you just started this.", type_::BODY, t.text_secondary)
                    .wrap(),
            )
            .child(label("pair-code", &spaced, type_::TITLE, t.text))
            .child(
                row()
                    .gap(8.0)
                    .child(primary("pair-yes", "Confirm", t).on_press(|s: &mut State| s.browser_confirm(true)))
                    .child(outline("pair-no", "Not me", t).on_press(|s: &mut State| s.browser_confirm(false))),
            ),
    )
}

/// The question a browser sign-out raises while an item is being typed: save it and sign out, or sign out without
/// saving. The focus starts on saving, and Escape leaves the question open. It closes by itself when Pass was locked
/// meanwhile (and signs out then), or after a minute.
pub(super) fn sign_out_question(s: &State, t: &Theme) -> Option<El> {
    if !s.browser_sign_out_ask_open() {
        return None;
    }
    Some(super::item::ask_dialog_with(
        "You signed out in your browser.".to_string(),
        "Save this item before Pass signs out here?",
        "Save and sign out",
        "Sign out without saving",
        State::browser_sign_out_without,
        State::browser_sign_out_save,
        State::browser_sign_out_wait,
        true,
        t,
    ))
}

/// Settings > Autofill: the paired browser extensions, each with Remove.
pub(super) fn view(s: &State, t: &Theme) -> El {
    let list = s.browsers.as_ref().map(|b| b.paired()).unwrap_or_default();
    let body = if list.is_empty() {
        label(
            "browsers-empty",
            "No browser extension is paired with this app.",
            type_::BODY,
            t.text_secondary,
        )
    } else {
        group(
            list.iter()
                .map(|b| {
                    let id = b.pair_id;
                    let name = browser_title(&b.browser).unwrap_or("Browser");
                    item_row(
                        &format!("browser-{id}"),
                        name,
                        Some("Browser extension"),
                        outline(&format!("browser-{id}-remove"), "Remove", t)
                            .on_press(move |s: &mut State| s.browser_remove(id)),
                        false,
                        t,
                    )
                })
                .collect(),
            t,
        )
    };
    col()
        .gap(10.0)
        .child(page_title(
            "browsers-title",
            "Autofill",
            Some("A paired browser extension unlocks, locks and signs out together with this app. Your password never leaves the app."),
            t,
        ))
        .child(body)
}
