# AGENTS.md — multi-stage development conveyor

This repository is worked by a conveyor of specialist agents rather than one generalist. The rules are not repeated here: they live in two skills, which every role profile has installed.

- `multiagent-pipeline` — role order, the artifact each stage owes, gates, ownership of files, cycle and board commands, failure triage, known pitfalls.
- `executor-conventions` — what an executor must obey: frozen tests, no weakened assertions, turn budget, blocking a card with a checkable reason, what a test report must contain.

Load them before starting work. If your agent cannot load skills, ask the repository owner for the contract first and do not improvise it.

## Repository facts

- Board for this repository: `andy-ide`, one board per repository.
- Repository path: `/home/andy/projects/RUST/andy-ide`; the container sees the same path.
- Freeze zone: every file under `crates/*/tests/**` plus the tests `spec-author` adds in the current cycle. Inline `#[cfg(test)]` blocks stay with `coder`: 59 of 111 `.rs` files carry one, and freezing them literally would hand `spec-author` half the tree.
- Build and test commands: `nix develop --command cargo test` from the workspace root; `nix develop --command cargo check --workspace --all-targets` for a build-only pass. There is no `cargo` outside the dev shell.
- A cycle starts only on the owner's go-ahead; roles never start one themselves.
- The board and its cards are the only coordination channel; do not coordinate through chat.

## Keeping this file honest

Anything that belongs to the conveyor in general belongs in the skills, not here. This file carries only what is specific to this repository: the board slug, local paths, and the owner's start rule. Duplicating the skill here would create two sources of truth that drift apart.
