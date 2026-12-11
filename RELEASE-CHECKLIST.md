# RELEASE-CHECKLIST — Chat images: thumbnail in history, click to save full file (card `t_be1d4baa`)

Release-manager's checklist for the chat-images cycle. State of this file: **release ready — gates
green on the merged head** (run 56 prepared the release and routed the red gates; run 59 merged both
rework heads and re-ran the gates). The version, the changelog and the release notes are in place;
the pull request is opened on the gates-green head. Written 2026-12-11, updated the same day.

## 1. The release vehicle

- Repository `/home/andy/projects/RUST/andy-ide`, remote `origin git@github.com:UncleAndy/andy-ide.git`.
- Release branch: `andy-ide/t_be1d4baa-release-chat-images-thumbnail-in-history` (this worktree).
- Branch content: the reviewed cycle head `425060c` (base `6a6b54b` = `origin/main`), merged as a
  fast-forward — byte-identical to what the final review verified — plus the release commits
  (version bump, changelog, release notes, this checklist). The reviewed diff is a prefix of the
  PR diff; nothing the review saw was rewritten.
- The pull request: this branch → `main`, opened by the release stage when the gates are green, body
  = the completion contract (§7). Deployment — the `v0.3.0` tag push that triggers
  `.github/workflows/release.yml` — happens only on the repository owner's explicit command.

## 2. The version — decided by the project's rules

- Rule: Semantic Versioning (the CHANGELOG.md header) over the workspace version
  (`[workspace.package]` in `Cargo.toml`; every crate takes it via `version.workspace = true`).
- Since `0.2.1` the tree gained a user-facing capability (images in the agent chat) → **minor**:
  `0.2.1` → **`0.3.0`**. The two carried agent fixes alone would have been a patch; the feature
  decides the bump, not a feeling of importance.
- Touched, matching the `0.2.1` precedent (commit `0016cdf`): `Cargo.toml`,
  `crates/andy-ide/Cargo.toml` (the three path-dep pins), `flake.nix` (the `buildRustPackage`
  version), `Cargo.lock` (workspace member versions), `CHANGELOG.md` (dated section + link ref),
  `docs/release-notes/0.3.0.md`.

## 3. The changelog — written from the actual changes

The cycle diff `6a6b54b..425060c` (15 files, +3111/−14): the feature commits `387c707` (image
events, cache, thumbnail rendering, save flow), `512965b` (the panel wakes itself),
`a08d2ba` (room for a capped thumbnail), the arbiter-sanctioned harness line `c07bc61`, plus the
pre-cycle fixes `f547701` / `de0196c` that sat in `[Unreleased]` and ride along. Every bullet in
the `0.3.0` section names behavior a frozen test or the reviewed diff pins: the 240 pt cap and the
aspect fit (T1–T3), the SHA-256 content cache (T4–T6) with the 4096 px / 16 Mp / 32 MiB limits
(T12), the save flow with the no-replace write (T7–T9, T11), cancel-writes-nothing (T10), the
named placeholders (T13–T15, T17), the one-image-event wire (T15), the wake and the room
(`a08d2ba`, T16 window half).

## 4. The gates — facts so far

Commands are the project's own release gates from `docs/RELEASE.md`, run under the canonical nix dev
shell, shared `CARGO_TARGET_DIR=/home/hermes/.cache/andy-ide-target`. Run 1 was on the cycle head
`425060c` (same tree modulo the release files, which the gates do not read):

