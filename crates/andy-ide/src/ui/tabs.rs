//! The tab strip above the editor.
//!
//! The strip is drawn by hand rather than by the dock, because the editor keeps
//! its own tab model: the strip has to show dirty markers and offer per-tab
//! closing with the unsaved-changes guard.

use egui::Ui;

use crate::state::{Action, AppState};

/// Draws one button per open file; the active one is highlighted and the dirty
/// ones carry a bullet.
pub fn strip(ui: &mut Ui, state: &mut AppState) {
    let root = state.project.as_ref().map(|project| project.root());
    let paths: Vec<std::path::PathBuf> = state
        .tabs
        .items()
        .iter()
        .map(|item| item.path.clone())
        .collect();
    let labels = crate::state::tab_labels(&paths, root);
    // Where each open file lives: its path from the project root, or the crate it came from and
    // the path inside that crate. On the hint rather than in the label, because a label is a tab
    // and a path is long.
    let tips: Vec<String> = paths
        .iter()
        .map(|path| crate::state::tab_tip(path, root))
        .collect();
    let entries: Vec<(usize, String, bool)> = labels
        .into_iter()
        .enumerate()
        .map(|(index, label)| (index, label, state.tabs.dirty(index)))
        .collect();

    let active = state.tabs.active();
    let header_height = f32::from(state.config.inner_tabs_height.clamp(
        ide_core::INNER_TABS_HEIGHT_MIN,
        ide_core::INNER_TABS_HEIGHT_MAX,
    ));
    let mut activate = None;
    let mut close = None;

    crate::ui::top_band(ui, header_height, |ui| {
        ui.horizontal_centered(|ui| {
            egui::ScrollArea::horizontal()
                .id_salt("tab_strip")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        for (index, name, dirty) in &entries {
                            let title = if *dirty {
                                format!("{name} •")
                            } else {
                                name.clone()
                            };
                            let here = active == Some(*index);
                            let label = if here {
                                egui::RichText::new(title).strong()
                            } else {
                                egui::RichText::new(title)
                            };
                            let mut tab = egui::Button::selectable(here, label);
                            if here {
                                tab = tab.fill(ui.visuals().selection.bg_fill);
                            }
                            let response = ui.add(tab).on_hover_text(&tips[*index]);
                            if response.clicked() {
                                activate = Some(*index);
                            }
                            if response.middle_clicked() {
                                close = Some(*index);
                            }
                            if ui.small_button("x").on_hover_text("close").clicked() {
                                close = Some(*index);
                            }
                            ui.add_space(2.0);
                        }
                    });
                });
        });
    });
    ui.add_space(6.0);

    if let Some(index) = activate {
        // Arriving at a tab is arriving at the caret.
        state.focus_tab(index);
    }
    if let Some(index) = close {
        state.pending.push(Action::CloseTab(index));
    }
}
