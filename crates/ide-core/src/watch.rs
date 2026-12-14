//! Watching a project directory.
//!
//! The editor has to notice files that change behind its back: a formatter, a
//! git checkout, another editor. The watcher runs in its own thread and reports
//! through a channel, so the drawing code never blocks on the file system.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use anyhow::{Context, Result};
use ignore::WalkBuilder;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// Directories whose changes are never interesting: build output, the git
/// database, and the editor's own state under `.andy-ide`, which is written
/// several times a second and would otherwise flood the queue.
const IGNORED: &[&str] = &["target", ".git", ".andy-ide"];

/// The watcher of one project; keep it alive while the events are wanted.
pub type ProjectWatcher = RecommendedWatcher;

/// A change on disk, with an absolute path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsEvent {
    Created(PathBuf),
    Changed(PathBuf),
    Removed(PathBuf),
}

impl FsEvent {
    pub fn path(&self) -> &Path {
        match self {
            Self::Created(path) | Self::Changed(path) | Self::Removed(path) => path,
        }
    }
}

/// What to do with an open file that changed on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalChange {
    /// Nothing was edited here, so the new text can simply replace the old one.
    Reload,
    /// The buffer holds edits the file on disk does not have: ask the user.
    Prompt,
}

/// A document with unsaved edits is never overwritten silently.
pub fn decide_external_change(is_dirty: bool) -> ExternalChange {
    if is_dirty {
        ExternalChange::Prompt
    } else {
        ExternalChange::Reload
    }
}

/// Starts watching `root` and reports every change through `tx`.
///
/// The returned watcher must stay alive as long as the events are wanted:
/// dropping it stops the watch.
pub fn watch_project(root: &Path, tx: Sender<FsEvent>) -> Result<ProjectWatcher> {
    let root_for_events = root.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        let Ok(event) = result else {
            return;
        };
        for path in event.paths {
            if is_ignored_below(&root_for_events, &path) {
                continue;
            }
            let event = match event.kind {
                EventKind::Create(_) => FsEvent::Created(path),
                EventKind::Modify(_) => FsEvent::Changed(path),
                EventKind::Remove(_) => FsEvent::Removed(path),
                // Access events and the like say nothing about content.
                _ => continue,
            };
            if tx.send(event).is_err() {
                // The receiver is gone; the editor is shutting down.
                return;
            }
        }
    })
    .context("cannot create a file watcher")?;

    // A recursive notify watch walks every directory under the root, including
    // `target`, `.git`, `.andy-ide` and whatever `.gitignore` excludes -- a
    // repository with a build tree or a `node_modules` can spend seconds adding
    // watches to folders whose events are dropped anyway. Walk the tree with the
    // same ignore rules the file index uses and watch only the directories whose
    // files the editor can care about. Each directory is watched shallowly; a
    // directory created later is added by the application on its creation event
    // (`watch_created_directory`).
    watcher
        .watch(root, RecursiveMode::NonRecursive)
        .with_context(|| format!("cannot watch {}", root.display()))?;
    let root_for_walk = root.to_path_buf();
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(false)
        .git_ignore(true)
        .git_exclude(true)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |entry| !is_ignored_below(&root_for_walk, entry.path()));
    for item in builder.build() {
        let Ok(entry) = item else {
            continue;
        };
        if entry.depth() == 0 || !entry.file_type().is_some_and(|file| file.is_dir()) {
            continue;
        }
        // A directory we cannot watch (permissions, a race with its removal) is
        // skipped rather than losing the watch over the rest of the project.
        let _ = watcher.watch(entry.path(), RecursiveMode::NonRecursive);
    }
    Ok(watcher)
}

/// Watches a directory that was created after the project watch was set up.
///
/// The project watch adds a shallow watch to each directory rather than a
/// recursive one over the whole tree, so a directory born later needs its
/// subtree added explicitly. The application calls this on a creation event.
pub fn watch_created_directory(watcher: &mut ProjectWatcher, path: &Path) -> Result<()> {
    if !path.is_dir() || is_ignored(path) {
        return Ok(());
    }
    watcher
        .watch(path, RecursiveMode::Recursive)
        .with_context(|| format!("cannot watch {}", path.display()))
}

/// Whether a path under an ignored directory should be dropped.
fn is_ignored(path: &Path) -> bool {
    path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy();
        IGNORED.contains(&name.as_ref())
    })
}

/// The same rule, counted only from the project root down.
///
/// A project whose own path happens to contain a component named `target` is
/// still a project; only a `target` inside it is build output.
fn is_ignored_below(root: &Path, path: &Path) -> bool {
    match path.strip_prefix(root) {
        Ok(relative) => relative.components().any(|component| {
            let name = component.as_os_str().to_string_lossy();
            IGNORED.contains(&name.as_ref())
        }),
        Err(_) => is_ignored(path),
    }
}

/// Watches one file that lives outside the project.
///
/// Files from other crates are opened now and then — a definition that points into
/// the registry, a file from a sibling project. The project watch does not cover
/// them, so their directory is watched as well, without recursion: the editor only
/// cares about the file it shows.
pub fn watch_extra_file(watcher: &mut ProjectWatcher, path: &Path) -> Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    watcher
        .watch(parent, RecursiveMode::NonRecursive)
        .with_context(|| format!("cannot watch {}", parent.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_output_is_ignored() {
        assert!(is_ignored(Path::new("/p/target/debug/x")));
        assert!(is_ignored(Path::new("/p/.git/index")));
        assert!(is_ignored(Path::new("/p/.andy-ide/workspace.json")));
        assert!(!is_ignored(Path::new("/p/src/main.rs")));
        // A file that merely starts with the name is not the directory.
        assert!(!is_ignored(Path::new("/p/targeted/main.rs")));
    }

    #[test]
    fn the_event_carries_its_path() {
        let event = FsEvent::Changed(PathBuf::from("/p/a.rs"));
        assert_eq!(event.path(), Path::new("/p/a.rs"));
    }
}
