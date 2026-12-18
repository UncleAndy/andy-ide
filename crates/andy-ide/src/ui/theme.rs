//! The colours of the window itself: what egui draws panels, fields and the editor on.
//!
//! egui's own light theme is white on white — `window_fill`, `panel_fill`, `faint_bg_color` and
//! `extreme_bg_color` all land within a few points of `#FFFFFF`, so a person cannot tell where a
//! panel ends and the editor begins and the window reads as one blank sheet. The light theme is laid
//! out here the way a light IDE is: the window is the darkest paper, the panels stand a step above
//! it, rows and fields take a tint of their own, and the editor is white — the brightest thing on
//! screen, because it is what is read. The dark theme stays egui's own.

use egui::Color32;
use ide_core::{TABS_HEIGHT_MAX, TABS_HEIGHT_MIN, Theme, ThemePalette as PaletteChoice};
use shadcn_egui::{
    FontFiles, FontKind, FontSource, Metrics as ShadcnMetrics, Palette as ShadcnPalette,
    Style as ShadcnStyle, Theme as ShadcnTheme,
};

/// The window behind the panels.
const WINDOW: Color32 = Color32::from_rgb(0xE2, 0xE8, 0xF1);
/// The panels themselves: the menu bar, the status bar, the tools.
const PANEL: Color32 = Color32::from_rgb(0xEE, 0xF2, 0xF9);
/// Rows that alternate, a code span, the stripe behind a list.
const FAINT: Color32 = Color32::from_rgb(0xE4, 0xEA, 0xF4);
/// Text fields, the editor, the terminal: the paper a person writes on.
const PAPER: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// The lines between things.
const LINE: Color32 = Color32::from_rgb(0xC9, 0xD4, 0xE4);
/// The menu bar across the top: the band a person reaches for first, a step darker than a panel,
/// the way a window's own menu strip is.
const MENU: Color32 = Color32::from_rgb(0xE3, 0xEA, 0xF5);
/// A tab that is not in front — a shade below the strip, so it is still seen as a tab — and the same
/// tab under the pointer, and the tab in front, which stands a shade above the strip.
const TAB: Color32 = Color32::from_rgb(0xE4, 0xEA, 0xF5);
const TAB_HOVER: Color32 = Color32::from_rgb(0xF7, 0xF9, 0xFD);
const LINK: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);

/// The dark palette from the agent-panel concept: blue-grey surfaces and a blue accent.
/// The names are the surfaces the window has always used, so the token bridge can map
/// them onto shadcn's palette without renaming its callers.
const DARK_PAPER: Color32 = Color32::from_rgb(0x15, 0x1D, 0x2B);
const DARK_PANEL: Color32 = Color32::from_rgb(0x13, 0x19, 0x23);
const DARK_FAINT: Color32 = Color32::from_rgb(0x1A, 0x22, 0x31);
const DARK_LINE: Color32 = Color32::from_rgb(0x24, 0x2E, 0x3E);
const DARK_MENU: Color32 = Color32::from_rgb(0x1A, 0x22, 0x31);
const DARK_TAB: Color32 = Color32::from_rgb(0x22, 0x2A, 0x38);
const DARK_HOVER: Color32 = Color32::from_rgb(0x29, 0x38, 0x4F);
const DARK_TEXT: Color32 = Color32::from_rgb(0xDC, 0xE7, 0xF8);
const DARK_LINK: Color32 = Color32::from_rgb(0x7A, 0xA2, 0xF7);

/// The status bar is a neutral band like the menu, not a blue stripe: it reads against the
/// panels in both themes and leaves colour to the statuses themselves.
#[cfg(test)]
pub fn status_fill(theme: Theme) -> Color32 {
    status_fill_of(theme, PaletteChoice::Agent)
}

pub fn status_fill_of(theme: Theme, choice: PaletteChoice) -> Color32 {
    palette_of(theme, choice).popover
}

/// The words on the status bar.
#[cfg(test)]
pub fn status_text(theme: Theme) -> Color32 {
    status_text_of(theme, PaletteChoice::Agent)
}

pub fn status_text_of(theme: Theme, choice: PaletteChoice) -> Color32 {
    palette_of(theme, choice).foreground
}

