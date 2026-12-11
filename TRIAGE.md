# TRIAGE — Chat images: thumbnail in history, click to save full file (card `t_837d646d`)

Level-1 deterministic triage (`multiagent-pipeline` skill's `pipeline/triage.py`) run first,
level-2 review analysis only where level 1 gave no clear answer. Facts, commands, exit codes.

- Tree triaged: worktree `t_837d646d` at `35f2206` (branch
  `andy-ide/t_837d646d-failure-triage-chat-images-thumbnail-in`) — the exact state the tester
  reported on (`a08d2ba` + TEST-REPORT.md). Freeze base: `d20951a` (spec-author's skeleton/frozen-tests
  commit). Ancestry: `35f2206` <- `a08d2ba` <- `c07bc61` <- `8494ffe` <- `512965b` <- `387c707` <-
  `cc17eb0` <- `d20951a` <- `6a6b54b`.
- Host clock at the runs: 2026-12-11, ~17:53–18:05 CET. All cargo through `nix develop`, `--offline`,
  shared `CARGO_TARGET_DIR=/home/hermes/.cache/andy-ide-target` (16 GB). Box: 16 cores, load 0.9–3.4
  during the window; one 12-hour-old idle (0% CPU) `rust-analyzer` from an editor session present
  throughout — it took no part in any outcome.

## 1. The level-1 tool run (the card's mandated first step)

```
python3 /home/andy/projects/MULTIAGENT-DEVELOPER/pipeline/triage.py \
  --repo <this worktree> --base d20951a \
  --test-cmd "nix develop --command cargo test --quiet --offline" \
  --acceptance-file .kanban/00-acceptance.md --notes-file SPEC-NOTES.md --json
```

Exit **1** (findings). Report saved at `/tmp/t_837d646d/triage-suite.json`. Level-1 answers:

- `files_with_tests: 59`, `tests_modified: [agent.rs, app.rs, ui/agent.rs]` — **reconciled below to a
  heuristic false positive**; the real frozen zone is clean (see §2).
- `tests`: exit **101**, failing `["app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file"]`,
  verdict `assertion` (a timeout panic; no `not implemented`/`todo!` marker anywhere in the output).
  This is a **fresh in-suite observation** of the tester's flake, under the suite's own 4-thread load.
- `coverage`: ids A1–A8, `unmapped: []` — every acceptance criterion is mapped in `SPEC-NOTES.md`.
- Script route literal: `spec-author` (computed from `tests_modified` being non-empty). **No clear
  answer**: the flagged files are not frozen tests and the failing test is not a spec test — the
  level-2 analysis below decides.

## 2. Were tests changed after the freeze? — NO (one arbiter-sanctioned line only)

Byte-level, `git diff d20951a..35f2206`, hunk by hunk:

- `crates/andy-ide/src/image_tests.rs` — **0 diff** (byte-identical to the freeze).
- `crates/andy-ide/src/image_gui_tests.rs` — **1 line**: `query_by_label_contains("pic.png")` →
  `query_by_label_contains("image pic.png")`, commit `c07bc61`, arbiter-sanctioned (card
  `t_a851ae54`, criterion A4 window half). The freeze's named exception.
- `crates/ide-agents/src/acp.rs` — one hunk, `@@ -1754` (production `image_of` filled in);
  `mod image_spec_tests` (line 1867) untouched.
- `crates/andy-ide/src/state.rs`, `crates/ide-lsp/**` — **no diff at all** (not in the cycle's
  footprint).

The script's three flags are its first-`#[cfg(test)]`-marker-to-EOF heuristic catching **production**
edits that sit after an in-file `#[cfg(test)]` *member attribute*: `app.rs` hunks end at line ~1249,
its first file-level test mod starts at 1449 (`real_highlight_tests` itself at 5060 — untouched);
`agent.rs` hunks end at ~1654 (`clear_panel`), its test mods start at 2467 and 2619 — untouched
(the `#[cfg(test)]` on the `transcript_extent` *field* was removed so production reads it; that is a
production change, not a test edit); `ui/agent.rs` hunks end at ~1871 (the thumbnail rendering in
`fn transcript`), its `mod clock_tests` starts at 2158 — untouched. **No hunk lands in any test
region.** `image_tests.rs`/`image_gui_tests.rs` carry no internal marker, so the script skipped them
— covered by the direct git diff above.

## 3. Which tests fail? — one, and it is not this cycle's

`app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file` (`crates/andy-ide/src/app.rs:5149`
panic: `no highlights came back in 300 s; status "4 symbols in lib.rs", server true, occurrences 0`).

Counted observations across both sessions: **5 failures / 8**.

| # | Session | Run | Outcome |
|---|---|---|---|
| 1 | tester C2 | workspace suite (15.12 s) | passed |
| 2 | tester C9 | full crate A (14.21 s) | passed |
| 3 | tester C10 | full crate B (317.71 s) | **FAILED** exit 101 |
| 4–6 | tester C11 ×3 | standalone `--exact` (~300 s each) | **FAILED** exit 101 ×3 |
| 7 | triage §1 | workspace suite, in-suite load | **FAILED** exit 101 |
| 8 | triage §4 | standalone serial rerun | **passed in 0.27 s** |

All 19 image-cycle tests (14 `image_tests`, 4 `image_gui_tests`, 1 `acp::image_spec_tests`) passed
in every run that targeted them (tester C3–C8, exit 0 each) and in every green suite run.

## 4. Is it not-implemented, or wrong-implementation? — neither

- The image feature is **implemented**: 19/19 image-cycle tests green; the level-1 suite run just
  re-proved the rest of the workspace green apart from the one flake.
- The failing test re-verifies **green standalone-serial at the same commit**:

  ```
  nix develop --command cargo test -p andy-ide --offline \
    app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file -- --exact --test-threads=1
  → exit 0: "test app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file ... ok
    ... finished in 0.27s"   (log: /tmp/t_837d646d/e1-standalone-head.log)
  ```

  The gate skill's rule ("rerun a named failure serially before counting it against any lane, and
  report both runs") is satisfied: in-suite red (§3 #7), standalone-serial green (#8).
- The cycle's diff **cannot reach the failing path**: the test drives `app.state` directly
  (`poll_lsp`, `track_highlights`) and never draws; `track_highlights` lives in `state.rs:1343` and
  the whole LSP machinery in `state.rs`/`ide-lsp`, all byte-identical to pre-cycle. The cycle's
  `app.rs` edits are confined to `App::draw` layout (bring-panel-forward,
  `make_room_for_a_picture`); its `agent.rs`/`ui/agent.rs`/`images.rs`/`acp.rs` edits are
  transcript-image code the test never executes; `Cargo.toml` adds only base64/sha2/tempfile.

## 5. Is there a flake? — YES, a documented, pre-existing one

Same binary, same commit: passes in-suite twice, fails in-suite twice, fails standalone 3× under the
tester's window, passes standalone in 0.27 s now. That is a load/timing flake, not a code defect.
The repository itself documents this exact mode, predating the cycle: `.cargo/config.toml`'s
`RUST_TEST_THREADS = "4"` comment ("a test that answers in a quarter of a second alone waited five
minutes for an answer that never came"), `crates/andy-ide/src/test_serial.rs` ("what starves these
servers is the rest of the suite"), and the `andy-ide-gate-execution` skill ("Full-suite
rust-analyzer flakes under nix … `real_highlight_tests::the_uses_of_a_type_are_found_in_the_file`
… Both live in files no cycle of the chat-images era touches … Rerun a named failure serially before
counting it against any lane"). The second documented flake
(`state::workspace_tests::the_file_index_is_cached_for_the_next_start`) did not appear in any
counted observation.

## 6. Are the acceptance criteria covered? — YES

Level-1 coverage: A1–A8 all present, `unmapped: []` against `SPEC-NOTES.md`'s T1–T17 map. 19/19
mapped tests executed and green. A8 in detail: the tree's only `#[ignore]` is the pre-existing
`notify.rs:233 "needs the desktop"` (file untouched this cycle, last commit `8957866` pre-cycle);
no `#[should_panic]` anywhere in `crates/`; no image test filtered out of its sweep; the frozen
files are byte-identical (§2), so no assertion was weakened.

## 7. ROUTING DECISION

**The failure routes to no lane of this cycle.** The chat-images cycle is green — implemented,
covered, freeze-intact — and proceeds to final review (`t_9bf3a3e9`, released by this card's
completion). The failing test is a pre-existing, load-sensitive flake of a real-server harness in
inline `#[cfg(test)]` code that predates the cycle (`8957866`-era asset, not on the T1–T17 map,
not in any file whose test regions the cycle touched, and its machinery byte-identical pre/post
cycle). Not-implemented: no. Wrong-implementation: no — the same commit passes it serially in
0.27 s.

**Owner named (the gate's requirement): the repository owner.** The policy call on the pre-existing
flaky harness is the owner's alone: keep the documented serial-rerun protocol
(`andy-ide-gate-execution`: rerun a named failure serially, report both runs — already applied
here), or harden/ignore-gate the pre-existing test the way `notify.rs:233` carries
`#[ignore = "needs the desktop"]`. No cycle card may edit pre-existing test assets on its own
authority; neither `spec-author` (no criterion and no frozen test is wrong — everything mapped
passes) nor this cycle's `coder` (byte-verified: the cycle's diff cannot reach the failing path; a
rework card would route work nobody caused). The tester's TEST-REPORT and this file give the owner
the full data to decide.

Non-blocking note for the final review (`t_9bf3a3e9`): 4 dead-code warnings in
`crates/andy-ide/src/images.rs` (`DECODE_BUDGET_MS`, `FRAME_BUDGET_MS`, `Pending`, four methods) —
SPEC-NOTES P8 pins the budgets as design targets with **no** wall-clock assertion by design, and the
decode runs worker-side (S8) so the UI thread never blocks on it; the review may still ask for the
dead constants to be wired or dropped. Tester's note kept: a 4th C11-style attempt was killed by
hand and is counted nowhere.
