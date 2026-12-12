# SPEC-NOTES.md — Chat images: skeleton and RED tests (task `t_c79217ee`)

Spec-author card of the chat-images cycle. Inputs: `ARCH.md` (worktree `t_d5d274e5`, commit
`3939f30` — interfaces, budgets, failure table binding) and `PLAN.md` (worktree `t_58a2e086`,
commit `137e1f9` — cards C1–C6, coverage map T1–T17, decisions P1–P8). Grounded on worktree
commit `6a6b54b`.

**The freeze.** From this commit, no one edits `crates/andy-ide/src/image_tests.rs`,
`crates/andy-ide/src/image_gui_tests.rs`, or `crates/ide-agents/src/acp.rs::image_spec_tests`
— not the coder, not the tester, not the reviewer (AGENTS.md freeze zone: the tests
spec-author added this cycle). A change to a frozen test is a card from the arbiter, with a
reference to the criterion it serves. Inline `#[cfg(test)]` blocks that predate this cycle stay
the coder's.

## The contract in code (the skeleton)

| Where | What | Whose to fill |
| --- | --- | --- |
| `crates/ide-agents/src/session.rs` | `ImagePayload { encoded_data: Arc<str>, mime_type: String, source_uri: Option<String>, agent_filename: Option<String> }` + `Event::Image(ImagePayload)` | C1 |
| `crates/ide-agents/src/acp.rs` | `image_of(&ContentBlock) -> Option<ImagePayload>` beside `text_of`; wired into `event_of`'s `AgentMessageChunk` arm (`.or_else`) so a chunk answers text or image | C1 |
| `crates/andy-ide/src/agent.rs` | `ImageRef` (the four payload fields, `Eq`-compatible so `Line` keeps `Clone, PartialEq, Eq, Debug`) + `Line::Image(ImageRef)` + `AgentState.images: TranscriptImages`; the `take` match has a placeholder arm for `AgentEvent::Image` | C2, C4 |
| `crates/andy-ide/src/images.rs` | `ContentKey = [u8; 32]`, `key`, `fit_image`/`FitError`, `ImageEntry`/`ImageFailure`, `TranscriptImages` (`new`/`manual`, `request_image`, `is_pending`, `entry_of`, `next_job`, `apply_result`, `pump`, `get`, `insert`/`CacheError`, `decode_attempts`, `generation`, `clear`), `DecodeJob`/`DecodeResult`/`DecodeOutcome`/`run_decode_job`, `SaveFlow`/`SaveFlowState`/`SaveError`/`save_original`, `sanitize_filename`, `suggested_filename`, `format_name` | C3, C4, C6 |
| `crates/andy-ide/src/ui/agent.rs` | placeholder arm for `Line::Image` in `transcript`'s match (renders nothing yet) | C5 |

Every body is a placeholder: no hashing, no decode, no sizing, no write. The two compile-required
match arms (`take`'s `AgentEvent::Image`, `transcript`'s `Line::Image`) and the `event_of`
`.or_else` wiring are the only non-declaration code, and each carries a comment naming its card.

## Numbers the criteria state (recorded, asserted where the plan says)

- `HEIGHT_CAP = 240.0` logical points (A1; asserted in T1/T2/T16).
- `MAX_DECODED_DIM = 4096`, `MAX_PIXELS = 16_777_216`, `MAX_RGBA_BYTES = 64 MiB`,
  `MAX_ENCODED_BYTES = 32 MiB` (A2 limits; the over-limit path asserted in T12).
- `DECODE_BUDGET_MS = 100`, `FRAME_BUDGET_MS = 4` — **design targets, not assertions** (P8: no
  frozen test asserts a wall clock; the tester records measured p50/p95 if a release run is
  feasible, else reports them unmeasured).

## Decisions pinned by this spec (S1–S12) — downstream cards do not re-decide these

