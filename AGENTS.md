# AGENTS.md — multi-stage development conveyor

This repository is worked by a conveyor of specialist agents rather than one generalist. The rules an executor must obey live in one skill, and that skill is installed in every role profile.

- `executor-conventions` — frozen tests, no weakened assertions, turn budget, blocking a card with a checkable reason, what a test report must contain, and how triage decides who owns a failure.

Load it before starting work. If it cannot be loaded, stop and ask the repository owner for the contract instead of improvising.

The operator's manual of the conveyor is a separate skill, `multiagent-pipeline`: role order, board and cycle commands, model placement, triage of the machinery itself. It is installed in the orchestrator's profile only. An executor neither has it nor needs it, and its absence is never a reason to block a card.

## Repository facts

- Board for this repository: `andy-ide`, one board per repository.
- Repository path: `/home/andy/projects/RUST/andy-ide`; the container sees the same path.
- Freeze zone: every file under `crates/*/tests/**` plus the tests `spec-author` adds in the current cycle. Inline `#[cfg(test)]` blocks stay with `coder`: 59 of 111 `.rs` files carry one, and freezing them literally would hand `spec-author` half the tree.
- Build and test commands: `nix develop --command cargo test` from the workspace root; `nix develop --command cargo check --workspace --all-targets` for a build-only pass. There is no `cargo` outside the dev shell.
- Publishing account: `andy`. The `pre-push` hook allows a push only from this account and refuses every
  other user, agents included; the check is the account, never an environment variable. The owner pushes
  with a plain `git push`.
- A cycle starts only on the owner's go-ahead; roles never start one themselves.
- The board and its cards are the only coordination channel; do not coordinate through chat.

## Keeping this file honest

Anything that belongs to the conveyor in general belongs in the skills, not here. This file carries only what is specific to this repository: the board slug, local paths, and the owner's start rule. Duplicating the skill here would create two sources of truth that drift apart.
