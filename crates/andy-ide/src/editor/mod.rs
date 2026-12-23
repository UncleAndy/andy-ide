//! The text editor: one buffer per open tab.

pub mod edit;
pub mod font;
pub mod theme;
pub mod view;

use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use ide_buffer::{Cursor, Document, search};
use ide_syntax::{Highlighter, Language};

/// How a file is indented: how wide one step is, and whether a step is written with spaces.
///
/// The window has a setting; the file keeps what it was opened with, so the width of a tab cannot
/// change under a person who is editing, and two files with different habits can be open at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    pub width: usize,
    pub spaces: bool,
}

impl Indent {
    /// Four columns, written with spaces: what a file gets when nothing says otherwise.
    pub const DEFAULT: Indent = Indent {
        width: 4,
        spaces: true,
    };

    /// One step, as it is written into the text.
    pub fn unit(self) -> String {
        if self.spaces {
            " ".repeat(self.width)
        } else {
            "\t".to_owned()
        }
    }
}

/// What a new line starts with, when Enter is pressed with the caret where it stands.
///
/// The line the caret is on gives the indentation, because that is the line the person is writing
/// inside — and one level more when that line opens something (`{`, `(` or `[` at its end), so that
/// Enter after `fn a() {` writes the body where the body goes. Right in front of a lone closing
/// bracket one level comes off, which puts the bracket at the level it closes.
///
/// A line holding nothing but its own indentation is looked through to the last line above that holds
/// something: a person pressing Enter twice means "the same again", not "nothing".
pub fn indentation_for_a_new_line(text: &str, caret: usize, step: Indent) -> String {
    let head = &text[..caret.min(text.len())];
    let mut line = head.rsplit('\n').next().unwrap_or("");
    if line.trim().is_empty() {
        let above = &head[..head.len() - line.len()];
        line = above
            .rsplit('\n')
            .find(|candidate| !candidate.trim().is_empty())
            .unwrap_or(line);
    }
    let base: String = line
        .chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .collect();
    let opens = matches!(
        line.trim_end().chars().last(),
        Some('{') | Some('(') | Some('[')
    );
    let mut indent = if opens {
        format!("{base}{}", step.unit())
    } else {
        base.clone()
    };
    let closer = matches!(
        text[caret.min(text.len())..].chars().next(),
        Some('}') | Some(')') | Some(']')
    );
    if closer && indent.ends_with(&step.unit()) && indent.chars().all(|ch| ch == ' ') {
        indent.truncate(indent.len() - step.unit().len());
    }
    indent
}

use self::edit::Motion;

/// What the editor's context menu asks the window to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Definition,
    Implementations,
    References,
    IncomingCalls,
    Rename,
    FileSymbols,
    ProjectSymbols,
}

impl Ask {
    /// What the item says.
    pub fn title(self) -> &'static str {
        match self {
            Ask::Definition => "Go to definition",
            Ask::Implementations => "Implementations",
            Ask::References => "Find usages",
            Ask::IncomingCalls => "Incoming calls",
            Ask::Rename => "Rename…",
            Ask::FileSymbols => "File structure",
            Ask::ProjectSymbols => "Project symbols",
        }
    }

    /// The key that does the same from the keyboard, as a menu names it.
    pub fn hint(self) -> &'static str {
        match self {
            Ask::Definition => "F12",
            Ask::Implementations => "Ctrl+Alt+B",
            Ask::References => "Shift+F12",
            Ask::IncomingCalls => "Ctrl+Alt+H",
            Ask::Rename => "Shift+F6",
            Ask::FileSymbols => "Ctrl+F12",
            Ask::ProjectSymbols => "Ctrl+Alt+Shift+N",
        }
    }

    /// Whether the item needs a symbol under the caret to mean anything.
    pub fn needs_a_symbol(self) -> bool {
        !matches!(self, Ask::FileSymbols | Ask::ProjectSymbols)
    }
}

/// Whether the caret stands on a name. An item that asks about a symbol is offered only then.
pub fn on_a_symbol(text: &str, caret: usize) -> bool {
    // The caret is a byte offset into the file. Snap it to a character boundary first, so a caret
    // that fell inside a multi-byte character — a Cyrillic letter, say — still answers.
    let mut at = caret.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    // A digit is not a name: "go to definition" on the `1` of a literal means nothing.
    let is_name = |ch: char| ch.is_alphabetic() || ch == '_';
    let before = text[..at].chars().next_back();
    let after = text[at..].chars().next();
    after.is_some_and(is_name) || before.is_some_and(is_name)
}

