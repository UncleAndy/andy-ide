//! Application state that is not the dock layout.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use ide_agents::Usage;
use ide_core::lock::{Locked, ProjectLock};
use ide_core::{
    Config, ContextSpan, ExternalChange, FileIndex, FileIndexCache, FsEvent, Project,
    ProjectWatcher, Recent, Tabs, TreeOptions, Workspace, WorkspaceState, decide_external_change,
    watch_created_directory, watch_project,
};

use crate::editor::EditorBuffer;
use crate::ui::Tab;

/// The question a navigation command asks the server.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Navigation {
    Definition,
    References,
    Implementations,
    IncomingCalls,
}

/// Font size that maps to zoom factor 1.0: the configured size scales the whole
/// interface, so there is one number to remember instead of two.
pub const DEFAULT_FONT_SIZE: f32 = 14.0;

/// Limits of the interface zoom, the same egui puts on its own keyboard zoom.
pub const MIN_ZOOM: f32 = 0.2;
pub const MAX_ZOOM: f32 = 5.0;

/// How quiet the zoom keys have to be before the size is written to the config.
/// Holding `Ctrl`+`+` changes the factor every frame, and writing the file that
/// often would be a write storm for a value nobody reads mid-frame.
pub const ZOOM_SAVE_DELAY: f64 = 0.4;

/// Something the interface asked for, applied after the frame is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Open (or focus) a file, path relative to the project root.
    OpenFile(PathBuf),
    /// Open a file at a line and character (both 0-based), for diagnostics and
    /// navigation. A diagnostic has no column of its own, so it passes 0.
    OpenFileAt(PathBuf, u32, u32),
    /// Close the tab at this index, asking first when it has unsaved changes.
    CloseTab(usize),
    /// Close the tab at this index whatever it holds.
    ForceCloseTab(usize),
    /// Save the tab at this index and close it.
    SaveAndCloseTab(usize),
    /// Take the text from disk for a file that changed behind the editor.
    ReloadExternal(PathBuf),
    /// Keep the edits and forget the change on disk.
    KeepMine(PathBuf),
    /// Save every buffer that has changes.
    SaveAll,
    /// Leave without saving anything else.
    Quit,
    /// Take a project out of the list of recent projects.
    ForgetProject(PathBuf),
    /// Take this path out of the project: a file, or a folder and everything in it.
    DeletePath(PathBuf),
    /// Go away, do nothing.
    CancelPrompt,
}

/// A question the editor has to ask before it can continue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// The file changed on disk while the buffer had edits of its own.
    ExternalChange { path: PathBuf },
    /// The tab has unsaved edits.
    CloseTab { index: usize },
    /// The window is closing and something is unsaved.
    Quit,
    /// A project is about to be taken out of the list of recent projects.
    ForgetProject { path: PathBuf },
    /// A file or a folder is about to be taken out of the project for good.
    DeletePath { path: PathBuf, dir: bool },
}

/// What a name is being written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamingKind {
    /// A new file inside a folder.
    File,
    /// A new folder inside a folder.
    Folder,
    /// A new name for what already stands at the path.
    Rename,
}

/// A name being written in the dialog: a new file, a new folder, or a rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    pub kind: NamingKind,
    /// What the name is written for: the folder a new thing goes into, or the thing being renamed.
    pub at: PathBuf,
    /// The name being written.
    pub text: String,
    /// Whether the field has taken the keyboard yet.
    pub(crate) focus: bool,
}

/// What the window does about a language server that died.
///
/// A server is brought back on its own, but not as fast as the window repaints: the wait grows with
/// each death in a row, and after a few the window stops trying and says so. A person's own question
/// still starts a server — a person is not a loop.
#[derive(Debug, Default)]
pub struct Recovery {
    /// Deaths in a row, with no answer between them.
    attempts: u32,
    /// When the next restart is due, if one is.
    at: Option<Instant>,
}

/// What the window does next about a server that died.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryNext {
    /// It comes back after this wait.
    After(Duration),
    /// The window has stopped bringing it back on its own.
    GiveUp,
}

impl Recovery {
    /// Deaths in a row before the window stops bringing the server back by itself.
    pub const LIMIT: u32 = 3;

    /// The server died: says how long the window waits before bringing it back, or that it gives up.
    pub fn died(&mut self, now: Instant) -> RecoveryNext {
        self.attempts += 1;
        if self.attempts > Self::LIMIT {
            self.at = None;
            return RecoveryNext::GiveUp;
        }
        // Half a second, a second, two: a server that dies on start is not started again at the speed
        // of the display.
        let wait = Duration::from_millis(500 * (1 << (self.attempts - 1)));
        self.at = Some(now + wait);
        RecoveryNext::After(wait)
    }

    /// The server answered: whatever died before it was not a loop.
    pub fn ready(&mut self) {
        self.attempts = 0;
        self.at = None;
    }

    /// Whether a restart is due, and forgets it: the caller starts the server or gives up on it.
    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.at.is_some_and(|at| now >= at) {
            self.at = None;
            return true;
        }
        false
    }

    /// Whether the window is waiting to bring the server back.
    pub fn waiting(&self) -> bool {
        self.at.is_some()
    }

    /// How many times in a row the server has died: what the giving up is counted against.
    ///
    /// Read by the checks: the window itself only needs the count to decide, not to say.
    #[cfg(test)]
    pub fn attempts(&self) -> u32 {
        self.attempts
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::{Recovery, RecoveryNext};
    use std::time::{Duration, Instant};

    #[test]
    fn a_server_that_keeps_dying_is_brought_back_with_a_growing_wait() {
        // A server that dies on start would otherwise be started again at the speed of the display:
        // each death in a row buys a longer wait, and the fourth ends the trying.
        let mut recovery = Recovery::default();
        let now = Instant::now();
        assert_eq!(
            recovery.died(now),
            RecoveryNext::After(Duration::from_millis(500))
        );
        assert!(recovery.waiting());
        assert_eq!(
            recovery.died(now),
            RecoveryNext::After(Duration::from_millis(1000))
        );
        assert_eq!(
            recovery.died(now),
            RecoveryNext::After(Duration::from_millis(2000))
        );
        assert_eq!(recovery.died(now), RecoveryNext::GiveUp);
        assert!(
            !recovery.waiting(),
            "the window is still waiting after it gave up"
        );
    }

    #[test]
    fn the_restart_is_due_once_and_then_it_is_the_callers() {
        let mut recovery = Recovery::default();
        let now = Instant::now();
        let RecoveryNext::After(wait) = recovery.died(now) else {
            panic!("the first death does not wait");
        };
        assert!(!recovery.take_due(now), "the wait is not over yet");
        assert!(recovery.take_due(now + wait), "the restart was never due");
        assert!(
            !recovery.take_due(now + wait),
            "the same restart is offered twice"
        );
    }

    #[test]
    fn a_server_that_answers_ends_the_count() {
        // A server that ran for a while and then died is not a loop: the next death starts again from
        // half a second rather than from the end of the budget.
        let mut recovery = Recovery::default();
        let now = Instant::now();
        recovery.died(now);
        recovery.died(now);
        recovery.ready();
        assert_eq!(
            recovery.died(now),
            RecoveryNext::After(Duration::from_millis(500))
        );
    }
}

/// Which directories the project tree shows open, and how it is shown.
#[derive(Debug, Default)]
pub struct TreeState {
    pub expanded: BTreeSet<PathBuf>,
    pub show_hidden: bool,
}

impl TreeState {
    fn options(&self) -> TreeOptions {
        TreeOptions {
            show_hidden: self.show_hidden,
        }
    }
}

/// Everything except the dock layout.
/// The blame of one file, kept until it is asked to go or the file changes.
#[derive(Clone, Debug)]
pub struct BlameView {
    /// The file the lines belong to.
    pub path: PathBuf,
    /// One entry per line, in file order.
    pub lines: Vec<ide_git::BlameLine>,
}

/// What a line says while the thing it names is still coming up.
///
/// One word for two places: the status bar draws moving dots after such a line, and `warming` decides by it
/// whether a language server is still on its way. Kept here, where the line is written, so the two cannot drift.
pub const PROCESSING: &str = " processing";

pub struct AppState {
    /// The list of every command, opened by `Ctrl+Shift+P`.
    pub palette: crate::ui::palette::Palette,
    /// Whether the window's fonts have been handed to egui yet.
    ///
    /// They are set once, from the first frame: the fonts egui brings carry no `↳` and none of
    /// the arrows an editor wants, and the window puts DejaVu Sans behind them (see
    /// [`crate::ui::fonts_with_fallback`]).
    pub(crate) fonts_set: bool,
    /// The named palette last installed on the egui context, so a change of
    /// `config.palette` re-applies the shadcn theme once.
    pub(crate) theme_palette: Option<ide_core::ThemePalette>,
    pub config: Config,
    pub recent: Recent,
    pub project: Option<Project>,
    /// The lock this window holds on the project in front, and the project it belongs to.
    ///
    /// One project, one window: taken when a project is opened, released when the window moves to
    /// another one or ends. See [`ide_core::lock`].
    lock: Option<(PathBuf, ProjectLock)>,
    /// The lock a launch took before the window existed, waiting for the project it belongs to.
    reserve: Option<(PathBuf, ProjectLock)>,
    pub tree: TreeState,
    pub tabs: Tabs,
    /// Open documents, keyed by the tab's buffer id.
    pub buffers: HashMap<usize, EditorBuffer>,
    pub index: Option<FileIndex>,
    /// Text shown in the status bar.
    pub status: String,
    /// Requests collected while drawing, applied afterwards.
    pub pending: Vec<Action>,
    /// Set when the window has been asked for full screen.
    ///
    /// The frame turns one ask into one viewport command and clears it. Which way the toggle goes is
    /// read from the window itself: whether it stands in full screen is the window's to know, and the
    /// state that holds the text and the panels has no business guessing it.
    pub fullscreen_asked: bool,
    /// The list of words the server offers for the word under the caret.
    pub completion: crate::ui::completion::Completion,
    /// The parameters of the call being written, and whether it is worth asking about them.
    pub signature: crate::ui::signature::Help,
    /// The dock layout as it will be written back to `.andy-ide`.
    layout: Option<String>,
    /// Where each panel stands: the panels it shares a leaf with, as of the last frame.
    ///
    /// Written down every frame rather than at the moment a panel is closed: the cross on a tab is
    /// answered by the dock itself, which removes the tab before the window can read the leaf it
    /// stood in. A panel that comes back goes beside the panels it stood with, which is the thing a
    /// person arranged — the place its kind starts at is only the answer when that leaf is gone.
    pub company: Vec<(Tab, Vec<Tab>)>,
    /// The panels the person has put away, in the order they were put away. What is not here is
    /// on screen: a panel that is written down is a panel the dock does not hold.
    pub hidden: Vec<Tab>,
    /// The folder dialog: a project opened by picking a directory inside the window.
    pub folder: crate::ui::folder::FolderDialog,
    /// The settings dialog: what the window does, in sections.
    pub settings: crate::ui::settings::Settings,
    /// The name being written, when the tree asked for one.
    pub naming: Option<Naming>,
    /// A file was opened from another panel, and the editor is wanted in front: a file opened
    /// while the terminal stood in the centre is a file the person cannot see.
    pub editor_asked: bool,
    /// The terminal was asked for by another panel (Files' F1), so the terminal panel
    /// must come to the front after the dock has been drawn.
    pub terminal_asked: bool,
    /// A project the person asked to open from the `Project` menu.
    ///
    /// The menu knows the state, and a move to another project also rearranges the window: the
    /// panels, their places and the agent are the window's, not the state's. The request is left
    /// here for the frame that draws the menu, which holds both.
    pub switch_asked: Option<PathBuf>,
    /// A question waiting for an answer; the interface draws it as a modal.
    pub prompt: Option<Prompt>,
    /// Set when the user chose to leave; the next frame closes the window.
    pub quit_requested: bool,
    /// The user answered the quit question: the window may go, and a close that
    /// comes back as a request again must not be cancelled a second time.
    pub quit_decided: bool,
    /// Whether the Markdown preview sits beside the source.
    pub preview_open: bool,
    /// The quick-open field.
    pub quick_open: crate::ui::quick_open::QuickOpen,
    /// Where a symbol is used, once the server has answered.
    pub results: crate::ui::results::Results,
    /// The project-symbol search (`Ctrl+Shift+F12`).
    pub symbols: crate::ui::symbols::SymbolSearch,
    pub hover: crate::ui::hover::Hover,
    /// Whether the hints that follow the pointer are on: the switch lives in the
    /// View menu, and with it off the pointer is not watched at all.
    pub hints: bool,
    /// Whether the last look at the hover path found no language server: a symbol entered then was written
    /// off as unanswerable, and the mark is taken back when the server appears.
    hover_was_held: bool,
    /// Whether the editor tab was drawn this frame: the hint belongs to the text under
    /// the pointer, and there is no such text while the panel is off screen.
    pub(crate) editor_drawn: bool,
    /// The blame of the active file, once asked for (`Ctrl+Shift+B`).
    pub blame: Option<BlameView>,
    pub rename: crate::ui::rename::Rename,
    /// The fixes a server offered at the caret, waiting for a choice.
    pub fixes: crate::ui::fix::FixList,
    /// The terminal tab: a shell on a pseudo-terminal.
    pub terminal: crate::ui::terminal::Terminal,
    /// The two-pane file manager panel.
    pub files: crate::ui::files::Files,
    /// The repository behind the project, and what it last said.
    pub git: crate::git::GitState,
    /// The conversation with an agent, and the worker that owns it.
    pub agent: crate::agent::AgentState,
    /// The MCP server the agent talks to: a streamable HTTP endpoint on the docker
    /// bridge, answering in this window's own frame. None until a real launch starts it.
    pub mcp: Option<crate::mcp::McpServer>,
    /// The language server of the project, once one has been needed.
    pub lsp: Option<crate::lsp::LanguageService>,
    /// Server name for the status bar, or why there is none.
    pub lsp_status: String,
    /// The input time of the last autosave, so the setting is a period and not a count of frames.
    last_autosave: f64,
    /// Servers as the settings describe them, by name: a running service borrows its configuration
    /// for as long as it lives, so an override has to outlive the frame that made it.
    configured_servers:
        std::collections::HashMap<String, (String, Vec<String>, &'static ide_lsp::ServerConfig)>,
    /// What the window does about a server that died.
    pub recovery: Recovery,
    /// The caret whose uses were last asked for, and when it got there.
    highlight_key: Option<(PathBuf, usize)>,
    highlight_asked: Option<(PathBuf, usize)>,
    /// The length of the text and the word under the caret when the highlights were last asked for.
    ///
    /// The line and the column are not enough to recognise an answer about the place now: Andy's report
    /// — "набираю `pro`, выбираю `project`, удаляю, набираю `pro` снова, и `pro` с параметром `project`
    /// помечаются как одинаковые" — was a text that changed between question and answer, so the old
    /// columns pointed into the new text and one symbol's places were painted over another's.
    pub(crate) highlight_asked_word: Option<(usize, String)>,
    highlight_since: f64,
    /// A question about this caret came back without an answer, and when it was noticed. The
    /// question is put again, but only after a pause: a retry that follows the failure as fast
    /// as the frames come turns one slow answer into a flood of requests, and a server that is
    /// already behind answers none of them — the uses stay unmarked for as long as it is asked.
    highlight_failed: bool,
    highlight_failed_at: Option<f64>,
    /// The file whose diagnostic lines were last probed for fixes.
    ///
    /// The probe runs only while a server is already up: the lightbulb is decoration, and a
    /// server is not started for decoration alone — the same rule as the highlights.
    fix_path: Option<PathBuf>,
    /// The diagnostic positions of the file in front, and which of them have
    /// been asked about and answered. The lightbulb stands on every line with
    /// an answer that carried a fix, whether or not the caret is there.
    fix_positions: Vec<(u32, u32)>,
    fix_asked: BTreeSet<(u32, u32)>,
    fix_answered: BTreeSet<(u32, u32)>,
    /// How many times a probe came back empty for a position: while the server
    /// is still loading its index an empty answer is not "no fix here", so it
    /// is asked again a moment later, up to a few times.
    fix_empty: BTreeMap<(u32, u32), u8>,
    fix_since: f64,
    fix_sent_at: f64,
    /// The diagnostic positions of the file in front that have a fix, as
    /// character offsets in the text. An offset keeps its place when lines
    /// shift: a bulb follows the code it belongs to. The fixes themselves are
    /// asked for again on a click, so an edit can never apply an old range.
    pub(crate) fix_bulbs: BTreeSet<usize>,
    /// The fixes the probe already got for a bulb, so a click opens the list
    /// at once instead of making another round trip to the server. Cleared on
    /// any text change: those edits were measured in the old text.
    fix_cache: BTreeMap<usize, Vec<crate::lsp::Fix>>,
    /// The text the offsets above were measured in, to move them when the text
    /// changes before the server has had time to publish new diagnostics.
    fix_text: String,
    /// The last text sent to the server per open file: repeating a `didChange`
    /// with the same text keeps resetting its diagnostics, so they never came
    /// back after a fix.
    sent_texts: HashMap<PathBuf, String>,
    /// When the parameters of the call were last asked about, so that an empty answer is not
    /// followed by the same question in the very next frame.
    signature_asked_at: Option<f64>,
    /// When the zoom last changed, in input time, and the size last written.
    zoom_changed_at: f64,
    saved_font_size: f32,
    /// When documents were last sent to the server, in input time.
    pub last_sync: f64,
    /// Diagnostics per file, as the problems panel shows them.
    pub diagnostics: std::collections::BTreeMap<PathBuf, Vec<crate::lsp::DiagnosticLine>>,
    /// Layout cache of the Markdown preview.
    /// The find-and-replace bar of the editor.
    pub search: crate::ui::search::Search,
    pub preview: crate::ui::preview::Preview,
    pub commonmark: egui_commonmark::CommonMarkCache,
    /// Keeps the watch alive; dropping it stops the events.
    watcher: Option<ProjectWatcher>,
    fs_events: Option<Receiver<FsEvent>>,
    /// The watch being built on a worker thread for `root`, if one is.
    watch_job: Option<(
        PathBuf,
        Receiver<std::result::Result<ProjectWatcher, String>>,
    )>,
    next_buffer_id: usize,
    pub(crate) config_dir: PathBuf,
    /// `.andy-ide` of the open project, when it could be created.
    workspace: Option<Workspace>,
    /// Background file walk, so startup is not blocked by it.
    index_job: Option<Receiver<anyhow::Result<(usize, FileIndex)>>>,
    /// What was last written to `workspace.json`.
    last_state: Option<WorkspaceState>,
    last_write: f64,
}

/// The first and last positions of the item or statement beginning on `line`:
/// doc comments and attributes just above belong to it, and brackets keep the
/// range going until they close. Used for removing a definition from the text.
fn item_span(buffer: &EditorBuffer, line: u32) -> Option<(u32, lsp_types::Position)> {
    let start = line as usize;
    if start >= buffer.line_count() {
        return None;
    }
    let mut first = start;
    while first > 0 {
        let previous = buffer.line_text(first - 1).trim();
        if previous.starts_with("///") || previous.starts_with("//!") || previous.starts_with("#[")
        {
            first -= 1;
        } else {
            break;
        }
    }
    let mut depth: i32 = 0;
    let mut end = start + 1;
    for at in start..buffer.line_count() {
        let text = buffer.line_text(at);
        let mut in_string = false;
        let mut escaped = false;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            if ch == '/' && chars.peek() == Some(&'/') {
                break;
            }
            match ch {
                '"' => in_string = true,
                '{' | '(' | '[' => depth += 1,
                '}' | ')' | ']' => depth -= 1,
                _ => {}
            }
        }
        if depth <= 0 {
            end = at + 1;
            break;
        }
    }
    let line_count = buffer.line_count();
    let end_position = if end < line_count {
        lsp_types::Position::new(end as u32, 0)
    } else {
        let last = line_count.saturating_sub(1);
        let length = buffer.line_text(last).chars().count() as u32;
        lsp_types::Position::new(last as u32, length)
    };
    Some((first as u32, end_position))
}

