//! The Files panel: two independent panes in one dock tab.
//!
//! The panel is a place in the window, not a document: its panes keep their
//! directories, cursors and marks while it is behind another tab or put away.

mod model_info;
pub mod pane;
mod preview;
pub mod theme;

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

use egui::Ui;
use ide_core::{
    EditorFont, FilesMarkStyle, FilesTheme, HEADER_HEIGHT_MAX, HEADER_HEIGHT_MIN, Workspace,
};
use ide_files::ops::{self, ConflictChoice, ConflictPolicy, OpHandle, OpMessage, Progress};
use ide_files::{Columns, SortMode, format_size};

use crate::state::{Action, AppState};
use pane::{EnterResult, Pane, PaneOutput};
use preview::PreviewPane;

/// What a frame of the panel asks the window to do after drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilesAction {
    OpenFile(PathBuf),
    External(PathBuf),
    OpenTerminal(PathBuf),
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SavedPane {
    pub path: PathBuf,
    pub sort: SortMode,
    pub desc: bool,
    pub columns: Columns,
    pub show_hidden: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SavedFiles {
    pub active: usize,
    pub panes: [SavedPane; 2],
    #[serde(default)]
    pub favorites: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransferKind {
    Copy,
    Move,
}

impl TransferKind {
    fn label(self) -> &'static str {
        match self {
            TransferKind::Copy => "Copy",
            TransferKind::Move => "Move",
        }
    }

    fn title(self) -> &'static str {
        match self {
            TransferKind::Copy => "Copying",
            TransferKind::Move => "Moving",
        }
    }
}

#[derive(Clone, Debug)]
struct ArchiveTransfer {
    archive: PathBuf,
    entries: Vec<String>,
}

#[derive(Clone, Debug)]
struct FavoriteEntry {
    label: String,
    path: PathBuf,
    fixed: bool,
}

const FIXED_FAVORITE_COUNT: usize = 3;

enum FilesDialog {
    Transfer {
        kind: TransferKind,
        sources: Vec<PathBuf>,
        target: String,
        focus: bool,
        archive: Option<ArchiveTransfer>,
    },
    MkDir {
        name: String,
        focus: bool,
    },
    Delete {
        paths: Vec<PathBuf>,
    },
    Rename {
        path: PathBuf,
        name: String,
        focus: bool,
    },
    SelectMask {
        mark: bool,
        mask: String,
        files_only: bool,
        focus: bool,
    },
    Favorite {
        selected: usize,
        confirm_remove: Option<usize>,
    },
}

struct RunningOp {
    handle: OpHandle,
    title: String,
    progress: Progress,
    errors: Vec<String>,
}

struct RunningConflict {
    src: PathBuf,
    dst: PathBuf,
    reply: Sender<ConflictChoice>,
}

/// An external "open with system application" request still being handed off.
struct OpeningFile {
    path: PathBuf,
    result: std::sync::mpsc::Receiver<Result<(), String>>,
}

pub struct Files {
    pub panes: [Pane; 2],
    pub active: usize,
    pub status: String,
    /// Set when a pane's path, sort, columns or hidden switch changed.
    pub settings_changed: bool,
    /// The last mask used by + / -, remembered for the next dialog.
    last_mask: String,
    last_files_only: bool,
    op: Option<RunningOp>,
    conflict: Option<RunningConflict>,
    dialog: Option<FilesDialog>,
    /// F3 preview shown in the pane opposite the active one.
    preview: Option<PreviewPane>,
    /// Set while the system opener is starting the associated application.
    opening: Option<OpeningFile>,
    /// Directories added to the Favorite window by Shift+F9.
    favorites: Vec<PathBuf>,
    /// The root of the current project, for the fixed Favorite entry.
    project_root: PathBuf,
}

impl Default for Files {
    fn default() -> Self {
        Self::new()
    }
}

