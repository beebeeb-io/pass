//! The account area of the screens: Account, Security, Devices and sessions, and the delete-account steps.

#[allow(unused_imports)]
use super::*;

use super::item::ask_button;
use super::settings::{chevron, group, item_row, page_title, section_label, shell, value};
use crate::app::account::{Confirm, DeleteStep, Section, Store, ago, delete_ready, initials};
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
    // The card of the last delete steps, or a question before a sign-out, sits over the page.
    let over = match s.acct.step {
        Some(step) if s.acct.section == Section::DeleteType => Some(delete_card(s, step, t)),
        _ => confirm_card(s, t),
    };
    match over {
        Some(card) => col()
            .w_full()
            .h_full()
            .child(el().w_full().h_full().child(body))
            .child(card),
        None => body,
    }
}

/// The one sentence about deleting the account, the same in every product.
const DELETE_WORDS: &str = "We email you a link. Nothing is deleted until you open it and confirm, and then you have 30 days to change your mind.";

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
    col()
        .w_full()
        .px(14.0)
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
        .child(group(vec![item_row("recovery-row", "Master key", Some("The 12 words from when you signed up"), el().h(0.0), false, t)], t))
        .child(note("recovery-note", "Beebeeb can't read it, so we can't send it to you. Keep the 12 words of your master key on paper or in a password manager.", t))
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

/// What signing out here does to the rest: a paired browser extension that is connected goes along
/// (`State::browsers_signed_out`).
fn sign_out_others(s: &State) -> &'static str {
    if s.browser_connected() && s.browser_closed() {
        "Paired browsers that are open now are signed out too. One that is closed stays signed in: sign out there too."
    } else if s.browser_connected() {
        "The browser extension paired with this computer is signed out too."
    } else if s.browser_paired() {
        "A paired browser that is closed now stays signed in. Sign out there too."
    } else {
        "The other Beebeeb apps stay signed in."
    }
}

/// "Sign out of Pass?" and what it means, on the card here and in the question over the other screens.
fn sign_out_words(s: &State) -> (String, String) {
    let again = format!(
        "To sign in again on {} you need your password, and your 12 words or another device that is signed in.",
        crate::platform::device_name()
    );
    if s.copy_goes() {
        let mut words = format!(
            "This copy goes from {}. Your vaults stay in your account. To see them here again, choose a plan or get one copy.",
            crate::platform::device_name()
        );
        if s.browser_connected() || s.browser_paired() {
            words.push(' ');
            words.push_str(sign_out_others(s));
        }
        words.push(' ');
        words.push_str(&again);
        return ("Sign out of Pass?".to_string(), words);
    }
    (
        "Sign out of Pass?".to_string(),
        format!(
            "{} forgets your account and its local copy. {} {again}",
            crate::platform::device_name_cap(),
            sign_out_others(s)
        ),
    )
}

/// The same question where Sign out is not on a settings page: the lock screen, the sidebar and "Read only".
pub(super) fn sign_out_dialog(s: &State, t: &Theme) -> Option<El> {
    let here = matches!(
        s.screen,
        Screen::Locked | Screen::Vault | Screen::NotEnabled
    );
    if !here || s.is_local() || s.acct.confirm != Some(Confirm::ThisApp) {
        return None;
    }
    confirm_card(s, t)
}

