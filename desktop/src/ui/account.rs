//! The account area of the screens: Account, Security, Devices and sessions, and the delete-account steps.

#[allow(unused_imports)]
use super::*;

use super::settings::{chevron, group, item_row, page_title, section_label, shell, value};
use crate::app::account::{Confirm, Section, ago, delete_ready, initials};
use crate::app::{now_ms, settings::lock_words};
use crate::tokens::red_fill;

pub(super) fn view(s: &State, t: &Theme) -> El {
    let page = match s.acct.section {
        Section::Security => security(s, t),
        Section::Devices => devices(s, t),
        Section::DeleteWarn => delete_warn(s, t),
        Section::DeleteType => delete_type(s, t),
        _ => account(s, t),
    };
    let body = shell(s, t, page);
    if s.acct.section == Section::DeleteType && s.acct.step_up {
        // The "Confirm it's you" card sits over the page.
        return col()
            .w_full()
            .h_full()
            .child(el().w_full().h_full().child(body))
            .child(step_up_card(s, t));
    }
    body
}

fn err(s: &State, t: &Theme) -> El {
    match s.acct.problem {
        Some(words) => label(
            "acct-problem",
            words,
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        )
        .wrap(),
        None => el().h(0.0),
    }
}

fn badge(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .h(18.0)
        .px(8.0)
        .radius(9.0)
        .fill(t.selection_row)
        .center()
        .child(label(
            &format!("{key}-label"),
            words,
            type_::BADGE,
            t.text_secondary,
        ))
}

fn note(key: &str, words: &str, t: &Theme) -> El {
    el().px(14.0)
        .child(label(key, words, type_::BODY, t.text_secondary).wrap())
}

fn account(s: &State, t: &Theme) -> El {
    let email = s.account_email();
    let card = row()
        .w_full()
        .radius(10.0)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .px(14.0)
        .py(14.0)
        .gap(12.0)
        .items_center()
        .child(
            row()
                .w(40.0)
                .h(40.0)
                .radius(20.0)
                .fill(t.selection_row)
                .center()
                .child(label(
                    "acct-initials",
                    &initials(email),
                    type_::LABEL,
                    t.text_secondary,
                )),
        )
        .child(label("acct-email", email, type_::META_MONO, t.text));
    col()
        .gap(10.0)
        .child(page_title("account-title", "Account", None, t))
        .child(card)
        .child(section_label("recovery-label", "Master key", t))
        .child(group(vec![item_row("recovery-row", "Master key", Some("Shown once at sign-up"), el().h(0.0), false, t)], t))
        .child(note("recovery-note", "We can't show it again. Keep the 12 words of your master key on paper or in a password manager.", t))
        .child(section_label("uses-label", "This account uses", t))
        .child(group(vec![item_row("uses-pass", "Pass", None, badge("uses-pass-badge", "This app", t), false, t)], t))
        .child(note("uses-note", "One account and one master key for every Beebeeb product; each keeps its own encryption keys.", t))
        .child(section_label("pass-label", "Pass", t))
        .child(group(
            vec![item_row("acct-autolock", "Auto-lock", None, row().gap(8.0).child(value("acct-autolock-value", &lock_words(s.auto_lock_secs()), t)).child(chevron("acct-autolock-chev", t)), false, t)
                .on_press(|s: &mut State| s.open_section(Section::AutoLock))],
            t,
        ))
}

fn confirm_card(s: &State, t: &Theme) -> El {
    let Some(c) = &s.acct.confirm else {
        return el().h(0.0);
    };
    let (title, lede, yes) = match c {
        Confirm::Device { name, .. } => (
            format!("Sign out {name}?"),
            "That device will need your password to sign in again.".to_string(),
            "Sign out",
        ),
        Confirm::ThisApp => (
            "Sign out of Pass?".to_string(),
            format!(
                "{} forgets your account and its local copy. The other Beebeeb apps stay signed in.",
                crate::platform::device_name_cap()
            ),
            "Sign out",
        ),
        Confirm::AllApps => (
            "Sign out of all Beebeeb apps?".to_string(),
            "Every device and app signed in to your account is signed out, including this one."
                .to_string(),
            "Sign out of all",
        ),
    };
    let offer_copy = matches!(c, Confirm::ThisApp) && !s.is_local();
    let keep_copy = offer_copy && s.downgrade.keep_copy;
    col()
        .w_full()
        .radius(10.0)
        .fill(t.paper)
        .border(1.0, t.card_border)
        .px(14.0)
        .py(14.0)
        .gap(8.0)
        .child(label("confirm-title", &title, type_::LABEL, t.text))
        .child(label("confirm-lede", &lede, type_::BODY, t.text_secondary).wrap())
        .child(if offer_copy {
            row()
                .gap(8.0)
                .items_center()
                .child(
                    super::travel::toggle(
                        "confirm-keep-copy",
                        "Keep a copy on this PC as an offline vault",
                        keep_copy,
                        t,
                    )
                    .on_press(|s: &mut State| s.toggle_keep_copy()),
                )
                .child(label(
                    "confirm-keep-copy-label",
                    "Keep a copy on this PC as an offline vault",
                    type_::BODY,
                    t.text,
                ))
        } else {
            el().h(0.0)
        })
        .child(
            row()
                .gap(8.0)
                .child(
                    outline("confirm-cancel", "Cancel", t)
                        .on_press(|s: &mut State| s.cancel_confirm()),
                )
                .child(
                    destructive("confirm-yes", yes, true, t).on_press(move |s: &mut State| {
                        if keep_copy {
                            s.sign_out_keeping_a_copy()
                        } else {
                            s.accept_confirm()
                        }
                    }),
                ),
        )
}

