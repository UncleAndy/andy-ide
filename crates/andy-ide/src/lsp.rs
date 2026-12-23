//! The language server as the frame loop uses it: a worker thread with a job
//! queue.
//!
//! Requests block (a definition can take a second while the server is still
//! indexing), so they never run on the drawing thread. The application posts a
//! job, keeps drawing, and picks the answer up from [`LanguageService::poll`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ide_lsp::registry::ServerConfig;
use ide_lsp::{LspSession, uri_to_path};
use lsp_types::{DocumentSymbol, Location, Position, SymbolInformation};

/// How long the window waits for the worker to go on its own before leaving it.
///
/// A server in the middle of a request cannot be interrupted, and waiting for one
/// held the window open for tens of seconds on the way out. The worker is an
/// ordinary thread with a process behind it: the program is leaving anyway, and
/// the server sees end-of-file on its stdin once the pipes close.
const WORKER_GRACE: Duration = Duration::from_millis(400);

/// Something the editor wants from the server.
/// One use of a symbol: the range the server marked it with, as
/// `(start line, start column, end line, end column)`.
pub type Spot = (u32, u32, u32, u32);

#[derive(Debug)]
pub enum Job {
    Open {
        path: PathBuf,
        text: String,
    },
    Change {
        path: PathBuf,
        text: String,
    },
    Close {
        path: PathBuf,
    },
    Definition {
        path: PathBuf,
        position: Position,
    },
    References {
        path: PathBuf,
        position: Position,
    },
    /// The places that implement the trait under the caret.
    Implementations {
        path: PathBuf,
        position: Position,
    },
    /// The places that call the function under the caret.
    IncomingCalls {
        path: PathBuf,
        position: Position,
    },
    /// What could stand where the caret is.
    Completion {
        path: PathBuf,
        position: Position,
    },
    /// The parameters of the call the caret stands in, asked because `trigger` — a `(` or a `,`
    /// — was just typed, or because the caret came into another call.
    SignatureHelp {
        path: PathBuf,
        position: Position,
        trigger: Option<char>,
    },
    /// What the symbol at one position is: signature and documentation.
    Hover {
        path: PathBuf,
        position: Position,
    },
    /// Where the symbol at one position is used in this file.
    Highlights {
        path: PathBuf,
        position: Position,
    },
    /// Rename the symbol at `position` to `new_name`.
    Rename {
        path: PathBuf,
        position: Position,
        new_name: String,
    },
    /// The edits that put one file in the server's preferred shape.
    Format {
        path: PathBuf,
    },
    /// The file was written: rust-analyzer refreshes its native diagnostics
    /// (the `rustc` check) on save, so the Problems panel is told.
    Save {
        path: PathBuf,
        text: String,
    },
    /// The fixes the server offers at `position`.
    ///
    /// A `probe` asks only whether any fix exists at a diagnostic, so the editor
    /// can show a lightbulb on its line; an explicit request opens the list.
    CodeActions {
        path: PathBuf,
        position: Position,
        probe: bool,
    },
    /// The outline of one file.
    Symbols {
        path: PathBuf,
    },
    /// The symbols of the workspace whose name matches `query`.
    WorkspaceSymbols {
        query: String,
    },
}

/// What came back.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// The server has answered its first question: from here on a hint is something it can answer, so
    /// nothing is being waited for any more.
    Ready,
    /// A definition request that found something, with the name of the file it
    /// was asked about for the status line.
    Definitions {
        from: PathBuf,
        locations: Vec<Location>,
    },
    /// A definition request that found nothing.
    NoDefinition { from: PathBuf },
    /// Every place the symbol under the caret is used.
    References {
        from: PathBuf,
        locations: Vec<Location>,
    },
    /// Every place that implements the trait under the caret.
    Implementations {
        from: PathBuf,
        locations: Vec<Location>,
    },
    /// Every place that calls the function under the caret.
    IncomingCalls {
        from: PathBuf,
        locations: Vec<Location>,
    },
    /// The words the server offers for the place the caret stands in.
    Completions {
        path: PathBuf,
        line: u32,
        character: u32,
        items: Vec<lsp_types::CompletionItem>,
    },
    /// What the server says about the parameters of the call at a position. `help: None` means
    /// it found no call there, which is an answer too.
    SignatureHelp {
        path: PathBuf,
        line: u32,
        help: Option<lsp_types::SignatureHelp>,
    },
    /// What the server says about the symbol at a position. `text: None` means it
    /// said nothing, which is the usual answer over whitespace.
    Hover {
        path: PathBuf,
        line: u32,
        character: u32,
        text: Option<String>,
    },
    /// The uses of a symbol in one file, as ranges of the protocol's positions.
    Highlights {
        path: PathBuf,
        line: u32,
        character: u32,
        spots: Vec<Spot>,
        /// Set when the server did not answer, so the question can be asked again.
        /// Without this the answer "no uses" and the answer "no answer" are the same
        /// empty list, and a busy server silently ends the feature for that caret.
        failed: bool,
    },
    /// The edits that rename a symbol: every file the server would change, and
    /// the ranges in it as protocol positions.
    Rename {
        new_name: String,
        changes: crate::lsp::RenameChanges,
    },
    /// The edits that put one file in the server's preferred shape.
    Formatted {
        path: PathBuf,
        edits: Vec<lsp_types::TextEdit>,
    },
    /// The fixes the server offers at a position, each with the edits it would make.
    CodeActions {
        path: PathBuf,
        actions: Vec<Fix>,
        /// The answer to a lightbulb probe: it fills the indicator, it does not open the list.
        probe: bool,
        /// The position the question was asked at: a probe for a line's diagnostic
        /// is stored under that line, and not under the caret any more.
        line: u32,
        character: u32,
    },
    /// The outline of one file, as the server nested it.
    Symbols {
        from: PathBuf,
        symbols: Vec<DocumentSymbol>,
    },
    /// The symbols of the workspace that answer `query`.
    WorkspaceSymbols {
        query: String,
        symbols: Vec<SymbolInformation>,
    },
    /// Something went wrong; the text is for the status bar, the editor keeps
    /// working.
    Failed(String),
    /// Diagnostics for one file, already flattened to one line each.
    Diagnostics {
        path: PathBuf,
        lines: Vec<DiagnosticLine>,
    },
}

