//! The colours a Files pane uses. `Auto` follows the window's theme; named
//! schemes are the classic Midnight Commander palettes, independent of it.

use egui::{Color32, Ui};
use ide_core::{FilesMarkStyle, FilesTheme};

/// The colours of one pane. The names follow the upstream panel that this
/// panel was adapted from.
#[derive(Clone, Copy, Debug)]
pub struct PaneColors {
    pub background: Color32,
    /// Borders around a pane and the lines under the header and above the footer.
    pub frame: Color32,
    pub mark_style: FilesMarkStyle,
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

/// Midnight Commander's `default.ini` (`misc/skins/default.ini`):
/// lightgrey on blue, white directories, bright green executables, yellow on
/// blue marks and header, black on cyan selection.
const MC: PaneColors = PaneColors {
    background: rgb(0x00, 0x00, 0xAA),
    frame: rgb(0xFF, 0xFF, 0xFF),
    mark_style: FilesMarkStyle::Bold,
    dir: rgb(0xFF, 0xFF, 0xFF),
    file: rgb(0xC0, 0xC0, 0xC0),
    exec: rgb(0x00, 0xFF, 0x00),
    link: rgb(0xC0, 0xC0, 0xC0),
    hidden: rgb(0x80, 0x80, 0x80),
    selected_bg: rgb(0x00, 0x00, 0xAA),
    selected_fg: rgb(0xFF, 0xFF, 0x00),
    cursor_bg: rgb(0x00, 0xAA, 0xAA),
    cursor_fg: rgb(0x00, 0x00, 0x00),
    marked: rgb(0xFF, 0xFF, 0x00),
    header: rgb(0xFF, 0xFF, 0x00),
    header_bg: rgb(0x00, 0x00, 0xAA),
};

/// Midnight Commander's `dark.ini` (`misc/skins/dark.ini`):
/// lightgrey on black, white directories, bright magenta executables, yellow
/// marks and header on black, black on cyan selection.
const MC_DARK: PaneColors = PaneColors {
    background: rgb(0x00, 0x00, 0x00),
    frame: rgb(0xC0, 0xC0, 0xC0),
    mark_style: FilesMarkStyle::Bold,
    dir: rgb(0xFF, 0xFF, 0xFF),
    file: rgb(0xC0, 0xC0, 0xC0),
    exec: rgb(0xFF, 0x00, 0xFF),
    link: rgb(0xC0, 0xC0, 0xC0),
    hidden: rgb(0x80, 0x80, 0x80),
    selected_bg: rgb(0x00, 0x00, 0x00),
    selected_fg: rgb(0xFF, 0xFF, 0x00),
    cursor_bg: rgb(0x00, 0xAA, 0xAA),
    cursor_fg: rgb(0x00, 0x00, 0x00),
    marked: rgb(0xFF, 0xFF, 0x00),
    header: rgb(0xFF, 0xFF, 0x00),
    header_bg: rgb(0x00, 0x00, 0x00),
};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub fn pane_colors(
    ui: &Ui,
    theme: FilesTheme,
    mark_style: FilesMarkStyle,
    line_color: Option<[u8; 3]>,
) -> PaneColors {
    let mut colors = match theme {
        FilesTheme::Mc => PaneColors { mark_style, ..MC },
        FilesTheme::McDark => PaneColors {
            mark_style,
            ..MC_DARK
        },
        FilesTheme::Auto => {
            let visuals = ui.visuals();
            PaneColors {
                background: visuals.panel_fill,
                frame: visuals.widgets.noninteractive.bg_stroke.color,
                mark_style,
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
    };
    if let Some([r, g, b]) = line_color {
        colors.frame = rgb(r, g, b);
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_files_themes_are_the_midnight_commander_palettes() {
        assert_eq!(MC.background, rgb(0x00, 0x00, 0xAA));
        assert_eq!(MC.frame, rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(MC.file, rgb(0xC0, 0xC0, 0xC0));
        assert_eq!(MC.exec, rgb(0x00, 0xFF, 0x00));
        assert_eq!(MC.cursor_bg, rgb(0x00, 0xAA, 0xAA));
        assert_eq!(MC_DARK.background, rgb(0x00, 0x00, 0x00));
        assert_eq!(MC_DARK.exec, rgb(0xFF, 0x00, 0xFF));
        assert_ne!(MC.background, MC_DARK.background);
        assert_ne!(MC.exec, MC_DARK.exec);
    }

    #[test]
    fn the_line_colour_follows_mc_white_unless_the_theme_overrides_it() {
        let ctx = egui::Context::default();
        let mut mc = None;
        let mut custom = None;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            mc = Some(pane_colors(ui, FilesTheme::Mc, FilesMarkStyle::Bold, None));
            custom = Some(pane_colors(
                ui,
                FilesTheme::Mc,
                FilesMarkStyle::Bold,
                Some([1, 2, 3]),
            ));
        });
        output.textures_delta.clear();
        assert_eq!(mc.unwrap().frame, rgb(0xFF, 0xFF, 0xFF));
        assert_eq!(custom.unwrap().frame, rgb(1, 2, 3));
    }
}
