use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// The Git storage context represented by one Git panel tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepositoryKind {
    Repository,
    Submodule,
    Worktree,
}

/// A repository root and the relation that led the scanner to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryDescriptor {
    pub path: PathBuf,
    pub kind: RepositoryKind,
    pub parent: Option<PathBuf>,
    pub unavailable: bool,
    pub manually_added: bool,
}

impl RepositoryDescriptor {
    pub fn repository(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            kind: RepositoryKind::Repository,
            parent: None,
            unavailable: false,
            manually_added: false,
        }
    }

    pub fn identity(&self) -> &Path {
        &self.path
    }
}

/// Find repository roots below `project_root`, including submodules and linked worktrees.
///
/// The scan is deliberately explicit: callers invoke it on first project load or after the user
/// asks for a rescan. It never walks outside `project_root` while recursively looking for nested
/// repositories, but linked worktrees belonging to a discovered repository are included even when
/// their working directory lives elsewhere.
pub fn scan(project_root: &Path) -> Result<Vec<RepositoryDescriptor>> {
    let project_root = project_root.canonicalize().with_context(|| {
        format!(
            "cannot canonicalize project root {}",
            project_root.display()
        )
    })?;
    let mut found = Vec::new();
    let mut visited = BTreeSet::new();
    scan_directory(&project_root, &project_root, &mut found, &mut visited)?;
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn scan_directory(
    directory: &Path,
    project_root: &Path,
    found: &mut Vec<RepositoryDescriptor>,
    visited: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    let directory = directory
        .canonicalize()
        .with_context(|| format!("cannot canonicalize {}", directory.display()))?;
    if !visited.insert(directory.clone()) {
        return Ok(());
    }

    if let Some(repo) = gix::discover(&directory)
        .ok()
        .filter(|repo| repo.workdir().is_some_and(|workdir| workdir == directory))
    {
        let kind = match repo.kind() {
            gix::repository::Kind::Submodule => RepositoryKind::Submodule,
            gix::repository::Kind::LinkedWorkTree => RepositoryKind::Worktree,
            gix::repository::Kind::Common => RepositoryKind::Repository,
        };
        let parent = found
            .iter()
            .filter(|entry| directory.starts_with(&entry.path) && directory != entry.path)
            .max_by_key(|entry| entry.path.components().count())
            .map(|entry| entry.path.clone());
        add_descriptor(
            found,
            RepositoryDescriptor {
                path: directory.clone(),
                kind,
                parent,
                unavailable: false,
                manually_added: false,
            },
        );
        add_submodules(&repo, &directory, found);
        add_linked_worktrees(&repo, &directory, found);
    }

    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) => {
            if directory == project_root {
                return Err(error).with_context(|| format!("cannot read {}", directory.display()));
            }
            return Ok(());
        }
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_dir() || should_skip(&path) {
            continue;
        }
        scan_directory(&path, project_root, found, visited)?;
    }
    Ok(())
}

fn should_skip(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some(".git" | ".andy-ide" | "target" | "node_modules")
    )
}

fn add_submodules(repo: &gix::Repository, parent: &Path, found: &mut Vec<RepositoryDescriptor>) {
    let Ok(Some(submodules)) = repo.submodules() else {
        return;
    };
    for submodule in submodules {
        let Ok(relative) = submodule.path() else {
            continue;
        };
        let relative = String::from_utf8_lossy(relative.as_ref());
        let path = parent.join(relative.as_ref());
        let canonical = path.canonicalize().unwrap_or(path);
        let unavailable = !canonical.is_dir() || gix::discover(&canonical).is_err();
        add_descriptor(
            found,
            RepositoryDescriptor {
                path: canonical,
                kind: RepositoryKind::Submodule,
                parent: Some(parent.to_owned()),
                unavailable,
                manually_added: false,
            },
        );
    }
}