- **S1.** MIME → extension: `image/png`→`png`, `image/jpeg`→`jpg`, `image/webp`→`webp`,
  `image/gif`→`gif`, anything else→`bin` (A3 leaves the map's wording open; this is the map).
- **S2.** A payload whose `encoded_data` is empty is `ImageFailure::MissingFile`: nothing was
  received, the URI is displayed and never fetched, saving is disabled (A5's "missing file").
- **S3.** UI strings the frozen tests query (C5/C6 must render them; they are part of the
  contract): the thumbnail's accessible label is `image {source}` (source = agent filename,
  else URI leaf, else MIME) so it is found by its source; the loading placeholder says
  `Loading image…`; an undecodable format says `Cannot decode {FORMAT} in this build` with
  `{FORMAT}` from `format_name` (JPEG/WebP/GIF, raw MIME otherwise); nothing-received says
  `Missing file`; the form's heading is `Save image`, its buttons `Save` and `Cancel`, and the
  existing-target error contains `already exists`.
- **S4.** `TranscriptImages::new()` is the panel's constructor (background worker, C4);
  `manual()` starts no thread and is the `Default`; `AgentState::default()` calls `new()`;
  the frozen UI tests install `manual()` and pump the worker by hand between frames — that is
  the seam ARCH's "jobs out, answers back" names, and it keeps P8's no-clock promise.
- **S5.** `decode_attempts()` counts decode jobs ever dispatched, incremented at dispatch
  (`request_image`), deduplicated by the received base64 text. A repaint of answered content
  re-reads the entry and dispatches nothing — that is what T5 pins. (Same bytes arriving under
  a *different* base64 text may decode twice before the keyed insert merges them; recorded as a
  known bound, not pinned — A2's "one decode" is pinned on the repaint path the criterion
  describes.)
- **S6.** Failure mapping in `run_decode_job` (C4): unsupported MIME is named before the bytes
  are touched (A6); dimensions are read from the header and validated **before any pixel
  allocation** — zero/invalid → `InvalidDimensions`, over a cap → `SizeLimit`; a header that
  passes and a decode that fails → `CorruptPng`; text that is not base64 → `InvalidBase64`
  (no bytes kept). T12's fixtures are built to separate exactly these paths.
- **S7.** Line-to-entry resolution: `entry_of(&ImageRef)` + `is_pending(&ImageRef)`; failures
  with no bytes to key by (`InvalidBase64`, `MissingFile`) are kept per line in `keyless`;
  MIME and source stay per line, only content is shared by key.
- **S8.** `run_decode_job` is the only place base64, hashing, limits or PNG decoding happen
  (A2: worker side only). Tests call it directly through `next_job`/`apply_result` — the same
  function the worker thread calls.
- **S9.** `SaveFlow` states: `Editing → Cancelled` (before the commit point; zero writes) or
  `Editing → Saving → Done | Failed(SaveError)` (after which `cancel()` is a no-op). The commit
  writes exactly the retained original bytes via `save_original` — a uniquely created temporary
  file in the chosen directory, published without replacing an existing target, cleaned up on
  failure (P4/D7).
- **S10.** Suggestion priority (A3): agent-supplied name (sanitized; an unusable name falls
  through, it is not dropped wholesale) → usable leaf of `source_uri` →
  `image-<first 12 lowercase hex of the content key>.<ext>`. `sanitize_filename` strips path
  components and control characters and refuses exactly `.`, `..` and an empty result; a
  name like `..hidden.png` stays legal. The unmodified source is always displayed alongside
  (the form reads it from the `ImageRef`; the suggestion never overwrites it).
- **S11.** T12's zero-width fixture is a 45-byte PNG whose every chunk is well formed (CRCs
  computed with `zlib.crc32` at spec time, not by hand) and whose IHDR claims width 0, height 1:
  the header, not the pixels, is what must reject it. T13's JPEG/WebP/GIF fixtures are byte
  blobs with the right magic numbers (P7).