/// The shadcn palette for each of the window's themes. The first integration keeps the
/// familiar VS Code surfaces of andy-ide and moves their meaning onto the shadcn tokens;
/// a later styling task can change the token values without touching the panels.
fn light_palette() -> ShadcnPalette {
    ShadcnPalette {
        background: PANEL,
        foreground: Color32::from_gray(0x50),
        card: WINDOW,
        card_foreground: Color32::from_gray(0x50),
        popover: MENU,
        popover_foreground: Color32::from_gray(0x50),
        primary: LINK,
        primary_foreground: Color32::WHITE,
        secondary: TAB,
        secondary_foreground: Color32::from_gray(0x50),
        muted: FAINT,
        muted_foreground: Color32::from_rgb(0x5C, 0x66, 0x75),
        accent: TAB_HOVER,
        accent_foreground: Color32::from_rgb(0x17, 0x1A, 0x1E),
        destructive: Color32::from_rgb(0xB4, 0x23, 0x18),
        destructive_foreground: Color32::WHITE,
        border: LINE,
        input: PAPER,
        ring: LINK,
        chart: [
            LINK,
            Color32::from_rgb(0x2E, 0x7D, 0x32),
            Color32::from_rgb(0x6A, 0x1B, 0x9A),
            Color32::from_rgb(0xED, 0x6C, 0x02),
            Color32::from_rgb(0x00, 0x79, 0x6B),
        ],
    }
}

fn dark_palette() -> ShadcnPalette {
    ShadcnPalette {
        background: DARK_PANEL,
        foreground: DARK_TEXT,
        card: DARK_PAPER,
        card_foreground: DARK_TEXT,
        popover: DARK_MENU,
        popover_foreground: DARK_TEXT,
        primary: DARK_LINK,
        primary_foreground: Color32::from_rgb(0x13, 0x19, 0x23),
        secondary: DARK_TAB,
        secondary_foreground: DARK_TEXT,
        muted: DARK_FAINT,
        muted_foreground: Color32::from_rgb(0x84, 0x92, 0xA8),
        accent: DARK_HOVER,
        accent_foreground: DARK_TEXT,
        destructive: Color32::from_rgb(0xFF, 0x61, 0x59),
        destructive_foreground: Color32::from_rgb(0x13, 0x19, 0x23),
        border: DARK_LINE,
        input: DARK_PAPER,
        ring: DARK_LINK,
        chart: [
            DARK_LINK,
            Color32::from_rgb(0x73, 0xC9, 0x91),
            Color32::from_rgb(0xC5, 0x86, 0xC0),
            Color32::from_rgb(0xD7, 0xBA, 0x7D),
            Color32::from_rgb(0x4E, 0xC9, 0xB0),
        ],
    }
}

/// The palette of a window theme, for panels and the dock that read colours directly.
/// The chosen named palette in the given mode. `Agent` is the mockup palette;
/// the others are shadcn's own colour themes, with both modes supplied by the crate.
pub fn palette_of(theme: Theme, choice: PaletteChoice) -> ShadcnPalette {
    let dark = matches!(theme, Theme::Dark);
    if choice == PaletteChoice::Agent {
        return if dark {
            dark_palette()
        } else {
            light_palette()
        };
    }
    let (base, tint, chart) = match choice {
        PaletteChoice::Agent => ("neutral", "neutral", "neutral"),
        PaletteChoice::Neutral => ("neutral", "neutral", "neutral"),
        PaletteChoice::Zinc => ("zinc", "zinc", "zinc"),
        PaletteChoice::Stone => ("stone", "stone", "stone"),
        PaletteChoice::Blue => ("neutral", "blue", "blue"),
        PaletteChoice::Green => ("neutral", "green", "green"),
        PaletteChoice::Rose => ("neutral", "rose", "rose"),
        PaletteChoice::Violet => ("neutral", "violet", "violet"),
    };
    ShadcnPalette::from_upstream(base, tint, chart, dark).unwrap_or_else(|| {
        if dark {
            dark_palette()
        } else {
            light_palette()
        }
    })
}

/// The body face the window has always used. shadcn's installer puts its own body first
/// in `Proportional`; naming egui's Ubuntu-Light here keeps the geometry and the look of
/// existing hand-tuned panels until the typography stage deliberately changes them.
static WINDOW_BODY: FontFiles = FontFiles {
    name: "ubuntu-light",
    kind: FontKind::Sans,
    source: FontSource::Static {
        regular: epaint_default_fonts::UBUNTU_LIGHT,
        medium: None,
        semibold: None,
        bold: None,
    },
    y_offset_factor: 0.0,
    license: "Ubuntu Font Licence 1.0",
};