| # | Command | Exit | Facts |
|---|---|---|---|
| G1 | `cargo fmt --check` | **1** | 33 rustfmt hunks: 16 in production files the cycle wrote (`agent.rs` ×2, `images.rs` ×6, `ui/agent.rs` ×8), 17 inside the frozen test files (`image_tests.rs` ×8, `image_gui_tests.rs` ×6, `acp.rs` `image_spec_tests` ×3). Base `6a6b54b` is clean (exit 0, verified). |
| G2 | `cargo clippy --workspace --all-targets -- -D warnings` | **101** | 13 errors, all in cycle code: dead code in `images.rs` (`DECODE_BUDGET_MS`, `FRAME_BUDGET_MS`, `Pending`, `is_pending`, `next_job`, `get`, `decode_attempts`), `collapsible_if` ×7 (`app.rs:354` inside the cycle's inserted wake block, `ui/agent.rs` ×4), `collapsible_match` ×2 (`ui/agent.rs:1823/1828`). |
| G3 | `cargo test --workspace --no-fail-fast -- --skip real_` | not re-run at this head | The tester's runs at this head: workspace 1020 passed / 0 failed, exit 0 (C2); full `-p andy-ide` 706 passed, exit 0 (C9). Re-executed by the release stage on the final head (§8). |
| G4 | `cargo test -p andy-ide --bin andy-ide real_ -- --test-threads=1` | not re-run at this head | Same: re-executed on the final head. |

Logs kept: `/tmp/rel-gates/fmt.log`, `/tmp/rel-gates/clippy.log`, `/tmp/rel-gates/fmt-base.log`.

**Run 2 — merged head `3df6bec` (GREEN, 2026-12-11).** Both rework cards landed (`t_a2dbbb8c` →
`f3e52a6`, `t_a01cab43` → `29b3c99d`) and were merged into this branch (merge commits `158835c`,
`3df6bec`; each lane's files byte-identical to its head, verified by `git diff` per lane). The gates
re-executed under the canonical nix dev shell, shared `CARGO_TARGET_DIR`; logs `/tmp/rel-gates-r59/`:

| # | Command | Exit | Facts |
|---|---|---|---|
| G1 | `cargo fmt --check` | **0** | zero bytes of output — all 33 hunks gone (16 production + 17 frozen-test). |
| G2 | `cargo clippy --workspace --all-targets -- -D warnings` | **0** | no warning or error lines; 6.6 s incremental on the shared cache. |
| G3 | `cargo test --workspace --no-fail-fast -- --skip real_` | **0** | 41 suites, all `ok`; 1010 passed, 0 failed, 0 ignored in scope; the andy-ide bin filtered out exactly the 10 `real_` tests. |
| G4 | `cargo test -p andy-ide --bin andy-ide real_ -- --test-threads=1` | **0** | 9 passed, 0 failed; 1 ignored = the pre-existing `notify::try_the_desk` `#[ignore]` (§5); the known flake `the_uses_of_a_type_are_found_in_the_file` green in the serial run, whole suite 2.52 s — §6 protocol not needed. |

**Run 3 — the pushed head.** The recording commit that adds this table edits only
`RELEASE-CHECKLIST.md`; after committing it, the four gates are re-executed on that exact head so
the pull request's head is the SHA the gates ran on (§7.4). Run 3's outcomes are recorded in the PR
body and in the card's completion record — a head cannot record the results of a run that has not
happened yet.

**Red gates stop the release.** Routed by file ownership, per the conveyor's rules:

- coder card **`t_a2dbbb8c`** — the 16 production fmt hunks and all 13 clippy errors (production
  code; may not touch any frozen file).
- spec-author card **`t_a01cab43`** — the 17 rustfmt hunks inside the frozen test files (only
  spec-author may edit them; mechanical reformat, no assertion change, freeze re-pins from their
  commit).
- Both are linked as parents of this card; the release card resumed when both were done, merged
  their heads and re-ran G1–G4 on the merged head — **both completed 2026-12-11; see Run 2 (green)**.

## 5. What "no test is skipped" means for this release (the accounting)

- The cycle added no `#[ignore]`, no `.skip`, no weakened or removed assertion — the final review
  and triage §6 verified it byte-level.
- The workspace reports `1 ignored`: `notify::try_the_desk::a_real_notification_reaches_the_desk`
  (`#[ignore = "needs the desktop"]`, notify.rs:233) — pre-existing, commit `8957866`, untouched by
  the cycle, the tree's only ignored test.
- The gate's `--skip real_` in G3 is not skipped coverage: the same gate runs every `real_` test
  separately and serialized (G4) — which is also the protocol the known flake needs (§6).

## 6. The known flake — owned by the repository owner

`app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file` (a real rust-analyzer
harness, `app.rs:5149`) is a pre-existing, load-sensitive flake: 5 failures / 8 counted observations
this cycle, green standalone-serial in 0.27 s at the same commit (triage `t_837d646d` §4). If G3/G4
meet it on the final head, the release stage re-runs it serially and records both runs, and the
release proceeds on that documented protocol. Hardening or gating the harness is the owner's call
alone — no cycle card may edit it.

## 7. Completion contract — what closes this card

This card completes only when **all** hold:

1. Both rework cards (`t_a2dbbb8c`, `t_a01cab43`) are done and their heads are merged into the
   release branch; G1–G4 re-run on the merged head all exit 0, recorded here with the exact head
   SHA, the commands and the exit codes.
2. No test skipped: G3+G4 together execute the full suite; the only `ignored` is the pre-existing
   notify.rs one (§5); a flake is handled by §6's protocol and both runs recorded.
3. The release branch is pushed to origin (the release branch only — never `main`, never a tag)
   and the pull request branch → `main` exists, its body carrying this checklist's summary and
   this contract.
4. The PR head is the exact SHA the gates ran on, and the checks on that head are green as this
   repository defines them. `release.yml` triggers on `v*` tags and `workflow_dispatch` only, so no
   CI runs on a PR push: the green checks on the head are the project's own gates (§4) executed
   and recorded on that SHA, plus the PR's mergeable state (no conflicts) verified via the API.
   If the owner wants PR-triggered CI, that is a workflow design change for them to command — not
   something the release stage adds silently.
5. Deployment is **not** part of this card: the tag `v0.3.0` is pushed — and the release workflow
   builds every platform — only on the repository owner's explicit command. RELEASE.md §"The tag"
   is the procedure, for the owner.

## 8. Resume plan (the next run of this card)

1. `kanban_show` both rework cards; merge their heads (branches `wt/t_a2dbbb8c`, `wt/t_a01cab43`)
   into this branch.
2. Re-run G1–G4 on the merged head (fresh `Compiling` lines are the shared-cache sanity check);
   record exit codes in §4 and in the PR body. §6's protocol if the flake appears.
3. Push the release branch only:
   `GIT_SSH_COMMAND='ssh -i ~/.ssh/id_ed25519_github -F /dev/null -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new' git push -u origin andy-ide/t_be1d4baa-release-chat-images-thumbnail-in-history`
   (the stock ssh config is broken in this container — bad permissions on
   `/nix/store/…-systemd…/ssh_config.d/20-systemd-ssh-proxy.conf` — the explicit key works; it
   authenticates as UncleAndy).
4. Open the PR via the REST API (`GITHUB_TOKEN` in `~/.hermes/.env`; repo `UncleAndy/andy-ide`,
   base `main`, head the release branch, body = summary + §7). Never print the token.
5. Verify via the API: the PR exists, is mergeable, and its head SHA equals the gated SHA; record
   the PR URL in §9.
6. Complete the card with this file and the PR URL; the PR's checks-green status is the acceptance
   gate.

## 9. Results

- Merged head SHA: `3df6bec` (merge commits `158835c` + `3df6bec`; coder files identical to `f3e52a6`,
  frozen test files identical to `29b3c99d`, both verified by `git diff` against the lane heads).
- Gates at the merged head: G1 fmt **0** · G2 clippy **0** · G3 suite **0** (1010 passed / 0 failed /
  0 ignored in scope / 41 suites) · G4 real_ **0** (9 passed / 1 pre-existing ignored / flake green
  serial, 2.52 s). Logs: `/tmp/rel-gates-r59/{fmt,clippy,suite,real}.log`.
- Gates at the pushed head (Run 3 = the PR head): outcomes recorded in the PR body and in the card's
  completion record — a frozen head cannot carry the results of a run that postdates it.
- PR URL / head SHA / mergeable: recorded in the run-59 card record (completion summary and metadata),
  for the same reason.