/// The text of a hover answer, whatever shape the server sent it in.
///
/// The protocol has three shapes for the same thing — a plain string, an array
/// of marked strings (language-tagged code, then prose) and a markup block that
/// says whether it holds Markdown. The window paints one text, so they are all
/// brought to one, separated by blank lines.
pub fn hover_text(hover: &lsp_types::Hover) -> Option<String> {
    let pieces: Vec<String> = match &hover.contents {
        lsp_types::HoverContents::Scalar(marked) => vec![marked_string_text(marked)],
        lsp_types::HoverContents::Array(marked) => marked.iter().map(marked_string_text).collect(),
        lsp_types::HoverContents::Markup(markup) => vec![markup.value.clone()],
    };
    let text = pieces
        .into_iter()
        .map(|piece| piece.trim().to_owned())
        .filter(|piece| !piece.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then_some(text)
}

/// The files and ranges of a workspace edit, whichever of the two shapes the
/// server chose.
///
/// The protocol lets a server say "edits per file" or "a list of document edits",
/// and rust-analyzer uses the second one. Both are flattened here, and a file
/// whose URI is not a path on this machine is dropped: the editor cannot write it.
pub type RenameChanges = Vec<(PathBuf, Vec<(u32, u32, u32, u32)>)>;

pub fn rename_changes(edit: &lsp_types::WorkspaceEdit) -> RenameChanges {
    let mut per_file: RenameChanges = Vec::new();
    let mut add = |uri: &lsp_types::Uri, edits: &[lsp_types::TextEdit]| {
        let Some(path) = ide_lsp::uri_to_path(uri) else {
            return;
        };
        let ranges = edits
            .iter()
            .map(|edit| {
                (
                    edit.range.start.line,
                    edit.range.start.character,
                    edit.range.end.line,
                    edit.range.end.character,
                )
            })
            .collect();
        match per_file.iter_mut().find(|(file, _)| *file == path) {
            Some((_, found)) => found.extend(ranges),
            None => per_file.push((path, ranges)),
        }
    };
    if let Some(changes) = &edit.changes {
        for (uri, edits) in changes {
            add(uri, edits);
        }
    }
    // The two shapes of `documentChanges` are untagged in the protocol types, and
    // which one a server's answer becomes is up to `serde`: both are read here, so
    // the answer does not depend on that guess.
    match &edit.document_changes {
        Some(lsp_types::DocumentChanges::Edits(edits)) => {
            for edit in edits {
                add_text_document_edit(&mut add, edit);
            }
        }
        Some(lsp_types::DocumentChanges::Operations(operations)) => {
            for operation in operations {
                if let lsp_types::DocumentChangeOperation::Edit(edit) = operation {
                    add_text_document_edit(&mut add, edit);
                }
            }
        }
        None => {}
    }
    per_file
}

fn add_text_document_edit(
    add: &mut impl FnMut(&lsp_types::Uri, &[lsp_types::TextEdit]),
    edit: &lsp_types::TextDocumentEdit,
) {
    let ranges: Vec<lsp_types::TextEdit> = edit
        .edits
        .iter()
        .map(|change| match change {
            lsp_types::OneOf::Left(edit) => edit.clone(),
            lsp_types::OneOf::Right(annotated) => annotated.text_edit.clone(),
        })
        .collect();
    add(&edit.text_document.uri, &ranges);
}

/// One `textDocument/rename`, with an answer of `null` read as "no changes".
fn rename_once(
    session: &mut LspSession,
    path: &Path,
    position: Position,
    new_name: &str,
) -> anyhow::Result<RenameChanges> {
    let edit = session.rename(path, position, new_name)?;
    Ok(edit.map(|edit| rename_changes(&edit)).unwrap_or_default())
}

/// Whether an error is a server that has not loaded the project yet.
///
/// rust-analyzer says `No references found at position` (-32602) about a symbol it
/// would find a moment later, which is the same cold start a definition shows as an
/// empty answer. Anything else is taken at its word.
fn is_cold_refusal(error: &anyhow::Error) -> bool {
    if ide_lsp::is_content_modified(error) {
        return true;
    }
    let text = format!("{error:#}");
    text.contains("code -32602") && text.contains("No references found")
}

fn marked_string_text(marked: &lsp_types::MarkedString) -> String {
    match marked {
        lsp_types::MarkedString::String(text) => text.clone(),
        lsp_types::MarkedString::LanguageString(code) => {
            format!("```{}\n{}\n```", code.language, code.value)
        }
    }
}

/// One fix the server offers: a title and the edits it would make, per file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub edits: Vec<(PathBuf, Vec<lsp_types::TextEdit>)>,
}

/// Turns a server's answer into the fixes the editor can apply: actions
/// without an edit (a bare command) cannot be applied here and are dropped.
pub fn fixes(actions: Vec<lsp_types::CodeAction>) -> Vec<Fix> {
    actions
        .into_iter()
        .filter_map(|action| {
            let edit = action.edit?;
            Some(Fix {
                title: action.title,
                edits: edit_texts(&edit),
            })
        })
        .collect()
}

/// The edits of a workspace edit, per file, whichever shape the server chose.
///
/// The same two shapes `rename_changes` reads, but keeping the new text of
/// each edit instead of only its range.
pub fn edit_texts(edit: &lsp_types::WorkspaceEdit) -> Vec<(PathBuf, Vec<lsp_types::TextEdit>)> {
    let mut per_file: Vec<(PathBuf, Vec<lsp_types::TextEdit>)> = Vec::new();
    let mut add = |uri: &lsp_types::Uri, edits: &[lsp_types::TextEdit]| {
        let Some(path) = ide_lsp::uri_to_path(uri) else {
            return;
        };
        match per_file.iter_mut().find(|(file, _)| *file == path) {
            Some((_, found)) => found.extend(edits.iter().cloned()),
            None => per_file.push((path, edits.to_vec())),
        }
    };
    if let Some(changes) = &edit.changes {
        for (uri, edits) in changes {
            add(uri, edits);
        }
    }
    match &edit.document_changes {
        Some(lsp_types::DocumentChanges::Edits(edits)) => {
            for edit in edits {
                add_text_document_edit(&mut add, edit);
            }
        }
        Some(lsp_types::DocumentChanges::Operations(operations)) => {
            for operation in operations {
                if let lsp_types::DocumentChangeOperation::Edit(edit) = operation {
                    add_text_document_edit(&mut add, edit);
                }
            }
        }
        None => {}
    }
    per_file
}

