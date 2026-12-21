//! The folder dialog: a project opened by picking a directory inside the window.
//!
//! The desktop has a dialog of its own, and it is not the one drawn here. Through the portal it
//! never appeared on this desk — the button did nothing at all — and a button that does nothing is
//! worse than a dialog that belongs to the window. This one is drawn by egui like every other
//! question the editor asks: it lists the directories of one folder, it walks by rows, and it says
//! what it is looking at.

use std::path::{Path, PathBuf};

use crate::state::{AppState, display_name};
use shadcn_egui::components::button::{Button, ButtonSize, ButtonVariant};
use shadcn_egui::components::dialog::Dialog;

fn folder_button(ui: &mut egui::Ui, text: &str, variant: ButtonVariant) -> bool {
    ui.add(Button::new(text).variant(variant).size(ButtonSize::Xs))
        .clicked()
}

/// What a folder is being chosen for: a project to open, or a repository to add to the Git
/// panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderPurpose {
    #[default]
    OpenProject,
    AddRepository,
}

/// What the dialog shows: the directory in front, and the directories inside it.
#[derive(Debug, Default)]
pub struct FolderDialog {
    /// Whether the dialog is on screen.
    pub open: bool,
    /// What the chosen folder is for.
    pub purpose: FolderPurpose,
    /// The directory being looked at. `None` before it has ever been opened.
    pub current: Option<PathBuf>,
    /// The directories inside it, in name order.
    pub entries: Vec<PathBuf>,
    /// Why the listing is empty, when it is empty for a reason worth saying.
    pub trouble: Option<String>,
}

impl FolderDialog {
    /// Opens the dialog at a directory: the one given, or the home of the person.
    pub fn open_at(&mut self, start: Option<&Path>) {
        self.open = true;
        self.purpose = FolderPurpose::OpenProject;
        let at = start
            .filter(|path| path.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        self.current = at;
        self.read();
    }

    /// Opens the dialog to pick a repository for the Git panel, at `start`.
    pub fn open_repository_at(&mut self, start: Option<&Path>) {
        self.open_at(start);
        self.purpose = FolderPurpose::AddRepository;
    }

    /// Looks into another directory.
    pub fn descend(&mut self, into: PathBuf) {
        self.current = Some(into);
        self.read();
    }

    /// Goes one directory up, as far as the root.
    pub fn up(&mut self) {
        if let Some(parent) = self.current.as_ref().and_then(|path| path.parent()) {
            let parent = parent.to_path_buf();
            self.descend(parent);
        }
    }

    /// Reads the directories of the one in front, and says why if it cannot.
    fn read(&mut self) {
        self.entries.clear();
        self.trouble = None;
        let Some(current) = self.current.clone() else {
            self.trouble = Some("nowhere to look".to_owned());
            return;
        };
        let listing = match std::fs::read_dir(&current) {
            Ok(listing) => listing,
            Err(error) => {
                self.trouble = Some(format!("{}: {error}", current.display()));
                return;
            }
        };
        for entry in listing.flatten() {
            // Only directories are offered: this dialog opens a project, and a project is a folder.
            // What is hidden is left out as well, the way the tree leaves it out.
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                self.entries.push(entry.path());
            }
        }
        self.entries.sort();
        if self.entries.is_empty() {
            self.trouble = Some(format!("no folders in {}", display_name(&current)));
        }
    }
}

/// One row of the folder list: the whole width of the dialog is the row, and the row under the
/// pointer is marked, so a folder is picked by its line rather than by its letters.
fn folder_row(ui: &mut egui::Ui, text: &str, tip: Option<String>) -> bool {
    let height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let room = rect.shrink2(egui::vec2(6.0, 0.0));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(room)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            // Not selectable: a label that takes the pointer for text selection would swallow the
            // click the row is for.
            ui.add(egui::Label::new(text).selectable(false));
        },
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let response = match tip {
        Some(tip) => response.on_hover_text(tip),
        None => response,
    };
    response.clicked()
}

/// Draws the dialog, if it is open; a choice is left for the frame that holds the panels.
pub fn show(ctx: &egui::Context, state: &mut AppState) {
    if !state.folder.open {
        return;
    }
    let mut asked: Option<PathBuf> = None;
    let mut close = false;
    let mut open = true;
    let (title, confirm) = match state.folder.purpose {
        FolderPurpose::OpenProject => ("Open a project", "Open this folder"),
        FolderPurpose::AddRepository => ("Add repository", "Add this repository"),
    };
    Dialog::new("andy-ide-folder", title)
        .width(520.0)
        .show(ctx, &mut open, |ui| {
            match state.folder.current.as_ref() {
                Some(current) => {
                    ui.label(current.display().to_string());
                }
                None => {
                    ui.weak("nowhere to look");
                }
            }
            ui.separator();
            let mut into = None;
            let mut up = false;
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if state
                        .folder
                        .current
                        .as_ref()
                        .is_some_and(|path| path.parent().is_some())
                        && folder_row(ui, "..", None)
                    {
                        up = true;
                    }
                    for entry in &state.folder.entries {
                        // A single click walks into a directory: a folder has nothing to say for
                        // itself, and asking for a second click would ask for nothing.
                        let tip = entry.display().to_string();
                        if folder_row(ui, &format!("{}/", display_name(entry)), Some(tip)) {
                            into = Some(entry.clone());
                        }
                    }
                    if let Some(trouble) = &state.folder.trouble {
                        ui.weak(trouble.clone());
                    }
                });
            if up {
                state.folder.up();
            }
            if let Some(into) = into {
                state.folder.descend(into);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if folder_button(ui, confirm, ButtonVariant::Default) {
                    asked = state.folder.current.clone();
                }
                if folder_button(ui, "Cancel", ButtonVariant::Ghost) {
                    close = true;
                }
            });
        });
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) || !open {
        close = true;
    }
    if let Some(path) = asked {
        state.folder.open = false;
        match state.folder.purpose {
            FolderPurpose::OpenProject => {
                // Opening it is the same errand as a choice from the list of recent projects: the
                // frame that holds the panels is the one that does it.
                state.switch_asked = Some(path);
            }
            FolderPurpose::AddRepository => {
                if let Err(error) = state.git.add_repository(path) {
                    state.git.error = Some(error);
                }
            }
        }
    }
    if close {
        state.folder.open = false;
        state.status = "no project chosen".to_owned();
    }
}