/// An open document: the rope, the caret, and the highlighter.
///
/// The document is the source of truth; `text` is a flat mirror of it, rebuilt
/// after every change, because both the highlighter and the renderer work on
/// byte offsets into the whole file.
pub struct EditorBuffer {
    pub path: PathBuf,
    pub doc: Document,
    pub cursor: Cursor,
    pub highlighter: Option<Highlighter>,
    /// Column remembered across vertical moves.
    goal_col: Option<usize>,
    text: String,
    line_starts: Vec<usize>,
    /// Byte offset just past the last character of each line, terminators excluded.
    line_ends: Vec<usize>,
    /// Widest line in characters, cached: the horizontal extent needs it every
    /// frame, and counting the whole document per frame is what used to make
    /// scrolling through a big file sluggish.
    max_line_chars: usize,
    /// A Ctrl+Click asked for the definition of the character at this index, and
    /// the application has not answered it yet.
    nav_request: Option<usize>,
    /// What the context menu asked for, waiting for the window to pick it up.
    menu_request: Option<Ask>,
    /// The caret was moved by the application, not by the user, and the view has to bring it
    /// into sight even though no key was pressed.
    ///
    /// A flag and not a count of frames: a scroll area that has appeared this frame does not
    /// know its content size yet and swallows the scroll, so a request counted in frames could
    /// be spent while nothing moved — and a caret restored a hundred lines down stayed off
    /// screen. The view clears it when the caret is really in sight.
    reveal_caret: bool,
    /// Where the pointer rests in the text, in line and column, with the screen
    /// position of the hint. Set by the view every frame it draws.
    pub hover: Option<(usize, usize, egui::Pos2)>,
    /// Whether the editor's own context menu is on screen this frame.
    ///
    /// The menu floats over the text, so the pointer is on the menu and not on the symbol the hint
    /// would be about. The editor sets it while it draws the menu, and the hint is kept away for as
    /// long as it is set — Andy's report: "при нажатии правой клавиши мыши и появлении контекстного
    /// меню, подсказка не исчезает".
    pub menu_open: bool,
    /// What the completion list looks like this frame, when there is one.
    pub completions: Option<crate::ui::completion::View>,
    /// What the parameters of the call being written look like this frame, when there are any.
    pub signature: Option<crate::ui::signature::View>,
    /// Esc closed the parameter popup: it stays closed while the caret stays in this call.
    pub wave_signature: bool,
    /// How many keys have written text into this file since it was opened.
    ///
    /// A count and not a flag for the frame, because the completion list is for writing and a flag is
    /// lost the moment the buffer is drawn twice in one frame: the list then stays unarmed exactly while
    /// a person types, which is how "набрал часть слова быстро — автодополнение не срабатывает" looked.
    /// Only keys count: a word the window writes itself (the list taking one) is not the person writing.
    pub typed: u64,
    /// Whether a key wrote text into this file on the frame being drawn.
    ///
    /// The completion list is for writing: a word the caret was merely moved into is not being written,
    /// and asking the server about it is what put a list under every identifier Andy crossed.
    /// Byte ranges of every use of the symbol under the caret, in this file.
    /// Emptied by every edit: the offsets stop meaning anything.
    pub occurrences: Vec<(usize, usize)>,
    /// What the search bar is looking for, kept so the matches follow the text as it is
    /// edited: a highlight that stopped at the first keystroke would be a picture of a file
    /// that is no longer there.
    needle: Option<search::Needle>,
    /// Byte ranges of every match of that needle, in the order they appear.
    pub search_hits: Vec<(usize, usize)>,
    /// How this file is indented: the window's setting at the moment it was opened.
    pub indent: Indent,
    /// The match the caret was last taken to.
    pub search_current: Option<usize>,
}

/// The text with every line's trailing whitespace taken off.
///
/// A line keeps its own ending: a file of `\r\n` lines is written back as `\r\n` lines, because the
/// setting is about spaces at the end of a line and not about the line endings the file uses.
fn without_trailing_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let (body, carriage) = match line.strip_suffix('\r') {
            Some(body) => (body, true),
            None => (line, false),
        };
        out.push_str(body.trim_end_matches([' ', '\t']));
        if carriage {
            out.push('\r');
        }
    }
    out
}

impl EditorBuffer {
    /// Reads a file relative to the project root.
    pub fn load(root: &Path, rel: &Path) -> Result<Self> {
        let absolute = root.join(rel);
        let text = std::fs::read_to_string(&absolute)
            .with_context(|| format!("cannot read {}", absolute.display()))?;
        Ok(Self::from_text(rel.to_path_buf(), text))
    }

    /// Builds a buffer from text; the language comes from the path and shebang.
    pub fn from_text(path: PathBuf, text: String) -> Self {
        let first_line = text.lines().next();
        let language = Language::detect(&path, first_line);
        // The text reaches the highlighter through `refresh`, which knows how to
        // hand it over incrementally.
        let highlighter = language.map(Highlighter::new);

        let mut buffer = Self {
            path,
            doc: Document::new(&text),
            cursor: Cursor::caret(0),
            highlighter,
            goal_col: None,
            text: String::new(),
            line_starts: Vec::new(),
            line_ends: Vec::new(),
            max_line_chars: 0,
            nav_request: None,
            menu_request: None,

            hover: None,
            menu_open: false,
            completions: None,
            signature: None,
            wave_signature: false,
            typed: 0,
            occurrences: Vec::new(),
            reveal_caret: false,
            needle: None,
            search_hits: Vec::new(),
            search_current: None,
            indent: Indent::DEFAULT,
        };
        buffer.refresh();
        buffer
    }

    /// Writes the buffer back to disk and marks it clean.
    ///
    /// `trim` takes the trailing whitespace off every line on the way out. The buffer keeps its text
    /// as it is on screen: the setting is about the file, and a person who asked for it does not also
    /// ask to watch spaces vanish from under the caret.
    pub fn save(&mut self, root: &Path, trim: bool) -> Result<()> {
        let text = if trim {
            without_trailing_whitespace(&self.text)
        } else {
            self.text.clone()
        };
        let absolute = root.join(&self.path);
        ide_core::fs::write_atomic(&absolute, text.as_bytes())
            .with_context(|| format!("cannot write {}", absolute.display()))?;
        self.doc.mark_saved();
        Ok(())
    }

    pub fn is_dirty(&self) -> bool {
        self.doc.is_dirty()
    }

    /// Replaces the whole text with what is on disk now.
    ///
    /// Used when a file changed behind the editor and the buffer has no edits
    /// of its own. The caret stays where it was, clamped to the new text, and
    /// the buffer is clean afterwards.
    pub fn replace_text(&mut self, text: String) {
        let character = self.caret().min(text.chars().count());
        self.doc = Document::new(&text);
        self.doc.mark_saved();
        self.cursor = Cursor::caret(character);
        self.goal_col = None;
        self.refresh();
    }

