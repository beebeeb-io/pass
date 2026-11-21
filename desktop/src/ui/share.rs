//! The share area of the screens: the share form (PM-21, 21b), who has access (PM-04d, 21c, 21d), the revoke
//! step-up (PM-21e) and Shared with me (PM-22). No logic here: every answer comes from `app::share`.

#[allow(unused_imports)]
use super::*;
use crate::app::share::{CompareCard, CompareFor, Mode};
use crate::flow::share::{can_revoke, fingerprint_rows, role_words};
use beebeeb_pass::api::Role;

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
    col().w_full().h_full().center().child(
        col()
            .w(520.0)
            .gap(14.0)
            .px(20.0)
            .py(18.0)
            .radius(10.0)
            .fill(t.card)
            .border(1.0, t.card_border)
            .child(
                row()
                    .items_center()
                    .child(label("dialog-title", title, type_::TITLE, t.text))
                    .child(spacer())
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
        Mode::People => ("Sharing".to_string(), people(s, t)),
        Mode::Revoke => ("Revoke access".to_string(), revoke(s, t)),
        Mode::Incoming => ("Shared with me".to_string(), incoming(s, t)),
    };
    let close = outline("share-close", "Close", t).on_press(|s: &mut State| s.close_share());
    dialog(&title, close, body, t)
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

/// "Unverified" until compared on this device, with the button to compare when the sender's id is known.
fn sender_line(key: &str, who: &str, compared: bool, user_id: Option<&str>, t: &Theme) -> El {
    let mut r = row().gap(6.0).items_center().child(label(
        &format!("{key}-from"),
        &format!("From {who}"),
        type_::BODY_SM,
        t.text_secondary,
    ));
    if !compared {
        r = r.child(pill(&format!("{key}-unverified"), "Unverified", t));
        if let Some(u) = user_id.filter(|u| !u.is_empty()) {
            let (u, w) = (u.to_string(), who.to_string());
            r = r.child(
                outline(&format!("{key}-compare"), "Compare numbers", t)
                    .on_press(move |s: &mut State| s.compare_sender(u.clone(), w.clone())),
            );
        }
    }
    r
}

fn compose(s: &State, t: &Theme) -> El {
    let sh = &s.share;
    let what = match (&sh.target, sh.whole_vault) {
        (Some((_, _, name)), false) => name.clone(),
        _ => sh.vault_name.clone(),
    };
    let mut scope = row().gap(4.0).child(
        seg("share-scope-item", "This item", !sh.whole_vault, t)
            .on_press(|s: &mut State| s.share_scope(false)),
    );
    scope = scope.child(
        seg("share-scope-vault", "Whole vault", sh.whole_vault, t)
            .on_press(|s: &mut State| s.share_scope(true)),
    );
    col()
        .gap(12.0)
        .child(scope)
        .child(
            input_submit("share-email", "Beebeeb address", "name@example.com", &sh.email, t, |s: &mut State| &mut s.share.email, |s: &mut State, _| s.submit_share()),
        )
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(label("share-permission", "Permission", type_::LIST_ITEM, t.text))
                .child(spacer())
                .child(seg("share-role-view", "Can view", sh.role == Role::Viewer, t).on_press(|s: &mut State| s.share_role(Role::Viewer)))
                .child(seg("share-role-edit", "Can edit", sh.role == Role::Editor, t).on_press(|s: &mut State| s.share_role(Role::Editor))),
        )
        .child(
            label(
                "share-trust",
                &format!("The recipient needs a Beebeeb account. They get {what} re-encrypted for them; Beebeeb can't read it. Once they accept, you can read their key fingerprint out loud to be sure it is them."),
                type_::BODY,
                t.text_secondary,
            )
            .wrap(),
        )
        .child(match &sh.compare {
            Some(c) if matches!(c.for_, CompareFor::Send { .. }) => compare_card(c, t),
            _ => el().h(0.0),
        })
        .child(note(s, t))
        .child(
            row()
                .gap(8.0)
                .child(outline("share-people", "Who has access", t).on_press(|s: &mut State| s.share_people()))
                .child(spacer())
                .child(primary("share-submit", if s.busy { "Sharing…" } else { "Share" }, t).on_press(|s: &mut State| s.submit_share())),
        )
}

/// The sender's address, or "someone" while the server's blind and no pin carries it.
fn sender(email: &str) -> String {
    if email.is_empty() {
        "someone (address not known on this device)".to_string()
    } else {
        email.to_string()
    }
}

