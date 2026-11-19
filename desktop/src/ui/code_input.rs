//! Six separate digit boxes for the second-step code (PM-A26). The state stays one `TextEdit` (`State::code`): a
//! transparent input sits over the boxes and takes typing, paste and Backspace; the boxes only show its digits.
//! `normalize` keeps digits only (so a pasted "482 091" fills all six boxes) and caps the length; deleting
//! the last digit moves the active box back one.

#[allow(unused_imports)]
use super::*;

use std::sync::atomic::{AtomicBool, Ordering};

/// Backup-code mode: the field is a plain text input instead of the six boxes. UI-local (the screen is one at a
/// time), so `State` stays untouched; the back link and the toggle both go through `set_backup`.
static BACKUP: AtomicBool = AtomicBool::new(false);

pub(super) fn backup() -> bool {
    BACKUP.load(Ordering::Relaxed)
}

pub(super) fn set_backup(on: bool) {
    BACKUP.store(on, Ordering::Relaxed);
}

/// What the toggle link says, and the mode it switches to.
#[cfg(test)]
pub(super) fn toggled(backup: bool) -> bool {
    !backup
}

pub(super) const LEN: usize = 6;
const BOX_W: f32 = 44.0;
const BOX_H: f32 = 48.0;
const GAP: f32 = 8.0;

/// The digits in `raw`, at most `LEN`; everything else (spaces, dashes from a paste) is dropped.
pub(super) fn normalize(raw: &str) -> String {
    raw.chars().filter(char::is_ascii_digit).take(LEN).collect()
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

pub(super) fn code_boxes(edit: &TextEdit, t: &Theme, submit: impl Fn(&mut State, &mut rune::Tx) + 'static) -> El {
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
            .border(if i == active { 2.0 } else { 1.0 }, if i == active { t.accent } else { t.card_border });
        if !shown.is_empty() {
            b = b.child(label(&format!("code-digit-{i}"), &shown, type_::LIST_ITEM, t.text));
        }
        boxes = boxes.child(b);
    }
    let w = BOX_W * LEN as f32 + GAP * (LEN as f32 - 1.0);
    let capture = text_input(edit, type_::LIST_ITEM)
        .on_edit(|s: &mut State| tidy(&mut s.code))
        .on_submit(submit)
        .key("code-input")
        .label("Code".to_string())
        .single_line()
        .color(rune::oklch(0.0, 0.0, 0.0).alpha(0.0))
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