    /// Applies server edits, given as char ranges into the text as it is now.
    ///
    /// Last first, so each range still names the text it was measured in,
    /// and one history step per edit, so an undo takes a fix back piece by
    /// piece rather than all at once.
    pub fn apply_edits(&mut self, edits: &[(usize, usize, String)]) {
        let mut edits: Vec<&(usize, usize, String)> = edits.iter().collect();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.0));
        for (start, end, replacement) in edits {
            self.doc.replace_range(*start..*end, replacement);
        }
        self.refresh();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Byte offset of the first character of each line.
    pub fn line_starts(&self) -> &[usize] {
        &self.line_starts
    }

    /// One line without its terminator (`\n`, `\r\n` or a lone `\r`).
    pub fn line_text(&self, line: usize) -> &str {
        let (Some(&start), Some(&end)) = (self.line_starts.get(line), self.line_ends.get(line))
        else {
            return "";
        };
        let end = end.clamp(start, self.text.len());
        &self.text[start..end]
    }

    /// Width of the longest line in characters, for the horizontal extent.
    pub fn max_line_chars(&self) -> usize {
        self.max_line_chars
    }

    pub fn line_col(&self) -> (usize, usize) {
        self.doc.char_to_line_col(self.caret())
    }

    pub fn caret(&self) -> usize {
        self.cursor.head
    }

    /// Character index for a line and column, clamped to the line.
    pub fn char_index(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.line_count().saturating_sub(1));
        let col = col.min(self.line_text(line).chars().count());
        self.doc.line_col_to_char(line, col)
    }

    /// Asks the view to bring the caret into the middle of the window.
    pub fn request_reveal(&mut self) {
        self.reveal_caret = true;
    }

    /// Whether the view still owes the caret a scroll into sight.
    pub fn reveal_wanted(&self) -> bool {
        self.reveal_caret
    }

    /// Says the caret stands where it was asked to stand: the request is done, and a later frame
    /// does not drag the text along after the person has scrolled away.
    pub fn reveal_done(&mut self) {
        self.reveal_caret = false;
    }

    /// Records that the character at this index was clicked with Ctrl held.
    pub fn request_navigation(&mut self, index: usize) {
        self.nav_request = Some(index.min(self.doc.len_chars()));
    }

    /// Takes the pending navigation request, if there is one.
    pub fn take_nav_request(&mut self) -> Option<usize> {
        self.nav_request.take()
    }

    /// Records what the person chose in the editor's context menu.
    pub fn request_ask(&mut self, ask: Ask) {
        self.menu_request = Some(ask);
    }

    /// Takes the pending menu choice, if there is one.
    pub fn take_menu_request(&mut self) -> Option<Ask> {
        self.menu_request.take()
    }

    /// The caret as a byte offset, for anything that speaks bytes.
    pub fn caret_byte(&self) -> usize {
        self.text
            .char_indices()
            .nth(self.caret())
            .map(|(index, _)| index)
            .unwrap_or(self.text.len())
    }

    /// Moves the caret to a byte offset, snapping to a character boundary.
    pub fn set_caret_byte(&mut self, byte: usize) {
        let mut byte = byte.min(self.text.len());
        while byte > 0 && !self.text.is_char_boundary(byte) {
            byte -= 1;
        }
        self.set_caret(self.text[..byte].chars().count());
    }

    pub fn set_caret(&mut self, caret: usize) {
        self.cursor = Cursor::caret(caret.min(self.doc.len_chars()));
        self.goal_col = None;
    }

    pub fn set_drag_caret(&mut self, caret: usize) {
        self.cursor.head = caret.min(self.doc.len_chars());
    }

    pub fn selection(&self) -> Range<usize> {
        self.cursor.selection()
    }

    pub fn has_selection(&self) -> bool {
        !self.cursor.is_empty()
    }

    /// Moves the caret; `extend` keeps the anchor, so the move selects.
    pub fn move_caret(&mut self, motion: Motion, extend: bool) {
        let (caret, goal) = edit::apply(&self.doc, self.caret(), self.goal_col, motion);
        self.cursor.head = caret;
        if !extend {
            self.cursor.anchor = caret;
        }
        self.goal_col = goal;
    }

    /// Replaces the selection, or inserts at the caret.
    pub fn insert_text(&mut self, text: &str) {
        if self.has_selection() {
            let range = self.selection();
            let start = range.start;
            self.doc.remove(range);
            self.cursor = Cursor::caret(start);
        }
        let caret = self.caret();
        self.doc.insert(caret, text);
        self.cursor = Cursor::caret(caret + text.chars().count());
        self.goal_col = None;
        self.refresh();
    }

    /// Deletes the selection or the character before the caret.
    pub fn backspace(&mut self) {
        if self.has_selection() {
            self.insert_text("");
            return;
        }
        let caret = self.caret();
        if caret == 0 {
            return;
        }
        self.doc.remove(caret - 1..caret);
        self.cursor = Cursor::caret(caret - 1);
        self.goal_col = None;
        self.refresh();
    }

    /// Deletes the selection or the character after the caret.
    pub fn delete_forward(&mut self) {
        if self.has_selection() {
            self.insert_text("");
            return;
        }
        let caret = self.caret();
        if caret >= self.doc.len_chars() {
            return;
        }
        self.doc.remove(caret..caret + 1);
        self.cursor = Cursor::caret(caret);
        self.goal_col = None;
        self.refresh();
    }

    /// Indents the selected lines, or inserts one indent at the caret.
    ///
    /// The selection is widened to whole lines first, the way other editors do
    /// it, so a selection that stops in the middle of a line still indents that
    /// line completely.
    pub fn indent(&mut self) {
        self.change_indent(false);
    }

    /// Removes one indent level from the selected lines.
    pub fn outdent(&mut self) {
        self.change_indent(true);
    }

    fn change_indent(&mut self, outdent: bool) {
        let (first, last) = self.selected_lines();

        if first == last && !self.has_selection() {
            if outdent {
                self.outdent_current_line(first);
            } else {
                self.insert_text(&self.indent.unit());
            }
            return;
        }

        let reversed = self.cursor.head < self.cursor.anchor;

        // From the last line upwards, so earlier edits do not shift later lines.
        for line in (first..=last).rev() {
            let start = self.doc.line_col_to_char(line, 0);
            if outdent {
                self.remove_indent_at(start);
            } else {
                self.doc.insert(start, &self.indent.unit());
            }
        }

        // The whole lines were re-indented, so the whole lines stay selected.
        // `line_text` reads the cached copy, which is still stale here.
        self.refresh();
        let start = self.doc.line_col_to_char(first, 0);
        let end_column = self.line_text(last).chars().count();
        let end = self.doc.line_col_to_char(last, end_column);
        self.cursor = if reversed {
            Cursor {
                anchor: end,
                head: start,
            }
        } else {
            Cursor {
                anchor: start,
                head: end,
            }
        };
        self.goal_col = None;
        self.refresh();
    }

    /// Removes up to one indent worth of leading whitespace at `start`.
    fn remove_indent_at(&mut self, start: usize) -> usize {
        let mut removed = 0;
        let end = (start + self.indent.unit().len()).min(self.doc.len_chars());
        let mut index = start;
        while index < end {
            let ch = self.char_at_view(index);
            if ch == ' ' || ch == '\t' {
                index += 1;
                removed += 1;
            } else {
                break;
            }
        }
        if removed > 0 {
            self.doc.remove(start..start + removed);
        }
        removed
    }

    fn outdent_current_line(&mut self, line: usize) {
        let start = self.doc.line_col_to_char(line, 0);
        let caret = self.caret();
        let removed = self.remove_indent_at(start);
        let caret = caret.saturating_sub(removed.min(caret.saturating_sub(start)));
        self.cursor = Cursor::caret(caret);
        self.goal_col = None;
        self.refresh();
    }

    /// Line numbers of the selection, widened to whole lines.
    fn selected_lines(&self) -> (usize, usize) {
        let range = self.selection();
        let (first, _) = self.doc.char_to_line_col(range.start);
        let (last, last_col) = self.doc.char_to_line_col(range.end);
        // A selection that ends at column 0 does not touch the last line.
        let last = if last_col == 0 && last > first {
            last - 1
        } else {
            last
        };
        (first, last)
    }

    fn char_at_view(&self, index: usize) -> char {
        self.text.chars().nth(index).unwrap_or('\0')
    }

    pub fn select_all(&mut self) {
        self.cursor = Cursor {
            anchor: 0,
            head: self.doc.len_chars(),
        };
    }

    pub fn selected_text(&self) -> String {
        let range = self.selection();
        self.text
            .chars()
            .skip(range.start)
            .take(range.end - range.start)
            .collect()
    }

    /// Undoes one step and keeps the caret inside the text.
    pub fn undo(&mut self) -> bool {
        if !self.doc.undo() {
            return false;
        }
        self.clamp_caret();
        true
    }

    pub fn redo(&mut self) -> bool {
        if !self.doc.redo() {
            return false;
        }
        self.clamp_caret();
        true
    }

    fn clamp_caret(&mut self) {
        let caret = self.caret().min(self.doc.len_chars());
        self.cursor = Cursor::caret(caret);
        self.refresh();
    }

    /// Looks for `needle` in the whole text and remembers where the matches are.
    ///
    /// Returns how many matches there are. The needle is kept: every later edit rebuilds the
    /// matches, so the highlight follows the text.
    pub fn search(&mut self, needle: &search::Needle) -> usize {
        self.needle = match needle.is_empty() {
            true => None,
            false => Some(needle.clone()),
        };
        self.collect_hits();
        self.search_hits.len()
    }

    /// Forgets the search and its highlight.
    pub fn end_search(&mut self) {
        self.needle = None;
        self.search_hits.clear();
        self.search_current = None;
    }

    /// Rebuilds the list of matches from the text as it stands now.
    fn collect_hits(&mut self) {
        self.search_hits = match &self.needle {
            Some(needle) => search::all(&self.text, needle)
                .into_iter()
                .map(|hit| (hit.start, hit.end))
                .collect(),
            None => Vec::new(),
        };
        // A match that used to be current may have been edited away.
        self.search_current = self
            .search_current
            .filter(|index| *index < self.search_hits.len());
    }

    /// Takes the caret to the match nearest the caret, at or after it.
    ///
    /// This is what opening the bar does: with `Ctrl+F` the nearest match is looked for, not the
    /// one after the match the caret happens to stand in.
    pub fn search_nearest(&mut self) -> bool {
        if self.search_hits.is_empty() {
            return false;
        }
        let caret = self.caret_byte();
        let index = self
            .search_hits
            .iter()
            .position(|(_, end)| *end > caret)
            .unwrap_or(0);
        self.go_to_hit(index)
    }

    /// Takes the caret to the next match, or to the one before, wrapping at the ends.
    ///
    /// A match the caret stands in is stepped over rather than landed on again: the button says
    /// *next*, and the match under the caret is not the next one.
    pub fn search_step(&mut self, forward: bool) -> bool {
        if self.search_hits.is_empty() {
            return false;
        }
        let caret = self.caret_byte();
        let inside = self
            .search_hits
            .iter()
            .position(|(start, end)| *start <= caret && caret <= *end);
        let index = if forward {
            let after = inside.map_or(caret, |index| self.search_hits[index].0 + 1);
            self.search_hits
                .iter()
                .position(|(start, _)| *start >= after)
                .unwrap_or(0)
        } else {
            // Backwards the match under the caret is left behind whole: the one being looked
            // for is the last that ends before this match begins.
            let before = inside.map_or(caret, |index| self.search_hits[index].0);
            self.search_hits
                .iter()
                .rposition(|(_, end)| *end <= before)
                .unwrap_or(self.search_hits.len() - 1)
        };
        self.go_to_hit(index)
    }

    /// Puts the caret on the match and selects it, bringing it into sight.
    fn go_to_hit(&mut self, index: usize) -> bool {
        let Some(&(start, end)) = self.search_hits.get(index) else {
            return false;
        };
        self.search_current = Some(index);
        self.set_caret_byte(start);
        self.set_drag_caret(self.text[..end].chars().count());
        self.request_reveal();
        true
    }

    /// Writes the word the completion list offered, where it belongs, and leaves the caret after it.
    ///
    /// A half-written word is replaced rather than appended to: the person typed `alp`, the server offered
    /// `alpha`. With no word there at all — the caret just after a `.` or `::`, where a person is choosing a
    /// name rather than finishing one — the name goes in at the caret. That is what a method list after a dot
    /// needs: the list has been asked for after a dot from the start (`completion::worth_asking`), but taking
    /// a word from it wrote nothing, because there was no word to write over.
    pub fn complete_with(&mut self, taken: &crate::ui::completion::Written) -> bool {
        let from = match crate::ui::completion::word_under_caret(&self.text, self.caret_byte()) {
            Some((start, existing)) => {
                let from = self.byte_to_char(start);
                self.doc
                    .replace_range(from..from + existing.chars().count(), &taken.text);
                from
            }
            None => {
                let at = self.byte_to_char(self.caret_byte());
                self.insert_text(&taken.text);
                at
            }
        };
        // A method is written as a call with empty brackets: the arguments the server offered are left
        // out, because they stand in the way of the person's own — and there is a hint about them now.
        // Where the caret goes is said by the server's snippet, which `taken.inside` carries: inside the
        // brackets when the method takes arguments, after the closing bracket when it takes none, since a
        // person who took a method with nothing in it wants to write on. Andy: «Лучше аргументы не
        // подставлять при автозаполнении метода. Если они есть — устанавливать курсор внутрь скобок…
        // Если их нет — за закрывающей скобкой».
        let inside = taken
            .inside
            .then(|| {
                taken
                    .text
                    .find('(')
                    .map(|open| taken.text[..open].chars().count() + 1)
            })
            .flatten();
        self.cursor = Cursor::caret(from + inside.unwrap_or_else(|| taken.text.chars().count()));
        self.refresh();
        true
    }

    /// Replaces the match the caret stands in, then goes to the next one.
    pub fn replace_at_caret(&mut self, replacement: &str) -> bool {
        let caret = self.caret_byte();
        let Some(&(start, end)) = self
            .search_hits
            .iter()
            .find(|(start, end)| *start <= caret && caret <= *end)
        else {
            return false;
        };
        let from = self.byte_to_char(start);
        self.doc
            .replace_range(from..self.byte_to_char(end), replacement);
        self.cursor = Cursor::caret(from + replacement.chars().count());
        self.refresh();
        // The caret now stands just past what was written, so the next match is the one
        // after it.
        self.search_step(true);
        true
    }

    /// Replaces every match, as one step of the history. Returns how many places were replaced.
    pub fn replace_all(&mut self, replacement: &str) -> usize {
        let Some(needle) = self.needle.clone() else {
            return 0;
        };
        let hits = search::all(&self.text, &needle);
        let (Some(first), Some(last)) = (hits.first(), hits.last()) else {
            return 0;
        };
        // One range, from the first match to the last: what lies between them is rewritten as
        // it stands, so the whole change is one step of the history and one press of undo.
        let from = self.byte_to_char(first.start);
        let to = self.byte_to_char(last.end);
        let (written, count) =
            search::replace_all(&self.text[first.start..last.end], &needle, replacement);
        self.doc.replace_range(from..to, &written);
        self.cursor = Cursor::caret(from);
        self.refresh();
        count
    }

    /// The character index of a byte offset.
    fn byte_to_char(&self, byte: usize) -> usize {
        let byte = byte.min(self.text.len());
        self.text[..byte].chars().count()
    }

    /// Rebuilds the flat mirror, the line table and the highlight spans.
    fn refresh(&mut self) {
        // The offsets of the last highlight belong to the old text.
        self.occurrences.clear();
        let previous = std::mem::take(&mut self.text);
        self.text = self.doc.text();
        let lines = split_lines(&self.text);
        self.max_line_chars = lines.iter().map(|line| line.width).max().unwrap_or(0);
        self.line_starts = lines.iter().map(|line| line.start).collect();
        self.line_ends = lines.iter().map(|line| line.end).collect();

        // Handing one edit to the highlighter lets tree-sitter reparse just the
        // changed region; replacing the whole text would reparse the file on
        // every keystroke.
        if let Some(highlighter) = self.highlighter.as_mut()
            && let Some((start, old_end, new_end)) = common_edit(&previous, &self.text)
        {
            highlighter.edit(start, old_end, new_end, &self.text[start..new_end]);
        }

        // The matches of an open search belong to the old offset space as much as the
        // highlight does.
        self.collect_hits();
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    fn buffer(text: &str) -> EditorBuffer {
        EditorBuffer::from_text(PathBuf::from("test.rs"), text.to_owned())
    }

    #[test]
    fn a_search_counts_its_matches_and_remembers_them() {
        let mut buf = buffer("one two one\nthree one\n");
        assert_eq!(buf.search(&search::Needle::new("one")), 3);
        assert_eq!(buf.search_hits.len(), 3);
        // Byte offsets into the whole text, as the highlighter gives them.
        assert_eq!(buf.search_hits[0], (0, 3));
        assert_eq!(buf.search_hits[2], (18, 21));
    }

    #[test]
    fn stepping_goes_forward_and_back_and_wraps() {
        let mut buf = buffer("one two one");
        buf.search(&search::Needle::new("one"));
        // Opening the bar looks for the nearest match at or after the caret.
        buf.set_caret(0);
        assert!(buf.search_nearest());
        assert_eq!(buf.selection(), 0..3);
        // Stepping goes to the next one, and past the last it starts again at the first.
        assert!(buf.search_step(true));
        assert_eq!(buf.selection(), 8..11);
        assert!(buf.search_step(true));
        assert_eq!(buf.selection(), 0..3);
        // Backwards from the first match it goes to the last.
        assert!(buf.search_step(false));
        assert_eq!(buf.selection(), 8..11);
        assert!(buf.search_step(false));
        assert_eq!(buf.selection(), 0..3);
    }

    #[test]
    fn the_matches_follow_the_text_as_it_is_edited() {
        let mut buf = buffer("one two");
        assert_eq!(buf.search(&search::Needle::new("one")), 1);
        buf.set_caret(0);
        buf.insert_text("X");
        assert_eq!(buf.text(), "Xone two");
        assert_eq!(buf.search_hits, vec![(1, 4)]);
        // A search with nothing in it draws nothing.
        assert_eq!(buf.search(&search::Needle::new("")), 0);
        assert!(
            buf.search_hits.is_empty(),
            "a needle of nothing drew matches"
        );
    }

    #[test]
    fn replacing_at_the_caret_takes_one_match_and_moves_on() {
        let mut buf = buffer("one two one");
        buf.search(&search::Needle::new("one"));
        buf.set_caret(0);
        assert!(buf.replace_at_caret("1"));
        assert_eq!(buf.text(), "1 two one");
        assert_eq!(buf.search_hits, vec![(6, 9)]);
        assert_eq!(buf.selection(), 6..9);
        assert!(buf.replace_at_caret("1"));
        assert_eq!(buf.text(), "1 two 1");
        // Nothing left under the caret: the second replacement of the same word is asked for
        // again by stepping, not by replacing where the caret happens to stand.
        assert!(buf.undo());
        assert_eq!(buf.text(), "1 two one");
    }

    #[test]
    fn replacing_everything_is_one_step_of_the_history() {
        let mut buf = buffer("one two one\none");
        buf.search(&search::Needle::new("one"));
        assert_eq!(buf.replace_all("1"), 3);
        assert_eq!(buf.text(), "1 two 1\n1");
        assert!(buf.undo());
        assert_eq!(buf.text(), "one two one\none");
        assert!(buf.redo());
        assert_eq!(buf.text(), "1 two 1\n1");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str) -> EditorBuffer {
        EditorBuffer::from_text(PathBuf::from("test.rs"), text.to_owned())
    }

    #[test]
    fn line_table_follows_the_text() {
        let buf = buffer("one\ntwo\nthree");
        assert_eq!(buf.line_count(), 3);
        assert_eq!(buf.line_text(1), "two");
        assert_eq!(buf.line_starts(), &[0, 4, 8]);
    }

    #[test]
    fn inserting_text_moves_the_caret_and_dirties() {
        let mut buf = buffer("ab");
        buf.set_caret(1);
        buf.insert_text("X");
        assert_eq!(buf.text(), "aXb");
        assert_eq!(buf.caret(), 2);
        assert!(buf.is_dirty());
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut buf = buffer("hello world");
        buf.cursor = Cursor {
            anchor: 6,
            head: 11,
        };
        buf.insert_text("there");
        assert_eq!(buf.text(), "hello there");
        assert_eq!(buf.caret(), 11);
    }

    #[test]
    fn backspace_merges_lines() {
        let mut buf = buffer("one\ntwo");
        buf.set_caret(4);
        buf.backspace();
        assert_eq!(buf.text(), "onetwo");
        assert_eq!(buf.caret(), 3);
    }

    #[test]
    fn delete_forward_at_the_end_is_a_no_op() {
        let mut buf = buffer("abc");
        buf.set_caret(3);
        buf.delete_forward();
        assert_eq!(buf.text(), "abc");
    }

    #[test]
    fn undo_restores_the_text_and_clamps_the_caret() {
        let mut buf = buffer("abc");
        buf.set_caret(3);
        buf.insert_text("def");
        assert!(buf.undo());
        assert_eq!(buf.text(), "abc");
        assert_eq!(buf.caret(), 3);
        assert!(buf.redo());
        assert_eq!(buf.text(), "abcdef");
    }

    #[test]
    fn cyrillic_editing_works_on_char_indices() {
        let mut buf = buffer("привет");
        buf.set_caret(6);
        buf.backspace();
        assert_eq!(buf.text(), "приве");
        buf.insert_text("ё");
        assert_eq!(buf.text(), "привеё");
    }

    #[test]
    fn tabs_and_crlf_do_not_break_the_line_table() {
        let buf = buffer("a\r\n\tb\r\n");
        assert_eq!(buf.line_count(), 3);
        assert_eq!(buf.line_text(0), "a");
        assert_eq!(buf.line_text(1), "\tb");
    }

    #[test]
    fn selection_text_is_returned() {
        let mut buf = buffer("abcdef");
        buf.cursor = Cursor { anchor: 1, head: 4 };
        assert_eq!(buf.selected_text(), "bcd");
        assert!(buf.has_selection());
    }

    #[test]
    fn saving_writes_the_file_and_clears_the_dirty_flag() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "old").unwrap();
        let mut buf = EditorBuffer::load(dir.path(), Path::new("a.txt")).unwrap();
        buf.set_caret(3);
        buf.insert_text("!");
        buf.save(dir.path(), false).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "old!"
        );
        assert!(!buf.is_dirty());
    }

    #[test]
    fn highlighter_matches_the_language_of_the_path() {
        let buf = buffer("fn main() {}");
        assert!(buf.highlighter.is_some());
        let plain = EditorBuffer::from_text(PathBuf::from("a.unknown"), "text".to_owned());
        assert!(plain.highlighter.is_none());
    }
}