- **S12.** `base64 = "0.23"` is added to `andy-ide` as a **dev-dependency only**, for the frozen
  tests' wire-real payloads (0.23.1 already in the lock — the diff to `Cargo.lock` is one edge
  line). The product dependency on base64 (and `sha2 0.10`, whose source is present in the local
  registry cache) is card C4's to add, per P5; the in-crate SHA-256 fallback is validated by
  T4's published FIPS 180-2 vectors.
- **S13.** (Rework, task `t_fac55281`.) `ImageEntry`'s `Debug` and `PartialEq` are **manual**,
  not derived: the `Ready` texture is an opaque UI-thread artifact — the locked `egui 0.36.2`
  re-exports `TextureHandle` from `epaint 0.36.2`, which declares it with manual `Clone`+`Drop`
  only, no `Debug`, no `PartialEq` — so it is never formatted and never compared. Entries stand
  equal when their content stands equal: same kept bytes and dimensions for `Ready`, same reason
  and kept bytes for `Failed`; `Debug` names the standing and a byte count, never the bytes
  themselves and never the texture. ARCH's `Ready { original, dimensions, texture }` shape is
  untouched. `DecodeJob` derives `PartialEq` (its fields, `ImageRef` and `SessionGeneration`,
  both carry it), which T5's `assert_eq!(cache.next_job(), None)` needs. `SaveFlow::open` with
  no workspace root holds the **empty path** — A3's "no default exists" state, which the form
  (card C6) says aloud while requiring an explicit directory; no directory is ever invented.

## Test map — one line per test, each naming its criterion

