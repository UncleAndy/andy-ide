//! Drawing an answer: its Markdown, tables and all.
//!
//! The renderer draws a table as `Grid::new(id).striped(true)` and nothing else, and a grid
//! whose columns have no ceiling does not wrap the text inside a cell at all — egui decides
//! by `Grid::wrap_text`, which is `max_cell_size.x.is_finite()` — so three cells of one
//! sentence each came out 240 px wider than the panel, and egui put a horizontal bar under a
//! table with nothing wide in it. `Grid::max_col_width` is that ceiling, and it is what
//! `draw_table` sets: the table is egui's own grid, striped as before, with every cell's
//! Markdown rendered inside its column and wrapping there. Only the table is drawn here;
//! everything else in an answer goes to the renderer as it did before.

use egui::Ui;
use egui_commonmark::CommonMarkCache;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// The room a cell keeps above and below its words.
///
/// A line between two rows is drawn halfway across the gap the table leaves between them
/// (`item_spacing.y`, three points), so without this room the line sits a point and a half
/// under the words of one row and over the words of the next — close enough to read as a
/// stroke through the text rather than a boundary under it.
const CELL_PAD: f32 = 2.0;

/// The narrowest a column may be drawn when nothing else fits: a cell of two words still has to
/// be read as a cell.
const NARROWEST_CELL: f32 = 24.0;

/// The room a column keeps beyond its longest word: a layout weighs the edge of a glyph against
/// the room it was given, so a word exactly as wide as its column is a coin toss.
const WORD_ROOM: f32 = 1.0;

/// Draws the Markdown of an agent's answer, under an id of its own.
///
/// The agent's own lines are kept: an answer of labelled lines, or a listing it lined up, is what a person
/// asked for when they asked for `/status` or `/help`.
pub fn answer(ui: &mut Ui, cache: &mut CommonMarkCache, id: egui::Id, text: &str) {
    parts(ui, cache, id, text, true);
}

/// Draws the Markdown of a file, as it was written.
///
/// A file's line breaks are Markdown's own, not a listing of an agent's, and a preview that turned every
/// soft break into a line of its own would be showing a document other than the one in the editor.
pub fn written(ui: &mut Ui, cache: &mut CommonMarkCache, id: egui::Id, text: &str) {
    parts(ui, cache, id, text, false);
}

/// Draws one piece after another, the tables apart from the rest.
fn parts(ui: &mut Ui, cache: &mut CommonMarkCache, id: egui::Id, text: &str, keep_lines: bool) {
    for (index, part) in split(text).into_iter().enumerate() {
        ui.push_id((id, index), |ui| match part {
            Part::Markdown(markdown) => {
                if keep_lines {
                    draw_markdown(ui, cache, &markdown);
                } else {
                    render(ui, cache, &markdown);
                }
            }
            Part::Table(table) => draw_table(ui, cache, &table),
        });
    }
}

/// One block of an answer: a listing the agent aligned, or prose written as Markdown.
#[derive(Debug)]
enum Block {
    /// Lines the agent laid out itself, spaces and all.
    Listing(String),
    /// Everything else, which the renderer reads as Markdown.
    Written(String),
}

/// Draws the Markdown of an answer, block by block.
///
/// Two things the renderer would otherwise take away from an agent's own answer. A single newline is a
/// *soft* break in Markdown, and the renderer draws it as a space: an answer of labelled lines — `/status`,
/// which is what a person asks for to see one — collapses into a paragraph of noise. And a listing lined up
/// by spaces loses its columns the same way, so `/help` stops being a list of commands and becomes a
/// sentence. Prose is untouched: a paragraph is written as one line, and blank lines still separate them.
fn draw_markdown(ui: &mut Ui, cache: &mut CommonMarkCache, markdown: &str) {
    for block in blocks(markdown) {
        match block {
            Block::Listing(text) => listing(ui, &text),
            Block::Written(text) => render(ui, cache, &kept_lines(&text)),
        }
    }
}

