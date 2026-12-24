//! "Turn on sync": intro, prove, preview, merge or keep separate, duplicates, progress, done.

#[allow(unused_imports)]
use super::*;
use crate::app::upgrade::{Pick, UpStep, preview_lines, separate_line};
use beebeeb_pass::upgrade::DuplicateRule;

pub(super) fn view(s: &State, t: &Theme) -> El {
    let body = match s.upgrade.step {
        _ if s.upgrade.ask_shared.is_some() => shared(s, t),
        UpStep::Intro => intro(s, t),
        UpStep::Prove => prove(s, t),
        UpStep::Preview => preview(s, t),
        UpStep::Choose => choose(s, t),
        UpStep::Duplicates => duplicates(s, t),
        UpStep::Running => running(s, t),
        UpStep::Done => done(s, t),
        UpStep::Failed => failed(s, t),
    };
    auth_card(t, body)
}

fn title(words: &str, t: &Theme) -> El {
    label("title", words, H1, t.text).wrap()
}

fn lede(key: &str, words: &str, t: &Theme) -> El {
    label(key, words, type_::BODY, t.text_secondary).wrap()
}

fn off(key: &str, words: &str, t: &Theme) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(6.0)
        .fill(t.hover)
        .child(label(
            &format!("{key}-label"),
            words,
            type_::LABEL,
            t.text_tertiary,
        ))
}

fn cancel(key: &str, words: &str, t: &Theme) -> El {
    outline(key, words, t).on_press(|s: &mut State| s.up_cancel())
}

fn intro(s: &State, t: &Theme) -> El {
    let mut c = col().gap(12.0).child(title("Turn on sync", t)).child(lede(
        "lede",
        "Sync needs a Beebeeb account with Pass.",
        t,
    ));
    if s.upgrade.pending(&s.dir).is_some() {
        return c
            .child(lede(
                "pending",
                "A earlier try stopped half way. Nothing is lost; it continues where it stopped.",
                t,
            ))
            .child(
                primary("up-resume", "Finish turning on sync", t)
                    .on_press(|s: &mut State| s.up_resume()),
            )
            .child(cancel("up-not-now", "Not now", t));
    }
    c = c
        .child(
            primary("up-sign-in", "I have an account: sign in", t)
                .on_press(|s: &mut State| s.up_sign_in()),
        )
        .child(outline("up-get", "Get Beebeeb", t).on_press(|s: &mut State| s.open_get_beebeeb()))
        .child(lede(
            "up-get-line",
            "When you create the account, choose 'I already have a recovery phrase' and enter this vault's 12 words.",
            t,
        ))
        .child(
            outline("up-show-phrase", "Show my recovery phrase", t)
                .on_press(|s: &mut State| s.show_phrase()),
        )
        .child(cancel("up-back", "Back", t));
    c
}

fn prove(s: &State, t: &Theme) -> El {
    let busy = s.busy;
    let mut c = col()
        .gap(12.0)
        .child(title("Prove it's the same vault", t))
        .child(lede(
            "lede",
            "Your recovery phrase must open this account. Nothing is uploaded before that.",
            t,
        ))
        .child(if busy {
            off("up-own", "Checking…", t)
        } else {
            primary("up-own", "Use this vault's recovery phrase", t)
                .on_press(|s: &mut State| s.up_prove(true))
        });
    c = c
        .child(label(
            "up-or",
            "Or enter your account's recovery phrase",
            type_::CAPTION,
            t.text_secondary,
        ))
        .child(input_submit(
            "up-phrase",
            "Account recovery phrase",
            "twelve words separated by spaces",
            &s.upgrade.account_phrase,
            t,
            |s: &mut State| &mut s.upgrade.account_phrase,
            |s: &mut State, _| s.up_prove(false),
        ))
        .child(problem(s, t))
        .child(
            outline(
                "up-account-phrase",
                "Enter your account's recovery phrase",
                t,
            )
            .on_press(|s: &mut State| s.up_prove(false)),
        )
        .child(cancel("up-cancel", "Cancel", t));
    c
}

fn preview(s: &State, t: &Theme) -> El {
    let (up, hist) = s
        .upgrade
        .plan
        .as_ref()
        .map(preview_lines)
        .unwrap_or_default();
    let mut c = col()
        .gap(12.0)
        .child(title("Ready to upload", t))
        .child(lede("up-preview", &up, t));
    if let Some(h) = hist {
        c = c.child(lede("up-history", &h, t));
    }
    c.child(problem(s, t))
        .child(
            primary("up-continue", "Continue", t).on_press(|s: &mut State| s.up_preview_continue()),
        )
        .child(cancel("up-cancel", "Cancel", t))
}