/// A fix that deletes the span `start_line`..`end`.
fn removal_fix(
    path: &Path,
    title: &str,
    start_line: u32,
    end: lsp_types::Position,
) -> crate::lsp::Fix {
    crate::lsp::Fix {
        title: title.to_owned(),
        edits: vec![(
            path.to_path_buf(),
            vec![lsp_types::TextEdit {
                range: lsp_types::Range {
                    start: lsp_types::Position::new(start_line, 0),
                    end,
                },
                new_text: String::new(),
            }],
        )],
    }
}

impl AppState {
    /// Same as [`AppState::new`] but with an explicit configuration directory,
    /// which keeps tests away from the real `~/.config`.
    /// A window from a configuration directory, with no launch behind it.
    ///
    /// This is the door the checks use. A real launch decides what to open and brings the lock of
    /// that decision: [`Self::with_config_dir_and_lock`].
    #[cfg(test)]
    pub fn with_config_dir(
        config_dir: PathBuf,
        project: Option<PathBuf>,
        file: Option<PathBuf>,
    ) -> Self {
        Self::with_config_dir_and_lock(config_dir, project, file, None)
    }

    /// Same, with the lock the launch took before the window existed.
    pub fn with_config_dir_and_lock(
        config_dir: PathBuf,
        project: Option<PathBuf>,
        file: Option<PathBuf>,
        lock: Option<ProjectLock>,
    ) -> Self {
        // The lock belongs to the project the launch decided on; the first project opened is that
        // project, so it is kept for it and not taken a second time.
        let reserve = match (lock, project.as_ref()) {
            (Some(lock), Some(path)) => Some((path.clone(), lock)),
            _ => None,
        };
        let config = Config::load_or_default(&config_dir.join("config.toml"));
        let recent = Recent::load(&config_dir.join("recent.json"));
        let saved_font_size = config.font_size;

        let mut state = Self {
            tree: TreeState {
                show_hidden: config.show_hidden,
                ..TreeState::default()
            },
            config,
            palette: crate::ui::palette::Palette::default(),
            fonts_set: false,
            theme_palette: None,
            fullscreen_asked: false,
            completion: crate::ui::completion::Completion::new(),
            signature: crate::ui::signature::Help::new(),
            recent,
            project: None,
            lock: None,
            reserve,
            tabs: Tabs::new(),
            buffers: HashMap::new(),
            index: None,
            status: String::new(),
            pending: Vec::new(),
            layout: None,
            hidden: Vec::new(),
            company: Vec::new(),
            prompt: None,
            quit_requested: false,
            quit_decided: false,
            preview_open: false,
            quick_open: crate::ui::quick_open::QuickOpen::new(),
            results: crate::ui::results::Results::new(),
            symbols: crate::ui::symbols::SymbolSearch::new(),
            hover: crate::ui::hover::Hover::new(),
            hints: true,
            hover_was_held: false,
            editor_drawn: false,
            blame: None,
            rename: crate::ui::rename::Rename::new(),
            fixes: crate::ui::fix::FixList::new(),
            terminal: crate::ui::terminal::Terminal::new(),
            files: crate::ui::files::Files::new(),
            git: crate::git::GitState::default(),
            agent: crate::agent::AgentState::default(),
            mcp: None,
            lsp: None,
            lsp_status: String::new(),
            last_autosave: 0.0,
            configured_servers: std::collections::HashMap::new(),
            recovery: Recovery::default(),
            highlight_key: None,
            highlight_asked: None,
            highlight_asked_word: None,
            highlight_since: 0.0,
            highlight_failed: false,
            highlight_failed_at: None,
            fix_path: None,
            fix_positions: Vec::new(),
            fix_asked: BTreeSet::new(),
            fix_answered: BTreeSet::new(),
            fix_empty: BTreeMap::new(),
            fix_since: 0.0,
            fix_sent_at: 0.0,
            fix_bulbs: BTreeSet::new(),
            fix_cache: BTreeMap::new(),
            fix_text: String::new(),
            sent_texts: HashMap::new(),
            signature_asked_at: None,
            zoom_changed_at: 0.0,
            saved_font_size,
            last_sync: 0.0,
            diagnostics: std::collections::BTreeMap::new(),
            preview: crate::ui::preview::Preview::new(),
            commonmark: egui_commonmark::CommonMarkCache::default(),
            search: crate::ui::search::Search::default(),
            watcher: None,
            fs_events: None,
            watch_job: None,
            next_buffer_id: 1,
            config_dir,
            workspace: None,
            index_job: None,
            last_state: None,
            last_write: 0.0,
            switch_asked: None,
            editor_asked: false,
            terminal_asked: false,
            folder: crate::ui::folder::FolderDialog::default(),
            settings: crate::ui::settings::Settings::default(),
            naming: None,
        };

        // A launch names its project or opens none: what to open when nothing is named is decided
        // before the window exists (`ide_core::launch::decide`), because a project another window
        // already has must not open a window at all.
        if let Some(root) = project {
            state.open_project(&root);
        }
        if let Some(path) = file
            && let Some(project) = state.project.as_ref()
        {
            let rel = path
                .strip_prefix(project.root())
                .map(Path::to_path_buf)
                .unwrap_or(path);
            state.open_file(&rel);
        }
        state
    }

    /// Opens the folder dialog at the project in front, or at the last one, so the person stands
    /// where they left off.
    pub fn choose_project(&mut self) {
        let start = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
            .or_else(|| self.recent.list().first().cloned());
        self.folder.open_at(start.as_deref());
    }

    /// Asks for a name: a new file or folder in `at`, or a new name for `at` itself.
    pub fn ask_for_name(&mut self, kind: NamingKind, at: PathBuf) {
        let text = match kind {
            // A rename starts with the name the thing has: a person is changing a word, not
            // writing a path from nothing.
            NamingKind::Rename => at
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            NamingKind::File | NamingKind::Folder => String::new(),
        };
        self.naming = Some(Naming {
            kind,
            at,
            text,
            focus: false,
        });
    }

