//! What the Git panels show, kept apart from how they are drawn.
//!
//! The repository is opened once per project and its state is re-read on a timer:
//! a status walk is not free, and a panel that runs it on every frame would eat the
//! idle of an application whose whole point is to stay responsive.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ide_git::discovery::{RepositoryDescriptor, RepositoryKind};
use ide_git::{Area, Branch, Change, Commit, LineMark, Repo};

/// How much history the panel keeps: enough to find yesterday's commit, not the
/// whole of a decade-old repository.
pub const HISTORY: usize = 200;

/// The marks of one file, and the timestamps they were computed against.
///
/// Two stamps, because a file's margin changes when the file is saved and again when
/// it is staged: the index has a timestamp of its own, and either one moving makes the
/// marks stale.
struct MarksEntry {
    file: Option<SystemTime>,
    index: Option<SystemTime>,
    marks: Vec<LineMark>,
}

/// One repository read, made off the UI thread and applied when it arrives.
struct Snapshot {
    changes: Result<Vec<Change>, String>,
    branches: Result<Vec<Branch>, String>,
    commits: Result<Vec<Commit>, String>,
    has_remote: bool,
}

fn snapshot_of(repo: &Repo, check_remote: bool) -> Snapshot {
    Snapshot {
        changes: repo.changes().map_err(|error| format!("{error}")),
        branches: repo.branches().map_err(|error| format!("{error}")),
        commits: repo.log(HISTORY).map_err(|error| format!("{error}")),
        has_remote: check_remote && !repo.remotes().is_empty(),
    }
}

fn read_repository(root: &Path, check_remote: bool) -> Snapshot {
    match Repo::open(root.to_path_buf()) {
        Ok(repo) => snapshot_of(&repo, check_remote),
        Err(_) => {
            let error = "This project is not a repository.".to_owned();
            Snapshot {
                changes: Err(error.clone()),
                branches: Ok(Vec::new()),
                commits: Err(error),
                has_remote: false,
            }
        }
    }
}

/// One diff, ready to be drawn — a working change or a commit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DiffView {
    /// What the diff is of.
    pub title: String,
    /// What it is compared against.
    pub note: String,
    /// The unified diff, whole.
    pub text: String,
    /// The files of a commit, each with its own diff; empty for a working change.
    pub files: Vec<ide_git::CommitFile>,
    /// Which of `files` is on screen.
    pub shown: usize,
}

/// One repository available as a Git panel tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRepositoryTab {
    pub path: PathBuf,
    pub kind: RepositoryKind,
    pub parent: Option<PathBuf>,
    pub unavailable: bool,
    pub manually_added: bool,
    /// Whether this repository is currently shown as a Git tab.
    pub open: bool,
}

impl From<RepositoryDescriptor> for GitRepositoryTab {
    fn from(descriptor: RepositoryDescriptor) -> Self {
        Self {
            path: descriptor.path,
            kind: descriptor.kind,
            parent: descriptor.parent,
            unavailable: descriptor.unavailable,
            manually_added: descriptor.manually_added,
            open: true,
        }
    }
}

impl GitRepositoryTab {
    pub fn descriptor(&self) -> RepositoryDescriptor {
        RepositoryDescriptor {
            path: self.path.clone(),
            kind: self.kind,
            parent: self.parent.clone(),
            unavailable: self.unavailable,
            manually_added: self.manually_added,
        }
    }
}

