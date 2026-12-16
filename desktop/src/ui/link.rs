//! The link area of the screens: new device by link (PM-A07..A10) and approving a sign-in (PM-A12..A17).
//! No logic here: the phases come from `app::link`, the QR rows from the crate through `flow::link`.

#[allow(unused_imports)]
use super::*;
use crate::app::link::{ApprPhase, Mode, NewPhase, ScanPhase};
use crate::flow::link::{Ended, Qr, Verdict};

const CELL: f32 = 5.0;

pub(super) fn view(s: &State, t: &Theme) -> El {
    let (new, appr) = s.link.snapshot();
    let body = match s.link.mode {
        Mode::New => new_device(s, &new, t),
        Mode::Approve => approve(s, &appr, t),
    };
    super::lock::lock_card(t, body)
}

fn end_words(e: Ended) -> (&'static str, &'static str) {
    match e {
        Ended::Denied => (
            "Sign-in denied",
            "The other device said no. Nothing was shared.",
        ),
        Ended::Expired => (
            "Code expired",
            "That request ran out of time. Start again to get a new code.",
        ),
        Ended::Failed(f) => ("That didn't work", f.words()),
    }
}

/// The QR from the crate's runs: a white square (the quiet zone is in the rows) of dark blocks.
fn qr(q: &Qr) -> El {
    let side = q.size as f32 * CELL;
    col()
        .key("link-qr")
        .w(side)
        .h(side)
        .fill(rune::Color::WHITE)
        .children(q.rows.iter().map(|runs| {
            row().h(CELL).children(runs.iter().flat_map(|&(gap, len)| {
                [
                    el().w(gap as f32 * CELL).h(CELL),
                    el().w(len as f32 * CELL).h(CELL).fill(rune::Color::BLACK),
                ]
            }))
        }))
}

fn new_device(s: &State, phase: &NewPhase, t: &Theme) -> El {
    let back = outline("link-back", "Use my master key instead", t)
        .on_press(|s: &mut State| s.close_link());
    match phase {
        NewPhase::Starting => col()
            .gap(12.0)
            .child(label("title", "Sign in with another device", H1, t.text))
            .child(label("link-wait", "Getting a code…", type_::BODY, t.text_secondary))
            .child(back),
        NewPhase::Waiting(q) => col()
            .gap(12.0)
            .child(label("title", "Sign in with another device", H1, t.text))
            .child(label("lede", "On a device that's already signed in to Pass, scan this code or choose Approve a sign-in and type the code below.", type_::BODY, t.text_secondary).wrap())
            .child(row().center().child(qr(q)))
            .child(label("link-code", &q.code, type_::CAPTION_MONO_SM, t.text).key("link-code"))
            .child(label("link-waiting", "Waiting for approval…", type_::STATUS, t.text_secondary))
            .child(problem_link(s, t))
            .child(back),
        NewPhase::Opening => col()
            .gap(12.0)
            .child(label("title", "Approved", H1, t.text))
            .child(label("link-opening", "Opening your vault…", type_::BODY, t.text_secondary)),
        NewPhase::Ended(e) => {
            let (title, words) = end_words(*e);
            col()
                .gap(12.0)
                .child(label("title", title, H1, t.text))
                .child(label("link-ended", words, type_::BODY, t.text_secondary).wrap())
                .child(primary("link-retry", "Try again", t).on_press(|s: &mut State| s.start_link_new()))
                .child(back)
        }
    }
}

fn problem_link(s: &State, t: &Theme) -> El {
    match s.link.problem {
        Some(words) => label(
            "link-problem",
            words,
            type_::STATUS,
            crate::tokens::red_text(t.dark),
        ),
        None => el().h(0.0),
    }
}

/// The camera way in (the QR on the new device) beside the typed short code, which stays as the fallback.
fn scan_block(s: &State, t: &Theme) -> El {
    let (phase, scanned) = s.link.scan_state();
    let mut c = col().gap(8.0);
    if scanned {
        c = c
            .child(label(
                "link-scanned",
                "Code scanned. Now type the code shown on the new device.",
                type_::BODY,
                t.text,
            ))
            .child(
                outline("link-scan-again", "Use the short code instead", t)
                    .on_press(|s: &mut State| s.link_scan_clear()),
            );
        return c;
    }
    match phase {
        ScanPhase::Looking => {
            c = c
                .child(
                    label(
                        "link-scanning",
                        "Camera on. Hold the code on the new device in front of it.",
                        type_::BODY,
                        t.text_secondary,
                    )
                    .wrap(),
                )
                .child(
                    outline("link-scan-stop", "Stop the camera", t)
                        .on_press(|s: &mut State| s.link_scan_stop()),
                );
        }
        ScanPhase::Idle | ScanPhase::Failed(_) => {
            if let ScanPhase::Failed(words) = phase {
                c = c.child(
                    label(
                        "link-scan-problem",
                        words,
                        type_::STATUS,
                        crate::tokens::red_text(t.dark),
                    )
                    .wrap(),
                );
            }
            c = c.child(
                outline("link-scan", "Scan with camera", t).on_press(|s: &mut State| s.link_scan()),
            );
        }
    }
    c.child(input(
        "link-pairing-input",
        "Short code",
        "XXXXX-XXXXX",
        &s.link.pairing,
        t,
        |s: &mut State| &mut s.link.pairing,
    ))
}

fn done_button(t: &Theme) -> El {
    primary("link-done", "Done", t).on_press(|s: &mut State| s.close_link())
}

