//! What the setup's window shows; every sentence is from the INDEX of design/pass-setup-windows-2026-12,
//! but for an update that failed.

use beebeeb_pass_setup::plan::{self, Part};
use rune::{
    Color, Cx, El, Family, Icon, Key, LiveRegion, LoopSpec, TextStyle, Tx, col, el, row, text,
};

use super::icons::{ARC, CHECK, MARK_B, MARK_DISC, MARK_GAP, MARK_KEY, RING};
use super::tokens::{self, Theme};
use super::{Page, State};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const H1: TextStyle = TextStyle::new(21.0, 600.0).lh(27.0).tracking(-0.315);
const BODY: TextStyle = TextStyle::new(13.5, 400.0).lh(20.0);
const STEP: TextStyle = TextStyle::new(13.5, 400.0).lh(18.0);
const STEP_NOW: TextStyle = TextStyle::new(13.5, 600.0).lh(18.0);
const MONO: TextStyle = TextStyle::new(12.0, 500.0).family(Family::Mono).lh(17.0);

pub(super) fn view(s: &State, cx: &mut Cx<State>) -> El {
    // Return presses the button that has the focus, not always the yellow one.
    cx.web_focus();
    let t = tokens::theme(cx.system_dark());
    let (body, foot) = page(s, &t);
    let main = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .pt(34.0)
        .pb(22.0)
        .px(28.0)
        .pl(32.0)
        .child(body.gap(10.0).grow(1.0).min_h(0.0))
        .child(foot.gap(8.0).justify_end().min_h(32.0));
    row()
        .key("setup")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(side())
        .child(main)
}

/// The yellow of the icon with the whole mark on it.
fn side() -> El {
    let rgb = |s: &str| rune::color::hex(s).unwrap_or(Color::BLACK);
    let (amber, ink) = (rgb("#f5b800"), rgb("#1a1714"));
    let mark =
        |icon: &'static Icon, c: Color| rune::icon(icon, 270.0).color(c).absolute(-61.0, 29.0);
    el().w(196.0)
        .h_full()
        .fill(amber)
        .clip_rounded(0.0)
        .a11y_hidden()
        .child(mark(&MARK_B, ink))
        .child(mark(&MARK_GAP, amber))
        .child(mark(&MARK_DISC, ink))
        .child(mark(&MARK_KEY, amber))
}

fn close(_: &mut State, tx: &mut Tx) {
    tx.close_window();
}

