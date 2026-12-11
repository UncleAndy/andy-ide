# Test-run log — t_51f5847e (coder, attempt 4)

Branch: `andy-ide/t_51f5847e-implementation-chat-images-thumbnail-in`
Commits in this work: `387c707` (C1–C6 implementation), `512965b` (agent panel wakes itself
when the conversation grows + save-form dead-assignment fix). `git status --short` — clean
except this log file (nothing committed unfinished).
`git diff --stat HEAD -- '*test*'` — **empty** (no test file touched, freeze zone intact).
`git log --oneline -3` — see branch.

Gate commands (canonical: `nix develop --command cargo test`, from the worktree):

1. `nix develop --command bash -c 'cargo test -p ide-agents --offline'`
   - exit 0 — `36 + 0 + 19 + 17 + 1 + 0` passed across the test targets; **0 failed**.
   - `acp::image_spec_tests::an_image_chunk_answers_as_one_image_event` green (T15).

2. `nix develop --command bash -c 'cargo test -p andy-ide --offline'`
   - exit 101 — lib: **703 passed; 3 failed; 1 ignored** (0.3 s of GUI tests; 303 s wall,
     dominated by the four rust-analyzer-backed real_*_tests; `--test-threads` default).
   - The three failures:
     - `image_gui_tests::t11_a_save_into_an_existing_target_is_an_error_on_screen` — the known blocked
       frozen window half. Panics at `image_gui_tests.rs:240` (`query_by_label_contains("pic.png")
       .expect("the thumbnail is on screen")`): "Found two or more nodes matching the query" —
       First node: role Image, label `image pic.png` (the S3-pinned thumbnail); Second node:
       role Button, label `pic.png` (the Projects tree row for the fixture file, drawn by the
       default layout). The frozen harness and the committed default layout are in conflict;
       neither is editable from the coder's side. See the card comment for the full reason.
     - `app::real_symbol_tests::ctrl_shift_f12_finds_a_symbol_by_name` — RA-load flake. Re-verified
       green serially (`--exact --test-threads=1`): **0.32 s, 1 passed**.
     - `gui_tests::the_language_server::the_server_is_brought_back_when_the_wait_is_over` — RA-load
       flake. Re-verified green serially (`--exact --test-threads=1`): **0.71 s, 1 passed**.
   - The `1 ignored` is the pre-existing `notify::try_the_desk::a_real_notification_reaches_the_desk`
     (unchanged). No frozen test is skipped or weakened.
   - All other frozen tests green this run: T1–T14 (`image_tests`), T15 (`acp`), and the
     `image_gui_tests` window halves T14, T16, T17.

3. `nix develop --command bash -c 'cargo check -p andy-ide --all-targets --offline'`
   - exit 0 — zero errors. Warnings: 4, all skeleton-era dead-code in `images.rs` (constants
     `DECODE_BUDGET_MS`/`FRAME_BUDGET_MS`, variant `Pending`, methods `is_pending`/`next_job`/
     `get`/`decode_attempts`) — all pinned by the spec for frozen tests to use; previously
     accepted at the skeleton gate and re-confirmed this run. No new warnings in files touched
     this cycle (`app.rs`, `ui/agent.rs`, `images.rs`, `agent.rs`, `acp.rs`, `protocol.rs`, `wire.rs`).

Remaining gap (blocker, needs the arbiter — not the coder): T11's frozen window half.
The frozen harness (`image_gui_tests.rs::t11_a_save_into_an_existing_target_is_an_error_on_screen`)
pushes a line whose source leaf is `pic.png` and expects `query_by_label_contains("pic.png")`
to return exactly one node — the thumbnail. The same fixture writes `pic.png` into the project
root first, so the default-layout Projects tree (a normal, spec-pinned panel) renders a row
labelled `pic.png` beside it, and the query reports two matches. Editing the frozen test is
forbidden; the thumbnail's label (`image {source}`, S3) is spec-pinned; the tree's row label
is pinned by other tests (`gui_tests` exact-label queries); the default layout is pinned by
`the_default_layout_is_a_frame_that_is_filled_in` (3-tab frame, Editor+Projects+Problems).
Neither role's seat can close this one from inside the coder's scope.

Resolution needed (spec-author/arbiter, not coder):
  (a) change the T11 harness in the frozen file to query the thumbnail by its S3-pinned label
      (`image pic.png`) — a test-change card from the arbiter; or
  (b) pin an app behavior that removes the ambiguity (e.g. files a workspace root holds are not
      shown as rows in the Projects tree — a layout/product decision recorded in the spec).

Artifact: the diff on the work branch (`387c707` + `512965b`) and this log.

## Attempt 7 — the four window halves are green

Command (worktree root, HEAD `c07bc61` + the working diff below):

    nix develop --command cargo test -p andy-ide --offline image_gui_tests -- --test-threads=1
    test result: ok. 4 passed; 0 failed; 0 ignored; 703 filtered out; finished in 0.03s

    t11_a_save_into_an_existing_target_is_an_error_on_screen ... ok
    t14_nothing_received_is_a_missing_file_on_screen ... ok
    t16_an_image_line_renders_a_thumbnail_of_the_fitted_size ... ok
    t17_an_undecodable_format_is_named_on_screen ... ok

    nix develop --command cargo test -p andy-ide --offline
    test result: ok. 706 passed; 0 failed; 1 ignored (pre-existing notify::try_the_desk)

    nix develop --command cargo test -p ide-agents --offline
    36 + 19 + 17 + 1 passed; 0 failed

    nix develop --command cargo check -p andy-ide -p ide-agents --all-targets --offline
    exit 0 — 0 errors; the 4 warnings are skeleton-era dead code in `images.rs`
    (`DECODE_BUDGET_MS`, `FRAME_BUDGET_MS`, `is_pending`, `Pending`), none of them in a file
    this attempt touched.

What cured T11/T16: the panel is given room for a capped thumbnail by moving the split the
agent leaf is a child of (`make_room_for_a_picture`, app.rs). The first version decided which
child the leaf was from where its middle fell in the split; a leaf that is nearly the whole
split has its middle on both sides of that, so the fraction flipped 0.403 <-> 0.597 every
frame and the harness died on `max_steps (16)`. It now asks which edge the leaf shares with
the split, which does not move when the split moves, and the layout settles.

Flake note: `app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file` (RA answer in
300 s) failed twice right after a full-suite run, then passed in 0.27 s on both the stashed and
the working tree — a cold-index flake, not this diff. Repeat it serially before counting it.

Freeze zone: `git diff --stat c07bc61 -- '*test*'` is empty — no test file touched.

Artifact: the working diff (`crates/andy-ide/src/{app.rs,agent.rs,ui/agent.rs}`, +73/-10).
