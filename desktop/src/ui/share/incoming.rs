//! Shared with me (PM-27): the invites, the vaults of others and the single items, with the line about the last action, and
//! the question before leaving (PM-31, PM-32).

use super::*;
use crate::app::share::Leave;
use crate::flow::share::{Incoming, SharedEntry, SharedVault, known};
use beebeeb_pass::share::Invite;

/// The tile at the start of a row.
fn tile(ic: Ic, t: &Theme) -> El {
    row()
        .w(32.0)
        .h(32.0)
        .center()
        .radius(9.0)
        .fill(t.selection_row)
        .child(icon(ic, t.text_secondary))
}

fn line(key: &str, words: &str, style: TextStyle, color: rune::Color) -> El {
    label(key, words, style, color).truncate().w(0.0).grow(1.0)
}

/// One line of a row, over its whole width.
fn across() -> El {
    row().w_full().gap(8.0).items_center()
}

/// Rows in a card, with a thin line between them.
fn list_card(rows: Vec<El>, t: &Theme) -> El {
    let mut c = col().fill(t.paper).border(1.0, t.card_border).radius(8.0);
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            c = c.child(el().h(1.0).ml(52.0).fill(t.card_border));
        }
        c = c.child(r);
    }
    c
}

fn section(key: &str, words: &str, rows: Vec<El>, t: &Theme) -> Vec<El> {
    if rows.is_empty() {
        return vec![];
    }
    vec![
        label(key, words, type_::SECTION_LABEL, t.text_secondary),
        list_card(rows, t),
    ]
}

/// "Leave" in red. `whole`: what a screen reader says.
fn leave_link(key: &str, whole: &str, what: Leave, s: &State, t: &Theme) -> El {
    let runs = s.share.page.leaving.as_ref() == Some(&what);
    let words = if runs { "Leaving…" } else { "Leave" };
    red_step(
        red_link(key, words, whole, t),
        runs,
        move |s: &mut State| s.leave_ask(what.clone()),
    )
}

/// "From …" with "Unverified" until compared on this device, and the button to compare when the sender's id is known.
/// `changed`: another key than the one this device knows.
fn sender_line(
    key: &str,
    address: &str,
    (compared, changed): (bool, bool),
    user_id: Option<&str>,
    t: &Theme,
) -> El {
    let from = format!("From {}", known(address).unwrap_or("an unknown address"));
    let mut words = label(
        &format!("{key}-from"),
        &from,
        type_::BODY_SM,
        t.text_secondary,
    )
    .truncate();
    if compared {
        words = words.w(0.0).grow(1.0);
    } else {
        // The pill and the button stand behind the address; a long address gives way.
        words = words.shrink();
    }
    let mut r = row().w_full().gap(6.0).items_center().child(words);
    if !compared {
        r = r.child(pill(
            &format!("{key}-unverified"),
            if changed {
                "Their key changed"
            } else {
                "Unverified"
            },
            t,
        ));
        if let Some(u) = user_id.filter(|u| !u.is_empty()) {
            let who = known(address).unwrap_or("this person").to_string();
            let u = u.to_string();
            r = r.child(
                small(&format!("{key}-compare"), "Compare numbers", t)
                    .on_press(move |s: &mut State| s.compare_sender(u.clone(), who.clone())),
            );
        }
    }
    r
}

fn invite_row(i: usize, inv: &Invite, s: &State, t: &Theme) -> El {
    let key = format!("invite-{i}");
    // The server gives an invite no name; the vault has its own after Finish.
    let name = inv.vault_name.as_deref().unwrap_or("Shared vault");
    let (action, sub) = match inv.status.as_str() {
        "pending" => (Some("Accept"), "Waiting for you to accept"),
        "accepted" => (None, "Waiting for the owner to approve"),
        "ready" => (Some("Finish"), "Approved: finish to open it"),
        _ => (None, "Shared with you"),
    };
    // Also when the plan has ended: saying no needs none.
    let decline = (inv.status == "pending").then(|| {
        let id = inv.id.clone();
        let runs = s.share.page.leaving == Some(Leave::Decline(id.clone()));
        let words = if runs { "Declining…" } else { "Decline" };
        step_button(
            outline(&format!("{key}-decline"), words, t)
                .h(28.0)
                .px(12.0),
            s,
            move |s: &mut State| s.leave_ask(Leave::Decline(id.clone())),
        )
    });
    let first = across()
        .child(line(&format!("{key}-name"), name, type_::LIST_ITEM, t.text))
        .children(decline)
        .children(action.filter(|_| !s.plan_ended()).map(|a| {
            step_button(
                primary(&format!("{key}-accept"), a, t).h(28.0).px(12.0),
                s,
                move |s: &mut State| s.accept_invite(i),
            )
        }))
        .child(pill(&format!("{key}-role"), role_words(inv.role), t));
    let accepted = matches!(inv.status.as_str(), "ready" | "accepted");
    let second = across()
        .child(line(
            &format!("{key}-sub"),
            sub,
            type_::BODY_SM,
            t.text_secondary,
        ))
        .children(accepted.then(|| {
            leave_link(
                &format!("{key}-leave"),
                "Leave this vault",
                Leave::Invite(inv.id.clone()),
                s,
                t,
            )
        }));
    row()
        .key(key.clone())
        .gap(10.0)
        .px(10.0)
        .py(8.0)
        .items_start()
        .child(tile(Ic::People, t))
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .gap(2.0)
                .child(first)
                .child(second)
                .child(sender_line(
                    &key,
                    &inv.inviter_email,
                    (inv.inviter_compared, false),
                    inv.accepted_here.then_some(inv.inviter_id.as_str()),
                    t,
                )),
        )
}