/// Applies text edits to `text`, from the last one backwards so earlier
/// positions stay true. `None` when an edit points outside the text or at a
/// position that is not a character boundary: applying half of an answer
/// would leave the file worse than the answer.
pub fn apply_text_edits(text: &str, edits: &[lsp_types::TextEdit]) -> Option<String> {
    let mut spans: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|edit| {
            let start = ide_lsp::position_to_byte(text, edit.range.start);
            let end = ide_lsp::position_to_byte(text, edit.range.end);
            (start, end, edit.new_text.as_str())
        })
        .collect();
    if spans
        .iter()
        .any(|(start, end, _)| *start > *end || *end > text.len())
    {
        return None;
    }
    spans.sort_by_key(|span| std::cmp::Reverse(span.0));
    let mut out = text.to_owned();
    for (start, end, replacement) in spans {
        if !out.is_char_boundary(start) || !out.is_char_boundary(end) {
            return None;
        }
        out.replace_range(start..end, replacement);
    }
    Some(out)
}

/// One diagnostic as the panel shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticLine {
    pub line: u32,
    /// The column the diagnostic starts at; a quick fix is asked for there,
    /// because a request at the start of the line finds nothing in rust-analyzer.
    pub column: u32,
    /// The server's code, e.g. `E0428` for a duplicate definition: some fixes
    /// belong to the editor, because the server has no quick fix for them.
    pub code: Option<String>,
    pub message: String,
}

/// A running language server with a queue in front of it.
pub struct LanguageService {
    jobs: Sender<Job>,
    outcomes: Receiver<Outcome>,
    worker: Option<JoinHandle<()>>,
    /// Set when the application is closing: retry pauses stop pausing and long
    /// work gives up, so the thread can be joined instead of waited out.
    stopping: Arc<AtomicBool>,
    /// The worker rings this when it has returned; the exit waits on it, not on
    /// the thread handle, because a join cannot be given a deadline.
    finished: Option<Receiver<()>>,
}

impl LanguageService {
    /// Starts the server in `root` on its own thread.
    ///
    /// The handshake happens on that thread too, so a cold rust-analyzer does
    /// not delay the first frame.
    pub fn start(config: &'static ServerConfig, root: &Path) -> Self {
        let (job_sender, jobs) = channel();
        let (outcomes, outcome_receiver) = channel();
        let (finished, finished_receiver) = channel();
        let root = root.to_path_buf();
        let name = config.name;
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stopping = Arc::clone(&stopping);

        let worker = std::thread::Builder::new()
            .name(format!("{name}-worker"))
            .spawn(move || {
                work(config, &root, jobs, outcomes, worker_stopping);
                let _ = finished.send(());
            })
            .ok();

        Self {
            jobs: job_sender,
            outcomes: outcome_receiver,
            worker,
            stopping,
            finished: Some(finished_receiver),
        }
    }

    /// Posts a job; a full queue or a dead worker is silently ignored, because
    /// nothing about editing depends on it.
    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Whether the worker has come back: the server behind it is gone, or it could never be started.
    ///
    /// The answer is read off the channel the worker rings on its way out rather than off the process:
    /// a server that could not be spawned ends the same way as one that died, and both leave a window
    /// whose navigation has stopped working without a word about it.
    pub fn finished(&mut self) -> bool {
        let Some(finished) = self.finished.as_ref() else {
            return true;
        };
        match finished.try_recv() {
            Ok(()) | Err(std::sync::mpsc::TryRecvError::Disconnected) => true,
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
        }
    }

    /// Takes every outcome that arrived since the last frame.
    pub fn poll(&self) -> Vec<Outcome> {
        let mut found = Vec::new();
        // A closed queue means the worker is gone; both cases end the drain.
        while let Ok(outcome) = self.outcomes.try_recv() {
            found.push(outcome);
        }
        found
    }

    /// Stops the worker by dropping the job queue; the server is shut down by
    /// the worker itself when the queue closes.
    pub fn stop(&mut self) {
        // Retry pauses wake up and long work gives up, so the usual stop takes
        // milliseconds even in the middle of a rename.
        self.stopping.store(true, Ordering::Relaxed);
        // A channel closes when the last sender goes, so the sender is replaced
        // with one whose receiver is gone.
        let (dead, _) = channel();
        self.jobs = dead;
        if let Some(finished) = self.finished.take() {
            let _ = finished.recv_timeout(WORKER_GRACE);
        }
        // Whatever the worker is still doing (a request the server has not
        // answered yet) is not waited for: no join can be given a deadline, and
        // the answer is worth nothing to a program that is leaving.
        self.worker.take();
    }
}