    /// Writes the name that was asked for, or says why it cannot be written.
    ///
    /// A name is one name: a path with a separator in it is refused rather than quietly turned into
    /// folders nobody asked for, and a name that already stands there is refused rather than
    /// overwritten — a dialog that can destroy a file on a typo is a dialog a person learns to fear.
    pub fn write_name(&mut self) {
        let Some(naming) = self.naming.take() else {
            return;
        };
        let name = naming.text.trim().to_owned();
        if name.is_empty() {
            self.status = "a name is needed".to_owned();
            return;
        }
        if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            self.status = format!("{name} is not a name a file can have");
            return;
        }
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        match naming.kind {
            NamingKind::File | NamingKind::Folder => {
                let at = if naming.at.as_os_str().is_empty() {
                    root.clone()
                } else {
                    root.join(&naming.at)
                };
                let path = at.join(&name);
                if path.exists() {
                    self.status = format!("{name} is already here");
                    return;
                }
                let made = match naming.kind {
                    NamingKind::File => std::fs::write(&path, ""),
                    _ => std::fs::create_dir(&path),
                };
                match made {
                    Ok(()) => {
                        match naming.kind {
                            NamingKind::File => {
                                let rel = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
                                self.open_file(&rel);
                                // A file made from the tree is a file made to be written in.
                                self.editor_asked = true;
                                self.status = format!("{name} created");
                            }
                            _ => {
                                // The folder is opened where it was made: a folder nobody can see
                                // is a folder a person makes twice.
                                let rel = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
                                self.tree.expanded.insert(rel);
                                self.status = format!("{name} created");
                            }
                        }
                        self.refresh_index(&root);
                    }
                    Err(error) => self.status = format!("cannot create {name}: {error}"),
                }
            }
            NamingKind::Rename => {
                let old = if naming.at.is_absolute() {
                    naming.at.clone()
                } else {
                    root.join(&naming.at)
                };
                let Some(parent) = old.parent().map(Path::to_path_buf) else {
                    self.status = "there is nowhere to put that name".to_owned();
                    return;
                };
                let new = parent.join(&name);
                if new == old {
                    self.status = "the name is the one it had".to_owned();
                    return;
                }
                if new.exists() {
                    self.status = format!("{name} is already here");
                    return;
                }
                match std::fs::rename(&old, &new) {
                    Ok(()) => {
                        // Every tab and every buffer under the old path belongs to the new one: a
                        // window that kept writing to the old path would save into a file the
                        // person has just renamed out of existence.
                        self.repath(&old, &new);
                        self.status = format!("renamed to {name}");
                        self.refresh_index(&root);
                    }
                    Err(error) => self.status = format!("cannot rename: {error}"),
                }
            }
        }
    }

    /// Takes a path out of the project: a file, or a folder and everything in it.
    ///
    /// A file with edits that are not saved is not deleted: the words on the screen are the person's
    /// and the file is the only place they are written, so the answer is a refusal that says so
    /// rather than a dialog that decides for them.
    pub fn delete_path(&mut self, path: &Path) {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let dir = full.is_dir();
        let unsaved = self.buffers.values().any(|buffer| {
            let here = self.absolute(&buffer.path);
            buffer.is_dirty() && (here == full || here.starts_with(&full))
        });
        if unsaved {
            self.status = format!(
                "{} has edits that are not saved: save or close it first",
                display_name(&full)
            );
            return;
        }
        let removed = if dir {
            std::fs::remove_dir_all(&full)
        } else {
            std::fs::remove_file(&full)
        };
        match removed {
            Ok(()) => {
                // The tabs under the path are closed: a tab whose file is gone can only be saved
                // back into existence, and that is not what deleting a file means.
                self.close_tabs_under(&full);
                self.tree
                    .expanded
                    .retain(|expanded| !root.join(expanded).starts_with(&full));
                self.status = format!("{} deleted", display_name(&full));
                self.refresh_index(&root);
            }
            Err(error) => self.status = format!("cannot delete {}: {error}", display_name(&full)),
        }
    }

    /// The path as the window keeps it: a project file is relative to the root, a file from outside
    /// is absolute — joining an absolute path leaves it alone, so one join answers both.
    fn absolute(&self, path: &Path) -> PathBuf {
        match self.project.as_ref() {
            Some(project) => project.root().join(path),
            None => path.to_path_buf(),
        }
    }

    /// Points every tab, buffer and open folder at a path that moved.
    fn repath(&mut self, old: &Path, new: &Path) {
        let root = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
            .unwrap_or_default();
        for item in self.tabs.items_mut() {
            let here = root.join(&item.path);
            if let Ok(rest) = here.strip_prefix(old) {
                let moved = new.join(rest);
                item.path = moved
                    .strip_prefix(&root)
                    .map(Path::to_path_buf)
                    .unwrap_or(moved);
            }
        }
        for buffer in self.buffers.values_mut() {
            let here = root.join(&buffer.path);
            if let Ok(rest) = here.strip_prefix(old) {
                let moved = new.join(rest);
                buffer.path = moved
                    .strip_prefix(&root)
                    .map(Path::to_path_buf)
                    .unwrap_or(moved);
            }
        }
        let expanded: Vec<PathBuf> = self.tree.expanded.iter().cloned().collect();
        self.tree.expanded.clear();
        for path in expanded {
            match root.join(&path).strip_prefix(old) {
                Ok(rest) => {
                    let moved = new.join(rest);
                    self.tree.expanded.insert(
                        moved
                            .strip_prefix(&root)
                            .map(Path::to_path_buf)
                            .unwrap_or(moved),
                    );
                }
                Err(_) => {
                    self.tree.expanded.insert(path);
                }
            }
        }
    }

    /// Closes every tab whose file stands under a path that is gone.
    fn close_tabs_under(&mut self, path: &Path) {
        let root = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
            .unwrap_or_default();
        let mut index = 0;
        while index < self.tabs.len() {
            let under = self.tabs.items().get(index).is_some_and(|item| {
                let here = root.join(&item.path);
                here == path || here.starts_with(path)
            });
            if under {
                self.force_close_tab(index);
            } else {
                index += 1;
            }
        }
    }

    /// Asks the file list to be built again: a file that appeared or went is one the index does not
    /// know about, and quick open reads the index.
    fn refresh_index(&mut self, root: &Path) {
        self.index = None;
        self.start_index_refresh(root);
    }

    /// Opens a directory as the project: creates `.andy-ide`, shows the cached
    /// file index immediately and starts rebuilding it in the background.
    /// Takes the lock of the project being opened — or refuses to open it.
    ///
    /// `false` means another window holds the project: the window stays where it is and the status
    /// line says why. A project that cannot be locked at all — read-only, or a directory where the
    /// file belongs — is opened anyway: a guard must not turn into a wall.
    fn adopt_lock(&mut self, canonical: &Path) -> bool {
        if self
            .lock
            .as_ref()
            .is_some_and(|(held, _)| held == canonical)
        {
            return true;
        }
        if let Some((at, lock)) = self.reserve.take() {
            if at == canonical {
                self.lock = Some((canonical.to_path_buf(), lock));
                return true;
            }
            // A launch decides one project and opens it first; anything else means the decision was
            // overruled here, and the lock that came with it belongs to nothing.
            tracing::warn!(reserved = %at.display(), opening = %canonical.display(), "the reserved lock is for another project");
        }
        match ProjectLock::take(canonical) {
            Ok(lock) => {
                self.lock = Some((canonical.to_path_buf(), lock));
                true
            }
            Err(Locked::AnotherWindow) => {
                self.status = format!("{} is open in another window", canonical.display());
                tracing::warn!(project = %canonical.display(), "the project is open in another window");
                false
            }
            Err(Locked::Cannot(error)) => {
                tracing::warn!(
                    project = %canonical.display(),
                    %error,
                    "the project cannot be locked; it is opened without the guard"
                );
                self.lock = None;
                true
            }
        }
    }

    pub fn open_project(&mut self, root: &Path) {
        match Project::open(root) {
            Ok(project) => {
                let canonical = project.root().to_path_buf();
                // One project, one window: a project another window holds is not opened, and the
                // project in front stays where it was.
                if !self.adopt_lock(&canonical) {
                    return;
                }
                // The project being left keeps its terminal output and command history before
                // its shells are stopped; its terminal belongs to it, not to the project opened
                // next.
                self.save_terminals();
                self.terminal.shutdown();
                // A shell opened from here belongs to this project: the terminal runs
                // `ls`, `git status` and builds, all of which answer about a directory.
                self.terminal.cwd = Some(canonical.clone());
                self.project = Some(project);
                self.workspace = Workspace::open(&canonical).ok();
                self.index = None;
                self.index_job = None;
                self.last_state = None;

                if let Some(cache) = self
                    .workspace
                    .as_ref()
                    .and_then(|workspace| workspace.read::<FileIndexCache>("cache/files.json"))
                {
                    let index = cache.index();
                    self.status = format!("{} files from cache", index.len());
                    self.index = Some(index);
                }

                self.start_index_refresh(&canonical);
                // The home is where a person lives, not a project they chose: writing it down would
                // have the next launch from the launcher open an entire disk again.
                if ide_core::launch::may_be_a_project(
                    &canonical,
                    ide_core::launch::home().as_deref(),
                ) {
                    self.recent.add(canonical.clone());
                    let _ = self.recent.save(&self.config_dir.join("recent.json"));
                }

                // The server of the project being left is dropped: it was started in another
                // directory and cannot answer about this one, and `ensure_lsp` would keep it as long as
                // it is there.
                self.lsp = None;
                self.lsp_status.clear();
                self.recovery = Recovery::default();
                self.tree.expanded.clear();
                self.tabs = Tabs::new();
                self.buffers.clear();
                self.start_watching(&canonical.clone());
                self.restore_terminals();
                self.restore_files();
                self.restore_tabs();
            }
            Err(error) => {
                self.status = format!("cannot open {}: {error}", root.display());
            }
        }
    }

    /// Watches the project tree so files changed behind the editor are noticed.
    ///
    /// Setting a watch up walks the project and asks the kernel for a watch per
    /// directory, which on a large tree (a vendor folder, a build cache) can take
    /// long enough to make the window look hung. The walk runs on its own thread;
    /// the frame keeps drawing and the watch is installed when it is ready.
    fn start_watching(&mut self, root: &Path) {
        self.watcher = None;
        self.fs_events = None;
        self.watch_job = None;
        let (sender, receiver) = std::sync::mpsc::channel();
        let (watcher_sender, watcher_receiver) = std::sync::mpsc::channel();
        let setup_root = root.to_path_buf();
        std::thread::spawn(move || {
            let result = watch_project(&setup_root, sender).map_err(|error| format!("{error:#}"));
            let _ = watcher_sender.send(result);
        });
        self.fs_events = Some(receiver);
        self.watch_job = Some((root.to_path_buf(), watcher_receiver));
    }

    /// Takes the finished watch, if the worker has brought one for this project.
    fn poll_watch_setup(&mut self) {
        let Some((root, receiver)) = self.watch_job.as_ref() else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the watcher setup thread went away".to_owned()),
        };
        let root = root.clone();
        self.watch_job = None;
        let current = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf());
        if current.as_deref() != Some(root.as_path()) {
            return;
        }
        match result {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(error) => {
                // Without a watcher the editor still works; it just will not
                // notice changes made elsewhere.
                self.watcher = None;
                self.fs_events = None;
                self.status = format!("no file watching: {error}");
            }
        }
    }

    /// Takes every change the watcher has seen since the last frame.
    pub fn poll_fs_events(&mut self) {
        self.poll_watch_setup();
        let mut events = Vec::new();
        if let Some(receiver) = self.fs_events.as_ref() {
            loop {
                match receiver.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.fs_events = None;
                        break;
                    }
                }
            }
        }
        if let Some(watcher) = self.watcher.as_mut() {
            for event in &events {
                if let FsEvent::Created(path) = event
                    && path.is_dir()
                {
                    let _ = watch_created_directory(watcher, path);
                }
            }
        }
        for event in events {
            self.handle_fs_event(event);
        }
    }

    /// Decides what to do about one change on disk.
    ///
    /// A file that is not open is ignored: the index and the tree will catch
    /// up on their own, and reopening the project is cheap.
    pub fn handle_fs_event(&mut self, event: FsEvent) {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        let absolute = event.path().to_path_buf();
        // A file of the project is held under its path relative to the root; a file
        // from outside it is held under its absolute path, and its own directory is
        // watched so that the event arrives at all.
        let rel = match absolute.strip_prefix(&root) {
            Ok(relative) => relative.to_path_buf(),
            Err(_) => absolute.clone(),
        };
        let Some(buffer_id) = self
            .tabs
            .items()
            .iter()
            .find(|item| item.path == rel)
            .map(|item| item.buffer_id)
        else {
            return;
        };

        match event {
            FsEvent::Removed(_) => {
                self.status = format!("{} was removed on disk", display_name(&rel));
            }
            FsEvent::Created(_) | FsEvent::Changed(_) => {
                let Ok(text) = std::fs::read_to_string(&absolute) else {
                    return;
                };
                let Some(buffer) = self.buffers.get_mut(&buffer_id) else {
                    return;
                };
                // The editor writes its own saves atomically, and those come
                // back as events too: same text, nothing to do.
                if buffer.text() == text {
                    return;
                }
                let dirty = buffer.is_dirty();
                match decide_external_change(dirty) {
                    ExternalChange::Reload => {
                        buffer.replace_text(text);
                        self.status = format!("{} reloaded from disk", display_name(&rel));
                        self.sync_dirty();
                    }
                    ExternalChange::Prompt => {
                        self.prompt = Some(Prompt::ExternalChange { path: rel });
                    }
                }
            }
        }
    }

    /// Saves the buffer of one tab.
    fn save_tab(&mut self, index: usize) {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        let Some(buffer_id) = self.tabs.items().get(index).map(|item| item.buffer_id) else {
            return;
        };
        let Some(buffer) = self.buffers.get_mut(&buffer_id) else {
            return;
        };
        let trim = self.config.trim_trailing_whitespace;
        match buffer.save(&root, trim) {
            Ok(()) => self.status = format!("saved {}", display_name(&buffer.path)),
            Err(error) => self.status = format!("{error:#}"),
        }
        self.sync_dirty();
    }

    /// Stops watching the tree; tests hand over their own events instead.
    #[cfg(test)]
    pub fn pause_watching(&mut self) {
        self.watcher = None;
        self.fs_events = None;
        self.watch_job = None;
    }

    /// Remembers the zoom of the whole interface, which egui changes itself on
    /// `Ctrl`+`+`, `Ctrl`+`-` and `Ctrl`+`0`.
    ///
    /// The value lives in `config.toml` as a font size, so there is one number
    /// for "how big everything is" instead of a zoom that multiplies a size.
    /// Holding a zoom key changes the factor every few frames; writing the file
    /// each time would be a write storm, so the write waits until the keys have
    /// been quiet for [`ZOOM_SAVE_DELAY`] and the returned duration says when the
    /// window should come back to do it. `None` means there is nothing left to
    /// write.
    pub fn remember_zoom(&mut self, zoom: f32, now: f64) -> Option<std::time::Duration> {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        // Two decimals is more than the tenths egui steps in, and keeps the
        // comparison from chasing the noise of `f32` multiplication.
        let size = (zoom * DEFAULT_FONT_SIZE * 100.0).round() / 100.0;
        if (size - self.config.font_size).abs() > 0.01 {
            self.config.font_size = size;
            self.zoom_changed_at = now;
        }
        if self.config.font_size == self.saved_font_size {
            return None;
        }
        let left = ZOOM_SAVE_DELAY - (now - self.zoom_changed_at);
        if left > 0.0 {
            return Some(std::time::Duration::from_secs_f64(left));
        }
        self.save_config();
        None
    }

    /// Asks the server what the pointer is resting on, once the pointer has
    /// rested long enough.
    ///
    /// Returns how long the window should wait before the question becomes due,
    /// so an idle window comes back to ask it; `None` means nothing is pending.
    pub fn track_hover(
        &mut self,
        pointer: Option<egui::Pos2>,
        now: f64,
    ) -> Option<std::time::Duration> {
        if !self.hints {
            // The hints are off: the pointer is not watched at all, and a hint that
            // was on screen when the switch went off is gone with it.
            self.hover.forget();
            return None;
        }
        // While the completion list is open the hint stays away: the list stands where the hint would be
        // drawn, and two things floating over the same line are one too many.
        if self.completion.is_open() {
            self.hover.forget();
            return None;
        }
        // The editor's own menu is over the text: the pointer is on the menu, not on the symbol, so the hint
        // on screen is a lie and no new one may appear while the menu is there. Forgetting and stopping here
        // is what Andy asked for — the hint goes with the right-click and shows nothing until the menu is gone.
        if self.active_buffer().is_some_and(|buffer| buffer.menu_open) {
            self.hover.forget();
            return None;
        }
        // What takes the hint away is a window *over* the editor: the pointer is on that window, and the text
        // underneath it is not what it is on. A panel *beside* the editor — the file preview — is not such a
        // window: hovering the code with the preview open left no hints at all, because `forget()` ran every
        // frame and the spot was then placed anew, each time as a fresh arrival whose rest clock had just
        // started. Andy's report, found with `ANDY_IDE_HOVER_PROBE` (`modal preview`, `rest 0.00s`).
        self.hover.forget_if_modal(self.covers_the_editor());
        // The pointer is on the hint, which floats over the text. The text under it is
        // not what the pointer is on, so nothing is asked about it: asking replaced the
        // answer being read with the answer about a symbol hidden behind the hint.
        // Looking at the spot is skipped too, since that is the first step of asking.
        // `is_over_hint` is what the last drawn hint said; the pointer's own place against that rect says the
        // same thing a frame earlier, before the draw that sets it — without it the first frame the pointer
        // lands on the hint asks about the text underneath and moves the hint there.
        if self.hover.is_over_hint()
            || pointer.is_some_and(|pos| self.hover.pointer_on_the_hint(pos))
        {
            self.hover.settle(now);
            return None;
        }

        let spot = self.hover_spot();
        self.hover.look_at(spot, now);
        // What is on screen is decided here, before it is drawn: a hint that the pointer
        // has left stays for the linger, and stays for good while the pointer is on it.
        self.hover.settle(now);

        let Some(spot) = self.hover.due(now) else {
            return self.hover.wait().or_else(|| self.hover.leaving_in(now));
        };
        if !self.start_server_for(&spot.path) {
            // Nothing to ask yet — the server is still coming up (rust-analyzer indexes the crate for the
            // first ten seconds or so). The spot is marked so the question is not repeated every frame, and
            // that mark is taken back the moment the server appears (`forget_marks`), or every symbol the
            // pointer crossed while loading would stay silent for good — which is what Andy saw.
            self.hover.asked(spot);
            return None;
        }
        let Some(lsp) = &self.lsp else {
            return None;
        };
        lsp.send(crate::lsp::Job::Hover {
            path: spot.path.clone(),
            position: lsp_types::Position::new(spot.line, spot.character),
        });
        self.hover.asked(spot);
        None
    }

    /// One line for the `ANDY_IDE_SIGNATURE_PROBE` run.
    pub fn signature_probe(&self) -> String {
        let Some(buffer) = self.active_buffer() else {
            return "нет файла".to_owned();
        };
        let (line, _) = buffer.line_col();
        let text = buffer.text().to_owned();
        let caret = buffer.caret_byte();
        let path = buffer.path.clone();
        self.signature.probe(&path, line, &text, caret)
    }

    /// Asks the server about the parameters of the call the caret stands in.
    ///
    /// Asked again only when the call changes: typing inside one parameter leaves the call the
    /// same, so the server is not bothered per letter — and the answer for the *other* parameter
    /// comes from the server's own `activeParameter`, which is why the question is repeated on a
    /// comma. Nothing is asked while the list of words is up: two popups at one caret would fight,
    /// and the list is the one being chosen from.
    pub fn track_signature(&mut self, at: f64) {
        /// How long to wait before asking again when the answer came back empty. A server told about a
        /// call that was written a moment ago may not know it yet; without this the question would be
        /// repeated every frame, and with no retry at all the popup would be missing for good.
        const PAUSE: f64 = 0.35;

        if let Some(when) = self.signature_asked_at
            && at - when < PAUSE
        {
            return;
        }
        let Some(buffer) = self.active_buffer() else {
            self.signature.forget();
            return;
        };
        if !self.completion.offers().is_empty() {
            return;
        }
        let (line, character) = buffer.line_col();
        let text = buffer.text().to_owned();
        let caret = buffer.caret_byte();
        let Some(now) = self.signature.now(&buffer.path.clone(), line, &text, caret) else {
            return;
        };
        if !self.signature.due(&now) {
            return;
        }
        let Some(lsp) = &self.lsp else {
            // No server yet. Not marked as asked, so the question goes out as soon as one is up.
            return;
        };
        // What caused the question: a `(` or a `,` just typed, else the caret arrived from
        // another call. The server is told, because a server may refuse to answer without it.
        let trigger = text[..caret]
            .chars()
            .next_back()
            .filter(|letter| *letter == '(' || *letter == ',');
        self.signature_asked_at = Some(at);
        lsp.send(crate::lsp::Job::SignatureHelp {
            path: now.path.clone(),
            position: lsp_types::Position::new(line as u32, character as u32),
            trigger,
        });
        self.signature.asked(now);
    }

    /// Asks the server what could stand where the caret is, once the word under it has rested.
    ///
    /// The same rest clock the hint at the pointer uses, for the same reason: a request per letter
    /// would queue in front of the next one, and the list would arrive about words long gone. A word
    /// the person closed with Escape is left alone until it changes, and nothing is asked while no
    /// server is running — but a server is not started for a list alone.
    pub fn track_completion(&mut self, now: f64) -> Option<std::time::Duration> {
        // A key the editor met while the list was open is answered here, where the words are: the editor
        // writes it down for the list and knows nothing else about it.
        let taken = self
            .active_buffer_mut()
            .and_then(|buffer| buffer.completions.as_mut())
            .and_then(|view| view.taken_key.take());
        if let Some(key) = taken {
            crate::ui::completion::handle_key(&mut self.completion, key);
        }
        let Some(buffer) = self.active_buffer() else {
            self.completion.forget();
            return None;
        };
        let (line, character) = buffer.line_col();
        let place = crate::ui::completion::Place {
            path: buffer.path.clone(),
            line: line as u32,
            character: character as u32,
        };
        let text = buffer.text().to_owned();
        let caret = buffer.caret_byte();
        let typing = buffer.typed;
        self.completion.look_at(&text, caret, place, now, typing);
        let Some(place) = self.completion.due(now) else {
            return self.completion.wait(now);
        };
        if !self.start_server_for(&place.path) {
            // Nothing to ask yet: the server is still coming up. The word is marked as asked so the
            // question is not repeated every frame — and `forget_marks` takes that back when the
            // server appears, as it does for the hint.
            self.completion.asked(place);
            return None;
        }
        let Some(lsp) = &self.lsp else {
            return None;
        };
        lsp.send(crate::lsp::Job::Completion {
            path: place.path.clone(),
            position: lsp_types::Position::new(place.line, place.character),
        });
        self.completion.asked(place);
        None
    }

    /// Hands the parameters of the call being written to the editor for this frame.
    ///
    /// Passed rather than drawn from here for the same reason the list is: where the caret is on
    /// screen is the editor's business, and the popup hangs off the caret.
    pub fn publish_signature(&mut self) {
        let Some(buffer) = self.active_buffer() else {
            return;
        };
        let (line, _) = buffer.line_col();
        let text = buffer.text().to_owned();
        let caret = buffer.caret_byte();
        let path = buffer.path.clone();
        let waved_away = buffer.wave_signature;
        let now = self.signature.now(&path, line, &text, caret);
        if waved_away {
            self.signature.wave_away(now.clone());
        }
        let being_written = now.as_ref().map(|call| call.argument).unwrap_or_default();
        let view = self
            .signature
            .showing(&now)
            .and_then(|help| crate::ui::signature::view_of(help, being_written));
        if let Some(buffer) = self.active_buffer_mut() {
            buffer.wave_signature = false;
            buffer.signature = view;
        }
    }

    /// Hands the list to the editor for this frame: the lines to draw, and the word taken with Enter
    /// — if there is one — for the editor to write over the word under the caret.
    ///
    /// Published rather than drawn from here because the text is the editor's: a word written there
    /// goes through the same path as typing, and the server hears about the change like any other.
    pub fn publish_completions(&mut self) {
        let taken = if self.completion.accepted() {
            self.completion.accepted_handled();
            self.completion.take()
        } else {
            None
        };
        let lines: Vec<(String, String)> = self
            .completion
            .offers()
            .iter()
            .map(|offer| {
                let beside = if offer.detail.is_empty() {
                    offer.kind.clone()
                } else {
                    offer.detail.clone()
                };
                (offer.label.clone(), beside)
            })
            .collect();
        let chosen = self.completion.selected();
        let view = crate::ui::completion::View {
            taken,
            lines,
            chosen,
            taken_key: None,
        };
        if let Some(buffer) = self.active_buffer_mut() {
            buffer.completions = Some(view);
        }
    }

    /// Asks the server where the symbol under the caret is used in this file.
    ///
    /// Like the hint, this waits for the caret to stop: every key press moves it,
    /// and a request per press would queue in front of the next definition. A
    /// server that is not running yet is not started for decoration alone — the
    /// highlight appears once the editor has a reason to run a server.
    pub fn track_highlights(&mut self, now: f64) -> Option<std::time::Duration> {
        /// How long the caret stays put before its uses are asked for.
        const DELAY: f64 = 0.12;

        /// How long to wait before asking again when the question came back unanswered.
        const RETRY: f64 = 2.0;

        let Some(buffer) = self.active_buffer() else {
            self.highlight_key = None;
            self.highlight_asked = None;
            self.highlight_failed_at = None;
            return None;
        };
        let key = (buffer.path.clone(), buffer.caret_byte());
        if self.highlight_key.as_ref() != Some(&key) {
            self.highlight_key = Some(key);
            self.highlight_since = now;
            self.highlight_failed_at = None;
            return Some(std::time::Duration::from_secs_f64(DELAY));
        }
        // The failure is stamped here, where the clock is: an answer arrives from another
        // thread, and it has no business reading the time.
        if std::mem::take(&mut self.highlight_failed) {
            self.highlight_failed_at = Some(now);
        }
        if let Some(at) = self.highlight_failed_at {
            let waited = now - at;
            if waited < RETRY {
                return Some(std::time::Duration::from_secs_f64(RETRY - waited));
            }
            self.highlight_failed_at = None;
        }
        if self.highlight_asked.as_ref() == self.highlight_key.as_ref() {
            return None;
        }
        let waited = now - self.highlight_since;
        if waited < DELAY {
            return Some(std::time::Duration::from_secs_f64(DELAY - waited));
        }
        let (path, caret) = self.highlight_key.clone()?;
        let buffer = self.active_buffer()?;
        let position = ide_lsp::byte_to_position(buffer.text(), caret);
        let lsp = self.lsp.as_ref()?;
        // What the question is about, kept with the length of the text it was asked in: an answer coming
        // back after the text has grown or shrunk is about another text, whatever its line and column say.
        // The pair is built first so the buffer is no longer borrowed when the field is written.
        let asked = (
            buffer.text().len(),
            crate::rename::word_at(buffer.text(), caret)
                .map(|(start, end)| buffer.text()[start..end].to_owned())
                .unwrap_or_default(),
        );
        lsp.send(crate::lsp::Job::Highlights { path, position });
        self.highlight_asked = self.highlight_key.clone();
        // Written after the send: `lsp` is borrowed from `self`, and a field cannot be written while it is.
        self.highlight_asked_word = Some(asked);
        None
    }

    /// The uses of a symbol, as ranges of bytes in the file they were asked for.
    fn apply_highlights(
        &mut self,
        path: &Path,
        line: u32,
        character: u32,
        spots: &[(u32, u32, u32, u32)],
    ) {
        // Taken before the buffer is borrowed: the memo lives on the state, and the buffer is a mutable
        // borrow of that same state.
        let asked = self.highlight_asked_word.clone();
        let Some(buffer) = self.active_buffer_mut() else {
            return;
        };
        if buffer.path != path {
            return;
        }
        // The caret may have moved while the server was thinking: the places of the old symbol are not
        // the places of the new one. The line and the column alone are not enough — Andy's report was
        // "набираю `pro`, выбираю `project`, удаляю, набираю `pro` снова, и `pro` с параметром `project`
        // помечаются как одинаковые": the text changed between the question and the answer, the old
        // columns then point into the new text, and the places of one symbol are painted over another.
        let (caret_line, caret_col) = buffer.line_col();
        if caret_line != line as usize || caret_col != character as usize {
            return;
        }
        let Some((asked_length, asked_word)) = asked else {
            return;
        };
        let text_now = buffer.text().to_owned();
        let word_now = crate::rename::word_at(&text_now, buffer.caret_byte())
            .map(|(start, end)| text_now[start..end].to_owned())
            .unwrap_or_default();
        if text_now.len() != asked_length || word_now != asked_word {
            return;
        }
        let text = buffer.text().to_owned();
        let ranges: Vec<(usize, usize)> = spots
            .iter()
            .map(|(start_line, start_col, end_line, end_col)| {
                let start = ide_lsp::position_to_byte(
                    &text,
                    lsp_types::Position::new(*start_line, *start_col),
                );
                let end =
                    ide_lsp::position_to_byte(&text, lsp_types::Position::new(*end_line, *end_col));
                (start, end.max(start))
            })
            .filter(|(start, end)| end > start)
            .collect();
        buffer.occurrences = ranges;
    }

    /// Asks the server to put the active file in its preferred shape, and
    /// applies the answer when it arrives.
    pub fn format_active(&mut self) {
        let Some(buffer) = self.active_buffer() else {
            self.status = "no file to format".to_owned();
            return;
        };
        let path = buffer.path.clone();
        if !self.start_server_for(&path) {
            self.status = format!("no language server for {}", display_name(&path));
            return;
        }
        self.status = format!("formatting {}", display_name(&path));
        if let Some(lsp) = &self.lsp {
            lsp.send(crate::lsp::Job::Format { path });
        }
    }

    /// Asks the server what it can fix at the caret, and shows the answer as a
    /// list. Nothing is rewritten until a fix is chosen.
    pub fn quick_fix(&mut self) {
        let Some(buffer) = self.active_buffer() else {
            self.status = "no file to fix".to_owned();
            return;
        };
        let path = buffer.path.clone();
        let position = ide_lsp::byte_to_position(buffer.text(), buffer.caret_byte());
        if !self.start_server_for(&path) {
            self.status = format!("no language server for {}", display_name(&path));
            return;
        }
        self.status = format!("looking for fixes in {}", display_name(&path));
        if let Some(lsp) = &self.lsp {
            lsp.send(crate::lsp::Job::CodeActions {
                path,
                position,
                probe: false,
            });
        }
    }

    /// Opens the fixes the probe found on `line`: asks the server again at the
    /// current position of the bulb, because the text may have moved since the
    /// probe, and an answer measured in the old text would edit the wrong place.
    pub fn show_fixes_for_line(&mut self, line: u32) {
        let Some(buffer) = self.active_buffer() else {
            return;
        };
        let Some(offset) = self
            .fix_bulbs
            .iter()
            .copied()
            .find(|offset| buffer.doc.char_to_line_col(*offset).0 == line as usize)
        else {
            return;
        };
        if let Some(fixes) = self.fix_cache.get(&offset)
            && !fixes.is_empty()
        {
            self.fixes.present(fixes.clone());
            return;
        }
        let path = buffer.path.clone();
        let text = buffer.text().to_owned();
        let (line, column) = buffer.doc.char_to_line_col(offset);
        let position = lsp_types::Position::new(line as u32, column as u32);
        // The server may still hold the text from before the edit the bulb was
        // moved by; its answer would name ranges in that old text. Flush the
        // current text first: the worker keeps the queue order, so the change
        // reaches the server before the question.
        let changed = self.sent_texts.get(&path) != Some(&text);
        if changed {
            self.sent_texts.insert(path.clone(), text.clone());
        }
        if let Some(lsp) = self.lsp.as_ref() {
            if changed {
                lsp.send(crate::lsp::Job::Change {
                    path: path.clone(),
                    text,
                });
            }
            self.status = format!("looking for fixes in {}", display_name(&path));
            lsp.send(crate::lsp::Job::CodeActions {
                path,
                position,
                probe: false,
            });
        }
    }

    /// Moves the lightbulbs with the text after an edit: an insertion or a
    /// deletion before a bulb shifts its offset, and a bulb inside the changed
    /// text is dropped — the fix it offered was about the old text.
    fn remap_fix_bulbs(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        let old_chars: Vec<char> = old.chars().collect();
        let new_chars: Vec<char> = new.chars().collect();
        let mut prefix = 0;
        let limit = old_chars.len().min(new_chars.len());
        while prefix < limit && old_chars[prefix] == new_chars[prefix] {
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < old_chars.len() - prefix
            && suffix < new_chars.len() - prefix
            && old_chars[old_chars.len() - 1 - suffix] == new_chars[new_chars.len() - 1 - suffix]
        {
            suffix += 1;
        }
        let old_end = old_chars.len() - suffix;
        let delta = new_chars.len() as isize - old_chars.len() as isize;
        let mut moved = BTreeSet::new();
        for offset in std::mem::take(&mut self.fix_bulbs) {
            if offset < prefix {
                moved.insert(offset);
            } else if offset >= old_end && offset > prefix {
                moved.insert((offset as isize + delta) as usize);
            }
        }
        self.fix_bulbs = moved;
        self.fix_cache.clear();
    }

    /// The fixes the editor knows how to make but the server does not:
    /// rustc reports E0428 (a duplicate definition) without a suggestion, and
    /// `dead_code` / unused warnings come with no quick fix from rust-analyzer,
    /// yet removing the item or silencing the lint is exactly what is wanted.
    fn add_own_fixes(&self, path: &Path, line: u32, actions: &mut Vec<crate::lsp::Fix>) {
        let Some(diagnostics) = self.diagnostics.get(path) else {
            return;
        };
        let Some(buffer) = self.buffer_for(path) else {
            return;
        };
        let on_line: Vec<&crate::lsp::DiagnosticLine> =
            diagnostics.iter().filter(|d| d.line == line).collect();
        for diagnostic in on_line {
            let code = diagnostic.code.as_deref();
            if code == Some("E0428") {
                let title = if diagnostic.message.contains("defined multiple times") {
                    "Remove duplicate definition"
                } else if diagnostic.message.contains("previous definition") {
                    "Remove previous definition"
                } else {
                    "Remove this definition"
                };
                if let Some((first, end_position)) = item_span(buffer, diagnostic.line)
                    && !actions.iter().any(|action| action.title == title)
                {
                    actions.push(removal_fix(path, title, first, end_position));
                }
                continue;
            }
            let allow = match code {
                Some("dead_code") => Some("dead_code"),
                Some("unused_imports") => Some("unused_imports"),
                Some("unused_variables") => Some("unused_variables"),
                _ => None,
            };
            let Some(allow) = allow else {
                continue;
            };
            let title = format!("Add `#[allow({allow})]`");
            if !actions.iter().any(|action| action.title == title) {
                let at = diagnostic.line as usize;
                let indent: String = buffer
                    .line_text(at)
                    .chars()
                    .take_while(|ch| *ch == ' ' || *ch == '\t')
                    .collect();
                actions.push(crate::lsp::Fix {
                    title,
                    edits: vec![(
                        path.to_path_buf(),
                        vec![lsp_types::TextEdit {
                            range: lsp_types::Range {
                                start: lsp_types::Position::new(at as u32, 0),
                                end: lsp_types::Position::new(at as u32, 0),
                            },
                            new_text: format!("{indent}#[allow({allow})]\n"),
                        }],
                    )],
                });
            }
            let remove_title = match code {
                Some("unused_imports") => "Remove unused import",
                Some("unused_variables") => "Remove unused variable",
                _ => "Remove unused item",
            };
            if !actions.iter().any(|action| action.title == remove_title)
                && let Some((first, end_position)) = item_span(buffer, diagnostic.line)
            {
                actions.push(removal_fix(path, remove_title, first, end_position));
            }
        }
    }

    /// Asks the server, once the diagnostics of the file in front have rested,
    /// whether it has fixes on the lines they point at, so the gutter can show
    /// a lightbulb there for as long as the fix exists — not only under the caret.
    ///
    /// Mirrors `track_highlights`: a question per key press would queue in front
    /// of the next real request, and a server that is not running yet is not
    /// started for decoration alone.
    pub fn track_fixes(&mut self, now: f64) -> Option<std::time::Duration> {
        const DELAY: f64 = 0.12;
        const POLL: std::time::Duration = std::time::Duration::from_millis(80);

        let Some(buffer) = self.active_buffer() else {
            self.fix_path = None;
            self.fix_positions.clear();
            self.fix_asked.clear();
            self.fix_answered.clear();
            self.fix_empty.clear();
            self.fix_bulbs.clear();
            self.fix_cache.clear();
            self.fix_text.clear();
            return None;
        };
        let path = buffer.path.clone();
        let text = buffer.text().to_owned();
        if self.fix_path.as_ref() != Some(&path) {
            self.fix_path = Some(path.clone());
            self.fix_positions.clear();
            self.fix_asked.clear();
            self.fix_answered.clear();
            self.fix_empty.clear();
            self.fix_bulbs.clear();
            self.fix_cache.clear();
            self.fix_text = text.clone();
            self.fix_since = now;
            self.fix_sent_at = 0.0;
        } else if self.fix_text != text {
            let old_text = std::mem::take(&mut self.fix_text);
            self.remap_fix_bulbs(&old_text, &text);
            self.fix_text = text.clone();
        }
        let diag_path = self
            .project
            .as_ref()
            .and_then(|project| path.strip_prefix(project.root()).ok())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.clone());
        let mut positions: Vec<(u32, u32)> = self
            .diagnostics
            .get(&diag_path)
            .map(|lines| lines.iter().map(|d| (d.line, d.column)).collect())
            .unwrap_or_default();
        positions.sort_unstable();
        positions.dedup();
        if self.fix_positions != positions {
            // Keep the bulbs whose diagnostics are still there — a fix on one
            // line must not put out the bulbs of the other lines while the
            // remaining ones are asked about again. The text has already
            // moved the offsets above; a diagnostic that is gone has no
            // position in the new list and its bulb is dropped.
            let still_there: BTreeSet<usize> = positions
                .iter()
                .map(|(line, column)| {
                    ide_lsp::position_to_char(&text, lsp_types::Position::new(*line, *column))
                })
                .collect();
            self.fix_bulbs.retain(|offset| still_there.contains(offset));
            self.fix_cache
                .retain(|offset, _| still_there.contains(offset));
            self.fix_positions = positions;
            self.fix_asked.clear();
            self.fix_answered.clear();
            self.fix_empty.clear();
            self.fix_text = text;
            self.fix_since = now;
            self.fix_sent_at = 0.0;
            return Some(std::time::Duration::from_secs_f64(DELAY));
        }
        if self.fix_positions.is_empty() || self.lsp.is_none() {
            return None;
        }
        let due: Vec<(u32, u32)> = self
            .fix_positions
            .iter()
            .copied()
            .filter(|position| !self.fix_asked.contains(position))
            .collect();
        if !due.is_empty() {
            if now - self.fix_since < DELAY {
                return Some(std::time::Duration::from_secs_f64(
                    DELAY - (now - self.fix_since),
                ));
            }
            // Retries of an empty answer are spaced out: asking again on the
            // very next frame would only turn one quiet answer into a flood.
            if now - self.fix_sent_at < 0.3 {
                return Some(std::time::Duration::from_secs_f64(
                    0.3 - (now - self.fix_sent_at),
                ));
            }
            if let Some(lsp) = self.lsp.as_ref() {
                for (line, column) in &due {
                    lsp.send(crate::lsp::Job::CodeActions {
                        path: path.clone(),
                        position: lsp_types::Position::new(*line, *column),
                        probe: true,
                    });
                }
            }
            for position in due {
                self.fix_asked.insert(position);
            }
            self.fix_sent_at = now;
            return Some(POLL);
        }
        if self
            .fix_positions
            .iter()
            .any(|position| !self.fix_answered.contains(position))
        {
            return Some(POLL);
        }
        None
    }

    /// Applies the fix the user picked from the list.
    pub fn apply_fix(&mut self, index: usize) {
        let Some(fix) = self.fixes.actions.get(index).cloned() else {
            return;
        };
        self.fixes.close();
        let mut saved: Vec<(PathBuf, String)> = Vec::new();
        for (path, edits) in &fix.edits {
            // The server names files as absolute URIs; an open tab holds the
            // project-relative path. Asking the buffer under the absolute path
            // found nothing and wrote the file behind the open buffer, so the
            // text on screen never changed.
            let tab = self.tab_path(path);
            let open = self.apply_server_edits(&tab, edits);
            if !open && !self.write_server_edits(path, edits) {
                self.status = format!("could not apply fix to {}", display_name(path));
                return;
            }
            if open {
                // Already know what this edit touched: the problem lines whose
                // start lies inside an edit go from Problems at once, so the
                // panel does not keep showing a problem that was just fixed.
                let mut quiet = false;
                if let Some(lines) = self.diagnostics.get_mut(&tab) {
                    lines.retain(|diagnostic| {
                        !edits.iter().any(|edit| {
                            let start = (edit.range.start.line, edit.range.start.character);
                            let end = (edit.range.end.line, edit.range.end.character);
                            let point = (diagnostic.line, diagnostic.column);
                            point >= start && point < end
                        })
                    });
                    quiet = lines.is_empty();
                }
                if quiet {
                    self.diagnostics.remove(&tab);
                }
                // The file is written and the server told, because rust-analyzer
                // refreshes its rustc diagnostics only on save; without this the
                // Problems panel kept the old list after every quick fix.
                match self.save_buffer(&tab) {
                    Ok(()) => {
                        if let Some(buffer) = self.buffer_for(&tab) {
                            saved.push((tab.clone(), buffer.text().to_owned()));
                        }
                    }
                    Err(error) => {
                        self.status =
                            format!("applied, but {} was not saved: {error}", display_name(&tab));
                    }
                }
            }
        }
        for (path, text) in saved {
            self.sent_texts.insert(path.clone(), text.clone());
            if let Some(lsp) = self.lsp.as_ref() {
                lsp.send(crate::lsp::Job::Change {
                    path: path.clone(),
                    text: text.clone(),
                });
                lsp.send(crate::lsp::Job::Save { path, text });
            }
        }
        self.sync_dirty();
        self.status = format!("applied: {}", fix.title);
    }

    /// Applies edits to a buffer that is open, turning the protocol's
    /// positions into char ranges of the text as it is now.
    fn apply_server_edits(&mut self, path: &Path, edits: &[lsp_types::TextEdit]) -> bool {
        let Some(buffer) = self
            .buffers
            .values_mut()
            .find(|buffer| buffer.path == *path)
        else {
            return false;
        };
        let text = buffer.text().to_owned();
        let mut converted: Vec<(usize, usize, String)> = Vec::with_capacity(edits.len());
        for edit in edits {
            let start = ide_lsp::position_to_char(&text, edit.range.start);
            let end = ide_lsp::position_to_char(&text, edit.range.end);
            if start > end || end > text.chars().count() {
                return false;
            }
            converted.push((start, end, edit.new_text.clone()));
        }
        buffer.apply_edits(&converted);
        true
    }

    /// Applies edits to a file that is not open, writing the result back.
    fn write_server_edits(&self, path: &Path, edits: &[lsp_types::TextEdit]) -> bool {
        let Ok(text) = std::fs::read_to_string(path) else {
            return false;
        };
        let Some(formatted) = crate::lsp::apply_text_edits(&text, edits) else {
            return false;
        };
        ide_core::fs::write_atomic(path, formatted.as_bytes()).is_ok()
    }

    /// Opens the rename field for the word under the caret.
    pub fn begin_rename(&mut self) {
        let Some(buffer) = self.active_buffer() else {
            self.status = "open a file first".to_owned();
            return;
        };
        let text = buffer.text().to_owned();
        let path = buffer.path.clone();
        let caret = buffer.caret_byte();
        let Some((start, end)) = crate::rename::word_at(&text, caret) else {
            self.status = "no symbol under the caret to rename".to_owned();
            return;
        };
        if !self.start_server_for(&path) {
            return;
        }
        self.rename.begin(&text[start..end]);
    }

    /// Asks the server what renaming the symbol to `new_name` would change.
    pub fn submit_rename(&mut self) {
        let Some(buffer) = self.active_buffer() else {
            return;
        };
        let path = buffer.path.clone();
        let position = ide_lsp::byte_to_position(buffer.text(), buffer.caret_byte());
        let Some(lsp) = self.lsp.as_ref() else {
            self.rename.close();
            self.status = self.lsp_status.clone();
            return;
        };
        lsp.send(crate::lsp::Job::Rename {
            path,
            position,
            new_name: self.rename.name.trim().to_owned(),
        });
        self.status = format!("renaming to {}…", self.rename.name.trim());
    }

    /// The path a tab is opened under: relative inside the project, absolute
    /// outside it.
    ///
    /// A server answers with URIs, which are always absolute; tabs use the same
    /// relative paths the tree shows. Without this the editor would look for a
    /// buffer under a path no tab has, write the file behind it, and leave the
    /// open buffer showing the old name.
    fn tab_path(&self, path: &Path) -> PathBuf {
        match self.project.as_ref() {
            Some(project) => match path.strip_prefix(project.root()) {
                Ok(relative) => relative.to_path_buf(),
                Err(_) => path.to_path_buf(),
            },
            None => path.to_path_buf(),
        }
    }

    /// Writes the buffer that holds `path` to its file.
    fn save_buffer(&mut self, path: &Path) -> anyhow::Result<()> {
        let root = match self.project.as_ref() {
            Some(project) => project.root().to_path_buf(),
            None => PathBuf::new(),
        };
        let trim = self.config.trim_trailing_whitespace;
        let Some(buffer) = self.buffer_for_mut(path) else {
            return Ok(());
        };
        buffer.save(&root, trim)?;
        self.sync_dirty();
        Ok(())
    }

    /// The text of a file as the editor sees it: an open buffer, or the disk.
    fn text_of(&self, path: &Path) -> Option<String> {
        if let Some(buffer) = self.buffer_for(path) {
            return Some(buffer.text().to_owned());
        }
        let absolute = match self.project.as_ref() {
            Some(project) => project.root().join(path),
            None => path.to_path_buf(),
        };
        std::fs::read_to_string(absolute).ok()
    }

    fn buffer_for(&self, path: &Path) -> Option<&EditorBuffer> {
        let id = self
            .tabs
            .items()
            .iter()
            .find(|item| item.path == path)
            .map(|item| item.buffer_id)?;
        self.buffers.get(&id)
    }

    fn buffer_for_mut(&mut self, path: &Path) -> Option<&mut EditorBuffer> {
        let id = self
            .tabs
            .items()
            .iter()
            .find(|item| item.path == path)
            .map(|item| item.buffer_id)?;
        self.buffers.get_mut(&id)
    }

    /// Turns the server's answer into spans of bytes, and shows the preview.
    fn preview_rename(&mut self, changes: crate::lsp::RenameChanges, new_name: &str) {
        let mut files = Vec::new();
        let mut measured = Vec::new();
        for (path, ranges) in changes {
            // The server speaks in URIs, the tabs in project-relative paths.
            let path = self.tab_path(&path);
            let Some(text) = self.text_of(&path) else {
                // A file the editor cannot read is a file it cannot rename.
                continue;
            };
            let spans: Vec<crate::ui::rename::Span> = ranges
                .iter()
                .map(|(start_line, start_col, end_line, end_col)| {
                    let start = ide_lsp::position_to_byte(
                        &text,
                        lsp_types::Position::new(*start_line, *start_col),
                    );
                    let end = ide_lsp::position_to_byte(
                        &text,
                        lsp_types::Position::new(*end_line, *end_col),
                    );
                    crate::ui::rename::Span {
                        line: crate::ui::rename::line_of(&text, start),
                        start,
                        end: end.max(start),
                    }
                })
                .collect();
            files.push(crate::ui::rename::FileChanges {
                path: path.clone(),
                spans,
            });
            measured.push((path, text));
        }
        if files.is_empty() {
            self.rename.close();
            self.status = "nothing to rename".to_owned();
            return;
        }
        self.rename.name = new_name.to_owned();
        self.rename.preview(files, measured);
    }

    /// Writes the rename the user has just looked at.
    pub fn apply_rename(&mut self) {
        let name = self.rename.name.trim().to_owned();
        let files = std::mem::take(&mut self.rename.changes);
        let measured = std::mem::take(&mut self.rename.measured);
        self.rename.close();
        if name.is_empty() || files.is_empty() {
            return;
        }

        // Nothing is written if any file changed since the preview: the list the
        // user accepted would no longer be the list of edits.
        for (path, text) in &measured {
            if self.text_of(path).as_deref() != Some(text.as_str()) {
                self.status = format!(
                    "{} changed since the preview: nothing renamed",
                    display_name(path)
                );
                return;
            }
        }

        let mut changed_files = 0;
        let mut changed_uses = 0;
        for file in &files {
            let Some(text) = measured
                .iter()
                .find(|(path, _)| *path == file.path)
                .map(|(_, text)| text.clone())
            else {
                continue;
            };
            let ranges: Vec<(usize, usize)> = file
                .spans
                .iter()
                .map(|span| (span.start, span.end))
                .collect();
            let Some(new_text) = crate::rename::apply_edits(&text, &ranges, &name) else {
                self.status = format!(
                    "{} has edits that do not fit its text",
                    display_name(&file.path)
                );
                return;
            };
            if new_text == text {
                continue;
            }
            changed_uses += file.spans.len();
            changed_files += 1;
            match self.buffer_for_mut(&file.path) {
                Some(buffer) => {
                    buffer.replace_text(new_text);
                    if let Err(error) = self.save_buffer(&file.path) {
                        self.status = format!(
                            "renamed, but {} was not saved: {error}",
                            display_name(&file.path)
                        );
                        return;
                    }
                }
                None => {
                    let absolute = match self.project.as_ref() {
                        Some(project) => project.root().join(&file.path),
                        None => file.path.clone(),
                    };
                    if let Err(error) = std::fs::write(&absolute, new_text) {
                        self.status = format!("cannot write {}: {error}", absolute.display());
                        return;
                    }
                }
            }
        }
        self.status = format!("renamed {changed_uses} uses in {changed_files} files to {name}");
    }

    /// Where the pointer rests, as the view of the active tab last saw it.
    ///
    /// Nothing while the editor is off screen: the spot is a place in a text under the
    /// pointer, and when that text is not drawn the place means nothing — a hint left
    /// over from an earlier frame follows the pointer into whatever panel is in use.
    pub(crate) fn hover_spot(&self) -> Option<crate::ui::hover::Spot> {
        if !self.editor_drawn {
            return None;
        }
        let buffer = self.active_buffer()?;
        let (line, character, screen) = buffer.hover?;
        Some(crate::ui::hover::Spot {
            path: buffer.path.clone(),
            line: line as u32,
            character: character as u32,
            screen,
        })
    }

    /// Puts the pointer on a symbol, as the view would.
    #[cfg(test)]
    pub(crate) fn set_hover_for_test(&mut self, line: u32, character: u32, screen: egui::Pos2) {
        if let Some(buffer) = self.active_buffer_mut() {
            buffer.hover = Some((line as usize, character as usize, screen));
        }
    }

    /// Whether something is on top of the editor that the pointer is really over.
    /// Which of the windows that cover the editor is open, by name — for the `ANDY_IDE_HOVER_PROBE` run.
    /// "A modal takes the hint away" is right for a dialogue over the editor and wrong for a panel beside it,
    /// and the difference is invisible from the outside: what shows is a hint that never appears.
    pub fn modal_reason(&self) -> &'static str {
        if self.results.open {
            "search results"
        } else if self.symbols.open {
            "symbols"
        } else if self.quick_open.open {
            "quick open"
        } else if self.rename.open {
            "rename"
        } else if self.prompt.is_some() {
            "prompt"
        } else if self.preview_open {
            "preview"
        } else {
            "none"
        }
    }

    /// Whether a window stands *over* the editor, hiding the text under the pointer.
    ///
    /// Narrower than [`Self::modal_open`], which also counts the panel beside the editor: a hint about the
    /// code must not be taken away by a panel that is not on top of it.
    fn covers_the_editor(&self) -> bool {
        self.results.open
            || self.symbols.open
            || self.quick_open.open
            || self.rename.open
            || self.prompt.is_some()
    }

    /// Remembers whether the window is maximized.
    ///
    /// The window manager reports the state every frame and it changes only when
    /// the user maximizes or restores the window, so a change is written at once:
    /// there is nothing to debounce, and a size nobody wrote would be lost if the
    /// editor did not get a chance to close properly. `None` means this backend
    /// does not tell, and then the remembered value is left alone.
    pub fn remember_window(&mut self, maximized: Option<bool>) {
        let Some(maximized) = maximized else {
            return;
        };
        if self.config.window_maximized == maximized {
            return;
        }
        self.config.window_maximized = maximized;
        self.save_config();
    }

    /// Writes a zoom that is still waiting for its delay.
    ///
    /// Closing the window inside those four tenths of a second would otherwise
    /// take the last zoom with it: the frame that writes it never comes.
    pub fn flush_zoom(&mut self) {
        if self.config.font_size != self.saved_font_size {
            self.save_config();
        }
    }

    /// Writes the configuration back, so a theme change survives a restart.
    pub fn save_config(&mut self) {
        let path = self.config_dir.join("config.toml");
        match self.config.save(&path) {
            // The file now holds the zoom as well, so a pending write is done.
            Ok(()) => self.saved_font_size = self.config.font_size,
            Err(error) => self.status = format!("cannot save config: {error}"),
        }
    }

    /// Whether any buffer holds unsaved edits.
    pub fn has_unsaved(&self) -> bool {
        self.buffers.values().any(EditorBuffer::is_dirty)
    }

    /// Saves every buffer with changes; returns how many were written.
    pub fn save_all(&mut self) -> usize {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return 0;
        };
        let mut saved = 0;
        let mut failure = None;
        let trim = self.config.trim_trailing_whitespace;
        for buffer in self.buffers.values_mut() {
            if !buffer.is_dirty() {
                continue;
            }
            match buffer.save(&root, trim) {
                Ok(()) => saved += 1,
                Err(error) => failure = Some(format!("{error:#}")),
            }
        }
        self.sync_dirty();
        self.status = failure.unwrap_or_else(|| format!("saved {saved} files"));
        saved
    }

    /// Walks the project in a thread and refreshes both the index and its cache.
    fn start_index_refresh(&mut self, root: &Path) {
        let show_hidden = self.tree.show_hidden;
        let cache_path = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.cache_dir().join("files.json"));
        let root = root.to_path_buf();
        let (sender, receiver) = std::sync::mpsc::channel();

        std::thread::spawn(move || {
            let result = FileIndex::build(&root, show_hidden);
            if let Ok(index) = &result
                && let Some(path) = cache_path
                && let Ok(text) = serde_json::to_string(&FileIndexCache::new(index.paths()))
            {
                let _ = ide_core::fs::write_atomic(&path, text.as_bytes());
            }
            let _ = sender.send(result.map(|index| (index.len(), index)));
        });

        self.index_job = Some(receiver);
    }

    /// What the panel is waiting for while a language server warms, or `None` once it has answered its first
    /// question. The status bar shows this and stops showing it exactly then: a line that went on saying a
    /// server was on its way, while the hints already answered, is a line that lies.
    pub fn warming(&self) -> Option<&str> {
        self.lsp_status
            .ends_with(PROCESSING)
            .then_some(self.lsp_status.as_str())
    }

    pub fn poll_index(&mut self) {
        let Some(receiver) = self.index_job.as_ref() else {
            return;
        };
        match receiver.try_recv() {
            Ok(Ok((count, index))) => {
                // While a server warms the line belongs to it: the count of indexed files is a smaller
                // thing to say than the reason the hints are not there yet. (The check used to ask whether
                // `lsp_status` began with the warm-up word, which it never does — the word comes after the
                // server's name — so the count overwrote the warm-up every time.)
                if self.warming().is_none() {
                    self.status = format!("{count} files indexed");
                }
                self.index = Some(index);
                self.index_job = None;
            }
            Ok(Err(error)) => {
                self.status = format!("index failed: {error}");
                self.index_job = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.index_job = None;
            }
        }
    }

    /// Re-scans the project directory for repositories, from the Git tab's own menu.
    pub fn rescan_git_repositories(&mut self) {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        if let Err(error) = self.git.rescan_repositories(&root) {
            self.git.error = Some(error);
        }
    }

    /// Reopens the tabs saved in `.andy-ide/workspace.json`.
    pub fn restore_tabs(&mut self) {
        let Some(state) = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.read_state())
        else {
            return;
        };
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        self.git.restore_repositories(
            state
                .git_repositories
                .iter()
                .map(|entry| {
                    (
                        ide_git::discovery::RepositoryDescriptor {
                            path: entry.path.clone(),
                            kind: match entry.kind.as_str() {
                                "submodule" => ide_git::discovery::RepositoryKind::Submodule,
                                "worktree" => ide_git::discovery::RepositoryKind::Worktree,
                                _ => ide_git::discovery::RepositoryKind::Repository,
                            },
                            parent: entry.parent.clone(),
                            unavailable: !entry.path.is_dir(),
                            manually_added: entry.manually_added,
                        },
                        entry.open,
                    )
                })
                .collect(),
        );

        // What the panel knew about each conversation comes back with it: an agent names the size
        // of its window only after the first exchange of a restored session, and a blank figure
        // until then reads as a conversation that remembered nothing.
        self.agent.session_names = state.session_names;
        self.agent.contexts = state
            .contexts
            .into_iter()
            .map(|(session, span)| {
                // The account is not kept with the span: it belongs to an answer, and until the agent
                // answers again nothing is known about it. Nothing is not zero - the line says so.
                let usage = Usage {
                    used: span.used,
                    window: span.window,
                    account: None,
                };
                (session, usage)
            })
            .collect();
        for path in state.tabs {
            if root.join(&path).is_file() {
                self.open_file(&path);
                // The caret of the tab comes back with it: a tab restored to the top of the
                // file is not where the person was.
                if let Some((line, column)) = state.carets.get(&path).copied()
                    && let Some(index) = self.tabs.find(&path)
                    && let Some(item) = self.tabs.items().get(index)
                    && let Some(buffer) = self.buffers.get_mut(&item.buffer_id)
                {
                    let caret = buffer.char_index(line, column);
                    buffer.set_caret(caret);
                }
            }
        }
        if let Some(active) = state.active {
            // And the tab in front comes back with its caret on the screen, not merely in the
            // file.
            self.focus_tab(active);
        }
        // The status line names the file in front, the way opening it would: a count of restored
        // tabs says nothing about the project and then stayed on the line until the next action.
        if let Some(name) = self
            .active_buffer()
            .map(|buffer| display_name(&buffer.path))
        {
            self.status = name;
        }
    }

    /// The dock layout stored with the workspace, if any.
    pub fn stored_layout(&self) -> Option<String> {
        self.workspace
            .as_ref()
            .and_then(|workspace| workspace.read_state().layout)
    }

    /// The panels this workspace remembers being put away, or `None` for a workspace that has
    /// never said. A panel this build does not know is left out rather than kept for a build
    /// that never comes.
    pub fn stored_hidden(&self) -> Option<Vec<Tab>> {
        let workspace = self.workspace.as_ref()?;
        let stored = workspace.read_state().hidden?;
        Some(
            stored
                .iter()
                .filter_map(|slug| Tab::of_slug(slug))
                .collect(),
        )
    }

    /// Writes down which panels share a leaf, for the panels that are on screen.
    pub fn remember_company(&mut self, leaves: &[Vec<Tab>]) {
        // Only the panels that are on screen are rewritten. A panel that is not in a leaf keeps the
        // company it had: the record is what brings it back, and a list rebuilt from the panels alone
        // would wipe the answer in the very frame that put the panel away.
        for leaf in leaves {
            for tab in leaf {
                let others: Vec<Tab> = leaf.iter().copied().filter(|other| other != tab).collect();
                match self
                    .company
                    .iter_mut()
                    .find(|(surveyed, _)| surveyed == tab)
                {
                    Some((_, recorded)) => *recorded = others,
                    None => self.company.push((*tab, others)),
                }
            }
        }
    }

    /// The panels a panel shared a leaf with, if the window knows.
    pub fn company_of(&self, tab: Tab) -> Vec<Tab> {
        self.company
            .iter()
            .find(|(surveyed, _)| *surveyed == tab)
            .map(|(_, others)| others.clone())
            .unwrap_or_default()
    }

    /// The company as the workspace file keeps it: names, not panels.
    fn company_slugs(&self) -> BTreeMap<String, Vec<String>> {
        self.company
            .iter()
            .map(|(tab, others)| {
                (
                    tab.slug().to_owned(),
                    others.iter().map(|other| other.slug().to_owned()).collect(),
                )
            })
            .collect()
    }

    /// The company the project remembers, if it has ever said.
    pub fn stored_company(&self) -> Option<BTreeMap<String, Vec<String>>> {
        let workspace = self.workspace.as_ref()?;
        let company = workspace.read_state().company;
        (!company.is_empty()).then_some(company)
    }

    /// Puts the company of a project back. A name this build does not know is left out: it belongs
    /// to a build that does.
    pub fn apply_company(&mut self, company: &BTreeMap<String, Vec<String>>) {
        self.company = company
            .iter()
            .filter_map(|(tab, others)| {
                Some((
                    Tab::of_slug(tab)?,
                    others
                        .iter()
                        .filter_map(|other| Tab::of_slug(other))
                        .collect(),
                ))
            })
            .collect();
    }

    /// The View switches, as the workspace file keeps them: the two the window has now, under
    /// the names it knows them by.
    pub fn view_switches(&self) -> BTreeMap<String, bool> {
        BTreeMap::from([
            ("hidden-files".to_owned(), self.tree.show_hidden),
            ("preview".to_owned(), self.preview_open),
            ("hints".to_owned(), self.hints),
        ])
    }

    /// The View switches the project remembers, if it has ever said.
    pub fn stored_view(&self) -> Option<BTreeMap<String, bool>> {
        let workspace = self.workspace.as_ref()?;
        let view = workspace.read_state().view;
        (!view.is_empty()).then_some(view)
    }

    /// Puts the View switches of a project back. A name this build does not know is left alone:
    /// it belongs to a build that does.
    pub fn apply_view(&mut self, view: &BTreeMap<String, bool>) {
        if let Some(value) = view.get("hidden-files") {
            self.tree.show_hidden = *value;
        }
        if let Some(value) = view.get("preview") {
            self.preview_open = *value;
        }
        if let Some(value) = view.get("hints") {
            self.hints = *value;
        }
    }

    /// The agent that was on duty when the window closed, if the workspace remembers one.
    pub fn stored_agent(&self) -> Option<String> {
        let workspace = self.workspace.as_ref()?;
        workspace.read_state().agent
    }

    /// Puts a panel away: it leaves the dock, and everything behind it — a shell that is still
    /// running, a conversation, the changes of a repository — stays where it was.
    pub fn put_away(&mut self, tab: Tab) {
        if !self.hidden.contains(&tab) {
            self.hidden.push(tab);
            self.status = format!("{} put away", tab.title());
        }
    }

    /// Brings it back, and the workspace remembers that it is on screen.
    pub fn bring_back(&mut self, tab: Tab) {
        let was_hidden = self.hidden.len();
        self.hidden.retain(|hidden| *hidden != tab);
        if self.hidden.len() != was_hidden {
            self.status = format!("{} back on screen", tab.title());
        }
    }

    /// Writes the current project's terminal output and pane layout to `.andy-ide/terminals.json`.
    ///
    /// Called before a project is left and when the window closes. A project whose terminal was
    /// never opened writes nothing; a project whose last terminal was closed by hand writes an
    /// empty state, which clears the saved panes.
    pub fn save_terminals(&mut self) {
        let Some(saved) = self.terminal.snapshot_state() else {
            return;
        };
        let result = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.write("terminals.json", &saved));
        if let Some(Err(error)) = result {
            self.status = format!("cannot save terminals: {error}");
        }
    }

    /// Writes the two file panes into the project's `.andy-ide` directory.
    pub fn save_files(&mut self) {
        let Some(workspace) = self.workspace.as_ref() else {
            return;
        };
        if let Err(error) = self.files.save(workspace) {
            self.status = error;
        }
    }

    /// Loads the panes of the project in front, or starts them at its root.
    pub fn restore_files(&mut self) {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        match self.workspace.as_ref() {
            Some(workspace) => self.files.restore_from(workspace, &root),
            None => self.files.follow_root(&root),
        }
    }

    /// Loads the project's saved terminal panes; the shells start when the panel is next shown.
    pub fn restore_terminals(&mut self) {
        let saved = self.workspace.as_ref().and_then(|workspace| {
            workspace.read::<crate::ui::terminal::SavedTerminals>("terminals.json")
        });
        if let Some(saved) = saved {
            self.terminal.prepare_restore(saved);
        }
    }

    /// Writes the workspace file when it changed, at most every 300 ms unless
    /// `force` is set (used when the window closes).
    pub fn save_workspace(&mut self, layout: Option<String>, now: f64, force: bool) {
        if let Some(layout) = layout {
            self.layout = Some(layout);
        }
        let Some(workspace) = self.workspace.as_ref() else {
            return;
        };
        let state = WorkspaceState {
            tabs: self
                .tabs
                .items()
                .iter()
                .map(|item| item.path.clone())
                .collect(),
            active: self.tabs.active(),
            // The layout is serialized once in a while and kept here between
            // saves, so a save that does not carry one cannot wipe it.
            layout: self.layout.clone(),
            hidden: Some(
                self.hidden
                    .iter()
                    .map(|tab| tab.slug().to_owned())
                    .collect(),
            ),
            // Where the panels stood, for the ones that come back.
            company: self.company_slugs(),
            // The agent that was on duty, so the next launch can open it as though the
            // person had pressed Start the moment the panel was in front of them. Only an
            // agent that has actually been opened counts: a fresh project has not chosen
            // one, and the panel's default name is not a duty to resume.
            agent: self.agent.has_connected().then(|| self.agent.name.clone()),
            // Where each open file was left. Taken from the buffers rather than from the tab in
            // front: every tab has its own caret, and every one of them is what a person comes
            // back to.
            carets: self
                .buffers
                .values()
                .map(|buffer| (buffer.path.clone(), buffer.line_col()))
                .collect(),
            // The View switches are part of the project as much as the panels are: a person who
            // works without hints does not want them back on the next launch.
            view: self.view_switches(),
            session_names: self.agent.session_names.clone(),
            session_ids: self
                .agent
                .session_ids
                .as_ref()
                .map(|ids| ids.iter().cloned().collect()),
            git_repositories: self
                .git
                .repository_descriptors_with_open()
                .into_iter()
                .map(|(entry, open)| ide_core::GitRepositoryState {
                    path: entry.path,
                    kind: match entry.kind {
                        ide_git::discovery::RepositoryKind::Submodule => "submodule".to_owned(),
                        ide_git::discovery::RepositoryKind::Worktree => "worktree".to_owned(),
                        ide_git::discovery::RepositoryKind::Repository => "repository".to_owned(),
                    },
                    parent: entry.parent,
                    manually_added: entry.manually_added,
                    open,
                })
                .collect(),
            contexts: self
                .agent
                .contexts
                .iter()
                .map(|(session, usage)| {
                    let span = ContextSpan {
                        used: usage.used,
                        window: usage.window,
                    };
                    (session.clone(), span)
                })
                .collect(),
        };
        if self.last_state.as_ref() == Some(&state) {
            return;
        }
        if !force && now - self.last_write < 0.3 {
            return;
        }
        match workspace.write_state(&state) {
            Ok(()) => {
                self.last_state = Some(state);
                self.last_write = now;
            }
            Err(error) => self.status = format!("cannot save workspace: {error}"),
        }
    }

    /// Brings a tab to the front, and the view with it.
    ///
    /// Arriving at a tab is arriving at the caret: a caret left below the fold is a caret the
    /// person has to go looking for. Restoring the workspace and opening a file ask the same.
    pub fn focus_tab(&mut self, index: usize) {
        self.tabs.set_active(index);
        let buffer = self
            .tabs
            .items()
            .get(index)
            .and_then(|item| self.buffers.get_mut(&item.buffer_id));
        if let Some(buffer) = buffer {
            buffer.request_reveal();
        }
    }

    /// Opens a file in a tab and activates it, or focuses its existing tab.
    /// Whether a dialog of the window's own covers what is behind it.
    ///
    /// A hint is drawn above everything, because it is about the text the pointer rests on — but a
    /// dialog covers that text, and a card of the hint's own lying over a modal is both a lie about what
    /// is under the pointer and a lid on the dialog's own controls: the click on a switch under the card
    /// went to the card.
    pub fn a_dialog_is_open(&self) -> bool {
        self.settings.open
            || self.folder.open
            || self.naming.is_some()
            || self.prompt.is_some()
            || self.rename.open
            || self.symbols.open
            || self.quick_open.open
    }

    /// Hands the terminal the settings it cannot read for itself: the program a new session runs and
    /// how much it keeps above the screen.
    ///
    /// A shell already running keeps running: the setting is about the next one, and saying so is the
    /// dialog's job, not the panel's.
    pub fn sync_terminal_settings(&mut self) {
        if self.terminal.shell != self.config.terminal_shell {
            self.terminal.shell = self.config.terminal_shell.clone();
        }
        self.terminal.scrollback = self.config.scrollback.max(1);
        // The agent is told the same way, and for the same reason: its worker runs on another thread
        // and reads these two, so the window writes them where the worker looks.
        self.agent.auto_reconnect = self.config.auto_reconnect;
        self.agent.notifications.store(
            self.config.notifications,
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// How a file opened now is indented: the setting the window has at this moment.
    pub fn indent(&self) -> crate::editor::Indent {
        crate::editor::Indent {
            width: self.config.tab_width.max(1) as usize,
            spaces: self.config.indent_with_spaces,
        }
    }

    /// Saves what has edits, when the setting says how often.
    ///
    /// The stamp is the input time, so a window that is not drawing does not save either: an autosave
    /// is a convenience of a window in use, not a service running behind one.
    pub fn autosave_if_due(&mut self, now: f64) {
        let every = self.config.autosave_seconds;
        if every == 0 || now - self.last_autosave < f64::from(every) {
            return;
        }
        self.last_autosave = now;
        if !self.buffers.values().any(|buffer| buffer.is_dirty()) {
            return;
        }
        let saved = self.save_all();
        if saved > 0 {
            self.status = format!("{saved} saved on the way");
        }
    }

    pub fn open_file(&mut self, rel: &Path) {
        if let Some(index) = self.tabs.find(rel) {
            self.focus_tab(index);
            self.status = display_name(rel);
            return;
        }
        // A file outside the project (a dependency's source, a definition in the
        // registry) is opened by its absolute path; everything below joins the
        // root, and joining an absolute path leaves it alone.
        let root = match self.project.as_ref() {
            Some(project) => project.root().to_path_buf(),
            None if rel.is_absolute() => PathBuf::new(),
            None => {
                self.status = "no project open".to_owned();
                return;
            }
        };
        match EditorBuffer::load(&root, rel) {
            Ok(mut buffer) => {
                buffer.indent = self.indent();
                let buffer_id = self.next_buffer_id;
                self.next_buffer_id += 1;
                self.buffers.insert(buffer_id, buffer);
                let index = self.tabs.open(rel.to_path_buf(), buffer_id);
                self.focus_tab(index);
                // The server is warmed as soon as the file is loaded and its language is known — not when the
                // page is drawn, and not at the first question: by the time a person has come to the editor the
                // waiting is behind them, not in front.
                self.warm_the_server();
                self.status = display_name(rel);
                // The project watch does not reach outside the root, so a file from
                // another crate gets its own directory watched; otherwise the editor
                // would show a stale copy forever.
                if rel.is_absolute()
                    && let (Some(watcher), Some(project)) =
                        (self.watcher.as_mut(), self.project.as_ref())
                    && !rel.starts_with(project.root())
                {
                    let _ = ide_core::watch_extra_file(watcher, rel);
                }
            }
            Err(error) => self.status = format!("{error:#}"),
        }
    }

    /// Starts the language server of the project once, if there is one installed.
    ///
    /// Called by the first question about a file, and by the editor warming the server the moment it shows
    /// one; a file no known server handles is left alone, and the handshake happens on the worker thread.
    /// The server as the settings describe it: the same server, with the command and arguments a
    /// person wrote down in place of the built-in ones.
    ///
    /// `LanguageService` keeps a reference to its configuration for as long as the process runs, so
    /// the override cannot be a value on the stack: one instance per distinct setting is handed out
    /// and kept, and editing the setting again replaces that entry instead of adding another.
    pub(crate) fn server_as_configured(
        &mut self,
        server: &'static ide_lsp::ServerConfig,
    ) -> &'static ide_lsp::ServerConfig {
        let Some(setting) = self
            .config
            .servers
            .iter()
            .find(|setting| setting.name == server.name)
        else {
            return server;
        };
        let command = setting.command.trim();
        if command.is_empty() && setting.args.is_empty() {
            return server;
        }
        let command = if command.is_empty() {
            server.command.to_owned()
        } else {
            command.to_owned()
        };
        let args: Vec<String> = if setting.args.is_empty() {
            server.args.iter().map(|arg| (*arg).to_owned()).collect()
        } else {
            setting.args.clone()
        };
        if let Some((known_command, known_args, configured)) =
            self.configured_servers.get(server.name)
            && *known_command == command
            && *known_args == args
        {
            return configured;
        }
        let configured: &'static ide_lsp::ServerConfig =
            Box::leak(Box::new(ide_lsp::ServerConfig {
                name: server.name,
                command: Box::leak(command.clone().into_boxed_str()),
                args: Box::leak(
                    args.iter()
                        .map(|arg| Box::leak(arg.clone().into_boxed_str()) as &'static str)
                        .collect::<Vec<&'static str>>()
                        .into_boxed_slice(),
                ),
                language_id: server.language_id,
                extensions: server.extensions,
                markers: server.markers,
            }));
        self.configured_servers
            .insert(server.name.to_owned(), (command, args, configured));
        configured
    }

    /// Starts the language server again from scratch, for the file in front.
    ///
    /// The recovery of a server that died waits and then gives up; a person who asks does not wait:
    /// whatever the counter says, the client is dropped and the server started now.
    pub fn restart_lsp_now(&mut self) {
        let path = self.active_buffer().map(|buffer| buffer.path.clone());
        self.lsp = None;
        self.recovery = Recovery::default();
        self.lsp_status.clear();
        if let Some(path) = path {
            self.ensure_lsp(&path);
            if self.lsp.is_some() {
                self.replay_documents();
            }
        }
    }

    fn ensure_lsp(&mut self, rel: &Path) {
        if self.lsp.is_some() {
            return;
        }
        // The status line is a record of what was said, not a latch: a note in the project having been
        // found serverless once must not keep the server from starting for the Rust file opened after it.
        let Some(server) = ide_lsp::server_for(rel) else {
            self.lsp_status = format!("no language server for {}", display_name(rel));
            return;
        };
        let server = self.server_as_configured(server);
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        if !ide_lsp::is_installed(server) {
            self.lsp_status = format!("{} is not installed", server.name);
            return;
        }
        // "starting" reads like a thing that has already happened, and a person glancing at the bar cannot
        // tell it from a finished state. "processing" says the process is under way, and the status bar gives
        // it moving dots on top of that. Andy: "во время загрузки анализатора… лучше выдать что-то вроде
        // «analyzer processed...», чтобы было видно, что это длящийся процесс".
        self.lsp_status = format!("{}{PROCESSING}", server.name);
        self.lsp = Some(crate::lsp::LanguageService::start(server, &root));
    }

    /// Starts the language server for the file in front, the moment the file is on screen.
    ///
    /// The server used to be started by the first question — a hint or a jump — so a person's first hover
    /// after coming back to the editor paid the whole cold start of rust-analyzer in silence, and the wait
    /// went with how long ago they had switched to the editor rather than with how long the window had been
    /// up (Andy's report). Warming it here puts that wait behind the reading instead of in front of the
    /// question.
    pub fn warm_the_server(&mut self) {
        if self.lsp.is_some() {
            return;
        }
        let Some(path) = self.active_buffer().map(|buffer| buffer.path.clone()) else {
            return;
        };
        let Some(server) = ide_lsp::server_for(&path) else {
            return;
        };
        // Only where the server has something to work with. A directory of files is not a project, and a
        // server warmed there spends its start-up indexing what it does not answer about.
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        if !ide_lsp::works_in(server, &root) {
            return;
        }
        // Asked once for this server: the attempt is already written in the status line, and a check of
        // whether it is installed would otherwise be a walk of `PATH` on every frame.
        if self.lsp_status.starts_with(server.name) {
            return;
        }
        self.ensure_lsp(&path);
        if self.lsp.is_some() {
            self.replay_documents();
            self.status = self.lsp_status.clone();
        }
    }

    /// Sends the current text of every open document that has unsaved edits.
    ///
    /// Only a text the server has not seen yet is sent: repeating the same
    /// `didChange` every tick kept resetting rust-analyzer's diagnostics, so
    /// after an edit the problems — and the lightbulbs — never caught up.
    pub fn sync_open_documents(&mut self) {
        if self.lsp.is_none() {
            return;
        }
        eprintln!(
            "SYNC check {:?}",
            self.tabs
                .items()
                .iter()
                .map(|it| (
                    it.path.clone(),
                    self.buffers
                        .get(&it.buffer_id)
                        .map(|b| (b.is_dirty(), b.text().len())),
                    self.sent_texts.get(&it.path).map(|t| t.len())
                ))
                .collect::<Vec<_>>()
        );
        let mut sent: Vec<(PathBuf, String)> = Vec::new();
        let jobs: Vec<crate::lsp::Job> = self
            .tabs
            .items()
            .iter()
            .filter_map(|item| {
                let buffer = self.buffers.get(&item.buffer_id)?;
                if !buffer.is_dirty() {
                    return None;
                }
                let text = buffer.text().to_owned();
                if self.sent_texts.get(&item.path) == Some(&text) {
                    return None;
                }
                sent.push((item.path.clone(), text.clone()));
                Some(crate::lsp::Job::Change {
                    path: item.path.clone(),
                    text,
                })
            })
            .collect();
        if let Some(lsp) = self.lsp.as_ref() {
            for job in jobs {
                lsp.send(job);
            }
        }
        if !sent.is_empty() {
            eprintln!(
                "SYNC sent {:?}",
                sent.iter()
                    .map(|(p, t)| (p.clone(), t.len()))
                    .collect::<Vec<_>>()
            );
        }
        for (path, text) in sent {
            self.sent_texts.insert(path, text);
        }
    }

    /// Asks the server where the symbol under the caret is defined.
    ///
    /// The server is started here rather than when a project opens: a project
    /// of text files never pays for one, and a cold rust-analyzer costs a second
    /// or two, which is why it happens on the worker thread while the editor
    /// keeps drawing.
    pub fn goto_definition(&mut self) {
        self.navigate(Navigation::Definition);
    }

    /// Asks the server for every place the symbol under the caret is used.
    pub fn find_references(&mut self) {
        self.navigate(Navigation::References);
    }

    /// Asks the server for the places that implement the trait under the caret.
    pub fn find_implementations(&mut self) {
        self.navigate(Navigation::Implementations);
    }

    /// Asks the server for the places that call the function under the caret.
    pub fn incoming_calls(&mut self) {
        self.navigate(Navigation::IncomingCalls);
    }

    /// Shows the structure of the file in the active tab.
    pub fn file_symbols(&mut self) {
        let Some(buffer) = self.active_buffer() else {
            return;
        };
        let path = buffer.path.clone();
        if !self.start_server_for(&path) {
            return;
        }
        if let Some(lsp) = self.lsp.as_ref() {
            self.status = "looking for symbols...".to_owned();
            lsp.send(crate::lsp::Job::Symbols { path });
        }
    }

    /// Opens the project-symbol search (`Ctrl+Shift+F12`).
    ///
    /// The server is the one that understands the file in front of the user: a
    /// project with two languages has two servers, and asking the wrong one for
    /// workspace symbols answers nothing useful.
    pub fn open_symbol_search(&mut self) {
        let path = self
            .active_buffer()
            .map(|buffer| buffer.path.clone())
            .or_else(|| self.tabs.items().first().map(|item| item.path.clone()));
        let Some(path) = path else {
            self.status = "open a file first: its language picks the server".to_owned();
            return;
        };
        if !self.start_server_for(&path) {
            return;
        }
        self.symbols.open();
        self.status = "type a name: the server searches the project".to_owned();
    }

    /// Sends the query the search has settled on, and asks for the frame that
    /// will be needed when the debounce runs out.
    ///
    /// Called once per frame; `now` is the egui clock. The debounce lives in
    /// [`crate::ui::symbols::SymbolSearch`], so a fast typist costs one request
    /// per pause rather than one per letter.
    pub fn poll_symbol_search(&mut self, now: f64) {
        if !self.symbols.open {
            return;
        }
        if let Some(query) = self.symbols.due(now)
            && let Some(lsp) = self.lsp.as_ref()
        {
            lsp.send(crate::lsp::Job::WorkspaceSymbols { query });
        }
    }

    /// Starts the server for `path` and announces the open documents.
    ///
    /// Returns whether there is a server to ask; when there is not, the status
    /// line already says why.
    fn start_server_for(&mut self, path: &Path) -> bool {
        self.ensure_lsp(path);
        if self.lsp.is_none() {
            self.status = self.lsp_status.clone();
            self.hover_was_held = true;
            return false;
        }
        // The server has just appeared: the symbols written off while it was loading may be asked about now.
        if self.hover_was_held {
            self.hover_was_held = false;
            self.hover.forget_marks();
        }
        // Whatever is already open has to be announced: the server was not there
        // when those tabs were opened.
        self.replay_documents();
        true
    }

    /// Sends a navigation request for the symbol under the caret.
    ///
    /// The question differs; the rest of the way is the same, down to starting
    /// the server and announcing the open documents.
    fn navigate(&mut self, what: Navigation) {
        let Some(buffer) = self.active_buffer() else {
            return;
        };
        let path = buffer.path.clone();
        let position = ide_lsp::byte_to_position(buffer.text(), buffer.caret_byte());

        if !self.start_server_for(&path) {
            return;
        }
        if let Some(lsp) = self.lsp.as_ref() {
            self.status = match what {
                Navigation::Definition => "looking for the definition...".to_owned(),
                Navigation::References => "looking for references...".to_owned(),
                Navigation::Implementations => "looking for implementations...".to_owned(),
                Navigation::IncomingCalls => "looking for the callers...".to_owned(),
            };
            lsp.send(match what {
                Navigation::Definition => crate::lsp::Job::Definition { path, position },
                Navigation::References => crate::lsp::Job::References { path, position },
                Navigation::Implementations => crate::lsp::Job::Implementations { path, position },
                Navigation::IncomingCalls => crate::lsp::Job::IncomingCalls { path, position },
            });
        }
    }

    /// Takes a choice made in the editor's context menu, if there is one.
    ///
    /// The active buffer only: the menu belongs to the file the person is looking at.
    pub fn take_menu_request(&mut self) -> Option<crate::editor::Ask> {
        let buffer_id = self
            .tabs
            .active()
            .and_then(|index| self.tabs.items().get(index))
            .map(|item| item.buffer_id)?;
        self.buffers.get_mut(&buffer_id)?.take_menu_request()
    }

    /// Takes a navigation request left by a Ctrl+Click in the editor.
    pub fn poll_navigation(&mut self) {
        let Some(buffer_id) = self
            .tabs
            .active()
            .and_then(|index| self.tabs.items().get(index))
            .map(|item| item.buffer_id)
        else {
            return;
        };
        // Requests are drained from every buffer: one left in a tab the user
        // switched away from must not fire when they come back to it.
        let mut pending = None;
        for (id, buffer) in self.buffers.iter_mut() {
            if let Some(index) = buffer.take_nav_request()
                && *id == buffer_id
            {
                pending = Some(index);
            }
        }
        let Some(index) = pending else {
            return;
        };
        if let Some(buffer) = self.buffers.get_mut(&buffer_id) {
            buffer.set_caret(index);
        }
        self.goto_definition();
    }

    /// Turns the server's locations into rows of the list.
    ///
    /// Paths are made relative to the project (anything outside it is dropped, as
    /// it cannot be opened here), duplicates are merged, and the rows are ordered
    /// by file and line so the list reads like a search result.
    fn hits_from(&self, locations: Vec<lsp_types::Location>) -> Vec<crate::ui::results::Hit> {
        use crate::ui::results::Hit;

        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return Vec::new();
        };
        let mut hits: Vec<Hit> = Vec::new();
        for location in locations {
            let Some(absolute) = ide_lsp::uri_to_path(&location.uri) else {
                continue;
            };
            let Ok(rel) = absolute.strip_prefix(&root) else {
                continue;
            };
            let hit = Hit::reference(
                rel.to_path_buf(),
                location.range.start.line,
                location.range.start.character,
                self.line_at(rel, location.range.start.line),
            );
            if hits.iter().any(|known| {
                known.path == hit.path && known.line == hit.line && known.character == hit.character
            }) {
                continue;
            }
            hits.push(hit);
        }
        hits.sort_by(|left, right| {
            left.path
                .cmp(&right.path)
                .then(left.line.cmp(&right.line))
                .then(left.character.cmp(&right.character))
        });
        hits
    }

    /// Flattens the server's nested outline into rows, parents before children.
    ///
    /// The list is a flat `selectable_label` per row, so the tree is carried by
    /// the indentation of `depth` rather than by collapsing headers: an outline
    /// of thirty rows is easier to scan than a tree that has to be opened.
    fn outline_of(
        &self,
        from: &Path,
        symbols: &[lsp_types::DocumentSymbol],
    ) -> Vec<crate::ui::results::Hit> {
        use crate::ui::results::{Hit, SymbolKind};

        fn walk(
            symbols: &[lsp_types::DocumentSymbol],
            path: &Path,
            depth: usize,
            rows: &mut Vec<Hit>,
        ) {
            for symbol in symbols {
                rows.push(Hit::symbol(
                    path.to_path_buf(),
                    symbol.selection_range.start.line,
                    symbol.selection_range.start.character,
                    symbol.name.clone(),
                    depth,
                    SymbolKind::from_lsp(symbol.kind),
                ));
                if let Some(children) = &symbol.children {
                    walk(children, path, depth + 1, rows);
                }
            }
        }

        let mut rows = Vec::new();
        walk(symbols, from, 0, &mut rows);
        rows
    }

    /// Turns the server's flat list of project symbols into rows.
    ///
    /// A symbol outside the project keeps its absolute path so that the list can
    /// still open it, the same way a definition outside the project is opened.
    fn workspace_hits(
        &self,
        symbols: Vec<lsp_types::SymbolInformation>,
    ) -> Vec<crate::ui::results::Hit> {
        use crate::ui::results::{Hit, SymbolKind};

        let root = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf());
        let mut rows: Vec<Hit> = Vec::new();
        for symbol in symbols {
            let Some(absolute) = ide_lsp::uri_to_path(&symbol.location.uri) else {
                continue;
            };
            let path = match &root {
                Some(root) => match absolute.strip_prefix(root) {
                    Ok(rel) => rel.to_path_buf(),
                    Err(_) => absolute.clone(),
                },
                None => absolute.clone(),
            };
            rows.push(Hit::symbol(
                path,
                symbol.location.range.start.line,
                symbol.location.range.start.character,
                symbol.name,
                0,
                SymbolKind::from_lsp(symbol.kind),
            ));
        }
        rows.sort_by(|left, right| {
            left.path
                .cmp(&right.path)
                .then(left.line.cmp(&right.line))
                .then(left.character.cmp(&right.character))
        });
        rows
    }

    /// The text of one line: from the buffer when the file is open (it may hold
    /// edits), from disk otherwise.
    fn line_at(&self, rel: &Path, line: u32) -> String {
        let open = self
            .tabs
            .items()
            .iter()
            .find(|item| item.path == rel)
            .and_then(|item| self.buffers.get(&item.buffer_id));
        if let Some(buffer) = open {
            return buffer.line_text(line as usize).to_owned();
        }
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return String::new();
        };
        std::fs::read_to_string(root.join(rel))
            .ok()
            .and_then(|text| text.lines().nth(line as usize).map(str::to_owned))
            .unwrap_or_default()
    }

    /// Tells the server about every open document that it can understand.
    fn replay_documents(&mut self) {
        if self.lsp.is_none() {
            return;
        }
        let mut opened: Vec<(PathBuf, String)> = Vec::new();
        let jobs: Vec<crate::lsp::Job> = self
            .tabs
            .items()
            .iter()
            .filter(|item| ide_lsp::server_for(&item.path).is_some())
            .filter_map(|item| {
                let buffer = self.buffers.get(&item.buffer_id)?;
                let text = buffer.text().to_owned();
                opened.push((item.path.clone(), text.clone()));
                Some(crate::lsp::Job::Open {
                    path: item.path.clone(),
                    text,
                })
            })
            .collect();
        if let Some(lsp) = self.lsp.as_ref() {
            for job in jobs {
                lsp.send(job);
            }
        }
        for (path, text) in opened {
            self.sent_texts.insert(path, text);
        }
    }

    /// Takes what the language server answered since the last frame.
    pub fn poll_lsp(&mut self) {
        // A server that has gone is noticed here, on the frame that would otherwise wait for an answer
        // that can never come: navigation stops silently, and the status bar says nothing about it.
        if self.lsp.as_mut().is_some_and(|lsp| lsp.finished()) {
            self.server_gone();
        }
        self.restart_the_server_if_due();
        let Some(lsp) = self.lsp.as_ref() else {
            return;
        };
        let outcomes = lsp.poll();
        for outcome in outcomes {
            self.apply_outcome(outcome);
        }
    }

    /// The language server has gone: it is dropped, the window says so, and a restart is either
    /// scheduled or refused — a server that dies on start is not started again at the speed of the
    /// display.
    pub(crate) fn server_gone(&mut self) {
        let name = self
            .lsp_status
            .trim_end_matches(PROCESSING)
            .trim()
            .to_owned();
        let name = if name.is_empty() {
            "the language server".to_owned()
        } else {
            name
        };
        self.lsp = None;
        self.lsp_status.clear();
        // Every word the dead server said about the code is about a server nobody can ask again.
        self.hover.forget_marks();
        self.status = match self.recovery.died(Instant::now()) {
            RecoveryNext::After(wait) => format!(
                "{name} stopped \u{2014} bringing it back in {:.1} s",
                wait.as_secs_f32()
            ),
            RecoveryNext::GiveUp => format!(
                "{name} keeps stopping; navigation waits for you to ask about something again"
            ),
        };
    }

    /// Brings the server back when the wait is over: the file in front is what it is started for, and
    /// every open document is announced to it again.
    fn restart_the_server_if_due(&mut self) {
        if self.lsp.is_some() || !self.recovery.take_due(Instant::now()) {
            return;
        }
        let Some(path) = self.active_buffer().map(|buffer| buffer.path.clone()) else {
            return;
        };
        self.ensure_lsp(&path);
        if self.lsp.is_some() {
            self.replay_documents();
        }
    }

    pub(crate) fn apply_outcome(&mut self, outcome: crate::lsp::Outcome) {
        match outcome {
            crate::lsp::Outcome::Ready => {
                // The server is up: whatever died before it was not a loop.
                self.recovery.ready();
                // The server is up. Whatever the status line was waiting for is waited for no longer.
                let said = std::mem::take(&mut self.lsp_status);
                if self.status == said {
                    self.status.clear();
                }
                // A probe that came back empty while the server was still
                // loading its index was not "no fix here": ask again now that
                // it says it is quiet.
                if !self.fix_positions.is_empty() {
                    self.fix_asked.clear();
                    self.fix_answered.clear();
                    self.fix_empty.clear();
                }
            }
            crate::lsp::Outcome::Failed(message) => {
                self.status = message;
                // A failed request leaves the field open with no answer coming:
                // the status line says why, and the modal gets out of the way.
                self.rename.close();
            }
            crate::lsp::Outcome::Hover {
                path,
                line,
                character,
                text,
            } => self.hover.answer(&path, line, character, text),
            crate::lsp::Outcome::Completions {
                path,
                line,
                character,
                items,
            } => self.completion.answer(
                crate::ui::completion::Place {
                    path,
                    line,
                    character,
                },
                items,
            ),
            crate::lsp::Outcome::SignatureHelp { path, line, help } => {
                self.signature.answer(path, line, help)
            }
            crate::lsp::Outcome::Highlights {
                path,
                line,
                character,
                spots,
                failed,
            } => {
                if failed {
                    // The question is put again — after a pause, which `track_highlights` keeps:
                    // the server was busy, which is not the same as "this symbol is used
                    // nowhere", and asking again at once is what keeps it busy.
                    self.highlight_asked = None;
                    self.highlight_failed = true;
                } else {
                    self.highlight_failed_at = None;
                }
                self.apply_highlights(&path, line, character, &spots)
            }
            crate::lsp::Outcome::Rename { new_name, changes } => {
                self.preview_rename(changes, &new_name)
            }
            crate::lsp::Outcome::Formatted { path, edits } => {
                if edits.is_empty() {
                    self.status = format!("{} is already formatted", display_name(&path));
                    return;
                }
                if self.apply_server_edits(&path, &edits) {
                    self.status = format!("formatted {}", display_name(&path));
                } else {
                    self.status = format!("could not format {}", display_name(&path));
                }
            }
            crate::lsp::Outcome::CodeActions {
                path,
                mut actions,
                probe,
                line,
                character,
            } => {
                self.add_own_fixes(&path, line, &mut actions);
                if probe {
                    // An answer about diagnostics the file no longer has is not
                    // an answer for the lines it shows now.
                    let key = (line, character);
                    if self.fix_path.as_ref() != Some(&path) || !self.fix_positions.contains(&key) {
                        return;
                    }
                    if actions.is_empty() {
                        let tries = self.fix_empty.entry(key).or_insert(0);
                        if *tries < 6 {
                            *tries += 1;
                            self.fix_asked.remove(&key);
                            self.fix_answered.remove(&key);
                            return;
                        }
                        self.fix_answered.insert(key);
                        return;
                    }
                    self.fix_empty.remove(&key);
                    self.fix_answered.insert(key);
                    if let Some(buffer) = self.active_buffer() {
                        let text = buffer.text();
                        let offset = ide_lsp::position_to_char(
                            text,
                            lsp_types::Position::new(line, character),
                        );
                        if offset <= text.chars().count() {
                            self.fix_bulbs.insert(offset);
                            self.fix_cache.insert(offset, actions);
                        }
                    }
                    return;
                }
                if actions.is_empty() {
                    self.status = format!("no fixes for {}", display_name(&path));
                    return;
                }
                self.fixes.present(actions);
            }
            crate::lsp::Outcome::NoDefinition { from } => {
                self.status = format!("no definition for the symbol in {}", display_name(&from));
            }
            crate::lsp::Outcome::Symbols { from, symbols } => {
                let hits = self.outline_of(&from, &symbols);
                let count = hits.len();
                if count == 0 {
                    self.status = format!("no symbols in {}", display_name(&from));
                    return;
                }
                self.results
                    .show_symbols(format!("Symbols in {}: {count}", display_name(&from)), hits);
                self.status = format!("{count} symbols in {}", display_name(&from));
            }
            crate::lsp::Outcome::WorkspaceSymbols { query, symbols } => {
                let hits = self.workspace_hits(symbols);
                let count = hits.len();
                // The answer carries its question: a slow server may answer a
                // query the user has already typed past, and that answer must
                // not replace what is on screen.
                self.symbols.apply(&query, hits);
                if self.symbols.open {
                    self.status = format!("{count} symbols match «{query}»");
                }
            }
            crate::lsp::Outcome::Implementations { from, locations } => {
                let hits = self.hits_from(locations);
                let count = hits.len();
                self.results.show_hits(hits);
                self.status = if count == 0 {
                    format!("nothing implements the symbol in {}", display_name(&from))
                } else {
                    format!("{count} implementations")
                };
            }
            crate::lsp::Outcome::IncomingCalls { from, locations } => {
                let hits = self.hits_from(locations);
                let count = hits.len();
                self.results.show_hits(hits);
                self.status = if count == 0 {
                    format!("nothing calls the symbol in {}", display_name(&from))
                } else {
                    format!("{count} callers")
                };
            }
            crate::lsp::Outcome::References { from, locations } => {
                let hits = self.hits_from(locations);
                let count = hits.len();
                self.results.show_hits(hits);
                self.status = if count == 0 {
                    format!("no references to the symbol in {}", display_name(&from))
                } else {
                    format!("{count} references")
                };
            }
            crate::lsp::Outcome::Definitions { from, locations } => {
                let Some(first) = locations.first() else {
                    return;
                };
                let Some(absolute) = ide_lsp::uri_to_path(&first.uri) else {
                    self.status = "the definition is not a file".to_owned();
                    return;
                };
                let root = self
                    .project
                    .as_ref()
                    .map(|project| project.root().to_path_buf());
                // A definition outside the project (a crate in the registry, a
                // dependency of the workspace) is opened all the same: it is
                // the code the user asked to see, and the tab keeps the absolute
                // path, which is what reading and saving use.
                // Inside the project the tab keeps a relative path, like every other
                // tab; outside it keeps the absolute one, which is what reading and
                // saving use.
                let rel = match root
                    .as_ref()
                    .and_then(|root| absolute.strip_prefix(root).ok())
                {
                    Some(rel) => rel.to_path_buf(),
                    None => absolute.clone(),
                };
                let external = rel.is_absolute();
                let text = std::fs::read_to_string(&absolute).unwrap_or_default();
                let byte = ide_lsp::position_to_byte(&text, first.range.start);
                self.open_file(&rel);
                self.place_caret(&rel, byte);
                self.status = if external {
                    format!(
                        "{}:{}:{} (outside the project)",
                        absolute.display(),
                        first.range.start.line + 1,
                        first.range.start.character + 1
                    )
                } else if locations.len() > 1 {
                    format!(
                        "{} definitions, jumped to {}:{}",
                        locations.len(),
                        display_name(&rel),
                        first.range.start.line + 1
                    )
                } else {
                    format!(
                        "{}:{}:{}",
                        display_name(&rel),
                        first.range.start.line + 1,
                        first.range.start.character + 1
                    )
                };
                let _ = from;
            }
            crate::lsp::Outcome::Diagnostics { path, lines } => {
                eprintln!("DIAG outcome {:?} lines={}", path, lines.len());
                let rel = self
                    .project
                    .as_ref()
                    .and_then(|project| path.strip_prefix(project.root()).ok())
                    .map(Path::to_path_buf)
                    .unwrap_or(path);
                if lines.is_empty() {
                    self.diagnostics.remove(&rel);
                } else {
                    self.diagnostics.insert(rel, lines);
                }
            }
        }
    }

    /// Opens a file a terminal link named, at the line it named.
    ///
    /// A compiler prints `src/main.rs:12:5`, and that is where the user wants to be:
    /// the tab opens on the line, not at the top of the file.
    pub fn follow_file_link(&mut self, path: &str, line: u32, column: u32) {
        // A link is followed to be read: the editor comes to the front the way it does when a file
        // is opened from the tree.
        self.editor_asked = true;
        let named = PathBuf::from(path);
        let root = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf());
        let absolute = match (&root, named.is_absolute()) {
            (_, true) => named.clone(),
            (Some(root), false) => root.join(&named),
            (None, false) => {
                self.status = format!("no project: cannot open {path}");
                return;
            }
        };
        let text = match std::fs::read_to_string(&absolute) {
            Ok(text) => text,
            Err(error) => {
                self.status = format!("{}: {error}", absolute.display());
                return;
            }
        };
        let rel = match root
            .as_ref()
            .and_then(|root| absolute.strip_prefix(root).ok())
        {
            Some(rel) => rel.to_path_buf(),
            None => absolute.clone(),
        };
        let position = lsp_types::Position::new(line.saturating_sub(1), column.saturating_sub(1));
        let byte = ide_lsp::position_to_byte(&text, position);
        self.open_file(&rel);
        self.place_caret(&rel, byte);
        self.status = format!("{}:{}:{}", display_name(&rel), line, column);
    }

    /// Puts the caret at a byte offset of a tab, opening it first if needed.
    pub(crate) fn place_caret(&mut self, rel: &Path, byte: usize) {
        let Some(buffer_id) = self
            .tabs
            .items()
            .iter()
            .find(|item| item.path == rel)
            .map(|item| item.buffer_id)
        else {
            return;
        };
        if let Some(buffer) = self.buffers.get_mut(&buffer_id) {
            buffer.set_caret_byte(byte);
            // The view has to show what the jump was for.
            buffer.request_reveal();
        }
    }

    /// The buffer of the active tab.
    pub fn active_buffer(&self) -> Option<&EditorBuffer> {
        let index = self.tabs.active()?;
        let buffer_id = self.tabs.items().get(index)?.buffer_id;
        self.buffers.get(&buffer_id)
    }

    /// The buffer of the active tab, for editing.
    pub fn active_buffer_mut(&mut self) -> Option<&mut EditorBuffer> {
        let index = self.tabs.active()?;
        let buffer_id = self.tabs.items().get(index)?.buffer_id;
        self.buffers.get_mut(&buffer_id)
    }

    /// Line and column of the active caret, for the status bar.
    pub fn caret_position(&self) -> Option<(usize, usize)> {
        self.active_buffer().map(|buffer| {
            let (line, col) = buffer.line_col();
            (line + 1, col + 1)
        })
    }

    /// Shows or hides the blame of the active file.
    ///
    /// The whole file is blamed once and kept: asking about another line of the same
    /// file costs nothing, and asking again for the blame after it has been shown is a
    /// request to hide it.
    pub fn toggle_blame(&mut self) {
        if self.blame.is_some() {
            self.blame = None;
            self.status = "blame hidden".to_owned();
            return;
        }
        let Some(path) = self.active_buffer().map(|buffer| buffer.path.clone()) else {
            self.status = "nothing to blame: no file is open".to_owned();
            return;
        };
        let Some(relative) = self.git.repo_relative(&path) else {
            self.status = "nothing to blame: this project is not a repository".to_owned();
            return;
        };
        let Some(repo) = &self.git.repo else {
            self.status = "nothing to blame: this project is not a repository".to_owned();
            return;
        };
        match repo.blame(&relative) {
            Ok(lines) if lines.is_empty() => {
                self.blame = None;
                self.status = "nothing to blame: the file is not committed".to_owned();
            }
            Ok(lines) => {
                self.blame = Some(BlameView { path, lines });
                self.status = "blame shown".to_owned();
            }
            Err(error) => {
                self.blame = None;
                self.status = format!("{error}");
            }
        }
    }

    /// The blame of the line the caret is on, when it has been asked for.
    pub fn blame_at_caret(&self) -> Option<&ide_git::BlameLine> {
        let view = self.blame.as_ref()?;
        let (line, _) = self.caret_position()?;
        // The blame describes the committed file: once the buffer has been edited the
        // lines have moved and the answer would point at the wrong commits.
        if self
            .tabs
            .active()
            .is_some_and(|index| self.tabs.dirty(index))
        {
            return None;
        }
        if self.active_buffer().map(|buffer| &buffer.path) != Some(&view.path) {
            return None;
        }
        view.lines.get(line.checked_sub(1)?)
    }

    /// Name of the active buffer.s language, if it has one.
    pub fn active_language(&self) -> Option<&'static str> {
        self.active_buffer()
            .and_then(|buffer| buffer.highlighter.as_ref())
            .map(|highlighter| highlighter.language().name())
    }

    /// Saves the active buffer and returns the outcome for the status bar.
    pub fn save_active(&mut self) {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        let Some(index) = self.tabs.active() else {
            return;
        };
        let Some(buffer_id) = self.tabs.items().get(index).map(|item| item.buffer_id) else {
            return;
        };
        let Some(buffer) = self.buffers.get_mut(&buffer_id) else {
            return;
        };
        let path = buffer.path.clone();
        let trim = self.config.trim_trailing_whitespace;
        match buffer.save(&root, trim) {
            Ok(()) => {
                let text = buffer.text().to_owned();
                self.status = format!("saved {}", display_name(&path));
                self.sync_dirty();
                self.sent_texts.insert(path.clone(), text.clone());
                if let Some(lsp) = self.lsp.as_ref() {
                    lsp.send(crate::lsp::Job::Change {
                        path: path.clone(),
                        text: text.clone(),
                    });
                    lsp.send(crate::lsp::Job::Save { path, text });
                }
            }
            Err(error) => self.status = format!("{error:#}"),
        }
    }

    /// Copies each buffer's dirty flag into its tab, so the strip matches.
    pub fn sync_dirty(&mut self) {
        let flags: Vec<(usize, bool)> = self
            .tabs
            .items()
            .iter()
            .map(|item| {
                let dirty = self
                    .buffers
                    .get(&item.buffer_id)
                    .map(EditorBuffer::is_dirty)
                    .unwrap_or(false);
                (item.buffer_id, dirty)
            })
            .collect();
        for (buffer_id, dirty) in flags {
            self.tabs.dirty_flag(buffer_id, dirty);
        }
    }

    /// Closes a tab, asking first when it has unsaved changes.
    pub fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self
            .tabs
            .items()
            .get(index)
            .and_then(|item| self.buffers.get(&item.buffer_id))
            .map(EditorBuffer::is_dirty)
            .unwrap_or(false)
        {
            self.prompt = Some(Prompt::CloseTab { index });
            return;
        }
        self.force_close_tab(index);
    }

    /// Closes a tab whatever it holds.
    pub fn force_close_tab(&mut self, index: usize) {
        let item = self.tabs.items().get(index).map(|item| item.buffer_id);
        let path = self.tabs.items().get(index).map(|item| item.path.clone());
        self.prompt = None;
        if self.tabs.close(index) {
            if let Some(buffer_id) = item {
                self.buffers.remove(&buffer_id);
            }
            // The server stops tracking a file the editor no longer shows.
            if let (Some(lsp), Some(path)) = (self.lsp.as_ref(), path)
                && ide_lsp::server_for(&path).is_some()
            {
                lsp.send(crate::lsp::Job::Close { path });
            }
            self.status = format!("{} tabs", self.tabs.len());
        }
    }

    /// Replaces a buffer with the text on disk, whatever it holds.
    pub fn reload_from_disk(&mut self, rel: &Path) {
        let Some(root) = self
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf())
        else {
            return;
        };
        self.prompt = None;
        let absolute = root.join(rel);
        let Ok(text) = std::fs::read_to_string(&absolute) else {
            self.status = format!("cannot read {}", absolute.display());
            return;
        };
        let Some(buffer_id) = self
            .tabs
            .items()
            .iter()
            .find(|item| item.path == rel)
            .map(|item| item.buffer_id)
        else {
            return;
        };
        if let Some(buffer) = self.buffers.get_mut(&buffer_id) {
            buffer.replace_text(text);
            self.status = format!("{} reloaded from disk", display_name(rel));
        }
        self.sync_dirty();
    }

    /// Applies everything the last frame asked for.
    pub fn apply_pending(&mut self) {
        for action in std::mem::take(&mut self.pending) {
            match action {
                // Everything that arrives here is a person asking to look at a file — quick open, a
                // search hit, a problem, a row of the tree, a file of a commit — so the editor comes
                // forward, the way it does for a row double clicked in the tree. A file opened while
                // putting a project together does not come through here and does not raise the flag:
                // it would otherwise put the editor on top of the layout a project was saved with.
                Action::OpenFile(rel) => {
                    self.editor_asked = true;
                    self.open_file(&rel);
                }
                Action::OpenFileAt(rel, line, character) => {
                    self.editor_asked = true;
                    self.open_file(&rel);
                    // The server counts characters in UTF-16 units, so the column
                    // is turned into a byte offset the same way a request is.
                    let byte = self
                        .active_buffer()
                        .map(|buffer| {
                            ide_lsp::position_to_byte(
                                buffer.text(),
                                lsp_types::Position { line, character },
                            )
                        })
                        .unwrap_or(0);
                    self.place_caret(&rel, byte);
                }
                Action::CloseTab(index) => self.close_tab(index),
                Action::ForceCloseTab(index) => self.force_close_tab(index),
                Action::SaveAndCloseTab(index) => {
                    self.prompt = None;
                    self.save_tab(index);
                    self.force_close_tab(index);
                }
                Action::DeletePath(path) => {
                    self.prompt = None;
                    self.delete_path(&path);
                }
                Action::ForgetProject(path) => {
                    self.prompt = None;
                    self.recent.remove(&path);
                    let _ = self.recent.save(&self.config_dir.join("recent.json"));
                    self.status = format!("{} forgotten", display_name(&path));
                }
                Action::ReloadExternal(path) => self.reload_from_disk(&path),
                Action::KeepMine(path) => {
                    self.prompt = None;
                    self.status = format!(
                        "kept the editor version of {}; save it or reopen it to see the disk one",
                        display_name(&path)
                    );
                }
                Action::SaveAll => {
                    self.save_all();
                }
                Action::Quit => {
                    self.prompt = None;
                    self.quit_decided = true;
                    self.quit_requested = true;
                    self.save_workspace(None, 0.0, true);
                }
                Action::CancelPrompt => self.prompt = None,
            }
        }
    }

    /// Tree options for the current settings.
    pub fn tree_options(&self) -> TreeOptions {
        self.tree.options()
    }
}

