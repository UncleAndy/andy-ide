//! The colours of the window itself: what egui draws panels, fields and the editor on.
//!
//! egui's own light theme is white on white — `window_fill`, `panel_fill`, `faint_bg_color` and
//! `extreme_bg_color` all land within a few points of `#FFFFFF`, so a person cannot tell where a
//! panel ends and the editor begins and the window reads as one blank sheet. The light theme is laid
//! out here the way a light IDE is: the window is the darkest paper, the panels stand a step above
//! it, rows and fields take a tint of their own, and the editor is white — the brightest thing on
//! screen, because it is what is read. The dark theme stays egui's own.

use egui::Color32;
use ide_core::Theme;

/// The window behind the panels.
const WINDOW: Color32 = Color32::from_rgb(0xE3, 0xE6, 0xEB);
/// The panels themselves: the menu bar, the status bar, the tools.
const PANEL: Color32 = Color32::from_rgb(0xEF, 0xF1, 0xF4);
/// Rows that alternate, a code span, the stripe behind a list.
const FAINT: Color32 = Color32::from_rgb(0xE0, 0xE4, 0xEA);
/// Text fields, the editor, the terminal: the paper a person writes on.
const PAPER: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// The lines between things.
const LINE: Color32 = Color32::from_rgb(0xC3, 0xC9, 0xD2);
/// The menu bar across the top: the band a person reaches for first, a step darker than a panel,
/// the way a window's own menu strip is.
const MENU: Color32 = Color32::from_rgb(0xE1, 0xE5, 0xEA);
/// The strip the tabs stand on: the colour of the panels under it, not a band of its own. The space
/// beside the tabs used to be the brightest colour in the window, and darkening it a step too far
/// made the whole bar read as a separate, heavy thing.
const BAR: Color32 = PANEL;
/// A tab that is not in front — a shade below the strip, so it is still seen as a tab — and the same
/// tab under the pointer, and the tab in front, which stands a shade above the strip.
const TAB: Color32 = Color32::from_rgb(0xE7, 0xEB, 0xF0);
const TAB_HOVER: Color32 = Color32::from_rgb(0xF4, 0xF6, 0xF9);
/// The tab in front is the colour of the page it opens — the editor's own paper — as it is in the
/// standard's light theme.
const TAB_ACTIVE: Color32 = PAPER;
/// What a person picked, what the pointer is on, and what is being pressed.
const SELECTION: Color32 = Color32::from_rgb(0xC7, 0xDB, 0xF4);
const HOVER: Color32 = Color32::from_rgb(0xDD, 0xE2, 0xE9);
const PRESSED: Color32 = Color32::from_rgb(0xCD, 0xD4, 0xDE);
const LINK: Color32 = Color32::from_rgb(0x1B, 0x5E, 0xA8);

/// VS Code's own dark theme, which this window follows: the editor's paper, the panels beside it,
/// the band the menus stand on and the strip the tabs share with the panels. The numbers are
/// `editor.background`, `sideBar.background`, `menu.background` and `editorGroupHeader.tabsBackground`
/// of `Dark+`, not an approximation of them: a window that follows a standard should follow the
/// numbers, or it follows somebody's memory of them.
const DARK_PAPER: Color32 = Color32::from_rgb(0x1E, 0x1E, 0x1E);
const DARK_PANEL: Color32 = Color32::from_rgb(0x25, 0x25, 0x26);
const DARK_FAINT: Color32 = Color32::from_rgb(0x2A, 0x2D, 0x2E);
const DARK_LINE: Color32 = Color32::from_rgb(0x3C, 0x3C, 0x3C);
const DARK_MENU: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const DARK_TAB: Color32 = Color32::from_rgb(0x2D, 0x2D, 0x2D);
const DARK_SELECTION: Color32 = Color32::from_rgb(0x26, 0x4F, 0x78);
const DARK_HOVER: Color32 = Color32::from_rgb(0x2A, 0x2D, 0x2E);
const DARK_TEXT: Color32 = Color32::from_rgb(0xCC, 0xCC, 0xCC);
const DARK_LINK: Color32 = Color32::from_rgb(0x37, 0x94, 0xFF);