/// An agent's own lines, kept as lines.
///
/// In Markdown a line ending in two spaces is a *hard* break, and that is the only way to say to the
/// renderer what the agent already said on the wire. Fenced code keeps its own lines and is left alone.
fn kept_lines(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut fence: Option<char> = None;
    let lines: Vec<&str> = text.split('\n').collect();
    for (index, line) in lines.iter().enumerate() {
        kept.push_str(line);
        if index + 1 >= lines.len() {
            break;
        }
        let trimmed = line.trim_start();
        if let Some(mark) = fence {
            if trimmed.starts_with(&mark.to_string().repeat(3)) {
                fence = None;
            }
        } else if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(if trimmed.starts_with("```") { '`' } else { '~' });
        }
        let next = lines[index + 1];
        let holds = fence.is_none()
            && !line.trim().is_empty()
            && !next.trim().is_empty()
            && !trimmed.starts_with('|');
        if holds {
            // Two spaces, and only then the newline: that is how a hard break is written, and a hard break
            // is the only thing the renderer draws as a line of its own.
            kept.push_str("  ");
        }
        kept.push('\n');
    }
    kept
}

/// The blocks of an answer: consecutive lines, blank lines apart, fenced code kept whole.
fn blocks(text: &str) -> Vec<Block> {
    let mut made: Vec<Block> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut fence: Option<char> = None;
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = match fence {
                Some(_) => None,
                None => Some(if trimmed.starts_with("```") { '`' } else { '~' }),
            };
        }
        if fence.is_none() && line.trim().is_empty() {
            if !current.is_empty() {
                made.push(classify(&current));
                current.clear();
            }
            continue;
        }
        current.push(line);
    }
    if !current.is_empty() {
        made.push(classify(&current));
    }
    made
}

/// Whether a block is a listing the agent laid out, or prose to be read as Markdown.
fn classify(lines: &[&str]) -> Block {
    let written = lines.join("\n");
    let rows: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let lined_up = rows.len() >= 2
        && rows.iter().all(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with('/') || trimmed.starts_with('\u{2022}')
        });
    // Columns held by spaces: what `/help` is written with, and what Markdown would fold away.
    let columns = rows.len() >= 2
        && rows
            .iter()
            .filter(|line| holds_columns(line))
            .count()
            .saturating_mul(2)
            >= rows.len();
    let carry_markup = written.contains('*') || written.contains('`') || written.contains('#');
    if (lined_up || columns) && !carry_markup {
        return Block::Listing(written);
    }
    Block::Written(written)
}

/// Whether a line keeps two things apart by two spaces, the way a column does.
fn holds_columns(line: &str) -> bool {
    let trimmed = line.trim_end();
    if !trimmed.starts_with(' ') && !trimmed.starts_with('\t') && !line.contains("  ") {
        return false;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    // A gap wider than one space between two words: a column, not a sentence.
    line.split_whitespace()
        .collect::<Vec<_>>()
        .windows(2)
        .any(|pair| {
            let at = line.find(pair[1]).unwrap_or(0);
            line[..at].ends_with("  ") || line[..at].ends_with('\t')
        })
}

/// Draws a listing as it was written: one line each, columns where the agent put them.
fn listing(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).monospace());
}

/// One piece of an answer: Markdown for the renderer, or a table drawn here.
enum Part {
    Markdown(String),
    Table(Table),
}

/// A table as it was written, each cell in its own Markdown.
struct Table {
    rows: Vec<Vec<String>>,
    /// Whether the first row came from the table's heading.
    heading: bool,
}

