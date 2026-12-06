//! Puts the commit the window was built from into its title.
//!
//! Two rounds in a row went into the same question — "is the window running a build with this change?" —
//! and neither side could answer it from the window itself. `git rev-parse --short HEAD` at build time is
//! enough: a title reading `andy-ide 0.1.0 (3e3f56f)` is not ambiguous, and a title with an older hash is
//! the answer by itself.
//!
//! A build outside the checkout — the flake's sandbox, whose source has no `.git` and needs none — is told
//! the commit instead: `ANDY_IDE_COMMIT` in the environment wins over anything git would say.
use std::process::Command;

fn main() {
    let commit = std::env::var("ANDY_IDE_COMMIT")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(from_git);
    println!("cargo:rustc-env=ANDY_IDE_COMMIT={commit}");
    println!("cargo:rerun-if-env-changed=ANDY_IDE_COMMIT");
    // Committing or switching a branch must rebuild the title even though no source file moved.
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/heads");
}

/// The commit of the checkout the build is made in, when there is one.
fn from_git() -> String {
    Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}
