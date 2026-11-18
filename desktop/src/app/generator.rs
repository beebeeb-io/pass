//! The generator area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    // -- generator -----------------------------------------------------------------------------------------

    pub fn regenerate(&mut self) {
        self.touch();
        self.gen_out = self.gen_opts.generate().unwrap_or_default();
    }

    pub fn open_generator(&mut self) {
        self.pane = Pane::Generator;
        self.regenerate();
    }

    /// Put a fresh password in the editor's nth field.
    pub fn generate_into(&mut self, n: usize) {
        self.touch();
        if let (Ok(pw), Some(f)) = (self.gen_opts.generate(), self.draft.fields.get_mut(n)) {
            f.value.replace_text(pw);
        }
    }

}
