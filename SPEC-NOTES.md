# SPEC-NOTES.md — Markdown images: skeleton and RED tests (task `t_0aaee2f7`)

Spec-author card of the Markdown-images cycle. The cycle is the short one: it starts here,
there is no research, ARCH or PLAN stage, and the card body is the whole input — the
decisions the card leaves open are pinned in this file, in code, and by the frozen tests.
Grounded on worktree commit `5b872dd` (branch `andy-ide/t_0aaee2f7-markdown--acp-image`).
The previous cycle's S1–S13 live in this file's git history; the ones still binding are
named below.

**The freeze.** From this commit, no one edits `crates/andy-ide/src/markdown_image_tests.rs`
or the `markdown_images_gui` mod at the end of `crates/andy-ide/src/gui_tests.rs` — not the
coder, not the tester, not the reviewer. The tests of the previous cycle
(`image_tests.rs`, `image_gui_tests.rs`, `acp.rs::image_spec_tests`) stay frozen as they
were, byte for byte; everything above `markdown_images_gui` in `gui_tests.rs` predates the
conveyor and stands as it was — this commit's diff there is pure addition. A change to any
frozen test is a card from the arbiter, with a reference to the criterion it serves.
Inline `#[cfg(test)]` blocks stay the coder's (AGENTS.md).

## The corridor, in one paragraph

An image block is one door into the panel; this cycle builds the second one. The agent that
only writes text hands a picture over as `![alt](source)` inside its answer; the panel reads
that link **before the renderer would degrade it to alt text** — `egui_commonmark` is built
without `load-images` deliberately, and stays so: a renderer that fetches is exactly what a
remote URL must never be allowed to do. The split happens in the `Line::Agent` arm of
`ui/agent.rs::transcript`, at render time; the words go to the Markdown renderer exactly as
they did, and each image walks the corridor the image-block door already owns: read and
decode off the UI thread (`run_source_job`), file the answer in the transcript's one image
cache keyed by `images.rs::key` (SHA-256 of the original bytes), fit with the one `fit_image`
under the one `HEIGHT_CAP`, draw the thumbnail, and offer the original bytes through the one
`SaveFlow`. Nothing is duplicated: the new code is a parser, a reader and a set of mirrors
onto the existing machinery.

## The contract in code (the skeleton)

| Where | What | Fill order |
| --- | --- | --- |
| `crates/andy-ide/src/markdown_images.rs` | `MarkdownImage { alt, source }`, `ImageSource { File, Data, Remote, Unsupported }`, `Segment { Text, Image }`, `split_answer(&str) -> Vec<Segment>` — pure text work, no IO | 1 |
| `crates/andy-ide/src/images.rs` | `ImageFailure::{UnreadableFile, ExternalUrl, UnsupportedSource}`; `DecodeOutcome::Known`; `KnownContent` (`contains`/`record`); `SourceJob`; `run_source_job(job, home, &KnownContent) -> DecodeResult`; `expand_home(path, home)`; `TranscriptImages::{request_source, entry_of_source, next_source_job, apply_source_result, content_key_of_source, texture_pixels_source, source_attempts}`; `SaveFlow::open_source`; `suggested_filename_source` | 2, 3, 5 |
| `crates/andy-ide/src/ui/agent.rs` | three `todo!()` arms in `failure_message` for the new reasons (compile-required: the match is exhaustive over `ImageFailure`) | 4 |
| `crates/andy-ide/src/ui/agent.rs` | the `Line::Agent` arm's interception: split, render text segments as Markdown under per-segment ids, draw image segments through the source-aware cache; the save form's Markdown branch; S20's strings on screen | 4 (the coder's wiring; no skeleton code, because a `todo!()` in that arm would panic in every existing window test) |
| `crates/ide-agents/src/*` | nothing — the Markdown door is born from `Event::Text`, which already arrives whole | — |