/// `$XDG_CONFIG_HOME/andy-ide`, falling back to `~/.config/andy-ide`.
pub(crate) fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("andy-ide")
}

/// The file name of a path, for tab titles and messages.
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The label of one tab, with the tail of the path for a file outside the project.
///
/// Only used when two tabs would otherwise read the same; `tab_labels` decides.
///
/// Inside the project the file name is enough — the tree says where the file is. A
/// file from outside it keeps the tail of its path instead: `mod.rs` appears in a
/// dependency's every directory, and two tabs reading `mod.rs` tell the user nothing
/// about which one they are looking at.
pub fn tab_title(path: &Path, root: Option<&Path>) -> String {
    if !path.is_absolute() || root.is_some_and(|root| path.starts_with(root)) {
        return display_name(path);
    }
    let parts: Vec<String> = path
        .components()
        .filter_map(|part| match part {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts.len() <= 3 {
        return format!("/{}", parts.join("/"));
    }
    parts[parts.len() - 3..].join("/")
}

/// What a tab's hover hint says: a file of the project by its path from the root, a file from
/// outside it by its crate and the path within that crate.
///
/// The case this is for is a dependency's source. A jump into `serde` opens a file under
/// `~/.cargo/registry/src/<registry>/serde-1.0.215/src/lib.rs`, and what a person wants to read
/// there is "serde-1.0.215, src/lib.rs" — not sixty characters of registry hash. A path that fits
/// none of the known shapes keeps its whole path: a crate name guessed out of a directory name
/// would be worse than a long line.
pub fn tab_tip(path: &Path, root: Option<&Path>) -> String {
    if let Some(root) = root
        && let Ok(relative) = path.strip_prefix(root)
    {
        return relative.display().to_string();
    }
    match crate_of_a_dependency(path) {
        Some((krate, inside)) => format!("{krate} · {inside}"),
        None => path.display().to_string(),
    }
}

/// The crate a file outside the project belongs to, and its path within that crate.
///
/// Read from the shape of the path alone — nothing is looked up on disk, so a file that has just
/// been opened from a deleted checkout still says what it is. Three shapes are known: cargo's
/// registry (`…/.cargo/registry/src/<registry>/<crate>-<version>/…`), a git checkout
/// (`…/.cargo/git/checkouts/<repo>-<hash>/<revision>/<crate>/…`, where the revision is stepped
/// over), and the standard library's sources (`…/rustlib/src/rust/library/<crate>/…`). Anything
/// else answers `None`, and the caller shows the whole path.
fn crate_of_a_dependency(path: &Path) -> Option<(String, String)> {
    let parts: Vec<String> = path
        .components()
        .filter_map(|part| match part {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let at = |needle: &[&str]| -> Option<usize> {
        parts.windows(needle.len()).position(|window| {
            window
                .iter()
                .zip(needle)
                .all(|(part, want)| part.as_str() == *want)
        })
    };
    // The crate is the directory the file is under, the rest is its path inside that directory.
    // `crate_at` is where that directory sits, counted from the anchor: a registry keeps the
    // registry's own name between them, a checkout keeps a revision as well, and the standard
    // library's sources keep nothing at all.
    let named = |crate_at: usize| -> Option<(String, String)> {
        (parts.len() > crate_at + 1)
            .then(|| (parts[crate_at].clone(), parts[crate_at + 1..].join("/")))
    };
    if let Some(at) = at(&[".cargo", "registry", "src"])
        && let Some(found) = named(at + 4)
    {
        return Some(found);
    }
    if let Some(at) = at(&[".cargo", "git", "checkouts"])
        && let Some(found) = named(at + 5)
    {
        return Some(found);
    }
    if let Some(at) = at(&["rustlib", "src", "rust", "library"])
        && let Some(found) = named(at + 4)
    {
        return Some(found);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_project_another_window_holds_is_not_opened() {
        // One project, one window: the second window says so and keeps the project it already has,
        // instead of two windows writing the same files.
        let (dir, mut state) = state_with_project();
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("a.txt"), "one\n").unwrap();
        let held = ide_core::ProjectLock::take(other.path()).expect("the other window takes it");

        let was = state
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf());
        state.open_project(other.path());
        assert_eq!(
            state
                .project
                .as_ref()
                .map(|project| project.root().to_path_buf()),
            was,
            "the project in front was replaced by one another window holds"
        );
        assert!(
            state.status.contains("is open in another window"),
            "the window said nothing about why it did not move: {:?}",
            state.status
        );

        // The lock is the whole reason: once the other window lets go, the same call opens it.
        drop(held);
        state.open_project(other.path());
        assert_eq!(
            state
                .project
                .as_ref()
                .map(|project| project.root().to_path_buf()),
            Some(other.path().canonicalize().unwrap()),
            "the project was not opened after the other window let go of it"
        );
        drop(dir);
    }

    pub(crate) fn state_with_project() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        let config_dir = tempfile::tempdir().unwrap();
        let mut state = AppState::with_config_dir(config_dir.path().to_path_buf(), None, None);
        state.open_project(dir.path());
        // The walk happens in a thread; wait for it like the frame loop does.
        for _ in 0..200 {
            if state.index.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            state.poll_index();
        }
        (dir, state)
    }

    #[test]
    fn switching_projects_keeps_each_projects_terminals() {
        let config = tempfile::tempdir().unwrap();
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let mut state = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(old.path().to_path_buf()),
            None,
        );
        state.terminal.shell = "sh".to_owned();
        state.terminal.ensure_started(80, 24);
        state.terminal.write(b"echo OLD-PROJECT-MARK\n").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !state.terminal.contents().contains("OLD-PROJECT-MARK") {
            assert!(
                std::time::Instant::now() < deadline,
                "the old shell said nothing"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        state.open_project(new.path());
        assert_eq!(state.terminal.pane_count(), 0, "old shells are stopped");
        assert!(
            !new.path().join(".andy-ide/terminals.json").exists(),
            "the new project has no terminals yet"
        );
        let saved: crate::ui::terminal::SavedTerminals = serde_json::from_str(
            &std::fs::read_to_string(old.path().join(".andy-ide/terminals.json"))
                .expect("old project saved its terminal"),
        )
        .expect("saved terminal is valid json");
        assert!(saved.panes[0].output.contains("OLD-PROJECT-MARK"));

        state.terminal.ensure_started(80, 24);
        state.terminal.write(b"echo NEW-PROJECT-MARK\n").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !state.terminal.contents().contains("NEW-PROJECT-MARK") {
            assert!(
                std::time::Instant::now() < deadline,
                "the new shell said nothing"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        state.open_project(old.path());
        assert_eq!(state.terminal.pane_count(), 0, "the new shell is stopped");
        state.terminal.ensure_started(80, 24);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let answer = state
                .terminal
                .answer_ipc("tail_lines", &serde_json::json!({ "lines": 200 }))
                .expect("tail_lines");
            let text = answer["text"].as_str().unwrap_or_default();
            if text.contains("OLD-PROJECT-MARK") || std::time::Instant::now() > deadline {
                assert!(text.contains("OLD-PROJECT-MARK"), "{text:?}");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        state.terminal.shutdown();
    }

    #[test]
    fn opening_a_project_builds_the_index_and_clears_tabs() {
        let (dir, state) = state_with_project();
        assert!(state.project.is_some());
        assert_eq!(state.index.as_ref().map(FileIndex::len), Some(1));
        assert_eq!(state.recent.list()[0], dir.path().canonicalize().unwrap());
        assert!(
            dir.path()
                .join(".andy-ide/workspace.json")
                .parent()
                .unwrap()
                .is_dir()
        );
    }

    #[test]
    fn opening_the_same_file_twice_keeps_one_tab() {
        let (_dir, mut state) = state_with_project();
        state.open_file(Path::new("src/main.rs"));
        state.open_file(Path::new("src/main.rs"));
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.status, "main.rs");
    }

    #[test]
    fn missing_directory_reports_instead_of_panicking() {
        let config_dir = tempfile::tempdir().unwrap();
        let mut state = AppState::with_config_dir(config_dir.path().to_path_buf(), None, None);
        state.open_project(Path::new("/nonexistent/andy-ide-test"));
        assert!(state.project.is_none());
        assert!(state.status.contains("cannot open"));
    }
}

#[cfg(test)]
mod workspace_tests {
    use super::*;
    use ide_core::Workspace;

    fn project_with_file() -> (tempfile::TempDir, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(dir.path().join("README.md"), "# hi\n").unwrap();
        let config = tempfile::tempdir().unwrap();
        (dir, config)
    }

    fn wait_for_index(state: &mut AppState) {
        for _ in 0..200 {
            if state.index.is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            state.poll_index();
        }
        panic!("index never arrived");
    }

    #[test]
    fn tabs_and_layout_survive_a_restart() {
        let (project, config) = project_with_file();
        let mut state = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        state.open_file(Path::new("src/main.rs"));
        state.open_file(Path::new("README.md"));
        state.save_workspace(Some("{\"layout\":true}".to_owned()), 10.0, true);

        // A restart is one window ending and another starting: the project's lock goes with the
        // first, and a second window on the same project is refused on purpose.
        drop(state);

        let mut reopened = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        assert_eq!(reopened.tabs.len(), 2);
        assert_eq!(reopened.tabs.active(), Some(1));
        assert_eq!(
            reopened.stored_layout().as_deref(),
            Some("{\"layout\":true}")
        );
        assert_eq!(reopened.status, "README.md");
        wait_for_index(&mut reopened);
    }

    #[test]
    fn vanished_files_are_dropped_on_restore() {
        let (project, config) = project_with_file();
        let mut state = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        state.open_file(Path::new("src/main.rs"));
        state.save_workspace(None, 10.0, true);

        std::fs::remove_file(project.path().join("src/main.rs")).unwrap();
        let reopened = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        assert_eq!(reopened.tabs.len(), 0);
    }

    #[test]
    fn the_file_index_is_cached_for_the_next_start() {
        let (project, config) = project_with_file();
        let mut state = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        wait_for_index(&mut state);
        let cache = project.path().join(".andy-ide/cache/files.json");
        for _ in 0..100 {
            if cache.is_file() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(cache.is_file(), "the walk did not write the cache");

        // A restart is one window ending and another starting: the project's lock goes with the
        // first, and a second window on the same project is refused on purpose.
        drop(state);

        // A second start shows the cached list before the walk finishes.
        let reopened = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        let index = reopened.index.as_ref().expect("index from cache");
        assert_eq!(index.len(), 2);
        assert!(reopened.status.contains("from cache"));
    }

    #[test]
    fn workspace_file_is_written_when_state_changes() {
        let (project, config) = project_with_file();
        let mut state = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(project.path().to_path_buf()),
            None,
        );
        state.open_file(Path::new("README.md"));
        state.save_workspace(None, 5.0, false);

        let workspace = Workspace::open(&project.path().canonicalize().unwrap()).unwrap();
        let stored = workspace.read_state();
        assert_eq!(stored.tabs, vec![PathBuf::from("README.md")]);
        assert_eq!(stored.active, Some(0));
    }
}

/// What opens when nobody said which project to open.
#[cfg(test)]
mod launch_tests {
    use super::*;
    use ide_core::Recent;

    fn remembered(config: &Path, projects: &[&Path]) {
        let mut recent = Recent::default();
        // `add` puts its argument in front, so the caller lists the projects in
        // the order they were opened: the last one ends up newest.
        for project in projects {
            recent.add(project.to_path_buf());
        }
        recent.save(&config.join("recent.json")).unwrap();
    }

    #[test]
    fn a_window_with_nothing_named_opens_no_project_by_itself() {
        // Which project a launch with nothing named opens is decided before the window exists
        // (`ide_core::launch::decide`), because a project another window has must not open a window
        // at all. The window itself only opens what it is given.
        let config = tempfile::tempdir().unwrap();
        let older = tempfile::tempdir().unwrap();
        remembered(config.path(), &[older.path()]);

        let state = AppState::with_config_dir(config.path().to_path_buf(), None, None);

        assert!(
            state.project.is_none(),
            "the window chose a project for itself, which is the launch's decision to make"
        );
    }

    #[test]
    fn a_project_that_is_gone_is_not_opened() {
        // A directory that vanished is not opened into an error nobody can act on: nothing is put in
        // front, and the status line says what happened. (Which remembered project is tried when
        // nothing is named is `ide_core::launch`, checked there.)
        let config = tempfile::tempdir().unwrap();
        let gone = config.path().join("gone");
        std::fs::create_dir(&gone).unwrap();
        std::fs::remove_dir(&gone).unwrap();

        let state =
            AppState::with_config_dir(config.path().to_path_buf(), Some(gone.clone()), None);

        assert!(
            state.project.is_none(),
            "a directory that is gone was opened"
        );
        assert!(
            state.status.contains("cannot open"),
            "the window said nothing about a project it could not open: {:?}",
            state.status
        );
    }

    #[test]
    fn an_explicit_project_wins_over_the_remembered_one() {
        let config = tempfile::tempdir().unwrap();
        let remembered_project = tempfile::tempdir().unwrap();
        let asked = tempfile::tempdir().unwrap();
        remembered(config.path(), &[remembered_project.path()]);

        let state = AppState::with_config_dir(
            config.path().to_path_buf(),
            Some(asked.path().to_path_buf()),
            None,
        );

        let opened = state
            .project
            .as_ref()
            .map(|project| project.root().to_path_buf());
        assert_eq!(
            opened.as_deref(),
            Some(asked.path().canonicalize().unwrap().as_path()),
            "the remembered project overrode the one on the command line"
        );
    }

    #[test]
    fn a_first_launch_starts_with_no_project() {
        let config = tempfile::tempdir().unwrap();
        let state = AppState::with_config_dir(config.path().to_path_buf(), None, None);
        assert!(state.project.is_none(), "a project appeared from nowhere");
    }
}

/// The zoom of the interface, remembered between launches.
#[cfg(test)]
mod zoom_tests {
    use super::*;

    fn config_text(config: &Path) -> String {
        std::fs::read_to_string(config.join("config.toml")).unwrap_or_default()
    }

    #[test]
    fn a_zoom_change_is_written_after_the_delay() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::with_config_dir(dir.path().to_path_buf(), None, None);
        assert_eq!(state.config.font_size, DEFAULT_FONT_SIZE);

        let wait = state.remember_zoom(1.3, 10.0);
        assert!(wait.is_some(), "the write was not scheduled");
        assert_eq!(state.config.font_size, 18.2);
        assert!(
            !config_text(dir.path()).contains("font_size"),
            "the file was written before the delay ran out"
        );

        // The frame that comes after the delay does the write.
        let later = 10.0 + ZOOM_SAVE_DELAY + 0.01;
        assert!(state.remember_zoom(1.3, later).is_none());
        assert!(
            config_text(dir.path()).contains("font_size = 18.2"),
            "the zoom was not written: {}",
            config_text(dir.path())
        );
    }

    #[test]
    fn a_second_change_moves_the_write_forward() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::with_config_dir(dir.path().to_path_buf(), None, None);

        state.remember_zoom(1.1, 0.0);
        // A key pressed again before the delay ran out re-arms the wait: the
        // file is written once the keys have been quiet, not on a fixed clock.
        let second = ZOOM_SAVE_DELAY / 2.0;
        let wait = state.remember_zoom(1.2, second);
        assert_eq!(
            wait,
            Some(std::time::Duration::from_secs_f64(ZOOM_SAVE_DELAY)),
            "the wait was not counted from the last change"
        );
        assert_eq!(state.config.font_size, 16.8);
        assert!(
            !config_text(dir.path()).contains("font_size"),
            "the file was written before the keys went quiet"
        );

        assert!(
            state
                .remember_zoom(1.2, second + ZOOM_SAVE_DELAY + 0.001)
                .is_none()
        );
        assert!(config_text(dir.path()).contains("font_size = 16.8"));
    }

    #[test]
    fn the_same_zoom_asks_for_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::with_config_dir(dir.path().to_path_buf(), None, None);
        // The zoom of the first frame is the configured one, not a change.
        assert!(state.remember_zoom(1.0, 0.0).is_none());
        assert!(state.remember_zoom(1.0, 5.0).is_none());
        assert_eq!(state.config.font_size, DEFAULT_FONT_SIZE);
        assert!(!config_text(dir.path()).contains("font_size"));
    }

    #[test]
    fn a_saved_zoom_comes_back_on_the_next_launch() {
        let dir = tempfile::tempdir().unwrap();
        {
            let mut state = AppState::with_config_dir(dir.path().to_path_buf(), None, None);
            state.remember_zoom(1.5, 0.0);
            assert!(state.remember_zoom(1.5, ZOOM_SAVE_DELAY + 0.01).is_none());
        }
        let again = AppState::with_config_dir(dir.path().to_path_buf(), None, None);
        assert_eq!(again.config.font_size, 21.0);
    }

    #[test]
    fn the_saved_zoom_stays_within_what_the_window_accepts() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::with_config_dir(dir.path().to_path_buf(), None, None);
        state.remember_zoom(9.0, 0.0);
        assert_eq!(state.config.font_size, MAX_ZOOM * DEFAULT_FONT_SIZE);
        state.remember_zoom(0.01, 1.0);
        assert_eq!(state.config.font_size, MIN_ZOOM * DEFAULT_FONT_SIZE);
    }
}

/// The labels of the tab strip.
///
/// A file inside the project is named by its file name — the tree says where it is.
/// Outside it, the name alone is often enough, but `mod.rs` lives in every directory
/// of a dependency, so a name that two tabs share is replaced by the tail of the path.
pub fn tab_labels(paths: &[PathBuf], root: Option<&Path>) -> Vec<String> {
    let names: Vec<String> = paths.iter().map(|path| display_name(path)).collect();
    let mut labels = names.clone();
    for (index, name) in names.iter().enumerate() {
        if names.iter().filter(|other| *other == name).count() > 1 {
            labels[index] = tab_title(&paths[index], root);
        }
    }
    labels
}

#[cfg(test)]
mod highlight_staleness_tests {

    #[test]
    fn an_answer_about_another_text_is_thrown_away() {
        // Andy's report: `pro` typed, `project` taken from the list, both deleted, `pro` typed again —
        // and `pro` was marked as if it were the parameter `project`. The text had changed between the
        // question and the answer, so the old columns pointed into other words.
        let (_dir, mut state) = super::tests::state_with_project();
        let path = state
            .project
            .as_ref()
            .expect("a project")
            .root()
            .join("src/main.rs");
        state.open_file(&path);
        let (line, character) = {
            let buffer = state.active_buffer_mut().expect("the file is open");
            buffer.set_caret(7);
            let (line, character) = buffer.line_col();
            (line as u32, character as u32)
        };

        // The answer is about a text five characters longer than the one on screen now.
        let length_now = state.active_buffer().expect("the file").text().len();
        state.highlight_asked_word = Some((length_now + 5, "main".to_owned()));
        state.apply_highlights(&path, line, character, &[(0, 0, 0, 4)]);
        assert!(
            state
                .active_buffer()
                .expect("the file")
                .occurrences
                .is_empty(),
            "the places of another text were painted over this one"
        );

        // And an answer about this very text is taken, places and all.
        let word = {
            let buffer = state.active_buffer().expect("the file");
            let text = buffer.text().to_owned();
            crate::rename::word_at(&text, buffer.caret_byte())
                .map(|(start, end)| text[start..end].to_owned())
                .unwrap_or_default()
        };
        state.highlight_asked_word = Some((length_now, word));
        state.apply_highlights(&path, line, character, &[(0, 0, 0, 4)]);
        assert!(
            !state
                .active_buffer()
                .expect("the file")
                .occurrences
                .is_empty(),
            "an answer about this very text was thrown away"
        );
    }
}

#[cfg(test)]
mod tab_tip_tests {
    use super::*;

    #[test]
    fn a_file_of_the_project_is_shown_by_its_path_from_the_root() {
        let root = Path::new("/home/andy/projects/RUST/andy-ide");
        let path = root.join("crates/andy-ide/src/app.rs");
        assert_eq!(
            tab_tip(&path, Some(root)),
            "crates/andy-ide/src/app.rs",
            "a file of the project is not named by its path from the root"
        );
    }

    #[test]
    fn a_dependency_is_shown_by_its_crate_and_the_path_inside_it() {
        // The shape cargo keeps a registry crate in: the crate and its version is the directory,
        // the file inside it follows. Nothing is read from disk, so the paths need not exist.
        let registry = Path::new(
            "/home/andy/.cargo/registry/src/index.crates.io-6f17d22bba15001f/serde-1.0.215/src/lib.rs",
        );
        assert_eq!(
            tab_tip(registry, None),
            "serde-1.0.215 · src/lib.rs",
            "a registry dependency is not named by its crate and the path inside it"
        );

        // A git checkout keeps the revision between the checkout and the crate: it is stepped over.
        let checkout = Path::new(
            "/home/andy/.cargo/git/checkouts/tokio-1a2b3c4d5e6f/9f8e7d6c/tokio/src/lib.rs",
        );
        assert_eq!(
            tab_tip(checkout, None),
            "tokio · src/lib.rs",
            "a git dependency is named with its revision instead of its crate"
        );

        // The standard library, which a jump into `Vec` opens.
        let std_src = Path::new(
            "/home/andy/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/lib/rustlib/src/rust/library/core/src/lib.rs",
        );
        assert_eq!(
            tab_tip(std_src, None),
            "core · src/lib.rs",
            "the standard library is not named by its crate"
        );
    }

    #[test]
    fn a_file_that_fits_no_known_shape_keeps_its_whole_path() {
        // Another project's file, and a shape that only looks like cargo's: a name guessed out of a
        // directory would be a lie, so the path is shown as it is.
        assert_eq!(
            tab_tip(Path::new("/tmp/notes.txt"), None),
            "/tmp/notes.txt",
            "an unknown file lost its path"
        );
        assert_eq!(
            tab_tip(
                Path::new("/home/andy/other/registry/src/thing/src/lib.rs"),
                None
            ),
            "/home/andy/other/registry/src/thing/src/lib.rs",
            "a path that only resembles cargo's was read as a dependency"
        );
    }
}