fn add_linked_worktrees(
    repo: &gix::Repository,
    parent: &Path,
    found: &mut Vec<RepositoryDescriptor>,
) {
    let worktrees = repo.git_dir().join("worktrees");
    let Ok(entries) = fs::read_dir(worktrees) else {
        return;
    };
    for entry in entries.flatten() {
        let admin = entry.path();
        let Ok(gitdir) = fs::read_to_string(admin.join("gitdir")) else {
            continue;
        };
        let target = gitdir
            .trim()
            .strip_prefix("gitdir:")
            .unwrap_or(gitdir.trim())
            .trim();
        let gitdir = PathBuf::from(target);
        let gitdir = if gitdir.is_absolute() {
            gitdir
        } else {
            admin.join(gitdir)
        };
        let Some(worktree) = gitdir.parent() else {
            continue;
        };
        let worktree = worktree
            .canonicalize()
            .unwrap_or_else(|_| worktree.to_owned());
        if worktree != parent {
            add_descriptor(
                found,
                RepositoryDescriptor {
                    path: worktree,
                    kind: RepositoryKind::Worktree,
                    parent: Some(parent.to_owned()),
                    unavailable: false,
                    manually_added: false,
                },
            );
        }
    }
}

fn add_descriptor(found: &mut Vec<RepositoryDescriptor>, descriptor: RepositoryDescriptor) {
    if let Some(existing) = found.iter_mut().find(|entry| entry.path == descriptor.path) {
        existing.parent = existing.parent.clone().or(descriptor.parent);
        existing.kind = descriptor.kind;
        existing.unavailable &= descriptor.unavailable;
        return;
    }
    found.push(descriptor);
}

