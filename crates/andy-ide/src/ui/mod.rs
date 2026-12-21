//! Panels and the dock contents.

pub mod agent;
pub mod completion;
pub mod diff;
pub mod editor;
pub mod files;
pub mod folder;
pub mod git;
pub mod history;
pub mod hover;
pub mod markdown;
pub mod naming;
pub mod palette;
pub mod preview;
pub mod problems;
pub mod prompt;
pub mod quick_open;
pub mod rename;
pub mod results;
pub mod search;
pub mod settings;
pub mod signature;
pub mod status;
pub mod symbols;
pub mod tabs;
pub mod terminal;
pub mod theme;
pub mod titlebar;
pub mod tree;

/// Draws a panel's top band as a rounded bubble exactly `height` points tall and centres its
/// content vertically inside it. The band has its own clip: a control taller than a very short
/// band is cut at both ends rather than spilling over the panels above or below it. The caller
/// leaves the gap after the bubble.
pub(crate) fn top_band(ui: &mut Ui, height: f32, add_contents: impl FnOnce(&mut Ui)) {
    // Allocate the band without the item spacing after it: the chosen height is the whole band,
    // and the content is centred in that full height.
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height.max(0.0)),
        egui::Sense::hover(),
    );
    ui.spacing_mut().item_spacing.y = gap;
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(6),
        ui.visuals().faint_bg_color,
        ui.visuals().widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    // The content is laid out in a room tall enough to centre it around the band, then clipped
    // to the band: this keeps it centred even when the band is shorter than the controls.
    let room = rect.height().max(256.0);
    let frame = egui::Rect::from_center_size(
        rect.center(),
        egui::vec2((rect.width() - 16.0).max(0.0), room),
    );
    let mut band = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(frame)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    band.set_clip_rect(rect);
    add_contents(&mut band);
}

/// The gap between a panel's own tab strip and the panel body under it.
const TAB_BAND_GAP: f32 = 6.0;

/// The strip of a panel's own tabs — the documents of the editor, the sessions of the terminal,
/// the repositories of the Git panel — stands `height` points tall on a hairline, the way the
/// dock's tabs stand on theirs, and leaves [`TAB_BAND_GAP`] below it for the panel's content.
///
/// `body` is the colour of the panel under the strip. `add_contents` draws the tabs and returns
/// the rectangle of the tab in front, if there is one: the hairline under it is covered and the
/// gap below it is filled with `body`, so the tab opens into the panel instead of standing as a
/// button in a box.
pub(crate) fn tab_band(
    ui: &mut Ui,
    height: f32,
    body: egui::Color32,
    add_contents: impl FnOnce(&mut Ui) -> Option<egui::Rect>,
) {
    let height = height.max(0.0);
    let gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height + TAB_BAND_GAP),
        egui::Sense::hover(),
    );
    ui.spacing_mut().item_spacing.y = gap;
    let strip = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), height));
    ui.painter().hline(
        strip.x_range(),
        strip.bottom() - 0.5,
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    let mut band = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(strip)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    band.set_clip_rect(strip);
    if let Some(tab) = add_contents(&mut band) {
        // The tab in front opens into the panel: no hairline under it, and the gap down to the
        // body is the body's own colour.
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(tab.left() + 1.0, strip.bottom() - 1.5),
                egui::pos2(tab.right() - 1.0, rect.bottom()),
            ),
            0.0,
            body,
        );
    }
}

