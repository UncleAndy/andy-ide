//! Project model, configuration, sessions and filesystem observation for andy-ide.
//!
//! This crate is UI-agnostic: it must never depend on `egui` or `eframe`.

pub mod config;
pub mod fs;
pub mod launch;
pub mod lock;
pub mod project;
pub mod quickopen;
pub mod session;
pub mod tabs;
pub mod watch;
pub mod workspace;

pub use config::{
    Config, DEFAULT_EDITOR_FONT_SIZE, DEFAULT_HEADER_HEIGHT, DEFAULT_INNER_TABS_HEIGHT,
    DEFAULT_TABS_HEIGHT, EDITOR_FONT_SIZE_MAX, EDITOR_FONT_SIZE_MIN, EditorFont, EditorTheme,
    FilesMarkStyle, FilesTheme, HEADER_HEIGHT_MAX, HEADER_HEIGHT_MIN, INNER_TABS_HEIGHT_MAX,
    INNER_TABS_HEIGHT_MIN, ServerSetting, TABS_HEIGHT_MAX, TABS_HEIGHT_MIN, Theme, ThemePalette,
};
pub use launch::{Answer, How as LaunchKind, decide as decide_launch, house};
pub use lock::{Locked, ProjectLock};
pub use project::{Entry, EntryKind, Project, TreeOptions};
pub use quickopen::{FileIndex, FileIndexCache, SearchHit};
pub use session::{RECENT_LIMIT, Recent, Session, TabState};
pub use tabs::{TabItem, Tabs};
pub use watch::{
    ExternalChange, FsEvent, ProjectWatcher, decide_external_change, watch_created_directory,
    watch_extra_file, watch_project,
};
pub use workspace::{ContextSpan, GitRepositoryState, WORKSPACE_DIR, Workspace, WorkspaceState};

/// Version of the crate, taken from its manifest.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_not_empty() {
        assert!(!super::version().is_empty());
    }
}
