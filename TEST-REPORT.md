# TEST-REPORT — Chat images: thumbnail in history, click to save full file

Facts only. No cause is named, no code is proposed.

- Card: `t_3d9799ea` (tester), board `andy-ide`.
- Tree under test: worktree `/home/andy/projects/RUST/andy-ide/.worktrees/t_3d9799ea`, branch
  `andy-ide/t_3d9799ea-test-report-chat-images-thumbnail-in-his`, HEAD `a08d2ba`
  (`feat(chat-images): give the agent panel room for a capped thumbnail`); ancestry of HEAD:
  `a08d2ba` <- `c07bc61` <- `8494ffe` <- `512965b` <- `387c707` <- `cc17eb0` <- `d20951a`.
- Spec of record in the tree: `SPEC-NOTES.md` (test map T1–T17, `HEIGHT_CAP = 240.0`,
  `MAX_ENCODED_BYTES = 32 MiB`).
- Host clock at the runs: 2026-12-11, 17:16–17:52 CET. Rust toolchain from `nix develop` only
  (cargo 1.95.0), `--offline` on every cargo command.

## 1. Commands and exit codes

| # | Command (cwd = worktree root) | Exit code | Result line (verbatim) |
|---|---|---|---|
| C1 | `nix develop --command cargo check --workspace --all-targets --offline` | **0** | `Finished \`dev\` profile [optimized + debuginfo] target(s) in 5.52s` — 0 errors, 4 warnings (see §5) |
| C2 | `nix develop --command cargo test --workspace --offline` | **0** | `test result: ok. 706 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 15.12s` (andy-ide binary) — workspace total: 41 test binaries, 1020 passed, 0 failed, 1 ignored |
| C3 | `nix develop --command cargo test -p andy-ide --offline image_tests -- --test-threads=1` | **0** | `test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 693 filtered out; finished in 0.00s` |
| C4 | `nix develop --command cargo test -p andy-ide --offline image_gui_tests -- --test-threads=1` (run 1) | **0** | `test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 703 filtered out; finished in 0.03s` |
| C5 | same as C4 (run 2) | **0** | `... 4 passed; 0 failed ... finished in 0.03s` |
| C6 | same as C4 (run 3) | **0** | `... 4 passed; 0 failed ... finished in 0.06s` |
| C7 | `nix develop --command cargo test -p andy-ide --offline image_gui_tests` (parallel, no `--test-threads=1`) | **0** | `... 4 passed; 0 failed ... finished in 0.01s` |
| C8 | `nix develop --command cargo test -p ide-agents --offline image_spec_tests -- --test-threads=1` | **0** | `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 35 filtered out; finished in 0.00s` |
| C9 | `nix develop --command cargo test -p andy-ide --offline` (full crate, run A) | **0** | `test result: ok. 706 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 14.21s` |
| C10 | `nix develop --command cargo test -p andy-ide --offline` (full crate, run B) | **101** | `test result: FAILED. 705 passed; 1 failed; 1 ignored; 0 measured; 0 filtered out; finished in 317.71s` |
| C11 | `nix develop --command cargo test -p andy-ide --offline the_uses_of_a_type_are_found_in_the_file -- --exact app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file` (3 attempts) | **101, 101, 101** | `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 706 filtered out; finished in 303.31s` / `300.16s` / `300.15s` |

Raw logs are in `/tmp/t_3d9799ea/` (`check.log`, `test-workspace.log`, `image-unit-serial.log`,
`image-gui-serial-{1,2,3}.log`, `image-gui-parallel.log`, `agents-image.log`,
`andy-full-{1,2}.log`, `flake-{1,2,3}.log`).

## 2. Image-cycle tests: names, file, outcome

`crates/andy-ide/src/image_tests.rs` — 14 tests, all `... ok` in C2 and C3:

```
image_tests::t01_fit_image_preserves_aspect_and_fits_the_column
image_tests::t02_fit_image_caps_the_height_at_240
image_tests::t03_fit_image_refuses_invalid_input
image_tests::t04_the_content_key_is_sha256_of_the_original_bytes
image_tests::t05_one_content_one_decode_across_repaints
image_tests::t06_the_cache_dies_with_the_transcript_and_discards_late_answers
image_tests::t07_the_suggestion_follows_the_priority_and_the_mime
image_tests::t08_the_suggestion_is_a_safe_leaf
image_tests::t09_the_saved_file_is_the_original_bytes
image_tests::t10_cancelling_writes_nothing
image_tests::t11_a_save_that_cannot_happen_says_so
image_tests::t12_broken_payloads_fail_with_named_reasons
image_tests::t13_unsupported_formats_are_named_and_saveable
image_tests::t14_nothing_received_is_a_missing_file_that_cannot_be_saved
```

`crates/andy-ide/src/image_gui_tests.rs` — 4 tests, all `... ok` in C2, C4, C5, C6, C7:

