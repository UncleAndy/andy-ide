# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.7.3] — 2026-12-23

A feature release: the editor gets language-server quick fixes with a lightbulb on every problem line, Clippy lints in Problems, its own fixes for duplicate and unused items; the Agent panel expands tool calls to show the command and its result; the active dock tab stands out; and a dead language server is reported as gone.

### Editor and language servers

- `Ctrl+Alt+L` formats the active file through the server and `Ctrl+.` lists its fixes at the caret; the chosen fix is applied to the open buffer, other files are written atomically, and the file is saved so Problems refreshes.
- A lightbulb stands in a narrow marks column between the line numbers and the text on every line that has a fix; the column has its own palette colour in all editor themes, and the bulb is yellow and bold. Offsets keep bulbs on their code through edits and formatting, cached fixes make a click instant, empty probes are retried, and probes repeat when the server reports its index ready.
- The client advertises `codeActionLiteralSupport`, sends the document version inside `textDocument` on `didChange`, and sends `didSave`; Problems refreshes after fixes and saves and drops the fixed lines at once.
- Clippy runs for the server's check when the toolchain has it, so `bool_comparison` and other Clippy lints reach Problems with their fixes.
- Editor-owned fixes: `E0428` duplicates offer removal of the duplicate or previous definition; `dead_code`, `unused_imports` and `unused_variables` offer `#[allow(...)]` or removal of the unused item, import or variable.
- Gutter hover no longer opens a symbol hover card over the quick-fix list.
- A warm server that answers empty before its index is in no longer has that answer taken as final.

### Agent

- Tool-call rows expand in place to show the full command, input, content blocks and output, with elapsed time while running; the detail spans the panel, is filled from the theme, and uses `command:` and `terminal result:` headings.

### Interface and CI

- The active dock tab is drawn with a strong, underlined title; a `Broken pipe` on the server's stdin reports the server as gone; the terminal result heading gets a blank line before it.
- The CI gates run on every push and pull request; `lsp-demo.rs` is kept out of Cargo targets.

### Tests

- New unit and GUI checks cover quick fixes, the marks column and themes, the bulb lifecycle, Clippy diagnostics, formatting, save-and-refresh, duplicate/unused fixes and expanded tool-call details.

## [0.7.1] — 2026-12-22

A feature release: the Git panel keeps several repositories of one project in their own tabs and every button of a repository's page acts on that repository, the tabs inside the panels are drawn as tabs, the Files preview shows SVG files, the folder dialog's rows span its width, and the agent can ask the window which project is in front.

### Git