/// Cuts an answer into the pieces it is made of, the tables apart from the rest.
fn split(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut plain_from = 0;
    let mut table: Option<Table> = None;
    let mut row: Vec<String> = Vec::new();
    let mut cell: Option<(usize, usize)> = None;

    for (event, span) in Parser::new_ext(text, options()).into_offset_iter() {
        // A cell is its own source, from where it starts to the end of the last thing written
        // in it, bars left out: the cell's Markdown is drawn as it was written.
        if let Some((start, end)) = cell
            && !matches!(
                event,
                Event::Start(Tag::TableCell) | Event::End(TagEnd::TableCell)
            )
        {
            cell = Some((start, end.max(span.end)));
        }
        match event {
            Event::Start(Tag::Table(_)) => {
                keep_markdown(&mut parts, text, plain_from, span.start);
                row.clear();
                cell = None;
                table = Some(Table {
                    rows: Vec::new(),
                    heading: false,
                });
            }
            Event::Start(Tag::TableHead) => row.clear(),
            Event::End(TagEnd::TableHead) => {
                if let Some(made) = &mut table {
                    made.heading = true;
                    made.rows.push(std::mem::take(&mut row));
                }
            }
            Event::Start(Tag::TableRow) => row.clear(),
            Event::End(TagEnd::TableRow) => {
                if let Some(made) = &mut table {
                    made.rows.push(std::mem::take(&mut row));
                }
            }
            Event::Start(Tag::TableCell) => cell = Some((span.start, span.start)),
            Event::End(TagEnd::TableCell) => {
                if let Some((start, end)) = cell.take() {
                    let written = text.get(start..end).unwrap_or_default();
                    row.push(written.trim().to_owned());
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(made) = table.take() {
                    parts.push(Part::Table(made));
                }
                plain_from = span.end;
            }
            _ => {}
        }
    }
    keep_markdown(&mut parts, text, plain_from, text.len());
    parts
}

/// Keeps the Markdown between two tables, if there is any of it.
fn keep_markdown(parts: &mut Vec<Part>, text: &str, from: usize, to: usize) {
    if let Some(markdown) = text.get(from..to)
        && !markdown.trim().is_empty()
    {
        parts.push(Part::Markdown(markdown.to_owned()));
    }
}

/// The same options the renderer reads the rest of an answer with.
fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST
}

fn render(ui: &mut Ui, cache: &mut CommonMarkCache, markdown: &str) {
    egui_commonmark::CommonMarkViewer::new().show(ui, cache, markdown);
}

