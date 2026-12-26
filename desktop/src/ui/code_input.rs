//! Six separate digit boxes for the two-factor code (PM-A26). The state stays one `TextEdit` (`State::code`): a
//! transparent input sits over the boxes and takes typing, paste and Backspace; the boxes only show its digits.
//! `normalize` keeps digits only (so a pasted "482 091" fills all six boxes) and caps the length; deleting
//! the last digit moves the active box back one. `tidy` runs when the field is handed out for an edit, so before
//! the edit lands: the text can hold one raw paste or a 7th digit until the next edit. The boxes draw the
//! normalised digits and `State::submit_code` normalises again.

#[allow(unused_imports)]
use super::*;

/// Backup-code mode: the field is a plain text input instead of the six boxes. Screen-local, kept beside the
/// sign-in state (`app/auth.rs`), which ends it with the attempt: on success, on the back link, on sign-out and
/// when a new sign-in starts. The toggle goes through `set_backup`.
pub(super) fn backup() -> bool {
    State::code_backup()
}

pub(super) fn set_backup(on: bool) {
    State::set_code_backup(on);
}

/// What the toggle link says, and the mode it switches to.
#[cfg(test)]
pub(super) fn toggled(backup: bool) -> bool {
    !backup
}

pub(super) const LEN: usize = State::CODE_LEN;
const BOX_W: f32 = 44.0;
const BOX_H: f32 = 48.0;
const GAP: f32 = 8.0;

/// The digits in `raw`, at most `LEN`; everything else (spaces, dashes from a paste) is dropped.
pub(super) fn normalize(raw: &str) -> String {
    State::code_digits(raw)
}

/// Typing or pasting `input` after `current`: appended, normalised.
#[cfg(test)]
pub(super) fn paste(current: &str, input: &str) -> String {
    normalize(&format!("{current}{input}"))
}

/// Backspace: the last digit goes, the active box moves back.
#[cfg(test)]
pub(super) fn backspace(current: &str) -> String {
    let mut d = normalize(current);
    d.pop();
    d
}

/// Keeps the field's text clean; run each time the field is handed out for editing.
pub(super) fn tidy(edit: &mut TextEdit) -> &mut TextEdit {
    if backup() {
        return edit;
    }
    let clean = normalize(&edit.text);
    if clean != edit.text {
        let n = clean.len();
        edit.text = clean;
        edit.anchor = n;
        edit.focus = n;
    }
    edit
}

pub(super) fn code_boxes(
    edit: &TextEdit,
    t: &Theme,
    submit: impl Fn(&mut State, &mut rune::Tx) + 'static,
) -> El {
    let digits: Vec<char> = normalize(&edit.text).chars().collect();
    let active = digits.len().min(LEN - 1);
    let mut boxes = row().gap(GAP);
    for i in 0..LEN {
        let shown = digits.get(i).map(|c| c.to_string()).unwrap_or_default();
        let mut b = row()
            .key(format!("code-box-{i}"))
            .w(BOX_W)
            .h(BOX_H)
            .center()
            .radius(8.0)
            .fill(if i == active { t.paper } else { t.field })
            .border(
                if i == active { 2.0 } else { 1.0 },
                if i == active { t.accent } else { t.card_border },
            );
        if !shown.is_empty() {
            b = b.child(label(
                &format!("code-digit-{i}"),
                &shown,
                type_::LIST_ITEM,
                t.text,
            ));
        }
        boxes = boxes.child(b);
    }
    let w = BOX_W * LEN as f32 + GAP * (LEN as f32 - 1.0);
    // The active box shows where the next digit goes: the input over it draws no caret and no selection of its own.
    let clear = rune::oklch(0.0, 0.0, 0.0).alpha(0.0);
    let capture = text_input(edit, type_::LIST_ITEM)
        .caret(clear, clear)
        .on_edit(|s: &mut State| tidy(&mut s.code))
        .on_submit(submit)
        .key("code-input")
        .label("Two-factor code".to_string())
        .single_line()
        .color(clear)
        .autofocus()
        .absolute(0.0, 0.0)
        .w(w)
        .h(BOX_H);
    col().w(w).h(BOX_H).child(boxes).child(capture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_mode_keeps_letters_and_the_toggle_flips_back() {
        set_backup(false);
        let mut e = TextEdit::default();
        e.text = "ab12-cd34".into();
        assert_eq!(tidy(&mut e).text, "1234");
        e.text = "ab12-cd34".into();
        set_backup(toggled(backup()));
        assert!(backup());
        assert_eq!(tidy(&mut e).text, "ab12-cd34");
        set_backup(toggled(backup()));
        assert!(!backup());
    }

    #[test]
    fn a_raw_paste_left_in_the_field_still_shows_and_sends_six_digits() {
        set_backup(false);
        // The edit lands after `tidy`: this is what the field can hold when Enter is pressed.
        let mut e = TextEdit::default();
        tidy(&mut e);
        e.text = "482 091".into();
        assert_eq!(normalize(&e.text), "482091");
        e.text = "4820917".into();
        assert_eq!(normalize(&e.text), "482091");
    }

    #[test]
    fn paste_fills_all_boxes() {
        assert_eq!(paste("", "482091"), "482091");
        assert_eq!(paste("", "482 091"), "482091");
        assert_eq!(paste("", "482-091-77"), "482091");
        assert_eq!(paste("48", "2091999"), "482091");
        assert_eq!(paste("", "abc"), "");
    }

    #[test]
    fn typing_and_backspace_walk_the_boxes() {
        let a = paste("", "4");
        let b = paste(&a, "8");
        assert_eq!(b, "48");
        assert_eq!(backspace(&b), "4");
        assert_eq!(backspace(""), "");
        assert_eq!(backspace("482091"), "48209");
    }
}