- One tab per repository — nested repositories, Git submodules and linked worktrees — with the tab order kept in `.andy-ide/workspace.json`. The first project open scans once; `Rescan repositories` and `Add repository…` (the window's folder dialog) sit in the `Git` tab's context menu.
- Closing a tab keeps it saved; closing the last tab hides the Git panel and reopening restores the saved tabs. Selecting a tab reloads that repository's Changes and History, each tab opens its exact worktree root, and the tab tooltip names the path and the parent repository.
- `Push`, `Pull` and `Fetch` run against the repository in front — its own work tree, not the project root — and an answer meant for a repository left behind is dropped; switching tabs clears the previous repository's branch list, branch name, commit message and outcome; `Initialise a repository` is offered only when the project has no repository tabs.

### Panels

- Editor document tabs, terminal session tabs and Git repository tabs stand on a hairline as tabs: rounded top corners, square bottom, outlined, the tab in front filled with the paper colour and strong text, the others in the tab colour with dimmed text, the tab under the pointer lifted to the hover colour; a tab's close `×` sits inside the tab.

### Files

- SVG files are previewed as pictures (`resvg`, text and embedded raster images included, two passes like other images, `SVG` note).

### Folder dialog

- Rows span the whole width of the window and the row under the pointer is marked.

### Agent

- The window's MCP server answers `ide_project_info` with the project in front — its root, its name and the path of its `.andy-ide` directory, or `project: null` when none is open — published where a project is put in front as well as on the frame; the ACP note that names the terminal tools names this one too.

### Tests

- New unit and GUI checks cover repository discovery and tabs, the `Git` tab menu commands and the folder dialog's rows, the editor tabs' look, SVG rasterization and preview, and the MCP project answer before any frame.

## [0.6.1] — 2026-12-20

A follow-up to 0.6.0: the Files tab gets a Favorite window for quick directory navigation.

### Files

- `F9` / `F9 Favorite` opens the Favorite window with the fixed `Current project`, `User home` and `Root` (or `C:\` on Windows) entries followed by custom directories. `Shift+F9` adds the active pane's current directory, `Enter` (or a double click) navigates, `Del` removes a custom entry after confirmation, and `Esc` closes without navigating; the fixed entries cannot be removed. Custom entries are saved in `.andy-ide/files.json`.

### Tests

- Unit and GUI checks cover the fixed entries, adding and deduplicating a favorite, saving/restoring the list, navigation by `Enter`, and the delete confirmation/`Esc` behaviour.

## [0.6.0] — 2026-12-19

A feature release: a new two-pane Files tab with file operations, a separate appearance and a full preview mode, plus metadata previews for audio, video, PDF, archives and AI model weights.

### Files

- New **Files** dock tab with two independent panes, starting at the project root and restoring their paths, sorting, columns, hidden-file switch and active side from `.andy-ide/files.json`.
- Keyboard navigation (`arrows`, `PageUp`/`PageDown`, `Home`/`End`, `Tab`, `Enter`, `Backspace`, `Alt+Left`), column sorting, hidden files, per-pane marks (`Insert`/`Space`, `Ctrl+A`, `Ctrl+Shift+A`), mask selection (`+`, `-`, `*`, `/`), directory statistics and narrow scrollbars.
- `F5 Copy`, `F6 Move`, `Shift+F6 Rename`, `F7 New folder`, `F8 Delete`, `F2 Refresh` and `F1 Terminal`: confirmations, target-path editing, detailed item/byte progress, overwrite/skip conflicts, cancellation, validation and centred dialogs with `Enter` confirmation.
- Separate Files appearance in Settings: themes `Auto`, `MC`, `MC Dark` from Midnight Commander skins, fonts `Hack`/`JetBrains Mono`/`Geist Mono`, marked-row styles (`Color only`, `Bold`, `Underline`, `Inverse`, `Bold + underline`), separator colour, pane frames, full-height column dividers and footer statistics. Values are stored as `files_theme`, `files_font`, `files_mark_style` and `files_line_color`.
- New workspace crate `ide-files` for listing, sorting, operations and archives; MIT attribution is in `crates/ide-files/NOTICE`.

### Preview (F3)

- Preview in the opposite pane: text with truncation marker, binary `file`-style description and hex dump, two-pass images with EXIF thumbnails and natural-size display for small images.
- Audio header parameters and all tags through `lofty`; 3-second archive listing, virtual archive directory navigation on `Enter`, recursive extraction from archives with `F5 Copy`, and 13 archive families including ZIP, TAR variants (gz/bz2/xz/zst), 7z, RAR, ar/a/deb and single compressed files.
- PDF first-page rendering via pure-Rust `hayro`; video container/stream/tag metadata via `ffprobe` with built-in MP4/MOV/MKV/WebM fallback; header-only metadata for `.safetensors`, `.gguf`, `.onnx` and `.basalt` model weights.
- Non-text `Enter` opens the system application by association (`xdg-open`/`open`/`cmd start`) with an `Opening …` spinner and success/error status; text files still open in the editor.

### Agent

- After a finished turn, refresh the provider account limits with a silent `/usage` command when the agent supports it, at most once every ten seconds, captured off the conversation.

### Tests

- New unit and GUI tests cover the Files panel, selection, dialogs, theme/font/mark settings, operations, archive browsing/extraction, all preview kinds including model weight metadata, system-association opening and the agent `/usage` refresh.

## [0.5.1] — 2026-12-18

A follow-up release to 0.5.0: the editor has its own colour schemes and fonts, every panel's top block and the Editor/Terminal inner tabs live in rounded bubbles with shared height controls, and the dock now uses `egui_stack`.

### Editor

- Editor colours and fonts are independent of the window theme and global font size: Settings → Editor selects `Editor theme`, `Editor font` and `Editor font size`, saved in `config.toml` as `editor_theme`, `editor_font` and `editor_font_size`. `Editor theme` defaults to `Auto` (follow the interface Dark/Light); the fixed schemes are Dark, Light, Monokai, Dracula, One Dark, Solarized Dark, Solarized Light, GitHub Dark, Borland, Cobalt, Cobalt2, Night Owl, Tokyo Night and Nord, with palettes checked against their official upstream sources.
- `Editor font` chooses Hack (default), JetBrains Mono or Geist Mono; the editor uses separate named font families so the interface, Markdown and terminal monospace text stay unchanged. `Editor font size` ranges from 8 to 32 pt and defaults to 13 pt.
- Each scheme paints the editor background, foreground, syntax tokens, selection, occurrence, search matches, caret, gutter and git margin marks.

### Panels and layout

- Every panel top information/action band (Projects, Problems, Diff, Git, Agent) draws in a rounded bubble of exactly the chosen height with its controls centred; Git and Agent use the shared setting instead of separate height settings.
- Editor file tabs and Terminal session tabs draw in the same rounded bubble; the active inner tab is marked by a bold label and the selection background.
- Settings → View has shared `Panel header height` and `Inner tabs height` controls (13–64 px, default 24 px), alongside `Tabs height` (13–24 px); the values are clamped on load and saved as `header_height`, `inner_tabs_height` and `tabs_height`.
- History is no longer offered in the Panels menu, Settings → Panels or the command palette, since history is shown in Git; a saved layout carrying History drops that tab on load.

### Dock and dependencies

- The dock moved from the vendored `egui_dock` 0.23.0 patch to `egui_stack` 0.33.0 with the `serde` feature, and the unused `vendor/egui_dock` tree was removed.
- `shadcn-egui = 0.10.1` enables the `font-jetbrains-mono` and `font-geist-mono` features for the editor font choices.

### Tests

- New GUI and configuration checks cover the panel header and inner-tab geometry and centring, the shared height settings, the retired History panel, and the editor theme and font selection.

## [0.5.0] — 2026-12-18

A feature release: a new shadcn-egui interface with named colour palettes, an application title bar
with its own window controls and edge resizing, and clearer agent account figures. The window now
runs on egui/eframe 0.38.1.

### Interface

- The chrome, menu and status bands, dock tabs, dialogs, settings and main action buttons use
  `shadcn-egui` 0.10.1 (`mira` style), with a blue-grey dark palette from the agent-panel concept
  and a matching light theme. Existing fonts, desktop density and the custom editor, terminal,
  Markdown and dock renderers remain.
- Named colour palettes: `Agent`, `Neutral`, `Zinc`, `Stone`, `Blue`, `Green`, `Rose`, `Violet`.
  Pick one in Settings → View → Palette or set `palette = "Blue"` in `config.toml`; `Agent` is
  the default and is not written to the file.
- Compact shadcn buttons in the agent panel, settings, Git, search, tree and dialogs. The prompts,
  folder picker and rename dialog use the shadcn dialog, and the status bar is a neutral band.

### Window

- Outside macOS the window has no desktop title bar: the menu row drags the window, double-clicks
  maximize or restore, and carries compact minimize, maximize/restore and close buttons. macOS
  uses a full-size content view with hidden title and title bar, keeping the system traffic lights.
- The undecorated window has resize handles on all four edges and corners with matching cursors;
  they are disabled when maximized or full screen. Edge detection reads raw press events so a late
  release after a Wayland compositor resize does not latch the edge, and tooltips or popups do not
  block it.

### Agent

- Provider account limits are normalized into one figure with top-up credits in brackets beside
  them when both are reported. The account figure comes before context usage in the status row, so
  narrow windows keep the account allowance visible.

### Dependencies and tests

- egui/eframe 0.36.2 → 0.38.1, `egui_dock` 0.23.0 with the vendor patch, `egui_commonmark` 0.27.0
  and `egui_kittest` 0.38.1. `shadcn-egui` 0.10.1 is pinned; no Node.js/pnpm build step is added.
- New GUI checks cover the title row buttons, edge and corner resizing, the lost-release latch and
  the dialog/button layouts.

## [0.4.1] — 2026-12-16

A patch release: the agent conversation now shows a local timestamp on every row and keeps those
times when a restored session replays its history. The release workflow also gates publishing on
the tests explicitly.

### Agent

- Every row of the agent conversation is marked with its local arrival time in `HH:MM:SS`, drawn in
  the same muted grey as the time beside `Agent`: the person's prompts, the agent's answers, and
  the panel's thinking, tool, image, note and service rows.
- Times are saved per project and session in `.andy-ide/agent-history.json`; a restored session
  replays them beside the matching rows. Rows without a saved time are shown without a timestamp
  instead of the load time.
- A streamed answer takes the time of its first piece; the saved row is updated with the full answer
  text so it matches on replay.

### Release workflow and tests

- `gui_tests::the_language_server::the_server_is_brought_back_when_the_wait_is_over` waits for the
  broken language-server worker to report its exit instead of counting two frames, removing a
  timing failure on loaded CI runners.
- `publish` now lists `test` in `needs` and requires `needs.test.result == 'success'`, so a failed
  test gate skips every build and publishing step.

## [0.4.0] — 2026-12-15

A feature release: the terminals now belong to the project they were opened in, keeping their panes,
their output and their command history when the project is left and restored, while the shells
themselves start fresh. Project switching and startup also stop blocking the window on large trees.

### Terminal

- Switching projects stops the shells of the project being left instead of leaving them running in
  the background, and starts fresh shells in the root of the project being opened. The number of
  panes, the active pane and its scroll position are remembered per project.
- Each pane's output history — the full scrollback and screen, with SGR colours — is saved to the
  project's `.andy-ide/terminals.json` and restored as scrollback above the new shell. A saved pane is
  capped at 2 MiB; the oldest lines are dropped first. Closing a pane or the last terminal clears
  what it had saved.
- Command history is kept per project and per pane in `.andy-ide/terminals/history-<id>.history` and
  handed to the shell through `HISTFILE`; typed commands are also recorded by the window so the
  history survives leaving a project abruptly, not only a clean shell exit.
- Closing the window and leaving a project stop their shell processes.

### Performance and stability

- The project file watcher is set up off the UI thread and skips ignored and git-ignored directories
  (`.targets`, `target`, `tmp`, `.cache`, vendor submodules included), which removes the long UI
  stalls when switching projects and speeds up startup on large workspaces.
- Git status and history are read in the background, and Git status skips walking submodule working
  trees (the same rule as `git status --ignore-submodules=dirty`): a repository with large vendor
  submodules stays responsive.

### Status bar

- Restoring a project no longer leaves `N tabs restored` on the line: the status line names the
  active file instead.
- The language server's `processing` indicator now disappears when the server reports itself
  quiescent (rust-analyzer's `experimental/serverStatus`) or shortly after its handshake when it
  reports no status at all, instead of staying until the first hover or jump.

### Agent

- Any selection in the agent conversation — an answer, a code block or the person's own message — is
  copied when the mouse button is released, regardless of where the pointer ends up.

## [0.3.1] — 2026-12-13

A maintenance release focused on making the window quieter and more predictable during everyday use.

### Git panel

- Git status and history are refreshed on panel entry, project changes, and completion of Git actions
  instead of being reread on an idle timer. Background network operations still report completion while
  the window is open.
- Large histories use virtualized rows, so only the commits visible in the scroll area are laid out and
  painted.

### Interface

- The close controls on the `Terminal`, `Git` and `Agent` tabs, the close-all control, and the panel
  collapse arrows are visibly smaller while their click targets remain unchanged.
- The active tab stays in place while the agent works.

## [0.3.0] — 2026-12-11

The agent's pictures, in the conversation: an image an agent returns is drawn in the chat history
as a thumbnail, and one click starts a save of the original file. Two agent-panel fixes from the
same stretch ride along.

### Chat images

- A message that carries an image draws the image in the history: a thumbnail fitted to the panel's
  width, its proportions kept, its height capped at 240 pt so one picture cannot fill the panel.
  The split the panel lives in moves aside to make the room, and the panel wakes itself when the
  conversation grows, so an answer that arrives while another tab is in front is still drawn.
- The image is decoded once, off the UI thread, and kept in a cache keyed by the picture's content
  (SHA-256). Scrolling and repaint read the cache and never re-decode; the cache dies with the
  conversation that needed it. What exceeds the decode's limits — a side over 4096 pixels, more
  than 16 million pixels, 32 MiB delivered — is refused with the reason on the line, not attempted.
- A click on the thumbnail opens the save flow in the panel: it names the directory the file will
  be written to, prefills a name taken from the agent or derived from the picture's source, and
  writes the original bytes the agent delivered — never a re-encode, never the thumbnail. A save
  into a name that already exists is refused on screen rather than replacing the file.
- Cancelling the save writes nothing. A write that fails is an error on screen, never a panic.
- A picture that cannot be shown still says what it is: an unsupported format is named with its
  format — a JPEG, a WebP or a GIF this build cannot decode is named, not dropped; a corrupt
  payload keeps its source on the line; a picture that never arrived is a missing file with its
  source. No empty card, no silence.
- On the wire, an image an agent sends in a message arrives at the panel as one image event the
  history can show, instead of ending as text.

### Agent

- A project the agent cannot reach is refused with the reason, not with a loop. An agent running
  in a container sees the paths mounted into it, not the whole disk; a project outside them is
  answered at `session/new` with a refusal. That refusal reached the panel as "did not answer
  within 60 s" — the connection thread's own words never left the wire record — and the panel
  started the agent again five times over, replacing the reason with a countdown. The refusal now
  arrives as itself: the folder, the agent's own words, and the reason a folder can be refused.
  Nothing retries it; Start still asks again, because that is a person asking. A status too long
  for the header's row is drawn under it and wrapped, instead of running off the right edge.

## [0.2.1] — 2026-12-07

A patch release for the terminal tools the agent reads over MCP: they went quiet whenever the window
was not drawing itself.

### Terminal

- `ide_terminal_list`, `ide_terminal_active`, `ide_terminal_tail_lines` and
  `ide_terminal_tail_calls` answer from the session's screen instead of from the window's draw
  frame. The server used to queue each request and compute the answer in the frame — so a
  minimised window, a window on another desktop, or one behind a compositor that sends no frame
  callbacks drew nothing and answered nothing, and every call from the agent timed out after ten
  seconds. The screen is read where it lives, in the terminal's parser, behind the lock the reader
  thread already takes; the window only publishes which panes it has. The queue, the wake and the
  timeout are gone.

## [0.2.0] — 2026-12-06

The window's terminals are readable by the agent now: `ide-terminal` is an MCP server inside the
window itself, reached over streamable HTTP on the docker bridge — no separate binary to copy into a
project, no socket to keep alive. The rest is the work between the two releases: the menu and the
palette of a standard editor, a settings dialog, a project tree that writes, a terminal whose
selection follows the text, and an agent panel that keeps its conversations where they belong.

### Editor

- The project tree creates, renames and deletes files and folders.
- A file opened from the tree, or picked in Quick open, brings the editor forward.

### Window and menus

- A menu bar as in a standard editor: File, Edit, View, Go, Terminal, Panels, Help.
- The command palette on `Ctrl+Shift+P` and `F1` — every command of the window in one list.
- The window follows the VS Code palette and its proportions.
- Settings are a dialog with sections of their own — View, Editor, Panels, Tools, Agents, Keys and
  About — and the interface scale is a row of sizes rather than a slider.
- A panel put away comes back to the leaf it was taken from.

### Terminal

- The selection follows the text while the shell prints, and while the scrollback moves under the
  wheel; `Ctrl+C` reaches the program instead of the window.
- The agent reads the window's terminals: `ide_terminal_list`, `ide_terminal_active`,
  `ide_terminal_tail_lines` and `ide_terminal_tail_calls`. The server lives in the window itself and
  the session names it by URL, so nothing is copied into the project and no socket is left in it.

### Agent

- The conversation list holds this project's conversations, and only the ones opened here.
- A typed `/stop` ends the running answer, and a stopped answer leaves its line in the conversation.
- A context compaction the agent runs on its own initiative is visible while it runs: a row that says
  the summary is being written, the foot naming the silence instead of blaming the agent for it, and
  the message field held until it ends — a message typed into a conversation that is being rewritten
  under it was a message nobody answered. Both spellings of the fact are read: the protocol's own
  `compaction_update` and the `_meta.hermes.compaction` Hermes sends.
- A model change clears a turn the agent lost when it restarted.

### Git and language servers

- The commit list refreshes after a push, and a history row shows five names and counts the rest, so
  a tag is not pushed out by the branches.
- A language server that crashed is noticed and started again instead of being waited on.

### Launch

- A launch that starts in the home — which is where a desktop launcher puts every program — opens the
  newest recent project that no other window has, and keeps one of its own
  (`~/andy-ide/projects/default`) for when they are all open. One project, one window: a project
  already open elsewhere is refused instead of being edited twice.

### Not in this release

- A file opened on a version from a commit, and a diff against an arbitrary base.
- Regular expressions in the project search.
- Reassigning the keys (the table is read-only).
- The five language servers beyond rust-analyzer are not bundled; they are looked up in `PATH`.
- The macOS bundle is ad-hoc signed unless a Developer ID is in the repository's secrets, and not
  notarised unless a notary profile is too — the README says what that costs on first launch.

## [0.1.0] — 2026-11-04

The first release: an editor that is usable for a day's work on a real project, with a language server,
a shell, git and an agent in the same window. Six milestones of the technical requirements are closed;
what is not in it is listed at the end.

### Editor

- Rope-backed text, tree-sitter highlighting for twelve languages, tabs with a caret kept for every open
  file, and an undo history per file that survives a save.
- Find and replace in the file (`Ctrl+F`, `Ctrl+H`): every match painted, the caret walked through them,
  `Replace all` as one step of undo.
- Indentation that follows the settings — width in columns, spaces or a tab, trailing whitespace taken
  off a saved file, autosave on a period — with each file keeping the indentation it was opened with.
- Markdown preview beside the source (`Ctrl+Shift+M`), its own renderer for tables and code.
- Atomic save, a file watcher that reloads a file changed elsewhere without losing edits, and a status
  bar that says what happened.

### Navigation, through a language server

- The client in `ide-lsp` speaks the protocol to a real child process: definition (`F12`, `Ctrl+Click`),
  implementations of a trait, references, incoming calls, the symbols of a file and of the project, a
  hover, the other uses of the symbol under the caret, a rename previewed before it is applied, a
  completion list, and the parameters of the call being written.
- A server that dies — or never starts — is noticed, dropped, said out loud, and brought back with a
  growing wait (0.5 s, 1 s, 2 s); after three deaths in a row the window stops and says so, and a
  person's own question starts one at once. The server of a project is dropped when the project changes.
- The servers this build knows are rust-analyzer, pyright, gopls and clangd; each one's command and
  arguments can be replaced in the settings, and its presence is reported instead of being fatal.

### Terminal

- A shell on a real pseudo-terminal with 2000 lines of scrollback (the number is a setting), several
  sessions in a strip of tabs, the keys going to the panel that was clicked last, the cursor-key mode
  and the mouse mode the program asked for.
- `Ctrl+Click` on a URL or a `file:line` in the output opens it — the page in the browser, the file at
  its line in the editor.

### Panels and layout

- Every panel is a place, not a document: the `Panels` menu lists them with their keys, the `×` on a tab
  puts a panel away without ending what is in it, and a panel comes back to the leaf it was taken from,
  beside the panels it stood with. Panels, their places and what was put away are remembered with the
  project, so the next launch — or a move to that project through the `Project` menu — is the window that
  was left.
- The light theme is drawn as three surfaces rather than one white sheet, and the window's own chrome
  (menu band, tab strip) has its greys.

### Git

- The panel follows the working tree (`gix`, no process per repaint), stages and unstages, opens a diff
  with the lines coloured, writes a commit, and finds it again in the history with the names beside it,
  a commit's files and the diff of the one in front. A branch is switched only where the real `git`
  agrees the work is safe, and a failed `push` is shown in the words `git` printed.

### Agent

- A panel that drives an ACP agent: conversations, permissions asked as cards, choices, the context
  figure of a conversation, the limits of a subscription, and desktop notifications while the panel is
  not in front. Agents are configuration — `.andy-ide/agents.toml`, and the settings offer it as a form.
  A crashed agent is started again on its own, unless that is switched off.

### Settings, files and projects

- One modal dialog (`Ctrl+,`) with seven sections — `View`, `Editor`, `Panels`, `Tools`, `Agents`,
  `Keys`, `About` — and no `Apply`: the window's part is written the moment it is changed, and the
  project's part with the project. The interface scale is a row of sizes; keys are listed from the one
  registry the window answers to.
- The tree makes, renames and deletes files and folders; a rename takes its tab and its buffer with it,
  and a delete of a file with unsaved edits is refused.
- Projects are opened from a list, from a folder dialog the window draws itself, and from the command
  line; a project can be forgotten from the list without touching its directory.

### Packaging

- Releases for Linux (x86_64 and aarch64 tarballs, and an AppImage), Windows (x86_64) and macOS
  (universal `.app` in a zip), built by `.github/workflows/release.yml` on a tag, with checksums.
- `andy-ide --version` and `andy-ide --help` answer without a window.

### Not in this release

- A file opened on a version from a commit, and a diff against an arbitrary base.
- Regular expressions in the project search.
- Reassigning the keys (the table is read-only).
- The five language servers beyond rust-analyzer are not bundled; they are looked up in `PATH`.
- The macOS bundle is ad-hoc signed unless a Developer ID is in the repository's secrets, and not
  notarised unless a notary profile is too — the README says what that costs on first launch.

[0.4.0]: https://github.com/UncleAndy/andy-ide/releases/tag/v0.4.0
[0.3.1]: https://github.com/UncleAndy/andy-ide/releases/tag/v0.3.1
[0.3.0]: https://github.com/UncleAndy/andy-ide/releases/tag/v0.3.0
[0.2.1]: https://github.com/UncleAndy/andy-ide/releases/tag/v0.2.1
[0.2.0]: https://github.com/UncleAndy/andy-ide/releases/tag/v0.2.0
[0.1.0]: https://github.com/UncleAndy/andy-ide/releases/tag/v0.1.0