/// Draws a table: the columns a share of their own, a band on every other row, and lines
/// between the columns and the rows.
///
/// The columns are laid out here rather than by `egui::Grid`, and the reason is measured: a
/// grid measures a cell in the room that cell had *last* frame, and in the first frame that
/// room is `min_cell_size` — forty odd points wide. A cell with a sentence in it is therefore
/// measured forty points wide, wrapped into a pillar one word per line (a row 255 points tall,
/// measured), and the column keeps the narrow width it was born with.
///
/// So the room a column wants is measured from the words of its cells (`column_widths`) and not
/// remembered from the frame before: what a cell took is only ever as wide as the room it was
/// given, so a column that has wrapped can never say that it wants more.
fn draw_table(ui: &mut Ui, cache: &mut CommonMarkCache, table: &Table) {
    let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let mut drawn_slots: Vec<egui::layers::ShapeIdx> = Vec::new();
    let mut drawn_cells: Vec<Vec<egui::Rect>> = Vec::new();
    let frame = egui::Frame::group(ui.style()).show(ui, |ui| {
        let gap = ui.spacing().item_spacing.x;
        let widths = column_widths(ui, table, columns, gap);

        // A place for each band is taken before the words are drawn, so the bands stay behind
        // the text — a band of every other row, the heading counted.
        let slots: Vec<egui::layers::ShapeIdx> = (0..table.rows.len() / 2)
            .map(|_| ui.painter().add(egui::Shape::Noop))
            .collect();

        let mut rows: Vec<Vec<egui::Rect>> = Vec::new();
        for (index, row) in table.rows.iter().enumerate() {
            let mut line: Vec<egui::Rect> = Vec::new();
            ui.horizontal_top(|ui| {
                for (column, width) in widths.iter().enumerate().take(columns) {
                    let cell = row.get(column).map(String::as_str).unwrap_or_default();
                    let width = *width;
                    let drawn = ui.allocate_ui_with_layout(
                        egui::vec2(width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.push_id((index, column), |ui| {
                                // The words stand clear of the line above and the line below
                                // them: the cell is taller than its words by this much at each
                                // end, and the rows keep their distance from each other.
                                ui.add_space(CELL_PAD);
                                if cell.trim().is_empty() {
                                    ui.add_space(ui.text_style_height(&egui::TextStyle::Body));
                                } else if table.heading && index == 0 && plain(cell) {
                                    // A heading takes the room its words need and no more.
                                    bold_label(ui, cell, false);
                                } else {
                                    render(ui, cache, cell);
                                }
                                ui.add_space(CELL_PAD);
                            });
                        },
                    );
                    // What the cell did not use is left as room, so the columns of one row
                    // line up with the columns of the next.
                    if column + 1 < columns {
                        let used = drawn.response.rect.width().min(width);
                        let left = ui.available_width();
                        ui.add_space((width - used).min(left));
                    }
                    // Whatever a cell holds leaves a gap of its own after it — the space
                    // between two items of a ui (`item_spacing.y`, three points), left behind
                    // by the renderer, by a heading drawn as a label, by the room of an empty
                    // cell. Left in, the cell is taller than its words by that much at the
                    // bottom only, the room under the words of a row comes out half again the
                    // room above them, and the line between two rows sits low in its gap. The
                    // cell ends with its words and its own room at each end.
                    let rect = drawn.response.rect;
                    let tail = ui.spacing().item_spacing.y;
                    line.push(egui::Rect::from_min_max(
                        rect.min,
                        egui::pos2(rect.max.x, rect.max.y - tail),
                    ));
                }
            });
            rows.push(line);
        }
        drawn_slots = slots;
        drawn_cells = rows;
    });
    // The bands and the lines are drawn to the table's own frame, which is only known once
    // it has been drawn: a line that stops short of it leaves a gap on either side of every
    // row, and so does a band.
    bands_and_lines(ui, frame.response.rect, &drawn_slots, &drawn_cells);
}

/// How wide each column is to be drawn: the room its words want, and never less than the room
/// its longest word needs.
///
/// Every cell is measured — the room its longest word needs and the room all of its words would
/// take on one line — and a column takes the wider of the two, but no more than half the table,
/// so that one cell of a paragraph does not push the other columns into a corner. A word wider
/// than the column it stands in is broken at an arbitrary character: epaint falls back from a
/// word boundary to a dash, to punctuation and then to any character at all, so the letters of
/// one word stand on two lines with no hyphen between them. That is why the longest word of a
/// column is the least that column may be given.
///
/// When the columns together want more than the table has, each is first given its longest word
/// and what is left over is shared out as each column wants it. Only when one longest word per
/// column does not fit either is the room shared out as the columns want it, and a word is
/// broken as the last resort.
fn column_widths(ui: &Ui, table: &Table, columns: usize, gap: f32) -> Vec<f32> {
    let usable = (ui.available_width() - gap * columns.saturating_sub(1) as f32).max(1.0);
    let mut word = vec![0.0f32; columns];
    let mut want = vec![0.0f32; columns];
    for row in &table.rows {
        for (column, cell) in row.iter().enumerate().take(columns) {
            let (longest, whole) = cell_measures(ui, cell);
            word[column] = word[column].max(longest);
            want[column] = want[column].max(whole);
        }
    }
    for column in 0..columns {
        let ceiling = (usable * 0.5).max(word[column]);
        want[column] = want[column].clamp(word[column], ceiling);
    }
    let total: f32 = want.iter().sum();
    if total <= usable {
        return want;
    }
    let least: f32 = word.iter().sum();
    if least < usable {
        // Every word still fits: what is left over goes as each column wants it.
        let left = usable - least;
        let extra: f32 = want.iter().zip(&word).map(|(w, f)| (w - f).max(0.0)).sum();
        if extra <= 0.0 {
            return word;
        }
        return want
            .iter()
            .zip(&word)
            .map(|(w, f)| f + (w - f).max(0.0) / extra * left)
            .collect();
    }
    // Even one word per column does not fit: the room is shared out as the columns want it, and
    // a word still wider than its column is broken — there is nothing left to give it, and a
    // table wider than the panel is worse than a word cut in two.
    want.iter()
        .map(|width| (width / total * usable).max(NARROWEST_CELL))
        .collect()
}