Every new body is a `todo!()` that names its decision and its fill order. The three
`failure_message` arms and the two `DecodeOutcome::Known` arms in `apply_result` are the only
non-declaration code in existing files, and each carries its comment; no existing behaviour
reaches them (an image block can never answer the Markdown door's reasons), which is why
every pre-existing test stays green on this commit.

## Inherited decisions (S1–S13, previous cycle — still binding)

S1 (MIME→extension map), S3 (the UI strings `Loading image…`, `Cannot decode {FORMAT} in
this build`, `Missing file`, `Save image`, `already exists`), S5 (dispatch-level dedupe and
`decode_attempts` counting), S7 (per-line resolution, `keyless` for keyless failures),
S8 (base64, hashing, limits and PNG decoding happen on the worker side only — this cycle's
`run_source_job` lives there too), S10 (suggestion priority and `sanitize_filename`), S11
(fixtures with honestly computed CRCs), S13 (manual `Debug`/`PartialEq` on `ImageEntry`,
`SaveFlow`'s empty-path "no default" state).

## Decisions pinned by this spec (S14–S24) — downstream cards do not re-decide these

- **S14.** The interception is render-time, in `ui/agent.rs::transcript`'s `Line::Agent`
  arm, before `markdown::answer`. An answer whose split is one `Text` segment renders
  exactly as it did before this cycle — zero regression path. Multi-segment answers render
  in order, each text segment under its own egui id derived from the line's index and the
  segment's place in it. Streaming is why the split is at render time: the line grows chunk
  by chunk, and an incomplete `![alt](fi` is still just words until it closes. The parser is
  not part of `ui/markdown.rs`, and `egui_commonmark`'s `load-images` stays off.
- **S15.** Sources, after trimming the whitespace Markdown allows around them, verbatim
  otherwise: `file:///…` with an **empty** host, a bare `/absolute/path`, and `~/…` are
  `File` (the path as written, `~` and all — expansion is the worker's, at read time, via
  `expand_home`; `~name/…`, another user's home, is refused); `data:<image
  mime>;base64,<text>` is `Data` (MIME and base64 verbatim — the same payload an image
  block carries); `http://` and `https://` (case-insensitive, like every scheme here) are
  `Remote`, never loaded; everything else — unknown scheme, relative path, empty source,
  `file://host/…`, `data:` that is not a base64 image — is `Unsupported`, refused before
  any read. No percent-decoding: a percent-encoded path is read as written and fails
  honestly if nothing by that name exists (recorded limit, not a promise). Only the inline
  form is an image; reference-style `![alt][ref]` and an escaped `\!` stay words.
- **S16.** File scope: **any** absolute path or `~/…` path is read. The panel displays a
  file the owner's own agent, running with the owner's authority, chose to name; it does
  not execute anything, and a path outside the workspace is not a privilege boundary — the
  refusal case is the placeholder, never a panic, never a silent blank.
- **S17.** The read order, every check before the memory it guards: expand `~` →
  metadata size against `MAX_ENCODED_BYTES` (over → `SizeLimit`, **no read, no bytes
  kept**; missing/unreadable/not-a-file → `UnreadableFile`, no bytes) → read → `key` →
  registry (`KnownContent`) hit → answer `DecodeOutcome::Known`, no second decode → MIME
  from the extension (`png`, `jpg`/`jpeg`, `webp`, `gif`; no known extension claims nothing
  and is tried as PNG) → non-PNG claim → `UnsupportedFormat { format_name(mime) }`, bytes
  kept saveable → the same `MAX_DECODED_DIM`/`MAX_PIXELS`/`MAX_RGBA_BYTES` checks from the
  header and the same PNG decode the wire door runs. A `Data` source never touches a file:
  its base64 text is length-checked against the implied `MAX_ENCODED_BYTES` **before** it is
  decoded, then walks the identical path. The decode and limit logic is the wire door's,
  shared — no copy of it exists in the new code.
- **S18.** The cache seam mirrors the wire door's, one method per step. A `MarkdownImage`
  identifies a line the way an `ImageRef` does; a **read is deduplicated by the source's
  own text** (two lines over one path, different alts: one read, two standings, filed
  through the path's recorded key); content is filed under the one `ContentKey` either
  door computes. `Remote` and `Unsupported` are never dispatched: `request_source` files
  their `Failed` standing on the UI thread, and `source_attempts` stays 0 — A4's "no
  request" is proven by there being no job a worker could fetch with. `source_attempts` is
  the S5 mirror: dispatched source jobs, ever.
- **S19.** One file, both doors, one decode: the worker loop records every answer's key
  into `KnownContent` (either door), and `run_source_job` consults it before any pixel
  work — a hit answers `DecodeOutcome::Known` (bytes kept for saving, no decode), and
  `apply_source_result` files the line under the entry the key already holds. The
  reverse-order case (the Markdown link answered first, the image block second) is the
  known bound the previous cycle's S5 already recorded: the wire door's `run_decode_job`
  signature is frozen and cannot consult the registry, so its CPU may decode once more —
  with no second read, no second entry, no second texture, one key (M07 pins the order the
  criterion's own sentence walks: the block first, then the link).
- **S20.** The strings the frozen tests query (part of the contract): `External URL not
  loaded` for `ExternalUrl`; `Cannot read the file` for `UnreadableFile`; `Unsupported
  source` for `UnsupportedSource`; pending is S3's `Loading image…`; unsupported formats
  keep S3's `Cannot decode {FORMAT} in this build`. The source line under every standing:
  the path as written for `File`, `format_name(mime)` for `Data` (a base64 wall is not
  shown), the URL for `Remote`, the source as written for `Unsupported`. The thumbnail's
  accessible label is `image {source}` (the S3 rule, this door's source). The alt is the
  caption line under a pending or failed placeholder — never on success.
- **S21.** The save flow is one form for both doors: `SaveFlow::open_source` mirrors
  `open` (workspace root as the default directory, the empty path when there is none),
  `suggested_filename_source`'s priority is the sanitized **alt** (an unusable alt falls
  through, it is not dropped wholesale — S10's rule), then a usable leaf of a file source,
  then `image-<12 hex>.<ext>` by S1's map (`Data` yields no leaf). The form's Markdown
  branch resolves its entry through `entry_of_source` and commits the entry's original
  bytes — the linked file's own bytes, never the thumbnail's pixels.
- **S22.** `DecodeOutcome::Known` answers only from `run_source_job`; the two matches in
  the wire door's `apply_result` carry defensive `return` arms for it, and no wire answer
  ever reaches one.
- **S23.** The fit is the wire door's: a `Ready` source entry carries the file's true
  dimensions, and `fit_image`/`HEIGHT_CAP` are unchanged — there is no second fitter.
- **S24.** `split_answer` is a pure function of the words: no IO, no clock, no env. An
  answer with no image is exactly one `Text` segment, its whole text; the words of every
  answer come back byte for byte (M01/M04 pin both). Code spans and code fences are immune,
  however much they look like an image (M03). The parser's mechanics (hand-rolled scanner
  or `pulldown_cmark`, already a dependency) are the coder's; the frozen tests pin the
  behaviour, not the mechanism.

## Test map — one line per test, each naming its criterion

| Test | Criterion | Where | What it proves | RED reason |
| --- | --- | --- | --- | --- |
| M01 `m01_every_accepted_source_form_is_recognized_around_verbatim_text` | A8 | `markdown_image_tests.rs` | `file:///`, `/abs`, `~/`, `data:`, `https://`, `http://` each classify, and the words around them come back byte for byte | `split_answer` is a `todo!()` |
| M02 `m02_the_alt_keeps_spaces_and_nested_brackets` | A8 | `markdown_image_tests.rs` | An alt keeps spaces and nested brackets; a balanced-paren destination holds; an empty alt is still an image | same |
| M03 `m03_code_is_immune_to_image_syntax` | A8 | `markdown_image_tests.rs` | Code spans, fences, `\!` escapes and reference-style links are not images | same |
| M04 `m04_an_answer_without_images_is_one_unchanged_segment` | A8/S14 | `markdown_image_tests.rs` | No image → one `Text` segment, whole — the zero-regression fast path | same |
| M05 `m05_unknown_schemes_and_relative_paths_are_refused_by_name` | A8 | `markdown_image_tests.rs` | ftp/relative/`file://host`/non-base64 `data:`/empty refuse as `Unsupported`, source kept as written (trimmed) | same |
| M06 `m06_a_markdown_file_reads_and_decodes_once_for_the_line` | A1/A3 | `markdown_image_tests.rs` | One read per source across frames and repaints; a second line over the same path reads nothing; `expand_home`'s rule; the file's true dims feed the one `fit_image` | `request_source`/`run_source_job`/`expand_home` are `todo!()`s |
| M07 `m07_one_file_through_both_doors_decodes_once` | A3/A5 | `markdown_image_tests.rs` | The wire door's file, then the Markdown link: answer `Known`, one key, one shared entry, silent repaint | `KnownContent`/`run_source_job`/the cache seam are `todo!()`s |
| M08 `m08_a_data_uri_needs_no_file_and_respects_the_limits` | A2 | `markdown_image_tests.rs` | `data:` decodes with no file anywhere; an over-cap base64 text refuses before decoding, keeping nothing | `run_source_job` is a `todo!()` |
| M09 `m09_broken_sources_fail_with_named_reasons` | A5 | `markdown_image_tests.rs` | Missing file, a directory, truncated PNG, zero-width PNG (honest CRCs, S11's standard), over-dimension PNG, over-cap sparse file (never read), broken base64 — each answers its named reason, keeping exactly the bytes it honestly has | same |
| M10 `m10_a_named_non_png_is_named_and_saveable` | A6 | `markdown_image_tests.rs` | `.jpg`/`.webp`/`.gif` refuse naming JPEG/WebP/GIF with bytes kept; a PNG under no extension decodes | same |
| M11 `m11_a_remote_url_is_never_loaded` | A4 | `markdown_image_tests.rs` | `http`/`https`/refused sources: standing filed on the UI thread, `source_attempts` 0, no job in any queue, no bytes to save | `request_source`/`entry_of_source` are `todo!()`s |
| M12 `m12_the_save_flow_writes_the_original_bytes_under_the_alts_name` | A7 | `markdown_image_tests.rs` | Suggestion priority (alt → leaf → `image-<hex>`); `open_source`'s commit writes the file's own bytes; an existing target is `TargetExists`, never overwritten | `SaveFlow::open_source`/`suggested_filename_source` are `todo!()`s |
| M13 `m13_a_markdown_link_renders_a_fitted_thumbnail` | A1 | `gui_tests.rs::markdown_images_gui` | `![alt](file:///…)` draws a thumbnail capped at `HEIGHT_CAP`, aspect kept, and the prose around it survives | the pump reaches `next_source_job`'s `todo!()` (S18) before any widget could exist |
| M14 `m14_a_remote_url_renders_a_placeholder_and_loads_nothing` | A4 | `gui_tests.rs::markdown_images_gui` | `https://` draws `External URL not loaded` with the URL and the alt caption, and no job exists that could fetch | no placeholder renders, no seam answers |
| M15 `m15_clicking_a_markdown_thumbnail_saves_the_original_under_the_alt` | A7 | `gui_tests.rs::markdown_images_gui` | Click → `Save image` → Save writes the linked file's bytes under the alt's name, `Saved` on screen | the pump reaches `next_source_job`'s `todo!()` (S18) — no thumbnail exists to click |

Coverage per the card's A8: recognition and forms (M01–M04), source choice and scheme
refusal (M05, M11), limits and `fit_image` for the new path (M06, M08, M09, M13), and the
GUI proofs the card names (M13, M14). A1 (M06, M13), A2 (M08), A3 (M06, M07), A4 (M11,
M14), A5 (M07, M09, M11), A6 (M10), A7 (M12, M15), A8 (this map; no `#[ignore]`, no skip,
no weakened assertion in this commit — A9 belongs to the tester's lane).

## The gate, as executed

- command: `bash ~/.hermes/scripts/gate-lock.sh -- nix develop --command cargo test --workspace --offline --no-fail-fast`, from the worktree root, `CARGO_TARGET_DIR=.targets/t_0aaee2f7` — the lock was held at once, **waited 0s**, released on the command's own exit.
- exit code **101 — the designed RED of this stage**: every failure is one of the fifteen frozen tests above, stopped at a named `todo!()` seam or the missing interception. The log carries no compile error, and `nix develop --command cargo fmt --check` exits 0 — the rustfmt trap of rework card `t_a01cab43` is not repeated.
- 41 suites ran, the count `.kanban/BASELINE.md` itself measures; no suite dropped, nothing skipped: **1019 passed, 16 failed, 1 ignored** workspace-wide, the ignored one being BASELINE's own pre-existing `notify::try_the_desk`.
- `-p andy-ide --bin andy-ide`: `705 passed; 16 failed; 1 ignored` in 316.80 s — 722 tests in all, exactly the 0.3.0 reference's 707 plus this cycle's fifteen.
- The sixteen: M01–M15, plus `app::real_highlight_tests::the_uses_of_a_type_are_found_in_the_file`, which waited 300 s for a real rust-analyzer while the whole suite ran ("no highlights came back in 300 s; status \"4 symbols in lib.rs\", server true, occurrences 0") and passes alone under the same lock (`1 passed; 721 filtered out`, exit 0) — the timing flake BASELINE.md warns about, in files this diff does not touch.
- Where each frozen test stopped, measured: M01–M05 `split_answer` (S14/S15); M06 `expand_home` (S17); M07–M11 `request_source` (S18); M12 `suggested_filename_source` (S21); M13 and M15 the pump's `next_source_job` (S18); M14 the unrendered placeholder ("a remote URL did not say it is not loaded"). The seams each row of the map names are the ones the test keeps driving once the earlier ones are filled.
- The freeze, as measured: `git diff HEAD --numstat` shows `gui_tests.rs` additions-only (234/0) and no `image_tests.rs`, `image_gui_tests.rs` or `crates/ide-agents/src/*` in the diff at all.

## Frozen from this commit

`crates/andy-ide/src/markdown_image_tests.rs` and the `markdown_images_gui` mod appended to
`crates/andy-ide/src/gui_tests.rs`. Everything else in this commit — the skeleton in
`markdown_images.rs`, the seams in `images.rs`, the three placeholder arms in
`ui/agent.rs`, the two module lines in `main.rs` — is the coder's to fill, in the order
1 (parser) → 2 (source read) → 3 (cache seam) → 4 (drawing and wiring) → 5 (save seam).