fn arrow(key: &str, t: &Theme) -> El {
    label(
        &format!("{key}-arrow"),
        "\u{203a}",
        type_::LABEL,
        t.text_tertiary,
    )
}

fn vault_row(i: usize, v: &SharedVault, s: &State, t: &Theme) -> El {
    let key = format!("shared-vault-{i}");
    let id = v.id;
    let owner = format!(
        "Owned by {}",
        known(&v.owner).unwrap_or("an unknown address")
    );
    let words = col()
        .w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(
            across()
                .child(line(
                    &format!("{key}-name"),
                    &v.name,
                    type_::LIST_ITEM,
                    t.text,
                ))
                .child(pill(&format!("{key}-role"), role_words(v.role), t)),
        )
        .child(
            across()
                .child(line(
                    &format!("{key}-owner"),
                    &owner,
                    type_::BODY_SM,
                    t.text_secondary,
                ))
                .child(leave_link(
                    &format!("{key}-leave"),
                    &format!("Leave {}", v.name),
                    Leave::Vault {
                        id,
                        name: v.name.clone(),
                    },
                    s,
                    t,
                )),
        );
    row()
        .key(key.clone())
        .role("button")
        .label(format!("Open {}", v.name))
        .gap(10.0)
        .px(10.0)
        .py(8.0)
        .items_center()
        .hover(t.hover)
        .focusable(true)
        .child(tile(Ic::People, t))
        .child(words)
        .child(arrow(&key, t))
        .on_press(move |s: &mut State| s.open_shared_vault(id))
}

fn entry_row(i: usize, e: &SharedEntry, t: &Theme) -> El {
    let key = format!("shared-{i}");
    let from = sender_line(
        &key,
        &e.share.from_email,
        (e.share.from_compared, e.key_changed.is_some()),
        Some(e.share.from_id.as_str()),
        t,
    );
    let (picture, title, color) = match &e.item {
        Some(item) => (
            avatar(&format!("{key}-initial"), &item.title, 32.0, t),
            item.title.as_str(),
            t.text,
        ),
        None => (
            tile(Ic::Login, t),
            "An item you can't open yet",
            t.text_secondary,
        ),
    };
    let r = row()
        .key(key.clone())
        .gap(10.0)
        .px(10.0)
        .py(8.0)
        .items_center()
        .child(picture)
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .gap(2.0)
                .child(across().child(line(&format!("{key}-name"), title, type_::LIST_ITEM, color)))
                .child(from),
        );
    if e.item.is_none() {
        return r;
    }
    let id = e.share.share_id.clone();
    r.role("button")
        .label(format!("Open {title}"))
        .hover(t.hover)
        .focusable(true)
        .child(arrow(&key, t))
        .on_press(move |s: &mut State| s.show_shared(id.clone()))
}

/// The vaults that are not in the list because they could not be read.
fn unread_words(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some("1 vault that was shared with you can't be read, so it isn't in this list. Ask its owner to share it again.".into()),
        n => Some(format!("{n} vaults that were shared with you can't be read, so they aren't in this list. Ask their owners to share them again.")),
    }
}

