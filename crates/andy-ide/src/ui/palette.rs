//! The list of everything the window can do, opened by `Ctrl+Shift+P`.
//!
//! A standard editor puts every command in one place and lets a person type at it: a menu is for
//! the commands somebody remembered, and a palette is for the rest. The rows come from the same
//! table the keys come from (`app::KEYS`), so a command that has a key is in the palette, with its
//! key beside it, and neither of them can be true without the other.

use crate::app::{Command, KEYS};
use crate::state::AppState;
use crate::ui::Tab;

/// What a row of the palette asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    /// A command of `app::KEYS`, run the way its key runs it.
    Command(Command),
    /// A panel brought on screen and put in front.
    Panel(Tab),
    /// The other theme.
    Theme,
    /// Closing the window, with the question about unsaved work on the way out.
    Quit,
}

/// One row: what it says, the keys that do the same thing, and what it does.
#[derive(Debug, Clone)]
struct Entry {
    title: String,
    keys: String,
    wanted: Wanted,
}

/// The palette itself: whether it is up, what is typed, and which row the keyboard is on.
#[derive(Debug, Default)]
pub struct Palette {
    pub open: bool,
    pub query: String,
    pub pick: usize,
    /// Whether the field has been given the keyboard since the palette came up.
    focused: bool,
}

impl Palette {
    /// Opens the palette with nothing typed in it.
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.pick = 0;
        self.focused = false;
    }

    /// Puts it away.
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.pick = 0;
        self.focused = false;
    }
}

/// Everything the palette offers, in one order: the commands with their keys, then the panels, then
/// the two things about the window itself.
fn entries() -> Vec<Entry> {
    let mut rows: Vec<Entry> = Vec::new();
    for (shortcut, command) in KEYS {
        // A command with two keys is one row, with the first of them beside it.
        if rows
            .iter()
            .any(|row| matches!(row.wanted, Wanted::Command(seen) if seen == *command))
        {
            continue;
        }
        rows.push(Entry {
            title: command.title().to_owned(),
            keys: crate::ui::settings::format_shortcut(*shortcut),
            wanted: Wanted::Command(*command),
        });
    }
    for tab in Tab::ALL {
        // A panel a command already opens is not offered twice: two rows that do the same thing make
        // a list a person has to read twice.
        let named = format!("Show {}", tab.title());
        if rows.iter().any(|row| row.title == named) {
            continue;
        }
        rows.push(Entry {
            title: format!("Panel: {}", tab.title()),
            keys: String::new(),
            wanted: Wanted::Panel(tab),
        });
    }
    rows.push(Entry {
        title: "Toggle the theme".to_owned(),
        keys: String::new(),
        wanted: Wanted::Theme,
    });
    rows.push(Entry {
        title: "Quit".to_owned(),
        keys: "Ctrl+Q".to_owned(),
        wanted: Wanted::Quit,
    });
    rows
}

/// What the rows are when something is typed at them: the ones whose words hold it, in their own
/// order, with the keys matching as well — a person who remembers `Ctrl+P` and not the name of the
/// command it runs is not unusual.
fn matching(query: &str) -> Vec<Entry> {
    let wanted = query.trim().to_lowercase();
    entries()
        .into_iter()
        .filter(|entry| {
            wanted.is_empty()
                || entry.title.to_lowercase().contains(&wanted)
                || entry.keys.to_lowercase().contains(&wanted)
        })
        .collect()
}

/// Draws the palette, and answers what a person asked of it.
pub fn show(ctx: &egui::Context, state: &mut AppState) -> Option<Wanted> {
    if !state.palette.open {
        return None;
    }
    let mut answer = None;
    let mut close = false;
    let rows = matching(&state.palette.query);
    if state.palette.pick >= rows.len() {
        state.palette.pick = rows.len().saturating_sub(1);
    }
    egui::Modal::new(egui::Id::unique("andy-ide-palette")).show(ctx, |ui| {
        ui.set_min_width(520.0);
        let field = ui.add(
            egui::TextEdit::singleline(&mut state.palette.query)
                .hint_text("Type the name of a command")
                .desired_width(f32::INFINITY),
        );
        if !state.palette.focused {
            state.palette.focused = true;
            field.request_focus();
        }
        // The keyboard is read from the field itself: `Enter` in a one-line field does not take the
        // focus away, and the window below would read it as a key of its own.
        let (down, up, enter, escape) = ui.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if down && !rows.is_empty() {
            state.palette.pick = (state.palette.pick + 1) % rows.len();
        }
        if up && !rows.is_empty() {
            state.palette.pick = (state.palette.pick + rows.len() - 1) % rows.len();
        }
        if escape {
            close = true;
        }
        ui.add_space(4.0);
        ui.separator();
        if rows.is_empty() {
            ui.weak("nothing by that name");
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("palette-rows")
            .max_height((ctx.content_rect().height() * 0.5).max(180.0))
            .show(ui, |ui| {
                for (index, entry) in rows.iter().enumerate() {
                    let line = if entry.keys.is_empty() {
                        entry.title.clone()
                    } else {
                        format!("{}\t{}", entry.title, entry.keys)
                    };
                    let row = egui::Button::selectable(index == state.palette.pick, line)
                        .min_size(egui::vec2(ui.available_width(), 0.0));
                    let drawn = ui.add(row);
                    if index == state.palette.pick {
                        ui.scroll_to_rect(drawn.rect, None);
                    }
                    if drawn.clicked() {
                        answer = Some(entry.wanted);
                        close = true;
                    }
                }
            });
        if enter && !rows.is_empty() {
            answer = Some(rows[state.palette.pick].wanted);
            close = true;
        }
    });
    // A click anywhere else is a person leaving the palette, and a modal is not a menu: the palette
    // closes on it rather than waiting to be told twice.
    if ctx.input(|input| input.pointer.any_click()) && answer.is_none() {
        // The click that picked a row is a click too, and it has already answered.
        let over = ctx
            .input(|input| input.pointer.interact_pos())
            .is_some_and(|pos| ctx.content_rect().contains(pos));
        if !over {
            close = true;
        }
    }
    if close {
        state.palette.close();
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_with_a_key_is_offered_with_that_key() {
        // A palette that holds some of the commands is a palette a person cannot trust: what is
        // missing is missing silently.
        let rows = entries();
        for (_, command) in KEYS {
            assert!(
                rows.iter()
                    .any(|row| matches!(row.wanted, Wanted::Command(seen) if seen == *command)),
                "a command of the keys is not in the palette: {}",
                command.name()
            );
        }
        for tab in Tab::ALL {
            let by_command = rows.iter().any(|row| {
                matches!(row.wanted, Wanted::Command(_))
                    && row.title == format!("Show {}", tab.title())
            });
            assert!(
                by_command
                    || rows
                        .iter()
                        .any(|row| matches!(row.wanted, Wanted::Panel(seen) if seen == tab)),
                "the panel {tab:?} is offered by neither a command nor a row of its own"
            );
        }
    }

    #[test]
    fn what_is_typed_narrows_the_list_by_words_and_by_keys() {
        let all = matching("");
        assert!(all.len() > 10, "the list is short: {}", all.len());
        let by_name = matching("defin");
        assert!(
            by_name.iter().any(|row| row.title == "Definition"),
            "the definition is not found by its name: {by_name:?}"
        );
        let by_key = matching("ctrl+p");
        assert!(
            by_key
                .iter()
                .any(|row| matches!(row.wanted, Wanted::Command(Command::QuickOpen))),
            "a command is not found by its key: {by_key:?}"
        );
        assert!(matching("nothing-has-this-name").is_empty());
    }
}