/// The shadcn theme the window uses: the dense `mira` style, our two palettes and a
/// small radius. The type sizes stay the desktop's existing scale; the kit's own
/// defaults (14 px body, 20 px heading) are larger and would move every measured row.
pub fn shadcn_theme_of(choice: PaletteChoice) -> ShadcnTheme {
    let mut theme = ShadcnTheme::new(
        ShadcnStyle::mira(),
        palette_of(Theme::Light, choice),
        palette_of(Theme::Dark, choice),
        6.0,
    )
    .fonts(&WINDOW_BODY, None);
    theme.metrics = ShadcnMetrics {
        text_xs: 9.0,
        text_sm: 13.0,
        text_mono: 13.0,
        text_heading: 18.0,
        line_xs: 12.0,
        line_sm: 18.0,
        line_base: 22.0,
        line_lg: 24.0,
        ..ShadcnMetrics::default()
    };
    theme
}

/// Installs the theme once, on the context, before the first pass (or at the first draw
/// in a headless harness). `apply_with_fonts` keeps our DejaVu/OpenMoji fallbacks behind
/// the theme's Inter; `metrics` restores the desktop density shadcn does not know about.
pub fn apply_of(ctx: &egui::Context, theme: Theme, choice: PaletteChoice) {
    ctx.set_theme(match theme {
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
    });
    shadcn_theme_of(choice).apply_with_fonts(ctx, crate::ui::fonts_with_fallback());
    ctx.all_styles_mut(metrics);
}

/// A light/dark switch does not reinstall the theme: both modes were installed by
/// [`apply`], so only egui's preference changes. Called every frame, it does nothing
/// when the preference already matches the configuration.
pub fn sync_mode(ctx: &egui::Context, theme: Theme) {
    let wanted = match theme {
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
    };
    if ctx.options(|options| options.theme_preference) != wanted {
        ctx.set_theme(wanted);
    }
}

/// The colours the window is drawn in. These are the same tokens the shadcn theme
/// installs, so panels that paint from `ui.visuals()` and panels that paint from
/// [`palette`] stay on one system.
#[cfg(test)]
pub fn visuals(theme: Theme) -> egui::Visuals {
    visuals_of(theme, PaletteChoice::Agent)
}

pub fn visuals_of(theme: Theme, choice: PaletteChoice) -> egui::Visuals {
    let palette = palette_of(theme, choice);
    let dark = matches!(theme, Theme::Dark);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let hairline = 1.0;
    visuals.window_fill = palette.card;
    visuals.panel_fill = palette.background;
    visuals.faint_bg_color = palette.muted;
    visuals.extreme_bg_color = palette.input;
    visuals.code.bg_color = palette.muted;
    visuals.hyperlink_color = palette.primary;
    visuals.window_stroke = egui::Stroke::new(hairline, palette.border);
    visuals.override_text_color = Some(palette.foreground);
    visuals.selection.bg_fill = palette.primary.gamma_multiply(0.35);
    visuals.selection.stroke = egui::Stroke::new(hairline, palette.ring);
    visuals.text_cursor.stroke = egui::Stroke::new(1.0, palette.foreground);
    visuals.widgets.noninteractive.bg_fill = palette.background;
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(hairline, palette.border);
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(hairline, palette.foreground);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_fill = palette.secondary;
        widget.weak_bg_fill = palette.secondary;
        widget.bg_stroke = egui::Stroke::new(hairline, palette.border);
        widget.fg_stroke = egui::Stroke::new(hairline, palette.foreground);
        widget.corner_radius = egui::CornerRadius::same(6);
    }
    for widget in [&mut visuals.widgets.hovered, &mut visuals.widgets.active] {
        widget.bg_fill = palette.accent;
        widget.weak_bg_fill = palette.accent;
    }
    visuals
}

/// The fill of the menu bar: the popover token, the band a window's own menu strip
/// stands on in shadcn.
#[cfg(test)]
pub fn menu_fill(theme: Theme) -> Color32 {
    menu_fill_of(theme, PaletteChoice::Agent)
}

pub fn menu_fill_of(theme: Theme, choice: PaletteChoice) -> Color32 {
    palette_of(theme, choice).popover
}

/// The fill of the strip the tabs stand on.
#[cfg(test)]
pub fn tab_bar_fill(theme: Theme) -> Color32 {
    tab_bar_fill_of(theme, PaletteChoice::Agent)
}

pub fn tab_bar_fill_of(theme: Theme, choice: PaletteChoice) -> Color32 {
    palette_of(theme, choice).background
}

/// The look of the dock: the tab bar, the tabs and the body under them, taken from
/// the shadcn tokens so the dock follows the same palette as the panels beside it.
#[cfg(test)]
pub fn dock_style(style: &egui::Style, theme: Theme) -> egui_stack::Style {
    dock_style_of(
        style,
        theme,
        PaletteChoice::Agent,
        ide_core::DEFAULT_TABS_HEIGHT,
    )
}