impl Drop for LanguageService {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The worker: start the server, then answer jobs until the queue closes.
fn work(
    config: &'static ServerConfig,
    root: &Path,
    jobs: Receiver<Job>,
    outcomes: Sender<Outcome>,
    stopping: Arc<AtomicBool>,
) {
    // The same flag ends a waiting request, so a stop is felt inside the session too
    // and the worker returns without the server having to answer anything.
    let mut session = match LspSession::start_with_abort(config, root, Arc::clone(&stopping)) {
        Ok(session) => session,
        Err(error) => {
            let _ = outcomes.send(Outcome::Failed(format!(
                "{} did not start: {error:#}",
                config.name
            )));
            return;
        }
    };

    // Whether the server has answered a navigation request yet: until it has, an
    // empty answer may only mean it is still indexing, not that the symbol has no
    // definition.
    let mut warm = false;
    // Whether the "processing" line has already been taken down. The server can say it is quiet
    // (rust-analyzer sends `experimental/serverStatus`), or a server that does not report status
    // simply stops making the window claim a wait after its handshake.
    let mut announced_ready = false;
    let mut status_known = false;
    let started = Instant::now();

    loop {
        if stopping.load(Ordering::Relaxed) {
            break;
        }
        match jobs.recv_timeout(Duration::from_millis(200)) {
            Ok(job) => {
                let was_warm = warm;
                if let Some(outcome) = apply(&mut session, job, &mut warm, &stopping) {
                    // The first answer is what "warm" means: the handshake alone is no promise — rust-analyzer
                    // answers `initialize` in milliseconds and then indexes for ten seconds, during which it
                    // has nothing to say. Said here, the panel stops claiming it is waiting exactly when the
                    // hints begin to answer, and not a moment before.
                    if !was_warm && warm && !announced_ready {
                        announced_ready = true;
                        let _ = outcomes.send(Outcome::Ready);
                    }
                    if outcomes.send(outcome).is_err() {
                        break;
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        // Diagnostics arrive as notifications; they have no job of their own. Server status shares
        // the queue: a server that reports it is quiet ends the wait even when nobody has asked a
        // question yet.
        let (diagnostics, quiescent) = session.drain_events();
        if let Some(quiescent) = quiescent {
            status_known = true;
            if quiescent && !announced_ready {
                announced_ready = true;
                let _ = outcomes.send(Outcome::Ready);
            }
        } else if !status_known && !announced_ready && started.elapsed() >= Duration::from_secs(2) {
            // A server that does not send server status gets the indicator taken down once the
            // handshake is old; it must not say "processing" forever until someone hovers.
            announced_ready = true;
            let _ = outcomes.send(Outcome::Ready);
        }
        for published in diagnostics {
            let Some(path) = uri_to_path(&published.uri) else {
                continue;
            };
            let lines = published
                .diagnostics
                .iter()
                .map(|diagnostic| DiagnosticLine {
                    line: diagnostic.range.start.line,
                    column: diagnostic.range.start.character,
                    code: diagnostic.code.as_ref().map(|code| match code {
                        lsp_types::NumberOrString::Number(number) => number.to_string(),
                        lsp_types::NumberOrString::String(name) => name.clone(),
                    }),
                    message: diagnostic.message.clone(),
                })
                .collect();
            let outcome = Outcome::Diagnostics { path, lines };
            if outcomes.send(outcome).is_err() {
                session.shutdown();
                return;
            }
        }
    }

    if stopping.load(Ordering::Relaxed) {
        // Leaving: closing the pipes is enough. A polite `shutdown` asks a server
        // that may be busy indexing, and the window is waiting on this thread.
        return;
    }
    session.shutdown();
}

/// Waits before a retry, in steps, so that leaving does not have to wait too.
///
/// Returns `false` when the application is closing: the caller should stop asking.
/// The uses of a symbol at `position`, asked for until the server is known to be loaded.
///
/// rust-analyzer builds its index lazily and answers from the syntax while it does: an outline
/// comes back from a server that has not loaded the crate, `documentHighlight` does not. That
/// question needs the index, and a server that has not built it answers `null`, which arrives
/// here as the same empty list as "used nowhere" — an empty list believed leaves the uses
/// unmarked until the caret moves. It is the same "not yet" the rename above waits out; here the
/// empty answer is waited out too, and only while nothing has come back at all. Once the index
/// has answered, or the waiting has run out with the server still answering, an empty answer is
/// the answer and the question is not put again.
///
/// Returns whether the question was refused, the uses, and whether the empty answers of this
/// server are to be believed from now on.
fn highlights_until_loaded(
    warm: bool,
    mut ask: impl FnMut(Duration) -> anyhow::Result<Vec<lsp_types::DocumentHighlight>>,
    mut wait: impl FnMut(u64) -> bool,
) -> (bool, Vec<Spot>, bool) {
    /// How long a probe waits: a server that can answer does so at once, and one that is
    /// loading answers nothing either way.
    const PROBE: Duration = Duration::from_secs(2);
    /// How long the last question of a cold server waits: long enough for the crate to load
    /// under a busy machine, short enough for the wall that waits beside it.
    const COLD: Duration = Duration::from_secs(260);

    let spots_of = |highlights: Vec<lsp_types::DocumentHighlight>| -> Vec<Spot> {
        highlights
            .iter()
            .map(|highlight| {
                (
                    highlight.range.start.line,
                    highlight.range.start.character,
                    highlight.range.end.line,
                    highlight.range.end.character,
                )
            })
            .collect()
    };

    if warm {
        // "Warm" only means some question was answered, and documentSymbol answers from the
        // file's syntax before the index is in — so an empty answer here may still be
        // "not yet", not "used nowhere". Ask again a few times before believing it; a
        // refusal ends the question at once, as it does for a cold server.
        match ask(ide_lsp::REQUEST_TIMEOUT) {
            Ok(highlights) if !highlights.is_empty() => {
                return (false, spots_of(highlights), true);
            }
            Ok(_) => {}
            Err(_) => return (true, Vec::new(), true),
        }
        for delay in [250u64, 1000, 3000] {
            if !wait(delay) {
                return (false, Vec::new(), true);
            }
            match ask(PROBE) {
                Ok(highlights) if !highlights.is_empty() => {
                    return (false, spots_of(highlights), true);
                }
                Ok(_) => {}
                Err(_) => return (true, Vec::new(), true),
            }
        }
        return (false, Vec::new(), true);
    }

    // The first questions of a cold server are probes: it may not have loaded its index
    // yet, and an empty answer from a server that is loading is "not yet", not "used
    // nowhere". A probe that goes unanswered is a server still loading — a slow one is
    // exactly why the probes are short — while a refusal ends the question at once. The
    // last question is given the long wait: under a busy machine the loading can take
    // longer than any probe, the server answers when the crate is in, and an answer
    // believed before then leaves the uses unmarked until the caret moves.
    let probes: &[(u64, Duration)] = &[(0, PROBE), (250, PROBE), (1000, PROBE), (3000, PROBE)];
    for (delay, timeout) in probes {
        if !wait(*delay) {
            return (false, Vec::new(), warm);
        }
        match ask(*timeout) {
            Ok(highlights) => {
                let spots = spots_of(highlights);
                if !spots.is_empty() {
                    // The index answered: this server is loaded, and the empty answers it
                    // gives from now on are the answer.
                    return (false, spots, true);
                }
            }
            // A question that went unanswered is a server still loading, which is a reason
            // to keep waiting and not to give up.
            Err(error) if silence(&error) => {}
            Err(_) => return (true, Vec::new(), warm),
        }
    }
    match ask(COLD) {
        Ok(highlights) => (false, spots_of(highlights), true),
        // Whatever the long wait heard at the end of it, the question is not put again
        // behind the caller's back: the caller knows when to put it again.
        Err(_) => (true, Vec::new(), warm),
    }
}

/// Whether a request went unanswered rather than refused: a timeout, which for a server
/// that may still be loading its index is a reason to keep waiting, not to give up.
fn silence(error: &anyhow::Error) -> bool {
    error.to_string().contains("got no answer within")
}

fn pause(delay_ms: u64, stopping: &AtomicBool) -> bool {
    const STEP: Duration = Duration::from_millis(20);
    let deadline = Instant::now() + Duration::from_millis(delay_ms);
    loop {
        if stopping.load(Ordering::Relaxed) {
            return false;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(STEP.min(left));
    }
}

/// Carries out one job, if it produces an answer worth reporting.
fn apply(
    session: &mut LspSession,
    job: Job,
    warm: &mut bool,
    stopping: &AtomicBool,
) -> Option<Outcome> {
    match job {
        Job::Open { path, text } => {
            if let Err(error) = session.did_open(&path, &text) {
                return Some(Outcome::Failed(format!("{error:#}")));
            }
            None
        }
        Job::Change { path, text } => {
            if let Err(error) = session.did_change(&path, &text) {
                return Some(Outcome::Failed(format!("{error:#}")));
            }
            None
        }
        Job::Close { path } => {
            let _ = session.did_close(&path);
            None
        }
        Job::References { path, position } => Some(match session.references(&path, position) {
            Ok(locations) => Outcome::References {
                from: path,
                locations,
            },
            Err(error) => Outcome::Failed(format!("{error:#}")),
        }),
        Job::Implementations { path, position } => {
            Some(match session.implementations(&path, position) {
                Ok(locations) => Outcome::Implementations {
                    from: path,
                    locations,
                },
                Err(error) => Outcome::Failed(format!("{error:#}")),
            })
        }
        Job::IncomingCalls { path, position } => {
            Some(match session.incoming_calls(&path, position) {
                Ok(locations) => Outcome::IncomingCalls {
                    from: path,
                    locations,
                },
                Err(error) => Outcome::Failed(format!("{error:#}")),
            })
        }
        Job::Completion { path, position } => Some(match session.completion(&path, position) {
            Ok(items) => Outcome::Completions {
                path,
                line: position.line,
                character: position.character,
                items,
            },
            Err(error) => Outcome::Failed(format!("{error:#}")),
        }),
        Job::SignatureHelp {
            path,
            position,
            trigger,
        } => Some(
            match session.signature_help(&path, position, trigger.map(ide_lsp::triggered_by)) {
                Ok(help) => Outcome::SignatureHelp {
                    path,
                    line: position.line,
                    help,
                },
                Err(error) => Outcome::Failed(format!("{error:#}")),
            },
        ),
        Job::Symbols { path } => {
            let mut found = session.document_symbols(&path);
            // Same cold start as a definition: an empty outline before the
            // server has indexed the file means "not yet", not "nothing here".
            if !*warm && matches!(&found, Ok(symbols) if symbols.is_empty()) {
                for delay in [250u64, 500, 1000, 2000] {
                    if !pause(delay, stopping) {
                        break;
                    }
                    found = session.document_symbols(&path);
                    if !matches!(&found, Ok(symbols) if symbols.is_empty()) {
                        break;
                    }
                }
            }
            if matches!(&found, Ok(symbols) if !symbols.is_empty()) {
                *warm = true;
            }
            Some(match found {
                Ok(symbols) => Outcome::Symbols {
                    from: path,
                    symbols,
                },
                Err(error) => Outcome::Failed(format!("{error:#}")),
            })
        }
        Job::Hover { path, position } => {
            // A cold server answers "nothing" — or refuses with `ContentModified`
            // while it is still loading the project — and the pointer is still on
            // the symbol, so the question is asked again. After the first real
            // answer, "nothing" is the truth and is taken as one.
            let ask = |session: &mut LspSession| -> Result<Option<String>, anyhow::Error> {
                match session.hover(&path, position) {
                    Ok(hover) => Ok(hover.as_ref().and_then(hover_text)),
                    Err(error) if ide_lsp::is_content_modified(&error) => Ok(None),
                    Err(error) => Err(error),
                }
            };
            let mut found = ask(session);
            if !*warm && matches!(&found, Ok(None)) {
                for delay in [250u64, 500, 1000, 2000] {
                    if !pause(delay, stopping) {
                        break;
                    }
                    found = ask(session);
                    if !matches!(&found, Ok(None)) {
                        break;
                    }
                }
            }
            if matches!(&found, Ok(Some(_))) {
                *warm = true;
            }
            let text = match found {
                Ok(text) => text,
                Err(error) => return Some(Outcome::Failed(format!("{error:#}"))),
            };
            Some(Outcome::Hover {
                path,
                line: position.line,
                character: position.character,
                text,
            })
        }
        Job::Rename {
            path,
            position,
            new_name,
        } => {
            // rust-analyzer has two ways of saying "not yet": it refuses with "No
            // references found at position" (-32602), or it answers `null` because the
            // symbol is not in the index it is still building. It loads the crate on
            // the first rename rather than on the outline, so even a server that has
            // answered a dozen questions can refuse the first one. A refusal that
            // survives the retries is taken at its word.
            let mut asked = rename_once(session, &path, position, &new_name);
            for delay in [250u64, 500, 1000, 2000, 4000, 8000, 8000, 8000] {
                let not_yet = match &asked {
                    Ok(changes) => changes.is_empty(),
                    Err(error) => is_cold_refusal(error),
                };
                if !not_yet {
                    break;
                }
                if !pause(delay, stopping) {
                    break;
                }
                asked = rename_once(session, &path, position, &new_name);
            }
            let changes = match asked {
                Ok(changes) => {
                    if !changes.is_empty() {
                        *warm = true;
                    }
                    changes
                }
                Err(error) => return Some(Outcome::Failed(format!("{error:#}"))),
            };
            Some(Outcome::Rename { new_name, changes })
        }
        Job::Highlights { path, position } => {
            // A highlight is decoration: a server that cannot answer must not put an error in
            // the status bar on every caret move — but the failure is still reported, so the
            // next frame asks again instead of believing that the symbol has no uses.
            let (failed, spots, loaded) = highlights_until_loaded(
                *warm,
                |timeout| session.document_highlights_with(&path, position, timeout),
                |delay| pause(delay, stopping),
            );
            *warm = loaded;
            Some(Outcome::Highlights {
                path,
                line: position.line,
                character: position.character,
                spots,
                failed,
            })
        }
        Job::Format { path } => Some(match session.formatting(&path) {
            Ok(edits) => Outcome::Formatted { path, edits },
            Err(error) => Outcome::Failed(format!("{error:#}")),
        }),
        Job::Save { path, text } => {
            if let Err(error) = session.did_save(&path, &text) {
                return Some(Outcome::Failed(format!("{error:#}")));
            }
            None
        }
        Job::CodeActions {
            path,
            position,
            probe,
        } => Some(match session.code_actions(&path, position) {
            Ok(actions) => Outcome::CodeActions {
                path,
                actions: fixes(actions),
                probe,
                line: position.line,
                character: position.character,
            },
            // A probe that failed says "no fixes here" rather than dropping the
            // answer: the window would otherwise wait for it forever.
            Err(_) if probe => Outcome::CodeActions {
                path,
                actions: Vec::new(),
                probe,
                line: position.line,
                character: position.character,
            },
            Err(error) => Outcome::Failed(format!("{error:#}")),
        }),
        Job::WorkspaceSymbols { query } => Some(match session.workspace_symbols(&query) {
            Ok(symbols) => Outcome::WorkspaceSymbols { query, symbols },
            Err(error) => Outcome::Failed(format!("{error:#}")),
        }),
        Job::Definition { path, position } => {
            let mut found = session.definition(&path, position);
            // A cold server answers "nothing" until it has loaded the project, so
            // an empty answer before the first success is asked again. The worker
            // is what waits, never the frame loop.
            if !*warm && matches!(&found, Ok(locations) if locations.is_empty()) {
                for delay in [250u64, 500, 1000, 2000] {
                    if !pause(delay, stopping) {
                        break;
                    }
                    found = session.definition(&path, position);
                    if !matches!(&found, Ok(locations) if locations.is_empty()) {
                        break;
                    }
                }
            }
            if matches!(&found, Ok(locations) if !locations.is_empty()) {
                *warm = true;
            }
            Some(match found {
                Ok(locations) if locations.is_empty() => Outcome::NoDefinition { from: path },
                Ok(locations) => Outcome::Definitions {
                    from: path,
                    locations,
                },
                Err(error) => Outcome::Failed(format!("{error:#}")),
            })
        }
    }
}

#[cfg(test)]
mod highlight_tests {
    use super::*;

    fn highlight(line: u32) -> lsp_types::DocumentHighlight {
        lsp_types::DocumentHighlight {
            range: lsp_types::Range {
                start: lsp_types::Position { line, character: 0 },
                end: lsp_types::Position { line, character: 3 },
            },
            kind: None,
        }
    }

    #[test]
    fn an_empty_answer_from_a_cold_server_is_asked_again() {
        // A server that has not loaded the crate answers `null`, and `null` is an empty list:
        // believed, it leaves the uses unmarked until the caret moves. It is asked again, with
        // probes of the length a server that can answer at all does not need.
        let mut asked = 0;
        let mut timeouts = Vec::new();
        let (failed, spots, loaded) = highlights_until_loaded(
            false,
            |timeout| {
                asked += 1;
                timeouts.push(timeout);
                if asked < 3 {
                    Ok(Vec::new())
                } else {
                    Ok(vec![highlight(7)])
                }
            },
            |_| true,
        );
        assert_eq!(asked, 3, "the empty answers were believed");
        assert_eq!(
            timeouts[..2],
            vec![Duration::from_secs(2), Duration::from_secs(2)],
            "the probes were not the short ones: {timeouts:?}"
        );
        assert!(!failed, "asking again was reported as a refusal");
        assert_eq!(spots, vec![(7, 0, 7, 3)]);
        assert!(
            loaded,
            "the index answered and the server is not called loaded"
        );
    }

    #[test]
    fn a_warm_server_asks_again_before_an_empty_answer_is_believed() {
        // "Warm" only means some question was answered, and documentSymbol answers from the
        // file's syntax before the index is in: an empty answer from a warm server may
        // still be "not yet". It is asked again a few times, and only then is the empty
        // answer believed — a symbol used nowhere must not cost more than that.
        let mut asked = 0;
        let mut timeouts = Vec::new();
        let (failed, spots, loaded) = highlights_until_loaded(
            true,
            |timeout| {
                asked += 1;
                timeouts.push(timeout);
                Ok(Vec::new())
            },
            |_| true,
        );
        assert_eq!(
            asked, 4,
            "a warm server's empty answers were not asked again: {timeouts:?}"
        );
        assert_eq!(
            timeouts[0],
            ide_lsp::REQUEST_TIMEOUT,
            "the first question was not given the usual patience: {timeouts:?}"
        );
        assert!(
            timeouts[1..]
                .iter()
                .all(|timeout| *timeout == Duration::from_secs(2)),
            "the re-asks were not the short probes: {timeouts:?}"
        );
        assert!(spots.is_empty() && !failed && loaded);
    }

    #[test]
    fn a_warm_server_that_answers_late_is_believed() {
        // The first answer of a warm server can still be "not yet": the re-ask catches
        // the index coming in, and the uses are marked instead of left empty.
        let mut asked = 0;
        let (failed, spots, loaded) = highlights_until_loaded(
            true,
            |_timeout| {
                asked += 1;
                if asked < 2 {
                    Ok(Vec::new())
                } else {
                    Ok(vec![highlight(7)])
                }
            },
            |_| true,
        );
        assert_eq!(asked, 2, "the late answer was not asked for");
        assert!(!failed && loaded);
        assert_eq!(spots, vec![(7, 0, 7, 3)]);
    }

    #[test]
    fn a_refused_question_is_a_failure_and_not_an_empty_answer() {
        let mut asked = 0;
        let (failed, spots, _) = highlights_until_loaded(
            false,
            |_timeout| {
                asked += 1;
                Err(anyhow::anyhow!(
                    "textDocument/documentHighlight failed: method not found"
                ))
            },
            |_| true,
        );
        assert!(
            failed,
            "a server that refused was reported as an empty answer"
        );
        assert!(spots.is_empty());
        assert_eq!(
            asked, 1,
            "a refusal was asked again as if the crate were loading"
        );
    }

    #[test]
    fn the_probes_run_out_and_the_last_question_waits_long() {
        // An empty answer from a cold server is probed, and once the probes have run out the
        // last question is the long one: a crate that is still loading under a busy machine
        // answers when it is in, and the uses must still be there when it does.
        let mut timeouts = Vec::new();
        let (failed, spots, loaded) = highlights_until_loaded(
            false,
            |timeout| {
                timeouts.push(timeout);
                Ok(Vec::new())
            },
            |_| true,
        );
        assert_eq!(
            timeouts.len(),
            5,
            "the probes and the long question: {timeouts:?}"
        );
        assert!(
            timeouts[..4]
                .iter()
                .all(|timeout| *timeout <= Duration::from_secs(2)),
            "the probes were not the short ones: {timeouts:?}"
        );
        assert_eq!(
            timeouts[4],
            Duration::from_secs(260),
            "the last question was not the long wait: {timeouts:?}"
        );
        assert!(!failed && spots.is_empty() && loaded);
    }

    #[test]
    fn a_silent_server_is_kept_waiting_until_the_long_question_is_answered() {
        // The failure this ladder was written around once every few full runs: a server
        // loading its crate under a busy machine answers nothing until the crate is in. A
        // question that went unanswered is not a refusal — the question keeps its patience,
        // and the last one is long enough for the loading to finish.
        let mut asked = 0;
        let (failed, spots, loaded) = highlights_until_loaded(
            false,
            |timeout| {
                asked += 1;
                if asked <= 4 {
                    Err(anyhow::anyhow!(
                        "textDocument/documentHighlight got no answer within {timeout:?}"
                    ))
                } else {
                    Ok(vec![highlight(7)])
                }
            },
            |_| true,
        );
        assert_eq!(
            asked, 5,
            "the silence was believed before the long question"
        );
        assert!(!failed && loaded, "the long answer was not believed");
        assert_eq!(spots, vec![(7, 0, 7, 3)]);
    }
}

#[cfg(test)]
mod tests {
    use super::hover_text;
    use lsp_types::{
        Hover, HoverContents, LanguageString, MarkedString, MarkupContent, MarkupKind, Range,
    };

    fn at() -> Range {
        Range::new(
            lsp_types::Position::new(0, 0),
            lsp_types::Position::new(0, 1),
        )
    }

    #[test]
    fn a_markup_answer_keeps_its_text() {
        let hover = Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: "```rust\nfn a()\n```".to_owned(),
            }),
            range: Some(at()),
        };
        assert_eq!(hover_text(&hover).as_deref(), Some("```rust\nfn a()\n```"));
    }

    #[test]
    fn an_array_of_marked_strings_becomes_one_text() {
        let hover = Hover {
            contents: HoverContents::Array(vec![
                MarkedString::LanguageString(LanguageString {
                    language: "rust".to_owned(),
                    value: "fn a()".to_owned(),
                }),
                MarkedString::String("Does a thing.".to_owned()),
            ]),
            range: None,
        };
        assert_eq!(
            hover_text(&hover).as_deref(),
            Some("```rust\nfn a()\n```\n\nDoes a thing.")
        );
    }

    #[test]
    fn a_plain_string_is_a_plain_answer() {
        let hover = Hover {
            contents: HoverContents::Scalar(MarkedString::String("Point".to_owned())),
            range: None,
        };
        assert_eq!(hover_text(&hover).as_deref(), Some("Point"));
    }

    #[test]
    fn an_empty_answer_is_no_answer() {
        let hover = Hover {
            contents: HoverContents::Scalar(MarkedString::String("   ".to_owned())),
            range: None,
        };
        assert!(
            hover_text(&hover).is_none(),
            "whitespace was taken for a hint"
        );
    }
}

#[cfg(test)]
mod workspace_edits {
    use super::rename_changes;

    /// The answer rust-analyzer gave when a function was renamed in a measured
    /// run: `documentChanges`, one file, two edits.
    const REAL_ANSWER: &str = r#"{"documentChanges":[{"textDocument":{"uri":"file:///tmp/x/src/lib.rs","version":1},"edits":[{"range":{"start":{"line":0,"character":7},"end":{"line":0,"character":12}},"newText":"beta"},{"range":{"start":{"line":5,"character":4},"end":{"line":5,"character":9}},"newText":"beta"}]}]}"#;

    #[test]
    fn a_workspace_edit_becomes_files_and_ranges() {
        let edit: lsp_types::WorkspaceEdit = serde_json::from_str(REAL_ANSWER).unwrap();
        let changes = rename_changes(&edit);
        assert_eq!(changes.len(), 1, "the file was lost: {changes:?}");
        let (path, ranges) = &changes[0];
        assert!(path.ends_with("src/lib.rs"), "{}", path.display());
        assert_eq!(ranges, &vec![(0, 7, 0, 12), (5, 4, 5, 9)]);
    }

    #[test]
    fn the_edits_per_file_shape_is_read_too() {
        let text = r#"{"changes":{"file:///tmp/x/a.rs":[{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"newText":"z"}]}}"#;
        let edit: lsp_types::WorkspaceEdit = serde_json::from_str(text).unwrap();
        let changes = rename_changes(&edit);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].1, vec![(1, 0, 1, 3)]);
    }

    #[test]
    fn an_empty_answer_is_no_changes() {
        let edit: lsp_types::WorkspaceEdit = serde_json::from_str("{}").unwrap();
        assert!(rename_changes(&edit).is_empty());
    }
}

#[cfg(test)]
mod leaving {
    use super::*;