/// What stands on the page, and its buttons.
fn page(s: &State, t: &Theme) -> (El, El) {
    let (job, remove) = (s.job, s.job.remove);
    match &s.page {
        Page::Ask if remove => (
            col()
                .child(title("Remove Beebeeb Pass?", t))
                .child(words("text", "Only the program goes. Your vault is not deleted. What Pass keeps on this PC stays, locked, for when you install it again.", t)),
            row()
                .child(button("keep", "Keep Pass", false, t).on_press_tx(close))
                .child(button("remove", "Remove", true, t).on_press(State::go)),
        ),
        Page::Ask => {
            let (head, press) = match &job.old {
                None => (
                    col().child(title("Install Beebeeb Pass", t)).child(words("text", &format!("Setup installs version {VERSION} for you on this PC. It takes a few seconds, and Windows does not ask for an administrator."), t)),
                    "Install",
                ),
                Some(old) => (
                    col()
                        .child(title("Update Beebeeb Pass", t))
                        .child(words("text", &format!("Version {old} is on this PC. Setup replaces it with version {VERSION}."), t))
                        .child(words("text-2", "Your vault and your settings stay as they are.", t)),
                    if plan::at_least(old, VERSION) { "Install again" } else { "Update" },
                ),
            };
            // Windows names no desktop folder: no tick that could do nothing.
            let head = match job.paths.desktop {
                Some(_) => head.child(tick(s.desktop, t)),
                None => head,
            };
            (
                head,
                row()
                    .child(button("cancel", "Cancel", false, t).on_press_tx(close))
                    .child(button("install", press, true, t).on_press(State::go)),
            )
        }
        Page::Waiting(_) => (
            col()
                .child(title("Pass is still open", t))
                .child(words("text", "Close the window of Pass. Setup goes on by itself as soon as it is closed.", t))
                .child(
                    row().gap(10.0).center_y().pt(6.0).child(spinner(t)).child(
                        text("Waiting for Pass to close").key("waiting").font(STEP).color(t.text_secondary),
                    ),
                ),
            row().child(button("stop-waiting", "Cancel", false, t).on_press_tx(close)),
        ),
        Page::Working(_) => (working(s, t), row()),
        Page::Ready => {
            let (head, line) = match (remove, &job.old) {
                (true, _) => ("Pass is removed", "The program is gone from this PC. Your vault is not deleted.".to_string()),
                (false, Some(_)) => ("Pass is up to date", format!("This PC now has version {VERSION}.")),
                (false, None) => ("Pass is ready", "You find it in the Start menu. Open it now to sign in, or to make your vault.".to_string()),
            };
            let done = el().size(52.0, 52.0).center().radius(26.0).fill(t.green).child(rune::icon(&CHECK, 26.0).color(t.white));
            let mut body = col()
                .child(row().pb(8.0).a11y_hidden().child(done))
                .child(title(head, t))
                .child(words("text", &line, t));
            if let Some(note) = &s.note {
                body = body.child(words("note", note, t).color(tokens::red_text(t.dark)).live_region(LiveRegion::Assertive));
            }
            let shut = button("close", "Close", remove, t).on_press_tx(close);
            let foot = match remove {
                true => row().child(shut),
                false => row().child(shut).child(button("open", "Open Beebeeb Pass", true, t).on_press_tx(State::open_pass)),
            };
            (body, foot)
        }
        Page::Failed(f) => {
            let (line, what) = match &f.denied {
                // It breaks after a backslash, not inside a name.
                Some(folder) => (
                    "Windows did not let Setup write in this folder:",
                    mono(folder, folder.replace('\\', "\\\u{200b}").replace(' ', "\u{a0}"), t),
                ),
                None => ("Setup could not finish.", mono(&f.reason, f.reason.clone(), t)),
            };
            let (head, after) = match (remove, f.kept) {
                (true, _) => ("Pass is not removed", "Nothing in your vault has changed."),
                (false, true) => ("Pass was not updated", "The Pass you had is still there. Nothing in your vault has changed."),
                (false, false) => ("Pass is not installed", "Nothing in your vault has changed."),
            };
            (
                col()
                    .child(title(head, t))
                    .child(words("text", line, t))
                    .child(what)
                    .child(words("text-2", after, t)),
                row()
                    .child(button("close-failed", "Close", false, t).on_press_tx(close))
                    .child(button("again", "Try again", true, t).on_press(State::again)),
            )
        }
    }
}

fn working(s: &State, t: &Theme) -> El {
    let head = match (s.job.remove, &s.job.old) {
        (true, _) => "Removing…",
        (false, Some(_)) => "Updating…",
        (false, None) => "Installing…",
    };
    let all = s.parts.len().max(1);
    let bar = row()
        .key("bar")
        .role("progressbar")
        .label(head)
        .range_value(s.done as f64, 0.0, all as f64)
        .w_full()
        .h(6.0)
        .radius(3.0)
        .fill(t.tile)
        .child(
            el().w_frac(s.done as f32 / all as f32)
                .h(6.0)
                .radius(3.0)
                .fill(t.accent),
        );
    let body = col().child(title(head, t)).child(bar);
    if s.job.remove {
        return body;
    }
    let mut lines = col().gap(11.0).pt(10.0);
    let mut before = true;
    for (key, name, part) in [
        ("step-app", "Pass itself", Part::App),
        (
            "step-browsers",
            "Your browsers can reach Pass",
            Part::Browsers,
        ),
        ("step-start", "The Start menu", Part::StartMenu),
    ] {
        let done = s.ready(part);
        let mark = match (done, before) {
            (true, _) => el()
                .size(18.0, 18.0)
                .center()
                .radius(9.0)
                .fill(t.green)
                .child(rune::icon(&CHECK, 12.0).color(t.white)),
            (false, true) => spinner(t),
            (false, false) => el().size(18.0, 18.0).radius(9.0).border(1.5, t.card_border),
        };
        let font = if before && !done { STEP_NOW } else { STEP };
        let said = if done {
            format!("{name}, done")
        } else {
            name.to_string()
        };
        lines = lines.child(
            row()
                .key(key)
                .role("listitem")
                .label(said)
                .gap(10.0)
                .center_y()
                .child(mark)
                .child(text(name).font(font).color(t.text)),
        );
        before = done;
    }
    body.child(lines)
}