fn card(key: &str, name: &str, line: &str, chosen: bool, t: &Theme) -> El {
    col()
        .key(key.to_string())
        .role("button")
        .label(name.to_string())
        .grow(1.0)
        .gap(4.0)
        .px(10.0)
        .py(10.0)
        .radius(8.0)
        .fill(if chosen { t.accent_wash } else { t.paper })
        .border(
            if chosen { 2.0 } else { 1.0 },
            if chosen { t.accent } else { t.card_border },
        )
        .focusable(true)
        .child(label(&format!("{key}-name"), name, type_::LABEL, t.text).wrap())
        .child(
            label(
                &format!("{key}-line"),
                line,
                type_::CAPTION,
                t.text_secondary,
            )
            .wrap(),
        )
}

fn choose(s: &State, t: &Theme) -> El {
    let u = &s.upgrade;
    let vaults = u
        .plan
        .as_ref()
        .map(|p| p.account_vaults.as_slice())
        .unwrap_or(&[]);
    let merge_name = match (u.merge_into, vaults) {
        (Some(id), vs) => vs.iter().find(|v| v.id == id).map(|v| v.name.clone()),
        (None, [only]) => Some(only.name.clone()),
        _ => None,
    };
    let merge_label = match merge_name {
        Some(n) => format!("Merge into {n}"),
        None => "Merge into a vault".to_string(),
    };
    let mut c = col()
        .gap(12.0)
        .child(title("This account already has vaults", t))
        .child(
            row()
                .gap(8.0)
                .child(
                    card(
                        "up-separate",
                        "Keep as a separate vault",
                        &u.plan.as_ref().map(separate_line).unwrap_or_default(),
                        u.pick == Some(Pick::Separate),
                        t,
                    )
                    .on_press(|s: &mut State| s.up_pick(Pick::Separate)),
                )
                .child(
                    card(
                        "up-merge",
                        &merge_label,
                        "Your items join that vault.",
                        u.pick == Some(Pick::Merge),
                        t,
                    )
                    .on_press(|s: &mut State| s.up_pick(Pick::Merge)),
                ),
        );
    if u.pick == Some(Pick::Merge) && vaults.len() > 1 {
        for v in vaults {
            let id = v.id;
            let on = u.merge_into == Some(id);
            c = c.child(
                if on {
                    primary(&format!("up-vault-{id}"), &v.name, t)
                } else {
                    outline(&format!("up-vault-{id}"), &v.name, t)
                }
                .on_press(move |s: &mut State| s.up_pick_vault(id)),
            );
        }
    }
    c.child(problem(s, t))
        .child(if u.choice_ready() && !s.busy {
            primary("up-continue", "Continue", t).on_press(|s: &mut State| s.up_choose_continue())
        } else {
            off(
                "up-continue",
                if s.busy { "Checking…" } else { "Continue" },
                t,
            )
        })
        .child(cancel("up-cancel", "Cancel", t))
}

/// The question before anything is copied into a vault others can see.
fn shared(s: &State, t: &Theme) -> El {
    let name = s.upgrade.ask_shared.as_ref().map_or("", |(_, n)| n);
    col()
        .gap(12.0)
        .child(title(&format!("'{name}' is shared"), t))
        .child(lede(
            "lede",
            "Everyone in this vault, and anyone you invited to it, can see the items you add.",
            t,
        ))
        .child(primary("up-shared-yes", "Continue", t).on_press(|s: &mut State| s.up_shared(true)))
        .child(outline("up-shared-no", "Back", t).on_press(|s: &mut State| s.up_shared(false)))
}

fn duplicates(s: &State, t: &Theme) -> El {
    let dups = s
        .upgrade
        .plan
        .as_ref()
        .map(|p| p.duplicates.as_slice())
        .unwrap_or(&[]);
    let mut c = col()
        .gap(8.0)
        .child(title("Some items are in both places", t))
        .child(lede(
            "lede",
            "Keep both copies, or keep the newer one. An older copy that holds something else is kept too.",
            t,
        ));
    for (i, d) in dups.iter().take(8).enumerate() {
        c = c.child(label(
            &format!("up-dup-{i}"),
            &d.title,
            type_::LIST_ITEM,
            t.text,
        ));
    }
    if dups.len() > 8 {
        c = c.child(lede(
            "up-dup-more",
            &format!("and {} more", dups.len() - 8),
            t,
        ));
    }
    c.child(problem(s, t))
        .child(
            primary("up-keep-both", "Keep both", t)
                .on_press(|s: &mut State| s.up_rule(DuplicateRule::KeepBoth)),
        )
        .child(
            outline("up-keep-newer", "Keep newer", t)
                .on_press(|s: &mut State| s.up_rule(DuplicateRule::KeepNewer)),
        )
        .child(cancel("up-cancel", "Cancel", t))
}

fn running(s: &State, t: &Theme) -> El {
    const W: f32 = 340.0;
    let f = s.upgrade.fraction();
    let c = col()
        .gap(12.0)
        .child(title("Uploading", t))
        .child(lede(
            "lede",
            "Encrypting on this computer and uploading. Keep the app open.",
            t,
        ))
        .child(
            row()
                .key("up-bar")
                .w(W)
                .h(6.0)
                .radius(3.0)
                .fill(t.hover)
                .child(el().w((W * f).max(2.0)).h(6.0).radius(3.0).fill(t.accent)),
        );
    waiting(c, s, t)
}