| Test | Criterion | Card | Where | What it proves | Skeleton RED reason |
| --- | --- | --- | --- | --- | --- |
| T1 `t01_fit_image_preserves_aspect_and_fits_the_column` | A1 | C3 | `image_tests.rs` | Aspect kept, never upscaled, width fills the column, height follows the ratio | `fit_image` is a placeholder: answers `Err` |
| T2 `t02_fit_image_caps_the_height_at_240` | A1 | C3 | `image_tests.rs` | The 240.0 cap holds for tall sources, ratio intact, sizes finite and positive | same |
| T3 `t03_fit_image_refuses_invalid_input` | A1 | C3 | `image_tests.rs` | Zero dims and non-finite/non-positive limits are `FitError`s — never a division by zero; a valid control answers first | same (the control fails first) |
| T4 `t04_the_content_key_is_sha256_of_the_original_bytes` | A2 | C4 | `image_tests.rs` | The key is SHA-256 of the decoded bytes, pinned to the FIPS 180-2 vectors; same bytes one key, different bytes two | `key` returns `[0; 32]` |
| T5 `t05_one_content_one_decode_across_repaints` | A2 | C4 | `image_tests.rs` | One decode per content across repeated requests and repaints; the entry is filed under its key | `request_image` is a no-op: `decode_attempts` is 0 |
| T6 `t06_the_cache_dies_with_the_transcript_and_discards_late_answers` | A2 | C4 | `image_tests.rs` | `clear` empties the cache and moves the era; a stale-generation result is discarded, not filed | `next_job` answers `None`: no job was ever queued |
| T7 `t07_the_suggestion_follows_the_priority_and_the_mime` | A3 | C6 | `image_tests.rs` | Agent name → URI leaf → `image-<12 hex>.<ext>`; the MIME map (S1); nothing derivable → no suggestion | `suggested_filename` answers `None` |
| T8 `t08_the_suggestion_is_a_safe_leaf` | A3 | C6 | `image_tests.rs` | Components and control characters stripped; `.`/`..`/empty refused (S10) | `sanitize_filename` answers `None` |
| T9 `t09_the_saved_file_is_the_original_bytes` | A3 | C6 | `image_tests.rs` | A successful save writes byte-identical original bytes under the chosen name | `commit` is a no-op: the flow never reaches `Done`, nothing is written |
| T10 `t10_cancelling_writes_nothing` | A4 | C6 | `image_tests.rs` | Cancel before the commit closes the form and leaves the directory untouched | `cancel` is a no-op: the state stays `Editing` |
| T11 `t11_a_save_that_cannot_happen_says_so` | A4 | C6 | `image_tests.rs` | An existing target is `Failed(TargetExists)`, never overwritten, no temporary litter; a missing directory is a visible `Failed`, no panic | `commit` is a no-op: the state stays `Editing` |
| T12 `t12_broken_payloads_fail_with_named_reasons` | A5 | C4 | `image_tests.rs` | Invalid base64 / truncated PNG / zero-width PNG / over-limit each answer the named `ImageFailure`; bytes kept saveable exactly when they existed (S6) | no job is ever queued: the broken payload has no entry at all |
| T13 `t13_unsupported_formats_are_named_and_saveable` | A6 | C4 | `image_tests.rs` | JPEG/WebP/GIF are refused with `UnsupportedFormat { format }` naming the supplied format; bytes stay saveable; `format_name` maps the four MIMEs and names an unknown one as itself | no entry exists; `format_name` answers `""` |
| T14 `t14_nothing_received_is_a_missing_file_that_cannot_be_saved` | A5 | C6 | `image_tests.rs` | Empty payload + URI → `MissingFile`, no invented bytes, nothing offered for saving (S2) | no entry exists |
| T15 `an_image_chunk_answers_as_one_image_event` | A5/A6 | C1 | `acp.rs::image_spec_tests` | An image block answers as one `Event::Image` with base64, MIME and URI verbatim and no invented filename; the message's text still answers as text, in order | **proven RED by execution** (below) |
| T16 `t16_an_image_line_renders_a_thumbnail_of_the_fitted_size` | A1/A7 | C5 | `image_gui_tests.rs` | An image line renders a clickable, source-labelled thumbnail; the tall fixture makes the expected frame width-independent (80×640 → 30×240); a wide neighbour stays inside the transcript's measured column | the `Line::Image` arm renders nothing: no widget carries the source |
| T17 `t17_an_undecodable_format_is_named_on_screen` | A6/A5 | C5 | `image_gui_tests.rs` | A JPEG-mime line renders `Cannot decode JPEG in this build` and keeps the source visible (also T13's window half) | same: nothing renders |
| T11 (window half) `t11_a_save_into_an_existing_target_is_an_error_on_screen` | A4 | C5+C6 | `image_gui_tests.rs` | Click opens the `Save image` form (directory = workspace root, prefilled name from the URI); Save into the existing target shows the `already exists` error and the file on disk is unchanged | no thumbnail to click: the form never opens |
| T14 (window half) `t14_nothing_received_is_a_missing_file_on_screen` | A5 | C5+C6 | `image_gui_tests.rs` | A nothing-received line shows `Missing file` with its source and offers no save | nothing renders |

Coverage per PLAN §4: A1 (T1–T3, T16), A2 (T4–T6 + budgets as recorded targets), A3 (T7–T9),
A4 (T10–T11 both halves), A5 (T12, T14 both halves, T15), A6 (T13, T17), A7 (this map itself:
A7 names T1–T4, T7–T9, T16 — all present), A8 (the tester lane's gate on `TEST-REPORT.md`; no
`#[ignore]`, no skip, no weakened assertion in this commit).

## The gate, as executed (facts, not hopes)

The mandated command is `nix develop --command cargo test` from the workspace root (AGENTS.md).
**This container has no `nix` and no cargo on PATH** (`bash: nix: command not found`; verified
`find`-wide). The only toolchain present is the hermes rustup at
`/home/hermes/.rustup/toolchains/stable-x86_64-unknown-linux-gnu` (rustc/cargo 1.100.1), whose
binaries need the host loader explicitly and whose nix lld wrapper is unusable here. To run
anything at all, the spec-author built with: rustc via `/lib64/ld-linux-x86-64.so.2`,
`RUSTC` shimmed, `RUSTFLAGS="-Clink-self-contained=-linker"`, `ld.lld` shimmed to the system
GNU ld, `CARGO_HOME` on a scratch dir symlinked to the warm 1.9G registry, `--offline`.
These are environment workarounds, recorded so the run below is reproducible; the tester's
`nix develop --command cargo test` remains the gate of record.

1. `cargo test -p ide-agents --offline` → **exit 101, and the right RED**:
   `35 passed; 1 failed; 0 ignored` — the one failure is
   `acp::image_spec_tests::an_image_chunk_answers_as_one_image_event`, panicking at
   `crates/ide-agents/src/acp.rs:1878`: *"an image chunk the panel can show answers as an
   event"* — i.e. `image_of` is a placeholder and the image chunk was not extracted. Every
   pre-existing ide-agents test stays green with the skeleton in place.
2. `cargo check --workspace --all-targets --offline` → **exit 101, every crate in the
   workspace compiles except `notify-rust`**, whose failure blocks `andy-ide` (and only it in
   this cycle's scope).
3. `cargo check -p notify-rust --offline` → **exit 101**: `E0433 cannot find 'zvariant' in the
   list of imported crates` at `notify-rust-4.18.2/src/xdg/mod.rs:552`, a derive
   (`zvariant::Type`) that names an extern crate notify-rust does not depend on — against the
   lock's `zbus 5.19.0` / `zvariant 5.15.1`. This failure is in a third-party crate's source,
   touches no workspace file, predates this cycle (the same z-stack is in the lock at the
   previous lock-touching commit `0016cdf^`), and is reproduced without any skeleton change.
   **It is the repository's own dependency wall, not this artifact's**, and it will meet
   whichever lane runs `cargo test` next, on any compiler: a missing extern crate is not a
   rustc-version artefact.

**Not verified here, and why:** the `andy-ide` half of the gate (its compile and the RED of
T1–T14, T16/T17, T11/T14 window halves) could not be executed in this container, because the
pre-existing `notify-rust` wall is upstream of `andy-ide` in its dependency graph. Every API
the frozen tests reference was pinned against the read sources at commit `6a6b54b`, and the
whole rest of the workspace — including `ide-agents` with the skeleton, and every other
`andy-ide` dependency — compiles; but "compiles" for `andy-ide` itself is a claim this card
does not make. The reviewer (`t_de235466`) should judge the static side and the proven RED
above; the tester (`t_3d9799ea`) will meet the `notify-rust` wall first — when it does, that
failure is triage's to route (a dependency fix predating this cycle), and only after it the
RED of the frozen tests can be read. No test was skipped, ignored or weakened to get here (A8).

## Rework (task `t_fac55281`): the skeleton compiles — the six errors, cured

The reviewer gate (`t_de235466`, REVIEW.md run-30 verdict + run-31 addendum) returned the
skeleton at `d20951a`: `cargo check -p andy-ide --all-targets` fails with six errors — two in
the skeleton's own non-test code, four frozen-test/skeleton trait mismatches. This commit
(parent `d20951a`) cures all six in `images.rs` and this file, touching no frozen region:

1. `ImageEntry`: `#[derive(Clone, Debug)]` → `#[derive(Clone)]` + **manual** `Debug`/`PartialEq`
   (S13). Cures E0277 at `images.rs:122` (`TextureHandle` implements no `Debug`) and the three
   E0369 at `image_tests.rs:248/262/267` — `assert_eq!(cache.entry_of(..), None)` needs
   `PartialEq`, and `assert_eq!` needs `Debug` on both sides; `{entry:?}` in T5/T12/T13/T14
   panic messages is served by the manual `Debug`.
2. `DecodeJob`: derives `PartialEq`. Cures E0369 at `image_tests.rs:230`
   (`assert_eq!(cache.next_job(), None)`).
3. `SaveFlow::open`: `default_directory.unwrap_or(Path::new(""))` — the explicit empty path
   that carries A3's "no default exists" state (S13). Cures E0277 at `images.rs:374`
   (`&Path: Default` does not exist).

### The gate, re-executed by this rework (facts, commands, exit codes)

`nix develop` is **not executable in this container** — re-verified this run: no `/nix` store,
no nix binary anywhere on PATH or disk. (The reviewer's run-31 environment, which had nix
2.34.8, is a different container; its addendum amends the routing note, not this container's
reality.) The probe method REVIEW.md documents as reproducible was therefore used, as the
original run had to: the rustup 1.100.1 toolchain through the host loader (`RUSTC` shim,
`RUSTFLAGS="-Clink-self-contained=-linker"`, `ld.lld` shimmed to the system GNU ld,
`CARGO_HOME` scratch-symlinked to the warm 1.9G registry, `--offline`), against a **scratch
copy** of this commit's tree (never committed; no workspace file is touched by the probe) with
the three **vendored, probe-only** third-party patches the reviewer's run-30 used
(`[patch.crates-io]` adding the `zvariant` dependency each manifest forgot: notify-rust 4.18.2,
atspi-proxies 0.13.0, accesskit_unix 0.21.1). The judged crates were `cargo clean -p`ed first
and their fresh `Checking`/`Compiling` lines verified, per the rework card's cache-hazard
protocol; the warm target dir is this cycle's first spec-author run's own (same container, same
toolchain).

1. `cargo check -p andy-ide --all-targets --offline` → **exit 0**: zero errors on the bin and
   the test target (34.03s) — only dead-code warnings, the expected skeleton condition (the API
   is declared, no consumer yet). The six errors are gone.
2. `cargo test -p ide-agents --offline` → **exit 101, the right RED**: `35 passed; 1 failed;
   0 ignored` — the failure is `acp::image_spec_tests::an_image_chunk_answers_as_one_image_event`
   at `crates/ide-agents/src/acp.rs:1878` ("an image chunk the panel can show answers as an
   event"), i.e. T15 red because `image_of` yields nothing; every pre-existing ide-agents test
   green. One-for-one with run-30's and run-31's facts.
3. `cargo test -p andy-ide --offline` → **exit 101, the intended RED**: `688 passed; 18 failed;
   1 ignored; 0 filtered out` (9.86s of tests). The 18 failures are exactly this cycle's frozen
   tests and nothing else — `image_tests::t01`…`t14` (all fourteen) and `image_gui_tests::{t11_a_save_into_an_existing_target_is_an_error_on_screen,
   t14_nothing_received_is_a_missing_file_on_screen,
   t16_an_image_line_renders_a_thumbnail_of_the_fitted_size,
   t17_an_undecodable_format_is_named_on_screen}` — each failing on a placeholder's answer
   (`fit_image` answers `Err`, `key` returns `[0; 32]`, the no-op cache never files an entry,
   the save flow never leaves `Editing`, no thumbnail renders), never on a type mismatch: the
   panics read "a JPEG payload has no entry at all", "the placeholder does not say the build
   cannot decode this format", and their kin. The `1 ignored` is the pre-existing
   `notify::try_the_desk::a_real_notification_reaches_the_desk` — `--ignored --list` proves it
   is the crate's only ignored test, so no frozen test carries one. The 688 passing include
   every other pre-existing andy-ide test: the skeleton changes no behaviour.

The E0433 dependency wall run-30 met is a property of this container's rustup environment, not
of the tree: the probe's three vendored patches exist only to get past it, and none of the six
errors involves a patched crate — they are trait-resolution facts in workspace source, and so
are their fixes. `nix develop --command cargo check/test` remains the gate of record
(AGENTS.md); the reviewer card `t_de235466` re-executes it under the canonical environment when
this card completes, per the rework card's acceptance gate.

## Frozen from this commit

`crates/andy-ide/src/image_tests.rs`, `crates/andy-ide/src/image_gui_tests.rs`,
`crates/ide-agents/src/acp.rs::image_spec_tests`. Everything else in this commit is the
coder's to fill, card by card, in the order C1 → C6.
