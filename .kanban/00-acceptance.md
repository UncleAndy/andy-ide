# Task: images returned by an agent must be visible in the chat history

## Goal

In the agent chat panel, an image that the agent returns is currently not usable: the history shows
text only. The owner wants to see the image inline as a thumbnail fitted to the panel width and, on a
click, be able to save the full-resolution file, with the target directory and the file name shown
before the write.

## Where the code is

- Chat history rendering: `crates/andy-ide/src/ui/agent.rs` (egui).
- Agent traffic: `crates/ide-agents/src/acp.rs`, `protocol.rs`, `wire.rs` (ACP content blocks).
- `crates/andy-ide/Cargo.toml` already depends on `image = 0.25` with the `png` feature only.

## Acceptance criteria

- A1. A message that carries an image renders a thumbnail in the history. The thumbnail fits the chat
  panel width and preserves the aspect ratio; its height is capped so one image cannot fill the panel.
- A2. The image is decoded once and cached by content identity. Scrolling and repaint never re-decode;
  a large PNG does not block the UI thread beyond a budget the spec states as a number.
- A3. A click on the thumbnail starts a save of the full-resolution bytes: the flow names the target
  directory and prefills a file name (taken from the agent or derived from the source), and the bytes
  written are the original ones, not the thumbnail.
- A4. Cancelling the save writes nothing. A write error is shown in the UI as an error, never a panic.
- A5. An unsupported format, a corrupt payload or a missing file renders a placeholder that keeps the
  source visible; no panic, no silently empty card.
- A6. Only the formats the protocol can deliver are supported. If a JPEG/WebP/GIF arrives and the
  build cannot decode it, the UI says so and names the format instead of failing silently.
- A7. Unit tests cover the sizing math (aspect fit, height cap), the save-path/file-name derivation and
  the cache key; a UI test proves an image message renders a thumbnail frame.
- A8. The tester reports the command and the exit code. No test is skipped and no assertion weakened.

## Constraints

- The freeze zone is defined in `AGENTS.md`: `crates/*/tests/**` plus the tests `spec-author` adds in
  this cycle; inline `#[cfg(test)]` blocks stay editable by `coder`.
- The image must not be re-encoded for display: the bytes on disk are whatever the agent delivered.
- Memory: a thumbnail cache entry is released when the session transcript is dropped.
