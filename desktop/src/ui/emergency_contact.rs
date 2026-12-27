//! The page of a trusted contact of yours who is confirmed or whose access is open: one-time codes, taking the access
//! back, and the questions before it. No logic here: every answer comes from `app::emergency`.

use super::emergency::{close, problem_line};
use super::travel::{callout, page};
use super::*;
use crate::app::emergency::{Ask, Step};
use crate::flow::emergency::{address, initials, sub_words};
use beebeeb_pass::emergency::Grant;

/// What was just done, when there is something to say.
pub(super) fn notice_line(s: &State, t: &Theme) -> Option<El> {
    let words = s.emergency.notice.as_ref()?;
    Some(label("emergency-notice", words, type_::STATUS, t.text).wrap())
}

/// A button for a step that takes a while: nothing to press, and it looks like that, while a job runs.
pub(super) fn step_button(button: El, s: &State, press: impl Fn(&mut State) + 'static) -> El {
    if s.busy {
        button
            .hover(rune::Color::TRANSPARENT)
            .press(rune::Color::TRANSPARENT)
            .focusable(false)
            .disabled(true)
            .opacity(super::account::DIM)
    } else {
        button.on_press(press)
    }
}

/// Whether a contact gets the one-time codes, with the button to change it, which is not there while the plan has ended.
/// Nothing when that is not known; with travel mode on it says why.
pub(super) fn codes_card(s: &State, g: &Grant, t: &Theme) -> Option<El> {
    let (words, change) = match g.codes {
        Some(false) => (
            format!("{} can't use your one-time codes yet.", g.email),
            Some(("codes-include", "Include one-time codes", Ask::Include)),
        ),
        Some(true) => (
            "Including one-time codes.".to_string(),
            Some(("codes-leave-out", "Leave out one-time codes", Ask::LeaveOut)),
        ),
        None if g.travel => (
            "Travel mode is on. Turn it off to see or change this.".to_string(),
            None,
        ),
        None => return None,
    };
    let change = change.filter(|_| !s.plan_ended());
    Some(
        row()
            .key("codes-card")
            .items_center()
            .gap(10.0)
            .px(14.0)
            .py(12.0)
            .radius(10.0)
            .fill(t.paper)
            .border(1.0, t.card_border)
            .child(
                col()
                    .w(0.0)
                    .grow(1.0)
                    .gap(2.0)
                    .child(label(
                        "codes-title",
                        "One-time codes",
                        type_::BODY_SEMI,
                        t.text,
                    ))
                    .child(label("codes-body", &words, type_::BODY, t.text_secondary).wrap()),
            )
            .children(change.map(|(key, button, ask)| {
                let words = if s.emergency.runs(Step::Codes, &g.id) {
                    "Working…"
                } else {
                    button
                };
                step_button(outline(key, words, t), s, move |s: &mut State| {
                    s.emergency_ask(ask)
                })
            })),
    )
}

/// The end of the page of a contact of yours: Back, and Remove contact, also while the plan has ended.
pub(super) fn last_line(key: &str, s: &State, g: &Grant, t: &Theme) -> El {
    let runs = s.emergency.runs(Step::Remove, &g.id);
    let words = if runs {
        "Removing…"
    } else {
        "Remove contact"
    };
    let id = g.id.clone();
    row()
        .w_full()
        .items_center()
        .child(
            outline(&format!("{key}-back"), "Back", t).on_press(|s: &mut State| s.emergency_back()),
        )
        .child(spacer())
        .child(red_step(
            red_link(&format!("{key}-end"), words, "Remove contact", t),
            runs,
            move |s: &mut State| s.emergency_ask_end(Ask::Remove, id.clone()),
        ))
}

pub(super) fn contact(s: &State, g: &Grant, t: &Theme) -> El {
    let open = g.status == "released";
    let head = if open {
        format!("{} can open your vault", g.email)
    } else {
        g.email.clone()
    };
    let body = col()
        .gap(12.0)
        .child(
            row()
                .items_center()
                .gap(12.0)
                .child(avatar("contact-avatar", &initials(&g.email), 40.0, t))
                .child(
                    col()
                        .w(0.0)
                        .grow(1.0)
                        .child(
                            label("contact-who", &head, type_::BODY_SEMI, t.text).wrap_anywhere(),
                        )
                        .children((!open).then(|| {
                            label("contact-wait", &sub_words(g), type_::BODY, t.text_secondary)
                        })),
                ),
        )
        .children(open.then(|| {
            callout(
                "contact-open",
                "Access is open",
                "They can view your vault now, read-only.",
                t.field,
                t,
            )
        }))
        .children(codes_card(s, g, t))
        .children(notice_line(s, t))
        .child(problem_line(s, t))
        .children(open.then(|| {
            let words = if s.emergency.runs(Step::Revoke, &g.id) {
                "Revoking…"
            } else {
                "Revoke access"
            };
            step_button(
                super::account::destructive("contact-revoke", words, true, t),
                s,
                |s: &mut State| s.emergency_ask(Ask::Revoke),
            )
        }))
        .child(last_line("contact", s, g, t));
    page(
        "emergency",
        "Emergency access",
        Some("Someone you trust, if you can't."),
        close(t),
        body,
        t,
    )
}

/// The question that is open over the page of a contact or over the list.
pub(super) fn question(s: &State, t: &Theme) -> Option<El> {
    if s.screen != Screen::Emergency {
        return None;
    }
    let (ask, g) = s.emergency.question()?;
    let who = &g.email;
    let (title, body, go) = match ask {
        Ask::Include => (
            "Include one-time codes?".to_string(),
            format!(
                "When your vault is open for {who}, they can also use the one-time codes in it. With a password and a code they can sign in to those accounts."
            ),
            "Include codes",
        ),
        Ask::LeaveOut => (
            "Leave out one-time codes?".to_string(),
            format!(
                "{who} no longer gets a code for your accounts. Your passwords stay part of it."
            ),
            "Leave out codes",
        ),
        Ask::Revoke => (
            format!("Revoke {who}'s access?"),
            "They can no longer open your vault. They stay your trusted contact and can ask again."
                .to_string(),
            "Revoke access",
        ),
        Ask::Remove => (
            format!("Remove {}?", address(g).unwrap_or("this contact")),
            "They will no longer be able to ask for access to your vault. You can invite them again later."
                .to_string(),
            "Remove contact",
        ),
        Ask::Stop => (
            format!(
                "Stop being a trusted contact for {}?",
                address(g).unwrap_or("this person")
            ),
            "You can no longer ask for access to their vault.".to_string(),
            "Stop being a contact",
        ),
    };
    Some(ask_dialog(
        title,
        &body,
        go,
        "Cancel",
        State::emergency_ask_cancel,
        State::emergency_ask_yes,
        t,
    ))
}