#[cfg(test)]
mod indent_tests {
    use super::*;

    fn buffer(text: &str) -> EditorBuffer {
        EditorBuffer::from_text(PathBuf::from("a.rs"), text.to_owned())
    }

    #[test]
    fn tab_at_the_caret_inserts_one_indent() {
        let mut buf = buffer("abc");
        buf.set_caret(1);
        buf.indent();
        assert_eq!(buf.text(), "a    bc");
        assert_eq!(buf.caret(), 5);
    }

    #[test]
    fn tab_indents_every_selected_line() {
        let mut buf = buffer("one\ntwo\nthree");
        // From the middle of the first line to the middle of the second.
        buf.cursor = Cursor { anchor: 1, head: 6 };
        buf.indent();
        assert_eq!(buf.text(), "    one\n    two\nthree");
        assert_eq!(buf.selected_text(), "    one\n    two");
    }

    #[test]
    fn shift_tab_removes_one_level_from_each_line() {
        let mut buf = buffer("    one\n        two\nthree");
        buf.cursor = Cursor {
            anchor: 0,
            head: buf.doc.len_chars(),
        };
        buf.outdent();
        assert_eq!(buf.text(), "one\n    two\nthree");
    }

    #[test]
    fn shift_tab_stops_at_the_text_and_survives_a_fresh_line() {
        let mut buf = buffer("  x\n\n");
        buf.cursor = Cursor {
            anchor: 0,
            head: buf.doc.len_chars(),
        };
        buf.outdent();
        assert_eq!(buf.text(), "x\n\n");
    }