/// One tab of a panel's own strip, drawn the way the dock draws its tabs: rounded at the top and
/// square where it meets the strip's hairline, outlined; the tab in front is filled with the paper
/// colour and its text is strong, the others stand in the tab colour with their text dimmed, and
/// the tab under the pointer lifts to the hover colour.
///
/// `close` is the glyph and the tooltip of the cross at the tab's right end, when the tab has
/// one. Returns the response of the whole tab and whether its cross was pressed.
pub(crate) fn inner_tab(
    ui: &mut Ui,
    height: f32,
    selected: bool,
    label: &str,
    monospace: bool,
    tip: Option<&str>,
    close: Option<(&str, &str)>,
) -> (egui::Response, bool) {
    let visuals = ui.visuals().clone();
    let text = if selected {
        egui::RichText::new(label).strong()
    } else {
        egui::RichText::new(label).weak()
    };
    let text = if monospace { text.monospace() } else { text };
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let pad = 10.0;
    let close_width = if close.is_some() { 18.0 } else { 0.0 };
    let width = pad + galley.size().x + close_width + 4.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    // The tab is the button a screen reader names: the text inside it is painted, so the tab is
    // one node with one name rather than a nameless rect beside a label.
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let corners = egui::CornerRadius {
        nw: 6,
        ne: 6,
        sw: 0,
        se: 0,
    };
    let fill = if selected {
        visuals.extreme_bg_color
    } else if response.hovered() {
        visuals.widgets.hovered.weak_bg_fill
    } else {
        visuals.widgets.inactive.bg_fill
    };
    ui.painter().rect_filled(rect, corners, fill);
    ui.painter().rect_stroke(
        rect,
        corners,
        visuals.widgets.noninteractive.bg_stroke,
        egui::StrokeKind::Inside,
    );
    if selected {
        // The tab in front has no bottom outline: it is the panel under it.
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 1.0,
            egui::Stroke::new(2.0, fill),
        );
    }
    let text_pos = egui::pos2(rect.left() + pad, rect.center().y - galley.size().y * 0.5);
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(text_pos, galley, ui.visuals().text_color());
    // The cross is a child of the row, not a scope of it: a scope would move the row's cursor back
    // to where its own rect ends, and the next tab would stand on this one.
    let mut closed = false;
    if let Some((glyph, close_tip)) = close {
        let close_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 4.0 - close_width * 0.5, rect.center().y),
            egui::vec2(close_width, rect.height().min(18.0)),
        );
        let mut close_ui = ui.new_child(egui::UiBuilder::new().max_rect(close_rect).layout(
            egui::Layout::centered_and_justified(egui::Direction::TopDown),
        ));
        close_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        closed = close_ui
            .add(egui::Button::new(glyph).small().frame(false))
            .on_hover_text(close_tip)
            .clicked();
    }
    let response = match tip {
        Some(tip) => response.on_hover_text(tip),
        None => response,
    };
    (response, closed)
}

use egui::{Id, Ui, WidgetText};
use egui_stack::TabViewer;

use crate::state::AppState;

/// The window's fonts, with two more behind them.
///
/// The fonts egui brings carry no `↳` and none of the arrows an editor wants to use, and a
/// character a font does not have is drawn as an empty box. Two fonts go **behind** the built-in
/// ones — last in each family, so they are only ever reached for a character that nothing before
/// them has — and no more than the missing signs are taken from them: the look of the text is the
/// one the window already had.
///
/// * DejaVu Sans, for the signs a font of text carries and this one does not (`↳`, `↑`, `⚠`).
/// * OpenMoji Black, monochrome, for emoji: the NotoEmoji egui brings is older than the emoji the
///   agent writes (`🧠` and the circles `🟠🟢🟡` of its status lines came out as boxes), and DejaVu
///   has no emoji at all. The file, its licence and how the subset was cut: `assets/README.md`.
pub fn fonts_with_fallback() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "dejavu-sans".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/DejaVuSans.ttf"
        ))),
    );
    fonts.font_data.insert(
        "openmoji-black".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(include_bytes!(
            "../../assets/OpenMoji-black.ttf"
        ))),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let behind = fonts.families.entry(family).or_default();
        behind.push("dejavu-sans".to_owned());
        behind.push("openmoji-black".to_owned());
    }
    crate::editor::font::install_families(&mut fonts);
    fonts
}

/// A panel of the dock area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    Projects,
    Editor,
    Problems,
    Terminal,
    Git,
    Diff,
    History,
    Agent,
    Files,
}

/// Where a panel belongs when it is put back on screen.
///
/// A panel that is put away comes back where its kind belongs, not where it happened to be
/// standing: the position a person gave it is the layout, and the layout of the panels that are
/// on screen is what a workspace remembers. A panel that is off screen has no position to
/// remember, and a guess at one would be remembered in its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// A split down the left of the main leaf.
    Left,
    /// The main leaf itself, where the code is edited.
    Centre,
    /// The strip along the bottom, beside the problems.
    Bottom,
}

