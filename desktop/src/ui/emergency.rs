//! The emergency area of the screens: trusted contacts (PM-24), the invite form, and a contact's request with
//! the wait that is left (PM-24b). No logic here: every answer comes from `app::emergency` and `flow::emergency`.

use super::emergency_contact::{codes_card, contact, last_line, notice_line, step_button};
use super::travel::{callout, card, page, section};
#[allow(unused_imports)]
use super::*;
use crate::app::emergency::{Ask, Mode, Step};
use crate::app::now_ms;
use crate::flow::emergency::{
    WAITS, address, date_words, days_left, initials, opens_on, safety_rows, shown_name,
    status_words, sub_words,
};
use beebeeb_pass::emergency::Grant;

fn badge(key: &str, words: &str, active: bool, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .px(8.0)
        .py(2.0)
        .radius(10.0)
        .fill(if active { t.accent_wash } else { t.field })
        .child(label(
            &format!("{key}-label"),
            words,
            type_::BADGE,
            if active {
                t.accent_deep
            } else {
                t.text_secondary
            },
        ))
}

fn seg(key: &str, words: &str, on: bool, t: &Theme) -> El {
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

pub(super) fn problem_line(s: &State, t: &Theme) -> El {
    match &s.emergency.problem {
        Some(words) => label(
            "emergency-problem",
            words,
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        )
        .wrap(),
        None => el().h(0.0),
    }
}

pub(super) fn view(s: &State, t: &Theme) -> El {
    match &s.emergency.mode {
        Mode::List => list(s, t),
        Mode::Add => add(s, t),
        // By what the contact's state is now: it may have changed since the page was opened.
        Mode::Request(id) | Mode::Contact(id) => match s.emergency.grant(id) {
            Some(g) if g.status == "requested" => request(s, g, t),
            Some(g) => contact(s, g, t),
            None => list(s, t),
        },
        Mode::Safety(id) => match s.emergency.grant(id) {
            Some(g) => safety(s, g, t),
            None => list(s, t),
        },
        Mode::Number(id) => match s.emergency.grant(id) {
            Some(g) => number(s, g, t),
            None => list(s, t),
        },
    }
}

pub(super) fn close(t: &Theme) -> El {
    outline("emergency-close", "Close", t).on_press(|s: &mut State| s.close_emergency())
}

/// The red text button on the second line of a row. A contact of yours who is confirmed, asked or has access has a page, and
/// it stands there; a person who trusts you has none, so it is on the row once you accepted.
fn end_link(key: &str, s: &State, g: &Grant, t: &Theme) -> Option<El> {
    let (ask, step, words, busy) = match (g.mine, g.status.as_str()) {
        (true, "active" | "requested" | "released") | (false, "invited") => return None,
        (true, _) => (Ask::Remove, Step::Remove, "Remove", "Removing…"),
        (false, _) => (Ask::Stop, Step::Stop, "Stop being a contact", "Stopping…"),
    };
    let runs = s.emergency.runs(step, &g.id);
    let name = if g.mine {
        format!("Remove {}", shown_name(g))
    } else {
        format!("Stop being a contact for {}", shown_name(g))
    };
    let id = g.id.clone();
    Some(red_step(
        red_link(
            &format!("{key}-end"),
            if runs { busy } else { words },
            &name,
            t,
        ),
        runs,
        move |s: &mut State| s.emergency_ask_end(ask, id.clone()),
    ))
}

/// Two lines: the address with the state and the buttons, and under it what the state means with the red button. Once the
/// plan has ended, what the server would refuse has no button; ending it always has one.
fn contact_row(i: usize, g: &Grant, s: &State, t: &Theme) -> El {
    let ended = s.plan_ended();
    let key = format!("contact-{i}");
    let id = g.id.clone();
    let mut first = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(
            label(
                &format!("{key}-name"),
                shown_name(g),
                type_::LIST_ITEM,
                t.text,
            )
            .wrap_anywhere()
            .w(0.0)
            .grow(1.0),
        )
        .child(badge(
            &format!("{key}-status"),
            status_words(&g.status),
            g.status == "active",
            t,
        ));
    let small = |b: El| b.h(28.0).px(12.0);
    match (g.mine, g.status.as_str()) {
        (true, "accepted") if !ended => {
            first = first.child(
                small(outline(&format!("{key}-confirm"), "Review and confirm", t))
                    .on_press(move |s: &mut State| s.emergency_safety(id.clone())),
            );
        }
        (false, "invited") => {
            let no = if s.emergency.runs(Step::Decline, &g.id) {
                "Declining…"
            } else {
                "Decline"
            };
            let yes = if s.emergency.runs(Step::Accept, &g.id) {
                "Accepting…"
            } else {
                "Accept"
            };
            let id2 = g.id.clone();
            first = first
                .child(step_button(
                    small(outline(&format!("{key}-decline"), no, t)),
                    s,
                    move |s: &mut State| s.emergency_decline(id2.clone()),
                ))
                .children((!ended).then(|| {
                    step_button(
                        small(primary(&format!("{key}-accept"), yes, t)),
                        s,
                        move |s: &mut State| s.emergency_accept(id.clone()),
                    )
                }));
        }
        (false, "accepted") => {
            first = first.child(
                small(outline(&format!("{key}-number"), "Compare numbers", t))
                    .on_press(move |s: &mut State| s.emergency_number(id.clone())),
            );
        }
        (false, "active") if !ended => {
            first = first.child(
                small(outline(&format!("{key}-ask"), "Ask for access", t))
                    .on_press(move |s: &mut State| s.emergency_request(id.clone())),
            );
        }
        (false, "released") => {
            let open = if s.emergency.runs(Step::Open, &g.id) {
                "Opening…"
            } else {
                "Open"
            };
            first = first.child(step_button(
                small(outline(&format!("{key}-open"), open, t)),
                s,
                move |s: &mut State| s.emergency_open(id.clone()),
            ));
        }
        _ => {}
    }
    let second = row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(
            label(
                &format!("{key}-sub"),
                &sub_words(g),
                type_::BODY,
                t.text_secondary,
            )
            .wrap()
            .w(0.0)
            .grow(1.0),
        )
        .children(end_link(&key, s, g, t));
    let r = row()
        .key(key.clone())
        .items_center()
        .gap(10.0)
        .px(10.0)
        .py(8.0)
        .child(avatar(
            &format!("{key}-avatar"),
            &initials(shown_name(g)),
            32.0,
            t,
        ))
        .child(col().w(0.0).grow(1.0).gap(2.0).child(first).child(second));
    let id = g.id.clone();
    match (g.mine, g.status.as_str()) {
        (true, "requested") => r
            .role("button")
            .label(format!("{} asked for access", shown_name(g)))
            .focusable(true)
            .hover(t.hover)
            .on_press(move |s: &mut State| s.emergency_show(id.clone())),
        (true, "active" | "released") => r
            .role("button")
            .label(format!("{}, {}", shown_name(g), sub_words(g)))
            .focusable(true)
            .hover(t.hover)
            .on_press(move |s: &mut State| s.emergency_contact(id.clone())),
        _ => r,
    }
}

fn list(s: &State, t: &Theme) -> El {
    let em = &s.emergency;
    let mut body = col().gap(12.0).child(callout(
        "emergency-banner",
        "Someone you trust, if you can't",
        "A trusted contact can ask to open your vault, including one-time codes. They wait out the delay you choose, and you can deny it. It is encrypted for them, not recovered by Beebeeb.",
        t.accent_wash,
        t,
    ))
    // How the last action went stands above the lists, so that it is in view.
    .children(notice_line(s, t))
    .children(em.problem.is_some().then(|| problem_line(s, t)));
    // A contact asked for access: said first, above everything, until the grantor answers.
    for (i, g) in em.mine().filter(|g| g.status == "requested").enumerate() {
        let id = g.id.clone();
        let left = days_left(g, now_ms()).unwrap_or(i64::from(g.wait_days));
        let words = format!(
            "{} asked for emergency access. It opens in {left} {} unless you deny it.",
            g.email,
            if left == 1 { "day" } else { "days" }
        );
        body = body.child(
            row()
                .key(format!("request-alert-{i}"))
                .items_center()
                .gap(10.0)
                .px(12.0)
                .py(10.0)
                .radius(8.0)
                .fill(t.field)
                .border(1.0, t.card_border)
                .child(
                    label(
                        &format!("request-alert-{i}-text"),
                        &words,
                        type_::BODY_SEMI,
                        t.text,
                    )
                    .wrap()
                    .grow(1.0),
                )
                .child(
                    primary(&format!("request-alert-{i}-review"), "Review", t)
                        .on_press(move |s: &mut State| s.emergency_show(id.clone())),
                ),
        );
    }
    body = body.child(section("emergency-head", "Trusted contacts", t));
    let mine: Vec<&Grant> = em.mine().collect();
    if mine.is_empty() {
        body = body.child(label(
            "emergency-empty",
            if em.loaded && s.plan_ended() {
                "No one yet."
            } else if em.loaded {
                "No one yet. Add someone you trust."
            } else if em.problem.is_some() {
                // The line below says why the list is not here.
                "Your contacts could not be loaded."
            } else {
                "Loading…"
            },
            type_::BODY,
            t.text_secondary,
        ));
    } else {
        let mut c = card(t);
        for (i, g) in mine.iter().enumerate() {
            if i > 0 {
                c = c.child(el().h(1.0).fill(t.separator));
            }
            c = c.child(contact_row(i, g, s, t));
        }
        body = body.child(c);
    }
    body = body.children((!s.plan_ended()).then(|| {
        outline("emergency-add", "Add a trusted contact", t)
            .on_press(|s: &mut State| s.emergency_add())
    }));
    let theirs: Vec<&Grant> = em.theirs().collect();
    if !theirs.is_empty() {
        body = body.child(section(
            "emergency-theirs-head",
            "You are a trusted contact for",
            t,
        ));
        let mut c = card(t);
        for (i, g) in theirs.iter().enumerate() {
            if i > 0 {
                c = c.child(el().h(1.0).fill(t.separator));
            }
            c = c.child(contact_row(100 + i, g, s, t));
        }
        body = body.child(c);
    }
    if let Some(vaults) = &em.released {
        let mut c = card(t);
        for (i, (name, n)) in vaults.iter().enumerate() {
            c = c.child(
                row()
                    .px(10.0)
                    .py(8.0)
                    .child(label(
                        &format!("released-{i}-name"),
                        name,
                        type_::LIST_ITEM,
                        t.text,
                    ))
                    .child(spacer())
                    .child(label(
                        &format!("released-{i}-count"),
                        &format!("{n} items, read-only"),
                        type_::BODY,
                        t.text_secondary,
                    )),
            );
        }
        body = body
            .child(section("released-head", "Opened for you", t))
            .child(c)
            .child(
                label(
                    "released-note",
                    "To read the items, open Beebeeb Pass on the web or on your iPhone.",
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            );
    }
    body = body.child(
        label(
            "emergency-foot",
            "You choose how long they wait. Beebeeb can't open your vault for you or for them.",
            type_::BODY,
            t.text_secondary,
        )
        .wrap(),
    );
    page(
        "emergency",
        "Emergency access",
        Some("Someone you trust, if you can't."),
        close(t),
        body,
        t,
    )
}

fn add(s: &State, t: &Theme) -> El {
    let em = &s.emergency;
    let mut waits = row().gap(4.0);
    for d in WAITS {
        waits = waits.child(
            seg(
                &format!("wait-{d}"),
                &format!("{d} days"),
                em.wait_days == d,
                t,
            )
            .on_press(move |s: &mut State| s.emergency_wait(d)),
        );
    }
    let body = col()
        .gap(12.0)
        .child(
            input_submit("emergency-email", "Beebeeb address", "name@example.com", &em.email, t, |s: &mut State| &mut s.emergency.email, |s: &mut State, _| s.emergency_invite()),
        )
        .child(row().items_center().gap(8.0).child(label("emergency-wait-label", "Wait before access opens", type_::LIST_ITEM, t.text)).child(spacer()).child(waits))
        .child(label("emergency-add-note", "They need a Beebeeb account with Pass and must accept. After you confirm them they can ask to open your vault, including one-time codes. You get an email when they ask and a reminder before the wait ends, and you can deny it.", type_::BODY, t.text_secondary).wrap())
        .child(problem_line(s, t))
        .child(
            row()
                .gap(8.0)
                .child(outline("emergency-back", "Back", t).on_press(|s: &mut State| s.emergency_back()))
                .child(spacer())
                .child(primary("emergency-invite", if s.busy { "Inviting…" } else { "Send invite" }, t).on_press(|s: &mut State| s.emergency_invite())),
        );
    page(
        "emergency",
        "Add a trusted contact",
        None,
        close(t),
        body,
        t,
    )
}

fn request(s: &State, g: &Grant, t: &Theme) -> El {
    let left = days_left(g, now_ms()).unwrap_or(i64::from(g.wait_days));
    let asked = g.requested_at.map_or(String::new(), |ms| {
        format!("Asked {}", date_words(ms, true))
    });
    let opens = if g.mail_pending {
        "The wait starts when the mail is delivered. You can allow it sooner, or deny it at any time.".to_string()
    } else {
        opens_on(g).map_or(String::new(), |ms| {
            format!(
                "On {}, unless you deny it. You can allow it sooner, or deny it at any time.",
                date_words(ms, false)
            )
        })
    };
    let ring = row()
        .w(44.0)
        .h(44.0)
        .center()
        .radius(22.0)
        .border(4.0, t.text)
        .child(label(
            "request-ring",
            &format!("{left}d"),
            type_::BADGE,
            t.text,
        ));
    let (aid, did) = (g.id.clone(), g.id.clone());
    let deny = if s.emergency.runs(Step::Deny, &g.id) {
        "Denying…"
    } else {
        "Deny the request"
    };
    let allow = if s.emergency.runs(Step::Allow, &g.id) {
        "Allowing…"
    } else {
        "Allow now"
    };
    let body = col()
        .gap(12.0)
        .child(
            row()
                .items_center()
                .gap(12.0)
                .child(avatar("request-avatar", &initials(&g.email), 40.0, t))
                .child(
                    col()
                        .w(0.0)
                        .grow(1.0)
                        .child(
                            label(
                                "request-who",
                                &format!("{} asked for emergency access", g.email),
                                type_::BODY_SEMI,
                                t.text,
                            )
                            .wrap_anywhere(),
                        )
                        .child(label(
                            "request-when",
                            &asked,
                            type_::META_MONO,
                            t.text_secondary,
                        )),
                ),
        )
        .child(callout(
            "request-banner",
            &format!(
                "Access opens in {left} {}",
                if left == 1 { "day" } else { "days" }
            ),
            &opens,
            t.field,
            t,
        ))
        .child(
            row().items_center().gap(12.0).child(ring).child(
                label(
                    "request-note",
                    &format!(
                        "{}-day wait you set for {}. Pass emails you when they ask and again before it ends.",
                        g.wait_days, g.email
                    ),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            ),
        )
        .children(codes_card(s, g, t))
        .children(notice_line(s, t))
        .child(problem_line(s, t))
        .child(step_button(
            primary("request-deny", deny, t),
            s,
            move |s: &mut State| s.emergency_decide(did.clone(), false),
        ))
        .child(step_button(
            outline("request-allow", allow, t),
            s,
            move |s: &mut State| s.emergency_decide(aid.clone(), true),
        ))
        .child(last_line("request", s, g, t));
    page(
        "emergency",
        "Emergency access",
        Some("Someone you trust, if you can't."),
        close(t),
        body,
        t,
    )
}

fn safety(s: &State, g: &Grant, t: &Theme) -> El {
    let em = &s.emergency;
    let id = g.id.clone();
    let mut numbers = col()
        .key("safety-number")
        .gap(4.0)
        .px(12.0)
        .py(10.0)
        .radius(8.0)
        .border(1.0, t.card_border);
    if let Some((_, n)) = &em.safety {
        for (i, r) in safety_rows(n).iter().enumerate() {
            numbers = numbers.child(label(
                &format!("safety-row-{i}"),
                r,
                type_::META_MONO,
                t.text,
            ));
        }
    }
    let matched = em.safety_matched;
    let mut confirm = primary(
        "safety-confirm",
        if em.runs(Step::Confirm, &g.id) {
            "Confirming…"
        } else if em.safety_changed {
            "Trust the new key and give access"
        } else {
            "Confirm and give access"
        },
        t,
    );
    // Before "They match" a press says that the numbers have to be compared first.
    confirm = step_button(confirm, s, move |s: &mut State| {
        s.emergency_confirm(id.clone())
    });
    let body = col()
        .gap(12.0)
        .child(label("safety-title", &format!("Is this really {}?", g.email), type_::BODY_SEMI, t.text).wrap())
        .child(numbers)
        .child(label(
            "safety-help",
            "Ask them to read their safety number out loud, by phone or in person. If every group matches, only they can open your vault. If anything differs, don't confirm.",
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(label(
            "safety-after",
            "After this they can ask to open your vault, including one-time codes. Your 12 words are not part of it.",
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(problem_line(s, t))
        .child(
            row()
                .gap(8.0)
                .child(outline("safety-back", "Back", t).on_press(|s: &mut State| s.emergency_back()))
                .child(spacer())
                .child(outline("safety-matches", if matched { "They match ✓" } else { "They match" }, t).on_press(|s: &mut State| s.emergency_safety_matches()))
                .children((!s.plan_ended()).then_some(confirm)),
        );
    page(
        "emergency",
        "Confirm trusted contact",
        None,
        close(t),
        body,
        t,
    )
}

fn number(s: &State, g: &Grant, t: &Theme) -> El {
    let changed = s.emergency.changed.as_ref().map(|(step, _)| *step);
    let mut numbers = col()
        .key("number-digits")
        .gap(4.0)
        .px(12.0)
        .py(10.0)
        .radius(8.0)
        .border(1.0, t.card_border);
    if let Some((_, n)) = &s.emergency.safety {
        for (i, r) in safety_rows(n).iter().enumerate() {
            numbers = numbers.child(label(
                &format!("number-row-{i}"),
                r,
                type_::META_MONO,
                t.text,
            ));
        }
    }
    let body = match changed {
        Some(step) => number_changed(s, g, step, numbers, t),
        None => col()
            .gap(12.0)
            .child(label("number-title", &format!("Your safety number with {}", g.email), type_::BODY_SEMI, t.text).wrap())
            .child(numbers)
            .child(label(
                "number-help",
                "Read this out loud to them, by phone or in person. They see the same number. If any group differs, don't go on.",
                type_::BODY,
                t.text_secondary,
            ).wrap())
            .child(problem_line(s, t))
            .child(row().child(outline("number-back", "Back", t).on_press(|s: &mut State| s.emergency_back()))),
    };
    page("emergency", "Compare numbers", None, close(t), body, t)
}

/// The number of a new key, after an accept or an open that stopped on it: compare it, then go on with that.
fn number_changed(s: &State, g: &Grant, step: Step, numbers: El, t: &Theme) -> El {
    let em = &s.emergency;
    let who = address(g);
    let whose = who.map_or("This person's".to_string(), |e| format!("{e}'s"));
    let runs = em.runs(step, &g.id);
    let go = match (step, runs) {
        (Step::Open, false) => "Open",
        (Step::Open, true) => "Opening…",
        (_, false) => "Accept",
        (_, true) => "Accepting…",
    };
    let id = g.id.clone();
    // Before "They match" a press says that the number has to be compared first.
    let go = step_button(primary("number-go-on", go, t), s, move |s: &mut State| {
        s.emergency_go_on(id.clone())
    });
    let back = outline("number-back", "Not now", t);
    let matches = outline(
        "number-matches",
        if em.safety_matched {
            "They match ✓"
        } else {
            "They match"
        },
        t,
    );
    let leave = |s: &mut State| s.emergency_back();
    let agree = |s: &mut State| s.emergency_safety_matches();
    // While it runs there is nothing left to call off.
    let (back, matches) = if runs {
        (step_button(back, s, leave), step_button(matches, s, agree))
    } else {
        (back.on_press(leave), matches.on_press(agree))
    };
    col()
        .gap(12.0)
        .child(label(
            "number-changed",
            &format!("{whose} key changed since you last compared. Nothing was sent. Compare the new number with them before you go on."),
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        ).wrap())
        .child(numbers)
        .child(label(
            "number-help",
            &format!(
                "Read this number to {} by phone or in person. Go on only if they see the same 60 digits on their screen.",
                who.unwrap_or("this person")
            ),
            type_::BODY,
            t.text_secondary,
        ).wrap())
        .child(problem_line(s, t))
        .child(
            row()
                .gap(8.0)
                .child(back)
                .child(spacer())
                .child(matches)
                // Accepting needs a plan, opening does not: as on the list.
                .children((step == Step::Open || !s.plan_ended()).then_some(go)),
        )
}