    #[test]
    fn shift_tab_at_the_caret_only_touches_its_own_line() {
        let mut buf = buffer("    keep\n    change\n");
        buf.set_caret(0);
        buf.outdent();
        assert_eq!(buf.text(), "keep\n    change\n");
        assert_eq!(buf.caret(), 0);
    }

    #[test]
    fn a_new_line_keeps_the_indentation_of_the_line_it_leaves() {
        let text = "    let a = 1;\n";
        assert_eq!(
            indentation_for_a_new_line(text, text.len(), Indent::DEFAULT),
            "    "
        );
        let flat = "let a = 1;\n";
        assert_eq!(
            indentation_for_a_new_line(flat, flat.len(), Indent::DEFAULT),
            ""
        );
    }

    #[test]
    fn a_new_line_stands_one_level_deeper_inside_a_block() {
        let opened = "fn a() {\n";
        assert_eq!(
            indentation_for_a_new_line(opened, opened.len(), Indent::DEFAULT),
            "    "
        );
        let inside = "    if x {\n";
        assert_eq!(
            indentation_for_a_new_line(inside, inside.len(), Indent::DEFAULT),
            "        ",
            "a block inside a block is one level deeper than the line that opened it"
        );
    }

    #[test]
    fn a_new_line_before_a_closing_brace_stands_at_the_braces_own_level() {
        let text = "fn a() {\n    }";
        assert_eq!(
            indentation_for_a_new_line(text, text.len() - 1, Indent::DEFAULT),
            "",
            "the closing brace must come back to the level it closes"
        );
    }