impl Tab {
    /// Every panel the Panels menu offers.
    ///
    /// `History` is kept in the enum so a workspace saved by an older build still parses, but
    /// the commits are read inside the Git panel now and History is not a panel of its own.
    pub const ALL: [Tab; 8] = [
        Tab::Projects,
        Tab::Editor,
        Tab::Problems,
        Tab::Terminal,
        Tab::Git,
        Tab::Diff,
        Tab::Agent,
        Tab::Files,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Projects => "Projects",
            Tab::Editor => "Editor",
            Tab::Problems => "Problems",
            Tab::Terminal => "Terminal",
            Tab::Git => "Git",
            Tab::Diff => "Diff",
            Tab::History => "History",
            Tab::Agent => "Agent",
            Tab::Files => "Files",
        }
    }

    /// What a saved workspace calls this panel. The title is for people and may be reworded;
    /// this is what is written to `.andy-ide`, so it stays put.
    pub fn slug(self) -> &'static str {
        match self {
            Tab::Projects => "projects",
            Tab::Editor => "editor",
            Tab::Problems => "problems",
            Tab::Terminal => "terminal",
            Tab::Git => "git",
            Tab::Diff => "diff",
            Tab::History => "history",
            Tab::Agent => "agent",
            Tab::Files => "files",
        }
    }

    /// The panel of that name, if the workspace remembers one this build knows.
    pub fn of_slug(slug: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|tab| tab.slug() == slug)
    }

    /// The key that calls this panel, as the menu writes it, where there is one.
    pub fn shortcut(self) -> Option<&'static str> {
        match self {
            Tab::Terminal => Some("Alt+F12"),
            Tab::Git => Some("Alt+9"),
            Tab::Agent => Some("Alt+0"),
            _ => None,
        }
    }

    /// Where the panel belongs when it comes back on screen.
    pub fn place(self) -> Place {
        match self {
            Tab::Projects => Place::Left,
            Tab::Editor => Place::Centre,
            _ => Place::Bottom,
        }
    }
}