/// Not drawn: the server asked to slow down. How long that takes, and a way out.
fn waiting(under: El, s: &State, t: &Theme) -> El {
    let secs = s.upgrade.waiting.left();
    if secs == 0 {
        return under;
    }
    under
        .child(lede(
            "up-waiting",
            &format!(
                "The server asked Pass to slow down. The rest follows in about {secs} seconds."
            ),
            t,
        ))
        .child(outline("up-stop-waiting", "Stop", t).on_press(|s: &mut State| s.up_stop_waiting()))
}

fn done(s: &State, t: &Theme) -> El {
    let r = s.upgrade.report.clone().unwrap_or_default();
    let c = col()
        .gap(12.0)
        .child(title("Synced", t))
        .child(lede(
            "up-done",
            "Synced. Sign in on your phone with the same account.",
            t,
        ))
        .child(lede(
            "up-verified",
            &format!(
                "Checked after upload: {} of {} items, {} of {} attachments are in your account.",
                r.items_ok, r.items_total, r.attachments_ok, r.attachments_total,
            ),
            t,
        ))
        .child(problem(s, t))
        .child(
            primary("up-finish", if s.busy { "Opening…" } else { "Done" }, t)
                .on_press(|s: &mut State| s.up_finish()),
        );
    waiting(c, s, t)
}

/// The 72 px pale-red tile with a red outline info mark (PW-O27b).
fn failed_mark(t: &Theme) -> El {
    let red = t.red;
    let ring = col()
        .w(32.0)
        .h(32.0)
        .radius(16.0)
        .border(2.0, red)
        .items_center()
        .justify_center()
        .child(label("up-failed-i", "i", type_::TITLE, red));
    row()
        .key("up-failed-mark")
        .w(72.0)
        .h(72.0)
        .radius(18.0)
        .fill(crate::tokens::red_fill().alpha(0.12))
        .center()
        .child(ring)
}

fn centred(key: &str, words: &str, style: TextStyle, color: rune::Color) -> El {
    label(key, words, style, color)
        .wrap()
        .align(rune::Align::Center)
}

/// The frame's sentence; the numbers come from the run's progress (none reported: no numbers).
pub(crate) fn dropped_line(progress: Option<(u64, u64)>) -> String {
    match progress {
        Some((n, m)) => format!(
            "The connection dropped at item {n} of {m}. Nothing was lost: your vault is still on this PC, offline."
        ),
        None => {
            "The connection dropped. Nothing was lost: your vault is still on this PC, offline."
                .into()
        }
    }
}

fn failed(s: &State, t: &Theme) -> El {
    let note = row()
        .key("up-failed-note")
        .gap(10.0)
        .px(14.0)
        .py(12.0)
        .radius(10.0)
        .fill(t.hover)
        .child(
            row()
                .w(16.0)
                .h(16.0)
                .radius(8.0)
                .border(1.5, t.text_secondary)
                .center()
                .child(label(
                    "up-failed-note-i",
                    "i",
                    type_::CAPTION,
                    t.text_secondary,
                )),
        )
        .child(
            centred(
                "lede",
                "Try again picks up where it stopped. Items already uploaded aren't sent twice.",
                type_::BODY,
                t.text_secondary,
            )
            .align(rune::Align::Start)
            .grow(1.0),
        );
    let c = col()
        .gap(12.0)
        .child(row().justify_center().child(failed_mark(t)))
        .child(centred("title", "Sync didn't finish", H1, t.text));
    // A dropped connection gets the frame's line with the count; everything else says what it is.
    let body = match s.problem {
        Some(words) if !s.upgrade.dropped => words.to_string(),
        _ => dropped_line(s.upgrade.progress()),
    };
    c.child(centred(
        "up-failed-body",
        &body,
        type_::BODY,
        t.text_secondary,
    ))
    .child(note)
    .child(primary("up-try-again", "Try again", t).on_press(|s: &mut State| s.up_try_again()))
    .child(cancel("up-back", "Not now", t).fill(t.white))
    .child(
        row()
            .key("up-start-over")
            .role("button")
            .label("Start over")
            .h(32.0)
            .center()
            .child(label(
                "up-start-over-label",
                "Start over",
                type_::LABEL,
                t.text_tertiary,
            ))
            .on_press(|s: &mut State| s.up_start_over()),
    )
}

#[cfg(test)]
mod tests {
    use super::dropped_line;

    #[test]
    fn the_failed_line_has_the_count_only_when_core_reported_one() {
        assert!(dropped_line(Some((184, 300))).contains("item 184 of 300"));
        assert!(!dropped_line(None).contains("item"));
    }
}