    #[test]
    fn a_fresh_line_looks_through_to_the_line_above() {
        let text = "    if x {\n        \n";
        assert_eq!(
            indentation_for_a_new_line(text, text.len(), Indent::DEFAULT),
            "        ",
            "Enter twice means the same again, not nothing"
        );
    }

    #[test]
    fn a_tab_character_counts_as_one_indent() {
        let mut buf = buffer("\tx\n");
        buf.set_caret(1);
        buf.outdent();
        assert_eq!(buf.text(), "x\n");
    }
}

#[cfg(test)]
mod complete_with_tests {
    use super::*;

    fn buffer(text: &str) -> EditorBuffer {
        EditorBuffer::from_text(PathBuf::from("a.rs"), text.to_owned())
    }

    #[test]
    fn a_chosen_name_goes_in_at_the_caret_when_no_word_is_there() {
        // Andy: "возможно ли сделать автодополнение для методов? … после набора точки". After a dot there is no
        // word to write over, so the chosen name is written at the caret.
        let mut buf = buffer("value.");
        buf.set_caret(buf.text().len());
        assert!(
            buf.complete_with(&crate::ui::completion::Written {
                text: "len".to_owned(),
                inside: false,
            }),
            "the list refused to write after a dot"
        );
        assert_eq!(buf.text(), "value.len");
        assert_eq!(buf.caret(), buf.text().chars().count());
    }