/// The room a cell asks for: the room its longest word needs, and the room all of its words
/// would take on one line.
///
/// The words are measured in the faces the renderer will set them in — a code span is monospace,
/// which is wider than the body face — so a column laid out from this is never narrower than the
/// widest thing that has to fit in it. A measurement is kept, keyed by the cell and the size of
/// the face: the answer stands until the font changes, and a table is drawn every frame.
fn cell_measures(ui: &Ui, cell: &str) -> (f32, f32) {
    let body = egui::TextStyle::Body.resolve(ui.style());
    let words = words_of(cell);
    let id = egui::Id::unique("andy-ide-table-cell")
        .with(body.size.to_bits())
        .with(cell.trim());
    if let Some(kept) = ui.ctx().data(|data| data.get_temp::<(f32, f32)>(id)) {
        return kept;
    }
    let faces: Vec<egui::FontId> = if cell.contains('`') {
        vec![body.clone(), egui::TextStyle::Monospace.resolve(ui.style())]
    } else {
        vec![body.clone()]
    };
    let colour = ui.visuals().text_color();
    let mut longest = 0.0f32;
    let mut whole = 0.0f32;
    for face in &faces {
        whole = whole.max(room_of(ui, &words, face, colour));
        for word in words.split_whitespace() {
            longest = longest.max(room_of(ui, word, face, colour));
        }
    }
    if whole <= 0.0 {
        // The fonts are not in hand yet: nothing worth keeping, and the next frame asks again.
        return (0.0, 0.0);
    }
    let longest = if longest > 0.0 {
        longest + WORD_ROOM
    } else {
        0.0
    };
    ui.ctx()
        .data_mut(|data| data.insert_temp(id, (longest, whole)));
    (longest, whole)
}

/// The room a line of words takes when it is not wrapped at all.
fn room_of(ui: &Ui, text: &str, font: &egui::FontId, colour: egui::Color32) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font.clone(), colour)
        .size()
        .x
}

/// The words of a cell as the renderer will set them, its Markdown taken off: the marks of
/// emphasis are not drawn, and a link shows its words rather than its address.
fn words_of(cell: &str) -> String {
    let mut words = String::new();
    for event in Parser::new_ext(cell, options()) {
        match event {
            Event::Text(text) | Event::Code(text) | Event::InlineMath(text) => {
                words.push_str(&text);
            }
            Event::SoftBreak | Event::HardBreak | Event::Html(_) | Event::InlineHtml(_) => {
                words.push(' ');
            }
            _ => {}
        }
    }
    let words = words.trim();
    if words.is_empty() {
        cell.trim().to_owned()
    } else {
        words.to_owned()
    }
}

