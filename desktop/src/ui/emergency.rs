//! The emergency area of the screens: trusted contacts (PM-24), the invite form, and a contact's request with
//! the wait that is left (PM-24b). No logic here: every answer comes from `app::emergency` and `flow::emergency`.

use super::travel::{callout, card, page, section};
#[allow(unused_imports)]
use super::*;
use crate::app::emergency::Mode;
use crate::app::now_ms;
use crate::flow::emergency::{
    date_words, days_left, initials, opens_on, safety_rows, status_words, sub_words, WAITS,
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

fn problem_line(s: &State, t: &Theme) -> El {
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
        Mode::Request(id) => match s.emergency.grant(id) {
            Some(g) => request(s, g, t),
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

fn close(t: &Theme) -> El {
    outline("emergency-close", "Close", t).on_press(|s: &mut State| s.close_emergency())
}

fn contact_row(i: usize, g: &Grant, t: &Theme) -> El {
    let id = g.id.clone();
    let mut r = row()
        .key(format!("contact-{i}"))
        .items_center()
        .gap(10.0)
        .px(10.0)
        .py(8.0)
        .child(avatar(
            &format!("contact-{i}-avatar"),
            &initials(&g.email),
            32.0,
            t,
        ))
        .child(
            col()
                .grow(1.0)
                .child(label(
                    &format!("contact-{i}-name"),
                    &g.email,
                    type_::LIST_ITEM,
                    t.text,
                ))
                .child(label(
                    &format!("contact-{i}-sub"),
                    &sub_words(g),
                    type_::BODY,
                    t.text_secondary,
                )),
        )
        .child(badge(
            &format!("contact-{i}-status"),
            status_words(&g.status),
            g.status == "active",
            t,
        ));
    match (g.mine, g.status.as_str()) {
        (true, "accepted") => {
            r = r.child(
                outline(&format!("contact-{i}-confirm"), "Review and confirm", t)
                    .on_press(move |s: &mut State| s.emergency_safety(id.clone())),
            );
        }
        (true, "requested") => {
            r = r
                .role("button")
                .label(format!("{} asked for access", g.email))
                .focusable(true)
                .hover(t.hover)
                .on_press(move |s: &mut State| s.emergency_show(id.clone()));
        }
        (false, "invited") => {
            r = r.child(
                primary(&format!("contact-{i}-accept"), "Accept", t)
                    .on_press(move |s: &mut State| s.emergency_accept(id.clone())),
            );
        }
        (false, "accepted") => {
            r = r.child(
                outline(&format!("contact-{i}-number"), "Compare numbers", t)
                    .on_press(move |s: &mut State| s.emergency_number(id.clone())),
            );
        }
        (false, "active") => {
            r = r.child(
                outline(&format!("contact-{i}-ask"), "Ask for access", t)
                    .on_press(move |s: &mut State| s.emergency_request(id.clone())),
            );
        }
        (false, "released") => {
            r = r.child(
                outline(&format!("contact-{i}-open"), "Open", t)
                    .on_press(move |s: &mut State| s.emergency_open(id.clone())),
            );
        }
        _ => {}
    }
    r
}

fn list(s: &State, t: &Theme) -> El {
    let em = &s.emergency;
    let mut body = col().gap(12.0).child(callout(
        "emergency-banner",
        "Someone you trust, if you can't",
        "A trusted contact can ask to open your vault. They wait out the delay you choose, and you can deny. It is encrypted for them, not recovered by Beebeeb.",
        t.accent_wash,
        t,
    ));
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
            if em.loaded {
                "No one yet. Add someone you trust."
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
            c = c.child(contact_row(i, g, t));
        }
        body = body.child(c);
    }
    body = body.child(
        outline("emergency-add", "Add a trusted contact", t)
            .on_press(|s: &mut State| s.emergency_add()),
    );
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
            c = c.child(contact_row(100 + i, g, t));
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
            .child(c);
    }
    body = body.child(problem_line(s, t)).child(
        label(
            "emergency-foot",
            "You choose what they can see and how long they wait. Beebeeb can't open your vault for you or for them.",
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
        .child(label("emergency-add-note", "They need a Beebeeb account and must accept. Once they ask, you get an email each day until the wait ends, and you can deny.", type_::BODY, t.text_secondary).wrap())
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
    let body = col()
        .gap(12.0)
        .child(
            row()
                .items_center()
                .gap(12.0)
                .child(avatar("request-avatar", &initials(&g.email), 40.0, t))
                .child(
                    col()
                        .child(label(
                            "request-who",
                            &format!("{} asked for emergency access", g.email),
                            type_::BODY_SEMI,
                            t.text,
                        ))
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
                        "{}-day wait you set for {}. Pass emails you each day until it ends.",
                        g.wait_days, g.email
                    ),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            ),
        )
        .child(problem_line(s, t))
        .child(
            primary("request-deny", "Deny the request", t)
                .on_press(move |s: &mut State| s.emergency_decide(did.clone(), false)),
        )
        .child(
            outline("request-allow", "Allow now", t)
                .on_press(move |s: &mut State| s.emergency_decide(aid.clone(), true)),
        )
        .child(outline("request-back", "Back", t).on_press(|s: &mut State| s.emergency_back()));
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
        if em.safety_changed {
            "Trust the new key and give access"
        } else {
            "Confirm and give access"
        },
        t,
    );
    if matched {
        confirm = confirm.on_press(move |s: &mut State| s.emergency_confirm(id.clone()));
    }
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
        .child(problem_line(s, t))
        .child(
            row()
                .gap(8.0)
                .child(outline("safety-back", "Back", t).on_press(|s: &mut State| s.emergency_back()))
                .child(spacer())
                .child(outline("safety-matches", if matched { "They match ✓" } else { "They match" }, t).on_press(|s: &mut State| s.emergency_safety_matches()))
                .child(confirm),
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
    let body = col()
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
        .child(row().child(outline("number-back", "Back", t).on_press(|s: &mut State| s.emergency_back())));
    page("emergency", "Compare numbers", None, close(t), body, t)
}
