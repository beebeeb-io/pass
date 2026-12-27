//! The generator area of the window state.

#[allow(unused_imports)]
use super::*;

impl State {
    // -- generator -----------------------------------------------------------------------------------------

    pub fn regenerate(&mut self) {
        self.touch();
        self.data.gen_copied = false;
        self.gen_out = export::make(
            self.data.gen_mode,
            &self.gen_opts,
            &self.data.phrase,
            self.data.pin_len,
        )
        .0
        .unwrap_or_default();
    }

    pub fn gen_entropy(&self) -> Result<f64, beebeeb_pass::generator::GeneratorError> {
        export::make(
            self.data.gen_mode,
            &self.gen_opts,
            &self.data.phrase,
            self.data.pin_len,
        )
        .1
    }

    pub fn open_generator(&mut self) {
        if self.still_editing() {
            return;
        }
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
