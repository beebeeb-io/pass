//! The share area of the screens: the share form (PM-21, 21b), who has access (PM-04d, 21c, 21d), the revoke
//! step-up (PM-21e) and, in files of their own, Shared with me and one shared item. No logic here: every answer comes from
//! `app::share`.

use super::emergency_contact::step_button;
#[allow(unused_imports)]
use super::*;
use crate::app::share::{CompareCard, CompareFor, Mode};
use crate::flow::share::{can_revoke, fingerprint_rows, member_words, role_words};
use beebeeb_pass::api::Role;

mod incoming;
mod shared_item;

/// A segmented choice: the picked one is filled, never amber.
pub(super) fn seg(key: &str, words: &str, on: bool, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(28.0)
        .px(14.0)
        .center()
        .radius(6.0)
        .fill(if on { t.selection } else { t.field })
        .hover(t.hover)
        .focusable(true)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LIST_ITEM,
            t.text,
        ))
}

/// The centred card both the share and Send screens sit in.
pub(super) fn dialog(title: &str, close: El, body: El, t: &Theme) -> El {
    col().w_full().h_full().py(12.0).center().child(
        col()
            .w(520.0)
            // Never higher than the window: what scrolls in it gives way.
            .shrink()
            .min_h(0.0)
            .gap(14.0)
            .px(20.0)
            .py(18.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.card_border)
            .child(
                row()
                    .items_center()
                    .gap(8.0)
                    .child(
                        label("dialog-title", title, type_::TITLE, t.text)
                            .truncate()
                            .w(0.0)
                            .grow(1.0),
                    )
                    .child(close),
            )
            .child(body),
    )
}

pub(super) fn pill(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .px(8.0)
        .py(2.0)
        .radius(10.0)
        .fill(t.field)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::BADGE,
            t.text_secondary,
        ))
}

/// A small button in a row, so that the address beside it has room.
fn small(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(22.0)
        .px(8.0)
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
            type_::CAPTION,
            t.text,
        ))
}

/// A person in a row: the address, cut when it is too long, so that the pill and the buttons stay in the card.
fn person(key: &str, who: &str, sub: Option<&str>, t: &Theme) -> El {
    col()
        .w(0.0)
        .grow(1.0)
        .child(
            row().w_full().child(
                label(&format!("{key}-name"), who, type_::LIST_ITEM, t.text)
                    .truncate()
                    .w(0.0)
                    .grow(1.0),
            ),
        )
        .children(
            sub.map(|sub| {
                label(&format!("{key}-sub"), sub, type_::BODY_SM, t.text_secondary).wrap()
            }),
        )
}

fn note(s: &State, t: &Theme) -> El {
    match &s.share.problem {
        Some(words) => label(
            "share-problem",
            words,
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        )
        .wrap(),
        None => el().h(0.0),
    }
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    let (title, body) = match s.share.mode {
        Mode::Compose => (compose_title(s), compose(s, t)),
        Mode::People => (people_title(s), people(s, t)),
        Mode::Revoke => ("Revoke access".to_string(), revoke(s, t)),
        Mode::Incoming => (
            "Shared with me".to_string(),
            shared_item::view(s, t).unwrap_or_else(|| incoming::view(s, t)),
        ),
    };
    let close = outline("share-close", "Close", t).on_press(|s: &mut State| s.close_share());
    let page = dialog(&title, close, body, t);
    // The question lies over the page: it is pinned to the edges of this one, which is the whole window.
    match incoming::question(s, t) {
        Some(question) if s.share.mode == Mode::Incoming => page.child(question),
        _ => match &s.share.cancelling_invite {
            Some(id) if s.share.mode == Mode::People => {
                let address = s
                    .share
                    .pending
                    .iter()
                    .find(|w| &w.invite.id == id)
                    .and_then(|w| w.email.clone())
                    .unwrap_or_else(|| "They".to_string());
                page.child(ask_dialog(
                    "Cancel the invite?".to_string(),
                    &format!(
                        "{address} can't accept it any more. Nothing was shared, so nothing is removed."
                    ),
                    "Cancel the invite",
                    "Keep it",
                    State::keep_invite,
                    State::confirm_cancel_invite,
                    t,
                ))
            }
            _ => page,
        },
    }
}

