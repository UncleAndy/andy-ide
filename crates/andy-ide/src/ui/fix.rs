//! The fixes a server offers at the caret: a list to pick from, like rename's preview.
//!
//! Nothing is rewritten until a fix is chosen, and choosing one applies its
//! edits to every file it touches. The list is short on purpose: the server
//! is asked at the caret, and only actions that carry text edits can be
//! applied by an editor that speaks edits rather than commands.

use egui::{Key, Modifiers};
use shadcn_egui::components::dialog::Dialog;

use crate::lsp::Fix;

/// The state of the quick-fix list.
#[derive(Debug, Default)]
pub struct FixList {
    pub open: bool,
    pub actions: Vec<Fix>,
}

impl FixList {
    pub fn new() -> Self {
        Self::default()
    }

    /// Shows the server's answer: the fixes it offered at the caret.
    pub fn present(&mut self, actions: Vec<Fix>) {
        self.actions = actions;
        self.open = true;
    }

    /// Closes the list and forgets the answer.
    pub fn close(&mut self) {
        self.open = false;
        self.actions.clear();
    }

    /// Draws the list; returns the index of the fix chosen this frame.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<usize> {
        if !self.open {
            return None;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close();
            return None;
        }
        let mut open = true;
        let mut picked = None;
        Dialog::new("quick_fix", "Quick fix")
            .width(420.0)
            .show(ctx, &mut open, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (index, action) in self.actions.iter().enumerate() {
                            if ui.selectable_label(false, &action.title).clicked() {
                                picked = Some(index);
                            }
                        }
                    });
            });
        if !open {
            self.close();
        }
        picked
    }
}