/// The question before a sign-out, a card in the middle of the window (PM-A56 and PM-A57).
fn confirm_card(s: &State, t: &Theme) -> Option<El> {
    let c = s.acct.confirm.as_ref()?;
    let (title, lede) = match c {
        Confirm::Device { name, .. } => (
            format!("Sign out {name}?"),
            "Beebeeb on that device is signed out the next time it contacts Beebeeb. Its encrypted data stays on that device until it is removed there. To sign in again on that device you need your password and either your 12 words or another signed-in device.".to_string(),
        ),
        Confirm::Others => (
            "Sign out everywhere else?".to_string(),
            "Every other device is signed out the next time it contacts Beebeeb. Its encrypted data stays there until it is removed. To sign in again on such a device you need your password and either your 12 words or another signed-in device.".to_string(),
        ),
        Confirm::ThisApp => {
            let (title, words) = sign_out_words(s);
            if s.plan_offline()
                && s.open.is_some()
                && !s.no_copy()
                && s.downgrade.keep_copy
            {
                (
                    title,
                    format!(
                        "{} keeps an offline vault with its own password. Your vaults stay in your account.",
                        crate::platform::device_name_cap()
                    ),
                )
            } else {
                (title, words)
            }
        }
    };
    let offer_copy =
        matches!(c, Confirm::ThisApp) && !s.is_local() && s.open.is_some() && !s.no_copy();
    let copy_words = format!(
        "Keep a copy on {} as an offline vault",
        crate::platform::device_name()
    );
    let see_words = matches!(c, Confirm::ThisApp) && s.words_entry().is_some();
    let card = sheet(t)
        .radius(14.0)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(label("confirm-title", &title, H1, t.text).wrap())
                .child(label("confirm-lede", &lede, type_::BODY, t.text_secondary).wrap())
                .children(see_words.then(|| {
                    super::item::words_link("confirm-words", t, State::sign_out_words_first)
                })),
        )
        .children(offer_copy.then(|| {
            row()
                .gap(8.0)
                .items_center()
                .child(
                    super::travel::toggle(
                        "confirm-keep-copy",
                        &copy_words,
                        s.downgrade.keep_copy,
                        t,
                    )
                    .on_press(|s: &mut State| s.toggle_keep_copy()),
                )
                .child(label(
                    "confirm-keep-copy-label",
                    &copy_words,
                    type_::BODY,
                    t.text,
                ))
        }))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(ask_button(
                    sheet_button(outline("confirm-cancel", "Cancel", t)).autofocus(),
                    false,
                    State::cancel_confirm,
                ))
                .child(ask_button(
                    sheet_button(destructive("confirm-yes", "Sign out", true, t)),
                    true,
                    |s: &mut State| {
                        let here = s.acct.confirm == Some(Confirm::ThisApp) && !s.is_local();
                        if here && s.downgrade.keep_copy {
                            s.sign_out_keeping_a_copy()
                        } else {
                            s.accept_confirm()
                        }
                    },
                )),
        );
    Some(
        over_page("signout-ask", card, State::cancel_confirm, t)
            .role("alertdialog")
            .label(title)
            .justify_center(),
    )
}

/// The sheet of PM-A56, PM-A57, PM-A60 and PM-A61: it hangs from the top of the window over a dimmed page (`over_page`).
pub(super) fn sheet(t: &Theme) -> El {
    col()
        .w(400.0)
        // Square where it meets the top of the window.
        .corners([0.0, 0.0, 14.0, 14.0])
        .fill(t.card)
        .border(0.5, t.separator)
        .shadow(12.0, 40.0, t.shadow_menu)
        .px(18.0)
        .py(18.0)
        .gap(12.0)
}

pub(super) fn over_page(key: &str, card: El, close: fn(&mut State), t: &Theme) -> El {
    col()
        .key(key.to_string())
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .items_center()
        // `--kit-scrim`.
        .fill(rune::oklch(0.0, 0.0, 0.0).alpha(if t.dark { 0.55 } else { 0.28 }))
        .modal(false, close)
        .child(card)
}

