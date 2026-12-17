//! The modal question the editor asks when it cannot decide alone: unsaved
//! edits against a file that changed on disk, a tab about to be closed, a
//! window about to be closed.
//!
//! Nothing is decided here: the modal only puts an [`Action`] on the queue, and
//! [`AppState::apply_pending`] carries it out after the frame. That keeps the
//! answer testable without a mouse.

use crate::state::{Action, AppState, Prompt, display_name};
use shadcn_egui::components::button::{Button, ButtonSize, ButtonVariant};
use shadcn_egui::components::dialog::Dialog;

fn prompt_button(ui: &mut egui::Ui, text: &str, variant: ButtonVariant) -> bool {
    ui.add(Button::new(text).variant(variant).size(ButtonSize::Xs))
        .clicked()
}

/// Draws the pending question, if there is one.
pub fn show(ctx: &egui::Context, state: &mut AppState) {
    let Some(prompt) = state.prompt.clone() else {
        return;
    };
    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    if escape {
        state.pending.push(Action::CancelPrompt);
        return;
    }
    let (id, title) = match &prompt {
        Prompt::ExternalChange { .. } => ("andy-ide-prompt-external", "Changed on disk"),
        Prompt::CloseTab { .. } => ("andy-ide-prompt-close-tab", "Unsaved changes"),
        Prompt::ForgetProject { .. } => ("andy-ide-prompt-forget", "Forget this project"),
        Prompt::DeletePath { .. } => ("andy-ide-prompt-delete", "Delete"),
        Prompt::Quit => ("andy-ide-prompt-quit", "Unsaved changes"),
    };
    let mut open = true;
    let answered =
        Dialog::new(id, title)
            .width(420.0)
            .show(ctx, &mut open, |ui| -> Option<Action> {
                let mut answer = None;
                match &prompt {
                    Prompt::ExternalChange { path } => {
                        ui.label(format!(
                        "{} was changed by something else, and this buffer has edits of its own.",
                        display_name(path)
                    ));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if prompt_button(ui, "Reload from disk", ButtonVariant::Default) {
                                answer = Some(Action::ReloadExternal(path.clone()));
                            }
                            if prompt_button(ui, "Keep my version", ButtonVariant::Outline) {
                                answer = Some(Action::KeepMine(path.clone()));
                            }
                        });
                    }
                    Prompt::CloseTab { index } => {
                        let name = state
                            .tabs
                            .items()
                            .get(*index)
                            .map(|item| display_name(&item.path))
                            .unwrap_or_default();
                        ui.label(format!("{name} has edits that are not saved."));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if prompt_button(ui, "Save and close", ButtonVariant::Default) {
                                answer = Some(Action::SaveAndCloseTab(*index));
                            }
                            if prompt_button(ui, "Close without saving", ButtonVariant::Destructive)
                            {
                                answer = Some(Action::ForceCloseTab(*index));
                            }
                            if prompt_button(ui, "Cancel", ButtonVariant::Ghost) {
                                answer = Some(Action::CancelPrompt);
                            }
                        });
                    }
                    Prompt::ForgetProject { path } => {
                        ui.label(format!(
                            "{} leaves the list of recent projects.",
                            path.display()
                        ));
                        ui.label("The directory and everything in it are left as they are.");
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if prompt_button(ui, "Forget it", ButtonVariant::Destructive) {
                                answer = Some(Action::ForgetProject(path.clone()));
                            }
                            if prompt_button(ui, "Cancel", ButtonVariant::Ghost) {
                                answer = Some(Action::CancelPrompt);
                            }
                        });
                    }
                    Prompt::DeletePath { path, dir } => {
                        if *dir {
                            ui.label(format!(
                                "{} and everything in it are deleted for good.",
                                path.display()
                            ));
                        } else {
                            ui.label(format!("{} is deleted for good.", path.display()));
                        }
                        ui.label(
                            "There is no undo in this window; the file system has no bin here.",
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if prompt_button(ui, "Delete", ButtonVariant::Destructive) {
                                answer = Some(Action::DeletePath(path.clone()));
                            }
                            if prompt_button(ui, "Cancel", ButtonVariant::Ghost) {
                                answer = Some(Action::CancelPrompt);
                            }
                        });
                    }
                    Prompt::Quit => {
                        let unsaved = state
                            .buffers
                            .values()
                            .filter(|buffer| buffer.is_dirty())
                            .count();
                        ui.label(format!("{unsaved} files have edits that are not saved."));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if prompt_button(ui, "Save all and quit", ButtonVariant::Default) {
                                state.pending.push(Action::SaveAll);
                                answer = Some(Action::Quit);
                            }
                            if prompt_button(ui, "Quit without saving", ButtonVariant::Destructive)
                            {
                                answer = Some(Action::Quit);
                            }
                            if prompt_button(ui, "Cancel", ButtonVariant::Ghost) {
                                answer = Some(Action::CancelPrompt);
                            }
                        });
                    }
                }
                answer
            });
    let answer = answered.flatten();
    if let Some(action) = answer {
        // "Save all and quit" needs the quit too, in that order.
        if prompt == Prompt::Quit && action == Action::SaveAll {
            state.pending.push(Action::SaveAll);
            state.pending.push(Action::Quit);
        } else {
            state.pending.push(action);
        }
    } else if !open {
        // The dialog's own close button or a click on the backdrop dismisses the question
        // the same way Cancel does.
        state.pending.push(Action::CancelPrompt);
    }
}