/// The status bar, in both themes: `statusBar.background` of VS Code, which is the same accent
/// blue under the light theme as under the dark one — the one band of the window that is colour
/// rather than paper.
pub const STATUS: Color32 = Color32::from_rgb(0x00, 0x7A, 0xCC);
/// The words on it.
pub const STATUS_TEXT: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);

/// The colours the window is drawn in.
pub fn visuals(theme: Theme) -> egui::Visuals {
    match theme {
        Theme::Dark => {
            let mut visuals = egui::Visuals::dark();
            visuals.window_fill = DARK_PAPER;
            visuals.panel_fill = DARK_PANEL;
            visuals.faint_bg_color = DARK_FAINT;
            visuals.extreme_bg_color = DARK_PAPER;
            visuals.code.bg_color = DARK_FAINT;
            visuals.hyperlink_color = DARK_LINK;
            visuals.window_stroke.color = DARK_LINE;
            visuals.override_text_color = Some(DARK_TEXT);
            visuals.widgets.noninteractive.bg_stroke.color = DARK_LINE;
            visuals.widgets.noninteractive.bg_fill = DARK_PANEL;
            visuals.widgets.noninteractive.weak_bg_fill = DARK_PANEL;
            visuals.widgets.inactive.weak_bg_fill = DARK_PANEL;
            visuals.widgets.inactive.bg_stroke.color = DARK_LINE;
            visuals.widgets.hovered.weak_bg_fill = DARK_HOVER;
            visuals.widgets.hovered.bg_stroke.color = DARK_LINE;
            visuals.widgets.active.weak_bg_fill = DARK_SELECTION;
            visuals.selection.bg_fill = DARK_SELECTION;
            visuals.selection.stroke.color = DARK_TEXT;
            visuals
        }
        Theme::Light => {
            let mut visuals = egui::Visuals::light();
            visuals.window_fill = WINDOW;
            visuals.panel_fill = PANEL;
            visuals.faint_bg_color = FAINT;
            visuals.extreme_bg_color = PAPER;
            visuals.code.bg_color = FAINT;
            visuals.hyperlink_color = LINK;
            visuals.window_stroke.color = LINE;
            // A separator, a frame, the outline of a widget: one line, not a hairline of white.
            visuals.widgets.noninteractive.bg_stroke.color = LINE;
            visuals.widgets.noninteractive.bg_fill = PANEL;
            visuals.widgets.noninteractive.weak_bg_fill = PANEL;
            // A button rests a shade off the panel and comes forward under the pointer.
            visuals.widgets.inactive.weak_bg_fill = PANEL;
            visuals.widgets.inactive.bg_stroke.color = LINE;
            visuals.widgets.hovered.weak_bg_fill = HOVER;
            visuals.widgets.hovered.bg_stroke.color = LINE;
            visuals.widgets.active.weak_bg_fill = PRESSED;
            visuals.selection.bg_fill = SELECTION;
            visuals.selection.stroke.color = LINK;
            visuals
        }
    }
}

/// The fill of the menu bar: a band of its own in both themes, the way a desktop paints the strip
/// a window's commands stand on.
pub fn menu_fill(theme: Theme) -> Color32 {
    match theme {
        Theme::Dark => DARK_MENU,
        Theme::Light => MENU,
    }
}

/// The fill of the strip the tabs stand on.
pub fn tab_bar_fill(theme: Theme) -> Color32 {
    match theme {
        Theme::Dark => DARK_PANEL,
        Theme::Light => BAR,
    }
}

