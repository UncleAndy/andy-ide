//! The editor tab: the tab strip and the text area of the active document.

use egui::Ui;

use crate::editor::font;
use crate::editor::theme;
use crate::editor::view;
use crate::state::AppState;
use crate::ui::preview;
use crate::ui::tabs;

/// Draws the tab strip, then the active buffer — or the Markdown preview, which takes the
/// whole of the editing room when it is switched on for a Markdown file.
pub fn panel(ui: &mut Ui, state: &mut AppState) {
    // The hint under the pointer belongs to this panel: while it is not drawn, there is
    // no text under the pointer to ask about, and a spot left over from an earlier frame
    // would follow the pointer into whichever panel the person is actually using.
    state.editor_drawn = true;
    // The language server is warmed now, not at the first question: a cold rust-analyzer takes ten seconds
    // or so, and a person who has to wait that out on their first hint has waited for nothing.
    state.warm_the_server();
    tabs::strip(ui, state);

    let Some(_) = state.tabs.active() else {
        ui.centered_and_justified(|ui| {
            ui.weak("Double-click a file in the project tree to open it.");
        });
        return;
    };

    let markdown = state
        .active_buffer()
        .map(|buffer| preview::is_markdown(&buffer.path))
        .unwrap_or(false);

    // The Preview switch is for Markdown files: for any other file the row is not
    // drawn at all, and its height belongs to the text.
    if markdown {
        ui.horizontal(|ui| {
            ui.toggle_value(&mut state.preview_open, "Preview")
                .on_hover_text("Ctrl+Shift+M");
        });
    }

    // The find-and-replace bar stands above the text, and above the preview as well: it
    // belongs to the file, whichever way the file is being shown.
    if state.search.open {
        crate::ui::search::bar(ui, state);
    }

    let palette = theme::palette_of(state.config.editor_theme, state.config.theme);
    let font = font::font_id(state.config.editor_font, state.config.editor_font_size);
    // The margin marks are read before the buffer is borrowed: both live in the state,
    // and a file being edited has both.
    let marks = match state.active_buffer() {
        Some(buffer) => {
            let path = buffer.path.clone();
            state.git.marks(&path).to_vec()
        }
        None => Vec::new(),
    };
    // The preview stands in the place of the source, across the whole of the editing room:
    // shown beside it, every line appears twice — once as written and once as read — and
    // neither of them has the width to be read in.
    if state.preview_open && markdown {
        let now = std::time::Instant::now();
        let text = state
            .active_buffer()
            .map(|buffer| buffer.text().to_owned())
            .unwrap_or_default();
        // The preview follows the text with the delay it decides on itself, and says so while
        // it waits.
        state.preview.update(&text, now);
        // Only the wait is worth saying: the switch above is already lit and says whose
        // page this is.
        if state.preview.shown() != text {
            ui.weak("(updating)");
        }
        state.preview.show(ui, &mut state.commonmark);
        return;
    }

    // Read before the buffer is borrowed: both live on the state.
    let fix_lines: Vec<u32> = match state.active_buffer() {
        Some(buffer) => state
            .fix_bulbs
            .iter()
            .map(|offset| buffer.doc.char_to_line_col(*offset).0 as u32)
            .collect(),
        None => Vec::new(),
    };
    let (changed, fix_clicked) = match state.active_buffer_mut() {
        Some(buffer) => view::ui(ui, buffer, palette, font, &marks, &fix_lines),
        None => (false, None),
    };
    if changed {
        state.sync_dirty();
    }
    if let Some(line) = fix_clicked {
        state.show_fixes_for_line(line);
    }
}