```
image_gui_tests::t11_a_save_into_an_existing_target_is_an_error_on_screen
image_gui_tests::t16_an_image_line_renders_a_thumbnail_of_the_fitted_size
image_gui_tests::t17_an_undecodable_format_is_named_on_screen
image_gui_tests::t14_nothing_received_is_a_missing_file_on_screen
```

`crates/ide-agents/src/acp.rs` (`image_spec_tests`) — 1 test, ok in C2 and C8:

```
acp::image_spec_tests::an_image_chunk_answers_as_one_image_event
```

Total image-cycle tests executed: 19. Failed: 0 in every run that targeted them.

## 3. Failing test

Only one test failed in any run:

```
app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file
```

Raw error lines, identical in C10 and in all three C11 attempts
(`crates/andy-ide/src/app.rs:5149:9`):

```
---- app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file stdout ----

thread 'app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file' (<pid varies>) panicked at crates/andy-ide/src/app.rs:5149:9:
no highlights came back in 300 s; status "4 symbols in lib.rs", server true, occurrences 0
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

failures:
    app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file
```

Repeat count for this test: **4 failures out of 6 counted observations**.

| Observation | Run | Outcome |
|---|---|---|
| 1 | C2 (workspace suite, `-p andy-ide` binary, 15.12 s) | passed (`... ok`) |
| 2 | C9 (full crate, run A) | passed |
| 3 | C10 (full crate, run B, 317.71 s) | **FAILED**, exit 101 |
| 4 | C11 attempt 1 (303.31 s) | **FAILED**, exit 101 |
| 5 | C11 attempt 2 (300.16 s) | **FAILED**, exit 101 |
| 6 | C11 attempt 3 (300.15 s) | **FAILED**, exit 101 |

A fourth C11-style attempt was killed by hand while it ran; its `EXIT=101` is not counted, nor is
it reported as a failure. The test is not in any file this cycle touched (see §4) and it is not on
the T1–T17 map in `SPEC-NOTES.md`.

## 4. Skipped, disabled and frozen-test facts

- `#[ignore]` in the tree: 1 occurrence —
  `crates/andy-ide/src/notify.rs:233: #[ignore = "needs the desktop"]`, reported as
  `test notify::try_the_desk::a_real_notification_reaches_the_desk ... ignored, needs the desktop`
  in C2. `git diff --stat d20951a..HEAD -- crates/andy-ide/src/notify.rs` is empty; the file's last
  commit is `8957866`, before this cycle.
- No `#[should_panic]` exists anywhere in `crates/` (`grep -rn "#\[should_panic" crates/ --include=*.rs`
  → 0 matches), and no `#[ignore]` in `image_tests.rs`,
  `image_gui_tests.rs` or `acp.rs::image_spec_tests` (`grep -rn '^\s*#\[ignore' crates/ --include=*.rs`
  → only the notify.rs line above).
- Freeze zone, coder's commit `a08d2ba` vs its parent `c07bc61`:
  `git diff --stat c07bc61..HEAD -- '*test*' 'crates/*/tests/**'` → **empty output**.
  Files changed by `c07bc61..HEAD`: `crates/andy-ide/src/app.rs` (+68), `crates/andy-ide/src/ui/agent.rs`,
  `crates/andy-ide/src/agent.rs`, `TEST-RUN-LOG.md`.
- The only test-region change inside the cycle is `c07bc61` itself (arbiter-sanctioned, 1 line of
  `image_gui_tests.rs`), quoted verbatim:

```
-        .query_by_label_contains("pic.png")
+        .query_by_label_contains("image pic.png")
```

- Test counts on disk: `#\[test\]` × 14 in `image_tests.rs`, × 4 in `image_gui_tests.rs`; all 18 ran,
  none filtered out of their sweep (C3 reports `693 filtered out` of 707 in the andy-ide binary, the
  GUI sweep `703 filtered out`).

## 5. Build warnings (C1 and every test run)

`cargo check --workspace --all-targets` finished with 0 errors and these 4 warnings, all in
`crates/andy-ide/src/images.rs`:

```
warning: constant `DECODE_BUDGET_MS` is never used
warning: constant `FRAME_BUDGET_MS` is never used
warning: variant `Pending` is never constructed
warning: methods `is_pending`, `next_job`, `get`, and `decode_attempts` are never used
```

`grep -rn "DECODE_BUDGET_MS\|FRAME_BUDGET_MS" crates/ --include=*.rs` returns the two declaration
lines only (`images.rs:46: pub const DECODE_BUDGET_MS: u64 = 100;`,
`images.rs:49: pub const FRAME_BUDGET_MS: u64 = 4;`) — no test or other code references them, and the
`image_tests.rs`/`image_gui_tests.rs` bodies contain no timing assertion.

## 6. What was not run

- No manual GUI session against a live ACP agent was run; the GUI checks in §2 are the in-process
  harness tests from `SPEC-NOTES.md` (T16, T17, T11 window half, T14 window half). No criterion in
  the card names a separate real-data run.
- `cargo test` was always invoked with `--offline` (as the parent implementation card did); no
  command outside `nix develop` was used, and nothing was installed or downloaded.