    #[test]
    fn a_taken_method_with_arguments_leaves_the_caret_inside_its_brackets() {
        // Andy: "при выборе метода хорошо бы его добавлять уже с первой скобкой и с подсказкой по параметрам".
        let mut buf = buffer("value.le");
        buf.set_caret(buf.text().len());
        assert!(buf.complete_with(&crate::ui::completion::Written {
            text: "len()".to_owned(),
            inside: false,
        }));
        assert_eq!(buf.text(), "value.len()");

        // With arguments in the brackets the caret goes between them, where the arguments are written.
        let mut buf = buffer("stack.");
        buf.set_caret(buf.text().len());
        assert!(buf.complete_with(&crate::ui::completion::Written {
            text: "push(value)".to_owned(),
            inside: true,
        }));
        assert_eq!(buf.text(), "stack.push(value)");
        assert_eq!(
            buf.caret(),
            "stack.push(".chars().count(),
            "the caret did not go inside the brackets that have something in them"
        );
    }

    #[test]
    fn a_taken_method_without_arguments_leaves_the_caret_after_its_brackets() {
        // Andy: "если у метода нет аргументов, курсор после вставки надо ставить после закрывающей скобки".
        let mut buf = buffer("project.unwrap().");
        buf.set_caret(buf.text().len());
        assert!(buf.complete_with(&crate::ui::completion::Written {
            text: "unwrap()".to_owned(),
            inside: false,
        }));
        assert_eq!(buf.text(), "project.unwrap().unwrap()");
        assert_eq!(
            buf.caret(),
            "project.unwrap().unwrap()".chars().count(),
            "the caret stayed inside brackets with nothing in them"
        );

        // The same after a plain name: brackets with nothing in them leave the caret after them.
        let mut buf = buffer("value.le");
        buf.set_caret(buf.text().len());
        assert!(buf.complete_with(&crate::ui::completion::Written {
            text: "len()".to_owned(),
            inside: false,
        }));
        assert_eq!(buf.caret(), "value.len()".chars().count());
    }