impl Files {
    pub fn new() -> Files {
        let root = ide_core::launch::home()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("/"));
        Self::with_root(&root)
    }

    fn with_root(root: &Path) -> Files {
        Files {
            panes: [
                Pane::new(
                    root.to_path_buf(),
                    Columns::default(),
                    SortMode::Type,
                    false,
                    false,
                ),
                Pane::new(
                    root.to_path_buf(),
                    Columns::default(),
                    SortMode::Type,
                    false,
                    false,
                ),
            ],
            active: 0,
            status: String::new(),
            settings_changed: false,
            last_mask: "*".to_owned(),
            last_files_only: false,
            op: None,
            conflict: None,
            dialog: None,
            preview: None,
            opening: None,
            favorites: Vec::new(),
            project_root: root.to_path_buf(),
        }
    }

    /// The state written to `.andy-ide/files.json`.
    pub fn snapshot(&self) -> SavedFiles {
        SavedFiles {
            active: self.active,
            panes: [
                SavedPane {
                    path: self.panes[0].path.clone(),
                    sort: self.panes[0].sort,
                    desc: self.panes[0].sort_desc,
                    columns: self.panes[0].columns,
                    show_hidden: self.panes[0].show_hidden,
                },
                SavedPane {
                    path: self.panes[1].path.clone(),
                    sort: self.panes[1].sort,
                    desc: self.panes[1].sort_desc,
                    columns: self.panes[1].columns,
                    show_hidden: self.panes[1].show_hidden,
                },
            ],
            favorites: self.favorites.clone(),
        }
    }

    /// Restores the panes of a project. A pane whose directory disappeared
    /// starts at the project root; a saved active side outside the range is
    /// clamped.
    pub fn restore(&mut self, root: &Path, saved: SavedFiles) {
        self.panes = [
            Pane::new(
                if saved.panes[0].path.is_dir() {
                    saved.panes[0].path.clone()
                } else {
                    root.to_path_buf()
                },
                saved.panes[0].columns,
                saved.panes[0].sort,
                saved.panes[0].desc,
                saved.panes[0].show_hidden,
            ),
            Pane::new(
                if saved.panes[1].path.is_dir() {
                    saved.panes[1].path.clone()
                } else {
                    root.to_path_buf()
                },
                saved.panes[1].columns,
                saved.panes[1].sort,
                saved.panes[1].desc,
                saved.panes[1].show_hidden,
            ),
        ];
        self.active = saved.active.min(1);
        self.favorites = saved.favorites;
        self.project_root = root.to_path_buf();
        self.status.clear();
        self.settings_changed = false;
        self.op = None;
        self.conflict = None;
        self.dialog = None;
        self.preview = None;
    }

    pub fn follow_root(&mut self, root: &Path) {
        self.project_root = root.to_path_buf();
        self.favorites.clear();
        self.panes = [
            Pane::new(
                root.to_path_buf(),
                self.panes[0].columns,
                self.panes[0].sort,
                self.panes[0].sort_desc,
                self.panes[0].show_hidden,
            ),
            Pane::new(
                root.to_path_buf(),
                self.panes[1].columns,
                self.panes[1].sort,
                self.panes[1].sort_desc,
                self.panes[1].show_hidden,
            ),
        ];
        self.active = 0;
        self.status.clear();
        self.settings_changed = true;
        self.op = None;
        self.conflict = None;
        self.dialog = None;
        self.preview = None;
    }

    pub fn active_pane(&mut self) -> &mut Pane {
        &mut self.panes[self.active]
    }

    /// Whether the other pane is currently showing an F3 preview.
    #[cfg(test)]
    pub fn previewing(&self) -> bool {
        self.preview.is_some()
    }

    #[cfg(test)]
    pub fn preview_path(&self) -> Option<&Path> {
        self.preview.as_ref().and_then(PreviewPane::path)
    }

    /// The three fixed entries followed by the directories added by Shift+F9.
    fn favorite_entries(&self) -> Vec<FavoriteEntry> {
        let home = ide_core::launch::home()
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        let (root_label, root_path) = if cfg!(windows) {
            ("C:\\".to_owned(), PathBuf::from("C:\\"))
        } else {
            ("Root".to_owned(), PathBuf::from("/"))
        };
        let mut entries = vec![
            FavoriteEntry {
                label: "Current project".to_owned(),
                path: self.project_root.clone(),
                fixed: true,
            },
            FavoriteEntry {
                label: "User home".to_owned(),
                path: home,
                fixed: true,
            },
            FavoriteEntry {
                label: root_label,
                path: root_path,
                fixed: true,
            },
        ];
        entries.extend(self.favorites.iter().cloned().map(|path| FavoriteEntry {
            label: String::new(),
            path,
            fixed: false,
        }));
        entries
    }

    fn open_favorites(&mut self) {
        let selected = self
            .favorite_entries()
            .iter()
            .position(|entry| entry.path == self.panes[self.active].path)
            .unwrap_or(0);
        self.dialog = Some(FilesDialog::Favorite {
            selected,
            confirm_remove: None,
        });
    }

    fn add_current_to_favorites(&mut self) {
        if self.panes[self.active].archive.is_some() {
            self.status = "favorites are not available inside archives".to_owned();
            return;
        }
        let path = self.panes[self.active].path.clone();
        if self
            .favorite_entries()
            .iter()
            .any(|entry| entry.path == path)
        {
            self.status = format!("already in favorites: {}", short_path(&path));
            return;
        }
        self.favorites.push(path.clone());
        self.settings_changed = true;
        self.status = format!("added to favorites: {}", short_path(&path));
    }

    fn favorite_go_to(&mut self, path: &Path) -> Result<(), String> {
        self.panes[self.active].navigate(path, None)?;
        self.settings_changed = true;
        self.status = format!("opened {}", short_path(path));
        Ok(())
    }

    fn remove_favorite(&mut self, index: usize) -> bool {
        if index >= self.favorites.len() {
            return false;
        }
        let path = self.favorites.remove(index);
        self.settings_changed = true;
        self.status = format!("removed from favorites: {}", short_path(&path));
        true
    }

    #[cfg(test)]
    pub fn favorite_paths(&self) -> &[PathBuf] {
        &self.favorites
    }

    #[cfg(test)]
    pub fn favorite_dialog_open(&self) -> bool {
        matches!(self.dialog, Some(FilesDialog::Favorite { .. }))
    }

    fn toggle_preview(&mut self) {
        if self.preview.is_some() {
            self.preview = None;
            self.status = "preview closed".to_owned();
            return;
        }
        let Some(entry) = self.panes[self.active]
            .cursor_entry()
            .filter(|entry| !entry.is_parent)
        else {
            self.status = "nothing to preview".to_owned();
            return;
        };
        if entry.archive_inner.is_some() {
            self.status = "preview is not available inside archives".to_owned();
            return;
        }
        let path = entry.path.clone();
        let pane = 1 - self.active;
        self.status = format!(
            "preview: {}",
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        );
        self.preview = Some(PreviewPane::new(pane, path));
    }

    fn sync_preview(&mut self) {
        let Some(preview) = self.preview.as_mut() else {
            return;
        };
        let target = self.panes[self.active]
            .cursor_entry()
            .filter(|entry| !entry.is_parent && entry.archive_inner.is_none())
            .map(|entry| entry.path.clone());
        if preview.path() != target.as_deref() {
            match target {
                Some(path) => preview.set_path(path),
                None => preview.clear(),
            }
        }
    }

    pub fn activate(&mut self, index: usize) {
        if index < self.panes.len() {
            self.active = index;
        }
    }

    /// Writes the panes to the project's workspace. The caller owns the
    /// workspace handle, because a panel does not know whether a project is
    /// open.
    pub fn save(&self, workspace: &Workspace) -> Result<(), String> {
        workspace
            .write("files.json", &self.snapshot())
            .map_err(|error| format!("cannot save files: {error}"))
    }

    /// Reads the panes of a project; a broken or absent record starts at
    /// `root`.
    pub fn restore_from(&mut self, workspace: &Workspace, root: &Path) {
        match workspace.read::<SavedFiles>("files.json") {
            Some(saved) => self.restore(root, saved),
            None => self.follow_root(root),
        }
    }

    /// Draws the panel. The caller applies the returned action after the frame,
    /// because opening a file may need to bring the editor to the front.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        header_height: u8,
        files_theme: FilesTheme,
        files_font: EditorFont,
        mark_style: FilesMarkStyle,
        line_color: Option<[u8; 3]>,
    ) -> Option<FilesAction> {
        let family = crate::editor::font::family(files_font);
        ui.scope(|ui| {
            for font in ui.style_mut().text_styles.values_mut() {
                font.family = family.clone();
            }
            self.show_inner(ui, header_height, files_theme, mark_style, line_color)
        })
        .inner
    }

    /// Starts opening a non-text file with the desktop's associated application.
    pub fn begin_open_external(&mut self, path: PathBuf) {
        let (sender, result) = std::sync::mpsc::channel();
        let target = path.clone();
        std::thread::spawn(move || {
            let outcome = open_with_system(&target).map_err(|error| error.to_string());
            let _ = sender.send(outcome);
        });
        self.status.clear();
        self.opening = Some(OpeningFile { path, result });
    }

    fn poll_opening(&mut self, ctx: &egui::Context) {
        use std::sync::mpsc::TryRecvError;
        let Some(opening) = self.opening.as_ref() else {
            return;
        };
        match opening.result.try_recv() {
            Ok(outcome) => {
                let path = opening.path.clone();
                self.opening = None;
                match outcome {
                    Ok(()) => {
                        self.status =
                            format!("Opened with the system application: {}", short_path(&path));
                    }
                    Err(error) => {
                        self.status = format!("Could not open {}: {error}", short_path(&path));
                    }
                }
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(60));
            }
            Err(TryRecvError::Disconnected) => {
                let path = opening.path.clone();
                self.opening = None;
                self.status = format!(
                    "Could not open {}: the system opener went away",
                    short_path(&path)
                );
            }
        }
    }

    fn show_inner(
        &mut self,
        ui: &mut Ui,
        header_height: u8,
        files_theme: FilesTheme,
        mark_style: FilesMarkStyle,
        line_color: Option<[u8; 3]>,
    ) -> Option<FilesAction> {
        self.poll();
        self.poll_opening(ui.ctx());
        if self.op.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        let opening_label = self
            .opening
            .as_ref()
            .map(|opening| short_path(&opening.path));

        let header_height = f32::from(header_height.clamp(HEADER_HEIGHT_MIN, HEADER_HEIGHT_MAX));
        let panel_rect = ui.max_rect();
        let mut action = self.handle_keys(ui);
        self.sync_preview();
        if let Some(preview) = self.preview.as_mut() {
            preview.poll(ui.ctx());
        }
        crate::ui::top_band(ui, header_height, |ui| {
            ui.horizontal_centered(|ui| {
                let active = self.active;
                ui.label(egui::RichText::new(self.panes[active].display_path()).strong());
                let mut show_hidden = self.panes[active].show_hidden;
                if ui.checkbox(&mut show_hidden, "hidden").changed() {
                    self.panes[active].set_show_hidden(show_hidden);
                    self.settings_changed = true;
                }
                if let Some(label) = opening_label {
                    ui.separator();
                    ui.add(egui::Spinner::new());
                    ui.weak(format!("Opening {label}…"));
                } else if !self.status.is_empty() {
                    ui.separator();
                    ui.weak(&self.status);
                }
            });
        });
        ui.add_space(6.0);

        let bar_height = ui.spacing().interact_size.y.max(
            ui.text_style_height(&egui::TextStyle::Body) + 2.0 * ui.spacing().button_padding.y,
        );
        let body_height =
            (ui.available_height() - bar_height - ui.spacing().item_spacing.y).max(0.0);
        let colors = theme::pane_colors(ui, files_theme, mark_style, line_color);
        let active = self.active;
        let mut preview = self.preview.take();
        let mut outputs = Vec::with_capacity(2);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), body_height),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                // Both panes use the same narrow scrollbar, regardless of the
                // window's default (which is wider and can make one pane look
                // different when the other has no overflow yet).
                let scroll = &mut ui.spacing_mut().scroll;
                scroll.floating = false;
                scroll.bar_width = 4.0;
                scroll.bar_inner_margin = 1.0;
                scroll.bar_outer_margin = 0.0;
                ui.columns(2, |columns| {
                    for (index, (column, pane)) in
                        columns.iter_mut().zip(self.panes.iter_mut()).enumerate()
                    {
                        if let Some(preview_pane) = preview.as_mut()
                            && preview_pane.pane == index
                        {
                            preview_pane.show(column, &colors);
                            outputs.push((index, PaneOutput::default()));
                            continue;
                        }
                        let output = pane.show(
                            column,
                            if index == 0 { "left" } else { "right" },
                            index == active,
                            &colors,
                        );
                        outputs.push((index, output));
                    }
                });
            },
        );

        self.preview = preview;
        for (index, output) in outputs {
            if output.clicked {
                self.activate(index);
            }
            if output.settings_changed {
                self.settings_changed = true;
            }
            if output.activate {
                self.activate(index);
                if let Some(next) = self.enter(index) {
                    action = Some(next);
                }
            }
        }
        if let Some(from_bar) = self.function_bar(ui) {
            action = Some(from_bar);
        }
        self.show_dialogs(ui, panel_rect);
        action
    }

    /// The function-key bar of an orthodox two-pane manager: at the bottom,
    /// where the eye lands after reading the panes. Shift changes F6 from Move
    /// to Rename, exactly as the button says while Shift is held.
    fn function_bar(&mut self, ui: &mut Ui) -> Option<FilesAction> {
        let shift = ui.input(|input| input.modifiers.shift);
        let mut action = None;
        ui.horizontal(|ui| {
            if ui.button("F1 Terminal").clicked() {
                action = Some(FilesAction::OpenTerminal(
                    self.panes[self.active].path.clone(),
                ));
            }
            if ui.button("F2 Refresh").clicked() {
                self.active_pane().refresh();
                self.settings_changed = true;
            }
            if ui.button("F3 Preview").clicked() {
                self.toggle_preview();
            }
            if ui.button("F5 Copy").clicked() {
                self.begin_copy();
            }
            if shift {
                if ui.button("Shift+F6 Rename").clicked() {
                    self.begin_rename();
                }
            } else if ui.button("F6 Move").clicked() {
                self.begin_move();
            }
            if ui.button("F7 New folder").clicked() {
                self.begin_mkdir();
            }
            if ui.button("F8 Delete").clicked() {
                self.begin_delete();
            }
            if ui.button("F9 Favorite").clicked() {
                self.open_favorites();
            }
        });
        action
    }

    /// Reads the keys that belong to the pane, and only those. The panel is
    /// the front tab while it is drawn, so a plain arrow or Tab must not wait
    /// for the editor's focus.
    fn handle_keys(&mut self, ui: &mut Ui) -> Option<FilesAction> {
        use egui::{Key, Modifiers};

        if self.dialog.is_some() || self.conflict.is_some() || self.op.is_some() {
            return None;
        }
        let mut action = None;
        let mut next_pane = false;
        let mut refresh = false;
        let mut terminal_key = false;
        let mut copy = false;
        let mut move_key = false;
        let mut rename_key = false;
        let mut mkdir_key = false;
        let mut delete_key = false;
        let mut go_up = false;
        let mut back = false;
        let mut mark_all = false;
        let mut unmark_all = false;
        let mut mark = false;
        let mut open = false;
        let mut move_by = 0isize;
        let mut page_by = 0isize;
        let mut home = false;
        let mut end = false;
        let mut close_filter = false;
        let mut select_group = false;
        let mut unselect_group = false;
        let mut invert_marks = false;
        let mut restore_marks = false;
        let mut preview_key = false;
        let mut favorite_key = false;
        let mut add_favorite = false;

        ui.input_mut(|input| {
            if input.consume_key(Modifiers::SHIFT, Key::F6) {
                rename_key = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F1) {
                terminal_key = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F2) {
                refresh = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F3) {
                preview_key = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F5) {
                copy = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F6) {
                move_key = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F7) {
                mkdir_key = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F8) {
                delete_key = true;
            }
            if input.consume_key(Modifiers::SHIFT, Key::F9) {
                add_favorite = true;
            }
            if input.consume_key(Modifiers::NONE, Key::F9) {
                favorite_key = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Tab) {
                next_pane = true;
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                move_by += 1;
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                move_by -= 1;
            }
            if input.consume_key(Modifiers::NONE, Key::PageDown) {
                page_by += 1;
            }
            if input.consume_key(Modifiers::NONE, Key::PageUp) {
                page_by -= 1;
            }
            if input.consume_key(Modifiers::NONE, Key::Home) {
                home = true;
            }
            if input.consume_key(Modifiers::NONE, Key::End) {
                end = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Enter) {
                open = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Backspace) {
                go_up = true;
            }
            if input.consume_key(Modifiers::ALT, Key::ArrowLeft) {
                back = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Insert)
                || input.consume_key(Modifiers::NONE, Key::Space)
            {
                mark = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Escape) {
                close_filter = true;
            }
            if input.consume_key(Modifiers::CTRL, Key::A) {
                mark_all = true;
            }
            if input.consume_key(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::A) {
                unmark_all = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Plus)
                || input.consume_key(Modifiers::SHIFT, Key::Plus)
                || input.consume_key(Modifiers::SHIFT, Key::Equals)
            {
                select_group = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Minus) {
                unselect_group = true;
            }
            if input.consume_key(Modifiers::NONE, Key::Slash) {
                restore_marks = true;
            }
            input.events.retain(|event| match event {
                egui::Event::Text(text) if text == "+" => {
                    select_group = true;
                    false
                }
                egui::Event::Text(text) if text == "-" => {
                    unselect_group = true;
                    false
                }
                egui::Event::Text(text) if text == "*" => {
                    invert_marks = true;
                    false
                }
                egui::Event::Text(text) if text == "/" => {
                    restore_marks = true;
                    false
                }
                _ => true,
            });
        });

        if next_pane {
            self.preview = None;
            self.active = (self.active + 1) % self.panes.len();
        }
        if preview_key {
            self.toggle_preview();
        }
        if favorite_key {
            self.open_favorites();
        }
        if add_favorite {
            self.add_current_to_favorites();
        }
        if refresh {
            self.active_pane().refresh();
            self.settings_changed = true;
        }
        if terminal_key {
            action = Some(FilesAction::OpenTerminal(
                self.panes[self.active].effective_dir(),
            ));
        }
        if copy {
            self.begin_copy();
        }
        if move_key {
            self.begin_move();
        }
        if rename_key {
            self.begin_rename();
        }
        if mkdir_key {
            self.begin_mkdir();
        }
        if delete_key {
            self.begin_delete();
        }
        if select_group {
            self.begin_select(true);
        }
        if unselect_group {
            self.begin_select(false);
        }
        if invert_marks {
            self.active_pane().invert_marks();
            let n = self.active_pane().marked.len();
            self.status = format!("{n} item(s) marked");
        }
        if restore_marks {
            match self.active_pane().restore_marks() {
                Some(n) => self.status = format!("{n} item(s) marked"),
                None => self.status = "no previous selection".to_owned(),
            }
        }
        if go_up {
            self.active_pane().go_up();
        }
        if back {
            let _ = self.active_pane().back();
        }
        if mark_all {
            self.active_pane().mark_all();
        }
        if unmark_all {
            self.active_pane().unmark_all();
        }
        if mark {
            self.active_pane().toggle_mark();
        }
        if home {
            self.active_pane().home();
        }
        if end {
            self.active_pane().end();
        }
        if move_by != 0 {
            self.active_pane().move_cursor(move_by);
        }
        if page_by != 0 {
            self.active_pane().page(page_by > 0);
        }
        if close_filter {
            self.active_pane().set_filter(None);
        }
        if open {
            action = self.enter(self.active);
        }
        action
    }

    fn enter(&mut self, index: usize) -> Option<FilesAction> {
        if index != self.active {
            self.activate(index);
        }
        match self.active_pane().enter() {
            EnterResult::OpenFile(path) => {
                if preview::is_text_path(&path) {
                    Some(FilesAction::OpenFile(path))
                } else {
                    Some(FilesAction::External(path))
                }
            }
            EnterResult::Navigated | EnterResult::Nothing => None,
        }
    }

    fn begin_copy(&mut self) {
        self.begin_transfer(TransferKind::Copy);
    }

    fn begin_move(&mut self) {
        self.begin_transfer(TransferKind::Move);
    }

    fn begin_transfer(&mut self, kind: TransferKind) {
        if let Some(location) = self.panes[self.active].archive.clone() {
            if kind != TransferKind::Copy {
                self.status = "move is not supported inside archives".to_owned();
                return;
            }
            let entries = self.panes[self.active].archive_selection();
            if entries.is_empty() {
                self.status = "Nothing selected".to_owned();
                return;
            }
            let other = 1 - self.active;
            if self.panes[other].archive.is_some() {
                self.status = "choose a directory in the other pane".to_owned();
                return;
            }
            let target = self.panes[other].path.clone();
            let sources = entries.iter().map(PathBuf::from).collect();
            self.dialog = Some(FilesDialog::Transfer {
                kind,
                sources,
                target: target.display().to_string(),
                focus: true,
                archive: Some(ArchiveTransfer {
                    archive: location.archive,
                    entries,
                }),
            });
            return;
        }
        let sources = self.panes[self.active].selection();
        if sources.is_empty() {
            self.status = "Nothing selected".to_owned();
            return;
        }
        let target = self.panes[1 - self.active].path.clone();
        self.dialog = Some(FilesDialog::Transfer {
            kind,
            sources,
            target: target.display().to_string(),
            focus: true,
            archive: None,
        });
    }

    fn start_archive_transfer(
        &mut self,
        archive: PathBuf,
        entries: Vec<String>,
        target: String,
    ) -> bool {
        let target = target.trim();
        if target.is_empty() {
            self.status = "the target is empty".to_owned();
            return false;
        }
        let target = expand_tilde(target);
        let handle = ops::spawn_extract_with(archive, entries, target, ConflictPolicy::Ask);
        self.start_op(handle, "Extracting");
        true
    }

    /// Starts the copy/move the confirmation dialog asked for. Returns false
    /// when the target is empty, leaving the dialog open for another try.
    fn start_transfer(
        &mut self,
        kind: TransferKind,
        sources: Vec<PathBuf>,
        target: String,
    ) -> bool {
        let target = target.trim();
        if target.is_empty() {
            self.status = "the target is empty".to_owned();
            return false;
        }
        let target = expand_tilde(target);
        let handle = match kind {
            TransferKind::Copy => ops::spawn_copy_with(sources, target, ConflictPolicy::Ask),
            TransferKind::Move => ops::spawn_move_with(sources, target, ConflictPolicy::Ask),
        };
        self.start_op(handle, kind.title());
        true
    }

    fn begin_delete(&mut self) {
        if self.panes[self.active].archive.is_some() {
            self.status = "delete is not supported inside archives".to_owned();
            return;
        }
        let paths = self.panes[self.active].selection();
        if paths.is_empty() {
            self.status = "Nothing selected".to_owned();
            return;
        }
        self.dialog = Some(FilesDialog::Delete { paths });
    }

    fn begin_select(&mut self, mark: bool) {
        self.dialog = Some(FilesDialog::SelectMask {
            mark,
            mask: self.last_mask.clone(),
            files_only: self.last_files_only,
            focus: true,
        });
    }

    fn do_select(&mut self, mark: bool, mask: &str, files_only: bool) -> bool {
        let mask = mask.trim();
        if mask.is_empty() {
            self.status = "the mask is empty".to_owned();
            return false;
        }
        let n = self.active_pane().mark_matching(mask, files_only, mark);
        self.last_mask = mask.to_owned();
        self.last_files_only = files_only;
        self.status = format!("{n} item(s) {}", if mark { "marked" } else { "unmarked" });
        self.dialog = None;
        true
    }

    fn begin_mkdir(&mut self) {
        if self.panes[self.active].archive.is_some() {
            self.status = "new folders are not supported inside archives".to_owned();
            return;
        }
        self.dialog = Some(FilesDialog::MkDir {
            name: String::new(),
            focus: true,
        });
    }

    fn begin_rename(&mut self) {
        if self.panes[self.active].archive.is_some() {
            self.status = "rename is not supported inside archives".to_owned();
            return;
        }
        let Some(entry) = self.panes[self.active].cursor_entry() else {
            self.status = "Nothing selected".to_owned();
            return;
        };
        if entry.is_parent {
            self.status = "Nothing selected".to_owned();
            return;
        }
        self.dialog = Some(FilesDialog::Rename {
            path: entry.path.clone(),
            name: entry.name.clone(),
            focus: true,
        });
    }

    fn start_op(&mut self, handle: OpHandle, title: &str) {
        self.status.clear();
        self.dialog = None;
        self.conflict = None;
        self.op = Some(RunningOp {
            handle,
            title: title.to_owned(),
            progress: Progress::default(),
            errors: Vec::new(),
        });
    }

    fn do_delete(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.start_op(ops::spawn_delete(paths), "Deleting");
    }

    fn do_rename(&mut self, path: PathBuf, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.status = "the name is empty".to_owned();
            return;
        }
        if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            self.status = "the name contains a separator or is . or ..".to_owned();
            return;
        }
        let Some(parent) = path.parent() else {
            self.status = "this item has no parent".to_owned();
            return;
        };
        let target = parent.join(name);
        if target == path {
            self.status = "the name is unchanged".to_owned();
            self.dialog = None;
            return;
        }
        self.start_op(
            ops::spawn_move_with(vec![path], target, ConflictPolicy::Ask),
            "Renaming",
        );
    }

    fn do_mkdir(&mut self, name: &str) {
        let parent = self.panes[self.active].path.clone();
        match ops::make_dir(&parent, name) {
            Ok(path) => {
                self.status = format!("created {}", short_path(&path));
                self.panes[self.active].refresh();
                if let Some(name) = path.file_name() {
                    self.panes[self.active].select_name(&name.to_string_lossy());
                }
                self.settings_changed = true;
                self.dialog = None;
            }
            Err(error) => {
                self.status = error;
            }
        }
    }

    /// Picks up the answers of the worker and keeps the panel alive while one
    /// is running. The window also calls this while the Files tab is away, so
    /// an operation never waits for the panel to be looked at.
    pub fn poll(&mut self) {
        let mut finished = false;
        let mut conflict = None;
        if let Some(op) = self.op.as_mut() {
            loop {
                match op.handle.rx.try_recv() {
                    Ok(OpMessage::Progress(progress)) => op.progress = progress,
                    Ok(OpMessage::Conflict { src, dst, reply }) => {
                        conflict = Some(RunningConflict { src, dst, reply });
                    }
                    Ok(OpMessage::Error { msg, .. }) => op.errors.push(msg),
                    Ok(OpMessage::Finished {
                        ok,
                        failed,
                        cancelled,
                    }) => {
                        let detail = if cancelled {
                            format!("{}, cancelled ({} ok, {} failed)", op.title, ok, failed)
                        } else {
                            format!("{}, {} ok, {} failed", op.title, ok, failed)
                        };
                        self.status = detail;
                        finished = true;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.status = format!("{} stopped", op.title);
                        finished = true;
                        break;
                    }
                }
            }
        }
        if let Some(conflict) = conflict {
            self.conflict = Some(conflict);
        }
        if finished {
            self.op = None;
            for pane in &mut self.panes {
                pane.refresh();
            }
            self.settings_changed = true;
        }
    }

    /// Whether a worker (or a conflict question) is still alive.
    pub fn operation_running(&self) -> bool {
        self.op.is_some() || self.conflict.is_some()
    }

    fn show_favorite_dialog(&mut self, ui: &mut Ui, panel_rect: egui::Rect) {
        use egui::{Key, Modifiers};
        let entries = self.favorite_entries();
        let Some(FilesDialog::Favorite {
            selected,
            confirm_remove,
        }) = self.dialog.as_mut()
        else {
            return;
        };
        let mut selected = (*selected).min(entries.len().saturating_sub(1));
        let mut confirm_remove = *confirm_remove;
        let mut close = false;
        let mut navigate = None;
        let mut remove = None;

        if let Some(remove_index) = confirm_remove {
            let (enter, escape) = ui.input_mut(|input| {
                (
                    input.consume_key(Modifiers::NONE, Key::Enter),
                    input.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if enter {
                remove = Some(remove_index);
            } else if escape {
                confirm_remove = None;
            }
        } else {
            let (up, down, home, end, enter, delete, escape) = ui.input_mut(|input| {
                (
                    input.consume_key(Modifiers::NONE, Key::ArrowUp),
                    input.consume_key(Modifiers::NONE, Key::ArrowDown),
                    input.consume_key(Modifiers::NONE, Key::Home),
                    input.consume_key(Modifiers::NONE, Key::End),
                    input.consume_key(Modifiers::NONE, Key::Enter),
                    input.consume_key(Modifiers::NONE, Key::Delete),
                    input.consume_key(Modifiers::NONE, Key::Escape),
                )
            });
            if up {
                selected = selected.saturating_sub(1);
            }
            if down {
                selected = (selected + 1).min(entries.len().saturating_sub(1));
            }
            if home {
                selected = 0;
            }
            if end {
                selected = entries.len().saturating_sub(1);
            }
            if let Some(entry) = entries.get(selected) {
                if enter {
                    navigate = Some(entry.path.clone());
                } else if delete {
                    if entry.fixed {
                        self.status = "fixed favorites cannot be removed".to_owned();
                    } else {
                        confirm_remove = Some(selected - FIXED_FAVORITE_COUNT);
                    }
                }
            }
            if escape {
                close = true;
            }
        }

        centered_window("Favorite", panel_rect)
            .default_width(520.0)
            .show(ui.ctx(), |ui| {
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for (index, entry) in entries.iter().enumerate() {
                            let text = if entry.fixed {
                                format!("{:<16} {}", entry.label, short_path(&entry.path))
                            } else {
                                short_path(&entry.path)
                            };
                            let response = ui.selectable_label(index == selected, text);
                            if response.clicked() {
                                selected = index;
                            }
                            if response.double_clicked() {
                                navigate = Some(entry.path.clone());
                            }
                        }
                    });
                ui.add_space(6.0);
                ui.weak("Enter: go   Del: remove   Esc: close");
            });

        if let Some(remove_index) = confirm_remove {
            let path = entries
                .get(remove_index + FIXED_FAVORITE_COUNT)
                .map(|entry| short_path(&entry.path))
                .unwrap_or_default();
            centered_window("Remove favorite", panel_rect)
                .default_width(420.0)
                .show(ui.ctx(), |ui| {
                    ui.label(format!("Remove {path} from favorites?"));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Remove").clicked() {
                            remove = Some(remove_index);
                        }
                        if ui.button("Cancel").clicked() {
                            confirm_remove = None;
                        }
                    });
                });
        }

        if let Some(remove_index) = remove {
            self.remove_favorite(remove_index);
            confirm_remove = None;
            selected = selected.min(entries.len().saturating_sub(2));
        }
        if let Some(path) = navigate {
            match self.favorite_go_to(&path) {
                Ok(()) => close = true,
                Err(error) => self.status = error,
            }
        }
        if close {
            self.dialog = None;
        } else if let Some(FilesDialog::Favorite {
            selected: current,
            confirm_remove: current_confirm,
        }) = self.dialog.as_mut()
        {
            *current = selected;
            *current_confirm = confirm_remove;
        }
    }

    fn show_dialogs(&mut self, ui: &mut Ui, panel_rect: egui::Rect) {
        if let Some(conflict) = self.conflict.as_mut() {
            let mut answer = None;
            centered_window("Replace?", panel_rect)
                .default_width(380.0)
                .show(ui.ctx(), |ui| {
                    let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                    ui.label(format!(
                        "{} -> {} already exists",
                        conflict.src.display(),
                        conflict.dst.display()
                    ));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Overwrite").clicked() {
                            answer = Some(ConflictChoice::Overwrite);
                        }
                        if ui.button("Skip").clicked() {
                            answer = Some(ConflictChoice::Skip);
                        }
                        if ui.button("Overwrite all").clicked() {
                            answer = Some(ConflictChoice::OverwriteAll);
                        }
                        if ui.button("Skip all").clicked() {
                            answer = Some(ConflictChoice::SkipAll);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(ConflictChoice::Cancel);
                        }
                    });
                    if enter {
                        answer = Some(ConflictChoice::Overwrite);
                    }
                });
            if let Some(answer) = answer {
                let _ = conflict.reply.send(answer);
                self.conflict = None;
            }
            return;
        }

        if let Some(op) = self.op.as_ref() {
            let mut cancel = false;
            let progress = &op.progress;
            centered_window(op.title.as_str(), panel_rect)
                .default_width(440.0)
                .show(ui.ctx(), |ui| {
                    let items_ratio = if progress.total_items == 0 {
                        0.0
                    } else {
                        (progress.done_items as f32 / progress.total_items as f32).clamp(0.0, 1.0)
                    };
                    let bytes_ratio = if progress.total_bytes == 0 {
                        0.0
                    } else {
                        (progress.done_bytes as f32 / progress.total_bytes as f32).clamp(0.0, 1.0)
                    };
                    ui.label(format!(
                        "Files: {} / {}",
                        progress.done_items, progress.total_items
                    ));
                    ui.add(egui::ProgressBar::new(items_ratio).show_percentage());
                    ui.label(format!(
                        "Size: {} / {}",
                        format_size(progress.done_bytes),
                        format_size(progress.total_bytes)
                    ));
                    ui.add(egui::ProgressBar::new(bytes_ratio).show_percentage());
                    if !progress.current_file.is_empty() {
                        ui.add_space(4.0);
                        ui.label("Current file:");
                        ui.weak(&progress.current_file);
                    }
                    if !op.errors.is_empty() {
                        ui.add_space(4.0);
                        ui.label(format!("Errors: {}", op.errors.len()));
                        if let Some(error) = op.errors.last() {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                    }
                    ui.add_space(4.0);
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            if cancel && let Some(op) = self.op.as_ref() {
                op.handle.request_cancel();
            }
            return;
        }

        if matches!(self.dialog, Some(FilesDialog::Favorite { .. })) {
            self.show_favorite_dialog(ui, panel_rect);
            return;
        }

        let Some(dialog) = self.dialog.as_mut() else {
            return;
        };
        let mut close = false;
        let mut create = None;
        let mut delete = None;
        let mut rename = None;
        let mut transfer: Option<(TransferKind, Vec<PathBuf>, String, Option<ArchiveTransfer>)> =
            None;
        let mut select = None;
        match dialog {
            FilesDialog::Transfer {
                kind,
                sources,
                target,
                focus,
                archive,
            } => {
                centered_window(kind.label(), panel_rect)
                    .default_width(480.0)
                    .show(ui.ctx(), |ui| {
                        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                        ui.label(format!("{} item(s)", sources.len()));
                        for source in sources.iter().take(6) {
                            ui.weak(short_path(source));
                        }
                        if sources.len() > 6 {
                            ui.weak(format!("... and {} more", sources.len() - 6));
                        }
                        ui.add_space(6.0);
                        ui.label("To");
                        let response =
                            ui.add(egui::TextEdit::singleline(target).hint_text("target path"));
                        if *focus {
                            response.request_focus();
                            *focus = false;
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button(kind.label()).clicked() {
                                transfer =
                                    Some((*kind, sources.clone(), target.clone(), archive.clone()));
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                        if enter {
                            transfer =
                                Some((*kind, sources.clone(), target.clone(), archive.clone()));
                        }
                    });
            }
            FilesDialog::MkDir { name, focus } => {
                centered_window("New folder", panel_rect)
                    .default_width(360.0)
                    .show(ui.ctx(), |ui| {
                        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui| {
                            ui.label("Name");
                            let response =
                                ui.add(egui::TextEdit::singleline(name).hint_text("name"));
                            if *focus {
                                response.request_focus();
                                *focus = false;
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Create").clicked() {
                                create = Some(name.clone());
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                        if enter {
                            create = Some(name.clone());
                        }
                    });
            }
            FilesDialog::Delete { paths } => {
                centered_window("Delete", panel_rect)
                    .default_width(420.0)
                    .show(ui.ctx(), |ui| {
                        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                        ui.label(format!("{} item(s) are deleted permanently.", paths.len()));
                        ui.label("There is no undo in this window.");
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Delete").clicked() {
                                delete = Some(paths.clone());
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                        if enter {
                            delete = Some(paths.clone());
                        }
                    });
            }
            FilesDialog::SelectMask {
                mark,
                mask,
                files_only,
                focus,
            } => {
                let title = if *mark {
                    "Select group"
                } else {
                    "Unselect group"
                };
                let button = if *mark { "Select" } else { "Unselect" };
                centered_window(title, panel_rect)
                    .default_width(460.0)
                    .show(ui.ctx(), |ui| {
                        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui| {
                            ui.label("Mask");
                            let response = ui.add(
                                egui::TextEdit::singleline(mask)
                                    .hint_text("mask, e.g. *.txt; dir_*"),
                            );
                            if *focus {
                                response.request_focus();
                                *focus = false;
                            }
                        });
                        ui.checkbox(files_only, "Files only");
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button(button).clicked() {
                                select = Some((*mark, mask.clone(), *files_only));
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                        if enter {
                            select = Some((*mark, mask.clone(), *files_only));
                        }
                    });
            }
            FilesDialog::Favorite { .. } => {}
            FilesDialog::Rename { path, name, focus } => {
                centered_window("Rename", panel_rect)
                    .default_width(420.0)
                    .show(ui.ctx(), |ui| {
                        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui| {
                            ui.label("Name");
                            let response =
                                ui.add(egui::TextEdit::singleline(name).hint_text("name"));
                            if *focus {
                                response.request_focus();
                                *focus = false;
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Rename").clicked() {
                                rename = Some((path.clone(), name.clone()));
                            }
                            if ui.button("Cancel").clicked() {
                                close = true;
                            }
                        });
                        if enter {
                            rename = Some((path.clone(), name.clone()));
                        }
                    });
            }
        }
        if let Some((mark, mask, files_only)) = select {
            self.do_select(mark, &mask, files_only);
        } else if let Some((kind, sources, target, archive)) = transfer {
            if let Some(archive) = archive {
                self.start_archive_transfer(archive.archive, archive.entries, target);
            } else {
                self.start_transfer(kind, sources, target);
            }
        } else if let Some(name) = create {
            self.do_mkdir(&name);
        } else if let Some(paths) = delete {
            self.do_delete(paths);
        } else if let Some((path, name)) = rename {
            self.do_rename(path, &name);
        } else if close {
            self.dialog = None;
        }
    }
}

fn centered_window<'a>(title: &'a str, panel: egui::Rect) -> egui::Window<'a> {
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(panel.center())
        .constrain_to(panel)
}

fn expand_tilde(text: &str) -> PathBuf {
    if let Some(rest) = text.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    if text == "~"
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home);
    }
    PathBuf::from(text)
}