/// Draws the dock's tabs against the application state.
pub struct Viewer<'a> {
    pub state: &'a mut AppState,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> Id {
        Id::unique(*tab)
    }

    fn title(&mut self, tab: &mut Tab) -> WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        match tab {
            Tab::Projects => tree::panel(ui, self.state),
            Tab::Editor => editor::panel(ui, self.state),
            Tab::Problems => problems::panel(ui, self.state),
            Tab::Terminal => {
                let height = f32::from(self.state.config.inner_tabs_height.clamp(
                    ide_core::INNER_TABS_HEIGHT_MIN,
                    ide_core::INNER_TABS_HEIGHT_MAX,
                ));
                self.state.terminal.show(ui, height);
            }
            Tab::Git => git::panel(ui, self.state),
            Tab::Diff => diff::panel(ui, self.state),
            Tab::History => history::panel(ui, self.state),
            Tab::Agent => agent::panel(ui, self.state),
            Tab::Files => files::panel(ui, self.state),
        }
    }

    /// The Git tab's own menu carries the commands that belong to the project's set of
    /// repositories rather than to the one in front: a rescan of the project directory and a
    /// repository added by its path. They stand in the tab's menu so the panel keeps its rows
    /// for the repository it shows.
    fn context_menu(&mut self, ui: &mut Ui, tab: &mut Tab, _path: egui_stack::TabPath) {
        if *tab != Tab::Git {
            return;
        }
        if ui.button("Rescan repositories").clicked() {
            self.state.rescan_git_repositories();
            ui.close();
        }
        if ui.button("Add repository…").clicked() {
            let start = self
                .state
                .project
                .as_ref()
                .map(|project| project.root().to_path_buf());
            self.state.folder.open_repository_at(start.as_deref());
            ui.close();
        }
    }

    /// The dock wraps the panel of a tab in a scroll area of its own, both bars by default. Every panel
    /// here that holds something long scrolls what it holds itself, so the dock's outer horizontal bar had
    /// nothing to do: it showed as a full-width thumb over content that fitted — a bar a person reads as a
    /// mistake. Those tabs keep the vertical (a panel taller than its leaf still needs a way down) and drop
    /// the horizontal. A commit log or a list of diagnostics scrolls only downwards of its own, so its tab
    /// keeps both: the way across is the dock's.
    fn scroll_bars(&self, tab: &Tab) -> [bool; 2] {
        match tab {
            Tab::Editor | Tab::Projects | Tab::Diff | Tab::Agent | Tab::Terminal | Tab::Files => {
                [false, true]
            }
            Tab::Git | Tab::History | Tab::Problems => [true, true],
        }
    }

    /// Every panel has a cross, and the cross puts the panel away rather than throwing it out:
    /// a panel is a place in the window, not a document, and the state behind it — a running
    /// shell, a conversation, the changes of a repository — is not the dock's to destroy.
    fn is_closeable(&self, _tab: &Tab) -> bool {
        true
    }

    /// A middle click on a tab closes it too, and the dock closes it without asking anybody: the
    /// panel is written down here, so that a tab closed that way is a panel put away rather than
    /// one that comes back on the next launch as though nothing had happened.
    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        if response.middle_clicked() {
            self.state.put_away(*tab);
        }
    }

    /// The cross, or the menu, asks for the panel to be put away. The dock is left to do the
    /// removing — it knows how a leaf that empties out is tidied — and the panel is written down
    /// as put away, which is what brings it back from the View menu and from the next launch.
    fn on_close(&mut self, tab: &mut Tab) -> egui_stack::widgets::tab_viewer::OnCloseResponse {
        self.state.put_away(*tab);
        egui_stack::widgets::tab_viewer::OnCloseResponse::Close
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_stack::TabViewer;

    fn state() -> (tempfile::TempDir, AppState) {
        let config = tempfile::tempdir().unwrap();
        let state = AppState::with_config_dir(config.path().to_path_buf(), None, None);
        (config, state)
    }

    #[test]
    fn history_is_not_one_of_the_panels_in_the_menu() {
        // The commits live inside the Git panel; History stays in the enum only so an old
        // workspace still parses, and no menu builds a line for it from `Tab::ALL`.
        assert!(!Tab::ALL.contains(&Tab::History));
        assert!(Tab::ALL.contains(&Tab::Git));
        assert_eq!(Tab::of_slug("history"), None);
    }

    #[test]
    fn every_panel_has_a_cross() {
        // A panel is a place in the window, not a document: putting one away must not need a trip
        // through the menu, and the cross is where a person looks for it.
        let (_config, mut state) = state();
        let viewer = Viewer { state: &mut state };
        for tab in Tab::ALL {
            assert!(viewer.is_closeable(&tab), "{} has no cross", tab.title());
        }
    }

    #[test]
    fn the_cross_puts_the_panel_away_for_the_workspace_to_remember() {
        // What the cross does is not "throw the panel out": the shell keeps running, the
        // conversation keeps its words, and the repository keeps its changes. The panel is
        // written down as put away, which is what the menu ticks and the next launch read.
        let (_config, mut state) = state();
        let mut viewer = Viewer { state: &mut state };
        let answer = viewer.on_close(&mut Tab::Terminal);
        assert!(
            matches!(
                answer,
                egui_stack::widgets::tab_viewer::OnCloseResponse::Close
            ),
            "the dock was told to keep a panel the person put away"
        );
        assert!(viewer.state.hidden.contains(&Tab::Terminal));
        assert!(!viewer.state.hidden.contains(&Tab::Agent));
    }

    #[test]
    fn a_panel_comes_back_from_the_menu_and_is_on_screen_again() {
        let (_config, mut state) = state();
        state.put_away(Tab::Git);
        assert!(state.hidden.contains(&Tab::Git));
        state.bring_back(Tab::Git);
        assert!(!state.hidden.contains(&Tab::Git));
    }

    #[test]
    fn the_dock_adds_no_horizontal_bar_where_the_panel_scrolls_itself() {
        // The dock wraps a tab's panel in a scroll area of its own, both bars by default. A panel that
        // scrolls what it holds itself therefore had a bar with nothing to do — a full-width thumb over
        // content that fitted. The tabs whose panels scroll only downwards keep the way across.
        let (_config, mut state) = state();
        let viewer = Viewer { state: &mut state };
        for tab in [
            Tab::Editor,
            Tab::Projects,
            Tab::Diff,
            Tab::Agent,
            Tab::Terminal,
            Tab::Files,
        ] {
            assert_eq!(
                viewer.scroll_bars(&tab),
                [false, true],
                "{} has a horizontal bar of the dock's own",
                tab.title()
            );
        }
        for tab in [Tab::Git, Tab::History, Tab::Problems] {
            assert_eq!(
                viewer.scroll_bars(&tab),
                [true, true],
                "{} lost the way across that only the dock could give it",
                tab.title()
            );
        }
    }
}