/// The page is about the one item, or about the whole vault.
fn people_title(s: &State) -> String {
    let name = match (&s.share.target, s.share.whole_vault) {
        (Some((_, _, name)), false) => name,
        _ => &s.share.vault_name,
    };
    if name.is_empty() {
        "Sharing".to_string()
    } else {
        format!("Sharing {name}")
    }
}

fn compose_title(s: &State) -> String {
    match (&s.share.target, s.share.whole_vault) {
        (Some((_, _, name)), false) => format!("Share {name}"),
        _ => format!("Share {}", s.share.vault_name),
    }
}

/// The number to read out, with the tick that says it matches. `Send` cards gate the Share button (see `compose`);
/// `Receive` cards carry their own confirm.
fn compare_card(c: &CompareCard, t: &Theme) -> El {
    let mut card = col()
        .key("compare-card")
        .gap(6.0)
        .px(12.0)
        .py(10.0)
        .radius(8.0)
        .border(1.0, t.card_border);
    if c.old_digits.is_some() {
        card = card.child(
            label("compare-changed", &format!("{}'s key changed since you last shared with them. Compare the new number before you trust it.", c.who), type_::BODY_SEMI, crate::tokens::red_text(t.dark)).wrap(),
        );
    }
    let title = match c.for_ {
        CompareFor::Send { .. } => format!("Is this really {}?", c.who),
        CompareFor::Receive { .. } => format!("Your safety number with {}", c.who),
        CompareFor::Approve { .. } => format!(
            "Is this really {}? Approve only if the numbers match.",
            c.who
        ),
    };
    card = card.child(label("compare-title", &title, type_::BODY_SEMI, t.text).wrap());
    for (i, r) in fingerprint_rows(&c.digits, 4).iter().enumerate() {
        card = card.child(label(
            &format!("compare-row-{i}"),
            r,
            type_::META_MONO,
            t.text,
        ));
    }
    card = card.child(
        label("compare-help", "Ask them to read their number out loud, by phone or in person. If every group matches, only they can open what is shared. If anything differs, stop.", type_::BODY, t.text_secondary).wrap(),
    );
    card.child(
        row()
            .gap(8.0)
            .child(
                outline("compare-cancel", "Cancel", t).on_press(|s: &mut State| s.compare_cancel()),
            )
            .child(spacer())
            .child(
                outline(
                    "compare-matches",
                    if c.matched {
                        "They match ✓"
                    } else {
                        "They match"
                    },
                    t,
                )
                .on_press(|s: &mut State| s.compare_toggle()),
            ),
    )
}