/// A path shortened for the panel's top band.
pub fn short_path(path: &Path) -> String {
    let text = path.display().to_string();
    if let Some(home) = std::env::var_os("HOME") {
        let home = home.to_string_lossy();
        if let Some(rest) = text.strip_prefix(home.as_ref())
            && (rest.is_empty() || rest.starts_with(std::path::MAIN_SEPARATOR))
        {
            return format!("~{rest}");
        }
    }
    text
}

/// Opens a non-text file with the desktop's associated application.
pub fn open_with_system(path: &Path) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]).arg(path);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(path);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    };
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = (path, Command, Stdio);
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "opening files with system associations is not supported on this platform",
        ));
    }
    #[cfg(any(unix, target_os = "windows"))]
    {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let status = child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "the system opener exited with {status}"
            )))
        }
    }
}

/// The panel entry point used by the dock's [`TabViewer`].
pub fn panel(ui: &mut Ui, state: &mut AppState) {
    let header_height = state.config.header_height;
    if let Some(action) = state.files.show(
        ui,
        header_height,
        state.config.files_theme,
        state.config.files_font,
        state.config.files_mark_style,
        state.config.files_line_color,
    ) {
        match action {
            FilesAction::OpenFile(path) => {
                state.editor_asked = true;
                state.pending.push(Action::OpenFile(path));
            }
            FilesAction::External(path) => state.files.begin_open_external(path),
            FilesAction::OpenTerminal(path) => {
                state.terminal.open_pane_at(&path);
                state.terminal_asked = true;
            }
        }
    }
    if state.files.settings_changed {
        state.save_files();
        state.files.settings_changed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_new_panel_has_two_panes_in_the_home_or_current_directory() {
        let files = Files::new();
        assert_eq!(files.panes.len(), 2);
        assert_eq!(files.panes[0].path, files.panes[1].path);
        assert_eq!(files.active, 0);
    }

    #[test]
    fn following_a_project_puts_both_panes_on_its_root() {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir(project.path().join("src")).unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        assert_eq!(files.panes[0].path, project.path());
        assert_eq!(files.panes[1].path, project.path());
        assert_eq!(files.active, 0);
    }

    #[test]
    fn activating_a_pane_changes_the_active_side() {
        let mut files = Files::new();
        files.activate(1);
        assert_eq!(files.active, 1);
        files.activate(9);
        assert_eq!(files.active, 1);
    }

    #[test]
    fn the_panes_come_back_after_a_project_is_reopened() {
        let project = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(project.path()).unwrap();
        fs::create_dir(project.path().join("src")).unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[1]
            .navigate(&project.path().join("src"), None)
            .unwrap();
        files.panes[1].set_sort(SortMode::Name);
        files.active = 1;
        files.save(&workspace).unwrap();

        let mut restored = Files::new();
        restored.restore_from(&workspace, project.path());
        assert_eq!(restored.active, 1);
        assert_eq!(restored.panes[1].path, project.path().join("src"));
        assert_eq!(restored.panes[1].sort, SortMode::Name);
    }

    #[test]
    fn a_pane_that_disappeared_falls_back_to_the_project_root() {
        let project = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(project.path()).unwrap();
        let gone = project.path().join("gone");
        fs::create_dir(&gone).unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[0].navigate(&gone, None).unwrap();
        files.save(&workspace).unwrap();
        fs::remove_dir(&gone).unwrap();

        let mut restored = Files::new();
        restored.restore_from(&workspace, project.path());
        assert_eq!(restored.panes[0].path, project.path());
    }

    #[test]
    fn copy_asks_for_confirmation_before_starting() {
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("a.txt"), "hello").unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[0].select_name("a.txt");
        files.begin_copy();
        assert!(matches!(files.dialog, Some(FilesDialog::Transfer { .. })));
        assert!(files.op.is_none(), "Copy started before confirmation");
    }

    #[test]
    fn renaming_a_file_changes_its_name() {
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("a.txt"), "hello").unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[0].select_name("a.txt");
        files.begin_rename();
        files.do_rename(project.path().join("a.txt"), "b.txt");
        for _ in 0..100 {
            files.poll();
            if files.op.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(project.path().join("b.txt").is_file());
        assert!(!project.path().join("a.txt").exists());
    }

    #[test]
    fn copying_a_file_reaches_the_other_pane() {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir(project.path().join("out")).unwrap();
        fs::write(project.path().join("a.txt"), "hello").unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[0].select_name("a.txt");
        files.panes[1]
            .navigate(&project.path().join("out"), None)
            .unwrap();
        files.begin_copy();
        let Some(FilesDialog::Transfer {
            kind,
            sources,
            target,
            ..
        }) = files.dialog.take()
        else {
            panic!("Copy did not ask for confirmation");
        };
        assert!(files.start_transfer(kind, sources, target));
        for _ in 0..100 {
            files.poll();
            if files.op.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(project.path().join("out/a.txt").is_file());
    }

    #[test]
    fn copying_from_an_archive_extracts_into_the_other_pane() {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir(project.path().join("out")).unwrap();
        let archive = project.path().join("pack.zip");
        {
            let file = fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("folder/hello.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, b"hello").unwrap();
            zip.finish().unwrap();
        }
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[0].select_name("pack.zip");
        assert!(files.enter(0).is_none());
        assert!(files.panes[0].archive.is_some());
        assert!(files.panes[0].select_name("folder"));
        assert!(files.enter(0).is_none());
        assert!(files.panes[0].select_name("hello.txt"));
        files.panes[1]
            .navigate(&project.path().join("out"), None)
            .unwrap();
        files.begin_copy();
        let Some(FilesDialog::Transfer {
            archive: Some(archive),
            target,
            ..
        }) = files.dialog.take()
        else {
            panic!("archive Copy did not ask for confirmation");
        };
        assert!(files.start_archive_transfer(archive.archive, archive.entries, target));
        for _ in 0..200 {
            files.poll();
            if files.op.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(project.path().join("out/folder/hello.txt").is_file());
        assert_eq!(
            fs::read_to_string(project.path().join("out/folder/hello.txt")).unwrap(),
            "hello"
        );
    }

    #[test]
    fn entering_binary_files_uses_system_associations() {
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("note.txt"), "hello").unwrap();
        fs::write(project.path().join("blob.dat"), [0u8, 1, 2, 3, 4]).unwrap();
        fs::write(project.path().join("picture.png"), "not really a png").unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        assert!(files.panes[0].select_name("note.txt"));
        assert_eq!(
            files.enter(0),
            Some(FilesAction::OpenFile(project.path().join("note.txt")))
        );
        assert!(files.panes[0].select_name("blob.dat"));
        assert_eq!(
            files.enter(0),
            Some(FilesAction::External(project.path().join("blob.dat")))
        );
        assert!(files.panes[0].select_name("picture.png"));
        assert_eq!(
            files.enter(0),
            Some(FilesAction::External(project.path().join("picture.png")))
        );
    }

    #[test]
    fn an_external_open_keeps_the_spinner_until_the_opener_finishes() {
        let ctx = egui::Context::default();
        let mut files = Files::new();
        let (sender, result) = std::sync::mpsc::channel();
        files.opening = Some(OpeningFile {
            path: PathBuf::from("/tmp/demo.bin"),
            result,
        });
        files.poll_opening(&ctx);
        assert!(files.opening.is_some());
        sender.send(Ok(())).unwrap();
        files.poll_opening(&ctx);
        assert!(files.opening.is_none());
        assert!(files.status.contains("Opened with the system application"));

        let (sender, result) = std::sync::mpsc::channel();
        files.opening = Some(OpeningFile {
            path: PathBuf::from("/tmp/demo.bin"),
            result,
        });
        sender.send(Err("no association".to_owned())).unwrap();
        files.poll_opening(&ctx);
        assert!(files.opening.is_none());
        assert!(files.status.contains("Could not open"));
        assert!(files.status.contains("no association"));
    }

    #[test]
    fn favorites_start_with_three_fixed_entries_and_shift_f9_adds_a_directory() {
        let project = tempfile::tempdir().unwrap();
        let sub = project.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[0].navigate(&sub, None).unwrap();
        files.add_current_to_favorites();
        assert_eq!(files.favorite_paths(), std::slice::from_ref(&sub));
        files.add_current_to_favorites();
        assert_eq!(
            files.favorite_paths().len(),
            1,
            "a directory was added twice"
        );

        let entries = files.favorite_entries();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].label, "Current project");
        assert_eq!(entries[0].path, project.path());
        assert_eq!(entries[1].label, "User home");
        let root_label = if cfg!(windows) { "C:\\" } else { "Root" };
        assert_eq!(entries[2].label, root_label);
        assert!(entries[0].fixed && entries[1].fixed && entries[2].fixed);
        assert_eq!(entries[3].path, sub);
        assert!(!entries[3].fixed);
    }

    #[test]
    fn favorites_are_removed_only_from_the_custom_list_and_survive_a_reopen() {
        let project = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(project.path()).unwrap();
        let sub = project.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let mut files = Files::new();
        files.follow_root(project.path());
        files.panes[0].navigate(&sub, None).unwrap();
        files.add_current_to_favorites();
        files.save(&workspace).unwrap();

        let mut restored = Files::new();
        restored.restore_from(&workspace, project.path());
        assert_eq!(restored.favorite_paths(), &[sub]);
        assert!(restored.remove_favorite(0));
        assert!(restored.favorite_paths().is_empty());
        assert!(!restored.remove_favorite(0));
    }
}
