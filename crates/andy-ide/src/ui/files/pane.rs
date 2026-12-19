//! One file pane: directory listing, cursor, marks and its table UI.
//!
//! The shape of this pane follows OmegaCommander's pane (MIT, see the crate's
//! `NOTICE`), but it is deliberately smaller: the Files panel in andy-ide has
//! no archives, quick view, Nerd Font icons or folder-size walkers yet.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::{
    self, Align2, Color32, FontId, Galley, Rect, Sense, Stroke, StrokeKind, TextStyle, Ui, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use ide_core::FilesMarkStyle;
use ide_files::{Columns, Entry, SortMode, format_size, format_time, list_dir, sort_entries};

use super::theme::PaneColors;

/// Opacity of hidden entries' text.
pub const HIDDEN_ALPHA: f32 = 0.5;
/// Opacity of hidden entries on the cursor or marked rows.
const HIDDEN_ALPHA_HIGHLIGHTED: f32 = 0.8;
/// Directories kept for Backspace / back.
const HISTORY_LIMIT: usize = 64;

/// What a frame of [`Pane::show`] asks the panel to do.
#[derive(Default, Debug)]
pub struct PaneOutput {
    /// The pane was clicked and should become active.
    pub clicked: bool,
    /// A row was double-clicked: act as Enter.
    pub activate: bool,
    /// Columns, sort or hidden-file setting changed.
    pub settings_changed: bool,
}

/// An archive that the pane is currently looking inside.
#[derive(Clone, Debug)]
pub struct ArchiveLocation {
    pub archive: PathBuf,
    pub inner: String,
}

/// Result of pressing Enter on the cursor row.
#[derive(Debug, PartialEq, Eq)]
pub enum EnterResult {
    Nothing,
    Navigated,
    /// The cursor is on a file: open it in the editor.
    OpenFile(PathBuf),
}

pub struct Pane {
    pub path: PathBuf,
    /// The rows shown.
    pub entries: Vec<Entry>,
    /// The full sorted listing of `path`.
    all_entries: Vec<Entry>,
    /// Quick filter typed in the pane. `Some("")` while it is open but empty.
    filter: Option<String>,
    pub cursor: usize,
    /// Marked entries, by path.
    pub marked: HashSet<PathBuf>,
    /// Previous mark sets, for `/` (restore selection).
    mark_history: Vec<HashSet<PathBuf>>,
    pub columns: Columns,
    pub sort: SortMode,
    pub sort_desc: bool,
    pub show_hidden: bool,
    /// Last listing error, shown in the footer.
    pub error: Option<String>,
    /// Set while the pane shows the contents of an archive instead of a directory.
    pub archive: Option<ArchiveLocation>,
    archive_history: Vec<String>,
    history: Vec<PathBuf>,
    scroll_to_cursor: bool,
    scroll_offset: f32,
    view_height: f32,
    row_height: f32,
}