/// The repository behind the current project, and what it last said.
#[derive(Default)]
pub struct GitState {
    /// Repository tabs discovered or explicitly added for the project.
    pub repositories: Vec<GitRepositoryTab>,
    /// Active repository tab.
    pub active_repository: Option<usize>,
    /// `None` when the project is not inside a repository.
    pub repo: Option<Repo>,
    /// The last read of the work tree, in the order the panel shows it.
    pub changes: Vec<Change>,
    /// The change the panel has selected, by index into `changes`.
    pub selected: Option<usize>,
    /// The local branches, the one checked out first.
    pub branches: Vec<Branch>,
    /// The name being typed for a new branch.
    pub branch_name: String,
    /// The last read of the history, newest first.
    pub commits: Vec<Commit>,
    /// The commit the history panel has selected, by index into `commits`.
    pub commit_selected: Option<usize>,
    /// The diff on screen, once asked for.
    pub diff: Option<DiffView>,
    /// Why the diff could not be made, if it could not.
    pub diff_error: Option<String>,
    /// Whether the diff of what is picked is on screen, under the list. It is a pane of the
    /// panel, not a tab of its own: a diff belongs to the row it was asked from.
    pub diff_open: bool,
    /// Whether the panel shows the history instead of the changes. One tab, two windows onto the
    /// same repository.
    pub history: bool,
    /// The width the list of a commit's files was dragged to, in points: a deep path wants a wide
    /// list and a diff wants the room, and only the person knows which they are reading.
    pub diff_split: Option<f32>,
    /// The last click on a commit: which one, and when.
    ///
    /// A second click on the same row inside the window is a double click, and it is counted here
    /// because egui counts clicks per widget id: a row that is rebuilt every frame is not the same
    /// widget to it, so `response.double_clicked()` never fired on the history list.
    last_click: Option<(String, f64)>,
    /// What went wrong on the last read, if anything.
    pub error: Option<String>,
    /// The message being written for the next commit.
    pub message: String,
    /// What `git` said about the last change it was asked to make.
    pub outcome: Option<String>,
    /// Whether the repository has a remote to fetch from and push to.
    pub has_remote: bool,
    /// The command talking to the remote, if one is running.
    ///
    /// A network command is the one thing here that can take minutes, so it runs on a
    /// thread of its own and the panel stays usable while it does.
    network: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// The work tree of the repository the running network command was started for, so its
    /// answer is never applied to a repository the user switched to while it was in flight.
    network_root: Option<PathBuf>,
    /// What that command is doing, in one word, for the panel to show.
    pub network_busy: Option<&'static str>,
    /// The root this state belongs to, so a second project re-opens it.
    root: Option<std::path::PathBuf>,
    /// Margin marks per file, with the timestamps they were computed at.
    marks: std::collections::HashMap<PathBuf, MarksEntry>,
    /// The repository read running on its own thread, when one is.
    refresh_job: Option<std::sync::mpsc::Receiver<Snapshot>>,
    /// A panel entry or a completed repository action requests one fresh snapshot.
    refresh_requested: bool,
    /// Whether the panel was drawn in the previous frame.
    panel_was_visible: bool,
    /// Whether the panel has been drawn in the current frame.
    panel_seen: bool,
    /// The last open tab was closed; the application removes the Git panel this frame.
    close_panel_requested: bool,
}

impl GitState {
    /// Points the state at a project, opening its repository if it has one.
    ///
    /// Called every frame; only a change of root does any work.
    pub fn follow(&mut self, root: Option<&Path>) {
        let root = root.map(Path::to_path_buf);
        if root == self.root {
            return;
        }
        let switching_project = self.root.is_some();
        self.root = root.clone();
        if switching_project {
            self.repositories.clear();
            self.active_repository = None;
        }
        if let Some(root) = root.as_ref() {
            if self.repositories.is_empty()
                && let Ok(found) = ide_git::discovery::scan(root)
            {
                self.repositories = found.into_iter().map(GitRepositoryTab::from).collect();
            }
            if self.active_repository.is_none()
                && let Some(index) = self.repositories.iter().position(|tab| tab.open)
            {
                self.active_repository = Some(index);
            }
        } else {
            self.repositories.clear();
            self.active_repository = None;
        }
        if let Some(index) = self.active_repository {
            self.repo = self
                .repositories
                .get(index)
                .and_then(|tab| (!tab.unavailable).then(|| Repo::open(&tab.path).ok()))
                .flatten();
        } else {
            self.repo = root.as_deref().and_then(Repo::discover);
        }
        self.has_remote = self
            .repo
            .as_ref()
            .is_some_and(|repo| !repo.remotes().is_empty());
        // An answer for the previous project is of no use to this one.
        self.refresh_job = None;
        self.refresh_requested = true;
        self.panel_was_visible = false;
        self.panel_seen = false;
        self.changes.clear();
        self.commits.clear();
        self.error = None;
        if self.repo.is_none() {
            self.error = Some("This project is not a repository.".to_owned());
        }
    }

    /// Restores the saved repository tabs for a project before the first panel frame.
    pub fn restore_repositories(&mut self, saved: Vec<(RepositoryDescriptor, bool)>) {
        self.repositories = saved
            .into_iter()
            .map(|(descriptor, open)| GitRepositoryTab {
                open,
                ..descriptor.into()
            })
            .collect();
        self.active_repository = self.repositories.iter().position(|tab| tab.open);
    }