fn destructive(key: &str, words: &str, enabled: bool, t: &Theme) -> El {
    let fill = if enabled {
        red_fill()
    } else {
        red_fill().alpha(0.45)
    };
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(6.0)
        .fill(fill)
        .focusable(enabled)
        .child(label(&format!("{key}-label"), words, type_::LABEL, t.white))
}

fn security(s: &State, t: &Theme) -> El {
    let count = s
        .acct
        .sessions
        .as_ref()
        .map(|l| l.len().to_string())
        .unwrap_or_default();
    col()
        .gap(10.0)
        .child(page_title("security-title", "Security", None, t))
        .child(section_label("devices-label", "Devices", t))
        .child(group(
            vec![item_row("sec-devices", "Devices and sessions", None, row().gap(8.0).child(value("sec-devices-count", &count, t)).child(chevron("sec-devices-chev", t)), false, t)
                .on_press(|s: &mut State| s.open_section(Section::Devices))],
            t,
        ))
        .child(section_label("signout-label", "Sign out", t))
        .child(group(
            vec![
                item_row("sec-sign-out", "Sign out of Pass", None, el().h(0.0), true, t).on_press(|s: &mut State| s.ask(Confirm::ThisApp)),
                item_row("sec-sign-out-all", "Sign out of all Beebeeb apps", Some("On every device"), el().h(0.0), true, t)
                    .on_press(|s: &mut State| s.ask(Confirm::AllApps)),
            ],
            t,
        ))
        .child(note("signout-note", &format!("Signing out of Pass signs out Pass on {} only. The other Beebeeb apps stay signed in.", crate::platform::device_name()), t))
        .child(confirm_card(s, t))
        .child(err(s, t))
        .child(section_label("delete-label", "Delete", t))
        .child(group(
            vec![item_row("sec-delete", "Delete your Beebeeb account", None, chevron("sec-delete-chev", t), true, t)
                .on_press(|s: &mut State| s.open_section(Section::DeleteWarn))],
            t,
        ))
        .child(note("delete-note", "Permanently destroys your encryption keys and all data. This cannot be undone.", t))
}