    #[test]
    fn a_retry_pause_ends_as_soon_as_the_application_leaves() {
        let stopping = AtomicBool::new(false);
        let started = Instant::now();
        assert!(pause(40, &stopping), "a pause that was not interrupted");
        assert!(started.elapsed() >= Duration::from_millis(35));

        stopping.store(true, Ordering::Relaxed);
        let started = Instant::now();
        assert!(
            !pause(8000, &stopping),
            "the pause outlived the request to go"
        );
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "the pause lasted {:?} after the stop",
            started.elapsed()
        );
    }

    /// The real thing: a rename that keeps retrying, and a window closing on it.
    #[test]
    fn a_busy_worker_does_not_hold_the_window_shut() {
        // This one starts a server on the whole repository — the most expensive of any check here — and its
        // rename spends half a minute retrying. It must take the one-at-a-time slot as well, or it starves
        // the other real-server checks: they share one `CARGO_TARGET_DIR`, and a server indexing a workspace
        // this size holds the lock they are waiting on.
        let _alone = crate::test_serial::one_server();
        let _queue = crate::app::REAL_SERVER
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let Some(server) = ide_lsp::server_for(Path::new("src/main.rs")) else {
            println!("no server is known for Rust: the check was skipped");
            return;
        };
        if !ide_lsp::is_installed(server) {
            println!("{} is not installed: the check was skipped", server.name);
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .to_path_buf();
        let path = root.join("crates/andy-ide/src/state.rs");
        let text = std::fs::read_to_string(&path).unwrap();

        let mut service = LanguageService::start(server, &root);
        service.send(Job::Open {
            path: path.clone(),
            text,
        });
        // A position with no symbol on it: rust-analyzer refuses, and the job spends
        // the next half a minute retrying. That is what the old exit waited out.
        service.send(Job::Rename {
            path,
            position: Position::new(0, 1),
            new_name: "zzz".to_owned(),
        });
        std::thread::sleep(Duration::from_millis(400));

        let before = servers_of_this_process();
        assert!(before > 0, "no server was running to leave behind");

        let started = Instant::now();
        service.stop();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "leaving took {:?}",
            started.elapsed()
        );

        // Letting the thread go is only honest if the worker gave up on its own:
        // a detached worker would keep a rust-analyzer indexing for minutes.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && servers_of_this_process() > 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(
            servers_of_this_process(),
            0,
            "the server outlived the application"
        );
    }

    /// Language servers running as children of this test process.
    fn servers_of_this_process() -> usize {
        let me = std::process::id();
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return 0;
        };
        let mut found = 0;
        for entry in entries.flatten() {
            let Ok(status) = std::fs::read_to_string(entry.path().join("status")) else {
                continue;
            };
            let parent = status
                .lines()
                .find_map(|line| line.strip_prefix("PPid:"))
                .and_then(|value| value.trim().parse::<u32>().ok());
            let name = status
                .lines()
                .find_map(|line| line.strip_prefix("Name:"))
                .unwrap_or_default()
                .trim()
                .to_owned();
            if parent == Some(me) && name.starts_with("rust-analyzer") {
                found += 1;
            }
        }
        found
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;
    use lsp_types::{DocumentChanges, TextDocumentEdit, WorkspaceEdit};
    use std::collections::HashMap;
    use std::str::FromStr;

    fn make_edit(
        start_line: u32,
        start_char: u32,
        end_line: u32,
        end_char: u32,
        text: &str,
    ) -> lsp_types::TextEdit {
        lsp_types::TextEdit {
            range: lsp_types::Range {
                start: lsp_types::Position {
                    line: start_line,
                    character: start_char,
                },
                end: lsp_types::Position {
                    line: end_line,
                    character: end_char,
                },
            },
            new_text: text.to_owned(),
        }
    }

    #[test]
    fn apply_text_edits_goes_backwards_and_rejects_out_of_range() {
        let text = "fn main() {\n    println!(\"hi\");\n}\n";
        let edits = vec![
            make_edit(0, 0, 0, 0, "// formatted\n"),
            make_edit(1, 4, 1, 4, "  "),
        ];
        assert_eq!(
            apply_text_edits(text, &edits).as_deref(),
            Some("// formatted\nfn main() {\n      println!(\"hi\");\n}\n")
        );
        // A position past the end clamps to the end of the text, as position_to_byte does.
        assert_eq!(
            apply_text_edits(text, &[make_edit(9, 0, 9, 0, "x")]).as_deref(),
            Some("fn main() {\n    println!(\"hi\");\n}\nx")
        );
        assert_eq!(apply_text_edits(text, &[make_edit(1, 4, 1, 2, "x")]), None);
    }

    #[test]
    fn edit_texts_reads_changes_and_document_changes() {
        let uri = lsp_types::Uri::from_str("file:///tmp/a.rs").unwrap();
        let edit = WorkspaceEdit {
            changes: Some(HashMap::from([(
                uri.clone(),
                vec![make_edit(0, 0, 0, 0, "x")],
            )])),
            ..Default::default()
        };
        let per_file = edit_texts(&edit);
        assert_eq!(per_file.len(), 1);
        assert_eq!(per_file[0].0, PathBuf::from("/tmp/a.rs"));
        assert_eq!(per_file[0].1.len(), 1);

        let document_changes = WorkspaceEdit {
            document_changes: Some(DocumentChanges::Edits(vec![TextDocumentEdit {
                text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version: None,
                },
                edits: vec![lsp_types::OneOf::Left(make_edit(1, 1, 1, 2, "y"))],
            }])),
            ..Default::default()
        };
        let per_file = edit_texts(&document_changes);
        assert_eq!(per_file.len(), 1);
        assert_eq!(per_file[0].1[0].new_text, "y");
    }

    #[test]
    fn fixes_keep_only_actions_with_an_edit() {
        let actions = vec![
            lsp_types::CodeAction {
                title: "Add import".to_owned(),
                edit: Some(WorkspaceEdit::default()),
                ..Default::default()
            },
            lsp_types::CodeAction {
                title: "No edit".to_owned(),
                ..Default::default()
            },
        ];
        let found = fixes(actions);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Add import");
    }
}