fn title(words: &str, t: &Theme) -> El {
    text(words.to_string())
        .key("title")
        .role("heading")
        .level(1)
        .live_region(LiveRegion::Polite)
        .font(H1)
        .color(t.text)
}

fn words(key: &str, words: &str, t: &Theme) -> El {
    text(words.to_string())
        .key(key.to_string())
        .font(BODY)
        .color(t.text_secondary)
        .wrap()
        .max_w(330.0)
}

/// A folder or what Windows said; `said` is the same for a screen reader.
fn mono(said: &str, shown: String, t: &Theme) -> El {
    let line = text(shown)
        .key("what")
        .label(said.to_string())
        .font(MONO)
        .color(t.text_secondary)
        .wrap_anywhere()
        .max_lines(4);
    col()
        .w(330.0)
        .px(10.0)
        .py(7.0)
        .radius(6.0)
        .fill(t.field)
        .child(line)
}

fn spinner(t: &Theme) -> El {
    el().size(18.0, 18.0)
        .a11y_hidden()
        .child(
            rune::icon(&RING, 18.0)
                .color(t.card_border)
                .absolute(0.0, 0.0),
        )
        .child(
            rune::icon(&ARC, 18.0)
                .color(t.accent)
                .absolute(0.0, 0.0)
                .looping(LoopSpec::rotation(0.9)),
        )
}

fn tick(on: bool, t: &Theme) -> El {
    let square = el().size(18.0, 18.0).center().radius(5.0);
    let square = match on {
        true => square
            .fill(t.accent)
            .child(rune::icon(&CHECK, 12.0).color(t.accent_text_on)),
        false => square.border(1.5, t.card_border),
    };
    let line = row()
        .key("desktop")
        .role("checkbox")
        .label("Put Pass on the desktop")
        .checked(on)
        .focusable(true)
        .gap(9.0)
        .center_y()
        .child(square)
        .child(
            text("Put Pass on the desktop")
                .font(TextStyle::new(13.0, 400.0).lh(18.0))
                .color(t.text),
        )
        // Space is the tick; Return stays with the yellow button.
        .on_key(|s: &mut State, ev, _| {
            let go = ev.key == Key::Enter;
            if go {
                s.go();
            }
            go
        })
        .on_press(|s: &mut State| s.desktop = !s.desktop);
    row().pt(8.0).child(line)
}

/// The yellow one takes Return.
fn button(key: &str, words: &str, yellow: bool, t: &Theme) -> El {
    let b = row()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .h(32.0)
        .px(16.0)
        .center()
        .radius(8.0)
        .focusable(true);
    let (b, font, ink) = match yellow {
        true => (
            b.fill(t.accent).default_button(),
            tokens::type_::LABEL,
            t.accent_text_on,
        ),
        false => (
            b.fill(t.paper)
                .border(1.0, t.card_border)
                .hover(t.hover)
                .press(t.press),
            tokens::type_::BUTTON,
            t.text,
        ),
    };
    b.child(text(words.to_string()).font(font).color(ink))
}