/// The bands and the lines of a table, placed from what the cells actually took.
///
/// A column's edge is its widest cell and a row's is its tallest, and both a line and the edge
/// of a band sit halfway into the room the grid left between two neighbours — the room it left,
/// not the room `item_spacing` suggests. Counted from the spacing, the line under a row lands
/// inside the next row as soon as a cell wraps, and it is drawn there.
fn bands_and_lines(
    ui: &Ui,
    frame: egui::Rect,
    slots: &[egui::layers::ShapeIdx],
    cells: &[Vec<egui::Rect>],
) {
    if cells.is_empty() || cells.iter().all(Vec::is_empty) {
        return;
    }
    let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
    let row_top = |row: &[egui::Rect]| {
        row.iter()
            .map(|rect| rect.top())
            .fold(f32::INFINITY, f32::min)
    };
    let row_bottom = |row: &[egui::Rect]| {
        row.iter()
            .map(|rect| rect.bottom())
            .fold(f32::NEG_INFINITY, f32::max)
    };
    let column_left = |column: usize| {
        cells
            .iter()
            .filter_map(|row| row.get(column))
            .map(|rect| rect.left())
            .fold(f32::INFINITY, f32::min)
    };
    let column_right = |column: usize| {
        cells
            .iter()
            .filter_map(|row| row.get(column))
            .map(|rect| rect.right())
            .fold(f32::NEG_INFINITY, f32::max)
    };

    let top_of_rows = row_top(&cells[0]);
    let bottom_of_rows = row_bottom(&cells[cells.len() - 1]);
    if !top_of_rows.is_finite() || bottom_of_rows <= top_of_rows {
        return;
    }
    // A hair inside the frame, so that a line and the frame do not draw over each other.
    let left = frame.left() + 0.5;
    let right = frame.right() - 0.5;
    let top = frame.top() + 0.5;
    let bottom = frame.bottom() - 0.5;
    // Where one row ends and the next begins, and where the table begins and ends.
    let mut edge: Vec<f32> = Vec::with_capacity(cells.len() + 1);
    edge.push(top_of_rows);
    for index in 0..cells.len().saturating_sub(1) {
        edge.push((row_bottom(&cells[index]) + row_top(&cells[index + 1])) * 0.5);
    }
    edge.push(bottom_of_rows);

    // A band on every other row, from one edge to the next: the same edges the lines are
    // drawn on, so a band never reaches past the line into the words of the row below it —
    // except at the foot of the table, where there is no line but the frame itself. A frame
    // keeps a margin of its own around the rows, so a band of the last row that stopped at
    // the last cell left a strip of bare background between itself and the frame.
    for (slot, index) in slots.iter().zip((1..cells.len()).step_by(2)) {
        let to = if index + 1 == cells.len() {
            bottom
        } else {
            edge[index + 1]
        };
        ui.painter().set(
            *slot,
            egui::Shape::rect_filled(
                egui::Rect::from_min_max(egui::pos2(left, edge[index]), egui::pos2(right, to)),
                0.0,
                ui.visuals().faint_bg_color,
            ),
        );
    }

    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    let painter = ui.painter();
    for column in 0..columns.saturating_sub(1) {
        painter.vline(
            (column_right(column) + column_left(column + 1)) * 0.5,
            top..=bottom,
            stroke,
        );
    }
    for y in edge.iter().take(edge.len().saturating_sub(1)).skip(1) {
        painter.hline(left..=right, *y, stroke);
    }
}

/// Draws one line of words in bold — the words twice, a hair apart, as this window has no
/// bold face to set them in.
///
/// `fill` says whether the line takes the room it is offered or only the room its words need.
/// A block of its own fills the panel; a cell of a table must not, or a column of two short
/// words comes out as wide as the widest column of the table.
pub(super) fn bold_label(ui: &mut Ui, text: &str, fill: bool) {
    let colour = ui.visuals().strong_text_color();
    bold_label_in(ui, text, fill, colour);
}

/// The same line of bold words, in a colour of the caller's choosing: the words of a person are
/// not the window's own text, and the colour is how the block says so.
pub(super) fn bold_label_in(ui: &mut Ui, text: &str, fill: bool, colour: egui::Color32) {
    /// How far the second pass is shifted: enough to thicken, not enough to smear.
    const THICKEN: f32 = 0.6;

    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout(text.to_owned(), font, colour, ui.available_width());
    let wanted = galley.size();
    // A `Label` is the only thing egui's own text selection can read: the words a person typed
    // themselves were painted by hand, so a drag over their own request picked nothing out and
    // `Ctrl+C` copied whatever was left in the selection. The label draws the words once; the second
    // pass below thickens them, and being paint it takes no part in the selection.
    let label = egui::Label::new(galley.clone()).selectable(true);
    let response = if fill {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), wanted.y),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| ui.add(label),
        )
        .inner
    } else {
        ui.add(label)
    };
    ui.painter().galley(
        response.rect.left_top() + egui::vec2(THICKEN, 0.0),
        galley,
        colour,
    );
}