/// The look of the dock: the tab bar, the tabs and the body under them.
///
/// egui_dock paints the tab bar in `extreme_bg_color`, which is the white of a text field, and the
/// body in the window fill; in the light theme that left the space beside the tabs as the brightest
/// thing on screen. The light theme gets the strip and the tabs from here, the dark one egui's own.
pub fn dock_style(style: &egui::Style, theme: Theme) -> egui_dock::Style {
    let mut dock = egui_dock::Style::from_egui(style);
    // The strip is the same grey in both themes; for the dark one that is egui's own colour.
    dock.tab_bar.bg_fill = tab_bar_fill(theme);
    if theme == Theme::Dark {
        dock.tab.tab_body.bg_fill = DARK_PANEL;
        dock.tab.inactive.bg_fill = DARK_TAB;
        dock.tab.inactive_with_kb_focus.bg_fill = DARK_TAB;
        dock.tab.hovered.bg_fill = DARK_TAB;
        dock.tab.active.bg_fill = DARK_PAPER;
        dock.tab.focused.bg_fill = DARK_PAPER;
        dock.tab.active_with_kb_focus.bg_fill = DARK_PAPER;
        dock.tab.focused_with_kb_focus.bg_fill = DARK_PAPER;
        for tab in [
            &mut dock.tab.inactive,
            &mut dock.tab.inactive_with_kb_focus,
            &mut dock.tab.hovered,
        ] {
            tab.outline_color = DARK_LINE;
            tab.text_color = Color32::from_rgb(0x96, 0x96, 0x96);
        }
        for tab in [
            &mut dock.tab.active,
            &mut dock.tab.focused,
            &mut dock.tab.active_with_kb_focus,
            &mut dock.tab.focused_with_kb_focus,
        ] {
            tab.outline_color = DARK_LINE;
            tab.text_color = Color32::from_rgb(0xFF, 0xFF, 0xFF);
        }
    }
    if theme == Theme::Light {
        dock.tab_bar.hline_color = LINE;
        dock.tab.tab_body.bg_fill = PANEL;
        dock.tab.inactive.bg_fill = TAB;
        dock.tab.inactive_with_kb_focus.bg_fill = TAB;
        dock.tab.hovered.bg_fill = TAB_HOVER;
        dock.tab.active.bg_fill = TAB_ACTIVE;
        dock.tab.focused.bg_fill = TAB_ACTIVE;
        dock.tab.active_with_kb_focus.bg_fill = TAB_ACTIVE;
        dock.tab.focused_with_kb_focus.bg_fill = TAB_ACTIVE;
        for tab in [
            &mut dock.tab.inactive,
            &mut dock.tab.inactive_with_kb_focus,
            &mut dock.tab.hovered,
        ] {
            tab.outline_color = LINE;
            tab.text_color = Color32::from_rgb(0x3C, 0x42, 0x4A);
        }
        for tab in [
            &mut dock.tab.active,
            &mut dock.tab.focused,
            &mut dock.tab.active_with_kb_focus,
            &mut dock.tab.focused_with_kb_focus,
        ] {
            tab.outline_color = LINE;
            tab.text_color = Color32::from_rgb(0x17, 0x1A, 0x1E);
        }
    }
    dock
}