fn devices(s: &State, t: &Theme) -> El {
    let now = now_ms();
    let body = match &s.acct.sessions {
        None if s.acct.problem.is_some() => el().h(0.0),
        None => label(
            "devices-loading",
            "Loading your devices…",
            type_::BODY,
            t.text_secondary,
        ),
        Some(list) if list.is_empty() => label(
            "devices-empty",
            "No other devices are signed in.",
            type_::BODY,
            t.text_secondary,
        ),
        Some(list) => group(
            list.iter()
                .enumerate()
                .map(|(i, d)| {
                    let name = if d.device_name.is_empty() {
                        "Unnamed device"
                    } else {
                        d.device_name.as_str()
                    };
                    let seen = if d.current {
                        "now".to_string()
                    } else {
                        ago(now, d.last_seen_at)
                    };
                    let sub = [d.client.as_str(), seen.as_str()]
                        .iter()
                        .filter(|p| !p.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let trailing = if d.current {
                        badge(
                            &format!("dev-{i}-this"),
                            &crate::platform::device_name_cap(),
                            t,
                        )
                    } else {
                        let (id, nm) = (d.id.clone(), name.to_string());
                        outline(&format!("dev-{i}-out"), "Sign out", t).on_press(
                            move |s: &mut State| s.ask_sign_out_device(id.clone(), nm.clone()),
                        )
                    };
                    item_row(&format!("dev-{i}"), name, Some(&sub), trailing, false, t)
                })
                .collect(),
            t,
        ),
    };
    let others = s
        .acct
        .sessions
        .as_ref()
        .is_some_and(|l| l.iter().any(|d| !d.current));
    let mut c = col()
        .gap(10.0)
        .child(page_title(
            "devices-title",
            "Devices and sessions",
            Some("Every device that is signed in to your account."),
            t,
        ))
        .child(body)
        .child(confirm_card(s, t))
        .child(err(s, t));
    if s.open.is_some() {
        c = c.child(
            row().child(
                outline("dev-approve", "Approve a new device", t)
                    .on_press(|s: &mut State| s.open_link_approve()),
            ),
        );
    }
    if others {
        c = c.child(
            row().child(
                outline("dev-out-others", "Sign out everywhere else", t)
                    .on_press(|s: &mut State| s.sign_out_others()),
            ),
        );
    }
    c
}

fn delete_warn(_s: &State, t: &Theme) -> El {
    col()
        .gap(10.0)
        .child(page_title(
            "del-title",
            "Delete your Beebeeb account",
            Some("This removes everything, in every Beebeeb product."),
            t,
        ))
        .child(group(
            vec![
                item_row(
                    "del-1",
                    "Your encryption keys",
                    Some("Destroyed. Nobody, including us, can get them back."),
                    el().h(0.0),
                    false,
                    t,
                ),
                item_row(
                    "del-2",
                    "Everything you stored",
                    Some("Your vaults, files and settings are erased."),
                    el().h(0.0),
                    false,
                    t,
                ),
                item_row(
                    "del-3",
                    "Your sign-ins",
                    Some("Every device and app is signed out."),
                    el().h(0.0),
                    false,
                    t,
                ),
            ],
            t,
        ))
        .child(
            label(
                "del-note",
                "This cannot be undone. Export what you want to keep first.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    outline("del-back", "Back", t)
                        .on_press(|s: &mut State| s.open_section(Section::Security)),
                )
                .child(
                    destructive("del-continue", "Continue", true, t)
                        .on_press(|s: &mut State| s.open_section(Section::DeleteType)),
                ),
        )
}

fn delete_type(s: &State, t: &Theme) -> El {
    let ready = delete_ready(&s.acct.typed.text, s.acct.ack);
    let tick = row()
        .key("del-ack".to_string())
        .role("checkbox")
        .label(
            "I understand my data is encrypted and cannot be recovered after deletion.".to_string(),
        )
        .gap(8.0)
        .items_center()
        .focusable(true)
        .child(
            row()
                .w(16.0)
                .h(16.0)
                .radius(4.0)
                .border(1.0, t.card_border)
                .fill(if s.acct.ack { t.accent } else { t.paper })
                .center()
                .child(label(
                    "del-ack-mark",
                    if s.acct.ack { "✓" } else { "" },
                    type_::BADGE,
                    t.accent_text_on,
                )),
        )
        .child(label(
            "del-ack-text",
            "I understand my data is encrypted and cannot be recovered after deletion.",
            type_::BODY,
            t.text,
        ))
        .on_press(|s: &mut State| {
            s.acct.ack = !s.acct.ack;
            s.touch();
        });
    let mut go = destructive("del-go", "Delete account", ready, t);
    if ready {
        go = go.on_press(|s: &mut State| s.start_step_up());
    }
    col()
        .gap(10.0)
        .child(page_title(
            "deltype-title",
            "Type DELETE to confirm",
            Some("Then you will confirm it is you."),
            t,
        ))
        .child(input(
            "del-typed",
            "Type DELETE",
            "DELETE",
            &s.acct.typed,
            t,
            |s: &mut State| &mut s.acct.typed,
        ))
        .child(tick)
        .child(err(s, t))
        .child(
            row()
                .gap(8.0)
                .child(
                    outline("deltype-back", "Back", t)
                        .on_press(|s: &mut State| s.open_section(Section::DeleteWarn)),
                )
                .child(go),
        )
}

/// "Confirm it's you": the password again, over the typed-confirmation page.
fn step_up_card(s: &State, t: &Theme) -> El {
    let has = !s.acct.step_pw.text.is_empty();
    let mut go = destructive(
        "stepup-go",
        if s.busy {
            "Deleting…"
        } else {
            "Delete account"
        },
        has && !s.busy,
        t,
    );
    if has && !s.busy {
        go = go.on_press(|s: &mut State| s.submit_step_up());
    }
    row().w_full().center().child(
        col()
            .w(400.0)
            .radius(10.0)
            .fill(t.paper)
            .border(1.0, t.card_border)
            .px(18.0).py(18.0)
            .gap(10.0)
            .child(label("stepup-title", "Confirm it's you", H1, t.text))
            .child(label("stepup-lede", "Enter your password to permanently delete your account. This cannot be undone.", type_::BODY, t.text_secondary).wrap())
            .child(
                input_submit("stepup-password", "Password", "Your Beebeeb password", &s.acct.step_pw, t, |s: &mut State| &mut s.acct.step_pw, |s: &mut State, _| s.submit_step_up()),
            )
            .child(err(s, t))
            .child(row().gap(8.0).child(outline("stepup-cancel", "Cancel", t).on_press(|s: &mut State| s.cancel_step_up())).child(go)),
    )
}