pub fn dock_style_of(
    style: &egui::Style,
    theme: Theme,
    choice: PaletteChoice,
    tabs_height: u8,
) -> egui_stack::Style {
    let palette = palette_of(theme, choice);
    let mut dock = egui_stack::Style::from_egui(style);
    dock.tab_bar.height = f32::from(tabs_height.clamp(TABS_HEIGHT_MIN, TABS_HEIGHT_MAX));
    dock.tab_bar.bg_fill = tab_bar_fill_of(theme, choice);
    dock.tab_bar.hline_color = palette.border;
    dock.tab.tab_body.bg_fill = palette.background;
    dock.tab.inactive.bg_fill = palette.secondary;
    dock.tab.inactive_with_kb_focus.bg_fill = palette.secondary;
    dock.tab.hovered.bg_fill = palette.accent;
    dock.tab.active.bg_fill = palette.input;
    dock.tab.focused.bg_fill = palette.input;
    dock.tab.active_with_kb_focus.bg_fill = palette.input;
    dock.tab.focused_with_kb_focus.bg_fill = palette.input;
    for tab in [
        &mut dock.tab.inactive,
        &mut dock.tab.inactive_with_kb_focus,
        &mut dock.tab.hovered,
    ] {
        tab.outline_color = palette.border;
        tab.text_color = palette.muted_foreground;
    }
    for tab in [
        &mut dock.tab.active,
        &mut dock.tab.focused,
        &mut dock.tab.active_with_kb_focus,
        &mut dock.tab.focused_with_kb_focus,
    ] {
        tab.outline_color = palette.border;
        tab.text_color = palette.foreground;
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
    // shadcn zeroes the window margin for its own dialogs; the desktop's panels and
    // their 6-point inset are measured against egui's margin.
    style.spacing.window_margin = egui::Margin::same(6);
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
    fn the_status_bar_stands_off_the_panels_and_reads_clearly() {
        for theme in [Theme::Dark, Theme::Light] {
            let visuals = visuals(theme);
            let fill = status_fill(theme);
            let ink = status_text(theme);
            assert_ne!(
                fill, visuals.panel_fill,
                "the status bar is a panel in {theme:?}"
            );
            assert!(
                contrast(ink, fill) >= 4.5,
                "the status bar reads {:.2}:1 in {theme:?}",
                contrast(ink, fill)
            );
        }
    }

    #[test]
    fn the_tabs_stand_on_the_colour_of_the_panels() {
        // egui_stack paints the tab bar in the colour of a text field, so the space beside the tabs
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
    fn the_tab_strip_height_follows_the_setting() {
        let style = egui::Style::default();
        assert_eq!(
            dock_style(&style, Theme::Dark).tab_bar.height,
            f32::from(ide_core::DEFAULT_TABS_HEIGHT),
            "the default tab strip is not egui_stack's own height"
        );
        for height in [TABS_HEIGHT_MIN, 16, TABS_HEIGHT_MAX] {
            assert_eq!(
                dock_style_of(&style, Theme::Dark, PaletteChoice::Agent, height)
                    .tab_bar
                    .height,
                f32::from(height),
                "the requested tab strip height {height} was not taken"
            );
        }
        assert_eq!(
            dock_style_of(&style, Theme::Dark, PaletteChoice::Agent, 1)
                .tab_bar
                .height,
            f32::from(TABS_HEIGHT_MIN),
            "a tab strip shorter than the range was not brought up to the least"
        );
        assert_eq!(
            dock_style_of(&style, Theme::Dark, PaletteChoice::Agent, 99)
                .tab_bar
                .height,
            f32::from(TABS_HEIGHT_MAX),
            "a tab strip taller than the range was not brought down to the most"
        );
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
    fn every_named_palette_is_available_and_keeps_text_readable() {
        for choice in PaletteChoice::ALL {
            for theme in [Theme::Dark, Theme::Light] {
                let visuals = visuals_of(theme, choice);
                let ink = visuals.override_text_color.expect("a text colour");
                for (surface, what) in [
                    (visuals.panel_fill, "the panels"),
                    (visuals.window_fill, "the window"),
                    (visuals.extreme_bg_color, "the editor"),
                ] {
                    assert!(
                        contrast(ink, surface) >= 3.0,
                        "{choice:?} {theme:?}: {what} read {:.2}:1",
                        contrast(ink, surface)
                    );
                }
            }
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