fn lists(inc: &Incoming, s: &State, t: &Theme) -> El {
    let invites = inc.invites.iter().enumerate();
    let vaults = inc.vaults.iter().enumerate();
    let items = inc.items.iter().enumerate();
    let pending = inc.invites.iter().any(|i| i.status == "pending");
    // Only the lists scroll when the card is higher than the window.
    col()
        .key("incoming-lists")
        .w_full()
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .children(section(
            "incoming-invites",
            "Invites",
            invites.map(|(i, x)| invite_row(i, x, s, t)).collect(),
            t,
        ))
        .children(pending.then(|| {
            label(
                "incoming-accept-note",
                "Accepting doesn't open the vault yet. The owner compares a safety number with you first, then approves.",
                type_::BODY_SM,
                t.text_secondary,
            )
            .wrap()
        }))
        .children(section(
            "incoming-vaults",
            "Vaults",
            vaults.map(|(i, x)| vault_row(i, x, s, t)).collect(),
            t,
        ))
        .children(section(
            "incoming-items",
            "Items",
            items.map(|(i, x)| entry_row(i, x, t)).collect(),
            t,
        ))
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    let mut c = col().w_full().gap(12.0).shrink().min_h(0.0).child(label(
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
        // Before "They match" a press says that this comes first.
        let done = step_button(
            primary("compare-confirm", "Mark as compared", t),
            s,
            |s: &mut State| s.compare_confirm(),
        );
        return c
            .child(compare_card(card, t))
            .child(note(s, t))
            .child(row().child(spacer()).child(done));
    }
    // How the last action went stands above the lists, so that it is in view.
    c = c.children(
        s.share
            .page
            .said
            .as_ref()
            .map(|words| label("incoming-said", words, type_::STATUS, t.text).wrap()),
    );
    if s.share.problem.is_some() {
        c = c.child(note(s, t));
    }
    let Some(inc) = &s.share.incoming else {
        // Could not be read: the line above says it, and never that nothing is shared.
        return c.children(
            s.share
                .problem
                .is_none()
                .then(|| label("incoming-wait", "Looking…", type_::BODY, t.text_secondary)),
        );
    };
    c = c.children(
        unread_words(inc.vaults_unread)
            .map(|words| label("incoming-vaults-unread", &words, type_::BODY, t.text).wrap()),
    );
    if inc.invites.is_empty() && inc.vaults.is_empty() && inc.items.is_empty() {
        // The line above says what there is: never "nothing" under it.
        if inc.vaults_unread > 0 && !inc.items_unread {
            return c;
        }
        return c.child(if inc.items_unread {
            label(
                "incoming-unread",
                "Couldn't load what is shared with you.",
                type_::STATUS,
                crate::tokens::red_text(t.dark),
            )
        } else {
            label(
                "incoming-empty",
                "Nothing has been shared with you yet.",
                type_::BODY,
                t.text,
            )
        });
    }
    c.child(lists(inc, s, t)).child(
        label(
            "incoming-leave",
            "Leaving a shared vault removes it from your devices. It stays with the people who still share it.",
            type_::BODY_SM,
            t.text_tertiary,
        )
        .wrap(),
    )
}

/// The question before leaving, over the dimmed page.
pub(super) fn question(s: &State, t: &Theme) -> Option<El> {
    let (title, body, go) = match s.share.page.asking.as_ref()? {
        Leave::Vault { name, .. } => (
            format!("Leave {name}?"),
            format!(
                "You can't open its items anywhere after this. The owner keeps the vault, with the items you added. The copy on {} is deleted.",
                crate::platform::device_name()
            ),
            "Leave",
        ),
        Leave::Invite(_) => (
            "Leave this vault?".to_string(),
            "You won't get access to it. To join later, the owner has to invite you again."
                .to_string(),
            "Leave",
        ),
        Leave::Decline(id) => {
            let from = s
                .share
                .incoming
                .as_ref()
                .and_then(|inc| inc.invites.iter().find(|i| i.id == *id))
                .and_then(|i| known(&i.inviter_email))
                .map(|a| format!("{a} invited you to a vault. "))
                .unwrap_or_default();
            (
                "Decline this invite?".to_string(),
                format!(
                    "{from}You won't get access to it. To join later, they have to invite you again."
                ),
                "Decline invite",
            )
        }
    };
    Some(ask_dialog(
        title,
        &body,
        go,
        "Cancel",
        State::leave_cancel,
        State::leave_yes,
        t,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vault_that_cannot_be_read_is_counted() {
        assert_eq!(unread_words(0), None);
        assert_eq!(
            unread_words(1).unwrap(),
            "1 vault that was shared with you can't be read, so it isn't in this list. Ask its owner to share it again."
        );
        assert_eq!(
            unread_words(2).unwrap(),
            "2 vaults that were shared with you can't be read, so they aren't in this list. Ask their owners to share them again."
        );
    }
}