fn approve(s: &State, phase: &ApprPhase, t: &Theme) -> El {
    match phase {
        ApprPhase::List(rows) => {
            let mut c = col()
                .gap(10.0)
                .child(label("title", "Sign in a new device", H1, t.text))
                .child(label("lede", "On the new device, open Beebeeb Pass and choose to sign in with another device. Type the two codes it shows. Only approve a sign-in you started.", type_::BODY, t.text_secondary).wrap())
                .child(scan_block(s, t))
                .child(input("link-code-input", "Code", "Code on the new device", &s.link.code, t, |s: &mut State| &mut s.link.code));
            if !(s.hello_ok && s.keybag.as_ref().is_some_and(|k| k.has_hello())) {
                c = c.child(input(
                    "link-password",
                    "Password",
                    "Your Beebeeb password",
                    &s.link.password,
                    t,
                    |s: &mut State| &mut s.link.password,
                ));
            }
            c = c
                .child(problem_link(s, t))
                .child(
                    primary("link-claim", "Continue", t).on_press(|s: &mut State| s.link_claim()),
                )
                .child(label(
                    "link-waiting-head",
                    "Waiting on this account",
                    type_::SECTION_LABEL,
                    t.text_secondary,
                ));
            c = match rows {
                None => c.child(label(
                    "link-wait",
                    "Looking for sign-ins…",
                    type_::BODY,
                    t.text_secondary,
                )),
                Some(r) if r.is_empty() => c.child(label(
                    "link-none",
                    "No sign-in is waiting.",
                    type_::BODY,
                    t.text_secondary,
                )),
                Some(r) => c.children(r.iter().enumerate().map(|(i, (id, device))| {
                    let (id, name) = (id.clone(), device.clone());
                    outline(&format!("link-req-{i}"), device, t)
                        .on_press(move |s: &mut State| s.link_review(id.clone(), name.clone()))
                })),
            };
            c.child(
                outline("link-refresh", "Check again", t)
                    .on_press(|s: &mut State| s.link_refresh()),
            )
            .child(outline("link-back", "Back", t).on_press(|s: &mut State| s.close_link()))
        }
        ApprPhase::Review { device, .. } => {
            let mut c = col()
                .gap(10.0)
                .child(label("title", "Approve this sign-in?", H1, t.text))
                .child(label("link-device", device, type_::TITLE, t.text))
                .child(label("lede", "Type the code shown on that device. If you didn't start this sign-in, deny it.", type_::BODY, t.text_secondary).wrap())
                .child(input("link-code-input", "Code", "Code on the new device", &s.link.code, t, |s: &mut State| &mut s.link.code));
            if !(s.hello_ok && s.keybag.as_ref().is_some_and(|k| k.has_hello())) {
                c = c.child(input(
                    "link-password",
                    "Password",
                    "Your Beebeeb password",
                    &s.link.password,
                    t,
                    |s: &mut State| &mut s.link.password,
                ));
            }
            c.child(problem_link(s, t))
                .child(
                    primary("link-approve", "Approve", t)
                        .on_press(|s: &mut State| s.link_approve()),
                )
                .child(outline("link-deny", "Deny", t).on_press(|s: &mut State| s.link_deny()))
        }
        ApprPhase::Finding => col()
            .gap(12.0)
            .child(label("title", "Looking for that sign-in…", H1, t.text))
            .child(
                label(
                    "link-finding",
                    &format!(
                        "Confirming it's you. {} may ask.",
                        crate::platform::unlock_name()
                    ),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(outline("link-cancel", "Cancel", t).on_press(|s: &mut State| s.close_link())),
        ApprPhase::Compare { device, short_code } => col()
            .gap(10.0)
            .child(label("title", "Is this you?", H1, t.text))
            .child(label(
                "link-asking",
                "This device is asking to sign in:",
                type_::BODY,
                t.text_secondary,
            ))
            .child(label("link-device", device, type_::TITLE, t.text))
            .child(
                label(
                    "lede",
                    "Approve only if the new device shows the same six digits.",
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(label("link-short", short_code, H1, t.text))
            .child(
                primary("link-approve", "Approve", t)
                    .on_press(|s: &mut State| s.link_decide(Verdict::Approve)),
            )
            .child(
                outline("link-deny", "Deny", t)
                    .on_press(|s: &mut State| s.link_decide(Verdict::Deny)),
            ),
        ApprPhase::Working { device } => col()
            .gap(12.0)
            .child(label("title", "Approving…", H1, t.text))
            .child(
                label(
                    "link-working",
                    &format!(
                        "Confirming it's you, then sending the key to {device}. {} may ask.",
                        crate::platform::unlock_name()
                    ),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            ),
        ApprPhase::Done { device } => col()
            .gap(12.0)
            .child(label("title", "Approved", H1, t.text))
            .child(
                label(
                    "link-ended",
                    &format!("{device} is now signed in."),
                    type_::BODY,
                    t.text_secondary,
                )
                .wrap(),
            )
            .child(done_button(t)),
        ApprPhase::Ended(e) => {
            let (title, words) = end_words(*e);
            col()
                .gap(12.0)
                .child(label("title", title, H1, t.text))
                .child(label("link-ended", words, type_::BODY, t.text_secondary).wrap())
                .child(
                    outline("link-list-again", "Back to sign-ins", t)
                        .on_press(|s: &mut State| s.link_again()),
                )
                .child(done_button(t))
        }
    }
}