impl Pane {
    pub fn new(
        path: PathBuf,
        columns: Columns,
        sort: SortMode,
        sort_desc: bool,
        show_hidden: bool,
    ) -> Pane {
        let mut pane = Pane {
            path: path.clone(),
            entries: Vec::new(),
            all_entries: Vec::new(),
            filter: None,
            cursor: 0,
            marked: HashSet::new(),
            mark_history: Vec::new(),
            columns,
            sort,
            sort_desc,
            show_hidden,
            error: None,
            archive: None,
            archive_history: Vec::new(),
            history: Vec::new(),
            scroll_to_cursor: true,
            scroll_offset: 0.0,
            view_height: 0.0,
            row_height: 20.0,
        };
        if pane.load(&path, None).is_err() {
            let mut ancestor = path.parent().map(Path::to_path_buf);
            while let Some(dir) = ancestor {
                if pane.load(&dir, None).is_ok() {
                    return pane;
                }
                ancestor = dir.parent().map(Path::to_path_buf);
            }
            if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
                let _ = pane.load(&home, None);
            }
        }
        pane
    }

    fn load(&mut self, dir: &Path, select: Option<&str>) -> Result<(), String> {
        let listing = list_dir(dir, self.show_hidden).map(|mut list| {
            sort_entries(&mut list, self.sort, self.sort_desc);
            list
        });
        match listing {
            Ok(list) => {
                if list.is_empty() && !dir.is_dir() {
                    return Err(format!("{} is not a directory", dir.display()));
                }
                let same_dir = dir == self.path;
                self.path = dir.to_path_buf();
                self.error = None;
                self.archive = None;
                self.archive_history.clear();
                if !same_dir {
                    self.filter = None;
                    self.marked.clear();
                    self.mark_history.clear();
                    self.cursor = 0;
                }
                if let Some(name) = select
                    && let Some(i) = list.iter().position(|e| !e.is_parent && e.name == name)
                {
                    self.cursor = i;
                }
                self.all_entries = list;
                self.entries = self.visible_entries();
                self.clamp_cursor();
                self.scroll_to_cursor = true;
                Ok(())
            }
            Err(error) => {
                let message = format!("{}: {error}", dir.display());
                self.error = Some(message.clone());
                Err(message)
            }
        }
    }

    pub fn display_path(&self) -> String {
        if let Some(archive) = &self.archive {
            let archive_path = pretty_path(&archive.archive);
            if archive.inner.is_empty() {
                return archive_path;
            }
            return format!("{archive_path}/{}", archive.inner);
        }
        pretty_path(&self.path)
    }

    /// The directory a terminal should start in when opened from this pane.
    pub fn effective_dir(&self) -> PathBuf {
        if let Some(archive) = &self.archive {
            return archive
                .archive
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.path.clone());
        }
        self.path.clone()
    }

    /// Selected archive members (or the cursor member) for extraction.
    pub fn archive_selection(&self) -> Vec<String> {
        if self.archive.is_none() {
            return Vec::new();
        }
        let marked: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| !entry.is_parent && self.marked.contains(&entry.path))
            .filter_map(|entry| entry.archive_inner.clone())
            .collect();
        if !marked.is_empty() {
            return marked;
        }
        self.cursor_entry()
            .filter(|entry| !entry.is_parent)
            .and_then(|entry| entry.archive_inner.clone())
            .into_iter()
            .collect()
    }

    fn archive_load(
        &mut self,
        archive_path: PathBuf,
        inner: String,
        select: Option<&str>,
    ) -> Result<(), String> {
        let all = ide_files::list_archive(&archive_path).map_err(|error| error.to_string())?;
        let children = ide_files::entries_in_dir(&all, &inner);
        let mut list = Vec::with_capacity(children.len() + 1);
        list.push(Entry {
            name: "..".to_owned(),
            path: archive_path.join("::").join(if inner.is_empty() {
                ".."
            } else {
                inner.as_str()
            }),
            is_dir: true,
            is_symlink: false,
            is_parent: true,
            size: None,
            modified: None,
            hidden: false,
            readonly: false,
            executable: false,
            archive_inner: None,
        });
        for child in children {
            let path = archive_path.join("::").join(&child.inner);
            list.push(Entry {
                name: child.name.clone(),
                path,
                is_dir: child.is_dir,
                is_symlink: false,
                is_parent: false,
                size: child.size,
                modified: child.modified,
                hidden: child.name.starts_with('.'),
                readonly: false,
                executable: false,
                archive_inner: Some(child.inner),
            });
        }
        ide_files::sort_entries(&mut list, self.sort, self.sort_desc);
        self.archive = Some(ArchiveLocation {
            archive: archive_path,
            inner,
        });
        self.all_entries = list;
        self.entries = self.visible_entries();
        self.filter = None;
        self.marked.clear();
        self.mark_history.clear();
        self.cursor = 0;
        self.error = None;
        self.scroll_to_cursor = true;
        if let Some(name) = select {
            self.select_name(name);
        }
        Ok(())
    }

    fn enter_archive(&mut self, path: &Path) -> Result<(), String> {
        self.archive_history.clear();
        self.archive_load(path.to_path_buf(), String::new(), None)
    }

    fn exit_archive(&mut self) -> bool {
        let Some(location) = self.archive.take() else {
            return false;
        };
        self.archive_history.clear();
        self.marked.clear();
        self.mark_history.clear();
        self.filter = None;
        self.cursor = 0;
        let parent = location
            .archive
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.path.clone());
        let name = location
            .archive
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        self.load(&parent, name.as_deref()).is_ok()
    }

    fn archive_go_up(&mut self) -> bool {
        let Some(location) = self.archive.clone() else {
            return false;
        };
        if location.inner.is_empty() {
            return self.exit_archive();
        }
        let name = ide_files::inner_file_name(&location.inner);
        let Some(parent) = ide_files::parent_inner(&location.inner) else {
            return self.exit_archive();
        };
        self.archive_history.pop();
        self.archive_load(location.archive, parent, Some(&name))
            .is_ok()
    }

    fn archive_enter_dir(&mut self, inner: String) -> Result<(), String> {
        let Some(location) = self.archive.clone() else {
            return Err("not in an archive".to_owned());
        };
        if location.inner != inner {
            self.archive_history.push(location.inner.clone());
            if self.archive_history.len() > HISTORY_LIMIT {
                self.archive_history.remove(0);
            }
        }
        self.archive_load(location.archive, inner, None)
    }

    pub fn navigate(&mut self, dir: &Path, select: Option<&str>) -> Result<(), String> {
        let old = self.path.clone();
        self.load(dir, select)?;
        if old != self.path {
            self.history.push(old);
            if self.history.len() > HISTORY_LIMIT {
                self.history.remove(0);
            }
        }
        Ok(())
    }

    pub fn back(&mut self) -> Result<(), String> {
        if self.archive.is_some()
            && let Some(location) = self.archive.clone()
        {
            if let Some(previous) = self.archive_history.pop() {
                return self.archive_load(location.archive, previous, None);
            }
            if self.exit_archive() {
                return Ok(());
            }
        }
        while let Some(previous) = self.history.pop() {
            let came_from = self.path.clone();
            if self.load(&previous, None).is_ok() {
                if let Some(name) = came_from.file_name() {
                    self.select_name(&name.to_string_lossy());
                }
                return Ok(());
            }
        }
        Err("no previous directory".to_string())
    }

    /// Re-reads the directory, keeping the cursor on the same name and the
    /// marks that still exist. A deleted directory falls back to the nearest
    /// existing ancestor.
    pub fn refresh(&mut self) {
        let current = self.cursor_entry().map(|entry| entry.name.clone());
        let old_cursor = self.cursor;
        if let Some(location) = self.archive.clone() {
            if self
                .archive_load(location.archive, location.inner, current.as_deref())
                .is_err()
            {
                self.cursor = old_cursor;
                self.clamp_cursor();
            }
            return;
        }
        let path = self.path.clone();
        if self.load(&path, None).is_err() {
            let mut ancestor = path.parent().map(Path::to_path_buf);
            while let Some(dir) = ancestor {
                if dir.is_dir() && self.load(&dir, None).is_ok() {
                    return;
                }
                ancestor = dir.parent().map(Path::to_path_buf);
            }
            return;
        }
        let existing: HashSet<&PathBuf> = self.all_entries.iter().map(|e| &e.path).collect();
        self.marked.retain(|path| existing.contains(path));
        let found = current.is_some_and(|name| self.select_name(&name));
        if !found {
            self.cursor = old_cursor;
            self.clamp_cursor();
        }
    }

    pub fn select_name(&mut self, name: &str) -> bool {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| !entry.is_parent && entry.name == name)
        {
            self.cursor = index;
            self.scroll_to_cursor = true;
            true
        } else {
            false
        }
    }

    pub fn cursor_entry(&self) -> Option<&Entry> {
        self.entries.get(self.cursor)
    }

    fn clamp_cursor(&mut self) {
        if self.entries.is_empty() {
            self.cursor = 0;
        } else if self.cursor >= self.entries.len() {
            self.cursor = self.entries.len() - 1;
        }
    }

    pub fn set_cursor(&mut self, index: usize) {
        self.cursor = index;
        self.clamp_cursor();
        self.scroll_to_cursor = true;
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.entries.is_empty() {
            return;
        }
        let index = (self.cursor as isize + delta).clamp(0, self.entries.len() as isize - 1);
        self.set_cursor(index as usize);
    }

    pub fn page_rows(&self) -> isize {
        if self.row_height > 0.0 && self.view_height > 0.0 {
            ((self.view_height / self.row_height).floor() as isize - 1).max(1)
        } else {
            20
        }
    }

    pub fn page(&mut self, down: bool) {
        let rows = self.page_rows();
        self.move_cursor(if down { rows } else { -rows });
    }

    pub fn home(&mut self) {
        self.set_cursor(0);
    }

    pub fn end(&mut self) {
        self.set_cursor(self.entries.len().saturating_sub(1));
    }

    /// Enter: open a directory or `..`, enter an archive, or report a file to open.
    pub fn enter(&mut self) -> EnterResult {
        let Some(entry) = self.cursor_entry().cloned() else {
            return EnterResult::Nothing;
        };
        if entry.is_parent {
            return if self.go_up() {
                EnterResult::Navigated
            } else {
                EnterResult::Nothing
            };
        }
        if self.archive.is_some() {
            if entry.is_dir {
                let inner = entry.archive_inner.clone().unwrap_or_default();
                return match self.archive_enter_dir(inner) {
                    Ok(()) => EnterResult::Navigated,
                    Err(error) => {
                        self.error = Some(error);
                        EnterResult::Nothing
                    }
                };
            }
            return EnterResult::Nothing;
        }
        if entry.is_dir {
            return match self.navigate(&entry.path, None) {
                Ok(()) => EnterResult::Navigated,
                Err(_) => EnterResult::Nothing,
            };
        }
        if ide_files::is_archive(&entry.path) {
            return match self.enter_archive(&entry.path) {
                Ok(()) => EnterResult::Navigated,
                Err(error) => {
                    self.error = Some(error);
                    EnterResult::Nothing
                }
            };
        }
        EnterResult::OpenFile(entry.path)
    }

    pub fn go_up(&mut self) -> bool {
        if self.archive.is_some() {
            return self.archive_go_up();
        }
        let Some(parent) = self.path.parent().map(Path::to_path_buf) else {
            return false;
        };
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        self.navigate(&parent, name.as_deref()).is_ok()
    }

    fn remember_marks(&mut self) {
        if self.mark_history.last() != Some(&self.marked) {
            self.mark_history.push(self.marked.clone());
            if self.mark_history.len() > 16 {
                self.mark_history.remove(0);
            }
        }
    }

    pub fn toggle_mark(&mut self) {
        if let Some(path) = self
            .cursor_entry()
            .filter(|entry| !entry.is_parent)
            .map(|entry| entry.path.clone())
        {
            self.remember_marks();
            if !self.marked.remove(&path) {
                self.marked.insert(path);
            }
        }
        self.move_cursor(1);
    }

    pub fn mark_all(&mut self) {
        self.remember_marks();
        self.marked = self
            .entries
            .iter()
            .filter(|entry| !entry.is_parent)
            .map(|entry| entry.path.clone())
            .collect();
    }

    pub fn unmark_all(&mut self) {
        if !self.marked.is_empty() {
            self.remember_marks();
            self.marked.clear();
        }
    }

    /// Marks or unmarks every entry matching one of the `;`-separated masks.
    /// A mask follows the familiar `*`/`?` syntax; `files_only` skips folders.
    pub fn mark_matching(&mut self, masks: &str, files_only: bool, mark: bool) -> usize {
        let masks: Vec<&str> = masks
            .split(';')
            .map(str::trim)
            .filter(|mask| !mask.is_empty())
            .collect();
        if masks.is_empty() {
            return 0;
        }
        let matching: Vec<PathBuf> = self
            .entries
            .iter()
            .filter(|entry| {
                !(entry.is_parent || files_only && entry.is_dir)
                    && masks
                        .iter()
                        .any(|mask| ide_files::mask_matches(mask, &entry.name))
            })
            .map(|entry| entry.path.clone())
            .collect();
        if matching.is_empty() {
            return 0;
        }
        self.remember_marks();
        for path in &matching {
            if mark {
                self.marked.insert(path.clone());
            } else {
                self.marked.remove(path);
            }
        }
        matching.len()
    }

    pub fn invert_marks(&mut self) {
        self.remember_marks();
        let all: HashSet<PathBuf> = self
            .entries
            .iter()
            .filter(|entry| !entry.is_parent)
            .map(|entry| entry.path.clone())
            .collect();
        self.marked = all.difference(&self.marked).cloned().collect();
    }

    /// `/`: put back the mark set from before the last selection action.
    pub fn restore_marks(&mut self) -> Option<usize> {
        let previous = self.mark_history.pop()?;
        let visible: HashSet<&PathBuf> = self.entries.iter().map(|entry| &entry.path).collect();
        self.marked = previous
            .into_iter()
            .filter(|path| visible.contains(path))
            .collect();
        Some(self.marked.len())
    }

    /// What an operation acts on: the marked entries in listing order, or the
    /// cursor entry when nothing is marked. Never `..`.
    pub fn selection(&self) -> Vec<PathBuf> {
        let marked: Vec<PathBuf> = self
            .entries
            .iter()
            .filter(|entry| !entry.is_parent && self.marked.contains(&entry.path))
            .map(|entry| entry.path.clone())
            .collect();
        if !marked.is_empty() {
            return marked;
        }
        match self.cursor_entry() {
            Some(entry) if !entry.is_parent => vec![entry.path.clone()],
            _ => Vec::new(),
        }
    }

    pub fn set_sort(&mut self, mode: SortMode) {
        if self.sort == mode {
            self.sort_desc = !self.sort_desc;
        } else {
            self.sort = mode;
            self.sort_desc = mode == SortMode::Modified;
        }
        let current = self.cursor_entry().map(|entry| entry.path.clone());
        sort_entries(&mut self.all_entries, self.sort, self.sort_desc);
        self.entries = self.visible_entries();
        if let Some(path) = current
            && let Some(index) = self.entries.iter().position(|entry| entry.path == path)
        {
            self.cursor = index;
        }
        self.scroll_to_cursor = true;
    }

    pub fn set_show_hidden(&mut self, show: bool) {
        if self.show_hidden != show {
            self.show_hidden = show;
            self.refresh();
        }
    }

    pub fn set_filter(&mut self, filter: Option<String>) {
        if self.filter == filter {
            return;
        }
        let current = self
            .cursor_entry()
            .filter(|entry| !entry.is_parent)
            .map(|entry| entry.path.clone());
        self.filter = filter;
        self.entries = self.visible_entries();
        self.cursor = current
            .and_then(|path| self.entries.iter().position(|entry| entry.path == path))
            .or_else(|| self.entries.iter().position(|entry| !entry.is_parent))
            .unwrap_or(0);
        self.scroll_to_cursor = true;
    }

    fn visible_entries(&self) -> Vec<Entry> {
        match self.filter.as_deref() {
            None | Some("") => self.all_entries.clone(),
            Some(filter) => self
                .all_entries
                .iter()
                .filter(|entry| entry.is_parent || ide_files::filter_matches(filter, &entry.name))
                .cloned()
                .collect(),
        }
    }

    pub fn counts(&self) -> (usize, usize, u64) {
        let mut files = 0;
        let mut dirs = 0;
        let mut bytes = 0;
        for entry in self.entries.iter().filter(|entry| !entry.is_parent) {
            if entry.is_dir {
                dirs += 1;
            } else {
                files += 1;
                bytes += entry.size.unwrap_or(0);
            }
        }
        (files, dirs, bytes)
    }

    pub fn status_text(&self) -> String {
        let (files, dirs, bytes) = self.counts();
        let mut status = format!("{files} files, {dirs} dirs ({})", format_size(bytes));
        if !self.marked.is_empty() {
            let marked = self
                .entries
                .iter()
                .filter(|entry| self.marked.contains(&entry.path))
                .count();
            status.push_str(&format!(", {marked} selected"));
        }
        match self.filter.as_deref() {
            Some("") => format!("Filter: (type a name, Esc closes) | {status}"),
            Some(filter) => format!("Filter: {filter} | {status}"),
            None => status,
        }
    }

    /// Draws the pane into `ui`, which should be exactly the pane's area.
    pub fn show(&mut self, ui: &mut Ui, id: &str, active: bool, colors: &PaneColors) -> PaneOutput {
        let mut output = PaneOutput::default();
        let full = ui.max_rect();
        // A scroll bar makes a column's content wider than its visible width.
        // Clip every part of this pane to its own rectangle so the footer, its
        // rule and the header rule cannot spill into the gutter between panes.
        ui.set_clip_rect(full.intersect(ui.clip_rect()));
        let background = ui.interact(full, ui.scope_id().with((id, "bg")), Sense::click());
        if background.clicked() || background.secondary_clicked() {
            output.clicked = true;
        }
        ui.painter().rect_filled(full, 0.0, colors.background);

        self.header(ui, id, colors, &mut output);
        let footer_height = ui.text_style_height(&TextStyle::Body) + 8.0;
        let rows_height =
            (ui.available_height() - footer_height - ui.spacing().item_spacing.y).max(0.0);
        self.rows(ui, id, active, colors, rows_height, &mut output);
        self.footer(ui, id, colors);
        ui.painter().rect_stroke(
            full,
            0.0,
            Stroke::new(1.0, colors.frame),
            StrokeKind::Inside,
        );
        output
    }

    fn column_widths(&self, ui: &Ui, total: f32) -> [f32; 4] {
        let font = TextStyle::Body.resolve(ui.style());
        let measure = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        };
        let size = if self.columns.size {
            measure("1023.9 MiB") + 16.0
        } else {
            0.0
        };
        let modified = if self.columns.modified {
            measure("8888-88-88 88:88") + 16.0
        } else {
            0.0
        };
        let file_type = if self.columns.file_type {
            measure("<LINK>") + 16.0
        } else {
            0.0
        };
        let name = (total - size - modified - file_type).max(60.0);
        [name, size, modified, file_type]
    }

    fn header(&mut self, ui: &mut Ui, id: &str, colors: &PaneColors, output: &mut PaneOutput) {
        let height = ui.text_style_height(&TextStyle::Body) + 6.0;
        let width = ui.max_rect().width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, colors.header_bg);
        ui.painter().line_segment(
            [
                pos2(rect.left(), rect.bottom()),
                pos2(rect.right(), rect.bottom()),
            ],
            Stroke::new(1.0, colors.frame),
        );
        let widths = self.column_widths(ui, width);
        let font = TextStyle::Body.resolve(ui.style());
        let arrow = if self.sort_desc { " v" } else { " ^" };
        let columns: [(&str, SortMode, bool, Align2); 4] = [
            ("Name", SortMode::Name, true, Align2::LEFT_CENTER),
            (
                "Size",
                SortMode::Size,
                self.columns.size,
                Align2::RIGHT_CENTER,
            ),
            (
                "Modified",
                SortMode::Modified,
                self.columns.modified,
                Align2::LEFT_CENTER,
            ),
            (
                "Type",
                SortMode::Extension,
                self.columns.file_type,
                Align2::LEFT_CENTER,
            ),
        ];
        let mut x = rect.left();
        let mut clicked_sort = None;
        for (index, (label, mode, shown, align)) in columns.into_iter().enumerate() {
            if !shown {
                continue;
            }
            let cell = Rect::from_min_size(pos2(x, rect.top()), vec2(widths[index], height));
            x += widths[index];
            let response = ui.interact(
                cell,
                ui.scope_id().with((id, "header", index)),
                Sense::click(),
            );
            let is_sorted = match mode {
                SortMode::Type => matches!(self.sort, SortMode::Type | SortMode::Name),
                mode => self.sort == mode,
            };
            let text = if is_sorted {
                format!("{label}{arrow}")
            } else {
                label.to_string()
            };
            let color = if response.hovered() {
                colors.cursor_fg
            } else {
                colors.header
            };
            let position = if matches!(align, Align2::RIGHT_CENTER) {
                pos2(text_left_for_right_aligned(cell), cell.center().y)
            } else {
                pos2(cell.left() + 8.0, cell.center().y)
            };
            ui.painter()
                .with_clip_rect(cell)
                .text(position, align, text, font.clone(), color);
            if index > 0 {
                ui.painter()
                    .vline(cell.left(), rect.y_range(), Stroke::new(1.0, colors.frame));
            }
            if response.clicked() {
                output.clicked = true;
                clicked_sort = Some(mode);
            }
        }
        if let Some(mode) = clicked_sort {
            self.set_sort(mode);
            output.settings_changed = true;
        }
    }

    fn rows(
        &mut self,
        ui: &mut Ui,
        id: &str,
        active: bool,
        colors: &PaneColors,
        height: f32,
        output: &mut PaneOutput,
    ) {
        let row_height = (ui.text_style_height(&TextStyle::Body) + 4.0).round();
        self.row_height = row_height;
        let total = self.entries.len();
        let width = ui.max_rect().width();
        let widths = self.column_widths(ui, width);
        let font = TextStyle::Body.resolve(ui.style());
        let rows_left = ui.max_rect().left();
        let rows_top = ui.cursor().top();

        let mut area = egui::ScrollArea::vertical()
            .id_salt((id, "rows"))
            .auto_shrink([false, false])
            .max_height(height)
            .min_scrolled_height(height);
        if self.scroll_to_cursor && self.view_height > 0.0 {
            let top = self.cursor as f32 * row_height;
            let bottom = top + row_height;
            let mut offset = self.scroll_offset;
            if top < offset {
                offset = top;
            } else if bottom > offset + self.view_height {
                offset = bottom - self.view_height;
            }
            if offset != self.scroll_offset {
                area = area.vertical_scroll_offset(offset.max(0.0));
            }
        }
        if self.view_height > 0.0 {
            self.scroll_to_cursor = false;
        }

        let mut click: Option<(usize, bool, egui::Modifiers)> = None;
        let response = ui
            .scope(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                area.show_rows(ui, row_height, total, |ui, range| {
                    for index in range {
                        let entry = &self.entries[index];
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(width, row_height), Sense::click());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let is_cursor = index == self.cursor;
                        let is_marked = self.marked.contains(&entry.path);
                        let painter = ui.painter();
                        let mut foreground = entry_color(entry, colors);
                        let mut bold = false;
                        let mut underline = false;
                        if is_cursor && active {
                            painter.rect_filled(rect, 0.0, colors.cursor_bg);
                            foreground = colors.cursor_fg;
                        } else if is_marked {
                            let (background, marked_foreground, marked_bold, marked_underline) =
                                match colors.mark_style {
                                    FilesMarkStyle::Inverse => (
                                        entry_color(entry, colors),
                                        colors.background,
                                        false,
                                        false,
                                    ),
                                    FilesMarkStyle::Bold => {
                                        (colors.selected_bg, colors.selected_fg, true, false)
                                    }
                                    FilesMarkStyle::Underline => {
                                        (colors.selected_bg, colors.selected_fg, false, true)
                                    }
                                    FilesMarkStyle::BoldUnderline => {
                                        (colors.selected_bg, colors.selected_fg, true, true)
                                    }
                                    FilesMarkStyle::Color => {
                                        (colors.selected_bg, colors.selected_fg, false, false)
                                    }
                                };
                            painter.rect_filled(rect, 0.0, background);
                            foreground = marked_foreground;
                            bold = marked_bold;
                            underline = marked_underline;
                        }
                        if is_cursor && !active {
                            painter.rect_stroke(
                                rect.shrink(0.5),
                                0.0,
                                Stroke::new(1.0, colors.cursor_bg),
                                StrokeKind::Inside,
                            );
                        }
                        if is_marked && is_cursor && active {
                            painter.rect_stroke(
                                rect.shrink(1.0),
                                0.0,
                                Stroke::new(2.0, colors.marked),
                                StrokeKind::Inside,
                            );
                        }
                        if entry.hidden {
                            let alpha = if is_cursor && active || is_marked {
                                HIDDEN_ALPHA_HIGHLIGHTED
                            } else {
                                HIDDEN_ALPHA
                            };
                            foreground = foreground.gamma_multiply(alpha);
                        }
                        let name_x = rect.left() + 6.0;
                        let name_width = widths[0] - 12.0;
                        let galley = elided(
                            ui,
                            &entry.name,
                            font.clone(),
                            foreground,
                            name_width,
                            underline,
                        );
                        let name_pos = pos2(name_x, rect.center().y - galley.size().y / 2.0);
                        let clipped = painter.with_clip_rect(
                            Rect::from_min_size(
                                pos2(name_x, rect.top()),
                                vec2(name_width, row_height),
                            )
                            .intersect(painter.clip_rect()),
                        );
                        paint_text(&clipped, name_pos, galley, foreground, bold);
                        let mut x = rect.left() + widths[0];
                        if self.columns.size {
                            let text = if entry.is_parent {
                                String::new()
                            } else if entry.is_dir {
                                "<DIR>".to_string()
                            } else {
                                entry.size.map(format_size).unwrap_or_default()
                            };
                            let galley = elided(
                                ui,
                                &text,
                                font.clone(),
                                foreground,
                                widths[1] - 8.0,
                                underline,
                            );
                            let text_pos = pos2(
                                x + widths[1] - 8.0 - galley.size().x,
                                rect.center().y - galley.size().y / 2.0,
                            );
                            paint_text(painter, text_pos, galley, foreground, bold);
                            x += widths[1];
                        }
                        if self.columns.modified {
                            let text = entry.modified.map(format_time).unwrap_or_default();
                            let galley = elided(
                                ui,
                                &text,
                                font.clone(),
                                foreground,
                                widths[2] - 8.0,
                                underline,
                            );
                            let text_pos = pos2(x + 8.0, rect.center().y - galley.size().y / 2.0);
                            paint_text(painter, text_pos, galley, foreground, bold);
                            x += widths[2];
                        }
                        if self.columns.file_type {
                            let text = if entry.is_parent {
                                String::new()
                            } else {
                                entry.type_label()
                            };
                            let galley = elided(
                                ui,
                                &text,
                                font.clone(),
                                foreground,
                                widths[3] - 8.0,
                                underline,
                            );
                            let text_pos = pos2(x + 8.0, rect.center().y - galley.size().y / 2.0);
                            let clipped = painter.with_clip_rect(
                                Rect::from_min_size(
                                    pos2(x, rect.top()),
                                    vec2(widths[3], row_height),
                                )
                                .intersect(painter.clip_rect()),
                            );
                            paint_text(&clipped, text_pos, galley, foreground, bold);
                        }
                        if response.double_clicked() {
                            click = Some((index, true, egui::Modifiers::NONE));
                        } else if response.clicked() || response.secondary_clicked() {
                            click = Some((index, false, ui.input(|input| input.modifiers)));
                        }
                    }
                })
            })
            .inner;
        self.scroll_offset = response.state.clamped_offset().y;
        self.view_height = response.inner_rect.height();
        if height > 0.0 {
            let area = Rect::from_min_size(pos2(rows_left, rows_top), vec2(width, height))
                .intersect(ui.clip_rect());
            let painter = ui.painter().with_clip_rect(area);
            let mut x = rows_left;
            let mut has_column = false;
            for (index, shown) in [
                (0, true),
                (1, self.columns.size),
                (2, self.columns.modified),
                (3, self.columns.file_type),
            ] {
                if !shown {
                    continue;
                }
                if has_column {
                    painter.line_segment(
                        [pos2(x, rows_top), pos2(x, rows_top + height)],
                        Stroke::new(1.0, colors.frame),
                    );
                }
                x += widths[index];
                has_column = true;
            }
        }

        if let Some((index, double, modifiers)) = click {
            output.clicked = true;
            if modifiers.command
                && let Some(entry) = self.entries.get(index)
                && !entry.is_parent
            {
                let path = entry.path.clone();
                if !self.marked.remove(&path) {
                    self.marked.insert(path);
                }
            }
            self.cursor = index;
            if double {
                output.activate = true;
            }
        }
    }

    fn footer(&mut self, ui: &mut Ui, id: &str, colors: &PaneColors) {
        let height = ui.text_style_height(&TextStyle::Body) + 8.0;
        let width = ui.max_rect().width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 0.0, colors.header_bg);
        painter.line_segment(
            [
                pos2(rect.left(), rect.top()),
                pos2(rect.right(), rect.top()),
            ],
            Stroke::new(1.0, colors.frame),
        );
        let font = TextStyle::Body.resolve(ui.style());
        let (text, color) = match &self.error {
            Some(error) => (error.clone(), ui.visuals().error_fg_color),
            None => (self.status_text(), colors.header),
        };
        let status = elided(ui, &text, font, color, rect.width() * 0.6 - 12.0, false);
        let status_width = status.size().x;
        painter.galley(
            pos2(
                rect.right() - 6.0 - status_width,
                rect.center().y - status.size().y / 2.0,
            ),
            status,
            color,
        );
        let path = self.display_path();
        let path = elided(
            ui,
            &path,
            TextStyle::Body.resolve(ui.style()),
            colors.header,
            (rect.width() - status_width - 24.0).max(1.0),
            false,
        );
        painter.galley(
            pos2(rect.left() + 6.0, rect.center().y - path.size().y / 2.0),
            path,
            colors.header,
        );
        let _ = id;
    }
}

