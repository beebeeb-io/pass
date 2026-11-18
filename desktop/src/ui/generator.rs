//! The generator area of the screens.

#[allow(unused_imports)]
use super::*;

pub(super) fn generator(s: &State, t: &Theme) -> El {
    let o = s.gen_opts;
    let entropy = o.entropy_bits().map_or_else(|_| "Pick at least one kind of character.".to_string(), |b| format!("{b:.0} bits of entropy"));
    let out = if s.gen_out.is_empty() { "—".to_string() } else { s.gen_out.clone() };
    pane_frame(t)
        .child(label("gen-title", "Password generator", type_::TITLE, t.text))
        .child(label("gen-output", &out, type_::LIST_ITEM, t.text))
        .child(label("gen-entropy", &entropy, type_::CAPTION, t.text_secondary))
        .child(
            row()
                .gap(8.0)
                .child(label("gen-length", &format!("Length {}", o.length), type_::LIST_ITEM, t.text))
                .child(outline("gen-shorter", "−", t).on_press(|s: &mut State| {
                    s.gen_opts.length = s.gen_opts.length.saturating_sub(1).max(MIN_LEN);
                    s.regenerate();
                }))
                .child(outline("gen-longer", "+", t).on_press(|s: &mut State| {
                    s.gen_opts.length = (s.gen_opts.length + 1).min(MAX_LEN);
                    s.regenerate();
                })),
        )
        .child(
            row()
                .gap(8.0)
                .child(toggle("gen-lower", "a–z", o.lowercase, t).on_press(|s: &mut State| {
                    s.gen_opts.lowercase = !s.gen_opts.lowercase;
                    s.regenerate();
                }))
                .child(toggle("gen-upper", "A–Z", o.uppercase, t).on_press(|s: &mut State| {
                    s.gen_opts.uppercase = !s.gen_opts.uppercase;
                    s.regenerate();
                }))
                .child(toggle("gen-digits", "0–9", o.digits, t).on_press(|s: &mut State| {
                    s.gen_opts.digits = !s.gen_opts.digits;
                    s.regenerate();
                }))
                .child(toggle("gen-symbols", "#$%", o.symbols, t).on_press(|s: &mut State| {
                    s.gen_opts.symbols = !s.gen_opts.symbols;
                    s.regenerate();
                })),
        )
        .child(
            row()
                .gap(8.0)
                .child(primary("gen-again", "Generate", t).on_press(|s: &mut State| s.regenerate()))
                .child(outline("gen-copy", "Copy", t).on_press_tx(|s: &mut State, tx| {
                    s.touch();
                    if !s.gen_out.is_empty() {
                        copy_secret(tx, s.gen_out.clone());
                    }
                })),
        )
}