    #[test]
    fn a_chosen_name_still_replaces_the_word_being_written() {
        let mut buf = buffer("value.le");
        buf.set_caret(buf.text().len());
        assert!(buf.complete_with(&crate::ui::completion::Written {
            text: "len".to_owned(),
            inside: false,
        }));
        assert_eq!(
            buf.text(),
            "value.len",
            "the half-written word stayed behind"
        );
    }
}

#[cfg(test)]
mod mirror_tests {
    use super::{common_edit, split_lines};
    use ide_buffer::Document;

    #[test]
    fn the_line_table_matches_the_rope() {
        for text in [
            "",
            "a",
            "a\n",
            "a\nb",
            "a\r\nb",
            "a\rb",
            "\r\n",
            "\r",
            "a\r\n\r\nb\n",
            "первая\nвторая\r\nтретья\r",
        ] {
            let doc = Document::new(text);
            let lines = split_lines(text);
            assert_eq!(lines.len(), doc.line_count(), "line count of {text:?}");
            for (index, line) in lines.iter().enumerate() {
                assert_eq!(
                    line.start,
                    doc.line_start_byte(index),
                    "start of {index} in {text:?}"
                );
                assert_eq!(
                    &text[line.start..line.end],
                    doc.line(index).unwrap().to_string(),
                    "text of line {index} in {text:?}"
                );
                assert_eq!(
                    line.width,
                    text[line.start..line.end].chars().count(),
                    "width of line {index} in {text:?}"
                );
            }
        }
    }

    #[test]
    fn widths_count_characters_not_bytes() {
        let lines = split_lines("привет\nмир\n");
        assert_eq!(lines[0].width, 6);
        assert_eq!(lines[1].width, 3);
    }

    #[test]
    fn an_edit_is_found_in_the_middle_of_the_text() {
        assert_eq!(common_edit("abcd", "abcd"), None);
        assert_eq!(common_edit("abcd", "abXd"), Some((2, 3, 3)));
        assert_eq!(common_edit("abcd", "abcdX"), Some((4, 4, 5)));
        assert_eq!(common_edit("abcd", "abc"), Some((3, 4, 3)));
    }

    #[test]
    fn an_edit_never_splits_a_character() {
        // The byte in the middle of a two-byte letter must not become a boundary.
        let (start, old_end, new_end) = common_edit("привет", "привет!").unwrap();
        assert_eq!((start, old_end), (12, 12));
        assert_eq!(new_end, 13);
        let (start, _, new_end) = common_edit("мама", "папа").unwrap();
        assert!("мама".is_char_boundary(start) && "папа".is_char_boundary(new_end));
    }
}

/// One line of the mirror text, terminators excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MirrorLine {
    start: usize,
    end: usize,
    /// Characters in the line, without the terminator.
    width: usize,
}

/// Splits text the way ropey does: `\n`, `\r\n` and a lone `\r` all end a line.
///
/// One pass over the bytes: asking the rope for every line start costs a tree
/// descent per line, which shows up on large files.
fn split_lines(text: &str) -> Vec<MirrorLine> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        let skip = match bytes[index] {
            b'\n' => 1,
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => 2,
            b'\r' => 1,
            _ => 0,
        };
        if skip == 0 {
            index += 1;
            continue;
        }
        lines.push(MirrorLine {
            start,
            end: index,
            width: char_count(&bytes[start..index]),
        });
        index += skip;
        start = index;
    }
    lines.push(MirrorLine {
        start,
        end: bytes.len(),
        width: char_count(&bytes[start..]),
    });
    lines
}

/// Counts characters in UTF-8 bytes without decoding the text.
fn char_count(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .filter(|byte| (**byte & 0b1100_0000) != 0b1000_0000)
        .count()
}

/// The one replacement that turns `old` into `new`, as `(start, old_end, new_end)`.
///
/// `None` when the texts are equal. The boundaries never split a character, so
/// the range can be handed to tree-sitter as it is.
fn common_edit(old: &str, new: &str) -> Option<(usize, usize, usize)> {
    if old == new {
        return None;
    }
    let old_bytes = old.as_bytes();
    let new_bytes = new.as_bytes();

    let limit = old_bytes.len().min(new_bytes.len());
    let mut prefix = 0;
    while prefix < limit && old_bytes[prefix] == new_bytes[prefix] {
        prefix += 1;
    }
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }

    let mut suffix = 0;
    let limit = limit - prefix;
    while suffix < limit
        && old_bytes[old_bytes.len() - 1 - suffix] == new_bytes[new_bytes.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0
        && (!old.is_char_boundary(old_bytes.len() - suffix)
            || !new.is_char_boundary(new_bytes.len() - suffix))
    {
        suffix -= 1;
    }

    Some((prefix, old_bytes.len() - suffix, new_bytes.len() - suffix))
}

#[cfg(test)]
mod menu_rule_tests {
    use super::on_a_symbol;

    #[test]
    fn the_caret_stands_on_a_name_only_when_there_is_one() {
        let text = "let value = 1;";
        assert!(on_a_symbol(text, 4), "on the `v`");
        assert!(on_a_symbol(text, 9), "after the `e`");
        assert!(!on_a_symbol(text, 10), "on the space");
        assert!(!on_a_symbol(text, 13), "nowhere near a word");
        assert!(!on_a_symbol("", 0), "an empty file");
    }

    #[test]
    fn a_cyrillic_name_counts_as_a_name() {
        // `пусть` is five Cyrillic letters, two bytes each: `и` starts at byte 11, not 7.
        assert!(on_a_symbol("пусть имя = 1;", 11), "on the `и`");
        assert!(
            on_a_symbol("пусть имя = 1;", 7),
            "inside `т`, not on a boundary"
        );
    }
}