/// Whether a cell is plain words: a heading is set in bold, which the renderer cannot draw,
/// and a cell carrying Markdown of its own is drawn by the renderer as it was written.
fn plain(cell: &str) -> bool {
    !cell.contains(['*', '`', '_', '[', ']', '\\'])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the agent sends for `/status`: a labelled line each, bold, single newlines.
    const STATUS: &str = "\u{1F4CA} **Hermes Gateway Status**\n\n**Session ID:** `local-abc`\n**Created:** 2026-11-01 07:47\n**Model:** `deepseek/deepseek-v4.1-flash` (nous)\n**Context:** 0 / 1,048,576 (0%)\n\n**Connected Platforms:** local, telegram";

    /// What it sends for `/help`: a table lined up by spaces, and no Markdown in sight.
    const HELP: &str = "Available commands:\n\n  /help        List available commands\n  /model       Show current model and provider, or switch models\n  /status      Show session, model, token, and context info\n\nOther Hermes commands run on the gateway.";

    #[test]
    fn the_labelled_lines_of_a_status_answer_are_kept() {
        let kept = kept_lines(STATUS);
        // No two labelled lines may be left joined: each one that has another line under it keeps its own.
        let lines: Vec<&str> = STATUS.split('\n').collect();
        for (index, line) in lines.iter().enumerate() {
            let Some(next) = lines.get(index + 1) else {
                continue;
            };
            if line.trim().is_empty() || next.trim().is_empty() {
                continue;
            }
            assert!(
                kept.contains(&format!("{line}  \n{next}")),
                "{line:?} was folded into the line under it: {kept:?}"
            );
        }
        // And the answer's own Markdown is left as it was written.
        assert!(kept.contains("**Session ID:** `local-abc`"));
        assert!(
            kept.contains("\n\n"),
            "a blank line is a paragraph, not a break"
        );
    }

    #[test]
    fn a_listing_lined_up_by_spaces_is_drawn_as_it_was_written() {
        let made = blocks(HELP);
        let listing = made
            .iter()
            .find_map(|block| match block {
                Block::Listing(text) => Some(text.clone()),
                Block::Written(_) => None,
            })
            .expect("the commands were not read as a listing");
        assert!(
            listing.contains("  /help        List available commands"),
            "the columns were folded away: {listing:?}"
        );
        assert!(
            !listing.contains("  \n"),
            "a listing is drawn as it was written, not as Markdown: {listing:?}"
        );
    }

    #[test]
    fn prose_is_left_to_the_renderer() {
        let made = blocks("A paragraph, written as one line.\n\n- one\n- another");
        assert!(
            made.iter().all(|block| matches!(block, Block::Written(_))),
            "prose was taken for a listing: {made:?}"
        );
    }

    #[test]
    fn a_fenced_block_keeps_its_own_lines_and_its_blanks() {
        let text = "Before.\n\n```\nfn one() {}\n\nfn two() {}\n```\n\nAfter.";
        let made = blocks(text);
        assert_eq!(made.len(), 3, "a fence was cut in half: {made:?}");
        let fenced = made
            .iter()
            .find_map(|block| match block {
                Block::Written(text) if text.contains("fn one") => Some(text.clone()),
                _ => None,
            })
            .expect("the fenced block is not one block");
        assert!(
            !kept_lines(&fenced).contains("  \n"),
            "a code block was given hard breaks: {:?}",
            kept_lines(&fenced)
        );
    }
}