/// The sizes the window is laid out by, following VS Code: the room inside a button, the strip the
/// menus stand on, the indent of a tree, and a scrollbar ten points wide that takes its room rather
/// than floating over the words.
///
/// The height of a row and the gaps between things are egui's own on purpose. They are close to the
/// standard's — 18 and three against 22 and four — and they are what every hand-tuned place in this
/// window was laid out against: the tables of an answer, the hint under the pointer, the row of the
/// code a click is measured on. Changing them is a stage of its own, with those places re-measured,
/// not a line in a theme.
pub fn metrics(style: &mut egui::Style) {
    // egui 0.38 raised the gaps between rows (3 -> 4) and the least height of an interactive
    // widget (18 -> 20). The window was laid out on the desktop's smaller numbers, and the
    // larger ones push every panel a little taller: three rows of a table or a transcript grow
    // by a line while their room does not, and a table or hint that fitted stops fitting.
    style.spacing.item_spacing = egui::vec2(8.0, 3.0);
    style.spacing.interact_size = egui::vec2(40.0, 18.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.menu_margin = egui::Margin::same(4);
    style.spacing.indent = 16.0;
    style.spacing.scroll.bar_width = 10.0;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.floating = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far apart two colours read, in the channel that differs most.
    fn apart(a: Color32, b: Color32) -> f32 {
        let gap = |x: u8, y: u8| (x as f32 - y as f32).abs();
        gap(a.r(), b.r())
            .max(gap(a.g(), b.g()))
            .max(gap(a.b(), b.b()))
    }

    /// WCAG contrast: the ratio an eye is measured by.
    fn contrast(a: Color32, b: Color32) -> f32 {
        fn channel(value: u8) -> f32 {
            let value = value as f32 / 255.0;
            if value <= 0.039_28 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        fn luminance(colour: Color32) -> f32 {
            0.2126 * channel(colour.r())
                + 0.7152 * channel(colour.g())
                + 0.0722 * channel(colour.b())
        }
        let (a, b) = (luminance(a), luminance(b));
        let (light, dark) = if a > b { (a, b) } else { (b, a) };
        (light + 0.05) / (dark + 0.05)
    }

    #[test]
    fn the_dark_theme_is_the_standard_one_and_not_egui_s_own() {
        // The window says it follows VS Code, so its surfaces are the standard's numbers: a theme
        // that says `Dark+` and draws something else is a promise nobody can keep.
        let visuals = visuals(Theme::Dark);
        for (colour, wanted, what) in [
            (visuals.panel_fill, DARK_PANEL, "the panels"),
            (visuals.extreme_bg_color, DARK_PAPER, "the editor"),
            (visuals.window_fill, DARK_PAPER, "the window"),
            (visuals.faint_bg_color, DARK_FAINT, "the rows"),
            (
                menu_fill(Theme::Dark),
                DARK_MENU,
                "the band of the commands",
            ),
            (
                tab_bar_fill(Theme::Dark),
                DARK_PANEL,
                "the strip of the tabs",
            ),
        ] {
            assert_eq!(colour, wanted, "{what} are not the standard's colour");
        }
        // And the words on it can be read: a palette is not only a set of fills.
        let ink = visuals.override_text_color.expect("no text colour");
        assert!(
            contrast(ink, visuals.panel_fill) >= 4.5,
            "the words on the panels are too faint: {ink:?} on {:?}",
            visuals.panel_fill
        );
        assert!(
            contrast(ink, visuals.extreme_bg_color) >= 4.5,
            "the words in the editor are too faint: {ink:?} on {:?}",
            visuals.extreme_bg_color
        );
    }

    #[test]
    fn the_sizes_are_a_desktops_and_not_egui_s_own() {
        // egui's controls are 18 points tall and its gaps are three and four; a window that follows a
        // desktop's measurements has to say so once, and this is the place it says it.
        let mut style = egui::Style::default();
        metrics(&mut style);
        assert_eq!(
            style.spacing.button_padding,
            egui::vec2(8.0, 3.0),
            "the room inside a button"
        );
        assert_eq!(style.spacing.scroll.bar_width, 10.0, "the scrollbar");
        assert!(
            !style.spacing.scroll.floating,
            "a scrollbar that floats over the words takes room from nothing"
        );
    }

    #[test]
    fn the_light_theme_is_not_paper_on_paper() {
        let visuals = visuals(Theme::Light);
        for (a, b, what) in [
            (
                visuals.window_fill,
                visuals.panel_fill,
                "the window and the panels",
            ),
            (
                visuals.panel_fill,
                visuals.extreme_bg_color,
                "the panels and the editor",
            ),
            (
                visuals.faint_bg_color,
                visuals.panel_fill,
                "the rows and the panels",
            ),
            (
                visuals.window_fill,
                visuals.extreme_bg_color,
                "the window and the editor",
            ),
        ] {
            assert!(
                apart(a, b) >= 6.0,
                "{what} are the same colour: {a:?} against {b:?}"
            );
        }
        assert!(
            contrast(visuals.extreme_bg_color, Color32::BLACK) > 15.0,
            "the editor is not paper: {:?}",
            visuals.extreme_bg_color
        );
    }

    #[test]
    fn the_light_theme_keeps_its_words_readable() {
        let visuals = visuals(Theme::Light);
        for (colour, what) in [
            (visuals.text_color(), "the text"),
            (visuals.weak_text_color(), "the weak text"),
            (visuals.hyperlink_color, "a link"),
            (visuals.selection.stroke.color, "the selection"),
        ] {
            for (background, where_is) in [
                (visuals.extreme_bg_color, "the editor"),
                (visuals.panel_fill, "a panel"),
            ] {
                assert!(
                    contrast(colour, background) >= 3.0,
                    "{what} on {where_is} reads {:.2}:1",
                    contrast(colour, background)
                );
            }
        }
    }

    #[test]
    fn the_tabs_stand_on_the_colour_of_the_panels() {
        // egui_dock paints the tab bar in the colour of a text field, so the space beside the tabs
        // was the brightest thing in a light window and a field's grey in a dark one. The strip is
        // the colour of the panels in both themes now, the tab in front is the colour of the page it
        // opens, and a tab that is not in front sits a shade off the strip.
        let style = egui::Style::default();
        for theme in [Theme::Dark, Theme::Light] {
            let dock = dock_style(&style, theme);
            let visuals = visuals(theme);
            assert_eq!(
                dock.tab_bar.bg_fill, visuals.panel_fill,
                "the strip the tabs stand on is not the colour of the panels in {theme:?}"
            );
            assert!(
                apart(dock.tab.inactive.bg_fill, dock.tab_bar.bg_fill) >= 6.0,
                "a tab is not told apart from the strip it stands on in {theme:?}"
            );
            assert_eq!(
                dock.tab.active.bg_fill, visuals.extreme_bg_color,
                "the tab in front is not the colour of the page it opens in {theme:?}"
            );
            for (tab, what) in [
                (&dock.tab.inactive, "a tab that is not in front"),
                (&dock.tab.active, "the tab in front"),
            ] {
                assert!(
                    contrast(tab.text_color, tab.bg_fill) >= 4.5,
                    "{what} reads {:.2}:1 in {theme:?}",
                    contrast(tab.text_color, tab.bg_fill)
                );
            }
        }
    }

    #[test]
    fn the_menu_band_stands_off_the_panels() {
        for theme in [Theme::Dark, Theme::Light] {
            let visuals = visuals(theme);
            let menu = menu_fill(theme);
            assert_ne!(menu, visuals.panel_fill, "the menu band is a panel");
            assert_ne!(menu, visuals.extreme_bg_color, "the menu band is the page");
            assert!(
                apart(menu, visuals.panel_fill) >= 6.0,
                "the menu band does not stand off the panels in {theme:?}"
            );
            let ink = visuals
                .override_text_color
                .unwrap_or_else(|| visuals.text_color());
            assert!(
                contrast(ink, menu) >= 4.5,
                "the menu reads {:.2}:1 on its band in {theme:?}",
                contrast(ink, menu)
            );
        }
    }

    #[test]
    fn the_dark_theme_reads_as_well_as_the_light_one() {
        // The dark theme used to be egui's own. It follows the standard now, so the thing to hold is
        // the one egui never had to: the words on every surface come out readable.
        let visuals = visuals(Theme::Dark);
        let ink = visuals.override_text_color.expect("no text colour");
        for (surface, what) in [
            (visuals.panel_fill, "the panels"),
            (visuals.window_fill, "the window"),
            (visuals.extreme_bg_color, "the editor"),
            (visuals.faint_bg_color, "the rows"),
        ] {
            assert!(
                contrast(ink, surface) >= 4.5,
                "{what} read {:.2}:1 in the dark theme",
                contrast(ink, surface)
            );
        }
    }
}
