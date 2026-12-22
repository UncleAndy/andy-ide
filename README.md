# andy-ide

A desktop IDE in Rust: projects, files, syntax highlighting, code navigation, an embedded
terminal, Git, and AI agents in one window.

## Defining property

Every capability lives in its own library crate that knows nothing about the GUI. Only the
`andy-ide` crate depends on `egui`/`eframe`. Code navigation is delegated to language servers
(LSP) instead of reimplementing a compiler front end, and agents speak ACP, so attaching a new
agent is a configuration entry rather than a code change.

```
                 +---------------------------------------------+
                 |                andy-ide (UI)                |
                 |  dock panels - editor - tabs - status bar   |
                 +----+--------+--------+--------+--------+----+
                      |        |        |        |        |
                 ide-core  ide-buffer ide-syntax ide-lsp  ...
                      |        |        |        |        |
                 projects   rope+undo  tree-    language  terminal
                 config     cursors    sitter   servers   (ide-term)
                 sessions                     agents (ide-agents)
                 fs watch                     git    (ide-git)
```

## Download

The releases are built on GitHub runners from the tag of the version, and every file has
a checksum in `SHA256SUMS` beside it: [**the latest
release**](https://github.com/UncleAndy/andy-ide/releases/latest).

| Platform | File |
|:--|:--|
| Linux x86_64 | `andy-ide-<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Linux aarch64 | `andy-ide-<version>-aarch64-unknown-linux-gnu.tar.gz` |
| Linux, any desktop | `andy-ide-<version>-x86_64.AppImage` |
| Windows x86_64 | `andy-ide-<version>-x86_64-pc-windows-msvc.zip` |
| macOS, both architectures | `andy-ide-<version>-universal.app.zip` |

The AppImage is one file: `chmod +x` it and run it, the window system's own libraries
are the only thing it wants from the host. The tarball is built on Ubuntu 22.04, so it
needs glibc 2.35 or newer. The Windows build is not signed with a commercial certificate
and the macOS bundle is ad-hoc signed unless the repository carries an Apple Developer
ID: the first launch of each says so, and [the release
notes](docs/release-notes/0.1.0.md) say exactly what to do about it.

From a checkout, `cargo run -p andy-ide -- --project <dir>`, or through the flake — `##
Build and run` below. `andy-ide --version` and `andy-ide --help` answer without a
window.

## Status

Milestone M1 (framework and editing) is complete: window with dock panels, project tree,
rope-backed editor with tree-sitter highlighting for twelve languages, tabs, quick open,
find and replace in the file (`Ctrl+F`, `Ctrl+H`: every match painted, the caret walked
through them, `Replace all` as one step of undo), a session that comes back — the tabs, the
layout, the caret of every open file, and the switches the window keeps — atomic save,
filesystem watching, Markdown preview, dark and light themes.
Acceptance report: [`docs/M1_acceptance.md`](docs/M1_acceptance.md).

Milestone M2 (navigation through a language server) is done: the
LSP client in `ide-lsp` speaks the protocol to a real child process, and everything it can
answer is reachable from one door — the editor's context menu. `F12` and `Ctrl+Click` go
to the definition, `Ctrl+Alt+B` lists the implementations of a trait, `Shift+F12` lists
the places a symbol is used, `Ctrl+Alt+H` the places that call it, `Ctrl+F12` shows the
structure of the file and `Ctrl+Alt+Shift+N` searches the symbols of the project. Resting
the pointer on a symbol shows its signature, and the other uses of the symbol under the
caret are dimmed behind the text. `Shift+F6` renames the symbol under the caret: the
server's answer is shown as a list of the places it would change, and nothing is written
until Enter is pressed on that list. The problems panel shows what the server published.
Every item of that menu names its key beside it, and the ones that need a symbol under the
caret are greyed out when the caret stands on no name.
The server is a process this window does not own, and it can die — or never start at
all. The window notices it on the frame that would have waited for an answer: the dead
client is dropped, the status bar says so, and the server is brought back for the file
in front after half a second, a second, two — the wait grows with each death in a row,
so a server that dies on start is not started again at the speed of the display. After
three the window stops trying and says that navigation waits for a question to be asked
again; a person's own question starts a server at once, because a person is not a loop.
Everything the dead server said about the code — the marks of the symbol under the caret
— goes with it.
A word is completed from the server as well: the list appears by the caret once the word has
rested, the arrows walk it, `Enter` takes it, `Esc` closes it until the next letter, and the
list and the hint yield to each other. After a `.` or `::` the list is asked for at once and
holds the members of what stands before it, narrowing as letters are typed; a method is taken
with its brackets and a place for the caret, and the caret goes inside them — or after them
when the method takes no arguments.
The client today asks a server for a definition, the implementations of a trait, the places
a symbol is used, the places that call it, the symbols of a file and of the project, a
hover, the other uses under the caret, a rename, a completion and the parameters of the call being written, and for nothing else.
Acceptance report: [`docs/M2_acceptance.md`](docs/M2_acceptance.md).
Plan and state:
[`.hermes/plans/2026-11-02_andy-ide-m2-navigation.md`](.hermes/plans/2026-11-02_andy-ide-m2-navigation.md).

Milestone M3 (terminal) is done: `ide-term` runs a shell on a real pseudo-terminal
(`portable-pty`) and emulates the screen (`vt100`, 2000 lines of scrollback); the bottom
strip of the window is one row of tabs, so `Terminal` and `Problems` share it and whichever
tab is in front uses the whole width. Keys go to the panel that was clicked last, and a
terminal that has just come to the front takes them without being clicked first — coming
to a terminal is coming to the keyboard; a click elsewhere gives them back. Arrows
and `Home`/`End` follow the cursor-key mode the program asked for, and `F1`..`F12` are
sent as xterm sends them, and clicks reach a program that asked for the mouse
(`mc` selects the file under the pointer). With `Shift` held the mouse works for the
terminal again: a drag picks text even out of a program that wants the mouse, and
`Ctrl+Shift+C` or `Ctrl+Insert` copies it, and `Shift+Insert` pastes. A pick is kept in
lines of the text — counted from the oldest line the session still keeps — rather than
in rows of the window, so it goes with the words whether the view is scrolled or the
shell prints below it, leaves sight with the lines it was made on, and comes back when
they do. `Alt+F12` brings the terminal forward, `View` names both panels. Sessions live
in a strip of their own above the screen: `+` opens another shell, `×` closes it with
its process. A URL or a `file:line` in the output is a link: `Ctrl+Click` opens it — the
page in the browser, the file at its line in the editor.
strip of their own above the screen: `+` opens another shell, `×` closes it with its
process. A URL or a `file:line` in the output is a link: `Ctrl+Click` opens it — the
page in the browser, the file at its line in the editor.

Every panel of the window is a place, not a document, and every one of them can be put
away: the `Panels` menu lists them all with the key that calls each one, and the `×` on
a tab means the same thing. It is a menu of its own, apart from `View`: a panel is not a
way of looking at a file, and it was the one line there that could empty half the
window. Putting a panel away is not throwing it out — a shell keeps running, a
conversation keeps its words, the changes of a repository keep their places — and the
panel comes back where it was: into the leaf it was taken from, beside the panels it
stood with, which is the arrangement a person made. Only a panel whose leaf is gone goes
where its kind belongs — the files on the left, the code in the middle, everything else
along the bottom beside the problems — and that arrangement is kept with the project, so
a window reopened puts a put-away panel back where it stood. Which panels are on screen,
and where each of them stands, are remembered with the project in `.andy-ide`: the
layout is written out together with the list of what was put away, so the next launch is
the window that was left — and so is a move to that project through the `File` menu,
which brings its panels, their places and the agent that was on duty in it, rather than
a window built again from the defaults. A layout is read back, not rebuilt — a panel
that was dragged somewhere of its own stays there, and only a panel the layout has never
heard of is put where its kind belongs. A project opened for the first time starts
without the `Diff` and `History` panels: the Git panel says the same things from inside
itself, and a window with fewer tabs is a window where the ones that are there can be
read.

The tree is a place to work in, not only to read: the `New` menu in its header makes a
file or a folder in the project root, and every row has a menu of its own — a new file
or folder beside it, a rename, a delete. A file made there opens at once and a folder
made there stands open. A renamed file takes its tab and its buffer with it: renaming in
the tree is the same file under another name, and a tab left on the old path would save
into a name that is gone. A delete asks first and says what goes — a folder goes with
everything in it — and a file with edits that are not saved is refused rather than taken
away, because the words on the screen are the person's and the file is the only place
they are written. A name with a separator in it, or one that already stands there, is
refused too: a dialog that can destroy a file on a typo is a dialog a person learns to
fear.

Plan and state:
[`.hermes/plans/2026-10-28_andy-ide-m3.md`](.hermes/plans/2026-10-28_andy-ide-m3.md).

Milestone M4 (git) is done: every one of its acceptance criteria is met — the panel
follows the changes, a diff opens with the lines coloured, a commit is written and is
found again in the history, a branch is switched only where the real `git` agrees the
work is safe, and a failed `push` is shown in the words `git` printed. What the milestone
has not got is an acceptance report of its own, the way M1 has one.

`ide-git` reads the repository through `gix` — no
process per repaint, and no lie when `git` is absent or wrapped: the branch, the dirty
bit and the list of changes, with `git status`'s two halves kept apart (in the index
against `HEAD`, on disk against the index), so a file staged and then edited shows
twice. The `Git` panel sits beside `Problems` and `Terminal` in the bottom strip
(`Alt+9`), names the branch, groups the changes under the two headings and opens a
file when its row is clicked; a project that is not a repository says so instead of
showing an empty list. A row is the letter `git status` prints, in the colour of what
happened to the file, then the whole repository-relative path with its directories
dimmed — the folder above a name is what tells two `mod.rs` apart — and the row itself
is the click, the whole width of it, so a list is not something a person has to aim at. What
is in the index reads differently from what is not: the letter goes to lower case — `m`, `d`,
`r`, `a` — and the whole row turns green, because the halves of `git status` hold the same
paths and, without that, a staged file and a changed one were told apart only by the group it
sat under.
A single click selects a change, a double click opens the file, and `Enter` shows its
diff under the list, in the panel itself — both sides read where they live, `HEAD`'s
tree and the index as objects, the work tree as a file, so looking at a diff cannot
disturb the work in progress. `Stage`, `Unstage` and `Stage all` move changes into the
index and `Commit` writes them with the message in the field. Reading is native; writing
is the real `git`, so hooks, signing and commit templates behave exactly as they do on
the command line, and a hook's refusal is shown in its own words. `History` is the
panel's other window — a choice inside the tab, not a tab of its own: it lists the last
two hundred commits newest first, each row the short hash, the names that point at it —
`HEAD`, `main`, `origin/main`, the symbolic `origin/HEAD`, a tag — the message beside
them and the day at the right edge of the row. The arrow keys, `PageUp`/`PageDown` and
`Home`/`End` walk the list, the row in front is marked and scrolled into sight, and
`Enter` on it — or a double click — opens the commit in the same pane under the list: on
the left the files it changed, each with the letter `git status` would print and the
lines it added and removed, and beside them the diff of the file in front — a click
picks another file, because a commit is read by walking what it changed, and six file
headers in one string are not a list; the line between the two is a hand's to move, so a
deep path or a wide diff gets the room it needs. A panel that opened another panel would
take the person away from the list they were reading, and the list is where they were.
The branch named at the left of the row, with a `▾` beside it, is itself the menu that
switches `HEAD` and starts new ones — through the real `git switch`, so a dirty tree
that would lose work is refused by `git` itself instead of by a guess — and the commands
that talk to a remote stand in the corner of the row, away from the switches, because a
`Fetch` beside a `Changes` reads like one more way to look at the list.
In the editor, the margin of
every open file carries a three-pixel stripe beside each line that the index does not
have yet — green for a line the file added, blue for one it changed, red where a line
went away — and staging a file takes the stripes away. A repository with a remote gains
`Fetch`, `Pull` and `Push`: they run on a thread of their own, so the window stays usable
while the network thinks, and `Pull` refuses to do anything but move the branch forward —
a panel with no conflict editor does not start a merge it cannot finish. `Ctrl+Shift+B`
blames the line under the caret — the whole file is walked once, natively, and the status
bar names the commit, its author and its date until the buffer is edited or the chord is
pressed again. A project that is not a repository yet is offered `Initialise a
repository`, which runs `git init -b main` in the project root.

Plan and state:
[`.hermes/plans/2026-10-28_andy-ide-m4.md`](.hermes/plans/2026-10-28_andy-ide-m4.md).

Milestone M5 (agents) is done: the panel holds a conversation with an agent, a permission is
asked before the agent is allowed to do anything, and a second agent is a table in `agents.toml`.
What travels with a request is the person's words: the project root reaches the agent as the
session's `cwd`, and whatever else it needs it reads itself, through the terminal it was configured
with. An edit is likewise the agent's own business: this window neither reads nor writes files for
it, asks for no confirmation of an edit, and leaves the review of what changed to the person.

Acceptance: [`docs/M5_acceptance.md`](docs/M5_acceptance.md).

`ide-agents` speaks the Agent Client Protocol over a child process's standard input and
output — one JSON-RPC message per line, a deadline on every wait, two threads per agent so
that nothing waits where the window is drawn. Which agents exist is `agents.toml`, not
code: a second agent is a table in that file, and a project's copy wins over the user's.
The panel claims neither file capability in the handshake and never serves `fs/*`, so there
is nothing of that machinery to keep. The paragraph about `_meta.fileAccess` below says the
same thing to the agent, where it looks. `crates/ide-agents/src/bin/acp_test_agent.rs` is
a stand-in agent the tests drive, so the client can be exercised without a model
installed.

The panel is `Alt+0`: a list of the agents in the file, the conversation as it arrives, a
field whose Enter sends, and a permission question that stops the turn until it is
answered. The command that starts it is a field, not a hidden line of a file:
there is no complete list of ACP agents, so `hermes acp`, a path to something built this
afternoon, or `npx …` can be typed and started — read as a command line, with quotes and
escapes, and run without a shell in between, so `;` and `` stay characters of a file
name rather than becoming a second command. `Remember` writes it into `agents.toml`. The
session lives on a worker thread — the panel posts what was typed, the
worker pumps what the agent says — so an answer is drawn while it is still being written.
An agent has two fields on one row: the name the list shows, and the command that starts it.
There is no field for the terminal, because the terminal belongs to the agent — Hermes has
its own, configured there. What the editor does instead is say so: it claims no `fs/*` and
no `terminal/*` in `initialize`, and `session/new` carries `_meta.fileAccess = "terminal"`
with a note that every file operation should go through the agent's own terminal, in the
directory named there.

The hint about the symbol under the pointer belongs to the visible text and nothing else.
The editor allocates a rect the size of the whole document, so "the pointer is inside the
editor's rect" was true over every panel below it; the place is published only when the
pointer is over the part of the text that was actually drawn. Its prose is read as Markdown —
servers document in Markdown, and a hint that shows the asterisks shows the source, not the
documentation — while the signature keeps its monospace face. It is a window rather than a
picture of one: it stays for a moment after the pointer leaves the symbol, so the hand can
reach it, and while the pointer is on it it does not go away at all — the wheel scrolls an
answer too tall for the screen, the text can be selected and copied, links can be followed.
The hint grows to its whole text as long as the window has room; the scroll bar is what
happens when the window is smaller than the answer, not a habit. While the pointer is on
the hint nothing is asked about the code behind it — the hint floats over the text, and the
symbol under a window is not a symbol the person is pointing at.

A conversation outlives the window. The project keeps the agent's session id in
`.andy-ide/agent-session.json`, beside the layout, and the next launch asks the agent to
pick that conversation up — `session/load` when the agent says it can, a new session when
it does not remember, and nothing said about the difference an agent's memory cannot
account for. The id is written the moment the agent names it rather than on the way out: a
crash is the case where a conversation is most wanted back. It is kept per agent — one
row per name in `agents.toml` — because an id offered to a different agent asks a
stranger to remember somebody else's afternoon, and a single record would be
taken by whichever entry ran last, leaving the other one with nothing to come back to.
The project also writes down which conversations are its own, and the `Sessions` list is
drawn from that record: the agent answers about every project it serves, and every
conversation had in a directory at that — a list drawn from its answer was the list of
everything. A conversation opened here is written the moment the agent names it, and one
a person moves to from the agent's own list is written down the same way; the whole of
that list is one row at the bottom of the panel, so nothing becomes unreachable.
A start empties the panel first: a restored conversation is replayed by the agent, and
the words of the one before are not its own — left on screen they read as a history the
agent in front has never seen.

The foot of the panel is the field, and one row under it: the facts about the turn on the left —
how long it is taking, which model is answering, how hard it is thinking, how much of its context
window is spent — and the button on the right, which is `Send`, or `Cancel` while an answer is
being written: the person is then either sending the next message or finishing with this one.
`Cancel` ends the turn and not the agent — it is asked to stop through ACP (`session/cancel`),
the answer ends with the turn's own `cancelled`, and the process stays where it is. `Stop`, in
the row above, is the other door: that one ends the session. All three choices among the facts
are menus, and all three are answered by the agent, not by us. Anything the agent does not report is a
dash rather than a guess — and so is a balance whose account belongs to another provider than
the model in front: the agent keeps its own last accounting, whoever made it, so a turn on one
provider can carry the numbers of the one that answered before it. A provider that reports no balance but does report limits — a subscription answers with
a rolling, a weekly and a monthly window — puts all of them in the same place as one
figure, `Limits: 96% (w:99% m:98%)`: the rolling window in front without a letter,
because it is the one that answers what is left today, then the week and the month by
their letter in the brackets — a week that runs out first is still written down — and
every window with its reset on hover. A subscription with no rolling window is led by
the one that runs out first.
The facts share the button's row and never wrap: a row that wraps is a
second row, and the second row is the height of the foot, which belongs to the field alone — a
figure gaining a character (the timer does it several times a second) would otherwise make the foot
a line taller, on a panel that is repainted only when something moves. What does not fit is left
out with a mark, which is cheaper than a line the conversation loses. The shell opens in the
project's own directory, and the agent is told that directory the moment the session is opened.

A model is listed under the provider that serves it. An agent wired to several providers
offers a flat list nobody can read, so the models are grouped by the part of their id before
the first `/` or `:`, each group folding away — the provider is the first thing a person
picks by, and the row under it names only the model.

Next to the model is the level of thinking. ACP carries it as a *setting* of its own
(`configOptions`, category `thought_level`), apart from the mode, which is what the agent may
do without asking: the panel shows the levels the agent names — for Hermes, `none`, `minimal`,
`low`, `medium`, `high`, `xhigh`, `max` and `ultra` — and sends the pick back with
`session/set_config_option`. An agent that offers no such setting gets a level button that
says so rather than a menu it would refuse: over ACP that is Hermes 0.22.5, where the level
belongs to the model in the Hermes profile
(`agent.reasoning_overrides`, or `agent.reasoning_effort` for all of them), and is resolved
again whenever a model is switched. The modes on the right are that other channel: `Default`,
`Accept Edits`, `Don't Ask`.

Changing the model, the level or the mode is written into the conversation as a service line
once the agent confirms it — `model: …`, `thinking: …`, `mode: …` — because an answer written
by a model a person did not ask for reads as a mistake.

Selecting text in the conversation and pressing `Ctrl+C` or `Ctrl+Ins` copies it. egui makes a
copy event out of `Ctrl+C` only, so the panel recognises both and re-issues the event after the
editor has had its turn and found nothing; it does so only while the pointer is over the panel,
so `Ctrl+Ins` in the editor still belongs to the editor.

An agent that falls over is started again. The panel waits a second, then two, four, eight —
up to thirty — and gives up after five tries in a row, saying so; a session that ran for a while
before dying does not count against the budget. Before the conversation is restored the panel is
cleared: the old transcript left in place is what made a reconnection look like the same
message twice. The session id and the chosen model survive the clearing, since restoring a
conversation is the point of it. `Stop` cancels the waiting as well as the process.

An agent can ask the person to choose between variants, not just to allow or refuse: the client
claims ACP's `elicitation` in `initialize`, and an `elicitation/create` request becomes buttons
in the panel, answered with the variant's value — the word the agent asked for, which is often
not the words on the button — or declined with `None of these`.

An agent can also ask a question there is nothing to choose from — Hermes asks for free text with
a bare `{"type": "string"}` and no values. That arrives with no variants at all, and a card of
heading and refusal is a question nobody can answer: such a question is drawn with a place to
write the answer, and `Enter` in it answers, the way it sends a message in the field under the
conversation. A question that is neither — a number, an object, a shape this editor has no form
for — is still shown with only the refusal, because refusing is the one answer that always fits.

A question of several answers is told apart from a question of one by the shape of the schema and
nothing else: Hermes asks for several by making the property an array of the same strings
(`acp_adapter/elicitation.py`). Such a question is drawn with a switch for each answer rather than
a button, because one click cannot be the whole answer, and the answer is sent with `Answer` once
it is complete; it goes back as a list, because the agent asked for a list. A refusal stays a
refusal — which is a different thing from an empty list.

A question is drawn as a card of its own: a heading in the colour of what is being asked (amber
for a permission, blue for a choice), the answers stacked full width below it, and the refusal as
a quieter button on its own line. A permission and a choice look the same, because from the
panel's side they are the same event — the agent has stopped and only a person can start it again.

The card takes the height of what is in it, and at most three quarters of the panel: a question
that covers the whole panel takes the conversation with it, and the conversation is what a person
reads to decide which answer is right. More answers than fit scroll in a window of their own,
while the heading and the refusal stay where they are — the refusal is the way out of a question
whose answers a person wants none of, and a way out has to be on screen. Each answer is one line
whatever its length, with the whole text under the pointer: the real ones are whole sentences, and
answers that wrap make a card as tall as the panel for no answer's sake.

Three things in that paragraph are not decoration, and each was paid for with a bug. The card is
measured by the panel's own drawn rect and not by `ui.available_width()`: in a dock the latter is
the room the panel could be given, and a card laid out to it comes out wider than the panel and
takes the refusal, which is right aligned, off the edge with it. The row the refusal sits in is
given its own height: `with_layout` is handed the whole available size and starts its child at the
top of it, so a right-aligned row left alone stretched the card to the bottom of the panel — it
came out as tall as the panel whatever it held, which is what a person noticed. And both scroll
areas in the panel are named: an unnamed one takes its id from the ui it is drawn in, the
conversation and the card are drawn in the same ui, and two of them under one id share their
state — which egui, in a debug build, says by drawing a red box and a line marked with a flame
over both, all over the panel.

The field takes the width of the panel and starts three lines tall, growing as lines are added:
a message to an agent is rarely one line, and a field of one line makes every such message a
single unreadable one. `Enter` sends it and `Shift`+`Enter` makes a new line, and the button that
sends stands under the field rather than beside it. A key is read as *plainly* pressed or not at
all: egui's own `consume_key` asks for the modifiers a shortcut needs and lets others be held
alongside, so `Shift`+`Enter` answered to a plain `Enter` and sent the half-written message.

The agent's own commands — `/help`, `/model` and the rest — are read from it rather than guessed:
Hermes announces them as an `available_commands_update` with a name, a description, and a hint for
the ones that take an argument. Typing `/` offers them back over the field with the agent's own
words; what is typed narrows the list; `↑`/`↓` move along it; `Enter` or `Tab` completes the one
the keyboard is on rather than sending half a command. A command is sent as a prompt that begins
with it, which is the only way the protocol carries one.
The panel answers one word of its own, and it is offered with the rest: `/stop` ends the
answer being written — the same door as the foot's `Cancel`, ACP `session/cancel` — and
never reaches the agent as a prompt. It is read before the queue and before a
compaction's guard, because those are exactly the states a person wants out of.

The person's own request is drawn as a block of its own with square corners and in a heavier
weight than the rest, so that an answer can be read against the question it answers. The heavier
weight is drawn rather than asked for: egui's `strong()` brightens the colour and nothing else,
and the fonts it ships have no bold face, so the line is painted twice a fraction of a point
apart.

Sending a message does not move the keyboard: the field keeps it, and a message typed while
the answer is still coming is queued and goes out when the turn ends. Clicking into the
editor does move it, and keeps it there. The answer is read as Markdown as it arrives, and
the agent's reasoning is folded away
behind a `Thinking…` marker: the working out is not the answer, and pouring it into the same
column makes the answer harder to find.

The room kept for the rows under the conversation is the field's own height plus its row, computed
from what those rows are rather than measured against the bottom of the panel: measured to the
bottom, the reserve also carried the panel's own padding, and it was measured against a drawing the
conversation above it had just moved — two figures each leaning on the other. The field grows a
line at a time, and the row under it does not move.

Plan and state:
[`.hermes/plans/2026-10-28_andy-ide-m5.md`](.hermes/plans/2026-10-28_andy-ide-m5.md).

Milestone M7 (terminal state for the agent) is done: the window itself serves MCP as
`ide-terminal`, answering the agent's questions about the terminals of the window —
which are open, which is active, the last lines of a terminal, and the output since the
Nth-last command that was entered. The endpoint is a streamable HTTP server inside the
window, bound to the address the agent's container uses for the host — the bridge of the
`hermes-net` network, or `ANDY_IDE_MCP_ADDR` — and it is named to the agent when a
session opens, in `session/new` and `session/load`. There is no separate binary to copy
and no socket in the project, so the agent, which lives in a container of its own,
reaches the terminals without a published port or a password. The agent's tools gain
`ide_terminal_list`, `ide_terminal_active`, `ide_terminal_tail_lines` and
`ide_terminal_tail_calls`, and `ide_project_info`, which names the project the window has
in front: its root directory, its name and the path of its `.andy-ide` directory, so the
agent can tell which project it is working in without looking for the directory itself. A
tail is read from the scrollback the terminal keeps, so the agent sees what a person sees:
the last lines of the screen, or everything since the command that was entered.

Plan and state:
[`.hermes/plans/2026-12-06_andy-ide-mcp-http.md`](.hermes/plans/2026-12-06_andy-ide-mcp-http.md).

## Crates

| Crate | Responsibility |
|---|---|
| `ide-core` | Project model, file tree, configuration, sessions, filesystem watching |
| `ide-buffer` | Rope-backed text buffer, cursors, selections, undo history |
| `ide-lsp` | Language server client: transport, handshake, document synchronisation, the server registry, navigation requests |
| `ide-syntax` | Language registry, tree-sitter grammars, incremental highlighting |
| `ide-agents` | Agent registry, ACP client, session state, permissions and questions |
| `ide-term` | PTY sessions, screen emulation, link detection |
| `ide-git` | Repository state, diffs, index, commits, branches, history |
| `andy-ide` | The application: window, dock panels, editor |

## Requirements

- Nix with flakes (`nix develop` provides Rust 1.95+, clippy, rustfmt, rust-analyzer, git)
- Linux with Wayland or X11 for the window

## Build and run

```sh
nix develop
cargo build
cargo run -p andy-ide -- --project ~/projects/RUST/andy-ide
```

`Ctrl` `,` — or `Settings…` in the `File` menu — opens the settings: one dialog with a
section on the left and that section on the right. The commands are where a standard editor
keeps them: `File` (open, recent, save, settings, quit), `Edit` (find, replace, the matches,
rename), `View` (the theme, full screen), `Go` (a file, a symbol, the definition, the
references, the callers), `Terminal` (the shell, git, the agent), `Panels` and `Help`. Every
line that has a key names it, read from the one table the window answers to, and `Ctrl`
`Shift` `P` (or `F1`) opens that table as a list: type at it by word or by key, `Enter` runs
the row in front. The
scale of the whole window sits in the settings' `View` section, a row of sizes from 75 %
to 200 %, each press landing on one of them, because a slider moves its handle to
wherever the pointer pressed and either magnified the window or shrank it under a touch
that meant "about here"; `Editor` the width of an indent step, whether a step is spaces,
whether a saved file loses its trailing whitespace, how often what has edits is written
by itself, and the hints that follow the pointer, which are held with the project rather
than the window; `Panels` the panels of this project, the switches of its tree and
preview, and `Put back` for the layout this build starts with; `About` the version and
where the window keeps its files, with a door to the log. The dialog takes the room the
window has — most of its width up to a width that still reads, and all of its height,
minus a margin — so a section is read without a scrollbar standing where empty space
was; at a scale large enough that the window has fewer points, the window is the limit
and the section scrolls; the dialog is bounded on both sides, so changing the scale
while it stands open moves it to the middle of the new window instead of leaving its top
above the screen. Nothing waits for an `Apply`: a change is written the moment it is
made — the window's part into `config.toml`, the project's into
`.andy-ide/workspace.json` — because a window that keeps a value nobody confirmed is a
window whose file and screen disagree. `Tools` holds the language servers — each one's
command and arguments can be replaced and put back, the installed ones say so, and
`Restart the server` starts the one in front again without waiting for the recovery
counter — and the terminal's shell and scrollback (both about the next session, never
the one already running). `Agents` is `agents.toml` as a form: the entries, their
commands, arguments and environment, written as they are edited; beside it the two
switches of the agent itself, whether a crash is started again on its own and whether
the desktop is told when an agent needs a person. `Keys` lists every key the window
answers to, read from the one table in the code; changing them is a separate piece of
work.

Started without `--project`, the editor opens the project that was open last, and skips
the remembered ones whose directory is gone. The `File` menu holds the list, a folder
dialog for a project that is not in it, and a cross on every row. `Open folder…` opens
the dialog at the project in front, lists the folders of one directory, walks into them
by a click and opens the one in front — the window draws that dialog itself, because the
desktop's own, through the portal, never appeared; giving up leaves the window alone.
The cross takes a project out of the list only after a question that says what goes and
what stays: the entry goes for good, the directory is not touched. `Ctrl`+`+`,
`Ctrl`+`-` and `Ctrl`+`0` zoom the whole interface, and the size is kept in the
`font_size` of `~/.config/andy-ide/config.toml`, so the next launch opens at the same
scale. A window that was maximized comes back maximized: that flag lives in the same
file.

Build artifacts go to `$HOME/.cache/andy-ide-target`, never into the repository.

Checks:

```sh
nix develop --command bash -c 'cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check'
```

The window itself is testable without a display: `crates/andy-ide/src/gui_tests.rs` runs the
real `App` through `egui_kittest`, finds panels and buttons by their labels, clicks
them, types into the editor and reads back what the application did. Editor and preview
text is painted rather than built from widgets, so those are checked through the buffer
and the state instead.

## Layout

```
crates/
  ide-core/    ide-buffer/   ide-syntax/   ide-lsp/
  ide-agents/  ide-term/     ide-git/
  andy-ide/                 the binary
docs/                       specification and acceptance reports
.hermes/plans/              implementation plans
```

## Documentation

- `docs/TZ_andy_ide_v0.1.md` — specification (Russian)
- `CHANGELOG.md` — what each release carries
- `docs/RELEASE.md` — how a release is cut: the tag, the workflow, the secrets, what is not in the
  pipeline
- `docs/release-notes/<version>.md` — the body of a release page, written before the tag

## License

Dual-licensed under MIT or Apache-2.0, at your option. See `LICENSE`.