pub(super) fn pretty_path(path: &Path) -> String {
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

fn entry_color(entry: &Entry, colors: &PaneColors) -> Color32 {
    if entry.is_parent || entry.is_dir {
        colors.dir
    } else if entry.is_symlink {
        colors.link
    } else if entry.executable {
        colors.exec
    } else {
        colors.file
    }
}

fn text_left_for_right_aligned(cell: Rect) -> f32 {
    cell.right() - 8.0
}

fn paint_text(
    painter: &egui::Painter,
    pos: egui::Pos2,
    galley: std::sync::Arc<Galley>,
    color: Color32,
    bold: bool,
) {
    painter.galley(pos, galley.clone(), color);
    if bold {
        painter.galley(pos + vec2(0.75, 0.0), galley, color);
    }
}

fn elided(
    ui: &Ui,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
    underline: bool,
) -> std::sync::Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    if underline {
        for section in &mut job.sections {
            section.format.underline = Stroke::new(1.0, color);
        }
    }
    job.wrap = TextWrapping {
        max_width: max_width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn pane(path: &Path) -> Pane {
        Pane::new(
            path.to_path_buf(),
            Columns::default(),
            SortMode::Type,
            false,
            false,
        )
    }

    fn names(pane: &Pane) -> Vec<String> {
        pane.entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }

    fn selected_names(pane: &Pane) -> Vec<String> {
        pane.entries
            .iter()
            .filter(|entry| pane.marked.contains(&entry.path))
            .map(|entry| entry.name.clone())
            .collect()
    }

    #[test]
    fn lists_sorted_with_parent_first() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("dir_b")).unwrap();
        fs::create_dir(dir.path().join("dir_a")).unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        let pane = pane(dir.path());
        assert_eq!(names(&pane), ["..", "dir_a", "dir_b", "a.txt"]);
    }

    #[test]
    fn enter_dir_and_go_up_keeps_cursor() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/a.txt"), "a").unwrap();
        let mut pane = pane(dir.path());
        pane.select_name("sub");
        assert!(matches!(pane.enter(), EnterResult::Navigated));
        assert_eq!(pane.path, dir.path().join("sub"));
        assert!(pane.go_up());
        assert_eq!(pane.cursor_entry().unwrap().name, "sub");
    }

    #[test]
    fn enter_on_file_reports_it() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        let mut pane = pane(dir.path());
        pane.select_name("a.txt");
        assert_eq!(
            pane.enter(),
            EnterResult::OpenFile(dir.path().join("a.txt"))
        );
    }

    #[test]
    fn marks_and_selection() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        let mut pane = pane(dir.path());
        pane.select_name("a.txt");
        pane.toggle_mark();
        assert_eq!(pane.selection(), vec![dir.path().join("a.txt")]);
        pane.select_name("b.txt");
        pane.mark_all();
        assert_eq!(pane.selection().len(), 2);
        pane.unmark_all();
        assert_eq!(pane.selection(), vec![dir.path().join("b.txt")]);
    }

    #[test]
    fn masks_mark_unmark_and_invert_the_visible_entries() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        fs::write(dir.path().join("c.rs"), "c").unwrap();
        fs::create_dir(dir.path().join("docs")).unwrap();
        let mut pane = pane(dir.path());
        assert_eq!(pane.mark_matching("*.txt", true, true), 2);
        assert_eq!(selected_names(&pane), ["a.txt", "b.txt"]);
        assert_eq!(pane.mark_matching("b.*", true, false), 1);
        assert_eq!(selected_names(&pane), ["a.txt"]);
        pane.invert_marks();
        assert_eq!(selected_names(&pane), ["docs", "b.txt", "c.rs"]);
        assert_eq!(pane.restore_marks(), Some(1));
        assert_eq!(selected_names(&pane), ["a.txt"]);
        assert_eq!(pane.mark_matching("docs", false, true), 1);
        assert_eq!(selected_names(&pane), ["docs", "a.txt"]);
        assert_eq!(pane.mark_matching("docs", true, false), 0);
    }

    #[test]
    fn slash_restores_each_previous_selection_in_turn() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        let mut pane = pane(dir.path());
        pane.mark_matching("a.txt", true, true);
        pane.mark_matching("b.txt", true, true);
        assert_eq!(selected_names(&pane), ["a.txt", "b.txt"]);
        assert_eq!(pane.restore_marks(), Some(1));
        assert_eq!(selected_names(&pane), ["a.txt"]);
        assert_eq!(pane.restore_marks(), Some(0));
        assert_eq!(selected_names(&pane), Vec::<String>::new());
    }

    #[test]
    fn cursor_movement_clamps() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        let mut pane = pane(dir.path());
        pane.move_cursor(-10);
        assert_eq!(pane.cursor, 0);
        pane.move_cursor(100);
        assert_eq!(pane.cursor, pane.entries.len() - 1);
    }

    #[test]
    fn sort_toggle_keeps_cursor_entry() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        let mut pane = pane(dir.path());
        pane.select_name("b.txt");
        pane.set_sort(SortMode::Name);
        assert_eq!(pane.cursor_entry().unwrap().name, "b.txt");
    }

    #[test]
    fn hidden_toggle_and_refresh() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        fs::write(dir.path().join(".hidden"), "h").unwrap();
        let mut pane = pane(dir.path());
        assert!(!names(&pane).contains(&".hidden".to_string()));
        pane.set_show_hidden(true);
        assert!(names(&pane).contains(&".hidden".to_string()));
    }

    #[test]
    fn refresh_after_dir_removed_goes_to_ancestor() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        fs::create_dir(&gone).unwrap();
        let mut pane = pane(&gone);
        fs::remove_dir(&gone).unwrap();
        pane.refresh();
        assert_eq!(pane.path, dir.path());
    }

    #[test]
    fn an_archive_opens_as_directories_and_exits_to_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("pack.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("folder/hello.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, b"hello").unwrap();
            zip.finish().unwrap();
        }
        let mut pane = pane(dir.path());
        assert!(pane.select_name("pack.zip"));
        assert_eq!(pane.enter(), EnterResult::Navigated);
        assert!(pane.archive.is_some());
        assert_eq!(
            pane.display_path(),
            format!("{}/pack.zip", dir.path().display())
        );
        assert!(pane.select_name("folder"));
        assert_eq!(pane.enter(), EnterResult::Navigated);
        assert!(pane.select_name("hello.txt"));
        assert_eq!(pane.enter(), EnterResult::Nothing);
        assert!(pane.go_up());
        assert!(pane.go_up());
        assert!(pane.archive.is_none());
        assert_eq!(pane.path, dir.path());
    }
}