fn compose(s: &State, t: &Theme) -> El {
    let sh = &s.share;
    let what = match (&sh.target, sh.whole_vault) {
        (Some((_, _, name)), false) => name.clone(),
        _ => sh.vault_name.clone(),
    };
    let after = if sh.whole_vault || sh.target.is_none() {
        "Once they accept, you can read their key fingerprint out loud to be sure it is them."
    } else {
        "They can open it right away."
    };
    let mut scope = row().gap(4.0).child(
        seg("share-scope-item", "This item", !sh.whole_vault, t)
            .on_press(|s: &mut State| s.share_scope(false)),
    );
    scope = scope.child(
        seg("share-scope-vault", "Whole vault", sh.whole_vault, t)
            .on_press(|s: &mut State| s.share_scope(true)),
    );
    // Only the form scrolls when the card is higher than the window: the red line and the buttons stay in view.
    let whole = sh.whole_vault || sh.target.is_none();
    let form = col()
        .key("share-compose-page")
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .child(scope)
        .child(
            input_submit("share-email", "Beebeeb address", "name@example.com", &sh.email, t, |s: &mut State| &mut s.share.email, |s: &mut State, _| s.submit_share()),
        )
        // One item is always shared to look at.
        .children(whole.then(|| {
            row()
                .items_center()
                .gap(8.0)
                .child(label("share-permission", "Permission", type_::LIST_ITEM, t.text))
                .child(spacer())
                .child(seg("share-role-view", "Can view", sh.role == Role::Viewer, t).on_press(|s: &mut State| s.share_role(Role::Viewer)))
                .child(seg("share-role-edit", "Can edit", sh.role == Role::Editor, t).on_press(|s: &mut State| s.share_role(Role::Editor)))
        }))
        .child(
            label(
                "share-trust",
                &format!("The recipient needs a Beebeeb account. They get {what} re-encrypted for them; Beebeeb can't read it. {after}"),
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        )
        .child(match &sh.compare {
            Some(c) if matches!(c.for_, CompareFor::Send { .. }) => compare_card(c, t),
            _ => el().h(0.0),
        });
    col()
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .child(form)
        .child(note(s, t))
        .child(
            row()
                .gap(8.0)
                .child(
                    outline("share-people", "Who has access", t)
                        .on_press(|s: &mut State| s.share_people()),
                )
                .child(spacer())
                .child(
                    primary("share-submit", if s.busy { "Sharing…" } else { "Share" }, t)
                        .on_press(|s: &mut State| s.submit_share()),
                ),
        )
}

fn who(m: &beebeeb_pass::share::Member) -> String {
    if m.email.is_empty() {
        member_words(&m.user_id)
    } else {
        m.email.clone()
    }
}

/// The recipient's address, or "Member xxxxxxxx" while the address is not known on this device.
fn outgoing_who(o: &beebeeb_pass::share::OutgoingShare) -> String {
    if o.recipient_email.is_empty() {
        member_words(&o.recipient_id)
    } else {
        o.recipient_email.clone()
    }
}

fn people(s: &State, t: &Theme) -> El {
    let sh = &s.share;
    let mine = s.open.as_ref().map_or(Role::Viewer, |o| o.role);
    let mut c = col()
        .key("share-people-page")
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
    if let Some(email) = &sh.shared_with {
        c = c.child(
            col()
                .key("share-shared")
                .gap(2.0)
                .px(12.0)
                .py(10.0)
                .radius(8.0)
                .fill(t.field)
                .child(
                    label(
                        "share-shared-title",
                        &format!("Shared with {email}"),
                        type_::BODY_SEMI,
                        t.text,
                    )
                    .wrap_anywhere(),
                )
                .child(
                    label(
                        "share-shared-body",
                        "They can open this item now. You can take it back here.",
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap(),
                ),
        );
    }
    if let Some(email) = &sh.waiting_for {
        c = c.child(
            col()
                .key("share-waiting")
                .gap(2.0)
                .px(12.0)
                .py(10.0)
                .radius(8.0)
                .fill(t.field)
                .child(
                    label(
                        "share-waiting-title",
                        &format!("Waiting for {email}"),
                        type_::BODY_SEMI,
                        t.text,
                    )
                    .wrap_anywhere(),
                )
                .child(
                    label(
                        "share-waiting-body",
                        "They see it in Shared with me. Nothing opens for them until they accept.",
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap(),
                ),
        );
    }
    let invited: Vec<_> = sh
        .pending
        .iter()
        .enumerate()
        .filter(|(_, w)| w.invite.status == "pending")
        .collect();
    if !invited.is_empty() {
        c = c.child(label(
            "share-invited-head",
            "Invited",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        let mut il = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
        for (n, (i, w)) in invited.into_iter().enumerate() {
            let inv = &w.invite;
            let key = format!("invited-{i}");
            let who = w.who();
            let id = inv.id.clone();
            if n > 0 {
                il = il.child(el().h(1.0).fill(t.card_border));
            }
            il = il.child(
                row()
                    .key(key.clone())
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(8.0)
                    .child(avatar(&format!("{key}-avatar"), &who, 28.0, t))
                    .child(person(
                        &key,
                        &who,
                        w.email
                            .is_none()
                            .then_some("Invited by another manager, or from another device."),
                        t,
                    ))
                    .child(pill(&format!("{key}-role"), role_words(inv.role), t))
                    .child(pill(&format!("{key}-pending"), "Pending", t))
                    .child(step_button(
                        outline(&format!("{key}-cancel"), "Cancel the invite", t),
                        s,
                        move |s: &mut State| s.ask_cancel_invite(id.clone()),
                    )),
            );
        }
        c = c.child(il);
    }
    let waiting: Vec<_> = sh
        .pending
        .iter()
        .enumerate()
        .filter(|(_, w)| w.invite.status == "accepted" || w.invite.status == "ready")
        .collect();
    if !waiting.is_empty() {
        c = c.child(label(
            "share-pending-head",
            "Waiting for your approval",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        let mut pl = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
        for (n, (i, w)) in waiting.into_iter().enumerate() {
            let inv = &w.invite;
            let key = format!("pending-{i}");
            let who = w.who();
            if n > 0 {
                pl = pl.child(el().h(1.0).fill(t.card_border));
            }
            let mut line = row()
                .key(key.clone())
                .items_center()
                .gap(8.0)
                .px(10.0)
                .py(8.0)
                .child(avatar(&format!("{key}-avatar"), &who, 28.0, t))
                .child(person(
                    &key,
                    &who,
                    w.email
                        .is_none()
                        .then_some("Invited by another manager, or from another device."),
                    t,
                ))
                .child(pill(&format!("{key}-role"), role_words(inv.role), t));
            if inv.status != "accepted" {
                line = line.child(pill(&format!("{key}-approved"), "Approved", t));
            } else if !s.plan_ended() && can_revoke(mine, inv.role) {
                line = line.child(step_button(
                    primary(&format!("{key}-approve"), "Approve", t)
                        .h(28.0)
                        .px(12.0),
                    s,
                    move |s: &mut State| s.approve_invite(i),
                ));
            }
            pl = pl.child(line);
        }
        c = c.child(pl);
        if let Some(card) = sh
            .compare
            .as_ref()
            .filter(|c| matches!(c.for_, CompareFor::Approve { .. }))
        {
            c = c.child(compare_card(card, t));
        }
    }
    if sh.target.is_some() && (!sh.item_people.is_empty() || sh.item_unread) {
        c = c.child(label(
            "item-share-head",
            "This item only",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        if sh.item_unread {
            c = c.child(
                label(
                    "item-share-unread",
                    "Could not load who can open this item. Close this page and open it again.",
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            );
        } else {
            let mut only = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
            for (i, o) in sh.item_people.iter().enumerate() {
                let who = outgoing_who(o);
                let id = o.share_id.clone();
                let id2 = who.clone();
                let shared_by = (!o.shared_by.is_empty())
                    .then(|| format!("Shared by {}", o.shared_by));
                only = only.child(
                    row()
                        .key(format!("item-share-{i}"))
                        .items_center()
                        .gap(8.0)
                        .px(10.0)
                        .py(8.0)
                        .child(avatar(&format!("item-share-{i}-avatar"), &who, 28.0, t))
                        .child(person(
                            &format!("item-share-{i}"),
                            &who,
                            shared_by.as_deref(),
                            t,
                        ))
                        .child(pill(
                            &format!("item-share-{i}-role"),
                            // The key was not handed over: they can't open it yet.
                            if o.status == "pending" {
                                "Not shared yet"
                            } else {
                                role_words(o.role)
                            },
                            t,
                        ))
                        .child(
                            small(&format!("item-share-{i}-revoke"), "Revoke", t).on_press(
                                move |s: &mut State| s.ask_revoke_item(id.clone(), id2.clone()),
                            ),
                        ),
                );
            }
            c = c.child(only);
        }
    }
    c = c.child(label(
        "share-people-head",
        "People with access",
        type_::SECTION_LABEL,
        t.text_secondary,
    ));
    let mut list = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
    // The list is on its way, or did not come: that does not mean that nobody has access.
    let unread = sh.members.is_empty() && (s.busy || sh.problem.is_some() || sh.members_unread);
    for (i, m) in sh.members.iter().enumerate() {
        let id = m.user_id.clone();
        let id2 = m.user_id.clone();
        let mut line = row()
            .key(format!("member-{i}"))
            .items_center()
            .gap(8.0)
            .px(10.0)
            .py(8.0)
            .child(avatar(&format!("member-{i}-avatar"), &who(m), 28.0, t))
            .child(person(&format!("member-{i}"), &who(m), None, t))
            .child(pill(&format!("member-{i}-role"), role_words(m.role), t));
        if m.role != Role::Owner {
            line = line.child(
                small(&format!("member-{i}-fp"), "Fingerprint", t)
                    .on_press(move |s: &mut State| s.show_fingerprint(id.clone())),
            );
        }
        if can_revoke(mine, m.role) {
            line = line.child(
                small(&format!("member-{i}-revoke"), "Revoke", t)
                    .on_press(move |s: &mut State| s.ask_revoke(id2.clone())),
            );
        }
        list = list.child(line);
    }
    if sh.members.is_empty() {
        list = list.child(
            label(
                "share-no-people",
                // One item of it may be shared all the same.
                if sh.target.is_some() && !sh.item_people.is_empty() {
                    "Nobody else has the whole vault."
                } else {
                    "Only you, so far."
                },
                type_::BODY,
                t.text_secondary,
            )
            .px(10.0)
            .py(8.0),
        );
    }
    c = c.children((!unread).then_some(list));
    if sh.members.is_empty() && sh.members_unread && !s.busy {
        c = c.child(
            label(
                "share-people-unread",
                "Could not load who has access. Close this page and open it again.",
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        );
    }
    if let Some((user, fp)) = &sh.fingerprint {
        let name = sh
            .members
            .iter()
            .find(|m| &m.user_id == user)
            .map_or_else(|| "Their".to_string(), |m| format!("{}'s", who(m)));
        let mut card = col()
            .key("share-fingerprint")
            .gap(4.0)
            .px(12.0)
            .py(10.0)
            .radius(8.0)
            .border(1.0, t.card_border)
            .child(label(
                "fp-title",
                &format!("{name} key fingerprint"),
                type_::CAPTION,
                t.text_secondary,
            ));
        for (n, r) in fingerprint_rows(fp, 4).iter().enumerate() {
            card = card.child(label(&format!("fp-row-{n}"), r, type_::META_MONO, t.text));
        }
        c = c.child(card.child(label("fp-help", "Ask them to read theirs out loud. If every group matches, only they can open what you share.", type_::BODY, t.text_secondary).wrap()));
    }
    // Outside the part that scrolls, so that a red line is in view.
    col()
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .child(c)
        .child(note(s, t))
        .children((!s.plan_ended()).then(|| {
            outline("share-back", "Share with someone else", t)
                .on_press(|s: &mut State| s.share.mode = Mode::Compose)
        }))
}

fn revoke(s: &State, t: &Theme) -> El {
    let sh = &s.share;
    let typed = s.keybag.as_ref().is_none_or(|k| k.has_password());
    let name = if let Some(id) = &sh.revoking_item {
        sh.item_people
            .iter()
            .find(|o| &o.share_id == id)
            .map(outgoing_who)
            .or_else(|| sh.revoking.clone())
            .unwrap_or_else(|| "this person".to_string())
    } else {
        sh.revoking
            .as_ref()
            .and_then(|u| sh.members.iter().find(|m| &m.user_id == u))
            .map_or_else(|| "this person".to_string(), who)
    };
    let after = if sh.keeps_the_vault() {
        "They still have this vault, so they can still open this item."
    } else {
        "They lose access now. Anything they already copied stays copied, so change the password if it matters."
    };
    col()
        .gap(12.0)
        .child(
            label(
                "revoke-title",
                &format!("Revoke {name}'s access?"),
                H1,
                t.text,
            )
            .wrap_anywhere(),
        )
        .child(label("revoke-body", after, type_::BODY, t.text_secondary).wrap())
        // After "Continue as" there is no password here to compare with: the button asks for Touch ID instead.
        .children(typed.then(|| {
            input_submit(
                "revoke-password",
                "Your password",
                "Your Beebeeb password",
                &sh.password,
                t,
                |s: &mut State| &mut s.share.password,
                |s: &mut State, _| s.confirm_revoke(),
            )
        }))
        .child(label(
            "revoke-why",
            "We ask again because revoking changes who can read this.",
            type_::BODY_SM,
            t.text_tertiary,
        ))
        .child(note(s, t))
        .child(
            row()
                .gap(8.0)
                .child(step_button(
                    outline("revoke-cancel", "Cancel", t),
                    s,
                    |s: &mut State| s.cancel_revoke(),
                ))
                .child(spacer())
                .child(step_button(
                    row()
                        .key("revoke-confirm")
                        .role("button")
                        .label("Revoke access".to_string())
                        .h(32.0)
                        .px(16.0)
                        .center()
                        .radius(6.0)
                        .fill(crate::tokens::red_fill())
                        .focusable(true)
                        .child(label(
                            "revoke-confirm-label",
                            if s.busy {
                                "Revoking…"
                            } else {
                                "Revoke access"
                            },
                            type_::LABEL,
                            rune::Color::WHITE,
                        )),
                    s,
                    |s: &mut State| s.confirm_revoke(),
                )),
        )
}