/// Merge a saved tab list with the result of an explicit discovery pass.
///
/// Saved entries retain their order and identity. New discovered entries are appended. A missing
/// saved path is retained as unavailable; a manually-added path is retained even if it is outside
/// the project scan.
pub fn merge_saved(
    saved: Vec<RepositoryDescriptor>,
    discovered: Vec<RepositoryDescriptor>,
) -> Vec<RepositoryDescriptor> {
    let mut merged = Vec::with_capacity(saved.len() + discovered.len());
    let mut seen = BTreeSet::new();
    let discovered = discovered
        .into_iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect::<std::collections::BTreeMap<_, _>>();
    for mut entry in saved {
        if let Some(found) = discovered.get(&entry.path) {
            let manually_added = entry.manually_added;
            entry = found.clone();
            entry.manually_added = manually_added;
        } else if !entry.path.exists() {
            entry.unavailable = true;
        }
        if seen.insert(entry.path.clone()) {
            merged.push(entry);
        }
    }
    for (path, entry) in discovered {
        if seen.insert(path) {
            merged.push(entry);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_the_project_repository() {
        let dir = tempfile::tempdir().unwrap();
        init_repository(dir.path());

        let found = scan(dir.path()).unwrap();

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, dir.path().canonicalize().unwrap());
        assert_eq!(found[0].kind, RepositoryKind::Repository);
        assert_eq!(found[0].parent, None);
    }

    #[test]
    fn scan_finds_a_nested_repository_without_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        init_repository(dir.path());
        let nested = dir.path().join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        init_repository(&nested);

        let found = scan(dir.path()).unwrap();

        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .any(|entry| entry.path == nested.canonicalize().unwrap())
        );
    }

    #[test]
    fn scan_reports_a_worktree_as_a_separate_repository() {
        let dir = tempfile::tempdir().unwrap();
        init_repository(dir.path());
        commit_file(dir.path(), "README.md", "root");
        let worktree = dir.path().join("../worktree");
        let status = std::process::Command::new("git")
            .args(["worktree", "add", "-b", "feature"])
            .arg(&worktree)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "{}",
            String::from_utf8_lossy(&status.stderr)
        );

        let found = scan(dir.path()).unwrap();

        assert!(
            found.iter().any(|entry| {
                entry.path == worktree.canonicalize().unwrap()
                    && entry.kind == RepositoryKind::Worktree
            }),
            "found: {found:?}, worktree: {}",
            worktree.display()
        );
    }

    #[test]
    fn a_repo_opens_the_exact_worktree_root() {
        let dir = tempfile::tempdir().unwrap();
        init_repository(dir.path());
        commit_file(dir.path(), "README.md", "root");
        let worktree = dir.path().join("../exact-worktree");
        let status = std::process::Command::new("git")
            .args(["worktree", "add", "-b", "exact-feature"])
            .arg(&worktree)
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success());

        let repo = crate::Repo::open(&worktree).unwrap();

        assert_eq!(repo.root(), Some(worktree.canonicalize().unwrap()));
        assert_eq!(repo.branch().as_deref(), Some("exact-feature"));
    }

    #[test]
    fn scan_reports_a_submodule_with_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("parent");
        let submodule_source = dir.path().join("submodule-source");
        let submodule = parent.join("vendor/submodule");
        init_repository(&parent);
        init_repository(&submodule_source);
        commit_file(&submodule_source, "LIBRARY.txt", "library");

        let status = std::process::Command::new("git")
            .args(["-c", "protocol.file.allow=always", "submodule", "add"])
            .arg(&submodule_source)
            .arg(&submodule)
            .current_dir(&parent)
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "{}",
            String::from_utf8_lossy(&status.stderr)
        );
        let status = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "submodule",
            ])
            .current_dir(&parent)
            .status()
            .unwrap();
        assert!(status.success());

        let found = scan(&parent).unwrap();
        let descriptor = found
            .iter()
            .find(|entry| entry.path == submodule.canonicalize().unwrap())
            .unwrap();

        assert_eq!(
            descriptor.kind,
            RepositoryKind::Submodule,
            "found: {found:?}"
        );
        assert_eq!(
            descriptor.parent,
            Some(parent.canonicalize().unwrap()),
            "found: {found:?}"
        );
        assert!(!descriptor.unavailable);
    }

    #[test]
    fn merge_refreshes_a_saved_entry_when_rescan_finds_it_again() {
        let path = PathBuf::from("/project/recovered");
        let saved = vec![RepositoryDescriptor {
            path: path.clone(),
            kind: RepositoryKind::Repository,
            parent: None,
            unavailable: true,
            manually_added: false,
        }];
        let discovered = vec![RepositoryDescriptor {
            path,
            kind: RepositoryKind::Submodule,
            parent: Some(PathBuf::from("/project")),
            unavailable: false,
            manually_added: false,
        }];

        let merged = merge_saved(saved, discovered);

        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].kind, RepositoryKind::Submodule);
        assert_eq!(merged[0].parent, Some(PathBuf::from("/project")));
        assert!(!merged[0].unavailable);
    }

    #[test]
    fn merge_keeps_saved_order_and_unavailable_entries() {
        let root = Path::new("/project");
        let saved = vec![
            RepositoryDescriptor::repository(Path::new("/project/old")),
            RepositoryDescriptor::repository(Path::new("/outside/manual")),
        ];
        let discovered = vec![RepositoryDescriptor::repository(root.join("new"))];

        let merged = merge_saved(saved, discovered);

        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].path, Path::new("/project/old"));
        assert!(merged[0].unavailable);
        assert_eq!(merged[1].path, Path::new("/outside/manual"));
        assert!(merged[1].unavailable);
        assert_eq!(merged[2].path, Path::new("/project/new"));
    }

    fn init_repository(path: &Path) {
        std::fs::create_dir_all(path).unwrap();
        let status = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(path)
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn commit_file(root: &Path, name: &str, contents: &str) {
        std::fs::write(root.join(name), contents).unwrap();
        let status = std::process::Command::new("git")
            .args(["add", name])
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success());
        let status = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "initial",
            ])
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success());
    }
}