pub(super) fn destructive(key: &str, words: &str, enabled: bool, t: &Theme) -> El {
    let fill = if enabled {
        red_fill()
    } else {
        red_fill().alpha(DIM)
    };
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(crate::tokens::radius::LG)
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
        .child(page_title(
            "security-title",
            "Sign-in and security",
            None,
            t,
        ))
        .child(section_label("devices-label", "Devices", t))
        .child(group(
            vec![
                item_row(
                    "sec-devices",
                    "Devices and sessions",
                    None,
                    row()
                        .gap(8.0)
                        .child(value("sec-devices-count", &count, t))
                        .child(chevron("sec-devices-chev", t)),
                    false,
                    t,
                )
                .on_press(|s: &mut State| s.open_section(Section::Devices)),
            ],
            t,
        ))
        .child(section_label("signout-label", "Sign out", t))
        .child(group(
            vec![
                item_row(
                    "sec-sign-out",
                    "Sign out of Pass",
                    None,
                    el().h(0.0),
                    true,
                    t,
                )
                .on_press(|s: &mut State| s.ask(Confirm::ThisApp)),
            ],
            t,
        ))
        .child(note(
            "signout-note",
            &format!(
                "Signing out of Pass signs out Pass on {}{}. {}",
                crate::platform::device_name(),
                if s.browser_connected() { "" } else { " only" },
                sign_out_others(s)
            ),
            t,
        ))
        .child(err(s, t))
        .child(section_label("delete-label", "Delete", t))
        .child(group(
            vec![
                item_row(
                    "sec-delete",
                    "Delete your Beebeeb account",
                    None,
                    chevron("sec-delete-chev", t),
                    true,
                    t,
                )
                .on_press(|s: &mut State| s.open_section(Section::DeleteWarn)),
            ],
            t,
        ))
        .child(note("delete-note", DELETE_WORDS, t))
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
        .child(err(s, t));
    if s.open.is_some() {
        c = c.child(
            row().child(
                outline("dev-approve", "Sign in a new device", t)
                    .on_press(|s: &mut State| s.open_link_approve()),
            ),
        );
    }
    if others {
        c = c.child(
            row().child(
                outline("dev-out-others", "Sign out everywhere else", t)
                    .on_press(|s: &mut State| s.ask(Confirm::Others)),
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
            Some("This is what goes, in every Beebeeb product."),
            t,
        ))
        .child(group(
            vec![
                item_row(
                    "del-1",
                    "Everything you stored",
                    Some("Your files, vaults and messages."),
                    el().h(0.0),
                    false,
                    t,
                ),
                item_row(
                    "del-shared",
                    "Vaults you own",
                    Some("Also deleted for the people you share them with."),
                    el().h(0.0),
                    false,
                    t,
                ),
                item_row(
                    "del-2",
                    "Your account",
                    Some("Your plan and your settings."),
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
        .child(label("del-note", DELETE_WORDS, type_::BODY, t.text_secondary).wrap())
        .child(
            label(
                "del-after",
                "After those 30 days nobody can bring it back, not even Beebeeb. Export what you want to keep first.",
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

const ACK_WORDS: &str =
    "I understand that after those 30 days nobody can bring my data back, not even Beebeeb.";

fn delete_type(s: &State, t: &Theme) -> El {
    let ready = delete_ready(&s.acct.typed.text, s.acct.ack);
    let tick = row()
        .key("del-ack".to_string())
        .role("checkbox")
        .label(ACK_WORDS.to_string())
        .w_full()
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
        .child(
            label("del-ack-text", ACK_WORDS, type_::BODY, t.text)
                .wrap()
                .grow(1.0),
        )
        .on_press(|s: &mut State| {
            s.acct.ack = !s.acct.ack;
            s.touch();
        });
    let mut go = destructive("del-go", "Continue", ready, t);
    if ready {
        go = go.on_press(|s: &mut State| s.start_step_up());
    }
    col()
        .gap(10.0)
        .child(page_title(
            "deltype-title",
            "Type DELETE to confirm",
            Some("Then you confirm it's you and we email you the link."),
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

/// The last delete steps, over the typed-confirmation page: the password, the code when the account has
/// two-factor authentication, then "We emailed you a link" (or what there is to know about the plan first).
fn delete_card(s: &State, step: DeleteStep, t: &Theme) -> El {
    let backup = code_input::backup();
    let (key, title) = match step {
        DeleteStep::Password => ("stepup-ask-password", "Confirm it's you"),
        DeleteStep::Code if backup => ("stepup-ask-backup", "Enter your code"),
        DeleteStep::Code => ("stepup-ask-code", "Enter your code"),
        DeleteStep::StoreRenewal(Store::Apple) => {
            ("stepup-store-plan", "Your account is not deleted yet.")
        }
        DeleteStep::StoreRenewal(Store::Google) => (
            "stepup-store-plan-google",
            "Your account is not deleted yet.",
        ),
        DeleteStep::Subscription(_) => ("stepup-subscription", "Cancel your subscription first"),
        DeleteStep::Emailed => ("stepup-emailed", "We emailed you a link"),
    };
    let lede = |key: &str, words: &str| label(key, words, type_::BODY, t.text_secondary).wrap();
    let card = sheet(t);
    // The title with the sentence under it.
    let head = |lede: El| {
        col()
            .w_full()
            .gap(6.0)
            .child(label("stepup-title", title, H1, t.text).wrap())
            .child(lede)
    };
    let card = match step {
        DeleteStep::Password => card
            .child(head(lede(
                "stepup-lede",
                "Enter your password. Then we email you the link to delete your account.",
            )))
            .child(password_field(s, t))
            .child(send_row(s, !s.acct.step_pw.text.is_empty(), t)),
        DeleteStep::Code => {
            let words = if backup {
                "Use the authenticator code"
            } else {
                "Use a backup code"
            };
            let mut toggle = row()
                .key("stepup-toggle")
                .role("button")
                .label("Switch code type".to_string())
                .focusable(!s.acct.sending)
                .disabled(s.acct.sending)
                .child(label(
                    "stepup-toggle-label",
                    words,
                    type_::CAPTION,
                    t.text_secondary,
                ));
            toggle = if s.acct.sending {
                toggle.opacity(DIM)
            } else {
                toggle.on_press(|s: &mut State| s.toggle_delete_backup())
            };
            card.child(head(lede(
                "stepup-lede",
                if backup {
                    "Enter one of your 8-digit backup codes."
                } else {
                    "Enter the 6-digit code from your authenticator app."
                },
            )))
            .child(if backup {
                input_submit(
                    "code-input",
                    "Backup code",
                    "8 digits",
                    &s.code,
                    t,
                    |s: &mut State| &mut s.code,
                    |s: &mut State, _| s.submit_delete(),
                )
            } else {
                code_input::code_boxes(&s.code, t, |s: &mut State, _| s.submit_delete())
            })
            .children(s.acct.problem.map(|_| err(s, t)))
            .child(row().child(toggle))
            .child(send_row(s, !s.code.text.trim().is_empty(), t))
        }
        DeleteStep::StoreRenewal(store) => {
            let words = if store == Store::Google {
                crate::flow::NoDelete::StoreRenewalGoogle.words()
            } else {
                crate::flow::NoDelete::StoreRenewal.words()
            };
            let link = if store == Store::Google {
                "Open Google Play subscriptions"
            } else {
                "Open App Store subscriptions"
            };
            card.child(head(lede("stepup-lede", words)))
                .child(
                    row().child(
                        row()
                            .key("stepup-store-link")
                            .role("button")
                            .label(link.to_string())
                            .focusable(true)
                            .child(
                                col()
                                    .child(label(
                                        "stepup-store-link-label",
                                        link,
                                        type_::BODY,
                                        t.text,
                                    ))
                                    .child(el().h(1.0).fill(t.text)),
                            )
                            .on_press(move |s: &mut State| s.open_store_subscriptions(store)),
                    ),
                )
                .children(s.acct.problem.map(|_| err(s, t)))
                .child(red_row(
                    s,
                    "I know, go on",
                    !s.busy,
                    State::go_on_with_store_plan,
                    t,
                ))
        }
        DeleteStep::Subscription(store) => card
            .child(head(lede(
                "stepup-lede",
                match store {
                    Some(Store::Apple) => crate::flow::NoDelete::AppleSubscription.words(),
                    Some(Store::Google) => crate::flow::NoDelete::GoogleSubscription.words(),
                    None => crate::flow::NoDelete::Subscription.words(),
                },
            )))
            .child(last_button("stepup-close", "Close", t)),
        DeleteStep::Emailed => card
            .child(head(lede(
                "stepup-sent-to",
                &format!(
                    "It went to {} and works for 24 hours. You stay signed in.",
                    s.account_email()
                ),
            )))
            .child(lede(
                "stepup-lede",
                "Nothing is deleted until you open it and confirm. After that you have 30 days to change your mind with the same link.",
            ))
            .child(last_button("stepup-done", "Done", t)),
    };
    // A key per step: each one is a fresh dialog, so the focus starts on its field (or its one button).
    over_page(key, card, State::close_delete_step, t)
}

/// How a control that does nothing now is drawn (the red button fades the same).
pub(super) const DIM: f32 = 0.45;

/// The password box of the sheet, with the padlock, the eye and what was wrong under it (as in `key_entry`).
fn password_field(s: &State, t: &Theme) -> El {
    // The reveal is the view's alone: the state's edit stays secure.
    let peek = s.acct.step_peek;
    let mut shown = s.acct.step_pw.clone();
    shown.set_revealed(peek);
    let (words, eye) = if peek {
        ("Hide", IconKind::EyeOff)
    } else {
        ("Reveal", IconKind::Eye)
    };
    let line = if s.acct.problem.is_some() {
        crate::tokens::red_text(t.dark)
    } else {
        t.card_border
    };
    let field = row()
        .h(30.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .fill(t.field)
        .border(1.0, line)
        .focus_within_ring(2.0, 0.0, crate::tokens::amber())
        .child(super::local::lock_icon(t))
        .child(
            text_input(&shown, type_::LIST_ITEM)
                .on_edit(|s: &mut State| &mut s.acct.step_pw)
                .on_submit(|s: &mut State, _: &mut rune::Tx| s.submit_delete())
                .caret(t.text, t.accent_wash)
                .key("stepup-password".to_string())
                .label("Password".to_string())
                .single_line()
                .color(t.text)
                .placeholder("Your Beebeeb password".to_string(), t.text_tertiary)
                .w(0.0)
                .grow(1.0)
                .autofocus(),
        )
        .child(
            icon_button(
                "stepup-peek",
                words,
                eye,
                t,
                outline("stepup-peek", words, t),
            )
            .h(24.0)
            .on_press(|s: &mut State| s.peek_delete_password()),
        );
    col()
        .w_full()
        .gap(6.0)
        .child(label(
            "stepup-password-name",
            "Password",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(field)
        .children(s.acct.problem.map(|_| err(s, t)))
}

/// One of the sheet's buttons: they share its width in equal parts.
pub(super) fn sheet_button(button: El) -> El {
    button.h(28.0).w(0.0).grow(1.0)
}

/// The one button of a sheet that is finished; Return presses it.
fn last_button(key: &str, words: &str, t: &Theme) -> El {
    row().w_full().child(
        sheet_button(outline(key, words, t))
            .default_button()
            .on_press(|s: &mut State| s.close_delete_step()),
    )
}

/// Cancel and the red button that sends the link. While it is sent neither does anything, and both look it.
fn send_row(s: &State, filled: bool, t: &Theme) -> El {
    red_row(
        s,
        "Delete account",
        filled && !s.busy,
        State::submit_delete,
        t,
    )
}

fn red_row(s: &State, words: &str, ready: bool, press: fn(&mut State), t: &Theme) -> El {
    let words = if s.acct.sending { "Sending…" } else { words };
    let mut go = sheet_button(destructive("stepup-go", words, ready, t));
    if ready {
        go = go.on_press(move |s: &mut State| press(s));
    }
    let mut cancel = sheet_button(outline("stepup-cancel", "Cancel", t));
    cancel = if s.acct.sending {
        cancel
            .hover(rune::Color::TRANSPARENT)
            .press(rune::Color::TRANSPARENT)
            .focusable(false)
            .disabled(true)
            .opacity(DIM)
    } else {
        cancel.on_press(|s: &mut State| s.close_delete_step())
    };
    row().w_full().gap(8.0).child(cancel).child(go)
}
