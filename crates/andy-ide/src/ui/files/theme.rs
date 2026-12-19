//! The colours a Files pane uses, taken from the window's own theme.

use egui::{Color32, Ui};

/// The colours of one pane. The names follow the upstream panel that this
/// panel was adapted from, but the values come from the current andy-ide theme.
#[derive(Clone, Copy, Debug)]
pub struct PaneColors {
    pub dir: Color32,
    pub file: Color32,
    pub exec: Color32,
    pub link: Color32,
    pub hidden: Color32,
    pub selected_bg: Color32,
    pub selected_fg: Color32,
    pub cursor_bg: Color32,
    pub cursor_fg: Color32,
    pub marked: Color32,
    pub header: Color32,
    pub header_bg: Color32,
}

pub fn pane_colors(ui: &Ui) -> PaneColors {
    let visuals = ui.visuals();
    PaneColors {
        dir: visuals.hyperlink_color,
        file: visuals.text_color(),
        exec: visuals.warn_fg_color,
        link: visuals.hyperlink_color,
        hidden: visuals.weak_text_color(),
        selected_bg: visuals.selection.bg_fill,
        selected_fg: visuals.text_color(),
        cursor_bg: visuals.selection.bg_fill.gamma_multiply(0.35),
        cursor_fg: visuals.text_color(),
        marked: visuals.selection.stroke.color,
        header: visuals.weak_text_color(),
        header_bg: visuals.faint_bg_color,
    }
}