    /// Reopens the saved tabs when the Git panel is shown after all tabs were closed.
    /// An empty saved list means this is the first opening, so discover repositories once.
    pub fn ensure_open_repository_tabs(&mut self) {
        if self.repositories.is_empty()
            && let Some(root) = self.root.as_deref()
            && let Ok(found) = ide_git::discovery::scan(root)
        {
            self.repositories = found.into_iter().map(GitRepositoryTab::from).collect();
        }
        if self.repositories.iter().all(|tab| !tab.open) {
            for tab in &mut self.repositories {
                tab.open = true;
            }
        }
        if self.active_repository.is_none()
            && let Some(index) = self.repositories.iter().position(|tab| tab.open)
        {
            self.select_repository(index);
        }
    }

    /// Re-scans the project and merges newly found repositories into the saved tabs.
    pub fn rescan_repositories(&mut self, root: &Path) -> Result<(), String> {
        let discovered = ide_git::discovery::scan(root).map_err(|error| error.to_string())?;
        let saved = self.repository_descriptors();
        let open_paths = self
            .repositories
            .iter()
            .filter(|tab| tab.open)
            .map(|tab| tab.path.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let active_path = self
            .active_repository
            .and_then(|index| self.repositories.get(index))
            .map(|tab| tab.path.clone());
        self.repositories = ide_git::discovery::merge_saved(saved, discovered)
            .into_iter()
            .map(|descriptor| {
                let open = open_paths.contains(&descriptor.path);
                GitRepositoryTab {
                    open,
                    ..descriptor.into()
                }
            })
            .collect();
        self.active_repository = active_path
            .and_then(|path| {
                self.repositories
                    .iter()
                    .position(|tab| tab.open && tab.path == path)
            })
            .or_else(|| self.repositories.iter().position(|tab| tab.open));
        if let Some(index) = self.active_repository {
            self.select_repository(index);
        }
        Ok(())
    }

    /// Adds an explicitly named repository without scanning its parent project.
    pub fn add_repository(&mut self, path: PathBuf) -> Result<(), String> {
        let repo = Repo::open(path.clone()).map_err(|error| error.to_string())?;
        let path = repo
            .root()
            .ok_or_else(|| "repository has no worktree".to_owned())?;
        if let Some(index) = self.repositories.iter().position(|tab| tab.path == path) {
            self.repositories[index].open = true;
            self.select_repository(index);
            return Ok(());
        }
        self.repositories.push(GitRepositoryTab {
            path,
            kind: RepositoryKind::Repository,
            parent: None,
            unavailable: false,
            manually_added: true,
            open: true,
        });
        self.select_repository(self.repositories.len() - 1);
        Ok(())
    }

    /// Closes a repository tab without forgetting it from the saved project list.
    pub fn remove_repository(&mut self, index: usize) {
        let Some(tab) = self.repositories.get_mut(index) else {
            return;
        };
        tab.open = false;
        let was_in_front = self.active_repository == Some(index);
        if was_in_front {
            self.active_repository = None;
        }
        if !was_in_front && self.repositories.iter().any(|tab| tab.open) {
            // Closing a tab behind the one in front leaves the one in front where it is.
            return;
        }
        if let Some(next) = self.repositories.iter().position(|tab| tab.open) {
            self.select_repository(next);
        } else {
            self.repo = None;
            self.changes.clear();
            self.commits.clear();
            self.refresh_job = None;
            self.refresh_requested = false;
            self.close_panel_requested = true;
        }
    }

    /// Takes the request raised when closing the last visible repository tab.
    pub fn take_close_panel_request(&mut self) -> bool {
        std::mem::take(&mut self.close_panel_requested)
    }

    /// Returns the saved tab descriptors in display order.
    pub fn repository_descriptors(&self) -> Vec<RepositoryDescriptor> {
        self.repositories
            .iter()
            .map(GitRepositoryTab::descriptor)
            .collect()
    }

    /// Returns saved descriptors together with whether each tab is open.
    pub fn repository_descriptors_with_open(&self) -> Vec<(RepositoryDescriptor, bool)> {
        self.repositories
            .iter()
            .map(|tab| (tab.descriptor(), tab.open))
            .collect()
    }

    /// Switches the active Git tab and opens that exact repository root.
    pub fn select_repository(&mut self, index: usize) {
        let Some(tab) = self.repositories.get(index).cloned() else {
            return;
        };
        if !tab.open {
            return;
        }
        self.active_repository = Some(index);
        self.repo = if tab.unavailable {
            None
        } else {
            Repo::open(&tab.path).ok()
        };
        self.has_remote = self
            .repo
            .as_ref()
            .is_some_and(|repo| !repo.remotes().is_empty());
        self.refresh_job = None;
        self.refresh_requested = true;
        self.panel_seen = false;
        self.panel_was_visible = false;
        self.changes.clear();
        self.commits.clear();
        self.selected = None;
        self.commit_selected = None;
        self.diff = None;
        self.diff_error = None;
        // Everything read or typed for the previous repository belongs to that repository: a
        // branch list, a half-typed branch name, a commit message or an outcome shown over the
        // new tab would offer the new repository the previous one's answers.
        self.branches.clear();
        self.branch_name.clear();
        self.message.clear();
        self.outcome = None;
        self.error = self
            .repo
            .is_none()
            .then(|| "This repository is unavailable.".to_owned());
    }

    /// Starts a new frame. The active Git panel calls [`Self::refresh_on_panel`] once below.
    pub fn begin_frame(&mut self) {
        self.panel_seen = false;
    }

    /// Records whether the Git panel was visible, so the next frame can detect re-entry.
    pub fn finish_frame(&mut self) {
        self.panel_was_visible = self.panel_seen;
    }

    /// Polls background work; returns whether that work is still in flight.
    pub fn poll(&mut self) -> bool {
        self.poll_network();
        self.poll_refresh();
        self.network.is_some() || self.refresh_job.is_some()
    }

    /// Whether a repository read is still on its way.
    #[cfg(test)]
    pub fn is_refreshing(&self) -> bool {
        self.refresh_job.is_some() || self.refresh_requested
    }

    /// Refreshes once when the Git panel becomes visible in this frame, off the UI thread.
    pub fn refresh_on_panel(&mut self) {
        self.ensure_open_repository_tabs();
        self.poll();
        if !self.panel_seen {
            if !self.panel_was_visible {
                self.start_refresh();
            }
            self.panel_seen = true;
        }
    }

    /// Starts a repository read on its own thread. Entering a panel must not wait for a status
    /// walk over a large work tree, so the previous snapshot stays on screen until the answer lands.
    fn start_refresh(&mut self) {
        self.refresh_requested = true;
        self.start_refresh_if_idle();
    }

    fn start_refresh_if_idle(&mut self) {
        if self.refresh_job.is_some() || !self.refresh_requested {
            return;
        }
        let Some(root) = self.repo.as_ref().and_then(Repo::root) else {
            self.refresh_requested = false;
            return;
        };
        self.refresh_requested = false;
        let check_remote = !self.has_remote;
        let (sender, receiver) = std::sync::mpsc::channel();
        self.refresh_job = Some(receiver);
        std::thread::spawn(move || {
            let _ = sender.send(read_repository(&root, check_remote));
        });
    }

    fn poll_refresh(&mut self) {
        let Some(receiver) = &self.refresh_job else {
            return;
        };
        let snapshot = match receiver.try_recv() {
            Ok(snapshot) => snapshot,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.refresh_job = None;
                self.error = Some("the repository read went away without an answer".to_owned());
                return;
            }
        };
        self.refresh_job = None;
        self.apply_snapshot(snapshot);
        if self.refresh_requested {
            self.start_refresh_if_idle();
        }
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        match snapshot.changes {
            Ok(changes) => {
                self.changes = changes;
                self.error = None;
                // A row that is gone takes the selection with it: an index that points
                // past the end would open whatever slid into its place.
                if self
                    .selected
                    .is_some_and(|index| index >= self.changes.len())
                {
                    self.selected = None;
                    self.diff = None;
                }
            }
            Err(error) => self.error = Some(error),
        }
        if let Ok(branches) = snapshot.branches {
            self.branches = branches;
        }
        // Asked until the answer is yes: a project cloned in a terminal while the
        // window was open gets its buttons without a restart.
        if !self.has_remote {
            self.has_remote = snapshot.has_remote;
        }
        match snapshot.commits {
            Ok(commits) => {
                self.commits = commits;
                if self
                    .commit_selected
                    .is_some_and(|index| index >= self.commits.len())
                {
                    self.commit_selected = None;
                }
            }
            Err(error) => self.error = Some(error),
        }
    }