fn who(m: &beebeeb_pass::share::Member) -> String {
    if m.email.is_empty() {
        format!("Member {}", m.user_id.chars().take(8).collect::<String>())
    } else {
        m.email.clone()
    }
}

fn people(s: &State, t: &Theme) -> El {
    let sh = &s.share;
    let mut c = col().gap(12.0);
    if let Some(email) = &sh.waiting_for {
        c = c.child(
            col()
                .key("share-waiting")
                .gap(2.0)
                .px(12.0)
                .py(10.0)
                .radius(8.0)
                .fill(t.field)
                .child(label(
                    "share-waiting-title",
                    &format!("Waiting for {email}"),
                    type_::BODY_SEMI,
                    t.text,
                ))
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
    let waiting: Vec<(usize, &beebeeb_pass::share::Invite)> = sh
        .pending
        .iter()
        .enumerate()
        .filter(|(_, i)| i.status == "accepted" || i.status == "ready")
        .collect();
    if !waiting.is_empty() {
        c = c.child(label(
            "share-pending-head",
            "Waiting for your approval",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        let mut pl = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
        for (i, inv) in waiting {
            let who = format!(
                "Member {}",
                inv.invitee_id.chars().take(8).collect::<String>()
            );
            let mut line = row()
                .key(format!("pending-{i}"))
                .items_center()
                .gap(8.0)
                .px(10.0)
                .py(8.0)
                .child(label(
                    &format!("pending-{i}-name"),
                    &who,
                    type_::LIST_ITEM,
                    t.text,
                ))
                .child(spacer())
                .child(pill(&format!("pending-{i}-role"), role_words(inv.role), t));
            line = if inv.status == "accepted" {
                line.child(
                    primary(&format!("pending-{i}-approve"), "Approve", t)
                        .on_press(move |s: &mut State| s.approve_invite(i)),
                )
            } else {
                line.child(pill(&format!("pending-{i}-approved"), "Approved", t))
            };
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
    c = c.child(label(
        "share-people-head",
        "People with access",
        type_::SECTION_LABEL,
        t.text_secondary,
    ));
    let mut list = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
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
            .child(label(
                &format!("member-{i}-name"),
                &who(m),
                type_::LIST_ITEM,
                t.text,
            ))
            .child(spacer())
            .child(pill(&format!("member-{i}-role"), role_words(m.role), t));
        if m.role != Role::Owner {
            line = line.child(
                outline(&format!("member-{i}-fp"), "Fingerprint", t)
                    .on_press(move |s: &mut State| s.show_fingerprint(id.clone())),
            );
        }
        if can_revoke(m.role) {
            line = line.child(
                outline(&format!("member-{i}-revoke"), "Revoke", t)
                    .on_press(move |s: &mut State| s.ask_revoke(id2.clone())),
            );
        }
        list = list.child(line);
    }
    if sh.members.is_empty() {
        list = list.child(
            label(
                "share-no-people",
                "Only you, so far.",
                type_::BODY,
                t.text_secondary,
            )
            .px(10.0)
            .py(8.0),
        );
    }
    c = c.child(list);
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
    c.child(note(s, t)).child(
        outline("share-back", "Share with someone else", t)
            .on_press(|s: &mut State| s.share.mode = Mode::Compose),
    )
}

fn revoke(s: &State, t: &Theme) -> El {
    let sh = &s.share;
    let name = sh
        .revoking
        .as_ref()
        .and_then(|u| sh.members.iter().find(|m| &m.user_id == u))
        .map_or_else(|| "this person".to_string(), who);
    col()
        .gap(12.0)
        .child(label("revoke-title", &format!("Revoke {name}'s access?"), H1, t.text).wrap())
        .child(label("revoke-body", "They lose access now. Anything they already copied stays copied, so change the password if it matters.", type_::BODY, t.text_secondary).wrap())
        .child(
            input_submit("revoke-password", "Your password", "Your Beebeeb password", &sh.password, t, |s: &mut State| &mut s.share.password, |s: &mut State, _| s.confirm_revoke()),
        )
        .child(label("revoke-why", "We ask again because revoking changes who can read this.", type_::BODY_SM, t.text_tertiary))
        .child(note(s, t))
        .child(
            row()
                .gap(8.0)
                .child(outline("revoke-cancel", "Cancel", t).on_press(|s: &mut State| s.cancel_revoke()))
                .child(spacer())
                .child(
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
                        .child(label("revoke-confirm-label", if s.busy { "Revoking…" } else { "Revoke access" }, type_::LABEL, rune::Color::WHITE))
                        .on_press(|s: &mut State| s.confirm_revoke()),
                ),
        )
}

fn incoming(s: &State, t: &Theme) -> El {
    let mut c = col().gap(12.0).child(label(
        "incoming-lede",
        "Vaults and items other people shared with you.",
        type_::BODY,
        t.text_secondary,
    ));
    if let Some(card) = s
        .share
        .compare
        .as_ref()
        .filter(|c| matches!(c.for_, CompareFor::Receive { .. }))
    {
        let mut done = primary("compare-confirm", "Mark as compared", t);
        if card.matched {
            done = done.on_press(|s: &mut State| s.compare_confirm());
        }
        return c
            .child(compare_card(card, t))
            .child(note(s, t))
            .child(row().child(spacer()).child(done));
    }
    let Some(inc) = &s.share.incoming else {
        return c
            .child(label(
                "incoming-wait",
                "Looking…",
                type_::BODY,
                t.text_secondary,
            ))
            .child(note(s, t));
    };
    if inc.invites.is_empty() && inc.items.is_empty() {
        c = c.child(label(
            "incoming-empty",
            "Nothing has been shared with you yet.",
            type_::BODY,
            t.text_secondary,
        ));
    }
    if !inc.invites.is_empty() {
        c = c.child(label(
            "incoming-vaults",
            "Vaults",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        let mut list = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
        for (i, inv) in inc.invites.iter().enumerate() {
            let name = inv
                .vault_name
                .clone()
                .unwrap_or_else(|| "Shared vault".to_string());
            let (action, sub) = match inv.status.as_str() {
                "pending" => (Some("Accept"), "Waiting for you to accept"),
                "accepted" => (None, "Waiting for the owner to approve"),
                "ready" => (Some("Finish"), "Approved: finish to open it"),
                _ => (None, "Shared with you"),
            };
            let vault = inv.vault_id;
            let mut line = row()
                .key(format!("invite-{i}"))
                .items_center()
                .gap(8.0)
                .px(10.0)
                .py(8.0)
                .child(
                    col()
                        .child(label(
                            &format!("invite-{i}-name"),
                            &name,
                            type_::LIST_ITEM,
                            t.text,
                        ))
                        .child(label(
                            &format!("invite-{i}-sub"),
                            sub,
                            type_::BODY_SM,
                            t.text_secondary,
                        ))
                        .child(sender_line(
                            &format!("invite-{i}"),
                            &sender(&inv.inviter_email),
                            inv.inviter_compared,
                            inv.accepted_here.then_some(inv.inviter_id.as_str()),
                            t,
                        )),
                )
                .child(spacer())
                .child(pill(&format!("invite-{i}-role"), role_words(inv.role), t));
            if let Some(a) = action {
                line = line.child(
                    primary(&format!("invite-{i}-accept"), a, t)
                        .on_press(move |s: &mut State| s.accept_invite(i)),
                );
            }
            if inv.status == "ready" || inv.status == "accepted" {
                line = line.child(
                    outline(&format!("invite-{i}-leave"), "Leave", t)
                        .on_press(move |s: &mut State| s.leave_shared(vault)),
                );
            }
            list = list.child(line);
        }
        c = c.child(list);
    }
    if !inc.items.is_empty() {
        c = c.child(label(
            "incoming-items",
            "Items",
            type_::SECTION_LABEL,
            t.text_secondary,
        ));
        let mut list = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
        for (i, it) in inc.items.iter().enumerate() {
            list = list.child(
                row()
                    .key(format!("shared-{i}"))
                    .items_center()
                    .gap(8.0)
                    .px(10.0)
                    .py(8.0)
                    .child(
                        col()
                            .child(label(
                                &format!("shared-{i}-name"),
                                &format!(
                                    "Item {}",
                                    it.item_id.to_string().chars().take(8).collect::<String>()
                                ),
                                type_::LIST_ITEM,
                                t.text,
                            ))
                            .child(sender_line(
                                &format!("shared-{i}"),
                                &sender(&it.from_email),
                                it.from_compared,
                                Some(it.from_id.as_str()),
                                t,
                            )),
                    )
                    .child(spacer())
                    .child(pill(&format!("shared-{i}-role"), role_words(it.role), t)),
            );
        }
        c = c.child(list);
    }
    c.child(label("incoming-leave", "Leaving a shared vault removes it from your devices. It stays with the people who still share it.", type_::BODY_SM, t.text_tertiary).wrap())
        .child(note(s, t))
}