    /// Re-reads one requested repository snapshot synchronously. Used by actions whose effect must
    /// be visible immediately and by tests; switching a panel uses `refresh_on_panel` instead.
    pub fn refresh(&mut self, force: bool) {
        self.poll_network();
        if !force && !self.refresh_requested {
            return;
        }
        let Some(repo) = &self.repo else {
            return;
        };
        self.refresh_job = None;
        self.refresh_requested = false;
        let snapshot = snapshot_of(repo, !self.has_remote);
        self.apply_snapshot(snapshot);
    }

    /// Whether a click on the commit with this id is the second of a double click.
    ///
    /// The window is the one the desktop uses; a third click starts counting again, so a triple click
    /// is one double click and one single, not two doubles.
    pub fn clicked_twice(&mut self, id: &str, now: f64) -> bool {
        const WINDOW: f64 = 0.4;
        let twice = self
            .last_click
            .as_ref()
            .is_some_and(|(last, at)| last == id && now - at <= WINDOW);
        self.last_click = if twice {
            None
        } else {
            Some((id.to_owned(), now))
        };
        twice
    }

    /// The staged half of the list.
    pub fn staged(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|c| c.area == Area::Staged)
    }

    /// The half that is only on disk.
    pub fn worktree(&self) -> impl Iterator<Item = &Change> {
        self.changes.iter().filter(|c| c.area == Area::Worktree)
    }

    /// The changes in the order the panel draws them: the index first, then the work tree.
    ///
    /// One order for the list and for the selection, because the two used to differ: `changes` is
    /// sorted by path and the panel draws two blocks, so the row under the cursor was not the
    /// change at that index, and `Stage` could put a file other than the one that was clicked
    /// into the index. Drawing and choosing now read the same list.
    pub fn listed(&self) -> Vec<Change> {
        let mut listed: Vec<Change> = Vec::with_capacity(self.changes.len());
        for area in [Area::Staged, Area::Worktree] {
            listed.extend(
                self.changes
                    .iter()
                    .filter(|change| change.area == area)
                    .cloned(),
            );
        }
        listed
    }

    /// The change under the selection, if it is still there.
    pub fn selected_change(&self) -> Option<Change> {
        self.listed().into_iter().nth(self.selected?)
    }

    /// Puts the selection back on a path, wherever the list has it now.
    fn keep_selected(&mut self, path: &Path) {
        self.selected = self.listed().iter().position(|change| change.path == path);
    }

    /// Reads the diff of the selected change into `diff`.
    ///
    /// Kept apart from the panel so the window can ask for it from a key press and
    /// the panel only draws what arrived.
    pub fn open_selected_diff(&mut self) {
        let Some(change) = self.selected_change() else {
            return;
        };
        let Some(repo) = &self.repo else {
            return;
        };
        let side = change.side();
        match repo.diff(&change.path, side) {
            Ok(file) => {
                self.diff = Some(DiffView {
                    title: file.path.display().to_string(),
                    note: match file.side {
                        ide_git::Side::Staged => "against HEAD".to_owned(),
                        ide_git::Side::Worktree => "against the index".to_owned(),
                    },
                    text: file.unified,
                    files: Vec::new(),
                    shown: 0,
                });
                self.diff_error = None;
                self.diff_open = true;
            }
            Err(error) => {
                self.diff = None;
                self.diff_error = Some(format!("{error}"));
            }
        }
    }

    /// Reads the files of the selected commit, each with its own diff, into `diff`.
    pub fn open_selected_commit(&mut self) {
        let Some(commit) = self
            .commit_selected
            .and_then(|index| self.commits.get(index))
            .cloned()
        else {
            return;
        };
        let Some(repo) = &self.repo else {
            return;
        };
        match repo.commit_files(&commit.id) {
            Ok(files) => {
                // The whole is kept beside the parts: the pane shows one file's lines, and
                // anything that asks the commit for its diff as one string still has it.
                let text: String = files.iter().map(|file| file.text.as_str()).collect();
                self.diff = Some(DiffView {
                    title: format!("{} {}", commit.short, commit.summary),
                    note: commit.author,
                    text,
                    files,
                    shown: 0,
                });
                self.diff_error = None;
                self.diff_open = true;
            }
            Err(error) => {
                self.diff = None;
                self.diff_error = Some(format!("{error}"));
            }
        }
    }

    /// The margin marks of a file the editor has open, computed once per save.
    ///
    /// The path is the one a tab carries — relative to the project — and the repository
    /// may sit above the project, so the two are joined before asking.
    pub fn marks(&mut self, path: &Path) -> &[LineMark] {
        let (file, index) = self.stamps(path);
        let fresh = self
            .marks
            .get(path)
            .is_some_and(|entry| entry.file == file && entry.index == index);
        if !fresh {
            let marks = match (&self.repo, self.repo_relative(path)) {
                (Some(repo), Some(relative)) => repo.changed_lines(&relative).unwrap_or_default(),
                _ => Vec::new(),
            };
            self.marks
                .insert(path.to_path_buf(), MarksEntry { file, index, marks });
        }
        self.marks
            .get(path)
            .map(|entry| entry.marks.as_slice())
            .unwrap_or(&[])
    }

    /// The stamps the marks are computed against: the file's and the index's.
    fn stamps(&self, path: &Path) -> (Option<SystemTime>, Option<SystemTime>) {
        let Some(root) = &self.root else {
            return (None, None);
        };
        let modified = |path: &Path| {
            std::fs::metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
        };
        let file = modified(&root.join(path));
        let index = self
            .repo
            .as_ref()
            .and_then(Repo::root)
            .map(|repo_root| modified(&repo_root.join(".git/index")))
            .unwrap_or(None);
        (file, index)
    }

    /// A tab's path, as the repository spells it.
    pub(crate) fn repo_relative(&self, path: &Path) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        let repo_root = self.repo.as_ref()?.root()?;
        let full = root.join(path);
        let full = full.canonicalize().unwrap_or(full);
        let repo_root = repo_root.canonicalize().unwrap_or(repo_root);
        full.strip_prefix(&repo_root).ok().map(Path::to_path_buf)
    }

    /// The branch name to put in the title, when there is one.
    pub fn branch(&self) -> Option<String> {
        self.repo.as_ref().map(Repo::head_label)
    }

    /// Starts a repository in the project root, when the project has none.
    ///
    /// The root is dropped first so that `follow` does real work: it exists to notice a
    /// change of project, and the project has not changed — only become a repository.
    pub fn init_repository(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let result = ide_git::init(&root);
        self.root = None;
        self.follow(Some(&root));
        self.outcome = Some(match result {
            Ok(said) => said,
            Err(error) => format!("{error}"),
        });
        self.refresh(true);
    }

    /// Asks the remote what it has, without touching the work tree.
    pub fn fetch(&mut self) {
        self.request_network("fetching", |repo| repo.fetch());
    }

    /// Moves the current branch forward to its remote, and only forward.
    pub fn pull(&mut self) {
        self.request_network("pulling", |repo| repo.pull());
    }

    /// Sends the current branch to its remote.
    pub fn push(&mut self) {
        self.request_network("pushing", |repo| repo.push());
    }

    /// Runs one command against the remote on a thread, keeping the panel alive.
    ///
    /// One at a time: a second fetch started while the first is in flight would ask the
    /// remote the same question twice and race with it for the answer.
    fn request_network(
        &mut self,
        doing: &'static str,
        operation: fn(&Repo) -> anyhow::Result<String>,
    ) {
        if self.network.is_some() {
            return;
        }
        let Some(root) = self.repo.as_ref().and_then(Repo::root) else {
            return;
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        self.network = Some(receiver);
        self.network_root = Some(root.clone());
        self.network_busy = Some(doing);
        self.outcome = None;
        std::thread::spawn(move || {
            // Opened by its own work tree, not discovered from the project root: the repository
            // in front may be one the project does not contain.
            let result = Repo::open(root)
                .map_err(|error| format!("{error}"))
                .and_then(|repo| operation(&repo).map_err(|error| format!("{error}")));
            // The receiver may be gone because the project was closed; the answer is
            // then of no use to anybody.
            let _ = sender.send(result);
        });
    }

    /// Takes the answer of a finished network command, if there is one.
    fn poll_network(&mut self) {
        let Some(receiver) = &self.network else {
            return;
        };
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("the git command went away without an answer".to_owned())
            }
        };
        self.network = None;
        self.network_busy = None;
        let started_for = self.network_root.take();
        let current = self.repo.as_ref().and_then(Repo::root);
        if started_for.is_some() && started_for != current {
            // The user switched to another repository while the command was in flight: the
            // answer belongs to the repository it was asked from, not the one on screen now.
            return;
        }
        match answer {
            Ok(said) => self.outcome = Some(said),
            Err(error) => self.outcome = Some(error),
        }
        // Whatever happened, the remote may have moved `HEAD`, the index or the refs.
        self.refresh(true);
    }

    /// Moves `HEAD` to another branch, and says what `git` answered.
    pub fn switch_to(&mut self, name: &str) {
        let name = name.to_owned();
        self.apply(|repo| repo.switch_to(&name), "switched");
    }

    /// Starts a branch at `HEAD` with the name in the field.
    pub fn create_branch(&mut self) {
        let name = self.branch_name.clone();
        if self.apply(|repo| repo.create_branch(&name), "created") {
            self.branch_name.clear();
        }
    }

    /// Puts the selected change into the index.
    pub fn stage_selected(&mut self) {
        let Some(change) = self.selected_change() else {
            return;
        };
        self.apply(|repo| repo.stage(&change.path), "staged");
        // The row moves into the index — a lower-case letter and a green line — and the selection
        // goes with it: a file that changes group and leaves the cursor behind reads as if
        // nothing had happened.
        self.keep_selected(&change.path);
    }

    /// Takes the selected change out of the index again.
    pub fn unstage_selected(&mut self) {
        let Some(change) = self.selected_change() else {
            return;
        };
        self.apply(|repo| repo.unstage(&change.path), "unstaged");
        self.keep_selected(&change.path);
    }

    /// Puts every change into the index.
    pub fn stage_all(&mut self) {
        self.apply(|repo| repo.stage_all(), "staged everything");
    }

    /// Commits the index with the message in the field.
    pub fn commit(&mut self) {
        let message = self.message.clone();
        let outcome = self.apply(|repo| repo.commit(&message), "committed");
        if outcome {
            self.message.clear();
            self.diff = None;
            self.selected = None;
        }
    }

    /// Runs one operation, re-reads the repository whatever happened, and keeps what
    /// `git` said.
    ///
    /// The re-read is unconditional on purpose: a refused commit still may have
    /// changed the index (a hook that formats files, for instance), and a panel that
    /// showed the state from before would be lying about what is staged.
    fn apply(
        &mut self,
        operation: impl FnOnce(&Repo) -> anyhow::Result<String>,
        done: &str,
    ) -> bool {
        let Some(repo) = &self.repo else {
            return false;
        };
        let result = operation(repo);
        self.refresh(true);
        match result {
            Ok(said) => {
                self.outcome = Some(if said.trim().is_empty() {
                    format!("{done}.")
                } else {
                    said.trim().to_owned()
                });
                true
            }
            Err(error) => {
                self.outcome = Some(format!("{error}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unavailable_tab(path: &str) -> GitRepositoryTab {
        GitRepositoryTab {
            path: PathBuf::from(path),
            kind: RepositoryKind::Repository,
            parent: None,
            unavailable: true,
            manually_added: false,
            open: true,
        }
    }

    #[test]
    fn close_last_repository_keeps_tab_and_requests_panel_close() {
        let mut state = GitState {
            repositories: vec![unavailable_tab("/tmp/repository")],
            active_repository: Some(0),
            ..GitState::default()
        };

        state.remove_repository(0);

        assert_eq!(state.repositories.len(), 1);
        assert!(!state.repositories[0].open);
        assert_eq!(state.active_repository, None);
        assert!(state.take_close_panel_request());
    }

    #[test]
    fn opening_again_reopens_saved_repository_tabs() {
        let mut state = GitState {
            repositories: vec![GitRepositoryTab {
                open: false,
                ..unavailable_tab("/tmp/repository")
            }],
            ..GitState::default()
        };

        state.ensure_open_repository_tabs();

        assert!(state.repositories[0].open);
        assert_eq!(state.active_repository, Some(0));
    }
}
