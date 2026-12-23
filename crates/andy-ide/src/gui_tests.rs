//! Driving the real window in-process.
//!
//! There is no display in the sandbox, and a screenshot would not help anyway:
//! the check has to read the window as a tree of labelled widgets, click them and
//! type into them, then look at what the application did. `egui_kittest` runs the
//! real [`App`] with the real panels, the real dock layout and the real input
//! handling, so a broken frame, a panicking layout or a lost click shows up here.

use std::path::{Path, PathBuf};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use crate::agent::Line;
use crate::app::App;
use crate::lsp::DiagnosticLine;
use crate::state::Prompt;
use crate::ui::Tab;

/// A window with a project in it.
struct Gui {
    harness: Harness<'static, App>,
    _project: tempfile::TempDir,
    _config: Option<tempfile::TempDir>,
}

/// Builds the real window on a project and a configuration directory.
///
/// A frame a quarter of a second long (the harness default) would put two clicks
/// 250 ms apart, outside egui's double-click window, so the clock here ticks at
/// How many frames a window may take to settle: the panel wakes itself whenever the agent speaks.
const SETTLING_STEPS: u64 = 16;

/// 60 frames a second like a real window.
fn window(
    project: &Path,
    config: &Path,
    files: &[(&str, &str)],
    open: Option<&str>,
) -> Harness<'static, App> {
    for (name, text) in files {
        let path = project.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    let mut app = App::with_config_dir(config.to_path_buf(), Some(project.to_path_buf()), None);
    if let Some(name) = open {
        app.state.open_file(Path::new(name));
    }

    let mut harness = Harness::builder()
        .with_step_dt(1.0 / 60.0)
        // The panel asks for frames of its own while the agent is talking to it (`agent::Waker`), so a
        // window with a conversation in it needs more steps to settle than the harness grants by itself.
        .with_max_steps(SETTLING_STEPS)
        .build_ui_state(|ui, app: &mut App| app.draw(ui), app);
    harness.set_size(egui::vec2(1200.0, 800.0));
    harness.run();
    harness
}

impl Gui {
    fn new(files: &[(&str, &str)], open: Option<&str>) -> Self {
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let harness = window(project.path(), config.path(), files, open);
        Self {
            harness,
            _project: project,
            _config: Some(config),
        }
    }

    /// A window on a configuration directory that an earlier window wrote: what
    /// the next launch of the editor sees.
    fn reopened(config: &Path, files: &[(&str, &str)], open: Option<&str>) -> Self {
        let project = tempfile::tempdir().unwrap();
        let harness = window(project.path(), config, files, open);
        Self {
            harness,
            _project: project,
            _config: None,
        }
    }

    /// Runs frames until the window settles.
    fn settle(&mut self) {
        self.harness.run();
    }

    fn app(&self) -> &App {
        self.harness.state()
    }

    fn app_mut(&mut self) -> &mut App {
        self.harness.state_mut()
    }

    /// The label of the tab that is open, if any.
    fn active_tab(&self) -> Option<PathBuf> {
        let state = &self.app().state;
        let index = state.tabs.active()?;
        Some(state.tabs.items().get(index)?.path.clone())
    }
}

#[test]
fn a_hand_that_goes_past_an_answer_copies_no_row_of_the_panels_own() {
    // A drag a line further than the words it meant took the panel's own rows with it — the note a
    // stopped answer leaves, a tool's receipt, a service row — and a copied answer ended in a line
    // nobody selected. What a hand may pick out is the conversation's words: the person's and the
    // agent's.
    let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
    gui.settle();
    gui.app_mut()
        .state
        .agent
        .transcript
        .push(crate::agent::Line::Agent("ALPHA one two three".to_owned()));
    gui.app_mut()
        .state
        .agent
        .transcript
        .push(crate::agent::Line::Note(
            "answer stopped, and the command it was running".to_owned(),
        ));
    gui.harness
        .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
    gui.settle();

    let answer = gui
        .harness
        .query_by_label_contains("ALPHA one two three")
        .expect("the answer is not on screen")
        .rect();
    let note = gui
        .harness
        .query_by_label_contains("answer stopped")
        .expect("the note is not on screen")
        .rect();
    // From inside the answer, and down past it onto the row that follows.
    let from = egui::pos2(answer.left() + 10.0, answer.center().y);
    let to = egui::pos2(note.left() + 60.0, note.center().y);
    gui.harness.drag_at(from);
    gui.harness.event(egui::Event::PointerMoved(to));
    gui.settle();
    gui.harness.drop_at(to);

    let mut copied: Option<String> = None;
    for _ in 0..4 {
        gui.harness.step();
        let commands: Vec<String> = gui
            .harness
            .output()
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        if !commands.is_empty() {
            assert_eq!(
                commands.len(),
                1,
                "more than one copy came out of one hand: {commands:?}"
            );
            copied = commands.into_iter().next();
            break;
        }
    }
    let copied = copied.expect("nothing was copied at all");
    // The whole of what was copied has to be the answer's own words: a drag into the row after it
    // used to bring "answer sto" — a piece of a sentence nobody selected — along.
    assert!(
        "ALPHA one two three".contains(copied.trim_end()),
        "the copy is not part of the answer's words: {copied:?}"
    );
}

#[test]
fn a_person_can_pick_out_their_own_words_in_the_conversation() {
    // The request used to be painted by hand — a galley and two passes to thicken it — and egui's own
    // selection cannot read a picture: a drag over what a person typed picked nothing out, and `Ctrl+C`
    // copied whatever had been selected before.
    let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
    gui.settle();
    let asked = "say the whole sentence please";
    gui.app_mut()
        .state
        .agent
        .transcript
        .push(crate::agent::Line::You(asked.to_owned()));
    gui.harness
        .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
    gui.settle();

    let row = gui
        .harness
        .query_by_label(asked)
        .expect("the request is not on screen as its own words")
        .rect();
    // A drag over part of the line, and the button let go over it: the panel copies on the release.
    let start = egui::pos2(row.left() + 6.0, row.center().y);
    gui.harness.drag_at(start);
    gui.harness
        .event(egui::Event::PointerMoved(start + egui::vec2(60.0, 0.0)));
    gui.settle();
    gui.harness.drop_at(start + egui::vec2(60.0, 0.0));

    // The copy lives in the output of the frame that made it: the panel asks for a copy on the
    // release, egui takes the words up at the beginning of the next frame, and a frame after that has
    // already run over the command.
    let mut copied: Option<String> = None;
    for _ in 0..4 {
        gui.harness.step();
        let commands: Vec<String> = gui
            .harness
            .output()
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        if !commands.is_empty() {
            // `Event::Copy` is one event for the whole window: the editor answered it too, with the
            // line under its caret (`one` in the file open beside the conversation), and the last copy
            // is the one the clipboard keeps. One copy is the whole point of the claim.
            assert_eq!(
                commands.len(),
                1,
                "more than one copy came out of one hand: {commands:?}"
            );
            copied = commands.into_iter().next();
            break;
        }
    }
    let copied = copied.unwrap_or_else(|| {
        panic!(
            "nothing was copied out of the person's own words; the panel holds {:?}",
            gui.app().state.agent.transcript
        )
    });
    assert!(
        asked.contains(copied.trim()) && !copied.trim().is_empty(),
        "what was copied is not part of the words picked out: {copied:?}"
    );
}

/// Collects the clipboard text a few frames after a gesture asks for a copy.
fn copied_words(gui: &mut Gui) -> Option<String> {
    let mut copied = None;
    for _ in 0..4 {
        gui.harness.step();
        let commands: Vec<String> = gui
            .harness
            .output()
            .platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        if !commands.is_empty() {
            copied = commands.into_iter().next();
            break;
        }
    }
    copied
}

#[test]
fn a_selection_is_copied_when_the_button_is_released_outside_the_panel() {
    // The release may land anywhere: the selection was made in the conversation, and letting go is
    // the copy. A drag that ends outside the panel must not lose the words it picked out.
    let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
    gui.settle();
    gui.app_mut()
        .state
        .agent
        .transcript
        .push(Line::Agent("Hello world from the panel".to_owned()));
    gui.harness
        .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
    gui.settle();

    let words = gui
        .harness
        .query_by_label_contains("Hello world")
        .expect("the answer is not on screen")
        .rect();
    let from = egui::pos2(words.left() + 2.0, words.center().y);
    let inside = egui::pos2(words.left() + 40.0, words.center().y);
    gui.harness.event(egui::Event::PointerMoved(from));
    gui.harness.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    gui.harness.step();
    gui.harness.event(egui::Event::PointerMoved(inside));
    gui.harness.step();
    let outside = egui::pos2(4.0, words.center().y);
    gui.harness.event(egui::Event::PointerButton {
        pos: outside,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    gui.harness.step();

    let copied = copied_words(&mut gui).expect("nothing was copied on the release");
    assert!(
        "Hello world from the panel".contains(copied.trim()),
        "the copy is not part of the answer: {copied:?}"
    );
}

#[test]
fn a_word_picked_out_by_a_double_click_is_copied_on_the_release() {
    let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
    gui.settle();
    gui.app_mut()
        .state
        .agent
        .transcript
        .push(Line::Agent("Hello world from the panel".to_owned()));
    gui.harness
        .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
    gui.settle();

    let words = gui
        .harness
        .query_by_label_contains("Hello world")
        .expect("the answer is not on screen")
        .rect();
    let at = egui::pos2(words.left() + 20.0, words.center().y);
    for _ in 0..2 {
        gui.harness.event(egui::Event::PointerMoved(at));
        gui.harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
        gui.harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
    }

    let copied = copied_words(&mut gui).expect("nothing was copied after the double click");
    assert!(
        "Hello world from the panel".contains(copied.trim()) && !copied.trim().is_empty(),
        "the double-click copy is not part of the answer: {copied:?}"
    );
}

#[test]
fn a_selection_in_a_person_s_own_message_is_copied_when_the_button_comes_up() {
    let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
    gui.settle();
    let asked = "say the whole sentence please";
    gui.app_mut()
        .state
        .agent
        .transcript
        .push(Line::You(asked.to_owned()));
    gui.harness
        .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
    gui.settle();

    let row = gui
        .harness
        .query_by_label(asked)
        .expect("the request is not on screen")
        .rect();
    let from = egui::pos2(row.left() + 6.0, row.center().y);
    let to = egui::pos2(row.left() + 60.0, row.center().y);
    gui.harness.event(egui::Event::PointerMoved(from));
    gui.harness.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    gui.harness.step();
    gui.harness.event(egui::Event::PointerMoved(to));
    gui.harness.step();
    gui.harness.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    gui.harness.step();

    let copied = copied_words(&mut gui).expect("nothing was copied from the person's own words");
    assert!(
        asked.contains(copied.trim()) && !copied.trim().is_empty(),
        "what was copied is not part of the request: {copied:?}"
    );
}

#[test]
fn a_selection_in_a_code_block_is_copied_when_the_button_comes_up() {
    let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
    gui.settle();
    gui.app_mut()
        .state
        .agent
        .transcript
        .push(Line::Agent("```text\nfn hello() {}\n```".to_owned()));
    gui.harness
        .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
    gui.settle();

    let code = gui
        .harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text)
                if text.galley.job.text.contains("fn hello")
                    && !text.galley.job.text.contains("```") =>
            {
                Some(egui::Rect::from_min_size(text.pos, text.galley.size()))
            }
            _ => None,
        })
        .expect("the code block is not on screen");
    let from = egui::pos2(code.left() + 2.0, code.center().y);
    let to = egui::pos2(code.left() + 45.0, code.center().y);
    gui.harness.event(egui::Event::PointerMoved(from));
    gui.harness.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    gui.harness.step();
    gui.harness.event(egui::Event::PointerMoved(to));
    gui.harness.step();
    gui.harness.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    gui.harness.step();

    let copied = copied_words(&mut gui).expect("nothing was copied from the code block");
    assert!(
        "fn hello() {}".contains(copied.trim()) && !copied.trim().is_empty(),
        "what was copied is not part of the code block: {copied:?}"
    );
}

#[test]
fn the_board_of_tabs_stands_one_point_inside_the_band_of_menus() {
    // The band of menus takes the whole width of the window and the board of tabs sits one point inside
    // it: a wider margin reads as empty window around the panels, and four points did read that way.
    // The board is read where it is laid out (`app::draw` leaves its rectangle for the checks) because
    // the dock paints its own background and its rectangle is in no shape.
    let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
    gui.settle();

    let menus_fill = crate::ui::theme::menu_fill(gui.app().state.config.theme);
    let mut menus: Option<egui::Rect> = None;
    for clipped in &gui.harness.output().shapes {
        if let egui::Shape::Rect(shape) = &clipped.shape {
            // The band is long and thin; the board of tabs under it is the same colour in the dark
            // theme, and its height is what tells them apart.
            if shape.fill == menus_fill && shape.rect.width() > 300.0 && shape.rect.height() < 40.0
            {
                menus = Some(menus.map_or(shape.rect, |seen| seen.union(shape.rect)));
            }
        }
    }
    let menus = menus.expect("the band of menus was not painted");
    let board = gui
        .harness
        .ctx
        .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique("dock_start")))
        .expect("the board of tabs was not laid out");

    assert!(
        (board.left() - menus.left() - 1.0).abs() <= 0.51,
        "the board stands {:.1} points from the band of menus on the left",
        board.left() - menus.left()
    );
    assert!(
        (menus.right() - board.right() - 1.0).abs() <= 0.51,
        "the board stands {:.1} points from the band of menus on the right",
        menus.right() - board.right()
    );
}

#[test]
fn the_palette_opens_by_its_key_and_does_what_is_picked() {
    // `Ctrl+Shift+P` is the door a standard editor has, and what it offers is the window's own table
    // of commands: a palette that holds some of them is a palette a person learns not to trust.
    let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
    gui.harness.key_press_modifiers(
        egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        egui::Key::P,
    );
    gui.settle();
    assert!(
        gui.app().state.palette.open,
        "Ctrl+Shift+P did not open the palette"
    );
    assert!(
        painted_text(&gui, "Type the name of a command"),
        "the palette is open and says nothing"
    );

    // Typed at, it narrows; `Enter` does what the row in front says.
    gui.harness
        .event(egui::Event::Text("toggle preview".to_owned()));
    gui.settle();
    // The row says the command and its keys, so the whole line is what a person reads.
    assert!(
        gui.harness
            .query_by_label_contains("Toggle preview")
            .is_some(),
        "the command is not in the list by its name"
    );
    gui.harness.key_press(egui::Key::Enter);
    gui.settle();
    assert!(
        gui.app().state.preview_open,
        "the picked command did nothing"
    );
    assert!(
        !gui.app().state.palette.open,
        "the palette stayed open after a command was picked"
    );
}

#[test]
fn the_palette_says_so_when_nothing_by_that_name_exists() {
    let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
    gui.harness.key_press_modifiers(
        egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        egui::Key::P,
    );
    gui.settle();
    gui.harness
        .event(egui::Event::Text("nothing-has-this-name".to_owned()));
    gui.settle();
    assert!(
        painted_text(&gui, "nothing by that name"),
        "an empty list says nothing about being empty"
    );
    gui.harness.key_press(egui::Key::Enter);
    gui.settle();
    assert!(
        gui.app().state.palette.open,
        "a command that is not there closed the palette"
    );
    gui.harness.key_press(egui::Key::Escape);
    gui.settle();
    assert!(
        !gui.app().state.palette.open,
        "Escape does not put the palette away"
    );
}

#[test]
fn the_window_has_a_menu_a_project_tree_and_a_status_bar() {
    let gui = Gui::new(&[("a.rs", "fn a() {}\n"), ("notes.txt", "text\n")], None);

    // The menu bar: the order a desktop's editor has.
    for menu in ["File", "Edit", "View", "Go", "Terminal", "Panels", "Help"] {
        assert!(
            gui.harness.query_all_by_label(menu).next().is_some(),
            "no {menu} menu"
        );
    }

    // The project tree, read as labels.
    assert!(
        gui.harness.query_by_label("a.rs").is_some(),
        "a.rs is not in the tree"
    );
    assert!(
        gui.harness.query_by_label("notes.txt").is_some(),
        "notes.txt is not in the tree"
    );

    // The status bar says what is going on.
    assert!(
        gui.harness
            .query_by_label_contains("files indexed")
            .is_some(),
        "the index count is not in the status bar"
    );
}

#[test]
fn the_status_bar_says_what_is_being_waited_for_and_stops_when_the_server_answers() {
    // The warming belongs on the line, and off it the moment the server answers. Andy asked for exactly this:
    // a wait that shows itself while it lasts, and does not go on claiming itself after the hints work.
    let mut gui = Gui::new(&[("a.rs", "fn main() {}\n")], Some("a.rs"));
    let said = |gui: &mut Gui| {
        gui.harness
            .query_all_by_label_contains("rust-analyzer processing")
            .count()
    };

    gui.app_mut().state.lsp_status.clear();
    gui.settle();
    assert_eq!(
        said(&mut gui),
        0,
        "the panel claims a wait with none to wait for"
    );

    gui.app_mut().state.lsp_status = "rust-analyzer processing".to_string();
    gui.settle();
    assert!(
        said(&mut gui) >= 1,
        "the status bar did not say that a server is warming"
    );

    // The server's first answer: from here on nothing is being waited for, and the line says nothing.
    gui.app_mut()
        .state
        .apply_outcome(crate::lsp::Outcome::Ready);
    gui.settle();
    assert_eq!(
        said(&mut gui),
        0,
        "the status bar went on saying it was warming after the server had answered"
    );
}

#[test]
fn the_status_line_shows_what_the_agents_account_says_next_to_the_context() {
    // Andy asked for the `Top-up credits` figure of `/usage` on the agent status line, right of
    // `ctx ...`, following every request. ACP has no field for money, so the agent attaches its
    // account's own lines to the update that carries the context figure; this holds the line to what
    // it does with them.
    let mut gui = Gui::new(&[("a.rs", "fn main() {}\n")], Some("a.rs"));
    let path = gui
        .app_mut()
        .dock
        .find_tab(&crate::ui::Tab::Agent)
        .expect("the agent tab is in the layout");
    gui.app_mut().dock.set_active_tab(path).unwrap();
    gui.settle();

    let spots = |gui: &mut Gui, text: &str| gui.harness.query_all_by_label_contains(text).count();

    gui.app_mut().state.agent.took_account(None);
    gui.settle();
    assert_eq!(
        spots(&mut gui, "$14.06"),
        0,
        "a balance is shown that nobody reported"
    );

    gui.app_mut()
        .state
        .agent
        .took_account(Some(ide_agents::AccountUsage {
            provider: Some("nous".to_owned()),
            lines: vec![
                "\u{1f4c8} Nous credits".to_owned(),
                "Subscription credits: $0.00".to_owned(),
                "Top-up credits: $14.06".to_owned(),
                "Total usable: $14.06".to_owned(),
            ],
            stale: false,
        }));
    gui.settle();
    assert!(
        spots(&mut gui, "$14.06") >= 1,
        "the balance the agent reported is not on the status line"
    );

    // A later answer replaces it: an account moves, and a figure that cannot fall is not a balance.
    gui.app_mut()
        .state
        .agent
        .took_account(Some(ide_agents::AccountUsage {
            provider: Some("nous".to_owned()),
            lines: vec!["Top-up credits: $9.01".to_owned()],
            stale: false,
        }));
    gui.settle();
    assert_eq!(
        spots(&mut gui, "$14.06"),
        0,
        "the old balance is still on the line"
    );
    assert!(
        spots(&mut gui, "$9.01") >= 1,
        "the new balance is not on the line"
    );

    // An agent that speaks of the session and says nothing of an account is not an agent with no
    // money: the line says the account is unknown rather than nothing at all.
    gui.app_mut().state.agent.credits = None;
    gui.app_mut().state.agent.usage = Some(ide_agents::Usage {
        used: 42_000,
        window: Some(100_000),
        account: None,
    });
    gui.settle();
    assert!(
        spots(&mut gui, "$\u{2014}") >= 1,
        "the line says nothing about an account it could not read"
    );
}

#[test]
fn an_account_of_another_provider_is_not_the_balance_of_this_model() {
    // Andy works on one provider for days, and the agent keeps its own last accounting, whoever made
    // it: a turn on another provider can carry the numbers of the one that answered before. A figure
    // that is not the money of the model in front must not stand in its place — the line shows a dash
    // and keeps the block on hover, because nothing the agent said is thrown away.
    let mut gui = Gui::new(&[("a.rs", "fn main() {}\n")], Some("a.rs"));
    let path = gui
        .app_mut()
        .dock
        .find_tab(&crate::ui::Tab::Agent)
        .expect("the agent tab is in the layout");
    gui.app_mut().dock.set_active_tab(path).unwrap();
    gui.settle();

    let nous = || ide_agents::AccountUsage {
        // The agent named the block after the model in front; the block itself says otherwise.
        provider: Some("opencode-go".to_owned()),
        lines: vec![
            "\u{1f4c8} Nous credits".to_owned(),
            "Provider: nous".to_owned(),
            "Top-up credits: $3.56".to_owned(),
        ],
        stale: false,
    };
    let spots = |gui: &mut Gui, text: &str| gui.harness.query_all_by_label_contains(text).count();

    gui.app_mut().state.agent.current_model = Some("opencode-go:deepseek-v4.1-flash".to_owned());
    gui.app_mut().state.agent.took_account(Some(nous()));
    gui.settle();
    assert_eq!(
        spots(&mut gui, "$3.56"),
        0,
        "the balance of another provider is on the line of this model"
    );
    assert!(
        spots(&mut gui, "$\u{2014}") >= 1,
        "the line says nothing about an account that is not this model"
    );

    // The same block on the model whose provider it is: shown, as before.
    gui.app_mut().state.agent.current_model = Some("nous:deepseek/deepseek-v4.1-flash".to_owned());
    gui.settle();
    assert!(
        spots(&mut gui, "$3.56") >= 1,
        "the balance of this very provider is not shown"
    );
}

#[test]
fn a_subscription_that_reports_limits_puts_them_in_one_figure() {
    // A provider with no balance reports windows instead - OpenCode Go answers /zen/go/v1/usage with a
    // rolling, a weekly and a monthly one. The row holds all three in one figure, in the order the
    // provider sent them, and the whole block stays on hover, where the resets are.
    let mut gui = Gui::new(&[("a.rs", "fn main() {}\n")], Some("a.rs"));
    let path = gui
        .app_mut()
        .dock
        .find_tab(&crate::ui::Tab::Agent)
        .expect("the agent tab is in the layout");
    gui.app_mut().dock.set_active_tab(path).unwrap();
    gui.settle();

    let spots = |gui: &mut Gui, text: &str| gui.harness.query_all_by_label_contains(text).count();
    gui.app_mut().state.agent.current_model = Some("opencode-go:deepseek-v4.1-flash".to_owned());
    gui.app_mut()
        .state
        .agent
        .took_account(Some(ide_agents::AccountUsage {
            provider: Some("opencode-go".to_owned()),
            lines: vec![
                "\u{1f4c8} Account limits".to_owned(),
                "Provider: opencode-go".to_owned(),
                "Rolling window: 99% remaining (1% used) • resets in 3h 10m".to_owned(),
                "Weekly: 40% remaining (60% used) • resets in 5d 7h".to_owned(),
                "Monthly: 100% remaining (0% used) • resets in 28d 20h".to_owned(),
            ],
            stale: false,
        }));
    gui.settle();

    assert!(
        spots(&mut gui, "Limits: 99% (w:40% m:100%)") >= 1,
        "the windows the provider reported are not on the line"
    );
    assert_eq!(
        spots(&mut gui, "$\u{2014}"),
        0,
        "the line calls the account unknown while the provider reports limits"
    );
}

#[test]
fn limits_and_credits_are_shown_together_on_the_agent_status_line() {
    // A usage-window provider reports no colon-shaped limits and keeps the top-up balance on its
    // own line: the row shows the windows in one figure and the money beside them in brackets.
    let mut gui = Gui::new(&[("a.rs", "fn main() {}\n")], Some("a.rs"));
    let path = gui
        .app_mut()
        .dock
        .find_tab(&crate::ui::Tab::Agent)
        .expect("the agent tab is in the layout");
    gui.app_mut().dock.set_active_tab(path).unwrap();
    gui.settle();

    let spots = |gui: &mut Gui, text: &str| gui.harness.query_all_by_label_contains(text).count();
    gui.app_mut().state.agent.current_model = Some("nous:deepseek/deepseek-v4.1-flash".to_owned());
    gui.app_mut()
        .state
        .agent
        .took_account(Some(ide_agents::AccountUsage {
            provider: Some("nous".to_owned()),
            lines: vec![
                "Ultra".to_owned(),
                "Today  [|||||||   ]  24% used  ·  resets in 5h".to_owned(),
                "This week  [||||      ]  40% used  ·  resets in 5d".to_owned(),
                "Large models (monthly)  [|         ]  10% used  ·  resets in 20d".to_owned(),
                "Top-up credits: $7.75".to_owned(),
            ],
            stale: false,
        }));
    gui.settle();

    assert!(
        spots(&mut gui, "Limits: 76% (w:60% m:90%) ($7.75)") >= 1,
        "the limits and the credits are not one figure on the line"
    );
}

#[test]
fn the_real_nous_account_is_visible_in_the_status_line() {
    let mut gui = Gui::new(&[("a.rs", "fn main() {}\n")], Some("a.rs"));
    let path = gui
        .app_mut()
        .dock
        .find_tab(&crate::ui::Tab::Agent)
        .expect("tab");
    gui.app_mut().dock.set_active_tab(path).unwrap();
    gui.harness.set_size(egui::vec2(1065.0, 600.0));
    gui.settle();
    let spots = |gui: &mut Gui, text: &str| gui.harness.query_all_by_label_contains(text).count();
    gui.app_mut().state.agent.current_model =
        Some("nous:deepseek/deepseek-v4.1-flash-1214".to_owned());
    gui.app_mut().state.agent.models = vec![ide_agents::Model {
        id: "nous:deepseek/deepseek-v4.1-flash-1214".to_owned(),
        name: "Nous Portal · deepseek/deepseek-v4.1-flash-1214".to_owned(),
    }];
    gui.app_mut().state.agent.usage = Some(ide_agents::Usage {
        used: 399334,
        window: Some(1048576),
        account: None,
    });
    gui.app_mut()
        .state
        .agent
        .took_account(Some(ide_agents::AccountUsage {
            provider: Some("nous".to_owned()),
            lines: vec![
            "Nous credits".to_owned(),
            "Provider: nous".to_owned(),
            "Today       [||||||    ]  57% used  ·  resets in 18h".to_owned(),
            "This week   [||        ]  16% used  ·  resets in 6d 18h".to_owned(),
            "This month  [|         ]  14% used  ·  resets in 28d 13h".to_owned(),
            "Keep going on credits: off. Hermes waits for the reset (turn on in /billing topup)."
                .to_owned(),
            "Top-up credits: $2.44".to_owned(),
        ],
            stale: false,
        }));
    gui.settle();
    assert!(
        spots(&mut gui, "Limits: 43% (w:84% m:86%) ($2.44)") >= 1,
        "the limits and credits were dropped from the status line"
    );
}

#[test]
fn clicking_a_file_in_the_tree_opens_its_tab() {
    let mut gui = Gui::new(&[("a.rs", "fn a() {}\n"), ("notes.txt", "text\n")], None);
    assert_eq!(gui.app().state.tabs.len(), 0, "nothing is open yet");

    // The tree opens a file on a double click, as other IDEs do.
    gui.harness.get_by_label("notes.txt").click();
    gui.harness.get_by_label("notes.txt").click();
    gui.settle();

    assert_eq!(gui.app().state.tabs.len(), 1, "the click opened nothing");
    assert_eq!(
        gui.active_tab(),
        Some(PathBuf::from("notes.txt")),
        "the wrong file opened"
    );
    // The name is now in three places: the tree, the tab and the status bar.
    assert!(
        gui.harness.query_all_by_label_contains("notes.txt").count() >= 3,
        "the file is not named in the tab strip and the status bar"
    );
}

#[test]
fn ctrl_p_filters_files_and_enter_opens_the_pick() {
    let mut gui = Gui::new(
        &[("a.rs", "fn a() {}\n"), ("notes.txt", "text\n")],
        Some("a.rs"),
    );

    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::P);
    gui.settle();
    assert!(gui.app().state.quick_open.open, "Ctrl+P did not open it");

    // The list is filtered by what is typed.
    gui.harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .focus();
    gui.harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .type_text("notes");
    gui.settle();
    assert!(
        gui.harness
            .query_all_by_label_contains("notes.txt")
            .next()
            .is_some(),
        "the pick list does not offer notes.txt"
    );

    gui.harness.key_press(egui::Key::Enter);
    gui.settle();
    assert!(!gui.app().state.quick_open.open, "the picker stayed open");
    assert_eq!(
        gui.active_tab(),
        Some(PathBuf::from("notes.txt")),
        "Enter opened something else"
    );
}

#[test]
fn the_quit_prompt_appears_and_cancelling_it_keeps_the_window() {
    let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
    gui.app_mut().state.prompt = Some(Prompt::Quit);
    gui.settle();

    assert!(
        gui.harness.query_by_label_contains("not saved").is_some(),
        "the prompt is not on screen"
    );
    gui.harness.get_by_label("Cancel").click();
    gui.settle();

    assert_eq!(
        gui.app().state.prompt,
        None,
        "Cancel did not dismiss the prompt"
    );
    assert_eq!(gui.app().state.tabs.len(), 1, "the tab was closed anyway");
}

#[test]
fn a_problem_line_is_clickable_and_leads_to_its_file() {
    let mut gui = Gui::new(&[("a.rs", "one\ntwo\nthree\n")], None);
    gui.app_mut().state.diagnostics.insert(
        PathBuf::from("a.rs"),
        vec![DiagnosticLine {
            line: 2,
            column: 4,
            code: None,
            message: "unused variable".to_owned(),
        }],
    );
    gui.settle();

    let line = gui
        .harness
        .query_all_by_label_contains("unused variable")
        .next()
        .expect("the problem is not in the panel");
    line.click();
    gui.settle();

    assert_eq!(
        gui.active_tab(),
        Some(PathBuf::from("a.rs")),
        "no jump to the file"
    );
    let buffer = gui.app().state.active_buffer().expect("a buffer");
    assert_eq!(
        buffer.line_col().0,
        2,
        "the caret is not on the reported line"
    );
}

#[test]
fn the_hint_stays_in_the_text_and_never_over_the_panel_below() {
    // The editor allocates a rect as tall as the whole document, so a pointer over the
    // agent panel below is, geometrically, "inside" the editor's rect — and asking about
    // the text there returned a symbol from a line that is not even on screen. The hint
    // belongs to the visible text: below the code there is no code.
    let text: String = (0..400).map(|line| format!("use thing{line};\n")).collect();
    let mut gui = Gui::new(&[("a.rs", &text)], Some("a.rs"));
    gui.settle();
    assert!(
        gui.app().state.editor_drawn,
        "the editor is not on screen: the check would pass for the wrong reason"
    );

    let window = gui.harness.ctx.viewport_rect();
    let over_panel = egui::pos2(window.center().x, window.top() + window.height() * 0.9);
    gui.harness.event(egui::Event::PointerMoved(over_panel));
    gui.settle();

    let spot = gui.app().state.hover_spot();
    assert!(
        spot.is_none(),
        "the pointer is over the panel below, not over the code, but the hint is about \
         {:?}",
        spot.map(|spot| (spot.line, spot.character))
    );
}

#[test]
fn a_click_in_the_editor_puts_the_caret_there() {
    let mut gui = Gui::new(&[("a.rs", "one\ntwo\nthree\n")], Some("a.rs"));
    gui.settle();

    // The editor is the large area to the right of the tree; the click is aimed
    // at the first character, wherever the rows above the text put it.
    // (306, 100) is on the first line of this window: the rows above the text
    // (tab strip, the Preview row when it is drawn) decide where it is.
    let pos = egui::pos2(306.0, 100.0);
    gui.harness.event(egui::Event::PointerMoved(pos));
    gui.harness.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    gui.harness.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    gui.settle();

    let buffer = gui.app().state.active_buffer().expect("a buffer");
    assert_eq!(
        buffer.line_col(),
        (0, 0),
        "the click did not move the caret to the first line"
    );
}

fn click_at(harness: &mut Harness<'static, App>, pos: egui::Pos2) {
    harness.event(egui::Event::PointerMoved(pos));
    harness.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
}

#[test]
fn the_editor_warms_the_server_as_soon_as_a_file_is_on_screen() {
    // The server is warmed by the file being on screen, not by the first question: a person coming back to
    // the editor used to pay the whole cold start of rust-analyzer on their first hover, in silence.
    let Some(server) = ide_lsp::server_for(Path::new("main.rs")) else {
        println!("no server is known for Rust: the check was skipped");
        return;
    };
    if !ide_lsp::is_installed(server) {
        println!("{} is not installed: the check was skipped", server.name);
        return;
    }
    let _alone = crate::test_serial::one_server();
    let mut gui = Gui::new(
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("main.rs", "fn main() {}\n"),
        ],
        Some("main.rs"),
    );
    gui.settle();
    assert!(
        gui.app().state.lsp.is_some(),
        "the file on screen did not warm the server: {}",
        gui.app().state.lsp_status
    );
}

#[test]
fn typing_changes_the_buffer_and_marks_it_modified() {
    let mut gui = Gui::new(&[("a.rs", "one\ntwo\n")], Some("a.rs"));
    // (306, 100) is on the first line of this window: the rows above the text
    // (tab strip, the Preview row when it is drawn) decide where it is.
    let pos = egui::pos2(306.0, 100.0);
    click_at(&mut gui.harness, pos);
    gui.settle();

    gui.harness.event(egui::Event::Text("X".to_owned()));
    gui.settle();

    let buffer = gui.app().state.active_buffer().expect("a buffer");
    assert_eq!(
        buffer.text(),
        "Xone\ntwo\n",
        "the letter did not reach the editor"
    );
    assert!(buffer.is_dirty(), "the buffer does not know it changed");
    assert!(
        gui.harness.query_by_label_contains("modified").is_some(),
        "the status bar does not say the file changed"
    );
}

#[test]
fn ctrl_shift_m_toggles_the_preview() {
    let mut gui = Gui::new(
        &[("notes.md", "# A heading\n\nsome body text\n")],
        Some("notes.md"),
    );
    gui.settle();

    // The rendered text is painted, not a widget, so it never reaches the tree: what is
    // checked here is the switch itself, and that both modes draw.
    let before = gui.app().state.preview_open;
    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::M);
    gui.settle();
    assert_ne!(
        gui.app().state.preview_open,
        before,
        "Ctrl+Shift+M changed nothing"
    );

    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::M);
    gui.settle();
    assert_eq!(
        gui.app().state.preview_open,
        before,
        "the second Ctrl+Shift+M did not bring the preview back"
    );
}

#[test]
fn no_key_of_the_window_puts_text_into_the_file_it_was_pressed_in() {
    // The editor reads the events of a frame itself, so every key of the window reaches it as well.
    // This walks the table of the window and asks the same question of each key: the file in front
    // is unchanged afterwards. The keys left out are the ones that ask a language server or start a
    // panel — they say nothing about the editor, and a stand-in server is not here.
    let left_out = [
        "the definition",
        "references",
        "file symbols",
        "project symbols",
        "rename",
        "the terminal",
        "the git panel",
        "the agent panel",
    ];
    for (shortcut, command) in crate::app::KEYS {
        if left_out.contains(&command.name()) {
            continue;
        }
        // Two files, because one of the keys closes a tab: a buffer that is gone is not a buffer
        // that was written to.
        let mut gui = Gui::new(&[("a.rs", "one\ntwo\n"), ("b.rs", "other\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut().state.open_file(Path::new("b.rs"));
        gui.settle();
        let before: Vec<(usize, String)> = gui
            .app()
            .state
            .buffers
            .iter()
            .map(|(id, buffer)| (*id, buffer.text().to_owned()))
            .collect();
        assert!(
            !before.is_empty(),
            "nothing is open before the key is pressed"
        );

        gui.harness.event(egui::Event::Key {
            key: shortcut.logical_key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: shortcut.modifiers,
        });
        gui.settle();

        for (id, text) in before {
            let Some(buffer) = gui.app().state.buffers.get(&id) else {
                continue;
            };
            assert_eq!(
                buffer.text(),
                text,
                "{} put text into the file it was pressed in",
                command.name()
            );
            assert!(
                !buffer.is_dirty(),
                "{} marked the file it was pressed in as changed",
                command.name()
            );
        }
    }
}

#[test]
fn ctrl_tab_walks_away_without_touching_the_file_it_leaves() {
    // The key is read by the table of commands *and* by the editor: the editor reads the events of
    // a frame itself instead of consuming them, and the commands are read after the panel is drawn.
    // A tab put into the file the walk leaves behind is what that costs.
    let mut gui = Gui::new(&[("a.rs", "one\n"), ("b.rs", "two\n")], Some("a.rs"));
    gui.settle();
    gui.app_mut().state.open_file(Path::new("b.rs"));
    gui.settle();

    let front = gui.app().state.tabs.active().expect("a tab in front");
    let left = gui.app().state.tabs.items()[front].buffer_id;
    let before = gui
        .app()
        .state
        .buffers
        .get(&left)
        .expect("the buffer of the file in front")
        .text()
        .to_owned();

    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Tab);
    gui.settle();

    assert_ne!(
        gui.app().state.tabs.active(),
        Some(front),
        "Ctrl+Tab did not walk away from the file"
    );
    let after = gui
        .app()
        .state
        .buffers
        .get(&left)
        .expect("the buffer of the file that was left");
    assert_eq!(
        after.text(),
        before,
        "the file that was left behind gained text"
    );
    assert!(
        !after.is_dirty(),
        "the file that was left behind was marked as changed"
    );
}

#[test]
fn ctrl_shift_tab_walks_back_without_taking_an_indent_off_the_file_it_leaves() {
    let mut gui = Gui::new(&[("a.rs", "one\n"), ("b.rs", "    two\n")], Some("a.rs"));
    gui.settle();
    gui.app_mut().state.open_file(Path::new("b.rs"));
    gui.settle();

    let front = gui.app().state.tabs.active().expect("a tab in front");
    let left = gui.app().state.tabs.items()[front].buffer_id;
    let before = gui
        .app()
        .state
        .buffers
        .get(&left)
        .expect("the buffer of the file in front")
        .text()
        .to_owned();

    gui.harness.key_press_modifiers(
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        egui::Key::Tab,
    );
    gui.settle();

    assert_ne!(
        gui.app().state.tabs.active(),
        Some(front),
        "Ctrl+Shift+Tab did not walk back"
    );
    let after = gui
        .app()
        .state
        .buffers
        .get(&left)
        .expect("the buffer of the file that was left");
    assert_eq!(
        after.text(),
        before,
        "the file that was left behind lost its indent"
    );
    assert!(
        !after.is_dirty(),
        "the file that was left behind was marked as changed"
    );
}

#[test]
fn ctrl_tab_walks_the_open_tabs_and_ctrl_shift_tab_walks_back() {
    let mut gui = Gui::new(
        &[("a.rs", "one\n"), ("b.rs", "two\n"), ("c.rs", "three\n")],
        Some("a.rs"),
    );
    gui.settle();
    // Two more files, opened the way a person opens them.
    gui.app_mut().state.open_file(Path::new("b.rs"));
    gui.app_mut().state.open_file(Path::new("c.rs"));
    gui.settle();
    assert_eq!(gui.app().state.tabs.len(), 3, "three files are not open");
    let front = gui.app().state.tabs.active().expect("a tab in front");
    assert_eq!(
        gui.app().state.active_buffer().expect("a buffer").text(),
        "three\n",
        "the file opened last is not the one in front"
    );

    // Forward, and past the end: a strip of three is walked in a circle.
    for step in 1..=3 {
        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Tab);
        gui.settle();
        assert_eq!(
            gui.app().state.tabs.active(),
            Some((front + step) % 3),
            "Ctrl+Tab did not walk to the tab after the one in front ({step})"
        );
    }

    // And back again.
    gui.harness.key_press_modifiers(
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        egui::Key::Tab,
    );
    gui.settle();
    assert_eq!(
        gui.app().state.tabs.active(),
        Some((front + 2) % 3),
        "Ctrl+Shift+Tab did not walk to the tab before"
    );
}

#[test]
fn the_preview_takes_the_whole_editing_room() {
    // The preview stands where the source was, across the whole of the editing room: beside
    // it, every line would appear twice and neither would have the width to be read in. The
    // heading of the preview is therefore painted near the left edge of the window — in a
    // split it sat at the middle — and the source is not painted at all.
    let long = "words that fill the width of the room and then some more of them to be sure";
    let mut gui = Gui::new(
        &[(
            "notes.md",
            &format!("# A heading\n\n{long} {long} {long}\n"),
        )],
        Some("notes.md"),
    );
    gui.settle();
    let width = gui.harness.ctx.viewport_rect().width();

    assert!(
        painted_text(&gui, "# A heading"),
        "the source is not painted before the preview is switched on"
    );

    gui.app_mut().state.preview_open = true;
    gui.settle();

    let heading = painted_at(&gui, "A heading").expect("the preview does not draw its heading");
    assert!(
        heading < width * 0.4,
        "the preview starts at {heading:.0} of {width:.0}: it is drawn beside the source, not in its place"
    );
    assert!(
        !painted_text(&gui, "# A heading"),
        "the source is still painted under the preview"
    );
    let right = painted_right(&gui).expect("nothing is painted at all");
    assert!(
        right > width * 0.6,
        "the preview stops at {right:.0} of {width:.0}: it does not use the room it has"
    );
}

#[test]
fn the_preview_does_not_repeat_the_word_preview() {
    // The switch above the page is already lit and says whose page it is: the page itself
    // says the word once, and once only.
    let mut gui = Gui::new(
        &[("notes.md", "# A heading\n\nsome body text\n")],
        Some("notes.md"),
    );
    gui.settle();
    gui.app_mut().state.preview_open = true;
    gui.settle();

    let painted = gui
        .harness
        .output()
        .shapes
        .iter()
        .filter(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.job.text == "Preview")
        })
        .count();
    assert_eq!(painted, 1, "the word Preview is painted {painted} times");
}

#[test]
fn a_table_in_the_preview_is_drawn_like_a_table_in_an_answer() {
    // A table in a file is a table in an answer: the same module draws it, so its columns are
    // measured and it stays inside the room rather than running off the edge — the renderer
    // lays a cell out by the room that cell had the frame before, which is how columns come
    // out narrow and the table wide.
    let sentence =
        "Every cell here is a phrase long enough to need wrapping somewhere in the line, twice";
    let md = format!(
        "| what | why | how |\n| --- | --- | --- |\n| {s} | {s} | {s} |\n",
        s = sentence
    );
    let mut gui = Gui::new(&[("notes.md", &md)], Some("notes.md"));
    gui.settle();
    gui.app_mut().state.preview_open = true;
    gui.settle();

    let width = gui.harness.ctx.viewport_rect().width();
    let mut cells = 0;
    let mut widest: f32 = 0.0;
    let mut columns: Vec<f32> = Vec::new();
    for clipped in &gui.harness.output().shapes {
        if let egui::Shape::Text(text) = &clipped.shape
            && text.galley.job.text.contains("Every cell")
        {
            cells += 1;
            columns.push(text.pos.x);
            widest = widest.max(text.pos.x + text.galley.size().x);
        }
    }
    assert!(cells >= 3, "the cells of the table are not drawn: {cells}");
    assert!(
        widest <= width,
        "the table runs past the window: {widest:.1} of a window {width:.1} wide"
    );
    columns.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!(
        columns.len() >= 3 && columns[2] - columns[0] > 100.0,
        "the columns are not laid out: {columns:?}"
    );
}

#[test]
fn every_label_of_the_search_bar_is_a_glyph_the_font_has() {
    // The bar is drawn with the window's own font, and a character that font does not have
    // comes out as a box — which is what the arrows of the bar used to be. Every label of the
    // bar is checked against the font itself, not against a page of Unicode.
    let mut gui = Gui::new(&[("notes.rs", "let a = 1;\n")], Some("notes.rs"));
    gui.settle();
    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::H);
    gui.settle();

    // The font of a button: the proportional family at the body size.
    let font = egui::TextStyle::Body.resolve(&egui::Style::default());
    // The close button keeps its multiplication sign: the font has that one.
    let labels = ["Find", "Replace", "Replace all", "<", ">", "Aa", "ab|", "×"];
    for label in labels {
        let drawn = gui
            .harness
            .ctx
            .fonts_mut(|fonts| fonts.has_glyphs(&font, label));
        assert!(
            drawn,
            "the label {label:?} is not drawn by the font of the window"
        );
    }
}

/// Types text into whatever holds the keyboard.
fn type_text(gui: &mut Gui, text: &str) {
    gui.harness
        .input_mut()
        .events
        .push(egui::Event::Text(text.to_owned()));
    gui.settle();
}

#[test]
fn ctrl_f_finds_the_text_of_the_open_file_as_it_is_typed() {
    // The bar opens on Ctrl+F, takes the keyboard, and looks for what is typed into it: the
    // matches are counted, and the caret goes to the nearest one.
    let mut gui = Gui::new(
        &[("notes.rs", "let a = 1;\nlet b = 2;\nlet c = 3;\n")],
        Some("notes.rs"),
    );
    gui.settle();
    assert!(!gui.app().state.search.open, "the bar starts closed");

    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    gui.settle();
    assert!(gui.app().state.search.open, "Ctrl+F did not open the bar");

    type_text(&mut gui, "let");
    let buffer = gui.app().state.active_buffer().expect("a file is open");
    assert_eq!(
        buffer.search_hits.len(),
        3,
        "the three words were not found"
    );
    assert_eq!(
        buffer.selection(),
        0..3,
        "the caret did not go to the first match"
    );

    // Enter walks to the next match, Shift+Enter to the one before it.
    gui.harness.key_press(egui::Key::Enter);
    gui.settle();
    let buffer = gui.app().state.active_buffer().expect("a file is open");
    assert_eq!(
        buffer.selection(),
        11..14,
        "Enter did not go to the second match"
    );
    gui.harness
        .key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    gui.settle();
    let buffer = gui.app().state.active_buffer().expect("a file is open");
    assert_eq!(buffer.selection(), 0..3, "Shift+Enter did not come back");
}

#[test]
fn ctrl_f_after_ctrl_h_does_not_bring_the_replacement_field_back() {
    // The two keys open the same bar, and each says which fields it has: `Ctrl+H` with the
    // replacement, `Ctrl+F` with the search alone. A replacement looked at once and closed
    // leaves nothing behind.
    let mut gui = Gui::new(&[("notes.rs", "let a = 1;\n")], Some("notes.rs"));
    gui.settle();
    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::H);
    gui.settle();
    assert!(
        gui.app().state.search.replace,
        "Ctrl+H did not bring the replacement field"
    );

    gui.harness.key_press(egui::Key::Escape);
    gui.settle();
    assert!(!gui.app().state.search.open, "Escape did not close the bar");

    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    gui.settle();
    assert!(gui.app().state.search.open, "Ctrl+F did not open the bar");
    assert!(
        !gui.app().state.search.replace,
        "Ctrl+F brought the replacement field back"
    );
    assert!(
        !painted_text(&gui, "Replace all"),
        "the replacement is on screen after Ctrl+F"
    );
    // And `Ctrl+H` still brings it when it is asked for.
    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::H);
    gui.settle();
    assert!(
        gui.app().state.search.replace && painted_text(&gui, "Replace all"),
        "Ctrl+H did not bring the replacement field back"
    );
}

#[test]
fn the_matches_of_the_search_are_painted_in_the_text() {
    // A search with matches to look at paints them: the highlight is what tells a person where
    // the other matches are.
    let mut gui = Gui::new(
        &[("notes.rs", "let a = 1;\nlet b = 2;\n")],
        Some("notes.rs"),
    );
    gui.settle();
    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    gui.settle();
    type_text(&mut gui, "let");

    // Every match is dim, the one the caret stands on is bright: both are the search's own
    // colours, told apart from the highlight of the symbol under the caret.
    let (dim, bright) = (
        crate::editor::theme::DARK.search,
        crate::editor::theme::DARK.search_current,
    );
    let mut painted = 0;
    for clipped in &gui.harness.output().shapes {
        if let egui::Shape::Rect(rect) = &clipped.shape
            && (rect.fill == dim || rect.fill == bright)
        {
            painted += 1;
        }
    }
    assert!(
        painted >= 2,
        "the matches of the search are not painted: {painted} rectangles"
    );
}

#[test]
fn replace_all_writes_the_text_and_one_undo_takes_it_back() {
    // Ctrl+H brings the replacement field, `Replace all` writes every place, and the whole
    // change is one step of the history.
    let mut gui = Gui::new(
        &[("notes.rs", "let a = 1;\nlet b = 2;\n")],
        Some("notes.rs"),
    );
    gui.settle();
    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::H);
    gui.settle();
    assert!(
        gui.app().state.search.replace,
        "Ctrl+H did not bring the replacement field"
    );
    type_text(&mut gui, "let");
    gui.app_mut().state.search.replacement = "var".to_owned();
    gui.settle();

    gui.harness.get_by_label("Replace all").click();
    gui.settle();
    let buffer = gui.app().state.active_buffer().expect("a file is open");
    assert_eq!(buffer.text(), "var a = 1;\nvar b = 2;\n");
    assert!(buffer.is_dirty(), "the change was not marked");

    // One undo, and the file is as it was.
    let buffer = gui
        .app_mut()
        .state
        .active_buffer_mut()
        .expect("a file is open");
    assert!(buffer.undo(), "there is nothing to undo");
    assert_eq!(buffer.text(), "let a = 1;\nlet b = 2;\n");
}

#[test]
fn escape_closes_the_bar_and_takes_its_highlight_away() {
    let mut gui = Gui::new(
        &[("notes.rs", "let a = 1;\nlet b = 2;\n")],
        Some("notes.rs"),
    );
    gui.settle();
    gui.harness
        .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F);
    gui.settle();
    type_text(&mut gui, "let");
    assert!(
        !gui.app()
            .state
            .active_buffer()
            .expect("a file")
            .search_hits
            .is_empty(),
        "the search found nothing"
    );

    gui.harness.key_press(egui::Key::Escape);
    gui.settle();
    assert!(!gui.app().state.search.open, "Escape did not close the bar");
    assert!(
        gui.app()
            .state
            .active_buffer()
            .expect("a file")
            .search_hits
            .is_empty(),
        "the matches are still painted after the bar closed"
    );
}

/// Where a piece of painted text starts, if it is on screen.
fn painted_at(gui: &Gui, needle: &str) -> Option<f32> {
    gui.harness.output().shapes.iter().find_map(|clipped| {
        if let egui::Shape::Text(text) = &clipped.shape
            && text.galley.job.text == needle
        {
            return Some(text.pos.x);
        }
        None
    })
}

/// Whether some painted text says exactly this.
fn painted_text(gui: &Gui, needle: &str) -> bool {
    gui.harness.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.job.text == needle)
    })
}

/// How far to the right any painted text reaches.
fn painted_right(gui: &Gui) -> Option<f32> {
    gui.harness
        .output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => Some(text.pos.x + text.galley.size().x),
            _ => None,
        })
        .fold(None, |best: Option<f32>, right| {
            Some(best.map_or(right, |best| best.max(right)))
        })
}

#[test]
fn the_preview_switch_is_only_for_markdown_files() {
    // A file that cannot be previewed is not asked whether it wants one: the switch
    // is drawn for Markdown and the row is not drawn at all for anything else, so
    // the height of the row belongs to the text.
    let mut gui = Gui::new(&[("notes.md", "# A heading\n")], Some("notes.md"));
    gui.settle();
    assert!(
        gui.harness.query_by_label("Preview").is_some(),
        "the Markdown file has no Preview switch"
    );

    let mut gui = Gui::new(&[("main.rs", "fn main() {}\n")], Some("main.rs"));
    gui.settle();
    assert!(
        gui.harness.query_by_label("Preview").is_none(),
        "the plain file still offers a Preview switch"
    );
}

/// The window's cross: the question it puts, and the answer that has to stick.
///
/// `ViewportCommand::Close` is delivered back to the application as a fresh close
/// request. An application that cancels every request while edits are unsaved
/// therefore cancels its own quit, and the question comes back for ever; these
/// checks exist because that is exactly what happened.
mod closing_the_window {
    use super::*;

    /// The commands of one frame, in which the cross was clicked.
    fn frame_with_the_cross(gui: &mut Gui) -> Vec<egui::ViewportCommand> {
        gui.harness.input_mut().viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                events: vec![egui::ViewportEvent::Close],
                ..Default::default()
            },
        );
        gui.harness.step();
        commands(&gui.harness)
    }

    /// The commands of one frame, in which a button of the question was clicked.
    fn frame_with_the_button(gui: &mut Gui, label: &str) -> Vec<egui::ViewportCommand> {
        gui.harness.get_by_label(label).click();
        gui.harness.step();
        commands(&gui.harness)
    }

    fn commands(harness: &Harness<'static, App>) -> Vec<egui::ViewportCommand> {
        harness
            .output()
            .viewport_output
            .values()
            .flat_map(|viewport| viewport.commands.clone())
            .collect()
    }

    fn has(commands: &[egui::ViewportCommand], wanted: fn(&egui::ViewportCommand) -> bool) -> bool {
        commands.iter().any(wanted)
    }

    fn dirty_window() -> Gui {
        let mut gui = Gui::new(&[("a.rs", "one\ntwo\n")], Some("a.rs"));
        // (306, 100) is on the first line of this window: the rows above the text
        // (tab strip, the Preview row when it is drawn) decide where it is.
        let pos = egui::pos2(306.0, 100.0);
        click_at(&mut gui.harness, pos);
        gui.settle();
        gui.harness.event(egui::Event::Text("X".to_owned()));
        gui.settle();
        assert!(
            gui.app().state.has_unsaved(),
            "the window has nothing to ask about"
        );
        gui
    }

    #[test]
    fn the_cross_asks_once_and_the_answer_closes_the_window() {
        let mut gui = dirty_window();

        let asked = frame_with_the_cross(&mut gui);
        // The question is put at the end of that frame; the widgets of the modal
        // need a settled frame before a click can land.
        gui.settle();
        assert_eq!(
            gui.app().state.prompt,
            Some(Prompt::Quit),
            "the cross did not ask"
        );
        assert!(
            has(&asked, |command| matches!(
                command,
                egui::ViewportCommand::CancelClose
            )),
            "the close was not cancelled, the edits would be lost: {asked:?}"
        );

        // "Quit without saving" is a real button on the screen.
        let answered = frame_with_the_button(&mut gui, "Quit without saving");
        assert!(gui.app().state.prompt.is_none(), "the question stayed");
        assert!(
            has(&answered, |command| matches!(
                command,
                egui::ViewportCommand::Close
            )),
            "the window was not told to close: {answered:?}"
        );

        // eframe turns that Close into a close request on the next frame. It is
        // the same decision, not a new question: nothing may cancel it again.
        let again = frame_with_the_cross(&mut gui);
        assert!(
            !has(&again, |command| matches!(
                command,
                egui::ViewportCommand::CancelClose
            )),
            "the window cancelled its own quit: {again:?}"
        );
        assert!(gui.app().state.prompt.is_none(), "the question came back");
    }

    #[test]
    fn cancel_keeps_the_window_and_the_next_click_asks_again() {
        let mut gui = dirty_window();
        frame_with_the_cross(&mut gui);
        gui.settle();

        let answered = frame_with_the_button(&mut gui, "Cancel");
        assert!(gui.app().state.prompt.is_none(), "Cancel left the question");
        assert!(
            !has(&answered, |command| matches!(
                command,
                egui::ViewportCommand::Close
            )),
            "Cancel closed the window: {answered:?}"
        );
        assert!(gui.app().state.has_unsaved(), "the edits were dropped");

        // The request is over; a second click is a new question.
        gui.harness.step();
        frame_with_the_cross(&mut gui);
        assert_eq!(
            gui.app().state.prompt,
            Some(Prompt::Quit),
            "the second click on the cross did not ask"
        );
    }

    #[test]
    fn save_all_and_quit_writes_the_file_and_closes() {
        let mut gui = dirty_window();
        frame_with_the_cross(&mut gui);
        gui.settle();

        let answered = frame_with_the_button(&mut gui, "Save all and quit");

        assert_eq!(
            std::fs::read_to_string(gui._project.path().join("a.rs")).unwrap(),
            "Xone\ntwo\n",
            "the file was not written"
        );
        assert!(!gui.app().state.has_unsaved(), "the buffer is still dirty");
        assert!(
            has(&answered, |command| matches!(
                command,
                egui::ViewportCommand::Close
            )),
            "the window was not told to close: {answered:?}"
        );
    }
}

/// Clicking with Ctrl held asks for the definition at the pointer.
mod navigation_by_mouse {
    use super::*;

    fn ctrl_click_at(harness: &mut Harness<'static, App>, pos: egui::Pos2) {
        // The window layer sends the modifiers before the press, and egui keeps
        // them in the input state for the frame that handles the click.
        harness.event(egui::Event::ModifiersChanged(egui::Modifiers::CTRL));
        harness.event(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::CTRL,
            });
        }
        harness.step();
        harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        harness.step();
    }

    #[test]
    fn ctrl_click_asks_the_server_for_a_definition() {
        // A text file has no server, and that is the point: the click has to
        // reach the navigation code, which says so in the status bar.
        let mut gui = Gui::new(&[("notes.txt", "alpha\nbeta\n")], Some("notes.txt"));
        gui.settle();

        // (306, 100) is on the first line of this window: the rows above the text
        // (tab strip, the Preview row when it is drawn) decide where it is.
        let pos = egui::pos2(306.0, 100.0);
        ctrl_click_at(&mut gui.harness, pos);

        assert_eq!(
            gui.app().state.status,
            "no language server for notes.txt",
            "the Ctrl+Click did not ask for a definition"
        );
    }

    #[test]
    fn a_plain_click_still_only_moves_the_caret() {
        let mut gui = Gui::new(&[("notes.txt", "alpha\nbeta\n")], Some("notes.txt"));
        gui.settle();

        // (306, 100) is on the first line of this window: the rows above the text
        // (tab strip, the Preview row when it is drawn) decide where it is.
        let pos = egui::pos2(306.0, 100.0);
        click_at(&mut gui.harness, pos);
        gui.settle();

        assert_eq!(
            gui.app().state.active_buffer().unwrap().line_col(),
            (0, 0),
            "the caret did not move"
        );
        assert!(
            !gui.app().state.status.contains("language server"),
            "a plain click asked the server: {:?}",
            gui.app().state.status
        );
    }
}

/// The list `Shift+F12` puts on screen.
mod the_reference_list {
    use super::*;
    use crate::ui::results::Hit;

    fn two_hits() -> Vec<Hit> {
        vec![
            Hit::reference(PathBuf::from("a.rs"), 2, 0, "three".to_owned()),
            Hit::reference(PathBuf::from("b.rs"), 1, 2, "beta".to_owned()),
        ]
    }

    #[test]
    fn the_list_shows_the_hits_and_enter_opens_the_selected_one() {
        let mut gui = Gui::new(
            &[("a.rs", "one\ntwo\nthree\n"), ("b.rs", "alpha\nbeta\n")],
            Some("a.rs"),
        );
        gui.settle();
        gui.app_mut().state.results.show_hits(two_hits());
        gui.settle();

        assert!(
            gui.harness.query_by_label_contains("a.rs:3").is_some(),
            "the first hit is not in the list"
        );
        assert!(
            gui.harness.query_by_label_contains("b.rs:2").is_some(),
            "the second hit is not in the list"
        );

        gui.harness.key_press(egui::Key::ArrowDown);
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        assert_eq!(
            gui.active_tab(),
            Some(PathBuf::from("b.rs")),
            "Enter did not open the second hit"
        );
        assert_eq!(
            gui.app().state.active_buffer().unwrap().line_col().0,
            1,
            "the caret is not on the line of the hit"
        );
        assert!(!gui.app().state.results.open, "the list stayed open");
    }

    #[test]
    fn clicking_a_hit_opens_it() {
        let mut gui = Gui::new(
            &[("a.rs", "one\ntwo\nthree\n"), ("b.rs", "alpha\nbeta\n")],
            Some("a.rs"),
        );
        gui.settle();
        gui.app_mut().state.results.show_hits(two_hits());
        gui.settle();

        gui.harness.get_by_label_contains("b.rs:2").click();
        gui.settle();

        assert_eq!(gui.active_tab(), Some(PathBuf::from("b.rs")));
        assert!(!gui.app().state.results.open);
    }

    #[test]
    fn escape_closes_the_list_without_opening_anything() {
        let mut gui = Gui::new(
            &[("a.rs", "one\ntwo\nthree\n"), ("b.rs", "alpha\nbeta\n")],
            Some("a.rs"),
        );
        gui.settle();
        gui.app_mut().state.results.show_hits(two_hits());
        gui.settle();

        gui.harness.key_press(egui::Key::Escape);
        gui.settle();

        assert!(!gui.app().state.results.open, "Escape left the list open");
        assert_eq!(
            gui.active_tab(),
            Some(PathBuf::from("a.rs")),
            "Escape opened something"
        );
    }
}

/// What happens after a jump: the code has to be on screen, and a definition
/// outside the project has to be readable.
mod jumps {
    use super::*;
    use crate::lsp::Outcome;
    use lsp_types::{Location, Position, Range};

    fn caret_on_screen(gui: &Gui) -> (egui::Pos2, egui::Rect) {
        gui.harness
            .ctx
            .data(|data| data.get_temp(egui::Id::unique("andy-ide-caret-on-screen")))
            .expect("the editor did not publish where it drew the caret")
    }

    fn long_file(lines: usize) -> String {
        (0..lines).map(|n| format!("line {n}\n")).collect()
    }

    /// The caret has to be inside the view, with room around it: a caret on the
    /// very last row is easy to miss and the edge of the window can clip it.
    fn assert_in_sight(caret: egui::Pos2, view: egui::Rect) {
        let margin = view.height() / 6.0;
        assert!(
            caret.y > view.top() + margin && caret.y < view.bottom() - margin,
            "the caret at {caret:?} is on the edge of {view:?}: the jump did not centre it"
        );
    }

    #[test]
    fn a_jump_far_away_brings_the_caret_into_sight() {
        let mut gui = Gui::new(&[("a.rs", &long_file(400))], Some("a.rs"));
        gui.settle();
        let (before, _) = caret_on_screen(&gui);
        assert!(before.y < 160.0, "the caret started at {before:?}");

        // A definition on line 300: nothing was typed, nothing was clicked, the
        // application moved the caret.
        let uri = ide_lsp::path_to_uri(&gui._project.path().join("a.rs")).unwrap();
        gui.app_mut().state.apply_outcome(Outcome::Definitions {
            from: PathBuf::from("a.rs"),
            locations: vec![Location {
                uri,
                range: Range {
                    start: Position {
                        line: 300,
                        character: 0,
                    },
                    end: Position {
                        line: 300,
                        character: 4,
                    },
                },
            }],
        });
        gui.settle();

        let (caret, editor) = caret_on_screen(&gui);
        assert_eq!(
            gui.app().state.active_buffer().unwrap().line_col().0,
            300,
            "the caret did not move"
        );
        assert!(
            caret.y >= editor.top() && caret.y <= editor.bottom(),
            "the caret at {caret:?} is outside the editor {editor:?}: the view did not scroll"
        );
        assert_in_sight(caret, editor);
    }

    #[test]
    fn a_jump_into_an_external_file_scrolls_it_into_sight() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let outside = tempfile::tempdir().unwrap();
        let far = outside.path().join("far.rs");
        std::fs::write(&far, long_file(400)).unwrap();

        gui.app_mut().state.apply_outcome(Outcome::Definitions {
            from: PathBuf::from("a.rs"),
            locations: vec![Location {
                uri: ide_lsp::path_to_uri(&far).unwrap(),
                range: Range {
                    start: Position {
                        line: 300,
                        character: 2,
                    },
                    end: Position {
                        line: 300,
                        character: 6,
                    },
                },
            }],
        });
        gui.settle();

        assert_eq!(
            gui.active_tab(),
            Some(far),
            "the external file did not open"
        );
        assert_eq!(
            gui.app().state.active_buffer().unwrap().line_col(),
            (300, 2),
            "the caret is not on the definition"
        );
        let (caret, editor) = caret_on_screen(&gui);
        assert_in_sight(caret, editor);
    }

    #[test]
    fn a_definition_outside_the_project_opens_the_file() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let outside = tempfile::tempdir().unwrap();
        let far = outside.path().join("far.rs");
        std::fs::write(&far, "one\ntwo\nfn far () {}\nfour\n").unwrap();

        gui.app_mut().state.apply_outcome(Outcome::Definitions {
            from: PathBuf::from("a.rs"),
            locations: vec![Location {
                uri: ide_lsp::path_to_uri(&far).unwrap(),
                range: Range {
                    start: Position {
                        line: 2,
                        character: 3,
                    },
                    end: Position {
                        line: 2,
                        character: 9,
                    },
                },
            }],
        });
        gui.settle();

        assert_eq!(
            gui.active_tab(),
            Some(far.clone()),
            "the definition outside the project did not open"
        );
        let buffer = gui.app().state.active_buffer().expect("a buffer");
        assert_eq!(buffer.line_text(2), "fn far () {}", "the code is not there");
        assert_eq!(buffer.line_col(), (2, 3), "the caret is not on the symbol");
        assert!(
            gui.app().state.status.contains("outside the project"),
            "the status does not say the file is external: {:?}",
            gui.app().state.status
        );

        // The tab is named after the file, and the editor really draws it.
        assert!(
            gui.harness.query_by_label("far.rs").is_some(),
            "the tab or the tree does not name far.rs"
        );
    }

    #[test]
    fn an_external_file_saves_where_it_lives() {
        // The first line of the external file sits higher than the first line of the
        // first tab: the click finds it at 52 rather than 80.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let outside = tempfile::tempdir().unwrap();
        let far = outside.path().join("far.rs");
        std::fs::write(&far, "one\n").unwrap();

        gui.app_mut().state.apply_outcome(Outcome::Definitions {
            from: PathBuf::from("a.rs"),
            locations: vec![Location {
                uri: ide_lsp::path_to_uri(&far).unwrap(),
                range: Range {
                    start: Position {
                        line: 0,
                        character: 0,
                    },
                    end: Position {
                        line: 0,
                        character: 1,
                    },
                },
            }],
        });
        gui.settle();

        // Type one letter and save with the keyboard. The one line of the external
        // file sits higher than the first tab's: the click finds it at 52.
        let pos = egui::pos2(315.0, 52.0);
        click_at(&mut gui.harness, pos);
        gui.settle();
        gui.harness.event(egui::Event::Text("X".to_owned()));
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
        gui.settle();

        assert_eq!(
            std::fs::read_to_string(&far).unwrap(),
            "Xone\n",
            "the external file was not written"
        );
        assert!(
            !gui._project.path().join("far.rs").exists(),
            "a copy was written into the project"
        );
    }
}

/// The caret blinks so it can be found in the text; it is also the only way to
/// tell a caret that sits between two identical glyphs from no caret at all.
mod blink {
    use super::*;

    /// Reads whether the view lit the caret in the last frame it drew.
    fn caret_lit(gui: &Gui) -> bool {
        gui.harness
            .ctx
            .data(|data| data.get_temp::<bool>(egui::Id::unique("andy-ide-caret-lit")))
            .expect("the editor did not publish whether the caret was lit")
    }

    /// Steps the harness for `seconds` of simulated time, 60 frames a second.
    fn advance(gui: &mut Gui, seconds: f32) {
        for _ in 0..(seconds * 60.0).round() as u32 {
            gui.harness.step();
        }
    }

    #[test]
    fn the_caret_blinks_and_comes_back() {
        let mut gui = Gui::new(&[("a.rs", "hello\n")], Some("a.rs"));
        // (306, 100) is on the first line of this window: the rows above the text
        // (tab strip, the Preview row when it is drawn) decide where it is.
        let pos = egui::pos2(306.0, 100.0);
        click_at(&mut gui.harness, pos);
        gui.settle();
        assert!(caret_lit(&gui), "the caret is dark right after a click");

        advance(&mut gui, 0.7);
        assert!(
            !caret_lit(&gui),
            "the caret never goes dark: it does not blink"
        );

        advance(&mut gui, 0.6);
        assert!(
            caret_lit(&gui),
            "the caret never comes back after going dark"
        );
    }

    #[test]
    fn typing_lights_the_caret_again() {
        let mut gui = Gui::new(&[("a.rs", "hello\n")], Some("a.rs"));
        // (306, 100) is on the first line of this window: the rows above the text
        // (tab strip, the Preview row when it is drawn) decide where it is.
        let pos = egui::pos2(306.0, 100.0);
        click_at(&mut gui.harness, pos);
        gui.settle();
        advance(&mut gui, 0.7);
        assert!(
            !caret_lit(&gui),
            "the caret is still lit after half a second"
        );

        // A key press has to make the caret visible at once, wherever the blink
        // was: otherwise a letter lands while the caret is dark and the user
        // cannot see where it went.
        gui.harness.event(egui::Event::Text("x".to_owned()));
        gui.harness.step();
        assert!(caret_lit(&gui), "the caret stayed dark after typing");
    }

    #[test]
    fn a_dark_caret_is_not_drawn() {
        let mut gui = Gui::new(&[("a.rs", "hello\n")], Some("a.rs"));
        // (306, 100) is on the first line of this window: the rows above the text
        // (tab strip, the Preview row when it is drawn) decide where it is.
        let pos = egui::pos2(306.0, 100.0);
        click_at(&mut gui.harness, pos);
        gui.settle();
        advance(&mut gui, 0.7);
        assert!(!caret_lit(&gui));
        // The view still has to say where the caret is: the scroll follow reads
        // that, and a jump needs the position even while the caret is dark.
        let published = gui.harness.ctx.data(|data| {
            data.get_temp::<(egui::Pos2, egui::Rect)>(egui::Id::unique("andy-ide-caret-on-screen"))
        });
        assert!(
            published.is_some(),
            "a dark caret is not drawn and its position is not published either"
        );
    }
}

/// A blinking caret in an idle window only works if the view asks for the next
/// frame itself: egui repaints on input or on request, and a caret that waits for
/// a key press would freeze in whatever half of the blink it was in.
mod blink_repaints {
    use super::*;

    #[test]
    fn a_still_caret_asks_for_the_next_frame() {
        let mut gui = Gui::new(&[("a.rs", "hello\n")], Some("a.rs"));
        // (306, 100) is on the first line of this window: the rows above the text
        // (tab strip, the Preview row when it is drawn) decide where it is.
        let pos = egui::pos2(306.0, 100.0);
        click_at(&mut gui.harness, pos);
        gui.settle();
        // Nothing moved in the last frame, so only the blink can want a repaint.
        gui.harness.step();
        let delay = gui
            .harness
            .output()
            .viewport_output
            .values()
            .map(|viewport| viewport.repaint_delay)
            .min()
            .expect("a viewport");
        assert!(
            delay > std::time::Duration::ZERO && delay <= std::time::Duration::from_millis(600),
            "an idle caret did not ask for a repaint in time to blink: {delay:?}, causes {:?}",
            gui.harness.ctx.repaint_causes()
        );
    }
}

/// The outline `Ctrl+F12` puts on screen.
mod the_symbol_list {
    use super::*;
    use crate::ui::results::SymbolKind;

    fn outline() -> Vec<crate::ui::results::Hit> {
        use crate::ui::results::Hit;
        vec![
            Hit::symbol("a.rs".into(), 0, 4, "App".to_owned(), 0, SymbolKind::Type),
            Hit::symbol(
                "a.rs".into(),
                4,
                8,
                "draw".to_owned(),
                1,
                SymbolKind::Method,
            ),
            Hit::symbol(
                "a.rs".into(),
                9,
                0,
                "run".to_owned(),
                0,
                SymbolKind::Function,
            ),
        ]
    }

    #[test]
    fn the_outline_shows_the_tree_and_enter_jumps_to_a_symbol() {
        let text: String = (0..10)
            .map(|n| format!("abcdefghijklmnopqrst{n}\n"))
            .collect();
        let mut gui = Gui::new(&[("a.rs", &text)], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .results
            .show_symbols("Symbols in a.rs: 3".to_owned(), outline());
        gui.settle();

        assert!(
            gui.harness
                .query_by_label_contains("Symbols in a.rs: 3")
                .is_some(),
            "the outline has no title"
        );
        assert!(
            gui.harness.query_by_label_contains("type App").is_some(),
            "the first symbol is not in the list"
        );
        assert!(
            gui.harness
                .query_by_label_contains("  method draw")
                .is_some(),
            "a nested symbol is not indented under its parent"
        );

        gui.harness.key_press(egui::Key::ArrowDown);
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        let buffer = gui.app().state.active_buffer().expect("a buffer");
        assert_eq!(buffer.line_col().0, 4, "Enter did not jump to the method");
        assert_eq!(buffer.line_col().1, 8, "the caret is not on the name");
        assert!(!gui.app().state.results.open, "the outline stayed open");
    }
}

/// The keys of the window, driven through the table the window really reads.
///
/// The chords used to be mirrored here by hand, which meant a check could pass while the window did
/// something else. What is read now is `app::KEYS` itself, in the order the window reads it, so a
/// chord that a longer one swallows fails here rather than in a person's hands.
mod the_keys_of_the_window {

    const CTRL: egui::Modifiers = egui::Modifiers::CTRL;
    const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;
    const ALT: egui::Modifiers = egui::Modifiers::ALT;
    const NONE: egui::Modifiers = egui::Modifiers::NONE;

    /// Reads a chord the way `App::handle_keys` reads it and says what it asked for.
    fn fired(key: egui::Key, modifiers: egui::Modifiers) -> Vec<&'static str> {
        let mut fired = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(400.0, 300.0),
            )),
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut output = egui::Context::default().run_ui(input, |ui| {
            for (shortcut, command) in crate::app::KEYS {
                if ui.ctx().input_mut(|input| input.consume_shortcut(shortcut)) {
                    fired.push(command.name());
                    break;
                }
            }
        });
        // A window that hands textures back without the atlas behind them panics in `epaint`.
        output.textures_delta.clear();
        fired
    }

    #[test]
    fn each_chord_asks_for_exactly_one_thing() {
        assert_eq!(
            fired(egui::Key::N, CTRL.plus(SHIFT).plus(ALT)),
            vec!["project symbols"],
            "Ctrl+Alt+Shift+N was taken by a less specific chord"
        );
        assert_eq!(fired(egui::Key::F12, CTRL), vec!["file symbols"]);
        assert_eq!(fired(egui::Key::F12, SHIFT), vec!["references"]);
        assert_eq!(fired(egui::Key::F12, NONE), vec!["the definition"]);
        assert_eq!(fired(egui::Key::F3, SHIFT), vec!["the match before"]);
        assert_eq!(fired(egui::Key::F3, NONE), vec!["the match after"]);
        assert_eq!(
            fired(egui::Key::Tab, CTRL),
            vec!["the next tab"],
            "Ctrl+Tab is not a key of the window"
        );
        assert_eq!(
            fired(egui::Key::Tab, CTRL.plus(SHIFT)),
            vec!["the tab before"],
            "Ctrl+Shift+Tab was read as the plain Ctrl+Tab"
        );
        assert_eq!(fired(egui::Key::S, CTRL), vec!["save"]);
        assert_eq!(
            fired(egui::Key::S, CTRL.plus(SHIFT)),
            vec!["save everything"],
            "Ctrl+Shift+S was read as the plain Ctrl+S"
        );
        assert_eq!(fired(egui::Key::F6, SHIFT), vec!["rename"]);
        assert_eq!(fired(egui::Key::B, CTRL.plus(SHIFT)), vec!["blame"]);
        assert_eq!(fired(egui::Key::F12, ALT), vec!["the terminal"]);
    }

    #[test]
    fn a_chord_that_is_not_a_key_of_the_window_asks_for_nothing() {
        assert!(
            fired(egui::Key::Z, CTRL).is_empty(),
            "Ctrl+Z is not a key of this window yet"
        );
        assert!(
            fired(egui::Key::Tab, NONE).is_empty(),
            "a bare Tab belongs to the widgets, not to the window"
        );
    }
}

mod the_symbol_search {
    use super::*;
    use crate::ui::results::{Hit, SymbolKind};

    fn text() -> String {
        (0..10)
            .map(|n| format!("abcdefghijklmnopqrst{n}\n"))
            .collect()
    }

    fn hits() -> Vec<Hit> {
        vec![
            Hit::symbol(
                "a.rs".into(),
                2,
                4,
                "draw".to_owned(),
                0,
                SymbolKind::Function,
            ),
            Hit::symbol(
                "a.rs".into(),
                7,
                6,
                "run".to_owned(),
                0,
                SymbolKind::Function,
            ),
        ]
    }

    #[test]
    fn the_field_lists_what_the_server_found_and_enter_jumps() {
        let text = text();
        let mut gui = Gui::new(&[("a.rs", &text)], Some("a.rs"));
        gui.settle();

        gui.app_mut().state.symbols.open();
        gui.app_mut().state.symbols.query = "r".to_owned();
        gui.app_mut().state.symbols.apply("r", hits());
        gui.settle();

        assert!(
            gui.harness.query_by_label_contains("fn draw").is_some(),
            "the first match is not in the list"
        );
        assert!(
            gui.harness.query_by_label_contains("fn run").is_some(),
            "the second match is not in the list"
        );

        gui.harness.key_press(egui::Key::ArrowDown);
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        let buffer = gui.app().state.active_buffer().expect("a buffer");
        assert_eq!(
            buffer.line_col(),
            (7, 6),
            "Enter did not open the second match"
        );
        assert!(!gui.app().state.symbols.open, "the field stayed open");
    }

    #[test]
    fn escape_closes_the_field_and_typing_reaches_the_query() {
        let text = text();
        let mut gui = Gui::new(&[("a.rs", &text)], Some("a.rs"));
        gui.settle();

        gui.app_mut().state.symbols.open();
        gui.settle();
        assert!(
            gui.harness.query_by_label_contains("type a name").is_some(),
            "the field does not say what to do"
        );

        gui.harness.event(egui::Event::Text("run".to_owned()));
        gui.settle();
        assert_eq!(
            gui.app().state.symbols.query,
            "run",
            "typing did not reach the query"
        );

        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        assert!(!gui.app().state.symbols.open, "Escape left the field open");
    }
}

/// The zoom of the interface, and whether it is still there after a restart.
mod the_zoom {
    use super::*;
    use crate::state::{DEFAULT_FONT_SIZE, ZOOM_SAVE_DELAY};

    fn config_text(config: &Path) -> String {
        std::fs::read_to_string(config.join("config.toml")).unwrap_or_default()
    }

    /// Steps the window for a while, the way a real window ticks after a key.
    fn run_for(gui: &mut Gui, seconds: f64) {
        let frames = (seconds * 60.0).ceil() as usize;
        for _ in 0..frames {
            gui.harness.step();
        }
    }

    #[test]
    fn ctrl_plus_makes_everything_larger_and_clearly_so() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let before = gui.harness.output().pixels_per_point;

        gui.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
        run_for(&mut gui, 1.0 / 60.0);

        let after = gui.harness.output().pixels_per_point;
        assert!(
            after > before,
            "Ctrl+Plus did not enlarge anything: {before} -> {after}"
        );
        assert!(
            (gui.app().state.config.font_size - DEFAULT_FONT_SIZE * 1.1).abs() < 0.01,
            "the zoom was not read back from the window: {}",
            gui.app().state.config.font_size
        );
    }

    #[test]
    fn the_zoom_is_written_once_the_keys_go_quiet() {
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui::reopened(config.path(), &[("a.rs", "fn a() {}\n")], Some("a.rs"));

        gui.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
        run_for(&mut gui, 1.0 / 60.0);
        assert!(
            !config_text(config.path()).contains("font_size"),
            "the config was written before the keys went quiet"
        );

        run_for(&mut gui, ZOOM_SAVE_DELAY + 0.1);
        assert!(
            config_text(config.path()).contains("font_size = 15.4"),
            "the zoom was not written: {}",
            config_text(config.path())
        );
    }

    #[test]
    fn the_zoom_comes_back_on_the_next_launch() {
        let config = tempfile::tempdir().unwrap();
        let saved = {
            let mut gui = Gui::reopened(config.path(), &[("a.rs", "fn a() {}\n")], Some("a.rs"));
            gui.harness
                .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
            gui.harness
                .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
            run_for(&mut gui, ZOOM_SAVE_DELAY + 0.3);
            gui.harness.output().pixels_per_point
        };

        let gui = Gui::reopened(config.path(), &[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let now = gui.harness.output().pixels_per_point;
        assert!(
            (now - saved).abs() < 0.001,
            "the next launch opened at {now} instead of {saved}"
        );
        assert!(
            (gui.app().state.config.font_size - DEFAULT_FONT_SIZE * 1.2).abs() < 0.01,
            "the remembered size is {} instead of {}",
            gui.app().state.config.font_size,
            DEFAULT_FONT_SIZE * 1.2
        );
    }

    #[test]
    fn ctrl_0_puts_the_zoom_back_and_remembers_that() {
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui::reopened(config.path(), &[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let original = gui.harness.output().pixels_per_point;

        gui.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
        gui.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
        run_for(&mut gui, ZOOM_SAVE_DELAY + 0.1);
        assert!(config_text(config.path()).contains("font_size = 16.8"));

        gui.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num0);
        run_for(&mut gui, ZOOM_SAVE_DELAY + 0.1);

        assert!(
            (gui.harness.output().pixels_per_point - original).abs() < 0.001,
            "Ctrl+0 did not put the zoom back"
        );
        assert!(
            config_text(config.path()).contains("font_size = 14"),
            "the reset was not written: {}",
            config_text(config.path())
        );
    }
}

/// A zoom that is still waiting for its delay when the window closes would be
/// lost: no frame comes to write it.
mod a_zoom_written_on_the_way_out {
    use super::*;

    fn config_text(config: &Path) -> String {
        std::fs::read_to_string(config.join("config.toml")).unwrap_or_default()
    }

    #[test]
    fn closing_the_window_writes_a_zoom_that_was_still_waiting() {
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui::reopened(config.path(), &[], None);

        gui.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Plus);
        gui.harness.step();
        gui.harness.step();
        assert!(
            !config_text(config.path()).contains("font_size"),
            "the delay was skipped, so this test proves nothing"
        );

        gui.harness.input_mut().viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                events: vec![egui::ViewportEvent::Close],
                ..Default::default()
            },
        );
        gui.harness.step();

        assert!(
            config_text(config.path()).contains("font_size = 15.4"),
            "the zoom died with the window: {}",
            config_text(config.path())
        );
    }
}

/// A maximized window has to come back maximized.
mod the_maximized_window {
    use super::*;

    fn config_text(config: &Path) -> String {
        std::fs::read_to_string(config.join("config.toml")).unwrap_or_default()
    }

    /// Says what the window manager says about the window.
    fn maximized(gui: &mut Gui, maximized: bool) {
        gui.harness.input_mut().viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                maximized: Some(maximized),
                ..Default::default()
            },
        );
        gui.harness.step();
    }

    #[test]
    fn maximizing_the_window_is_remembered_at_once() {
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui::reopened(config.path(), &[], None);
        assert!(!gui.app().state.config.window_maximized);

        maximized(&mut gui, true);

        assert!(
            gui.app().state.config.window_maximized,
            "the window did not notice it was maximized"
        );
        assert!(
            config_text(config.path()).contains("window_maximized = true"),
            "the state was not written: {}",
            config_text(config.path())
        );
    }

    #[test]
    fn restoring_the_window_is_remembered_too() {
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui::reopened(config.path(), &[], None);
        maximized(&mut gui, true);
        maximized(&mut gui, false);

        assert!(!gui.app().state.config.window_maximized);
        assert!(
            config_text(config.path()).contains("window_maximized = false"),
            "restoring was not written: {}",
            config_text(config.path())
        );
    }

    #[test]
    fn a_backend_that_does_not_say_leaves_the_value_alone() {
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui::reopened(config.path(), &[], None);
        maximized(&mut gui, true);

        // `maximized: None` is what a backend that cannot tell reports.
        gui.harness.input_mut().viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo {
                maximized: None,
                ..Default::default()
            },
        );
        gui.harness.step();

        assert!(
            gui.app().state.config.window_maximized,
            "silence from the window manager was taken for a restored window"
        );
    }
}

/// The hint that follows the pointer.
mod the_hint {
    use super::*;
    use crate::lsp::Outcome;
    use crate::ui::hover::{HOVER_DELAY, HOVER_LINGER};

    /// A window with a plain-text file: no language server is registered for it,
    /// so the test drives the answer itself instead of waiting for rust-analyzer.
    fn window() -> Gui {
        Gui::new(
            &[("notes.txt", "alpha beta\ngamma delta\n")],
            Some("notes.txt"),
        )
    }

    fn rest_on_text(gui: &mut Gui) {
        // Only some text has to be under the pointer: the line it is on does not
        // matter to these tests. The window has a marks column between the line
        // numbers and the text, so the pointer has to be past both to be on text.
        gui.harness.hover_at(egui::pos2(360.0, 125.0));
        gui.harness.step();
    }

    fn run_for(gui: &mut Gui, seconds: f64) {
        let frames = (seconds * 60.0).ceil() as usize;
        for _ in 0..frames {
            gui.harness.step();
        }
    }

    fn hint_on_screen(gui: &Gui, text: &str) -> bool {
        gui.harness.query_by_label(text).is_some()
    }

    /// Answers the question the window has asked about the spot it is on.
    fn answer(gui: &mut Gui, text: &str) {
        let spot = gui
            .app()
            .state
            .hover_spot()
            .expect("the pointer is not on the text");
        gui.app_mut().state.apply_outcome(Outcome::Hover {
            path: spot.path,
            line: spot.line,
            character: spot.character,
            text: Some(text.to_owned()),
        });
        gui.settle();
    }

    #[test]
    fn switched_off_hints_do_not_follow_the_pointer() {
        // With the switch off, a pointer that rests on a symbol is not watched at
        // all: the hint that was on screen goes when the switch goes, and an answer
        // about the next rested-upon spot never reaches a hint.
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```\n---\n\nThe first letter.");
        assert!(
            hint_on_screen(&gui, "The first letter."),
            "the hint did not show before the switch went off"
        );

        // The switch is in the settings, under `Editor`, and the card standing behind the dialog does
        // not take the press meant for it: a hint is a layer of its own and it used to be the topmost
        // thing on the screen. The dialog is closed before the screen is read, because a card that is
        // not drawn has nothing to look for.
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Editor));
        gui.settle();
        gui.harness
            .get_by_label("Show hints under the pointer")
            .click();
        gui.settle();
        assert!(
            !gui.app().state.hints,
            "the switch in the settings did not turn the hints off"
        );
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();

        assert!(
            !hint_on_screen(&gui, "The first letter."),
            "the hint stayed after the switch went off"
        );
        assert!(
            gui.app().state.hover.text().is_none(),
            "the switch left an answer behind"
        );

        // A pointer that rests again is not watched: answering about it shows nothing.
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```\n---\n\nThe first letter.");
        assert!(
            !hint_on_screen(&gui, "The first letter."),
            "a switched-off hint still followed the pointer"
        );
    }

    #[test]
    fn the_hint_goes_when_the_editors_own_menu_opens_and_comes_back_when_it_closes() {
        // Andy's report (02.11): the hint stayed on screen after a right-click brought up the editor's
        // menu. The menu floats over the text, so the pointer is on the menu and not on the symbol: the
        // hint goes with the right-click, nothing new appears while the menu is there, and closing the
        // menu gives the hints back.
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```\n---\n\nThe first letter.");
        assert!(
            hint_on_screen(&gui, "The first letter."),
            "the hint did not show before the menu opened"
        );

        // The right-click lands on the text but not on the hint itself: the hint is a window and would
        // take the click, and the question here is what the *editor's* menu does to it.
        let hint = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint has no place on screen");
        let mut at = egui::pos2(315.0, 125.0);
        if hint.expand(6.0).contains(at) {
            at.y = hint.min.y - 14.0;
        }
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            gui.harness.step();
        }
        gui.settle();

        assert!(
            gui.harness.query_by_label("Copy text").is_some(),
            "the right-click did not open the editor's menu"
        );
        assert!(
            !hint_on_screen(&gui, "The first letter."),
            "the hint stayed on screen under the menu"
        );
        assert!(
            gui.app().state.hover.text().is_none(),
            "the menu left an answer behind"
        );

        // Nothing new comes while it is there: a pointer resting again must not bring it back.
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```\n---\n\nThe first letter.");
        assert!(
            !hint_on_screen(&gui, "The first letter."),
            "a hint appeared while the editor's menu was on screen"
        );

        // And closing the menu gives the hint back, so the flag is a frame's, not a latch.
        gui.harness.get_by_label("Copy text").click();
        gui.settle();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```\n---\n\nThe first letter.");
        assert!(
            hint_on_screen(&gui, "The first letter."),
            "the hint did not come back after the menu closed"
        );
    }

    #[test]
    fn nothing_is_shown_before_the_pointer_rests() {
        let mut gui = window();
        rest_on_text(&mut gui);
        answer(&mut gui, "```text\nalpha\n```");
        assert!(
            gui.app().state.hover.text().is_none(),
            "a hint was taken for a pointer that only just arrived"
        );
    }

    #[test]
    fn a_resting_pointer_shows_what_the_server_said() {
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);

        answer(&mut gui, "```text\nalpha\n```\n---\n\nThe first letter.");

        assert!(
            hint_on_screen(&gui, "alpha"),
            "the signature is not on screen"
        );
        assert!(
            hint_on_screen(&gui, "The first letter."),
            "the documentation is not on screen"
        );
    }

    #[test]
    fn the_hint_reads_its_prose_as_markdown() {
        // Servers document in Markdown. A hint that shows `**bold**` shows the source of
        // the documentation instead of the documentation.
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);

        answer(
            &mut gui,
            "```text\nalpha\n```\n---\n\nSome **bold** and `tick` text.",
        );

        assert!(
            gui.harness.query_by_label_contains("bold").is_some(),
            "the prose is not on screen"
        );
        assert!(
            gui.harness.query_by_label_contains("**").is_none(),
            "the Markdown is on screen as source"
        );
        assert!(hint_on_screen(&gui, "alpha"), "the signature is gone");
    }

    #[test]
    fn the_hint_waits_a_moment_before_it_goes_away() {
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```");
        assert!(hint_on_screen(&gui, "alpha"));

        gui.harness.remove_cursor();
        // A frame in, the pointer has left and the hint is still there: the hand needs
        // the time to cross the gap into it.
        gui.harness.step();
        assert!(
            hint_on_screen(&gui, "alpha"),
            "the hint vanished the instant the pointer left"
        );

        run_for(&mut gui, HOVER_LINGER + 0.2);
        assert!(
            !hint_on_screen(&gui, "alpha"),
            "the hint stayed after the pointer left for good"
        );
    }

    #[test]
    fn the_hint_stays_while_the_pointer_is_on_it() {
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```");
        assert!(hint_on_screen(&gui, "alpha"));

        let rect = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint is not on screen");

        // Into the hint — past it, past the linger, and it is still there to be used.
        gui.harness.hover_at(rect.center());
        run_for(&mut gui, HOVER_LINGER * 4.0);
        assert!(
            hint_on_screen(&gui, "alpha"),
            "the hint went away while the pointer was on it"
        );

        // Out of it, and the clock that was stopped starts again.
        gui.harness.remove_cursor();
        run_for(&mut gui, HOVER_LINGER + 0.2);
        assert!(
            !hint_on_screen(&gui, "alpha"),
            "the hint stayed after the pointer left it"
        );
    }

    #[test]
    fn the_hint_does_not_move_when_the_pointer_goes_onto_it() {
        // The hint is drawn after the spot under the pointer has been read, so the note that the pointer is on
        // the hint is a frame behind. On that first frame the panel still asked about the text *underneath* and
        // moved the hint to the spot it found there: a hint that jumps aside the very moment the pointer goes
        // to scroll it — and whether it jumps at all came down to the panel's geometry.
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        let body: String = (0..80)
            .map(|line| format!("- line {line} of the documentation\n"))
            .collect();
        answer(&mut gui, &format!("```text\nalpha\n```\n---\n\n{body}"));

        let before = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint is not on screen");
        gui.harness.hover_at(before.center());
        gui.settle();
        let after = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint went away when the pointer went onto it");
        assert_eq!(
            after, before,
            "the hint moved when the pointer went onto it: {before:?} then {after:?}"
        );
        assert!(
            gui.harness.query_by_label_contains("line 1 of").is_some(),
            "the hint's answer is gone"
        );
    }

    #[test]
    fn a_hint_that_fits_the_window_is_shown_whole() {
        // Scrolling is a last resort: an answer shorter than the screen is shown in full,
        // and the scroll bar appears only when the window is genuinely too short for it.
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        let body: String = (0..20)
            .map(|line| format!("- line {line} of the documentation\n"))
            .collect();
        answer(&mut gui, &format!("```text\nalpha\n```\n---\n\n{body}"));

        let hint = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint is not on screen");
        let window = gui.harness.ctx.viewport_rect();
        assert!(
            hint.height() < window.height() - 20.0,
            "the hint takes the whole window for a short answer: {hint:?}"
        );

        // The last line of the answer is inside the hint: nothing is cut off.
        let last = gui
            .harness
            .query_by_label_contains("line 19 of")
            .expect("the last line is not there")
            .rect();
        assert!(
            last.bottom() <= hint.bottom() + 0.5 && last.top() >= hint.top(),
            "the last line is outside the hint: {last:?} in {hint:?}"
        );
    }

    #[test]
    fn a_tall_hint_moves_up_instead_of_running_off_the_window() {
        // A long answer, still shorter than the window: it must be shown whole, so the
        // hint is placed where it fits — above the pointer if it has to be — rather than
        // hanging off the bottom edge with its last lines out of reach.
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        let body: String = (0..40)
            .map(|line| format!("- line {line} of the documentation\n"))
            .collect();
        answer(&mut gui, &format!("```text\nalpha\n```\n---\n\n{body}"));
        // The first frame the hint is drawn it does not know its own height; the frame
        // after it is placed where it fits.
        run_for(&mut gui, 0.1);

        let hint = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint is not on screen");
        let window = gui.harness.ctx.viewport_rect();
        assert!(
            hint.height() < window.height() - 20.0,
            "the hint takes the whole window: {hint:?}"
        );
        assert!(
            hint.top() >= window.top() && hint.bottom() <= window.bottom(),
            "the hint is not inside the window: {hint:?} in {window:?}"
        );

        let last = gui
            .harness
            .query_by_label_contains("line 39 of")
            .expect("the last line is not there")
            .rect();
        assert!(
            last.bottom() <= hint.bottom() + 0.5 && last.top() >= hint.top(),
            "the last line is outside the hint: {last:?} in {hint:?}"
        );
    }

    #[test]
    fn a_hint_beside_the_bottom_of_the_window_stays_inside_it() {
        // The pointer near the bottom of the code: an answer taller than the space below
        // it is shown in full, so it has to be placed above the pointer.
        let text: String = (0..100)
            .map(|line| format!("alpha beta {line}\n"))
            .collect();
        let mut gui = Gui::new(&[("notes.txt", &text)], Some("notes.txt"));
        gui.settle();
        gui.harness.hover_at(egui::pos2(360.0, 500.0));
        gui.harness.step();
        run_for(&mut gui, HOVER_DELAY + 0.1);
        let body: String = (0..40)
            .map(|line| format!("- line {line} of the documentation\n"))
            .collect();
        answer(&mut gui, &format!("```text\nalpha\n```\n---\n\n{body}"));
        run_for(&mut gui, 0.1);

        let hint = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint is not on screen");
        let window = gui.harness.ctx.viewport_rect();
        assert!(
            hint.top() >= window.top() && hint.bottom() <= window.bottom(),
            "the hint is not inside the window: {hint:?} in {window:?}"
        );
        let last = gui
            .harness
            .query_by_label_contains("line 39 of")
            .expect("the last line is not there")
            .rect();
        assert!(
            last.bottom() <= hint.bottom() + 0.5,
            "the last line is cut off: {last:?} in {hint:?}"
        );
    }

    #[test]
    fn the_text_under_the_hint_is_not_asked_about() {
        // The hint floats over the code, so a pointer on the hint is geometrically on a
        // symbol it cannot see. Asking about that symbol replaced the answer being read
        // with an answer about something hidden behind the hint.
        let text: String = (0..100)
            .map(|line| format!("alpha beta {line}\n"))
            .collect();
        let mut gui = Gui::new(&[("notes.txt", &text)], Some("notes.txt"));
        gui.settle();

        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```\n---\n\nfirst question");
        assert!(hint_on_screen(&gui, "first question"));

        // Onto the hint, and long enough for a question to be due.
        let rect = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint is not on screen");
        gui.harness.hover_at(rect.center());
        run_for(&mut gui, HOVER_DELAY * 3.0);

        // The answer to the symbol under the hint arrives: it must be dropped, because
        // nothing was asked about it.
        answer(&mut gui, "```text\nbeta\n```\n---\n\nsecond question");
        assert!(
            hint_on_screen(&gui, "first question"),
            "the hint being read was replaced while the pointer was on it"
        );
        assert!(
            !hint_on_screen(&gui, "second question"),
            "the text under the hint was asked about"
        );

        // Out of the hint and onto other code, and the mechanism works again.
        gui.harness.hover_at(egui::pos2(360.0, 300.0));
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\ngamma\n```\n---\n\nthird question");
        assert!(
            hint_on_screen(&gui, "third question"),
            "nothing is asked about the text once the pointer has left the hint"
        );
    }

    #[test]
    fn a_hint_too_tall_for_the_window_is_scrolled() {
        // Forty lines of documentation do not fit beside the pointer: the hint is cut
        // to the window and scrolled, not left hanging off the bottom of the screen.
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        let body: String = (0..80)
            .map(|line| format!("- line {line} of the documentation\n"))
            .collect();
        answer(&mut gui, &format!("```text\nalpha\n```\n---\n\n{body}"));

        let hint = gui
            .app()
            .state
            .hover
            .shown_rect()
            .expect("the hint is not on screen");
        let window = gui.harness.ctx.viewport_rect();
        assert!(
            hint.height() < window.height() - 20.0,
            "the hint is as tall as the window: {hint:?} in {window:?}"
        );
        assert!(
            hint.bottom() <= window.bottom(),
            "the hint runs off the bottom of the window: {hint:?} in {window:?}"
        );

        // The wheel over it scrolls what the answer hides.
        let first = gui
            .harness
            .query_by_label_contains("line 1 of")
            .expect("the first line is not there")
            .rect();
        gui.harness.hover_at(hint.center());
        gui.harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -200.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
        gui.harness.step();

        let after = gui
            .harness
            .query_by_label_contains("line 1 of")
            .expect("the first line is gone")
            .rect();
        assert!(
            after.top() < first.top(),
            "the wheel did not scroll the hint: {first:?} then {after:?}"
        );
        assert!(
            hint_on_screen(&gui, "alpha"),
            "the hint closed when it was scrolled"
        );
    }

    #[test]
    fn a_modal_takes_the_hint_away() {
        let mut gui = window();
        rest_on_text(&mut gui);
        run_for(&mut gui, HOVER_DELAY + 0.1);
        answer(&mut gui, "```text\nalpha\n```");
        assert!(hint_on_screen(&gui, "alpha"));

        gui.app_mut().state.results.open = true;
        gui.harness.step();

        assert!(
            !hint_on_screen(&gui, "alpha"),
            "the hint hangs over a modal"
        );
    }
}

/// The dim background under the other uses of the symbol under the caret.
///
/// Painted rather than built from widgets, so the checks are: a frame with the
/// ranges drawn does not panic, and the ranges do not outlive the text they were
/// measured in.
mod the_occurrence_background {
    use super::*;

    fn set_occurrences(gui: &mut Gui, ranges: &[(usize, usize)]) {
        let buffer = gui
            .app_mut()
            .state
            .active_buffer_mut()
            .expect("no open buffer");
        buffer.occurrences = ranges.to_vec();
    }

    #[test]
    fn a_range_over_cyrillic_is_drawn_without_slicing_a_character() {
        let mut gui = Gui::new(&[("a.rs", "let привет = привет;\n")], Some("a.rs"));
        let text = gui.app().state.active_buffer().unwrap().text().to_owned();
        let first = text.find("привет").unwrap();
        let last = text.rfind("привет").unwrap();
        set_occurrences(
            &mut gui,
            &[
                (first, first + "привет".len()),
                (last, last + "привет".len()),
            ],
        );

        gui.settle();
        assert!(
            gui.app().state.active_buffer().unwrap().occurrences.len() == 2,
            "the ranges were lost"
        );
    }

    #[test]
    fn a_range_that_runs_past_its_line_is_clipped() {
        let mut gui = Gui::new(&[("a.rs", "one\ntwo\n")], Some("a.rs"));
        // A range from the first line into the second: a stale answer looks like
        // this, and painting it must not run off the end of a line.
        set_occurrences(&mut gui, &[(0, 7)]);
        gui.settle();
    }

    #[test]
    fn an_edit_clears_the_ranges() {
        let mut gui = Gui::new(&[("a.rs", "alpha beta\n")], Some("a.rs"));
        set_occurrences(&mut gui, &[(0, 5)]);
        gui.settle();

        gui.harness.event(egui::Event::Text("X".to_owned()));
        gui.settle();

        assert!(
            gui.app()
                .state
                .active_buffer()
                .unwrap()
                .occurrences
                .is_empty(),
            "the ranges still point into text that has changed"
        );
    }
}

/// The rename modal: the field, then the list of what would change.
mod the_rename_modal {
    use super::*;
    use crate::ui::rename::{FileChanges, Span};

    fn preview(gui: &mut Gui) {
        gui.app_mut().state.rename.preview(
            vec![FileChanges {
                path: PathBuf::from("a.rs"),
                spans: vec![
                    Span {
                        line: 0,
                        start: 3,
                        end: 8,
                    },
                    Span {
                        line: 2,
                        start: 30,
                        end: 35,
                    },
                ],
            }],
            Vec::new(),
        );
    }

    #[test]
    fn the_field_shows_the_name_and_closes_on_escape() {
        let mut gui = Gui::new(&[("a.rs", "fn alpha() {}\n")], Some("a.rs"));
        gui.app_mut().state.rename.begin("alpha");
        gui.settle();
        assert!(
            gui.harness.query_by_label("rename alpha").is_some(),
            "the field did not appear"
        );

        gui.harness.key_press(egui::Key::Escape);
        gui.settle();

        assert!(!gui.app().state.rename.open, "Escape did not close it");
        assert!(
            gui.harness.query_by_label("rename alpha").is_none(),
            "the modal is still on screen"
        );
    }

    #[test]
    fn the_preview_lists_the_places_before_anything_is_written() {
        let mut gui = Gui::new(&[("a.rs", "fn alpha() {}\n")], Some("a.rs"));
        gui.app_mut().state.rename.begin("alpha");
        gui.app_mut().state.rename.name = "beta".to_owned();
        preview(&mut gui);
        gui.settle();

        assert!(
            gui.harness.query_by_label("alpha → beta").is_some(),
            "the preview does not say what the rename would do"
        );
        assert!(
            gui.harness.query_by_label("2 uses in 1 file").is_some(),
            "the extent is not on screen"
        );
        assert!(
            gui.app()
                .state
                .active_buffer()
                .unwrap()
                .text()
                .contains("alpha"),
            "the text changed while the preview was on screen"
        );
    }

    #[test]
    fn escape_on_the_preview_writes_nothing() {
        let mut gui = Gui::new(&[("a.rs", "fn alpha() {}\n")], Some("a.rs"));
        gui.app_mut().state.rename.begin("alpha");
        gui.app_mut().state.rename.name = "beta".to_owned();
        preview(&mut gui);
        gui.settle();

        gui.harness.key_press(egui::Key::Escape);
        gui.settle();

        assert!(!gui.app().state.rename.open);
        assert!(
            gui.app()
                .state
                .active_buffer()
                .unwrap()
                .text()
                .contains("alpha"),
            "Escape renamed something"
        );
    }
}

/// The tab strip of a file that lives outside the project.
mod the_external_tab {
    use super::*;

    #[test]
    fn the_tab_says_which_mod_rs_it_is() {
        let mut gui = Gui::new(&[("a.rs", "one\n")], Some("a.rs"));
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(outside.path().join("block")).unwrap();
        let top = outside.path().join("mod.rs");
        let nested = outside.path().join("block").join("mod.rs");
        std::fs::write(&top, "top\n").unwrap();
        std::fs::write(&nested, "nested\n").unwrap();

        gui.app_mut().state.open_file(&top);
        gui.app_mut().state.open_file(&nested);
        gui.settle();

        let labels: Vec<String> = [&top, &nested]
            .iter()
            .map(|path| {
                crate::state::tab_title(path, gui.app().state.project.as_ref().map(|p| p.root()))
            })
            .collect();
        assert_ne!(labels[0], labels[1]);
        for label in &labels {
            assert!(
                gui.harness.query_by_label(label).is_some(),
                "the tab {label} is not on screen"
            );
        }
    }
}

/// The terminal tab in the strip.
mod the_terminal_tab {
    use super::*;

    #[test]
    fn the_terminal_tab_is_in_the_layout_and_really_starts() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab is in the layout");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        gui.settle();

        assert_eq!(
            gui.app().state.terminal.error,
            None,
            "the tab drew but no shell started"
        );
        assert!(
            gui.app().state.terminal.is_alive(),
            "the shell behind the tab is not running"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// The terminal stops what it runs, walks its scrollback, and keeps the keyboard where a person
/// has just put their eyes.
mod the_terminal_stops_and_scrolls {
    use super::*;
    use std::time::{Duration, Instant};

    fn terminal_in_front(gui: &mut Gui) -> egui::Rect {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab is in the layout");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        gui.settle();
        assert_eq!(gui.app().state.terminal.error, None, "no shell started");
        gui.app_mut().state.terminal.focused = true;
        gui.settle();
        gui.app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was not drawn")
    }

    /// Draws frames until the screen holds `needle`, or gives up after twenty seconds.
    fn wait_for_screen(gui: &mut Gui, needle: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            gui.settle();
            if gui.app().state.terminal.contents().contains(needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn ctrl_c_reaches_the_program_in_front() {
        // `Ctrl`+`C` never arrives as a key: the backend turns it into a copy event, because
        // `is_copy_command` asks `modifiers.command`, and on Linux that is `Ctrl`. The terminal
        // answered the copy instead of sending byte 3, so a foreground job kept running — which is
        // what a person reports as "Ctrl-C does not work and the program does not stop".
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_in_front(&mut gui);

        gui.app_mut().state.terminal.write(b"sleep 300\n").unwrap();
        std::thread::sleep(Duration::from_millis(400));
        gui.settle();

        gui.harness.event(egui::Event::Copy);
        gui.settle();
        gui.settle();
        // The interrupt flushes whatever was typed before it; give the shell the moment it needs to
        // come back to its prompt before anything else is written.
        std::thread::sleep(Duration::from_millis(300));

        gui.app_mut()
            .state
            .terminal
            .write(b"echo AFTER-THE-INTERRUPT\n")
            .unwrap();
        assert!(
            wait_for_screen(&mut gui, "AFTER-THE-INTERRUPT"),
            "nothing came back from the shell after Ctrl-C"
        );
        let screen = gui.app().state.terminal.contents();
        // The line typed is echoed by the terminal driver whether or not it runs; only a command the
        // shell actually *executed* leaves its output on a line of its own.
        assert!(
            screen
                .lines()
                .any(|line| line.trim() == "AFTER-THE-INTERRUPT"),
            "the shell never ran the command after Ctrl-C, so the interrupt did not reach it\n{screen}"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn ctrl_x_reaches_the_terminal_as_its_own_byte() {
        // `Ctrl`+`X` is handed over as a cut event, and with nothing to cut here the shell is given
        // byte 24. It is not the interrupt (that is `Ctrl`+`C`) — it is the cancel the terminal
        // driver acts on — so what a check can see is that the byte arrived at the terminal at all:
        // the driver echoes a control character as `^X`.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_in_front(&mut gui);
        // A program that reads nothing: the shell is not at its prompt while this runs, so nothing
        // typed can be run by mistake and the bytes land in the terminal's own line.
        gui.app_mut().state.terminal.write(b"sleep 300\n").unwrap();
        std::thread::sleep(Duration::from_millis(400));
        gui.settle();

        gui.harness.event(egui::Event::Cut);
        gui.settle();
        gui.settle();

        let screen = gui.app().state.terminal.contents();
        assert!(
            screen.contains("^X"),
            "Ctrl-X never reached the terminal: nothing was written for it\n{screen}"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn the_wheel_walks_the_scrollback() {
        // A shell prompt has no use for the wheel, and the wheel used to vanish there: a person who
        // scrolled back saw nothing move. Three lines a notch, and scrolling down ends on the living
        // screen rather than below it.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = terminal_in_front(&mut gui);
        gui.app_mut().state.terminal.write(b"seq 1 200\n").unwrap();
        assert!(
            wait_for_screen(&mut gui, "200"),
            "the shell printed nothing worth scrolling"
        );

        gui.harness.event(egui::Event::PointerMoved(rect.center()));
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.view(),
            0,
            "the view stood above the living screen before anything was scrolled"
        );

        // A mouse wheel reports **lines**: `delta.y` is ±1 for one notch. Reading that as points was
        // why the wheel did nothing on a real mouse while the checks (which sent points) were green.
        let wheel = |unit: egui::MouseWheelUnit, delta: f32| egui::Event::MouseWheel {
            unit,
            delta: egui::vec2(0.0, delta),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };
        gui.harness.event(wheel(egui::MouseWheelUnit::Line, 1.0));
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.view(),
            3,
            "one notch of the wheel did not move the view by three lines"
        );

        // A touchpad reports points: about a notch's worth of pixels is a notch here too.
        gui.harness.event(wheel(egui::MouseWheelUnit::Point, 40.0));
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.view(),
            6,
            "a touchpad notch did not move the view by three lines"
        );

        gui.harness.event(wheel(egui::MouseWheelUnit::Line, -3.0));
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.view(),
            0,
            "scrolling down did not come back to the living screen"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn the_wheel_is_the_programs_when_the_program_asked_for_it() {
        // `less` and `vim` scroll themselves, and a view that moved under them would show rows they
        // never wrote: with mouse reporting on, the wheel is theirs.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = terminal_in_front(&mut gui);
        gui.app_mut().state.terminal.write(b"seq 1 200\n").unwrap();
        assert!(
            wait_for_screen(&mut gui, "200"),
            "the shell printed nothing"
        );
        // As `less` does when it starts.
        gui.app_mut()
            .state
            .terminal
            .write(b"printf '\\033[?1000h'\n")
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !gui.app().state.terminal.mouse_enabled() {
            gui.settle();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            gui.app().state.terminal.mouse_enabled(),
            "the program never got its mouse reporting turned on"
        );

        gui.harness.event(egui::Event::PointerMoved(rect.center()));
        gui.settle();
        gui.harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 40.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.view(),
            0,
            "the view moved under a program that scrolls itself"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn choosing_another_session_takes_the_keyboard() {
        // The press that picks a session lands on the strip, outside the canvas — which the canvas
        // reads as "the keys are not mine". A session picked is a session typed into, so the keys
        // follow the person's choice.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_in_front(&mut gui);
        gui.app_mut().state.terminal.new_pane();
        gui.settle();
        assert_eq!(gui.app().state.terminal.active_pane(), 1);

        // The keyboard taken away, the way a click in the editor takes it away.
        gui.app_mut().state.terminal.focused = false;
        gui.settle();

        gui.harness.get_by_label("Terminal 1").click();
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.active_pane(),
            0,
            "the session was not switched"
        );
        assert!(
            gui.app().state.terminal.focused,
            "the session was switched and the keyboard stayed with nobody"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// Typing with the terminal focused belongs to the shell and to nobody else.
mod the_terminal_owns_its_keys {
    use super::*;

    fn terminal_tab_active(gui: &mut Gui) {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab is in the layout");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        gui.settle();
        assert_eq!(gui.app().state.terminal.error, None);
    }

    #[test]
    fn the_terminal_takes_the_keys_the_moment_its_tab_comes_up() {
        // Coming to the terminal is coming to the keyboard: the tab that has just come to
        // the front holds the keys without being clicked first. A person who switches to a
        // terminal means to type in it, and a frame spent typing into a file instead is a
        // word in the wrong place.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_tab_active(&mut gui);
        assert!(
            gui.app().state.terminal.focused,
            "the terminal came to the front and did not take the keyboard"
        );
    }

    #[test]
    fn a_letter_typed_there_does_not_appear_in_the_editor() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_tab_active(&mut gui);
        gui.app_mut().state.terminal.focused = true;

        gui.harness.event(egui::Event::Text("zzz".to_owned()));
        gui.settle();

        let editor = gui
            .app()
            .state
            .active_buffer()
            .expect("the editor still holds a.rs")
            .text()
            .to_owned();
        assert_eq!(
            editor, "fn a() {}\n",
            "the terminal's typing went into the editor as well"
        );
    }

    #[test]
    fn a_click_in_the_editor_gives_the_keyboard_back() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_tab_active(&mut gui);
        gui.app_mut().state.terminal.focused = true;
        gui.settle();
        assert!(gui.app().state.terminal.focused);

        // A press outside the terminal is a person going back to the code.
        let at = egui::pos2(400.0, 200.0);
        gui.harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.settle();
        assert!(
            !gui.app().state.terminal.focused,
            "the terminal kept the keyboard after a click outside it"
        );

        gui.harness.event(egui::Event::Text("y".to_owned()));
        gui.settle();
        assert!(
            gui.app()
                .state
                .active_buffer()
                .unwrap()
                .text()
                .contains('y'),
            "the letter did not reach the editor: {:?}",
            gui.app().state.active_buffer().unwrap().text()
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_hidden_terminal_does_not_keep_the_keyboard() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_tab_active(&mut gui);
        gui.app_mut().state.terminal.focused = true;
        gui.settle();
        assert!(gui.app().state.terminal.focused);

        // The tab is taken out of the dock, so the panel is never drawn again.
        let terminal = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.remove_tab(terminal);
        gui.settle();
        gui.settle();

        assert!(
            !gui.app().state.terminal.focused,
            "a terminal that is not on screen kept the keyboard"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_command_typed_there_runs_in_the_shell() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        terminal_tab_active(&mut gui);
        gui.app_mut().state.terminal.focused = true;

        gui.harness
            .event(egui::Event::Text("echo tty-ok".to_owned()));
        gui.harness.key_press(egui::Key::Enter);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut seen = false;
        while std::time::Instant::now() < deadline {
            gui.settle();
            if gui.app().state.terminal.contents().contains("tty-ok") {
                seen = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert!(
            seen,
            "the shell never ran what was typed: {:?}",
            gui.app().state.terminal.contents()
        );
        assert_eq!(
            gui.app().state.active_buffer().unwrap().text(),
            "fn a() {}\n",
            "the command was typed into the editor too"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// The keyboard really changes hands when the pointer does.
mod the_terminal_click {
    use super::*;

    #[test]
    fn the_terminal_gives_every_session_a_window_to_ask_for_a_frame() {
        // The reader thread is what makes new output appear, and only a frame knows which window is drawing
        // it. What this looked like without the ask: the terminal moved only while the mouse passed over it.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::F12);
        gui.settle();

        let watched: Vec<bool> = gui
            .app()
            .state
            .terminal
            .sessions()
            .map(|session| session.is_watched())
            .collect();
        assert!(
            !watched.is_empty(),
            "the terminal started no session at all"
        );
        assert!(
            watched.iter().all(|told| *told),
            "a session of the terminal has nobody to ask for a frame: {watched:?}"
        );
    }

    #[test]
    fn a_click_into_the_panel_puts_the_shell_in_charge() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        // The tab came up holding the keyboard by itself — that is what coming to the
        // terminal means (`the_terminal_owns_its_keys` walks that road). What the click
        // proves is the other half: a pointer landing inside the panel leaves the panel in
        // charge, and typing goes to the shell.
        assert!(
            gui.app().state.terminal.focused,
            "the terminal came to the front and did not take the keyboard"
        );

        gui.harness.event(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.settle();
        assert!(
            gui.app().state.terminal.focused,
            "a click inside the terminal did not give it the keyboard"
        );

        gui.harness
            .event(egui::Event::Text("echo clicked-ok".to_owned()));
        gui.harness.key_press(egui::Key::Enter);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut seen = false;
        while std::time::Instant::now() < deadline {
            gui.settle();
            if gui.app().state.terminal.contents().contains("clicked-ok") {
                seen = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert!(seen, "the shell did not run the typed command");
        assert_eq!(
            gui.app().state.active_buffer().unwrap().text(),
            "fn a() {}\n",
            "the command was also typed into the editor"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// A program that asks for the application cursor keys and gets them.
///
/// This is the `mc` case end to end: egui's key events, the panel, the mapping and
/// the pseudo-terminal. The terminal driver echoes what reaches it, so the screen
/// says exactly which bytes were sent.
mod the_terminal_keys {
    use super::*;
    use std::time::{Duration, Instant};

    fn focused_terminal(gui: &mut Gui) {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        gui.harness.event(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.settle();
        assert!(gui.app().state.terminal.focused, "the panel took no focus");
    }

    fn type_text(gui: &mut Gui, text: &str) {
        gui.harness.event(egui::Event::Text(text.to_owned()));
        gui.settle();
    }

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen: {:?}",
            gui.app().state.terminal.contents()
        );
    }

    /// Asks the terminal for the application cursor keys and hands the keyboard to
    /// `cat -v`, which makes the driver's echo the only thing on screen.
    fn ask_for_the_application_mode(gui: &mut Gui) {
        focused_terminal(gui);
        type_text(gui, "printf '\\033[?1h'; cat -v\n");
        wait_until(gui, "the program to ask for the mode", |gui| {
            gui.app().state.terminal.application_cursor()
        });
    }

    #[test]
    fn an_arrow_arrives_in_the_form_the_program_asked_for() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        ask_for_the_application_mode(&mut gui);

        gui.harness.key_press(egui::Key::ArrowDown);
        wait_until(&mut gui, "the arrow to be echoed", |gui| {
            gui.app().state.terminal.contents().contains("^[OB")
        });
        let screen = gui.app().state.terminal.contents();
        assert!(
            !screen.contains("^[[B"),
            "the plain form was sent as well: {screen:?}"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_function_key_arrives_as_its_sequence() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        ask_for_the_application_mode(&mut gui);

        gui.harness.key_press(egui::Key::F5);
        wait_until(&mut gui, "F5 to be echoed", |gui| {
            gui.app().state.terminal.contents().contains("^[[15~")
        });
        let screen = gui.app().state.terminal.contents();
        assert!(
            gui.app().state.active_buffer().unwrap().text() == "fn a() {}\n",
            "the function key was also typed into the file: {screen:?}"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// The bottom of the window is one strip of tabs, not two panes side by side.
mod the_bottom_strip_tabs {
    use super::*;

    fn terminal_path(gui: &Gui) -> egui_stack::TabPath {
        gui.app()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab")
    }

    #[test]
    fn the_panels_are_tabs_of_one_leaf() {
        let gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let problems = gui
            .app()
            .dock
            .find_tab(&crate::ui::Tab::Problems)
            .expect("the problems tab");
        assert_eq!(
            problems.node_path(),
            terminal_path(&gui).node_path(),
            "the panels are still in separate panes"
        );
    }

    #[test]
    fn only_the_tab_in_front_is_drawn() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        assert!(
            !gui.app().state.terminal.shown,
            "the terminal was drawn behind the problems"
        );

        let path = terminal_path(&gui);
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        gui.settle();
        assert!(
            gui.app().state.terminal.shown,
            "the terminal was not drawn after its tab came to the front"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn the_front_tab_uses_the_whole_width() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let path = terminal_path(&gui);
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        let window = gui.harness.ctx.viewport_rect();
        println!("terminal {:?} of window {:?}", rect, window);
        assert!(
            rect.width() > window.width() * 0.95,
            "the terminal is {:.0} of {:.0} wide: it still shares the strip",
            rect.width(),
            window.width()
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// A panel is opened by bringing its tab forward.
mod opening_a_panel {
    use super::*;

    #[test]
    fn alt_f12_brings_the_terminal_forward() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        assert!(
            !gui.app().state.terminal.shown,
            "the terminal was in front before the shortcut"
        );

        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::F12);
        gui.settle();
        gui.settle();
        assert!(
            gui.app().state.terminal.shown,
            "Alt+F12 did not bring the terminal tab forward"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn the_editor_section_switches_the_hints() {
        // The hints are a switch of the project, and a menu that looks like it changes the whole window
        // is the wrong place for one: it stands in the settings, under `Editor`.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        assert!(gui.app().state.hints, "the hints start off");

        gui.harness.get_by_label("View").click();
        gui.settle();
        assert!(
            gui.harness.query_by_label("Show hints").is_none(),
            "the hints are still a line of the View menu"
        );
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();

        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Editor));
        gui.settle();
        gui.harness
            .get_by_label("Show hints under the pointer")
            .click();
        gui.settle();

        assert!(
            !gui.app().state.hints,
            "the switch in the settings did not turn the hints off"
        );
    }

    #[test]
    fn the_panels_menu_names_every_panel() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        assert!(
            gui.harness.query_by_label("Panels").is_some(),
            "no Panels menu"
        );

        // Every panel the window has is a line of the menu, on or off: a panel that is not
        // listed by name can only be reached by remembering its shortcut, and visibility that
        // is a shortcut for some and a blank for the rest is not a visibility at all.
        gui.harness.get_by_label("Panels").click();
        gui.settle();
        for tab in Tab::ALL {
            let label = match tab.shortcut() {
                Some(key) => format!("{}\t{key}", tab.title()),
                None => tab.title().to_owned(),
            };
            assert!(
                gui.harness.query_all_by_label(&label).next().is_some(),
                "the Panels menu has no line for {}",
                tab.title()
            );
        }
        // The View menu keeps the switches that change how a file is read, and no panel: a panel
        // is not a way of looking at a file, and it was the one line there that could empty half
        // the window. The menu of panels has to be closed first: the labels of an open menu are
        // on screen wherever they were written from.
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        gui.harness.get_by_label("View").click();
        gui.settle();
        for gone in ["Agent\tAlt+0", "Terminal\tAlt+F12"] {
            assert!(
                gui.harness.query_all_by_label(gone).next().is_none(),
                "{} is still a line of the View menu",
                gone
            );
        }
    }
}

/// Clicks belong to the program when the program asked for them.
mod the_terminal_mouse {
    use super::*;
    use std::time::{Duration, Instant};

    fn focus(gui: &mut Gui) -> egui::Rect {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        gui.harness.event(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.event(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        gui.settle();
        rect
    }

    fn click(gui: &mut Gui, pos: egui::Pos2) {
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        gui.settle();
    }

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen: {:?}",
            gui.app().state.terminal.contents()
        );
    }

    #[test]
    fn a_click_reaches_a_program_that_asked_for_the_mouse() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = focus(&mut gui);
        gui.harness.event(egui::Event::Text(
            "printf '\\033[?1000h\\033[?1006h'; cat -v\n".to_owned(),
        ));
        gui.settle();
        wait_until(&mut gui, "the program to ask for the mouse", |gui| {
            gui.app().state.terminal.mouse_enabled()
        });

        click(&mut gui, rect.center());
        wait_until(&mut gui, "the click to be reported", |gui| {
            gui.app().state.terminal.contents().contains("^[[<0;")
        });
        let screen = gui.app().state.terminal.contents();
        assert!(
            screen.contains("M"),
            "the report has no final letter: {screen:?}"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_click_at_a_plain_prompt_sends_nothing() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = focus(&mut gui);
        assert!(
            !gui.app().state.terminal.mouse_enabled(),
            "a bare shell asked for the mouse"
        );
        let before = gui.app().state.terminal.contents();
        click(&mut gui, rect.center());
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.contents(),
            before,
            "a click changed the screen of a program that asked for nothing"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// `Shift` is the terminal's own mouse button: it picks text even out of a program
/// that wants the mouse for itself.
mod the_terminal_selection {
    use super::*;
    use std::time::{Duration, Instant};

    fn open_terminal(gui: &mut Gui) -> egui::Rect {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        gui.harness.event(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.event(egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        gui.settle();
        rect
    }

    fn type_text(gui: &mut Gui, text: &str) {
        gui.harness.event(egui::Event::Text(text.to_owned()));
        gui.settle();
    }

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen: {:?}",
            gui.app().state.terminal.contents()
        );
    }

    /// A point in the middle of a cell of the panel.
    fn at(gui: &Gui, rect: egui::Rect, column: u16, row: u16) -> egui::Pos2 {
        let (cols, rows) = gui.app().state.terminal.size();
        let cell = egui::vec2(rect.width() / cols as f32, rect.height() / rows as f32);
        rect.left_top() + egui::vec2((column as f32 + 0.5) * cell.x, (row as f32 + 0.5) * cell.y)
    }

    /// The row of the screen that holds a line, as `contents()` numbers them.
    fn row_of(gui: &Gui, needle: &str) -> u16 {
        gui.app()
            .state
            .terminal
            .contents()
            .lines()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("{needle} is not on the screen")) as u16
    }

    fn drag(gui: &mut Gui, from: egui::Pos2, to: egui::Pos2, shift: bool) {
        let modifiers = if shift {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        };
        // A real `Shift` is held down for the whole drag, so it is in the input state
        // of that frame and not only in the events.
        gui.harness.event(egui::Event::ModifiersChanged(modifiers));
        gui.harness.event(egui::Event::PointerMoved(from));
        gui.harness.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        });
        gui.settle();
        gui.harness.event(egui::Event::PointerMoved(to));
        gui.settle();
        gui.harness.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        });
        gui.settle();
        gui.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    }

    #[test]
    fn a_key_handed_to_the_shell_lights_the_cursor() {
        // The rule is a pure function, but this is the end of the chain that feeds it: a stroke that
        // reaches the shell has to leave a mark, or the cursor blinks right through a person's typing.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        open_terminal(&mut gui);
        assert!(
            gui.app().state.terminal.last_key_at().is_none(),
            "a terminal nobody has typed in is not working"
        );

        type_text(&mut gui, "echo lit\n");
        assert!(
            gui.app().state.terminal.last_key_at().is_some(),
            "a keystroke that reached the shell left no mark, so the cursor would blink through it"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_click_without_a_drag_picks_nothing_out() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        type_text(&mut gui, "echo click-me\n");
        wait_until(&mut gui, "the output to arrive", |gui| {
            gui.app().state.terminal.contents().contains("click-me")
        });
        let row = row_of(&gui, "click-me");
        let cell = at(&gui, rect, 3, row);

        // Press and release on one cell, with the pointer never moving: the click is the program's,
        // and nothing is picked out. A single lit cell reads as a selection nobody asked for.
        // The pointer arrives at the cell and then presses and releases there: without the arrival
        // egui has no position for the click and nothing reaches the pane at all.
        gui.harness.event(egui::Event::PointerMoved(cell));
        gui.settle();
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: cell,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            gui.settle();
        }
        assert!(
            gui.app().state.terminal.selection().is_none(),
            "a click that never moved left a selection behind"
        );

        // And a drag over the same text does pick it out, so the press did begin one.
        let further = at(&gui, rect, 7, row);
        drag(&mut gui, cell, further, false);
        assert!(
            gui.app().state.terminal.selection().is_some(),
            "the drag that followed picked nothing out"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn the_copy_keys_and_the_menu_both_copy_the_terminal_selection() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        type_text(&mut gui, "echo copy-me\n");
        wait_until(&mut gui, "the output to arrive", |gui| {
            gui.app().state.terminal.contents().contains("copy-me")
        });
        let row = row_of(&gui, "copy-me");
        let line = gui
            .app()
            .state
            .terminal
            .contents()
            .lines()
            .find(|line| line.contains("copy-me"))
            .expect("the line is on the screen")
            .trim_end()
            .to_owned();
        let from = at(&gui, rect, 0, row);
        let to = at(
            &gui,
            rect,
            (line.chars().count() as u16).saturating_sub(1),
            row,
        );

        let copied = |gui: &Gui| {
            gui.harness
                .output()
                .platform_output
                .commands
                .iter()
                .find_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                })
        };

        drag(&mut gui, from, to, false);
        assert!(
            gui.app().state.terminal.selection().is_some(),
            "nothing was selected"
        );

        // `Ctrl+Insert`, the habit the editor already answers.
        gui.harness.event(egui::Event::Key {
            key: egui::Key::Insert,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        });
        gui.harness.step();
        assert_eq!(
            copied(&gui).as_deref(),
            Some(line.as_str()),
            "Ctrl+Insert did not copy the terminal's selection"
        );

        // And the menu's own item, from the right-click on the canvas.
        gui.harness.event(egui::Event::PointerMoved(to));
        gui.settle();
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            gui.settle();
        }
        assert!(
            gui.harness.query_by_label_contains("Copy text").is_some(),
            "the terminal's right-click offered no menu"
        );
        // The command lives in the output of the frame that made it, so it is read before any
        // further frame runs over it.
        // The menu item is clicked by hand, at its own rectangle: a click that never reaches the
        // item is not a click on it.
        let item = gui.harness.get_by_label("Copy text").rect().center();
        gui.harness.event(egui::Event::PointerMoved(item));
        gui.settle();
        let item = gui.harness.get_by_label("Copy text").rect().center();
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: item,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        // The events are queued: without a frame they are never read.
        gui.harness.step();
        assert_eq!(
            copied(&gui).as_deref(),
            Some(line.as_str()),
            "the menu's Copy text did not copy the terminal's selection"
        );
        // And a right-click is not a reason to lose what was picked out.
        assert!(
            gui.app().state.terminal.selection().is_some(),
            "the right-click took the terminal's selection away"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_shift_drag_picks_the_text_and_leaves_the_program_alone() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        type_text(&mut gui, "printf '\\033[?1000h\\033[?1006h'; cat -v\n");
        wait_until(&mut gui, "the program to ask for the mouse", |gui| {
            gui.app().state.terminal.mouse_enabled()
        });
        let before = gui.app().state.terminal.contents();

        let row = row_of(&gui, "cat -v");
        let (from, to) = (at(&gui, rect, 2, row), at(&gui, rect, 6, row));
        drag(&mut gui, from, to, true);
        assert!(
            gui.app().state.terminal.selection().is_some(),
            "shift+drag selected nothing"
        );
        assert_eq!(
            gui.app().state.terminal.contents(),
            before,
            "the click reached a program that was told to keep its hands off"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_drag_picks_a_line_and_ctrl_shift_c_copies_it() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        // The output differs from the command line itself, so waiting for it
        // cannot be satisfied by the echo of what was typed.
        type_text(
            &mut gui,
            "printf '\\none two\\nthree four\\n' | tr a-z A-Z\n",
        );
        wait_until(&mut gui, "the text to be on the screen", |gui| {
            gui.app().state.terminal.contents().contains("THREE FOUR")
        });

        let top = row_of(&gui, "ONE TWO");
        let (from, to) = (at(&gui, rect, 0, top), at(&gui, rect, 10, top + 1));
        drag(&mut gui, from, to, false);
        let text = gui
            .app()
            .state
            .terminal
            .selected_text()
            .expect("the drag picked nothing");
        assert_eq!(text, "ONE TWO\nTHREE FOUR", "picked the wrong cells");

        assert!(
            gui.app().state.terminal.focused,
            "the terminal did not have the keyboard"
        );
        gui.harness.event(egui::Event::Key {
            key: egui::Key::C,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        });
        // The clipboard command lives in the output of the frame that asked for it, and
        // every further frame would replace it.
        gui.harness.step();
        let copied = gui
            .harness
            .output()
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
        assert_eq!(
            copied.as_deref(),
            Some("ONE TWO\nTHREE FOUR"),
            "Ctrl+Shift+C did not copy the selection"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// `Ctrl+Insert` copies in the terminal too, the same chord the editor uses.
mod the_terminal_copy_chord {
    use super::*;
    use std::time::{Duration, Instant};

    fn open_terminal(gui: &mut Gui) -> egui::Rect {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        gui.settle();
        rect
    }

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen: {:?}",
            gui.app().state.terminal.contents()
        );
    }

    fn copied(gui: &Gui) -> Option<String> {
        gui.harness
            .output()
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
    }

    #[test]
    fn ctrl_insert_copies_the_selection_and_sends_nothing_to_the_shell() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        gui.harness.event(egui::Event::Text(
            "printf '\\none two\\nthree four\\n' | tr a-z A-Z\n".to_owned(),
        ));
        gui.settle();
        wait_until(&mut gui, "the text to be on the screen", |gui| {
            gui.app().state.terminal.contents().contains("THREE FOUR")
        });
        let (cols, rows) = gui.app().state.terminal.size();
        let cell = egui::vec2(rect.width() / cols as f32, rect.height() / rows as f32);
        let row = gui
            .app()
            .state
            .terminal
            .contents()
            .lines()
            .position(|line| line.contains("ONE TWO"))
            .expect("ONE TWO is on the screen") as u16;
        let point = |column: u16, row: u16| {
            rect.left_top()
                + egui::vec2((column as f32 + 0.5) * cell.x, (row as f32 + 0.5) * cell.y)
        };
        // A plain drag picks the text: no program here asked for the mouse.
        let press = |gui: &mut Gui, pos, pressed: bool| {
            gui.harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            gui.settle();
        };
        gui.harness.event(egui::Event::PointerMoved(point(0, row)));
        press(&mut gui, point(0, row), true);
        gui.harness
            .event(egui::Event::PointerMoved(point(10, row + 1)));
        gui.settle();
        press(&mut gui, point(10, row + 1), false);
        assert_eq!(
            gui.app().state.terminal.selected_text().as_deref(),
            Some("ONE TWO\nTHREE FOUR")
        );
        let before = gui.app().state.terminal.contents();

        gui.harness.input_mut().events.push(egui::Event::Key {
            key: egui::Key::Insert,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        });
        gui.harness.step();
        assert_eq!(
            copied(&gui).as_deref(),
            Some("ONE TWO\nTHREE FOUR"),
            "Ctrl+Insert did not copy the selection"
        );
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.contents(),
            before,
            "the copy chord was typed into the shell"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// `Shift+Insert` puts the clipboard into the terminal, as it does in the editor.
mod the_terminal_paste_chord {
    use super::*;
    use std::time::{Duration, Instant};

    fn open_terminal(gui: &mut Gui) -> egui::Rect {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        gui.settle();
        rect
    }

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen: {:?}",
            gui.app().state.terminal.contents()
        );
    }

    #[test]
    fn shift_insert_asks_for_the_clipboard_and_types_it_into_the_shell() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        open_terminal(&mut gui);

        gui.harness.input_mut().events.push(egui::Event::Key {
            key: egui::Key::Insert,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        });
        gui.harness.step();
        let asked = gui
            .harness
            .output()
            .viewport_output
            .values()
            .flat_map(|viewport| viewport.commands.iter())
            .any(|command| matches!(command, egui::ViewportCommand::RequestPaste));
        assert!(
            asked,
            "Shift+Insert did not ask the backend for the clipboard"
        );
        // The shell writes its prompt on its own, so a whole-content comparison would be
        // comparing the shell with itself. What the chord must not leave behind is the
        // Insert key's own sequence (`ESC [ 2 ~`), which is what a key sent to the shell
        // would look like.
        assert!(
            !gui.app().state.terminal.contents().contains("[2~"),
            "the paste chord was typed into the shell as a key sequence"
        );

        // What the backend sends back once it has read the clipboard.
        gui.harness
            .input_mut()
            .events
            .push(egui::Event::Paste("echo $((6*7))\n".to_owned()));
        gui.harness.step();
        wait_until(&mut gui, "the pasted command to run", |gui| {
            gui.app().state.terminal.contents().contains("42")
        });
        gui.app_mut().state.terminal.restart();
    }
}

/// More than one shell in the panel: a strip of sessions above the screen.
mod the_terminal_sessions {
    use super::*;
    use std::time::{Duration, Instant};

    fn open_terminal(gui: &mut Gui) -> egui::Rect {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        click_grid(gui, rect);
        rect
    }

    /// A click in the middle of the screen, which also takes the keyboard.
    fn click_grid(gui: &mut Gui, rect: egui::Rect) {
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        gui.settle();
    }

    fn run(gui: &mut Gui, command: &str) {
        gui.harness.event(egui::Event::Text(format!("{command}\n")));
        gui.settle();
    }

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen: {:?}",
            gui.app().state.terminal.contents()
        );
    }

    fn press(gui: &mut Gui, label: &str) {
        gui.harness.get_by_label(label).click();
        gui.settle();
    }

    #[test]
    fn the_plus_opens_a_second_shell_of_its_own() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        assert_eq!(gui.app().state.terminal.pane_count(), 1);
        run(&mut gui, "echo FIRST-MARK");
        wait_until(&mut gui, "the first shell to answer", |gui| {
            gui.app().state.terminal.contents().contains("FIRST-MARK")
        });

        press(&mut gui, "+");
        assert_eq!(
            gui.app().state.terminal.pane_count(),
            2,
            "the plus did not open a session"
        );
        assert!(
            gui.harness.query_by_label("Terminal 2").is_some(),
            "the second session has no tab"
        );
        assert!(
            !gui.app().state.terminal.contents().contains("FIRST-MARK"),
            "the new session shows the old one's screen"
        );

        // Its own shell, in its own state.
        click_grid(&mut gui, rect);
        run(&mut gui, "echo SECOND-MARK");
        wait_until(&mut gui, "the second shell to answer", |gui| {
            gui.app().state.terminal.contents().contains("SECOND-MARK")
        });

        press(&mut gui, "Terminal 1");
        assert_eq!(gui.app().state.terminal.active_pane(), 0);
        assert!(
            gui.app().state.terminal.contents().contains("FIRST-MARK"),
            "the first session lost its screen"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn the_cross_closes_a_session_and_its_shell() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        open_terminal(&mut gui);
        press(&mut gui, "+");
        assert_eq!(gui.app().state.terminal.pane_count(), 2);

        // The cross of the first session is the first one on the strip.
        let crosses = gui.harness.query_all_by_label("×").count();
        assert_eq!(crosses, 2, "every session needs its cross");
        gui.harness
            .query_all_by_label("×")
            .next()
            .expect("a cross")
            .click();
        gui.settle();
        assert_eq!(gui.app().state.terminal.pane_count(), 1);
        assert_eq!(gui.app().state.terminal.active_pane(), 0);
        assert!(
            gui.harness.query_by_label("Terminal 2").is_none(),
            "the closed session still has a tab"
        );
        assert!(
            gui.harness.query_by_label("Terminal 1").is_some(),
            "the remaining session lost its tab"
        );
        gui.app_mut().state.terminal.restart();
    }
}

/// A link in the terminal: `Ctrl+Click` opens it, a plain click does not.
mod the_terminal_links {
    use super::*;
    use std::time::{Duration, Instant};

    fn open_terminal(gui: &mut Gui) -> egui::Rect {
        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        gui.settle();
        rect
    }

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen: {:?}",
            gui.app().state.terminal.contents()
        );
    }

    /// The point in the middle of the cell where `needle` starts on its row.
    fn point_of(gui: &Gui, rect: egui::Rect, needle: &str) -> egui::Pos2 {
        let contents = gui.app().state.terminal.contents();
        // The last line, not the first: the shell echoes the command it ran, and the
        // output that matters comes below the echo.
        let (row, line) = contents
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(needle))
            .last()
            .expect("the text is on the screen");
        let column = line.find(needle).expect("the text is on its line");
        let (cols, rows) = gui.app().state.terminal.size();
        let cell = egui::vec2(rect.width() / cols as f32, rect.height() / rows as f32);
        rect.left_top() + egui::vec2((column as f32 + 1.0) * cell.x, (row as f32 + 0.5) * cell.y)
    }

    fn ctrl_click(gui: &mut Gui, at: egui::Pos2) -> egui::FullOutput {
        gui.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::CTRL));
        gui.harness.event(egui::Event::PointerMoved(at));
        gui.harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::CTRL,
        });
        gui.harness.step();
        let output = gui.harness.output().clone();
        gui.harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::CTRL,
        });
        gui.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        gui.settle();
        output
    }

    #[test]
    fn ctrl_click_opens_a_url_in_the_browser() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        gui.harness.event(egui::Event::Text(
            "printf '\\nsee https://example.com/docs\\n'\n".to_owned(),
        ));
        gui.settle();
        // Twice: once in the echoed command, once in what it printed.
        wait_until(&mut gui, "the url to be printed", |gui| {
            gui.app()
                .state
                .terminal
                .contents()
                .matches("https://example.com/docs")
                .count()
                >= 2
        });

        let at = point_of(&gui, rect, "https://example.com/docs");
        let output = ctrl_click(&mut gui, at);
        let opened = output
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::OpenUrl(url) => Some(url.url.clone()),
                _ => None,
            });
        assert_eq!(
            opened.as_deref(),
            Some("https://example.com/docs"),
            "Ctrl+Click did not open the link"
        );
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn ctrl_click_opens_the_file_on_the_line_it_names() {
        let mut gui = Gui::new(
            &[("src/main.rs", "first\nsecond\nthird\nfourth\n")],
            Some("src/main.rs"),
        );
        let rect = open_terminal(&mut gui);
        gui.harness.event(egui::Event::Text(
            "printf '\\nboom at src/main.rs:3\\n'\n".to_owned(),
        ));
        gui.settle();
        wait_until(&mut gui, "the file link to be printed", |gui| {
            gui.app()
                .state
                .terminal
                .contents()
                .matches("src/main.rs:3")
                .count()
                >= 2
        });

        let at = point_of(&gui, rect, "src/main.rs:3");
        ctrl_click(&mut gui, at);
        let state = &gui.app().state;
        let index = state.tabs.active().expect("an active tab");
        let active = &state.tabs.items()[index].path;
        assert_eq!(
            active,
            std::path::Path::new("src/main.rs"),
            "the link did not open the file"
        );
        let line = state
            .active_buffer()
            .map(|buffer| buffer.line_col().0)
            .expect("a buffer");
        assert_eq!(line, 2, "the caret is not on the third line");
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn a_plain_click_does_not_open_a_link() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let rect = open_terminal(&mut gui);
        gui.harness.event(egui::Event::Text(
            "printf '\\nsee https://example.com/docs\\n'\n".to_owned(),
        ));
        gui.settle();
        wait_until(&mut gui, "the url to be printed", |gui| {
            gui.app()
                .state
                .terminal
                .contents()
                .contains("https://example.com/docs")
        });

        let at = point_of(&gui, rect, "https://example.com/docs");
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            gui.harness.step();
        }
        let opened = gui
            .harness
            .output()
            .platform_output
            .commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::OpenUrl(_)));
        assert!(!opened, "a plain click opened the link");
        gui.app_mut().state.terminal.restart();
    }
}

/// The Git panel: the branch, the two halves of the status, and a click that opens
/// the file.
mod the_panels {
    use super::*;

    /// A window on a project of its own.
    fn on_a_project() -> Gui {
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let harness = window(
            project.path(),
            config.path(),
            &[("a.txt", "one\n")],
            Some("a.txt"),
        );
        Gui {
            harness,
            _project: project,
            _config: Some(config),
        }
    }

    /// Clicks the cross of a tab.
    ///
    /// The dock draws its tab bar itself: the titles are drawn and the crosses are painted, so
    /// there is no label to ask for and nothing in the tree of the window to click. What the dock
    /// does give every cross is an identifier of its own — `the tab's id`, then `"close-button"` —
    /// and egui keeps the rectangle of every widget under its identifier for a frame. The cross is
    /// therefore asked for by name rather than guessed at by arithmetic: the arithmetic was wrong
    /// by a padding per tab, which is how a click meant for one tab landed on the cross of the one
    /// before it.
    fn put_away_with_the_cross(gui: &mut Gui, tab: Tab) {
        gui.settle();
        let id = egui::Id::unique("egui_stack::DockArea");
        let mut found = None;
        for (surface_index, surface) in gui.app().dock.iter_surfaces_indexed() {
            for ((node_index, tab_index), there) in surface.iter_all_tabs() {
                if *there != tab {
                    continue;
                }
                let cross = id
                    .with((surface_index, "surface"))
                    .with((node_index, "node"))
                    .with((tab_index, "tab"))
                    .with("close-button");
                found = gui.harness.ctx.read_response(cross).map(|it| it.rect);
            }
        }
        let rect =
            found.unwrap_or_else(|| panic!("the tab of {} has no cross on screen", tab.title()));
        click_at(&mut gui.harness, rect.center());
        // A click is events in a queue; the frame that reads them is what closes the tab, and the
        // frame after that is where the dock has tidied the leaf it left behind.
        gui.settle();
        gui.settle();
    }

    #[test]
    fn a_panel_put_away_keeps_everything_it_was_saying() {
        // The cross means "out of the window", never "forget it". A panel does not own its
        // thinking — the shell, the conversation, the repository all belong to the project —
        // so putting a panel away must not be able to lose a word of it. The agent panel is
        // the plainest proof: a half-written message and a conversation stay exactly as they
        // were, and come back with the panel.
        let mut gui = on_a_project();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::You(
                "a question that was asked".to_owned(),
            ));
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(
                "an answer that was given".to_owned(),
            ));
        gui.app_mut().state.agent.input = "a half-written message".to_owned();
        gui.settle();

        put_away_with_the_cross(&mut gui, Tab::Agent);
        assert!(gui.app().dock.find_tab(&Tab::Agent).is_none());

        // The menu is the door it was put away from.
        gui.harness.get_by_label("Panels").click();
        gui.settle();
        gui.harness.get_by_label("Agent\tAlt+0").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();

        assert!(gui.app().dock.find_tab(&Tab::Agent).is_some());
        assert_eq!(
            gui.app().state.agent.input,
            "a half-written message",
            "the field came back empty"
        );
        assert_eq!(
            gui.app().state.agent.transcript.len(),
            2,
            "the conversation lost a line: {:?}",
            gui.app().state.agent.transcript
        );
        assert_eq!(
            gui.app().state.agent.transcript[1],
            crate::agent::Line::Agent("an answer that was given".to_owned())
        );
    }

    #[test]
    fn the_cross_puts_a_panel_away_instead_of_throwing_it_out() {
        // The cross of a panel means what its line in the menu means: the panel leaves the window
        // and everything behind it stays where it was. A panel is not a document, and a shell
        // that is still running is not the dock's to stop.
        let mut gui = on_a_project();
        put_away_with_the_cross(&mut gui, Tab::Terminal);
        assert!(
            gui.app().dock.find_tab(&Tab::Terminal).is_none(),
            "the cross left the panel in the dock"
        );
        assert!(
            gui.app().state.hidden.contains(&Tab::Terminal),
            "the cross did not write the panel down as put away"
        );

        // And the menu brings it back, which is the door it was put away from.
        gui.harness.get_by_label("Panels").click();
        gui.settle();
        gui.harness.get_by_label("Terminal\tAlt+F12").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Terminal).is_some(),
            "the panel did not come back"
        );
        assert!(!gui.app().state.hidden.contains(&Tab::Terminal));
    }

    #[test]
    fn the_keys_call_a_panel_that_was_put_away() {
        // A shortcut is a way of asking for a panel, and asking for one that is put away must not
        // do nothing: a person pressing Alt+F12 wants the terminal, not an explanation.
        let mut gui = on_a_project();
        put_away_with_the_cross(&mut gui, Tab::Terminal);
        assert!(gui.app().dock.find_tab(&Tab::Terminal).is_none());

        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::F12);
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Terminal).is_some(),
            "the key did not bring the panel back"
        );
        assert!(!gui.app().state.hidden.contains(&Tab::Terminal));
    }

    #[test]
    fn where_a_person_dragged_a_panel_is_where_it_comes_back() {
        // Where a person dragged a panel is the layout, and the layout is what a project keeps.
        // Reading a layout back must therefore fill in what is missing and move nothing: a panel
        // put back where the defaults like it is the same as forgetting where it was.
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let moved;

        {
            let mut harness = window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            );
            let app = harness.state_mut();
            let projects = app.dock.find_tab(&Tab::Projects).expect("the projects tab");
            let projects_path = projects.node_path();
            let git = app.dock.find_tab(&Tab::Git).expect("the git tab");
            assert_ne!(
                projects_path,
                git.node_path(),
                "the drag would prove nothing"
            );
            app.dock
                .move_tab(git, (projects_path, egui_stack::TabInsert::Append));
            harness.run();
            let app = harness.state_mut();
            moved = app
                .dock
                .find_tab(&Tab::Git)
                .expect("the git tab")
                .node_path();
            // What the window writes on its way out, and every few seconds while it is open.
            let layout = serde_json::to_string(&app.dock).expect("the layout");
            app.state.save_workspace(Some(layout), 1000.0, true);
        }

        // A second launch on the same project.
        let harness = window(
            project.path(),
            config.path(),
            &[("a.txt", "one\n")],
            Some("a.txt"),
        );
        let dock = &harness.state().dock;
        assert!(
            dock.find_tab(&Tab::Terminal).is_some(),
            "the panels that were on screen did not all come back"
        );
        assert_eq!(
            dock.find_tab(&Tab::Git).map(|path| path.node_path()),
            Some(moved),
            "the panel was moved back where the defaults like it"
        );
        assert!(
            dock.find_tab(&Tab::Diff).is_none(),
            "a panel that was put away came back on its own"
        );
    }
}

mod the_git_panel {
    use super::*;

    /// A window on a project that is a repository with one commit in it.
    ///
    /// The repository has to exist before the window is built: the panel looks for
    /// one when it meets a project, not on every frame.
    pub(super) fn managed(files: &[(&str, &str)], open: Option<&str>) -> Gui {
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        git(project.path(), &["init", "-q", "-b", "main"]);
        let mut gui = Gui {
            harness: window(project.path(), config.path(), files, open),
            _project: project,
            _config: Some(config),
        };
        commit_all(gui._project.path(), "first");
        gui.settle();
        gui
    }

    pub(super) fn git(root: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("git ran");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn commit_all(root: &Path, message: &str) {
        // The panel commits with plain `git commit`, which reads the identity from the
        // repository's config: a temp directory has none of its own, and a developer's
        // machine does.
        git(root, &["config", "user.name", "Test"]);
        git(root, &["config", "user.email", "test@example.com"]);
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", message]);
    }

    #[test]
    fn a_push_reaches_the_remote_and_the_panel_takes_the_answer_by_itself() {
        // The panel is what takes the answer of a network command: it polls it once a frame
        // (`GitState::refresh`). A window nobody touches draws no frames at all, so a push that
        // finished while the pointer stood still sat with the old list until the mouse was moved over
        // the panel — hence the repaint the panel asks for while a command is out.
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        // The words a command printed, for the two questions the remote answers.
        let said = |at: &Path, args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(at)
                .output()
                .expect("git ran");
            assert!(
                output.status.success(),
                "git {args:?} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        // A remote of this test's own: two of these run at once, and a name next to the project would
        // be the same name for both.
        let remotes = tempfile::tempdir().unwrap();
        let bare = remotes.path().join("remote.git");
        said(
            remotes.path(),
            &["init", "--bare", "-q", bare.to_str().unwrap()],
        );
        said(&root, &["remote", "add", "origin", bare.to_str().unwrap()]);
        said(&root, &["push", "-q", "-u", "origin", "HEAD"]);
        // A commit the remote has not seen, so the push has something to do.
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(&root, "second");
        // The panel is drawn only while it is the tab in front, and while it is drawn it is what polls
        // the answer — so the push is made with the panel put away, which is the state a person is in
        // when the answer has to come on its own.
        show_panel(&mut gui);
        gui.app_mut().state.git.refresh(true);
        gui.settle();
        {
            let app = gui.app_mut();
            crate::app::hide_panel(&mut app.dock, &mut app.state, crate::ui::Tab::Git);
        }
        gui.settle();
        assert!(
            !gui.app().state.git.commits.is_empty(),
            "the commits were never read, so nothing about frames is being checked"
        );

        gui.app_mut().state.git.push();
        assert!(
            gui.app().state.git.network_busy.is_some(),
            "the push never left"
        );
        // No pointer and no key: a frame happens only when the window itself asks for one, which is
        // the whole of what the fix is — a window nobody touches draws nothing, and the panel polls
        // only in the frames it is given.
        let mut frames = 0;
        for _ in 0..400 {
            if gui.app().state.git.network_busy.is_none() {
                break;
            }
            if !gui.harness.ctx.has_requested_repaint() {
                break;
            }
            gui.harness.step();
            frames += 1;
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            frames > 0,
            "the window asked for no frame while the push was out, so the answer waits for the mouse"
        );
        assert!(
            gui.app().state.git.network_busy.is_none(),
            "the answer of the push was never taken up"
        );
        gui.settle();
        assert_eq!(
            said(&root, &["rev-parse", "HEAD"]),
            said(&bare, &["rev-parse", "--verify", "refs/heads/main"]),
            "the remote does not stand where the push left it"
        );
        // The list of commits the panel shows was read before the push: the head the remote has now
        // stands at the top of it because the answer was taken, not because a hand moved over it.
        let head = said(&root, &["rev-parse", "HEAD"]);
        let top = gui
            .app()
            .state
            .git
            .commits
            .first()
            .map(|commit| commit.id.clone());
        assert!(
            top.as_deref()
                .is_some_and(|id| id.starts_with(&head[..7]) || head.starts_with(id)),
            "the list of commits behind HEAD was not read again: {top:?} against {head}"
        );
    }

    /// `Alt+9`, the way a user opens the panel.
    pub(super) fn show_panel(gui: &mut Gui) {
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num9);
        gui.settle();
        gui.settle();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while gui.app().state.git.is_refreshing() {
            assert!(
                std::time::Instant::now() < deadline,
                "the Git panel's background read did not finish"
            );
            gui.settle();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gui.settle();
    }

    #[test]
    fn the_panel_does_its_work_without_leaving_its_own_tab() {
        // The diff and the history used to be panels of their own, and looking at a change moved
        // the person out of the list they were reading: the list is where they were, and the
        // answer belongs beside the question.
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\ntwo\n").unwrap();
        show_panel(&mut gui);
        let before: Vec<Tab> = gui
            .app()
            .dock
            .iter_all_tabs()
            .map(|(_, tab)| *tab)
            .collect();

        gui.harness.get_by_label("M  a.txt").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        assert!(
            gui.app().state.git.diff_open,
            "the diff was asked for and not opened"
        );
        assert!(
            gui.harness.query_by_label_contains("+two").is_some(),
            "the diff is not drawn in the panel that listed the change"
        );

        // The history is the other window of the same tab.
        gui.harness.get_by_label("History").click();
        gui.settle();
        assert!(
            gui.app().state.git.history,
            "the panel did not turn to its history"
        );
        assert!(
            gui.harness.query_by_label_contains("first").is_some(),
            "the commits are not drawn"
        );

        let after: Vec<Tab> = gui
            .app()
            .dock
            .iter_all_tabs()
            .map(|(_, tab)| *tab)
            .collect();
        assert_eq!(before, after, "the panel opened a tab of its own");
        assert_eq!(
            gui.app_mut()
                .dock
                .find_active_focused()
                .map(|(_, tab)| *tab),
            Some(Tab::Git),
            "the front of the window stopped being the panel that was being read"
        );
    }

    #[test]
    fn a_click_selects_and_a_double_click_opens() {
        let mut gui = managed(&[("a.txt", "one\n"), ("b.txt", "two\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("b.txt"), "two\nedited\n").unwrap();

        show_panel(&mut gui);
        gui.harness.get_by_label("M  b.txt").click();
        gui.settle();
        assert_eq!(
            gui.app().state.git.selected,
            Some(0),
            "a click did not select the change"
        );
        assert_eq!(
            gui.active_tab(),
            Some(PathBuf::from("a.txt")),
            "a single click moved the keyboard to the editor"
        );

        // A second click inside the double-click window opens the file.
        gui.harness.get_by_label("M  b.txt").click();
        gui.settle();
        assert_eq!(
            gui.active_tab(),
            Some(PathBuf::from("b.txt")),
            "a double click did not open the file"
        );
    }

    #[test]
    fn enter_shows_the_diff_of_the_selected_change() {
        let mut gui = managed(&[("a.txt", "one\ntwo\nthree\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\nTWO\nthree\n").unwrap();

        show_panel(&mut gui);
        gui.harness.get_by_label("M  a.txt").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        gui.settle();

        let diff = gui
            .app()
            .state
            .git
            .diff
            .clone()
            .expect("Enter did not read a diff");
        assert!(
            diff.text.contains("-two") && diff.text.contains("+TWO"),
            "the diff is wrong: {}",
            diff.text
        );
        assert!(
            gui.harness.query_by_label("+TWO").is_some(),
            "the diff panel is not on screen"
        );
        assert!(
            gui.harness.query_by_label("-two").is_some(),
            "the removed line is not on screen"
        );
    }

    #[test]
    fn a_half_staged_file_appears_in_both_halves() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\nstaged\n").unwrap();
        git(&root, &["add", "a.txt"]);
        std::fs::write(root.join("a.txt"), "one\nstaged\nthen edited\n").unwrap();

        show_panel(&mut gui);

        let halves: Vec<String> = gui
            .app()
            .state
            .git
            .changes
            .iter()
            .map(|change| {
                let area = match change.area {
                    ide_git::Area::Staged => "index",
                    ide_git::Area::Worktree => "worktree",
                };
                format!("{area}:{}", change.path.display())
            })
            .collect();
        assert_eq!(
            halves,
            vec!["index:a.txt".to_owned(), "worktree:a.txt".to_owned()],
            "the two halves were not told apart"
        );
        assert!(
            gui.harness.query_by_label("In the index").is_some()
                && gui.harness.query_by_label("In the work tree").is_some(),
            "the panel does not name the two halves"
        );
    }

    #[test]
    fn stage_and_commit_take_the_changes_away() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\ntwo\n").unwrap();

        show_panel(&mut gui);
        gui.harness.get_by_label("Stage all").click();
        gui.settle();
        assert!(
            gui.app()
                .state
                .git
                .changes
                .iter()
                .all(|change| change.area == ide_git::Area::Staged),
            "Stage all left something in the work tree: {:?}",
            gui.app().state.git.changes
        );

        gui.app_mut().state.git.message = "second".to_owned();
        gui.settle();
        gui.harness.get_by_label("Commit").click();
        gui.settle();

        assert!(
            gui.app().state.git.changes.is_empty(),
            "the panel still lists changes after a commit: {:?}",
            gui.app().state.git.changes
        );
        assert!(
            gui.app().state.git.message.is_empty(),
            "the message field kept the text of the commit it just made"
        );
        let log = std::process::Command::new("git")
            .args(["log", "-1", "--pretty=%s"])
            .current_dir(gui._project.path())
            .output()
            .expect("git ran");
        assert_eq!(
            String::from_utf8_lossy(&log.stdout).trim(),
            "second",
            "the commit did not carry the message"
        );
        assert!(
            gui.harness
                .query_by_label("Nothing has changed since the last commit.")
                .is_some(),
            "the panel does not say the repository is clean"
        );
    }

    #[test]
    fn stage_puts_one_selected_file_into_the_index() {
        let mut gui = managed(&[("a.txt", "one\n"), ("b.txt", "two\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\nedited\n").unwrap();
        std::fs::write(gui._project.path().join("b.txt"), "two\nedited\n").unwrap();

        show_panel(&mut gui);
        gui.harness.get_by_label("M  a.txt").click();
        gui.settle();
        gui.harness.get_by_label("Stage").click();
        gui.settle();

        let staged: Vec<String> = gui
            .app()
            .state
            .git
            .staged()
            .map(|change| change.path.display().to_string())
            .collect();
        let worktree: Vec<String> = gui
            .app()
            .state
            .git
            .worktree()
            .map(|change| change.path.display().to_string())
            .collect();
        assert_eq!(staged, vec!["a.txt"], "the wrong file was staged");
        assert_eq!(worktree, vec!["b.txt"], "the other file was staged too");
    }

    #[test]
    fn a_staged_change_reads_lower_case_and_keeps_the_cursor_on_it() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\ntwo\n").unwrap();
        gui.app_mut().state.git.refresh(true);
        gui.settle();
        show_panel(&mut gui);
        assert!(
            gui.harness.query_by_label("M  a.txt").is_some(),
            "a change only on disk is not read with a capital letter"
        );

        gui.harness.get_by_label("M  a.txt").click();
        gui.settle();
        gui.harness.get_by_label("Stage").click();
        gui.settle();

        assert!(
            gui.harness.query_by_label("m  a.txt").is_some(),
            "the staged row is not read in lower case"
        );
        assert!(
            gui.harness.query_by_label("M  a.txt").is_none(),
            "the staged row still reads as one that is only on disk"
        );
        assert_eq!(
            gui.app()
                .state
                .git
                .selected_change()
                .map(|change| change.path.clone()),
            Some(PathBuf::from("a.txt")),
            "the cursor left the file it staged"
        );
    }

    #[test]
    fn stage_puts_the_change_under_the_cursor_into_the_index() {
        // A staged file whose path sorts after the clicked one. `changes` is ordered by path while
        // the panel draws the index first, so the row's index was not the change's index and
        // `Stage` took the file that sorted first instead of the one that was clicked.
        let mut gui = managed(&[("a.txt", "one\n"), ("z.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("z.txt"), "one\ntwo\n").unwrap();
        git(&root, &["add", "z.txt"]);
        gui.app_mut().state.git.refresh(true);
        gui.settle();
        show_panel(&mut gui);

        gui.harness.get_by_label("M  a.txt").click();
        gui.settle();
        gui.harness.get_by_label("Stage").click();
        gui.settle();

        let left: Vec<String> = gui
            .app()
            .state
            .git
            .worktree()
            .map(|change| change.path.display().to_string())
            .collect();
        assert!(
            left.is_empty(),
            "the file that was clicked is still outside the index: {left:?}"
        );
        assert!(
            gui.harness.query_by_label("m  a.txt").is_some(),
            "the clicked row did not move into the index"
        );
    }

    #[test]
    fn a_changed_line_is_marked_in_the_margin() {
        let mut gui = managed(&[("a.txt", "one\ntwo\nthree\n")], Some("a.txt"));
        assert!(
            gui.app_mut().state.git.marks(Path::new("a.txt")).is_empty(),
            "a clean file has marks"
        );

        // The margin compares the index with the file on disk, so writing the file is
        // enough: no save, no editor, exactly what happens when another program
        // touches the file.
        std::fs::write(gui._project.path().join("a.txt"), "one\nTWO\nthree\n").unwrap();

        let marks = gui.app_mut().state.git.marks(Path::new("a.txt")).to_vec();
        assert_eq!(
            marks,
            vec![ide_git::LineMark {
                line: 1,
                kind: ide_git::MarkKind::Modified
            }],
            "the changed line is not marked"
        );
    }

    #[test]
    fn staging_takes_the_marks_away_only_when_the_index_catches_up() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let file = gui._project.path().join("a.txt");
        std::fs::write(&file, "one\ntwo\n").unwrap();
        assert_eq!(
            gui.app_mut().state.git.marks(Path::new("a.txt")).to_vec(),
            vec![ide_git::LineMark {
                line: 1,
                kind: ide_git::MarkKind::Added
            }],
            "the added line is not marked"
        );

        // Staging makes the file and the index agree, so the margin goes quiet even
        // though nothing is committed yet.
        show_panel(&mut gui);
        gui.harness.get_by_label("Stage all").click();
        gui.settle();

        assert!(
            gui.app_mut().state.git.marks(Path::new("a.txt")).is_empty(),
            "the marks outlived the staging"
        );
    }

    /// The branch names the panel knows, in the order the menu shows them.
    fn branch_names(gui: &Gui) -> Vec<String> {
        gui.app()
            .state
            .git
            .branches
            .iter()
            .map(|branch| branch.name.clone())
            .collect()
    }

    #[test]
    fn the_branches_menu_switches_head() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        git(gui._project.path(), &["branch", "feature"]);
        show_panel(&mut gui);

        assert_eq!(
            branch_names(&gui),
            vec!["main".to_owned(), "feature".to_owned()],
            "the panel does not know the branches"
        );
        assert!(
            gui.harness.query_by_label("main ▾").is_some(),
            "the checked-out branch is not in the panel"
        );

        assert!(
            gui.harness.query_by_label("Branches").is_none(),
            "the panel still has a button of its own for the branches"
        );
        gui.harness.get_by_label("main ▾").click();
        gui.settle();
        gui.harness.get_by_label("feature").click();
        gui.settle();
        gui.settle();

        assert_eq!(
            gui.app().state.git.branch().as_deref(),
            Some("feature"),
            "the switch did not move HEAD"
        );
        assert_eq!(
            gui.app()
                .state
                .git
                .branches
                .first()
                .map(|branch| branch.name.clone()),
            Some("feature".to_owned()),
            "the panel still lists the old branch first"
        );
        assert!(
            gui.harness.query_by_label("feature ▾").is_some(),
            "the new branch is not named in the panel"
        );
    }

    #[test]
    fn a_new_branch_is_created_from_the_panel() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        show_panel(&mut gui);

        gui.app_mut().state.git.branch_name = "topic".to_owned();
        gui.settle();
        gui.harness.get_by_label("main ▾").click();
        gui.settle();
        gui.harness.get_by_label("New branch").click();
        gui.settle();
        gui.settle();

        assert_eq!(
            gui.app().state.git.branch().as_deref(),
            Some("topic"),
            "the new branch was not checked out"
        );
        assert!(
            branch_names(&gui).contains(&"topic".to_owned()),
            "the new branch is not in the list: {:?}",
            branch_names(&gui)
        );
        assert!(
            gui.app().state.git.branch_name.is_empty(),
            "the field kept the name it just used"
        );
    }

    #[test]
    fn switching_branches_leaves_the_files_alone() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        git(gui._project.path(), &["branch", "feature"]);
        let file = gui._project.path().join("a.txt");
        std::fs::write(&file, "one\nwork in progress\n").unwrap();
        show_panel(&mut gui);

        gui.harness.get_by_label("main ▾").click();
        gui.settle();
        gui.harness.get_by_label("feature").click();
        gui.settle();
        gui.settle();

        assert_eq!(gui.app().state.git.branch().as_deref(), Some("feature"));
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "one\nwork in progress\n",
            "the switch touched the working file"
        );
    }

    #[test]
    fn typing_in_the_message_field_and_pressing_enter_commits() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\ntwo\n").unwrap();
        show_panel(&mut gui);
        gui.harness.get_by_label("Stage all").click();
        gui.settle();

        let field = gui.harness.get_by_role(egui::accesskit::Role::TextInput);
        field.focus();
        field.type_text("typed in the field");
        gui.settle();
        assert_eq!(
            gui.app().state.git.message,
            "typed in the field",
            "the text did not reach the field"
        );

        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        assert!(
            gui.app().state.git.changes.is_empty(),
            "Enter in the field did not commit: {:?}",
            gui.app().state.git.changes
        );
        let log = std::process::Command::new("git")
            .args(["log", "-1", "--pretty=%s"])
            .current_dir(gui._project.path())
            .output()
            .expect("git ran");
        assert_eq!(
            String::from_utf8_lossy(&log.stdout).trim(),
            "typed in the field",
            "the commit did not carry the typed message"
        );
    }

    #[test]
    fn the_history_lists_the_commits_and_shows_what_one_changed() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(gui._project.path(), "second");
        gui.settle();

        show_panel(&mut gui);
        // The history is the panel's other window, and it is turned to inside the panel: looking
        // at what came before is not a reason to leave the list of what is here now.
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();

        let summaries: Vec<String> = gui
            .app()
            .state
            .git
            .commits
            .iter()
            .map(|commit| commit.summary.clone())
            .collect();
        assert_eq!(
            summaries,
            vec!["second".to_owned(), "first".to_owned()],
            "the history is not newest first"
        );
        assert!(
            gui.harness
                .query_all_by_label_contains("second")
                .next()
                .is_some(),
            "the commits are not on screen"
        );

        // The newest commit is the first row.
        let row = gui
            .app()
            .state
            .git
            .commits
            .iter()
            .position(|commit| commit.summary == "second")
            .expect("the commit");
        // A row is read as the hash, the names that point at it and the message under them; the
        // click goes to the hash, which is the one part of it that is different on every row.
        let hash = gui.app().state.git.commits[row].short.clone();
        gui.harness.get_by_label(&hash).click();
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        gui.settle();

        let diff = gui
            .app()
            .state
            .git
            .diff
            .clone()
            .expect("Enter did not read the commit's diff");
        assert!(
            diff.text.contains("+two") && !diff.text.contains("-one"),
            "the commit diff is wrong: {}",
            diff.text
        );
        assert!(
            gui.harness.query_by_label("+two").is_some(),
            "the diff of the commit is not on screen"
        );
        assert!(
            gui.app().dock.find_tab(&Tab::History).is_none(),
            "reading a commit opened a tab of its own"
        );
    }

    #[test]
    fn a_tag_is_not_pushed_out_of_the_row_by_the_names_before_it() {
        // A release commit carries five names: `HEAD`, the branch, the remote's default name, the remote
        // branch and the tag. The row showed four, and the tag — the one name a person looks for on a
        // release — was the fifth, dropped without a word.
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(&root, "second");
        git(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(
            &root,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        git(&root, &["tag", "-a", "v0.1.0", "-m", "andy-ide 0.1.0"]);
        gui.app_mut().state.git.refresh(true);
        gui.settle();

        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();

        let names: Vec<String> = gui.app().state.git.commits[0]
            .refs
            .iter()
            .map(|mark| mark.name.clone())
            .collect();
        assert_eq!(
            names,
            vec!["HEAD", "main", "origin/HEAD", "origin/main", "tag: v0.1.0"],
            "the pointers of the newest commit are wrong or out of order"
        );
        assert!(
            gui.harness.query_by_label("tag: v0.1.0").is_some(),
            "the tag is not drawn beside the commit it names"
        );
    }

    #[test]
    fn a_tag_survives_a_row_full_of_branches() {
        // The tag is a version and the branches are where the work is: when the row is full it is a
        // branch that gives way, never the tag. `v0.1.0` disappeared behind five branch names once —
        // a release commit that looks untagged.
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(&root, "second");
        for name in ["one", "two", "three", "four", "five"] {
            git(&root, &["branch", name, "HEAD"]);
        }
        git(&root, &["tag", "-a", "v0.1.0", "-m", "andy-ide 0.1.0"]);
        gui.app_mut().state.git.refresh(true);
        gui.settle();

        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();

        assert!(
            gui.harness.query_by_label("tag: v0.1.0").is_some(),
            "the tag gave way to the branches"
        );
        let names = gui.app().state.git.commits[0].refs.len();
        assert!(
            gui.harness
                .query_by_label(&format!("+{}", names - 5))
                .is_some(),
            "the names that do not fit are not counted: {names} names, five shown"
        );
    }

    #[test]
    fn the_names_a_row_has_no_room_for_are_counted() {
        // Three more branches on one commit: five names fit, the rest are counted — a row that quietly
        // forgets a name is a row that says the wrong thing about where the work is.
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(&root, "second");
        for name in ["one", "two", "three", "four", "five"] {
            git(&root, &["branch", name, "HEAD"]);
        }
        gui.app_mut().state.git.refresh(true);
        gui.settle();

        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();

        let names = gui.app().state.git.commits[0].refs.len();
        assert!(
            names > 5,
            "the fixture did not make more names than fit: {names}"
        );
        assert!(
            gui.harness
                .query_by_label(&format!("+{}", names - 5))
                .is_some(),
            "the names that do not fit are not counted: {names} names, five shown"
        );
    }

    #[test]
    fn the_history_names_the_pointers_and_is_walked_with_the_keys() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(&root, "second");
        // What a clone leaves behind: the remote branch, and the symbolic name that says which of
        // the remote branches is its default. Both point at the newest commit, which is where a
        // fetched clone has them.
        git(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(
            &root,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        // The refs are files the panel reads on its own clock: asking it to look again is what a
        // fetch does, and it is the difference between a list of names and a stale one.
        gui.app_mut().state.git.refresh(true);
        gui.settle();

        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();

        let names: Vec<String> = gui.app().state.git.commits[0]
            .refs
            .iter()
            .map(|mark| mark.name.clone())
            .collect();
        assert_eq!(
            names,
            vec!["HEAD", "main", "origin/HEAD", "origin/main"],
            "the pointers of the newest commit are wrong or out of order"
        );
        let hash = gui.app().state.git.commits[0].short.clone();
        assert!(
            gui.harness.query_by_label(&hash).is_some(),
            "the short hash is not drawn beside the commit"
        );
        for name in ["HEAD", "origin/main", "origin/HEAD"] {
            assert!(
                gui.harness.query_by_label(name).is_some(),
                "the pointer {name} is not drawn beside the commit"
            );
        }

        // The list is walked with the keys, and Enter asks about the row in front.
        gui.harness.key_press(egui::Key::ArrowDown);
        gui.settle();
        assert_eq!(
            gui.app().state.git.commit_selected,
            Some(0),
            "the first press did not take the first row"
        );
        gui.harness.key_press(egui::Key::ArrowDown);
        gui.settle();
        assert_eq!(gui.app().state.git.commit_selected, Some(1));
        gui.harness.key_press(egui::Key::ArrowUp);
        gui.settle();
        assert_eq!(
            gui.app().state.git.commit_selected,
            Some(0),
            "the walk does not go back"
        );
        gui.harness.key_press(egui::Key::End);
        gui.settle();
        assert_eq!(
            gui.app().state.git.commit_selected,
            Some(1),
            "End does not reach the oldest row"
        );

        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        gui.settle();
        let diff = gui
            .app()
            .state
            .git
            .diff
            .clone()
            .expect("Enter did not read the commit in front");
        assert!(
            diff.text.contains("+one"),
            "the diff is of another commit: {}",
            diff.text
        );
    }

    #[test]
    fn a_commit_is_one_line_of_hash_names_message_and_day() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();

        // One line: the hash, the names of the pointers, the message beside them. A row of two
        // lines halved the number of commits a panel could show, and the message is read beside
        // the hash rather than under it.
        let hash = gui
            .harness
            .get_by_label(&gui.app().state.git.commits[0].short)
            .rect();
        let summary = gui.harness.get_by_label("first").rect();
        assert!(
            (summary.center().y - hash.center().y).abs() < 3.0,
            "the message is not on the hash’s line: {hash:?} against {summary:?}"
        );
        assert!(
            summary.left() > hash.right(),
            "the message is not beside the hash: {hash:?} against {summary:?}"
        );
    }

    #[test]
    fn a_commit_shows_the_files_it_changed_and_the_diff_of_the_one_picked() {
        let mut gui = managed(&[("a.txt", "one\n"), ("b.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("b.txt"), "one\nthree\n").unwrap();
        commit_all(&root, "second");
        gui.app_mut().state.git.refresh(true);
        gui.settle();

        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();
        gui.harness.key_press(egui::Key::ArrowDown);
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        gui.settle();

        let files = gui
            .app()
            .state
            .git
            .diff
            .as_ref()
            .expect("Enter did not read the commit")
            .files
            .clone();
        let paths: Vec<String> = files
            .iter()
            .map(|file| file.path.display().to_string())
            .collect();
        assert_eq!(
            paths,
            vec!["a.txt".to_owned(), "b.txt".to_owned()],
            "the files of the commit are wrong"
        );
        assert_eq!(
            (files[0].added, files[0].removed),
            (1, 0),
            "the counts of the first file are wrong: {:?}",
            files[0]
        );
        assert!(
            gui.harness.query_by_label_contains("+two").is_some(),
            "the diff of the file in front is not on screen"
        );

        // The second file of the list: a click shows its diff and puts the other one away.
        let row = "M  b.txt  +1 \u{2212}0";
        gui.harness.get_by_label(row).click();
        gui.settle();
        assert_eq!(
            gui.app().state.git.diff.as_ref().map(|diff| diff.shown),
            Some(1),
            "the file that was clicked is not the one in front"
        );
        assert!(
            gui.harness.query_by_label_contains("+three").is_some(),
            "the diff of the clicked file is not on screen"
        );
        assert!(
            gui.harness.query_by_label_contains("+two").is_none(),
            "the diff of the file that was put away is still on screen"
        );
    }

    #[test]
    fn a_double_click_on_a_commit_opens_what_it_changed() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(gui._project.path(), "second");
        gui.app_mut().state.git.refresh(true);
        gui.settle();
        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();

        let hash = gui.app().state.git.commits[0].short.clone();
        gui.harness.get_by_label(&hash).click();
        gui.settle();
        gui.harness.get_by_label(&hash).click();
        gui.settle();
        gui.settle();

        let opened = gui
            .app()
            .state
            .git
            .diff
            .clone()
            .expect("a double click did not read the commit");
        assert!(
            !opened.files.is_empty(),
            "the commit opened without the files it changed"
        );
        assert!(
            gui.harness.query_by_label_contains("+two").is_some(),
            "the diff of the commit is not on screen"
        );
    }

    #[test]
    fn the_line_between_the_files_and_the_diff_can_be_moved() {
        let mut gui = managed(&[("a.txt", "one\n"), ("b.txt", "one\n")], Some("a.txt"));
        let root = gui._project.path().to_path_buf();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("b.txt"), "one\nthree\n").unwrap();
        commit_all(&root, "second");
        gui.app_mut().state.git.refresh(true);
        gui.settle();
        show_panel(&mut gui);
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();
        gui.harness.key_press(egui::Key::ArrowDown);
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        gui.settle();

        let line = gui
            .harness
            .ctx
            .read_response(crate::ui::diff::split_id())
            .expect("there is no line between the list and the diff")
            .rect;
        let start = line.center();
        gui.harness.drag_at(start);
        gui.harness
            .event(egui::Event::PointerMoved(start - egui::vec2(70.0, 0.0)));
        gui.settle();
        gui.harness.drop_at(start - egui::vec2(70.0, 0.0));
        gui.settle();

        assert!(
            gui.app().state.git.diff_split.is_some(),
            "the drag left no width behind"
        );
        let moved = gui
            .harness
            .ctx
            .read_response(crate::ui::diff::split_id())
            .expect("the line is gone after the drag")
            .rect
            .center()
            .x;
        assert!(
            moved < start.x - 40.0,
            "the line did not follow the hand: {start:?} → {moved}"
        );
    }

    #[test]
    fn a_change_is_listed_by_the_whole_path_git_prints() {
        let mut gui = managed(&[("src/deep/a.txt", "one\n")], Some("src/deep/a.txt"));
        std::fs::write(gui._project.path().join("src/deep/a.txt"), "one\ntwo\n").unwrap();
        show_panel(&mut gui);

        assert!(
            gui.harness.query_by_label("M  src/deep/a.txt").is_some(),
            "the change is not named by the path git prints"
        );
    }

    #[test]
    fn a_project_that_is_not_a_repository_says_so() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        show_panel(&mut gui);
        assert!(
            gui.harness
                .query_by_label("This project is not a repository.")
                .is_some(),
            "the panel said nothing instead of explaining"
        );
    }

    #[test]
    fn the_blame_names_the_commit_of_the_line_under_the_caret() {
        let mut gui = managed(&[("a.txt", "one\ntwo\n")], Some("a.txt"));
        // A second commit that only touches the second line, by another author.
        std::fs::write(gui._project.path().join("a.txt"), "one\nsecond\n").unwrap();
        let output = std::process::Command::new("git")
            .args(["commit", "-q", "-am", "a later hand"])
            .current_dir(gui._project.path())
            .env("GIT_AUTHOR_NAME", "Second")
            .env("GIT_AUTHOR_EMAIL", "second@example.com")
            .env("GIT_COMMITTER_NAME", "Second")
            .env("GIT_COMMITTER_EMAIL", "second@example.com")
            .output()
            .expect("git ran");
        assert!(output.status.success(), "the second commit failed");
        gui.settle();

        // The caret goes to the second line, and the blame is asked for.
        gui.app_mut().state.place_caret(Path::new("a.txt"), 4);
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::B);
        gui.settle();

        let line = gui
            .app()
            .state
            .blame_at_caret()
            .cloned()
            .expect("the blame was not shown for the line under the caret");
        assert_eq!(line.author, "Second");
        assert_eq!(line.summary, "a later hand");
        assert_eq!(line.line, 1, "the blame points at another line");
        assert!(
            gui.harness
                .query_by_label_contains(&format!("{} Second", line.short))
                .is_some(),
            "the status bar does not show the blame"
        );

        // Asking again hides it.
        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::B);
        gui.settle();
        assert!(
            gui.app().state.blame.is_none(),
            "the blame stayed after being asked to go"
        );
    }

    #[test]
    fn the_blame_of_an_uncommitted_file_says_there_is_none() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("new.txt"), "fresh\n").unwrap();
        gui.app_mut().state.open_file(Path::new("new.txt"));
        gui.settle();

        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::B);
        gui.settle();

        assert!(
            gui.app().state.blame.is_none(),
            "an uncommitted file was given a blame"
        );
        assert!(
            gui.app().state.status.contains("not committed"),
            "the panel does not explain why there is no blame: {:?}",
            gui.app().state.status
        );
    }

    #[test]
    fn an_edited_buffer_hides_the_blame() {
        let mut gui = managed(&[("a.txt", "one\ntwo\n")], Some("a.txt"));
        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::B);
        gui.settle();
        assert!(
            gui.app().state.blame_at_caret().is_some(),
            "there is no blame to hide"
        );

        gui.harness.event(egui::Event::Text("X".to_owned()));
        gui.settle();
        assert!(
            gui.app().state.blame_at_caret().is_none(),
            "the blame stayed on a buffer that has been edited"
        );
    }

    #[test]
    fn the_panel_can_start_a_repository() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        show_panel(&mut gui);
        gui.harness.get_by_label("Initialise a repository").click();
        gui.settle();

        assert!(
            gui._project.path().join(".git").is_dir(),
            "the repository was not started"
        );
        assert!(
            gui.app().state.git.repo.is_some(),
            "the panel did not notice the repository it just made"
        );
        assert_eq!(
            gui.app().state.git.branch().as_deref(),
            Some("main"),
            "the first branch is not main"
        );
        assert!(
            gui.app()
                .state
                .git
                .changes
                .iter()
                .any(|change| change.path == Path::new("a.txt")),
            "the file that is already there is not listed as new"
        );
        assert!(
            gui.app().state.git.error.is_none(),
            "the panel still complains that this is not a repository"
        );
    }

    #[test]
    fn alt_9_shows_the_branch_and_what_changed() {
        let mut gui = managed(&[("a.txt", "one\n"), ("b.txt", "two\n")], Some("a.txt"));
        std::fs::write(gui._project.path().join("a.txt"), "one\nedited\n").unwrap();
        std::fs::write(gui._project.path().join("new.txt"), "fresh\n").unwrap();

        show_panel(&mut gui);

        assert_eq!(
            gui.app().state.git.branch().as_deref(),
            Some("main"),
            "the panel does not know the branch"
        );
        let changes: Vec<String> = gui
            .app()
            .state
            .git
            .changes
            .iter()
            .map(|change| format!("{} {}", change.kind.letter(), change.path.display()))
            .collect();
        assert_eq!(
            changes,
            vec!["M a.txt".to_owned(), "? new.txt".to_owned()],
            "the panel lists the wrong changes"
        );
        assert!(
            gui.harness.query_by_label("M  a.txt").is_some(),
            "the changed file is not on screen"
        );
    }

    /// The cross of the only repository tab is in the corner of the panel's row, and closing it
    /// puts the panel away without forgetting the repository: the next opening brings it back.
    #[test]
    fn closing_the_only_repository_tab_hides_the_panel_and_reopening_brings_it_back() {
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        git(project.path(), &["init", "-q", "-b", "main"]);
        // A remote fills the row's corner, which is where the cross has to stand as well.
        git(
            project.path(),
            &["remote", "add", "origin", "/nowhere/remote.git"],
        );
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        commit_all(gui._project.path(), "first");
        gui.settle();
        show_panel(&mut gui);
        assert!(
            gui.app().state.git.has_remote,
            "the panel did not see the remote, so the corner of the row is not the one checked"
        );

        let tab = gui.app().dock.find_tab(&Tab::Git).expect("the Git panel");
        let viewport = gui
            .app()
            .dock
            .leaf(tab.node_path())
            .expect("the Git leaf")
            .viewport;
        let close = gui
            .harness
            .query_all_by_label("×")
            .find(|node| viewport.contains(node.rect().center()))
            .expect("the close button of the only repository tab is not on the panel");
        let rect = close.rect();
        // The band is drawn inside the leaf with eight points on either side: a cross that
        // stands past that edge is clipped away and cannot be seen or pressed.
        let band = viewport.shrink(8.0);
        assert!(
            rect.width() > 0.0 && rect.height() > 0.0 && band.contains_rect(rect),
            "the close button is not inside the band: {rect:?} in {band:?}"
        );
        close.click();
        gui.settle();
        gui.settle();

        assert!(
            gui.app().dock.find_tab(&Tab::Git).is_none(),
            "closing the only repository tab did not put the Git panel away"
        );
        assert!(
            gui.app().state.git.repositories.iter().all(|tab| !tab.open),
            "the closed repository was forgotten instead of being kept saved"
        );

        // The panel comes back from the menu it was put away from (the terminal tab that takes
        // the front of that strip when Git leaves holds the keyboard, as it always does).
        gui.harness.get_by_label("Panels").click();
        gui.settle();
        gui.harness.get_by_label("Git\tAlt+9").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Git).is_some(),
            "the Git panel did not come back: hidden {:?}, tabs {:?}",
            gui.app().state.hidden,
            gui.app()
                .dock
                .iter_all_tabs()
                .map(|(_, tab)| *tab)
                .collect::<Vec<_>>(),
        );
        assert!(
            gui.app().state.git.repositories.len() == 1 && gui.app().state.git.repositories[0].open,
            "the saved repository tab did not come back with the panel"
        );
        assert!(
            gui.app().state.git.active_repository.is_some(),
            "the restored repository tab is not the one in front"
        );
    }

    /// Selecting another repository tab reads that repository's own commits: History is the
    /// tab body, so it must show the history of the repository in front.
    #[test]
    fn switching_repository_tabs_reads_that_repositorys_history() {
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        git(project.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(project.path().join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(project.path(), "root commit");
        let nested = project.path().join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        git(&nested, &["init", "-q", "-b", "main"]);
        std::fs::write(nested.join("n.txt"), "nested\n").unwrap();
        commit_all(&nested, "nested commit");
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.settle();

        show_panel(&mut gui);
        assert_eq!(
            gui.app().state.git.repositories.len(),
            2,
            "the first opening did not discover the nested repository"
        );
        assert_eq!(gui.app().state.git.active_repository, Some(0));
        gui.harness.get_by_label("History").click();
        gui.settle();
        gui.settle();
        let root_commits: Vec<String> = gui
            .app()
            .state
            .git
            .commits
            .iter()
            .map(|commit| commit.summary.clone())
            .collect();
        assert_eq!(
            root_commits,
            vec!["root commit".to_owned()],
            "the root repository's history is not shown: {root_commits:?}"
        );

        use egui_kittest::kittest::NodeT as _;
        let nested_tab = gui
            .harness
            .query_all_by_label("nested")
            .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Button)
            .expect("the tab of the nested repository");
        nested_tab.click();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        gui.settle();
        while gui.app().state.git.is_refreshing() {
            assert!(
                std::time::Instant::now() < deadline,
                "the switched repository's read did not finish"
            );
            gui.settle();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gui.settle();
        assert_eq!(gui.app().state.git.active_repository, Some(1));
        let nested_commits: Vec<String> = gui
            .app()
            .state
            .git
            .commits
            .iter()
            .map(|commit| commit.summary.clone())
            .collect();
        assert_eq!(
            nested_commits,
            vec!["nested commit".to_owned()],
            "the History of the selected repository was not read: {nested_commits:?}"
        );
        assert!(
            gui.harness
                .query_all_by_label_contains("nested commit")
                .next()
                .is_some(),
            "the commits of the selected repository are not on screen"
        );
    }

    /// Closing a repository tab behind the one in front leaves the panel on the same repository.
    #[test]
    fn closing_a_repository_tab_behind_the_one_in_front_keeps_the_one_in_front() {
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        git(project.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(project.path().join("a.txt"), "one\n").unwrap();
        commit_all(project.path(), "root commit");
        for name in ["alpha", "beta"] {
            let dir = project.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            git(&dir, &["init", "-q", "-b", "main"]);
            std::fs::write(dir.join("f.txt"), format!("{name}\n")).unwrap();
            commit_all(&dir, &format!("{name} commit"));
        }
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.settle();
        show_panel(&mut gui);
        assert_eq!(
            gui.app().state.git.repositories.len(),
            3,
            "the scan did not find both nested repositories"
        );

        use egui_kittest::kittest::NodeT as _;
        let beta_tab = gui
            .harness
            .query_all_by_label("beta")
            .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Button)
            .expect("the tab of the beta repository");
        beta_tab.click();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        gui.settle();
        while gui.app().state.git.is_refreshing() {
            assert!(
                std::time::Instant::now() < deadline,
                "the switched repository's read did not finish"
            );
            gui.settle();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let active = gui
            .app()
            .state
            .git
            .active_repository
            .expect("a repository in front");
        assert_eq!(
            gui.app().state.git.repositories[active]
                .path
                .file_name()
                .and_then(|name| name.to_str()),
            Some("beta"),
            "the tab that was clicked is not the repository in front"
        );
        let alpha = gui
            .app()
            .state
            .git
            .repositories
            .iter()
            .position(|tab| tab.path.file_name().and_then(|name| name.to_str()) == Some("alpha"))
            .expect("the alpha repository");

        let tab = gui.app().dock.find_tab(&Tab::Git).expect("the Git panel");
        let viewport = gui
            .app()
            .dock
            .leaf(tab.node_path())
            .expect("the Git leaf")
            .viewport;
        let cross = gui
            .harness
            .query_all_by_label("×")
            .filter(|node| viewport.contains(node.rect().center()))
            .nth(alpha)
            .expect("the cross of the alpha tab");
        cross.click();
        gui.settle();
        gui.settle();

        assert!(
            !gui.app().state.git.repositories[alpha].open,
            "the tab behind did not close"
        );
        assert_eq!(
            gui.app().state.git.active_repository,
            Some(active),
            "closing a tab behind the one in front moved the panel to another repository"
        );
        assert_eq!(
            gui.app().state.git.repositories[active]
                .path
                .file_name()
                .and_then(|name| name.to_str()),
            Some("beta"),
            "the repository in front changed when a tab behind it closed"
        );
    }

    /// Right-clicks the dock's Git tab: its menu carries the commands of the project's set of
    /// repositories.
    fn open_git_tab_menu(gui: &mut Gui) {
        let tab = gui
            .harness
            .get_by_role_and_label(egui::accesskit::Role::Tab, "Git");
        let at = tab.rect().center();
        gui.harness.hover_at(at);
        gui.harness.step();
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            gui.harness.step();
        }
        gui.settle();
    }

    #[test]
    fn the_git_tabs_menu_rescans_and_adds_a_repository_from_the_folder_dialog() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        show_panel(&mut gui);
        assert!(
            gui.harness.query_by_label("Rescan").is_none()
                && gui.harness.query_by_label("Repository path").is_none(),
            "the strip of project commands is still on the Git panel"
        );

        // A repository outside the project is added from the folder dialog.
        let outside = tempfile::tempdir().unwrap();
        git(outside.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(outside.path().join("o.txt"), "outside\n").unwrap();
        commit_all(outside.path(), "outside commit");

        open_git_tab_menu(&mut gui);
        gui.harness.get_by_label("Add repository…").click();
        gui.settle();
        gui.settle();
        assert!(
            gui.app().state.folder.open,
            "the Git tab's menu did not open the folder dialog"
        );
        assert!(
            gui.harness
                .query_all_by_role(egui::accesskit::Role::TextInput)
                .find(|node| node.is_focused())
                .is_none(),
            "the repository is asked for with a text field instead of the folder dialog"
        );
        assert!(
            gui.harness.query_by_label("Add this repository").is_some(),
            "the folder dialog does not offer to add the folder as a repository"
        );
        gui.app_mut()
            .state
            .folder
            .descend(outside.path().to_path_buf());
        gui.settle();
        gui.harness.get_by_label("Add this repository").click();
        gui.settle();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while gui.app().state.git.is_refreshing() {
            assert!(
                std::time::Instant::now() < deadline,
                "the added repository's read did not finish"
            );
            gui.settle();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gui.settle();
        assert!(
            gui.app()
                .state
                .git
                .repositories
                .iter()
                .any(|tab| tab.path == outside.path().canonicalize().unwrap()),
            "the repository added by path has no tab: {:?}",
            gui.app()
                .state
                .git
                .repositories
                .iter()
                .map(|tab| tab.path.clone())
                .collect::<Vec<_>>()
        );
        assert!(
            gui.app().state.git.error.is_none(),
            "adding the repository reported {:?}",
            gui.app().state.git.error
        );

        // A folder that is not a repository is refused with a reason, and adds no tab.
        let plain = tempfile::tempdir().unwrap();
        std::fs::write(plain.path().join("p.txt"), "plain\n").unwrap();
        let before = gui.app().state.git.repositories.len();
        open_git_tab_menu(&mut gui);
        gui.harness.get_by_label("Add repository…").click();
        gui.settle();
        gui.app_mut()
            .state
            .folder
            .descend(plain.path().to_path_buf());
        gui.settle();
        gui.harness.get_by_label("Add this repository").click();
        gui.settle();
        assert_eq!(
            gui.app().state.git.repositories.len(),
            before,
            "a folder that is not a repository became a tab"
        );
        assert!(
            gui.app().state.git.error.is_some(),
            "a folder that is not a repository was refused without a reason"
        );

        // A repository born inside the project after the first scan is found by the rescan.
        let nested = gui._project.path().join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        git(&nested, &["init", "-q", "-b", "main"]);
        open_git_tab_menu(&mut gui);
        gui.harness.get_by_label("Rescan repositories").click();
        gui.settle();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while gui.app().state.git.is_refreshing() {
            assert!(
                std::time::Instant::now() < deadline,
                "the rescanned repository's read did not finish"
            );
            gui.settle();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        gui.settle();
        assert!(
            gui.app()
                .state
                .git
                .repositories
                .iter()
                .any(|tab| tab.path == nested.canonicalize().unwrap()),
            "the rescan did not find the nested repository: {:?}",
            gui.app()
                .state
                .git
                .repositories
                .iter()
                .map(|tab| tab.path.clone())
                .collect::<Vec<_>>()
        );
    }
}

/// The commands that talk to a remote, against a remote that lives on this disk.
#[cfg(test)]
mod the_remote {
    use super::the_git_panel::{git, managed, show_panel};
    use super::*;
    use std::time::{Duration, Instant};

    /// A bare repository to push to, and `origin` in the project pointed at it.
    fn remote_for(gui: &Gui) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let remote = dir.path().join("remote.git");
        git(
            dir.path(),
            &["init", "-q", "--bare", "-b", "main", "remote.git"],
        );
        git(
            gui._project.path(),
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        // The directory is handed back, so the remote lives exactly as long as the test
        // does and no two tests share one.
        (dir, remote)
    }

    fn head_of(path: &Path) -> String {
        let output = std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(path)
            .output()
            .expect("git ran");
        assert!(output.status.success(), "rev-parse failed");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn wait(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            gui.settle();
            if check(gui) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!(
            "{what} did not happen; the panel says {:?}",
            gui.app().state.git.outcome
        );
    }

    #[test]
    fn a_project_without_a_remote_offers_no_fetch_pull_or_push() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        show_panel(&mut gui);
        assert!(
            !gui.app().state.git.has_remote,
            "a project with no remote believes it has one"
        );
        assert!(
            gui.harness.query_by_label("Push").is_none(),
            "there is a Push button for a project with nowhere to push"
        );
    }

    #[test]
    fn push_sends_the_branch_and_sets_up_the_upstream() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let (_remote_dir, remote) = remote_for(&gui);
        // The panel learns about a remote when it re-reads, which it is asked to do
        // here: the test does not want to wait out the timer.
        gui.app_mut().state.git.refresh(true);
        show_panel(&mut gui);

        gui.harness.get_by_label("Push").click();
        wait(&mut gui, "the push finishing", |gui| {
            gui.app().state.git.network_busy.is_none()
        });

        let there = head_of(&remote);
        let here = head_of(gui._project.path());
        assert_eq!(there, here, "the remote does not hold the same commit");
        let said = gui.app().state.git.outcome.clone().unwrap_or_default();
        assert!(
            !said.trim().is_empty(),
            "the panel says nothing about what git answered"
        );
        assert!(
            gui.app().state.git.error.is_none(),
            "the panel reports an error after a push that worked: {:?}",
            gui.app().state.git.error
        );
    }

    #[test]
    fn a_push_to_a_remote_that_is_not_there_is_reported_and_changes_nothing() {
        let mut gui = managed(&[("a.txt", "one\n")], Some("a.txt"));
        let before = head_of(gui._project.path());
        git(
            gui._project.path(),
            &["remote", "add", "origin", "/nowhere/at/all.git"],
        );
        gui.app_mut().state.git.refresh(true);
        show_panel(&mut gui);

        gui.harness.get_by_label("Push").click();
        wait(&mut gui, "the push finishing", |gui| {
            gui.app().state.git.network_busy.is_none()
        });

        let said = gui.app().state.git.outcome.clone().unwrap_or_default();
        assert!(
            said.contains("nowhere") || said.contains("does not appear"),
            "git's own complaint did not reach the panel: {said:?}"
        );
        assert_eq!(
            head_of(gui._project.path()),
            before,
            "the refusal moved HEAD"
        );
    }
}

/// The conversation panel, driven by the stand-in agent the crate ships for its tests.
#[cfg(test)]
/// The settings dialog: what the window does, and where it writes it down.
mod the_settings {
    use super::*;

    fn written_config(gui: &Gui) -> String {
        std::fs::read_to_string(gui.app().state.config_dir.join("config.toml")).unwrap_or_default()
    }

    #[test]
    fn the_dialog_opens_on_its_key_and_the_theme_is_written_at_once() {
        // A settings dialog that needs `Apply` is a dialog whose file and screen can disagree. The
        // theme is changed here and the file the next launch reads is changed with it.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        assert!(!gui.app().state.settings.open, "the dialog starts open");

        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Comma);
        gui.settle();
        assert!(gui.app().state.settings.open, "Ctrl+, did not open it");

        gui.harness.get_by_label("Light").click();
        gui.settle();
        assert_eq!(
            gui.app().state.config.theme,
            ide_core::Theme::Light,
            "the theme was not taken"
        );
        assert!(
            written_config(&gui).contains("theme = \"Light\""),
            "the theme was not written down: {}",
            written_config(&gui)
        );

        // And Esc closes it without undoing anything.
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        assert!(!gui.app().state.settings.open);
        assert_eq!(gui.app().state.config.theme, ide_core::Theme::Light);
    }

    #[test]
    fn probe_scroll_bar() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        for section in [
            crate::ui::settings::Section::Keys,
            crate::ui::settings::Section::Tools,
            crate::ui::settings::Section::Panels,
        ] {
            gui.app_mut().state.settings.open_at(Some(section));
            gui.settle();
            gui.settle();
            let mut bands: Vec<egui::Rect> = Vec::new();
            for shape in gui.harness.output().shapes.iter() {
                if let egui::Shape::Rect(rect) = &shape.shape {
                    let fill = rect.fill;
                    if fill != egui::Color32::TRANSPARENT
                        && rect.rect.width() > 80.0
                        && rect.rect.height() < 25.0
                    {
                        bands.push(rect.rect);
                    }
                }
            }
            bands.sort_by(|a, b| a.top().total_cmp(&b.top()));
            eprintln!(
                "PROBE {section:?} close={:?} bands={:?}",
                gui.harness.get_by_label("Close").rect(),
                bands
                    .iter()
                    .map(|r| (r.left(), r.right()))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn the_tab_strip_height_is_chosen_in_view_and_kept() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::View));
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.config.tabs_height,
            ide_core::DEFAULT_TABS_HEIGHT,
            "the view starts with a tab strip that is not egui_stack's"
        );

        let slider = gui
            .harness
            .get_by_role_and_label(egui::accesskit::Role::Slider, "Tabs height");
        slider.click();
        gui.settle();

        let chosen = gui.app().state.config.tabs_height;
        assert!(
            (ide_core::TABS_HEIGHT_MIN..=ide_core::TABS_HEIGHT_MAX).contains(&chosen),
            "the slider set a tab strip height outside 13..=24: {chosen}"
        );
        assert_ne!(
            chosen,
            ide_core::DEFAULT_TABS_HEIGHT,
            "the press on the slider did not move the tab strip height"
        );
        assert!(
            written_config(&gui).contains(&format!("tabs_height = {chosen}")),
            "the tab strip height was not written down: {}",
            written_config(&gui)
        );

        let path = gui
            .app()
            .dock
            .find_tab(&Tab::Editor)
            .expect("the editor tab");
        let leaf = gui
            .app()
            .dock
            .leaf(path.node_path())
            .expect("the editor leaf");
        let drawn = leaf.viewport.top() - leaf.rect.top();
        assert!(
            (drawn - f32::from(chosen)).abs() < 0.51,
            "the dock drew a {drawn:.1} point tab strip for a {chosen} point setting"
        );
    }

    #[test]
    fn the_panel_header_heights_are_chosen_in_view_and_kept() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::View));
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.config.header_height,
            ide_core::DEFAULT_HEADER_HEIGHT,
            "the panel header starts with a height that is not the default"
        );
        assert_eq!(
            gui.app().state.config.inner_tabs_height,
            ide_core::DEFAULT_INNER_TABS_HEIGHT,
            "the inner tabs block starts with a height that is not the default"
        );

        for (label, read, field, default, min, max) in [
            (
                "Panel header height",
                (|state: &crate::state::AppState| state.config.header_height)
                    as fn(&crate::state::AppState) -> u8,
                "header_height",
                ide_core::DEFAULT_HEADER_HEIGHT,
                ide_core::HEADER_HEIGHT_MIN,
                ide_core::HEADER_HEIGHT_MAX,
            ),
            (
                "Inner tabs height",
                (|state: &crate::state::AppState| state.config.inner_tabs_height)
                    as fn(&crate::state::AppState) -> u8,
                "inner_tabs_height",
                ide_core::DEFAULT_INNER_TABS_HEIGHT,
                ide_core::INNER_TABS_HEIGHT_MIN,
                ide_core::INNER_TABS_HEIGHT_MAX,
            ),
        ] {
            let slider = gui
                .harness
                .get_by_role_and_label(egui::accesskit::Role::Slider, label);
            slider.click();
            gui.settle();
            let chosen = read(&gui.app().state);
            assert!(
                (min..=max).contains(&chosen),
                "{label} set a value outside the range: {chosen}"
            );
            assert_ne!(
                chosen, default,
                "the press on {label} did not move its value"
            );
            assert!(
                written_config(&gui).contains(&format!("{field} = {chosen}")),
                "{label} was not written down: {}",
                written_config(&gui)
            );
        }
    }

    #[test]
    fn every_panel_header_uses_the_one_height_and_centres_its_row() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();

        for height in [ide_core::HEADER_HEIGHT_MIN, 24, 48] {
            gui.app_mut().state.config.header_height = height;
            gui.settle();
            for (tab, label) in [
                (Tab::Projects, "hidden files"),
                (Tab::Problems, "0 problems"),
            ] {
                let path = gui
                    .app()
                    .dock
                    .find_tab(&tab)
                    .unwrap_or_else(|| panic!("the {} tab", tab.title()));
                let leaf = gui.app().dock.leaf(path.node_path()).expect("the leaf");
                // The tab body keeps the window margin above the panel.
                let top = leaf.viewport.top() + 6.0;
                let row = gui.harness.get_by_label(label).rect();
                let from_top = row.center().y - top;
                assert!(
                    (from_top - f32::from(height) * 0.5).abs() < 0.51,
                    "a {height} point header puts {} at {from_top:.1}, not at the middle",
                    tab.title()
                );
            }
        }
    }

    #[test]
    fn the_editor_colours_and_font_are_chosen_in_settings() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Editor));
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.config.editor_theme,
            ide_core::EditorTheme::Auto
        );
        assert_eq!(
            gui.app().state.config.editor_font,
            ide_core::EditorFont::Hack
        );
        assert_eq!(
            gui.app().state.config.editor_font_size,
            ide_core::DEFAULT_EDITOR_FONT_SIZE
        );

        gui.harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Editor theme")
            .click();
        gui.settle();
        gui.harness.get_by_label("Monokai").click();
        gui.settle();
        assert_eq!(
            gui.app().state.config.editor_theme,
            ide_core::EditorTheme::Monokai
        );
        assert_eq!(
            gui.app().state.config.theme,
            ide_core::Theme::Dark,
            "choosing the editor scheme changed the interface theme"
        );

        gui.harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Editor font")
            .click();
        gui.settle();
        gui.harness.get_by_label("JetBrains Mono").click();
        gui.settle();
        assert_eq!(
            gui.app().state.config.editor_font,
            ide_core::EditorFont::JetBrainsMono
        );

        let slider = gui
            .harness
            .get_by_role_and_label(egui::accesskit::Role::Slider, "Editor font size");
        slider.click();
        gui.settle();
        let chosen = gui.app().state.config.editor_font_size;
        assert!(
            (ide_core::EDITOR_FONT_SIZE_MIN..=ide_core::EDITOR_FONT_SIZE_MAX).contains(&chosen),
            "the editor font size is outside its range: {chosen}"
        );
        assert_ne!(
            chosen,
            ide_core::DEFAULT_EDITOR_FONT_SIZE,
            "the press on Editor font size did not move it"
        );

        let written = written_config(&gui);
        assert!(written.contains("editor_theme = \"Monokai\""), "{written}");
        assert!(
            written.contains("editor_font = \"JetBrainsMono\""),
            "{written}"
        );
        assert!(written.contains("editor_font_size ="), "{written}");
    }

    #[test]
    fn the_files_colours_are_chosen_in_settings() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Files));
        gui.settle();
        gui.settle();
        assert_eq!(
            gui.app().state.config.files_theme,
            ide_core::FilesTheme::Auto
        );
        gui.harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "File manager theme")
            .click();
        gui.settle();
        gui.harness.get_by_label("MC Dark").click();
        gui.settle();
        assert_eq!(
            gui.app().state.config.files_theme,
            ide_core::FilesTheme::McDark
        );
        assert_eq!(
            gui.app().state.config.theme,
            ide_core::Theme::Dark,
            "choosing the file manager scheme changed the interface theme"
        );
        assert_eq!(
            gui.app().state.config.editor_theme,
            ide_core::EditorTheme::Auto,
            "choosing the file manager scheme changed the editor scheme"
        );
        gui.harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "File manager font")
            .click();
        gui.settle();
        gui.harness.get_by_label("JetBrains Mono").click();
        gui.settle();
        assert_eq!(
            gui.app().state.config.files_font,
            ide_core::EditorFont::JetBrainsMono
        );
        assert_eq!(
            gui.app().state.config.editor_font,
            ide_core::EditorFont::Hack,
            "choosing the Files font changed the editor font"
        );

        gui.harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Marked file style")
            .click();
        gui.settle();
        gui.harness.get_by_label("Inverse").click();
        gui.settle();
        assert_eq!(
            gui.app().state.config.files_mark_style,
            ide_core::FilesMarkStyle::Inverse
        );

        let written = written_config(&gui);
        assert!(written.contains("files_theme = \"McDark\""), "{written}");
        assert!(
            written.contains("files_font = \"JetBrainsMono\""),
            "{written}"
        );
        assert!(
            written.contains("files_mark_style = \"Inverse\""),
            "{written}"
        );

        gui.harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "File manager theme")
            .click();
        gui.settle();
        gui.harness.get_by_label("MC").click();
        gui.settle();
        assert_eq!(gui.app().state.config.files_theme, ide_core::FilesTheme::Mc);
    }

    #[test]
    fn the_editor_tabs_stand_like_tabs_and_not_like_buttons_in_a_box() {
        let mut gui = Gui::new(
            &[("a.rs", "fn a() {}\n"), ("b.rs", "fn b() {}\n")],
            Some("a.rs"),
        );
        gui.app_mut().state.open_file(Path::new("b.rs"));
        gui.settle();
        assert_eq!(
            gui.app().state.tabs.active(),
            Some(1),
            "the second file did not come to the front"
        );
        let path = gui.app().dock.find_tab(&Tab::Editor).unwrap();
        let leaf = gui.app().dock.leaf(path.node_path()).unwrap();
        let strip_top = leaf.viewport.top() + 6.0;
        let visuals = crate::ui::theme::visuals(gui.app().state.config.theme);

        let find = |gui: &Gui, label: &str| {
            gui.harness
                .query_all_by_label(label)
                .map(|node| node.rect())
                .find(|rect| leaf.viewport.contains(rect.center()))
                .expect("a tab is not on screen")
        };
        let front = find(&gui, "b.rs");
        let behind = find(&gui, "a.rs");
        let fill_around = |gui: &Gui, colour: egui::Color32, at: egui::Pos2| {
            gui.harness
                .output()
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(shape) if shape.fill == colour && shape.rect.contains(at) => {
                        Some(shape.rect)
                    }
                    _ => None,
                })
        };

        // The tab in front is filled like the paper under it, the one behind stands in the tab
        // colour: two different shapes, not one box with two buttons inside.
        let paper = fill_around(&gui, visuals.extreme_bg_color, front.center())
            .expect("the tab in front is not filled with the paper colour");
        let tab_colour = fill_around(&gui, visuals.widgets.inactive.bg_fill, behind.center())
            .expect("the tab behind is not filled with the tab colour");
        // A tab is the row of the strip, not the width of its letters: "b.rs" is about 20 points
        // of text, and the tab around it is the whole click.
        assert!(
            paper.width() > 40.0 && tab_colour.width() > 40.0,
            "the tabs are the size of their text, not tabs: {paper:?} and {tab_colour:?}"
        );
        // A tab stands the whole height of the strip, from its top to the hairline.
        assert!(
            (paper.top() - strip_top).abs() < 1.5,
            "the tab in front does not stand at the top of the strip: {paper:?} against {strip_top}"
        );
        assert!(
            paper.left() >= behind.right(),
            "the two tabs overlap: {paper:?} and {tab_colour:?}"
        );
    }

    #[test]
    fn the_inner_tabs_block_takes_the_chosen_height_and_centres_its_tabs() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();

        for height in [ide_core::INNER_TABS_HEIGHT_MIN, 24, 48] {
            gui.app_mut().state.config.inner_tabs_height = height;
            gui.settle();
            let path = gui
                .app()
                .dock
                .find_tab(&Tab::Editor)
                .expect("the Editor tab");
            let leaf = gui
                .app()
                .dock
                .leaf(path.node_path())
                .expect("the Editor leaf");
            let top = leaf.viewport.top() + 6.0;
            let tab = gui
                .harness
                .query_all_by_label("a.rs")
                .map(|node| node.rect())
                .find(|rect| leaf.viewport.contains(rect.center()))
                .expect("the editor's tab is not on screen");
            let from_top = tab.center().y - top;
            assert!(
                (from_top - f32::from(height) * 0.5).abs() < 0.51,
                "a {height} point inner tab block puts the tab at {from_top:.1}, not at the middle"
            );
        }
    }

    #[test]
    fn the_terminal_inner_tabs_use_the_same_height_block() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let path = gui
            .app_mut()
            .dock
            .find_tab(&Tab::Terminal)
            .expect("the Terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();

        for height in [ide_core::INNER_TABS_HEIGHT_MIN, 24, 48] {
            gui.app_mut().state.config.inner_tabs_height = height;
            gui.settle();
            let path = gui
                .app()
                .dock
                .find_tab(&Tab::Terminal)
                .expect("the Terminal tab");
            let leaf = gui
                .app()
                .dock
                .leaf(path.node_path())
                .expect("the Terminal leaf");
            let top = leaf.viewport.top() + 6.0;
            let tab = gui.harness.get_by_label("Terminal 1").rect();
            let from_top = tab.center().y - top;
            assert!(
                (from_top - f32::from(height) * 0.5).abs() < 0.51,
                "a {height} point inner tab block puts the terminal tab at {from_top:.1}, not at the middle"
            );
        }
        gui.app_mut().state.terminal.restart();
    }

    #[test]
    fn the_git_header_band_takes_the_chosen_height_and_centres_its_row() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num9);
        gui.settle();

        for height in [ide_core::HEADER_HEIGHT_MIN, 24, 48] {
            gui.app_mut().state.config.header_height = height;
            gui.settle();
            let path = gui.app().dock.find_tab(&Tab::Git).expect("the Git tab");
            let leaf = gui.app().dock.leaf(path.node_path()).expect("the Git leaf");
            // The tab body keeps the window margin above the panel.
            let top = leaf.viewport.top() + 6.0;
            let row = gui.harness.get_by_label("Changes").rect();
            let from_top = row.center().y - top;
            assert!(
                (from_top - f32::from(height) * 0.5).abs() < 0.51,
                "a {height} point header puts its row at {from_top:.1}, not at the middle"
            );
        }
    }

    #[test]
    fn a_scale_change_does_not_push_the_dialog_off_the_window() {
        // The dialog asks the window for its room every frame, but the modal's area hands the content
        // the size it had on the frame before: a dialog that only said how small it may be kept the
        // size of the old scale and, being centred, hung off the top of the window that just got
        // smaller — the section names and the first rows were above the screen.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Panels));
        gui.settle();
        gui.settle();

        for zoom in [2.0, 1.0, 3.0] {
            gui.harness.ctx.set_zoom_factor(zoom);
            gui.settle();
            gui.settle();

            let screen = gui.harness.ctx.content_rect();
            let heading = gui.harness.get_by_label("Settings").rect();
            let close = gui.harness.get_by_label("Close").rect();
            assert!(
                heading.top() >= screen.top() - 0.5 && heading.left() >= screen.left() - 0.5,
                "at {zoom}× the dialog starts at {:?}, outside a window of {:?}",
                heading.left_top(),
                screen.size()
            );
            assert!(
                close.bottom() <= screen.bottom() + 0.5 && close.right() <= screen.right() + 0.5,
                "at {zoom}× the dialog ends at {:?}, outside a window of {:?}",
                close.right_bottom(),
                screen.size()
            );
        }

        // And a dialog opened *at* a large scale, not only one left open through a change: the room
        // comes from the window, so opening it later must not be the worse case.
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        assert!(!gui.app().state.settings.open, "the dialog did not close");
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Panels));
        gui.settle();
        gui.settle();
        let screen = gui.harness.ctx.content_rect();
        let heading = gui.harness.get_by_label("Settings").rect();
        let close = gui.harness.get_by_label("Close").rect();
        assert!(
            heading.left_top().x >= screen.left() - 0.5
                && heading.left_top().y >= screen.top() - 0.5
                && close.right_bottom().x <= screen.right() + 0.5
                && close.right_bottom().y <= screen.bottom() + 0.5,
            "a dialog opened at {:.0}% stands outside the window: {:?} to {:?} in {:?}",
            gui.harness.ctx.zoom_factor() * 100.0,
            heading.left_top(),
            close.right_bottom(),
            screen.size()
        );
    }

    #[test]
    fn the_keys_table_reaches_the_right_edge_of_the_sheet() {
        // The scroll bar of a section is drawn past its content, so a table narrower than the sheet put
        // the bar beside the words — in the middle of the dialog — and it read as a bar in the wrong
        // place. The rows take the room that is left, and this measures them against the edge the foot's
        // own button sits on.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Keys));
        gui.settle();
        gui.settle();

        let heading = gui.harness.get_by_label("Settings").rect();
        let close = gui.harness.get_by_label("Close").rect();
        let mut bands: Vec<egui::Rect> = Vec::new();
        for shape in gui.harness.output().shapes.iter() {
            if let egui::Shape::Rect(painted) = &shape.shape {
                // Bands of the table: inside the sheet, one row tall, and shorter than the sheet —
                // the backdrop behind the dialog is a band too, and it runs the whole window.
                if painted.fill != egui::Color32::TRANSPARENT
                    && painted.rect.left() > heading.right()
                    && painted.rect.width() > 80.0
                    && painted.rect.width() < close.right() - heading.left()
                    && painted.rect.height() < 25.0
                {
                    bands.push(painted.rect);
                }
            }
        }
        assert!(
            bands.len() > 5,
            "the table's own bands are not among the shapes: {} found",
            bands.len()
        );
        let widest = bands
            .iter()
            .map(|band| band.right())
            .fold(f32::MIN, f32::max);
        assert!(
            (widest - close.right()).abs() < 8.0,
            "the widest row ends at {widest:.0} and the sheet at {:.0}: a scroll bar stands {:.0} \
             points short of the edge",
            close.right(),
            close.right() - widest
        );
    }

    #[test]
    fn the_dialog_never_asks_for_more_than_the_window_has() {
        // A window is the same pixels at every scale and fewer points the bigger the scale, so the room
        // is worked out from what is there — the old `min_size(760, 520)` stood half off the screen at
        // 200 %, with its foot, its `Close` among them, below the bottom edge.
        use crate::ui::settings::room_for;
        let roomy = room_for(egui::vec2(1200.0, 800.0));
        assert_eq!(
            roomy,
            egui::vec2(900.0, 672.0),
            "a wide window gets its sheet"
        );
        let doubled = room_for(egui::vec2(600.0, 400.0));
        assert_eq!(
            doubled,
            egui::vec2(472.0, 272.0),
            "at 200 % the window is the limit"
        );
        assert!(doubled.x < 600.0 && doubled.y < 400.0);
        let cramped = room_for(egui::vec2(20.0, 20.0));
        assert!(cramped.x <= 20.0 && cramped.y <= 20.0 && cramped.x > 0.0);
    }

    #[test]
    fn the_dialog_uses_the_height_the_window_has() {
        // A dialog sized by its content gave the section on the right a scrollbar while the window
        // around it stood empty: the list of panels scrolled inside a box a third of the height it
        // could have had. The room comes from the window now, and this is what says so.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Panels));
        gui.settle();

        let heading = gui.harness.get_by_label("Settings").rect();
        let close = gui.harness.get_by_label("Close").rect();
        let asked_for = gui.harness.ctx.content_rect().size();
        let tall = close.bottom() - heading.top();
        assert!(
            tall > asked_for.y * 0.7,
            "the dialog is {tall:.0} points tall in a window of {:.0}: it does not use the room \
             it was given",
            asked_for.y
        );

        // And the body between the two is what a section is drawn in: the first row of the Panels
        // section stands near the top of it, nowhere near the foot.
        let first = gui.harness.get_by_label("Put back").rect();
        assert!(
            close.top() - first.top() > asked_for.y * 0.5,
            "the section is drawn in {:.0} points of a window {:.0} tall",
            close.top() - first.top(),
            asked_for.y
        );
    }

    #[test]
    fn every_size_the_dialog_offers_lands_on_that_size() {
        // The scale used to be a slider, and a slider moves its handle to where the pointer pressed: on a
        // straight 0.2…5.0 groove a press in the middle asked for 260 %, so merely touching the control
        // either magnified the window or shrank it. Each size is a row of its own now, and this walks them.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::View));
        gui.settle();

        for stop in crate::ui::settings::SCALE_STOPS {
            let label = format!("{:.0}%", stop * 100.0);
            // Each size is asked for from the same place: a new scale changes the room the dialog has
            // (the window is the same number of pixels and a different number of points), so the row
            // moves, and a press aimed at an old rectangle lands on its neighbour.
            gui.harness.ctx.set_zoom_factor(1.0);
            gui.app_mut().state.config.font_size = crate::state::DEFAULT_FONT_SIZE;
            gui.settle();
            gui.settle();
            gui.harness.get_by_label(&label).click();
            gui.settle();

            let zoom = gui.harness.ctx.zoom_factor();
            assert!(
                (zoom - stop).abs() < 0.005,
                "the press on {label} asked the window for {:.0}%",
                zoom * 100.0
            );
            // And it reached the window the next launch reads, not only the widget.
            let from_config = gui.app().state.config.font_size / crate::state::DEFAULT_FONT_SIZE;
            assert!(
                (from_config - stop).abs() < 0.01,
                "{label} is on screen as {zoom:.2}× and in the settings as {from_config:.2}×"
            );
        }
    }

    #[test]
    fn a_size_reached_with_the_keys_is_not_pulled_back_by_the_dialog() {
        // `Ctrl` `+` reaches sizes the row does not offer. Opening the dialog must not treat one as an
        // error and pull the window to a neighbour: the row shows the size the window is at.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.harness.ctx.set_zoom_factor(3.0);
        gui.app_mut().state.config.font_size = 3.0 * crate::state::DEFAULT_FONT_SIZE;
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::View));
        gui.settle();
        gui.settle();

        let zoom = gui.harness.ctx.zoom_factor();
        assert!(
            (zoom - 3.0).abs() < 0.05,
            "opening the dialog moved the window from 300 % to {:.0}%",
            zoom * 100.0
        );
        assert!(
            gui.harness.query_by_label("300%").is_some(),
            "the row does not say the size the window is at"
        );
    }

    #[test]
    fn the_panels_section_puts_a_panel_away_and_the_layout_can_be_put_back() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Panels));
        gui.settle();
        assert!(gui.app().dock.find_tab(&Tab::Problems).is_some());

        gui.harness
            .get_by_role_and_label(egui::accesskit::Role::CheckBox, "Problems")
            .click();
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Problems).is_none(),
            "the panel the dialog unticked is still on screen"
        );
        assert!(gui.app().state.hidden.contains(&Tab::Problems));

        gui.harness.get_by_label("Put back").click();
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Problems).is_some(),
            "the default layout did not bring the panel back"
        );
        assert!(!gui.app().state.hidden.contains(&Tab::Problems));
    }

    #[test]
    fn a_file_opens_with_the_indentation_the_setting_names() {
        // The width used to be a constant in the code and the config field was read by nobody: a
        // setting that does nothing is worse than no setting at all.
        let mut gui = Gui::new(
            &[("a.rs", "fn a() {\n}\n"), ("b.rs", "fn b() {}\n")],
            Some("a.rs"),
        );
        gui.settle();
        gui.app_mut().state.config.tab_width = 2;
        gui.app_mut().state.config.indent_with_spaces = false;
        gui.app_mut().state.open_file(std::path::Path::new("b.rs"));

        let buffer = gui.app().state.active_buffer().expect("a buffer");
        assert_eq!(
            buffer.indent,
            crate::editor::Indent {
                width: 2,
                spaces: false
            },
            "the file did not take the window's indentation"
        );
    }

    #[test]
    fn saving_takes_the_trailing_whitespace_off_the_lines_when_the_setting_says_so() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}   \n")], Some("a.rs"));
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("a project")
            .root()
            .to_path_buf();

        // Off, the file is written as it stands.
        gui.app_mut().state.config.trim_trailing_whitespace = false;
        gui.app_mut()
            .state
            .active_buffer_mut()
            .expect("a buffer")
            .insert_text("x");
        gui.app_mut()
            .state
            .active_buffer_mut()
            .expect("a buffer")
            .insert_text("   ");
        gui.app_mut().state.sync_dirty();
        gui.app_mut().state.save_active();
        let saved = std::fs::read_to_string(root.join("a.rs")).unwrap();
        assert!(
            saved.contains("   "),
            "a file was trimmed with the setting off: {saved:?}"
        );

        // On, the trailing spaces do not reach the disk — and the buffer keeps its own text.
        gui.app_mut().state.config.trim_trailing_whitespace = true;
        gui.app_mut()
            .state
            .active_buffer_mut()
            .expect("a buffer")
            .insert_text("  ");
        gui.app_mut().state.sync_dirty();
        gui.app_mut().state.save_active();
        let saved = std::fs::read_to_string(root.join("a.rs")).unwrap();
        assert!(
            saved.lines().all(|line| line.trim_end() == line),
            "the trailing whitespace reached the file with the setting on: {saved:?}"
        );
    }

    #[test]
    fn autosave_writes_what_has_edits_when_it_is_due() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("a project")
            .root()
            .to_path_buf();
        gui.app_mut().state.config.autosave_seconds = 30;
        gui.app_mut()
            .state
            .active_buffer_mut()
            .expect("a buffer")
            .insert_text("let b = 2;");
        gui.app_mut().state.sync_dirty();

        // Not yet due: nothing is written.
        gui.app_mut().state.autosave_if_due(10.0);
        assert_eq!(
            std::fs::read_to_string(root.join("a.rs")).unwrap(),
            "fn a() {}\n",
            "a save happened before the period was over"
        );

        // Due: the edit reaches the file.
        gui.app_mut().state.autosave_if_due(40.0);
        assert!(
            std::fs::read_to_string(root.join("a.rs"))
                .unwrap()
                .contains("let b = 2;"),
            "the autosave did not write the edit"
        );
    }
}

/// The rest of the settings: the servers, the agents, the keys.
mod the_other_settings {
    use super::*;

    #[test]
    fn a_server_runs_with_the_command_and_arguments_the_settings_name() {
        // The table in `ide-lsp` is data, and the settings are the one place a person can change it
        // without a build. What is checked here is that the server the window starts is the one the
        // setting describes — and that the entry keeps its other fields.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let built_in = ide_lsp::server_for(std::path::Path::new("a.rs")).expect("a server");

        // Nothing written down: the built-in server, untouched.
        let plain = gui.app_mut().state.server_as_configured(built_in);
        assert_eq!(plain.command, built_in.command);
        assert_eq!(plain.language_id, built_in.language_id);

        // Written down: the command and the arguments are the setting's, and the rest is the
        // registry's — a server that forgot its extensions would be a server for no file.
        gui.app_mut()
            .state
            .config
            .servers
            .push(ide_core::ServerSetting {
                name: built_in.name.to_owned(),
                command: "/usr/bin/rust-analyzer-elsewhere".to_owned(),
                args: vec!["--wait".to_owned()],
            });
        let configured = gui.app_mut().state.server_as_configured(built_in);
        assert_eq!(configured.command, "/usr/bin/rust-analyzer-elsewhere");
        assert_eq!(configured.args, &["--wait"]);
        assert_eq!(configured.extensions, built_in.extensions);
        assert_eq!(configured.markers, built_in.markers);

        // Asked twice, the same instance: a running service borrows it, so the answer must not move.
        let again = gui.app_mut().state.server_as_configured(built_in);
        assert!(std::ptr::eq(configured, again));
    }

    #[test]
    fn the_agents_section_writes_what_it_is_given_to_the_file() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("a project")
            .root()
            .to_path_buf();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Agent));
        gui.settle();

        gui.harness.get_by_label("Another agent").click();
        gui.settle();

        let place = ide_agents::registry::locate(Some(&root), &gui.app().state.config_dir);
        let written = std::fs::read_to_string(&place).expect("the form wrote the file");
        assert!(
            written.contains("agent-"),
            "the new entry did not reach {}: {written}",
            place.display()
        );
        let read = ide_agents::Registry::load(&place).expect("reading it back");
        assert!(
            read.agents
                .iter()
                .any(|spec| spec.name.starts_with("agent-")),
            "the entry is in the text but not in the file the window reads: {written}"
        );
    }

    #[test]
    fn the_keys_section_shows_every_key_the_window_answers_to() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.app_mut()
            .state
            .settings
            .open_at(Some(crate::ui::settings::Section::Keys));
        gui.settle();

        // One row per command in the one table, in the window's own words: a key that works but is
        // not listed is a key nobody finds.
        assert_eq!(
            crate::ui::settings::format_shortcut(egui::KeyboardShortcut::new(
                egui::Modifiers::CTRL,
                egui::Key::S
            )),
            "Ctrl+S"
        );
        // A command with two keys has a row per key — `Ctrl+Shift+P` and `F1` are the same door, and
        // the table says both — so a name may stand more than once on screen.
        for (_, command) in crate::app::KEYS {
            assert!(
                gui.harness
                    .get_all_by_label(command.name())
                    .next()
                    .is_some(),
                "`{}` is not in the keys table on screen",
                command.name()
            );
        }
    }
}

/// The language server: a process this window does not own, which can die.
mod the_language_server {
    use super::*;

    /// A server that cannot start at all: the command is nowhere on the disk, so the worker behind the
    /// service comes back at once, exactly as it does for a server that died.
    fn a_broken_server(root: &std::path::Path) -> crate::lsp::LanguageService {
        let config: &'static ide_lsp::registry::ServerConfig =
            Box::leak(Box::new(ide_lsp::registry::ServerConfig {
                name: "stand-in",
                command: "/nonexistent/language-server",
                args: &[],
                language_id: "rust",
                extensions: &["rs"],
                markers: &[],
            }));
        crate::lsp::LanguageService::start(config, root)
    }

    #[test]
    fn a_server_that_died_is_noticed_and_brought_back() {
        // The window used to keep a dead client: the navigation stopped and the status bar said
        // nothing at all. The death is noticed on the frame that would have waited for the answer.
        let mut gui = Gui::new(&[("a.txt", "text\n")], Some("a.txt"));
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("a project")
            .root()
            .to_path_buf();
        gui.app_mut().state.lsp = Some(a_broken_server(&root));
        gui.app_mut().state.lsp_status = format!("stand-in{}", crate::state::PROCESSING);
        // The worker reports its exit on a thread of its own, so two frames are enough on a quiet machine
        // and not enough on a loaded one: this check turned red in CI while nothing was wrong. The errand
        // is "the dead client is dropped", and the bound is the promise, not the frame count.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while gui.app().state.lsp.is_some() && std::time::Instant::now() < deadline {
            gui.settle();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        assert!(
            gui.app().state.lsp.is_none(),
            "the dead server is still held"
        );
        assert!(
            gui.app().state.status.contains("stopped"),
            "the window did not say the server stopped: {:?}",
            gui.app().state.status
        );
        assert!(
            gui.app().state.recovery.waiting(),
            "no restart was scheduled"
        );
    }

    #[test]
    fn the_server_is_brought_back_when_the_wait_is_over() {
        // The wait passes and the window asks again — here for a file no server handles, so the check
        // sees the ask itself instead of a real language server starting.
        let mut gui = Gui::new(&[("a.txt", "text\n")], Some("a.txt"));
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("a project")
            .root()
            .to_path_buf();
        gui.app_mut().state.lsp = Some(a_broken_server(&root));
        gui.app_mut().state.lsp_status = format!("stand-in{}", crate::state::PROCESSING);
        // The worker reports its exit on a thread of its own: two frames are enough on a quiet
        // machine and not enough on a loaded CI runner. Wait for the event, not for a frame count.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while gui.app().state.lsp.is_some() && std::time::Instant::now() < deadline {
            gui.settle();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            gui.app().state.lsp.is_none(),
            "the broken server was never noticed"
        );
        assert!(gui.app().state.recovery.waiting());

        // The wait the window asked for, and then the frame it asks on.
        std::thread::sleep(std::time::Duration::from_millis(700));
        gui.settle();
        gui.settle();

        assert!(
            gui.app().state.lsp_status.contains("no language server"),
            "the server was not asked again for the file in front: {:?}",
            gui.app().state.lsp_status
        );
        assert!(
            !gui.app().state.recovery.waiting(),
            "the window is still waiting after the restart"
        );
    }

    #[test]
    fn a_server_that_keeps_dying_ends_the_trying_and_says_so() {
        let mut gui = Gui::new(&[("a.txt", "text\n")], Some("a.txt"));
        gui.settle();
        gui.app_mut().state.lsp_status = "stand-in".to_owned();
        // Deaths in a row, the way the frames would see them.
        for _ in 0..=crate::state::Recovery::LIMIT {
            gui.app_mut().state.server_gone();
        }

        assert!(
            !gui.app().state.recovery.waiting(),
            "the window keeps bringing a dead server back"
        );
        assert!(
            gui.app().state.status.contains("keeps stopping"),
            "the window does not say it gave up: {:?}",
            gui.app().state.status
        );
    }

    #[test]
    fn asking_for_a_restart_does_not_wait_for_the_counter() {
        // The counter is what keeps a server that dies on start from being started at the speed of
        // the display. A person who asks is not that loop: the button works after the window gave up.
        let mut gui = Gui::new(&[("a.txt", "text\n")], Some("a.txt"));
        gui.settle();
        gui.app_mut().state.lsp_status = "stand-in".to_owned();
        for _ in 0..=crate::state::Recovery::LIMIT {
            gui.app_mut().state.server_gone();
        }
        assert!(gui.app().state.status.contains("keeps stopping"));

        gui.app_mut().state.restart_lsp_now();
        assert!(
            !gui.app().state.lsp_status.is_empty(),
            "the window said nothing after a restart was asked for"
        );
        assert!(
            !gui.app().state.recovery.waiting()
                || gui.app().state.status.contains("keeps stopping"),
            "the restart left the window in neither state"
        );
        assert!(
            gui.app().state.recovery.attempts() < crate::state::Recovery::LIMIT,
            "the counter was not put back, so the next death ends the trying at once"
        );
    }
}

/// The tree is a place a person works in, not only reads: files and folders are made, renamed and
/// taken away from it.
mod the_project_tree {
    use super::*;
    use crate::state::NamingKind;

    fn project_root(gui: &Gui) -> std::path::PathBuf {
        gui.app()
            .state
            .project
            .as_ref()
            .expect("a project")
            .root()
            .to_path_buf()
    }

    /// The panel standing in front of the person, as the dock has it.
    fn in_front(gui: &mut Gui) -> Option<crate::ui::Tab> {
        gui.app_mut()
            .dock
            .find_active_focused()
            .map(|(_, tab)| *tab)
    }

    /// Puts a panel into the leaf another one stands in, the way a hand drags a tab there.
    fn move_into(gui: &mut Gui, tab: Tab, beside: Tab) {
        let (from, to) = {
            let dock = &mut gui.app_mut().dock;
            let from = dock.find_tab(&tab).expect("the tab that moves");
            let to = dock
                .find_tab(&beside)
                .expect("the tab it moves to")
                .node_path();
            (from, to)
        };
        gui.app_mut().dock.move_tab(
            from,
            egui_stack::TabDestination::Node(to, egui_stack::TabInsert::Append),
        );
        gui.settle();
    }

    fn hide(gui: &mut Gui, tab: Tab) {
        let app = gui.app_mut();
        crate::app::hide_panel(&mut app.dock, &mut app.state, tab);
    }

    fn show(gui: &mut Gui, tab: Tab) {
        let app = gui.app_mut();
        crate::app::show_panel(&mut app.dock, &mut app.state, tab);
    }

    /// The leaf a panel stands in, as the dock numbers it.
    fn leaf_of(gui: &mut Gui, tab: Tab) -> Option<egui_stack::NodePath> {
        gui.app_mut()
            .dock
            .find_tab(&tab)
            .map(|path| path.node_path())
    }

    #[test]
    fn a_panel_put_away_comes_back_beside_the_panels_it_stood_with() {
        // A person drags the editor down beside the problems and closes it. Opening a file brings it
        // back — and it belongs where it was, not in the middle where the editor starts out.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        move_into(&mut gui, Tab::Editor, Tab::Problems);
        let together = leaf_of(&mut gui, Tab::Problems);
        assert_eq!(
            leaf_of(&mut gui, Tab::Editor),
            together,
            "the editor was not moved beside the problems"
        );

        hide(&mut gui, Tab::Editor);
        gui.settle();
        assert!(
            leaf_of(&mut gui, Tab::Editor).is_none(),
            "the editor is still in the dock"
        );

        show(&mut gui, Tab::Editor);
        gui.settle();

        assert_eq!(
            leaf_of(&mut gui, Tab::Editor),
            leaf_of(&mut gui, Tab::Problems),
            "the editor came back somewhere other than the leaf it was taken from"
        );
    }

    #[test]
    fn a_panel_whose_company_is_gone_goes_where_its_kind_belongs() {
        // The leaf is the arrangement while it is there. When everything it stood with has gone too,
        // the panel goes where its kind starts out rather than nowhere.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        move_into(&mut gui, Tab::Editor, Tab::Problems);
        // The whole leaf goes: the panel stood with the problems, the terminal, the git panel and
        // the agent, and a panel that comes back beside none of them goes where its kind starts.
        for tab in [
            Tab::Editor,
            Tab::Problems,
            Tab::Terminal,
            Tab::Git,
            Tab::Agent,
        ] {
            hide(&mut gui, tab);
            gui.settle();
        }

        show(&mut gui, Tab::Editor);
        gui.settle();

        let leaf = leaf_of(&mut gui, Tab::Editor).expect("the editor did not come back");
        let leaves: Vec<Vec<Tab>> = gui
            .app()
            .dock
            .iter_leaves()
            .map(|(_, leaf)| leaf.tabs().to_vec())
            .collect();
        assert!(
            gui.app()
                .dock
                .leaf(leaf)
                .is_ok_and(|leaf| leaf.tabs().len() == 1),
            "the editor came back into a leaf of strangers: {leaves:?}"
        );
    }

    #[test]
    fn where_the_panels_stood_is_remembered_by_the_project() {
        // The arrangement outlives the window: a project reopened with the editor put away puts it
        // back beside the panels it stood with, not in the middle.
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("a.rs"), "fn a() {}\n").unwrap();
        std::fs::create_dir_all(project.path().join(".andy-ide")).unwrap();
        let workspace = ide_core::Workspace::open(&project.path().canonicalize().unwrap()).unwrap();
        workspace
            .write_state(&ide_core::WorkspaceState {
                hidden: Some(vec!["editor".to_owned()]),
                company: [("editor".to_owned(), vec!["problems".to_owned()])]
                    .into_iter()
                    .collect(),
                ..Default::default()
            })
            .unwrap();

        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.rs", "fn a() {}\n")],
                Some("a.rs"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.settle();
        assert!(
            leaf_of(&mut gui, Tab::Editor).is_none(),
            "the editor starts on screen"
        );

        show(&mut gui, Tab::Editor);
        gui.settle();
        assert_eq!(
            leaf_of(&mut gui, Tab::Editor),
            leaf_of(&mut gui, Tab::Problems),
            "the arrangement the project kept was not read"
        );
    }

    #[test]
    fn a_file_opened_from_the_tree_is_brought_in_front() {
        // A file clicked in the tree is a file read in the editor: a tab opened behind the terminal
        // is a file the person cannot see.
        let mut gui = Gui::new(
            &[("a.rs", "fn a() {}\n"), ("b.rs", "fn b() {}\n")],
            Some("a.rs"),
        );
        gui.settle();

        // The terminal is the panel in front.
        let terminal = gui
            .app_mut()
            .dock
            .find_tab(&Tab::Terminal)
            .expect("the terminal tab");
        {
            let app = gui.app_mut();
            app.dock.set_focused_node_and_surface(terminal.node_path());
            let _ = app.dock.set_active_tab(terminal);
        }
        gui.settle();
        assert_eq!(
            in_front(&mut gui),
            Some(Tab::Terminal),
            "the terminal was not put in front, so the check proves nothing"
        );

        // The row is double clicked, twice at the same spot as a hand would.
        gui.harness.get_by_label("b.rs").click();
        gui.settle();
        gui.harness.get_by_label("b.rs").click();
        gui.settle();
        gui.settle();

        assert_eq!(
            gui.app()
                .state
                .tabs
                .active()
                .map(|index| gui.app().state.tabs.items()[index].path.clone()),
            Some(std::path::PathBuf::from("b.rs")),
            "the file clicked in the tree is not the one in front"
        );
        assert_eq!(
            in_front(&mut gui),
            Some(Tab::Editor),
            "the editor did not come to the front of a file opened from the tree"
        );
    }

    #[test]
    fn a_file_opened_from_the_tree_brings_a_put_away_editor_back() {
        // The editor put away is the harder half: the panel is not merely behind something, it is
        // not in the dock at all, and a tab opened into nothing is a tab nobody sees.
        let mut gui = Gui::new(
            &[("a.rs", "fn a() {}\n"), ("b.rs", "fn b() {}\n")],
            Some("a.rs"),
        );
        gui.settle();
        {
            let app = gui.app_mut();
            crate::app::hide_panel(&mut app.dock, &mut app.state, Tab::Editor);
        }
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Editor).is_none(),
            "the editor was not put away"
        );

        // The flag is raised by the door itself: a file asked for is a file to read, whether it was
        // asked for from the tree, from quick open or from a search hit.
        gui.app_mut()
            .state
            .pending
            .push(crate::state::Action::OpenFile(std::path::PathBuf::from(
                "b.rs",
            )));
        gui.settle();
        gui.settle();

        assert!(
            gui.app().dock.find_tab(&Tab::Editor).is_some(),
            "the editor did not come back when a file was opened"
        );
        assert!(
            !gui.app().state.hidden.contains(&Tab::Editor),
            "the workspace still thinks the editor is put away"
        );
    }

    #[test]
    fn a_file_picked_in_quick_open_is_brought_in_front() {
        // The same errand as a double click in the tree, and the same defect it had: the file is read,
        // the tab is made, and the person is left looking at the terminal it was opened behind.
        let mut gui = Gui::new(
            &[("a.rs", "fn a() {}\n"), ("b.rs", "fn b() {}\n")],
            Some("a.rs"),
        );
        gui.settle();
        {
            // The editor put away and the terminal in front: the worst of both.
            let app = gui.app_mut();
            crate::app::hide_panel(&mut app.dock, &mut app.state, Tab::Editor);
        }
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Editor).is_none(),
            "the editor was not put away, so the check proves nothing"
        );

        gui.harness
            .key_press_modifiers(egui::Modifiers::CTRL, egui::Key::P);
        gui.settle();
        assert!(gui.app().state.quick_open.open, "Ctrl+P did not open it");

        gui.harness.event(egui::Event::Text("b.rs".to_owned()));
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        gui.settle();

        assert_eq!(
            gui.app()
                .state
                .tabs
                .active()
                .map(|index| gui.app().state.tabs.items()[index].path.clone()),
            Some(std::path::PathBuf::from("b.rs")),
            "the file picked in quick open is not the one in front"
        );
        assert!(
            gui.app().dock.find_tab(&Tab::Editor).is_some(),
            "the editor did not come back for a file picked in quick open"
        );
        assert_eq!(
            in_front(&mut gui),
            Some(Tab::Editor),
            "the editor did not come to the front of a file picked in quick open"
        );
    }

    #[test]
    fn a_file_is_made_from_the_tree_menu_and_opens_in_a_tab() {
        // The menu is where a person starts a file, and a file made there is a file open: a file
        // written into the project and left for the person to go looking for is half an errand.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let root = project_root(&gui);

        gui.harness.get_by_label("New").click();
        gui.settle();
        gui.harness.get_by_label("New file\u{2026}").click();
        gui.settle();
        assert!(
            gui.app().state.naming.is_some(),
            "the name was not asked for"
        );

        type_text(&mut gui, "notes.txt");
        gui.harness.get_by_label("Create").click();
        gui.settle();
        gui.settle();

        assert!(
            root.join("notes.txt").is_file(),
            "the file was not written into the project"
        );
        assert!(
            gui.app()
                .state
                .tabs
                .items()
                .iter()
                .any(|item| item.path == std::path::Path::new("notes.txt")),
            "the file that was made did not open: {:?}",
            gui.app().state.tabs.items()
        );
    }

    #[test]
    fn a_folder_is_made_and_stands_open_in_the_tree() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let root = project_root(&gui);

        gui.app_mut()
            .state
            .ask_for_name(NamingKind::Folder, std::path::PathBuf::new());
        gui.app_mut().state.naming.as_mut().expect("a name").text = "chapters".to_owned();
        gui.app_mut().state.write_name();
        gui.settle();

        assert!(root.join("chapters").is_dir(), "the folder was not made");
        assert!(
            gui.app()
                .state
                .tree
                .expanded
                .contains(std::path::Path::new("chapters")),
            "the folder that was made is closed in the tree"
        );
    }

    #[test]
    fn a_renamed_file_takes_its_tab_and_its_buffer_with_it() {
        // Renaming in the tree is the same file under another name: a tab left on the old path
        // would save into a name the person has just renamed out of existence.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let root = project_root(&gui);

        gui.app_mut()
            .state
            .ask_for_name(NamingKind::Rename, std::path::PathBuf::from("a.rs"));
        assert_eq!(
            gui.app().state.naming.as_ref().expect("a name").text,
            "a.rs",
            "a rename does not start with the name the file has"
        );
        gui.app_mut().state.naming.as_mut().expect("a name").text = "b.rs".to_owned();
        gui.app_mut().state.write_name();
        gui.settle();

        assert!(root.join("b.rs").is_file(), "the file did not move on disk");
        assert!(!root.join("a.rs").exists(), "the old name is still there");
        assert!(
            gui.app()
                .state
                .tabs
                .items()
                .iter()
                .any(|item| item.path == std::path::Path::new("b.rs")),
            "the tab still names the old path: {:?}",
            gui.app().state.tabs.items()
        );
        assert!(
            gui.app()
                .state
                .buffers
                .values()
                .any(|buffer| buffer.path == std::path::Path::new("b.rs")),
            "the buffer still names the old path"
        );
        // And a save writes into the new name.
        gui.app_mut().state.save_active();
        gui.settle();
        assert!(root.join("b.rs").is_file());
    }

    #[test]
    fn a_deleted_file_is_gone_and_its_tab_with_it() {
        let mut gui = Gui::new(
            &[("a.rs", "fn a() {}\n"), ("b.rs", "fn b() {}\n")],
            Some("b.rs"),
        );
        gui.settle();
        let root = project_root(&gui);
        assert_eq!(gui.app().state.tabs.len(), 1, "one file is open");

        gui.app_mut()
            .state
            .delete_path(std::path::Path::new("b.rs"));
        gui.settle();

        assert!(!root.join("b.rs").exists(), "the file is still on disk");
        assert!(
            gui.app().state.tabs.is_empty(),
            "the tab of a deleted file is still open"
        );
    }

    #[test]
    fn a_file_with_unsaved_edits_is_not_deleted() {
        // The words on the screen are the person's, and the file is the only place they are
        // written: deleting it would take them away without a question.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let root = project_root(&gui);
        // The edit is put in the buffer the way a keystroke puts it there, without a frame that
        // waits on the language server warming up: the check is about the refusal, not about typing.
        gui.app_mut()
            .state
            .active_buffer_mut()
            .expect("a buffer")
            .insert_text("let b = 2;");
        gui.app_mut().state.sync_dirty();
        assert!(
            gui.app()
                .state
                .active_buffer()
                .is_some_and(|buffer| buffer.is_dirty()),
            "the buffer is not dirty, so the check proves nothing"
        );

        gui.app_mut()
            .state
            .delete_path(std::path::Path::new("a.rs"));

        assert!(root.join("a.rs").is_file(), "a file with edits was deleted");
        assert!(
            gui.app().state.status.contains("not saved"),
            "the refusal does not say why: {:?}",
            gui.app().state.status
        );
        assert!(
            !gui.app().state.tabs.is_empty(),
            "the tab went with the file"
        );
    }

    #[test]
    fn a_name_that_cannot_be_a_file_name_is_refused() {
        // A separator in the field is not a request for folders, and a name that already stands
        // there is not a request to overwrite it.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        let root = project_root(&gui);

        for (name, why) in [
            ("sub/inner.rs", "a separator"),
            ("a.rs", "a name already in use"),
        ] {
            gui.app_mut()
                .state
                .ask_for_name(NamingKind::File, std::path::PathBuf::new());
            gui.app_mut().state.naming.as_mut().expect("a name").text = name.to_owned();
            gui.app_mut().state.write_name();
            assert!(!root.join("sub").exists(), "{why} made a folder on the way");
            assert_eq!(
                std::fs::read_to_string(root.join("a.rs")).unwrap(),
                "fn a() {}\n",
                "{why} overwrote the file"
            );
            assert!(
                gui.app().state.status.contains("is already here")
                    || gui.app().state.status.contains("is not a name"),
                "the refusal for {why} does not say why: {:?}",
                gui.app().state.status
            );
        }
    }
}

/// Opening a project: from the list of recent projects, and from the desktop's folder dialog.
mod opening_a_project {
    use super::*;

    /// A folder inside the project in front, with a file of its own: a project to walk into
    /// through the folder dialog, which lists the directories of one folder and nothing else.
    fn folder_inside(root: &std::path::Path) -> std::path::PathBuf {
        let folder = root.join("inner");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("b.rs"), "fn b() {}\n").unwrap();
        folder
    }

    #[test]
    fn a_project_is_forgotten_from_the_list_only_after_it_is_asked_about() {
        // A project leaves the list for good, so the cross asks first, and the asking is drawn
        // before anything is taken away: a press that cannot be taken back is a press to fear.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let project = gui
            .app()
            .state
            .project
            .as_ref()
            .unwrap()
            .root()
            .to_path_buf();
        let config = gui.app().state.config_dir.clone();
        assert_eq!(
            gui.app().state.recent.list(),
            std::slice::from_ref(&project)
        );

        gui.harness.get_by_label("File").click();
        gui.settle();
        gui.harness.get_by_label("\u{00d7}").click();
        gui.settle();

        // The question is on screen, and the list is untouched until it is answered.
        assert_eq!(
            gui.app().state.prompt,
            Some(crate::state::Prompt::ForgetProject {
                path: project.clone()
            }),
            "the cross forgot the project without asking"
        );
        assert_eq!(
            gui.app().state.recent.list(),
            std::slice::from_ref(&project),
            "the project left the list before the question was answered"
        );

        // Giving up leaves everything as it was.
        gui.harness.get_by_label("Cancel").click();
        gui.settle();
        assert_eq!(
            gui.app().state.recent.list(),
            std::slice::from_ref(&project)
        );
        assert!(gui.app().state.prompt.is_none());

        // And answering takes it away, from the list and from the file the next launch reads.
        gui.harness.get_by_label("File").click();
        gui.settle();
        gui.harness.get_by_label("\u{00d7}").click();
        gui.settle();
        gui.harness.get_by_label("Forget it").click();
        gui.settle();
        gui.settle();
        assert!(
            gui.app().state.recent.list().is_empty(),
            "the project is still in the list"
        );
        let written = std::fs::read_to_string(config.join("recent.json")).unwrap_or_default();
        assert!(
            !written.contains(&project.to_string_lossy().to_string()),
            "the forgotten project is still written down: {written}"
        );
        // The project in front stays open: forgetting an entry is not closing a window.
        assert!(gui.app().state.project.is_some());
    }

    #[test]
    fn a_project_is_opened_from_the_folder_dialog() {
        // The dialog is the window's own: it lists the folders of one directory, walks into one
        // and opens it as the project. Nothing here waits on another process.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let here = gui
            .app()
            .state
            .project
            .as_ref()
            .unwrap()
            .root()
            .to_path_buf();
        let inner = folder_inside(&here);

        gui.harness.get_by_label("File").click();
        gui.settle();
        gui.harness.get_by_label("Open folder\u{2026}").click();
        gui.settle();
        assert!(gui.app().state.folder.open, "the dialog did not open");
        assert_eq!(
            gui.app().state.folder.current.as_deref(),
            Some(here.as_path()),
            "the dialog did not open where the person was"
        );

        // The folder in front is listed, and a click walks into it.
        gui.harness.get_by_label("inner/").click();
        gui.settle();
        assert_eq!(
            gui.app().state.folder.current.as_deref(),
            Some(inner.as_path()),
            "the dialog did not walk into the folder"
        );

        gui.harness.get_by_label("Open this folder").click();
        gui.settle();
        gui.settle();
        assert!(!gui.app().state.folder.open, "the dialog stayed open");
        assert_eq!(
            gui.app()
                .state
                .project
                .as_ref()
                .map(|project| project.root().to_path_buf()),
            Some(inner.canonicalize().unwrap()),
            "the folder the dialog showed is not the project in front"
        );
    }

    #[test]
    fn a_row_of_the_folder_dialog_is_the_whole_width_and_marks_the_pointer() {
        // A folder is picked by its line, not by its letters: the row under the pointer is
        // marked, and the whole width of the dialog answers the click.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let here = gui
            .app()
            .state
            .project
            .as_ref()
            .unwrap()
            .root()
            .to_path_buf();
        let inner = folder_inside(&here);

        gui.harness.get_by_label("File").click();
        gui.settle();
        gui.harness.get_by_label("Open folder\u{2026}").click();
        gui.settle();

        let row = gui.harness.get_by_label("inner/");
        let label = row.rect();
        row.hover();
        gui.settle();
        let visuals = crate::ui::theme::visuals(gui.app().state.config.theme);
        let marked = gui
            .harness
            .output()
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape)
                    if shape.fill == visuals.widgets.hovered.weak_bg_fill
                        && shape.rect.contains(label.center()) =>
                {
                    Some(shape.rect)
                }
                _ => None,
            })
            .expect("the row under the pointer is not marked");
        assert!(
            marked.width() > 300.0 && marked.left() <= label.left(),
            "the mark of the row is not the width of the dialog: {marked:?} around {label:?}"
        );

        // A click far to the right of the text is still a click on the row.
        let at = egui::pos2(marked.right() - 10.0, marked.center().y);
        gui.harness.hover_at(at);
        gui.harness.step();
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            gui.harness.step();
        }
        gui.settle();
        assert_eq!(
            gui.app().state.folder.current.as_deref(),
            Some(inner.as_path()),
            "a click on the row far from its text did not walk into the folder"
        );
    }

    #[test]
    fn the_folder_dialog_walks_back_up_and_says_what_it_is_looking_at() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let here = gui
            .app()
            .state
            .project
            .as_ref()
            .unwrap()
            .root()
            .to_path_buf();
        let inner = folder_inside(&here);

        gui.harness.get_by_label("File").click();
        gui.settle();
        gui.harness.get_by_label("Open folder\u{2026}").click();
        gui.settle();
        gui.harness.get_by_label("inner/").click();
        gui.settle();
        assert_eq!(
            gui.app().state.folder.current.as_deref(),
            Some(inner.as_path())
        );

        // One row up is the folder it came from, and the project is still the one it was.
        gui.harness.get_by_label("..").click();
        gui.settle();
        assert_eq!(
            gui.app().state.folder.current.as_deref(),
            Some(here.as_path()),
            "the dialog did not walk back up"
        );
        assert_eq!(
            gui.app()
                .state
                .project
                .as_ref()
                .map(|project| project.root()),
            Some(here.as_path()),
            "walking through folders moved the project"
        );
    }

    #[test]
    fn giving_up_in_the_folder_dialog_leaves_the_project_alone() {
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        let here = gui
            .app()
            .state
            .project
            .as_ref()
            .unwrap()
            .root()
            .to_path_buf();

        gui.harness.get_by_label("File").click();
        gui.settle();
        gui.harness.get_by_label("Open folder\u{2026}").click();
        gui.settle();
        gui.harness.get_by_label("Cancel").click();
        gui.settle();

        assert!(!gui.app().state.folder.open, "the dialog stayed open");
        assert_eq!(
            gui.app()
                .state
                .project
                .as_ref()
                .map(|project| project.root()),
            Some(here.as_path()),
            "giving up in the dialog moved the window to another project"
        );
        assert_eq!(gui.app().state.status, "no project chosen");
    }
}

mod the_agent_panel {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_compaction_is_shown_while_it_runs_and_holds_the_message() {
        // The complaint, in order: the agent compressed the context on its own initiative, the panel
        // said nothing about it, and the commands sent meanwhile came back as a failure on the
        // fallback model. All three are one thing — nothing on the wire said a compaction was running
        // — so this is the check that the panel now hears it, writes it down, and holds the field.
        let Some(mut gui) = with_agent_env(&[("ACP_TEST_COMPACT_MS", "3000")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.running()
        });

        gui.app_mut().state.agent.input = "compress".to_owned();
        gui.app_mut().state.agent.send();
        wait(&mut gui, "the compaction to begin", |gui| {
            gui.app().state.agent.compaction_in_progress()
        });

        let about_the_compaction = |gui: &Gui| -> Vec<String> {
            gui.app()
                .state
                .agent
                .transcript
                .iter()
                .filter_map(|line| match line {
                    crate::agent::Line::Note(text) if text.contains("ompact") => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let rows = about_the_compaction(&gui);
        assert_eq!(
            rows.len(),
            1,
            "the compaction is not in the history: {:?}",
            gui.app().state.agent.transcript
        );
        assert!(
            rows[0].starts_with("Compacting the context"),
            "the row does not say what is happening: {rows:?}"
        );
        assert!(
            gui.app()
                .state
                .agent
                .saying()
                .contains("compacting the context"),
            "the foot blames the silence instead of naming the compaction: {:?}",
            gui.app().state.agent.saying()
        );

        // A message written now stays where it was written: nothing is sent, nothing is queued for
        // an agent that is rewriting the conversation under it, and the panel says why.
        gui.app_mut().state.agent.input = "next".to_owned();
        gui.app_mut().state.agent.send();
        assert_eq!(
            gui.app().state.agent.input,
            "next",
            "the message left the field while the context was being rewritten"
        );
        assert!(
            gui.app().state.agent.queued.is_none(),
            "the message was queued for an agent that is compacting: {:?}",
            gui.app().state.agent.queued
        );
        assert!(
            gui.app().state.agent.status.contains("compacting"),
            "the panel did not say why the message was not sent: {:?}",
            gui.app().state.agent.status
        );

        wait(&mut gui, "the compaction to end", |gui| {
            !gui.app().state.agent.compaction_in_progress()
        });
        let rows = about_the_compaction(&gui);
        assert_eq!(
            rows.len(),
            1,
            "the end of the compaction wrote a row of its own: {rows:?}"
        );
        assert!(
            rows[0].contains("complete"),
            "the row does not say how the compaction ended: {rows:?}"
        );
    }

    #[test]
    fn the_message_field_takes_the_keyboard_when_the_agent_tab_comes_up() {
        // A person who switches to the agent means to say something to it: the field holds the keys
        // without being clicked first. And once the keyboard has been given away it is not taken
        // back — a field that asked every frame would take it from the editor every frame.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let message = egui::Id::unique("agent-message");

        // The panel in front, so its `Start` can be pressed: the field is disabled while no agent
        // runs, and a disabled field cannot hold the keys.
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.running()
        });

        // The agent as a tab behind the editor, which is the shape a person described: a layout that
        // keeps both panels side by side has no tab to switch, and the field is on screen all along.
        let agent_tab = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Agent)
            .expect("the agent tab is still in the layout");
        let editor_path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Editor)
            .expect("the editor tab is still in the layout")
            .node_path();
        gui.app_mut()
            .dock
            .move_tab(agent_tab, (editor_path, egui_stack::TabInsert::Append));
        let editor_tab = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Editor)
            .expect("the editor is still there");
        gui.app_mut().dock.set_active_tab(editor_tab).unwrap();
        gui.settle();
        gui.settle();
        assert!(
            !gui.harness.ctx.memory(|memory| memory.has_focus(message)),
            "the field holds the keyboard while the editor is the tab in front"
        );

        let agent_tab = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Agent)
            .expect("the agent tab is still there");
        gui.app_mut().dock.set_active_tab(agent_tab).unwrap();
        gui.settle();
        gui.settle();
        assert!(
            gui.harness.ctx.memory(|memory| memory.has_focus(message)),
            "the agent came to the front and its field did not take the keyboard"
        );

        // A click into the conversation takes the keyboard away, and the panel does not take it back.
        gui.harness
            .ctx
            .memory_mut(|memory| memory.surrender_focus(message));
        gui.settle();
        gui.settle();
        assert!(
            !gui.harness.ctx.memory(|memory| memory.has_focus(message)),
            "the field took the keyboard back without anyone asking"
        );
        gui.app_mut().state.agent.stop();
    }

    /// The stand-in agent, wherever cargo put it.
    ///
    /// `CARGO_BIN_EXE_…` is only defined for the package that owns the binary, so the
    /// path is built from the target directory instead: `cargo test --workspace` builds
    /// that binary, and a run of this package alone does not — which is why the tests
    /// say they were skipped rather than failing on a missing fixture.
    fn stand_in() -> Option<PathBuf> {
        let profile = std::env::var("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"));
        let path = profile.join("debug").join("acp_test_agent");
        path.is_file().then_some(path)
    }

    fn with_agent() -> Option<Gui> {
        with_agent_env(&[])
    }

    /// The same window, with settings for the stand-in agent it starts: how many answers it
    /// offers, how many models it has.
    fn with_agent_env(env: &[(&str, &str)]) -> Option<Gui> {
        let agent = stand_in()?;
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".andy-ide")).unwrap();
        let mut file = format!(
            "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
            agent.to_string_lossy()
        );
        if !env.is_empty() {
            file.push_str("\n[agent.env]\n");
            for (name, value) in env {
                file.push_str(&format!("{name} = {value:?}\n"));
            }
        }
        std::fs::write(project.path().join(".andy-ide").join("agents.toml"), file).unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.settle();
        Some(gui)
    }

    /// A second project on disk, with the record of a window it had: the panels it keeps off
    /// screen, the switches of its view, and the agent that was on duty in it.
    fn second_project(
        agent: Option<&std::path::Path>,
        hidden: &[&str],
        hints: bool,
    ) -> tempfile::TempDir {
        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".andy-ide")).unwrap();
        std::fs::write(project.path().join("b.rs"), "fn b() {}\n").unwrap();
        if let Some(agent) = agent {
            std::fs::write(
                project.path().join(".andy-ide").join("agents.toml"),
                format!(
                    "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                    agent.to_string_lossy()
                ),
            )
            .unwrap();
            std::fs::write(
                project.path().join(".andy-ide").join("agent-session.json"),
                "{\"sessions\": {\"stand-in\": \"kept-7\"}}\n",
            )
            .unwrap();
        }
        let workspace = ide_core::Workspace::open(&project.path().canonicalize().unwrap()).unwrap();
        workspace
            .write_state(&ide_core::WorkspaceState {
                // The project was working on a file of its own: what a move to it has to bring
                // back, besides the panels.
                tabs: vec![std::path::PathBuf::from("b.rs")],
                hidden: Some(hidden.iter().map(|slug| (*slug).to_owned()).collect()),
                view: [("hints".to_owned(), hints)].into_iter().collect(),
                agent: agent.map(|_| "stand-in".to_owned()),
                ..Default::default()
            })
            .unwrap();
        project
    }

    /// Puts the project in front through the menu a person uses, not by asking the state directly:
    /// the panels and the agent are the window's, and the window is what has to be moved.
    fn open_from_the_menu(gui: &mut Gui, project: &std::path::Path) {
        gui.app_mut().state.recent.add(project.to_path_buf());
        gui.settle();
        gui.harness.get_by_label("File").click();
        gui.settle();
        let label = crate::state::display_name(project);
        gui.harness.get_by_label(&label).click();
        gui.settle();
        gui.settle();
    }

    #[test]
    fn a_project_the_agent_refuses_is_not_started_again() {
        // A project outside the folders the agent can reach is refused, not crashed: the agent
        // answered, and another attempt asks it the same question. The loop that used to follow
        // replaced the reason with a countdown, so a person never learned what was wrong.
        let Some(mut gui) =
            with_agent_env(&[("ACP_TEST_REFUSE_NEW", "this folder is not mounted")])
        else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let root = gui._project.path().to_path_buf();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the refusal reaching the panel", |gui| {
            gui.app()
                .state
                .agent
                .status
                .contains("would not open a session")
        });

        let status = gui.app().state.agent.status.clone();
        assert!(
            status.contains(&root.display().to_string()),
            "the refusal does not name the folder: {status}"
        );
        assert!(
            status.contains("this folder is not mounted"),
            "the refusal does not carry the agent's own words: {status}"
        );

        // Nothing comes round again: no countdown, no second attempt, and the reason stays.
        std::thread::sleep(std::time::Duration::from_secs(2));
        gui.settle();
        gui.settle();
        assert!(
            !gui.app().state.agent.waiting_to_reconnect(),
            "the panel went back to the agent that refused the project"
        );
        assert!(
            !gui.app().state.agent.running(),
            "an agent is running after it refused the project"
        );
        assert!(
            gui.app()
                .state
                .agent
                .status
                .contains("would not open a session"),
            "the reason was replaced: {}",
            gui.app().state.agent.status
        );

        // The refusal is a paragraph, and a paragraph laid out in the header's row runs past the
        // edge of the window: it is given a line of its own, as many lines as it needs, inside
        // the panel.
        let line = gui
            .app()
            .state
            .agent
            .status_line_rect
            .expect("the long status was not given a line of its own");
        let panel = gui
            .app()
            .state
            .agent
            .shown_rect
            .expect("the panel is on screen");
        assert!(
            line.width() <= panel.width() + 1.0,
            "the status runs past the panel: {} wide in {}, and the end of it is unreadable",
            line.width(),
            panel.width()
        );
        assert!(
            line.height() > 24.0,
            "the status is still one line, so it was not wrapped: {line:?}"
        );
        let (content, window) = gui.app().state.agent.transcript_extent;
        assert!(
            content.x <= window.x,
            "the refusal is wider than the conversation it was laid out in: \
             content {content:?} against window {window:?}"
        );
    }

    #[test]
    fn the_agent_can_be_stopped_while_it_keeps_trying_to_come_back() {
        // A command that cannot start leaves the panel in a loop: an attempt, a wait, an attempt
        // again. Between one attempt and the next there is no process at all, and a `Start` there
        // was a button that could only begin the same broken attempt — the way out is `Stop`, and
        // the command is edited after it, not under the loop's feet.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.app_mut().state.agent.command = "/nonexistent/agent --acp".to_owned();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the panel trying to come back", |gui| {
            gui.app().state.agent.waiting_to_reconnect()
        });

        // While the loop runs, the way out is on screen, and the command is out of reach.
        assert!(
            gui.harness.query_by_label("Start").is_none(),
            "the button says Start while the panel is still trying"
        );
        assert!(
            gui.harness.query_by_label("Stop").is_some(),
            "there is no Stop in the reconnect loop"
        );
        assert!(
            gui.harness.query_by_label("Command").is_none(),
            "the command is being edited under the attempt's feet"
        );

        gui.harness.get_by_label("Stop").click();
        gui.settle();

        assert!(
            !gui.app().state.agent.waiting_to_reconnect(),
            "the loop went on after Stop"
        );
        assert_eq!(gui.app().state.agent.status, "stopped");
        // The row the agent is set up at is back, so the command can be corrected.
        assert!(
            gui.harness.query_by_label("Command").is_some(),
            "the command cannot be corrected after Stop"
        );

        // And nothing starts again by itself: the wait the loop asked for was thrown away.
        std::thread::sleep(std::time::Duration::from_secs(2));
        gui.settle();
        gui.settle();
        assert!(
            !gui.app().state.agent.waiting_to_reconnect() && !gui.app().state.agent.running(),
            "the agent came back on its own after it was stopped"
        );
    }

    #[test]
    fn a_project_opened_from_the_menu_comes_back_with_its_own_panels() {
        // Two projects, two windows: which panels are on screen and which switches are on belong to
        // the project, and a move through the `Project` menu is a move between them, not a window
        // built again from the defaults.
        let second = second_project(None, &["diff", "history", "problems"], false);
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        assert!(
            gui.app().dock.find_tab(&Tab::Problems).is_some(),
            "the first project starts without its problems panel"
        );
        assert!(
            gui.app().state.hints,
            "the first project starts without hints"
        );

        open_from_the_menu(&mut gui, second.path());

        assert_eq!(
            gui.app()
                .state
                .project
                .as_ref()
                .and_then(|project| project.root().file_name()),
            second.path().canonicalize().unwrap().file_name(),
            "the menu did not put the second project in front"
        );
        assert!(
            gui.app().state.hidden.contains(&Tab::Problems),
            "the panels of the project that came in front were not read"
        );
        assert!(
            gui.app().dock.find_tab(&Tab::Problems).is_none(),
            "a panel the project keeps off screen is on screen"
        );
        assert!(
            !gui.app().state.hints,
            "the switches of the project that came in front were not read"
        );
        // And the files of the project in front are the ones on screen.
        assert!(
            gui.app()
                .state
                .tabs
                .items()
                .iter()
                .any(|item| item.path.file_name().is_some_and(|name| name == "b.rs")),
            "the tabs of the project that came in front were not restored"
        );
    }

    #[test]
    fn a_project_opened_from_the_menu_opens_the_agent_that_was_on_duty() {
        // The project keeps the agent that was working in it, the way it keeps its panels: a move
        // through the menu puts that agent back to work, with the conversation it was holding.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let second = second_project(Some(&agent), &["diff", "history"], true);
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        assert!(
            !gui.app().state.agent.has_connected(),
            "an agent was opened before the project that keeps one was in front"
        );

        open_from_the_menu(&mut gui, second.path());

        wait(&mut gui, "the agent of the project coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        assert_eq!(
            gui.app().state.agent.name,
            "stand-in",
            "the agent on duty in the project was not the one opened"
        );
        assert_eq!(
            gui.app().state.agent.session.as_deref(),
            Some("kept-7"),
            "the conversation the project kept was not picked up"
        );
        gui.app_mut().state.agent.stop();
    }

    /// Starts the panel's stand-in agent and asks it for a choice, up to the point where the
    /// card is on screen and the agent is waiting.
    fn ask_for_a_choice(gui: &mut Gui) {
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.app_mut().state.agent.input = "choose".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(gui, "the variants", |gui| {
            gui.app().state.agent.choice.is_some()
        });
    }

    /// Shows the whole of the agent's answer: the list is the project's own conversations
    /// until somebody asks for the rest.
    fn show_the_whole_list(gui: &mut Gui) {
        gui.settle();
        gui.harness
            .get_by_label_contains("all of the agent's conversations")
            .click();
        gui.settle();
    }

    fn wait(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            gui.settle();
            if check(gui) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!(
            "{what} did not happen; the panel says {:?} with {:?}",
            gui.app().state.agent.status,
            gui.app().state.agent.transcript
        );
    }

    /// Waits while the panel itself keeps asking for frames.
    ///
    /// `settle` runs until nothing more asks to be drawn, and a panel waiting to
    /// reconnect asks on a timer: once the timer is due the request is immediate and
    /// `settle` never finishes. Here one frame is drawn at a time instead.
    fn wait_stepping(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            gui.harness.step();
            if check(gui) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!(
            "{what} did not happen; the panel says {:?} with {:?}",
            gui.app().state.agent.status,
            gui.app().state.agent.transcript
        );
    }

    /// What egui drew to warn about two widgets sharing an id: a red box, or a line of text
    /// marked with a flame.
    fn warnings_of(gui: &Gui) -> Vec<String> {
        let mut found = Vec::new();
        for clipped in &gui.harness.output().shapes {
            match &clipped.shape {
                egui::Shape::Text(text)
                    if text.galley.job.text.starts_with('\u{1f525}')
                        || text.galley.job.text.contains("Second use") =>
                {
                    found.push(text.galley.job.text.clone());
                }
                egui::Shape::Rect(rect)
                    if rect.stroke.color == egui::Color32::from_rgb(255, 0, 0) =>
                {
                    found.push(format!("a red box at {:?}", rect.rect));
                }
                _ => {}
            }
        }
        found
    }

    #[test]
    fn the_foots_button_stops_the_answer_and_not_the_agent() {
        // If the answer is not worth waiting for, the answer is what is stopped. The agent
        // stays running: a session is not thrown away because one turn was.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // The stand-in thinks for five seconds on this word: a turn with time to be stopped.
        gui.app_mut().state.agent.input = "slow".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer being written", |gui| {
            gui.app().state.agent.busy
        });

        gui.settle();
        assert!(
            gui.harness.query_by_label("Cancel").is_some(),
            "the foot offers no way to stop the answer"
        );
        gui.harness.get_by_label("Cancel").click();
        wait(&mut gui, "the answer stopping", |gui| {
            !gui.app().state.agent.busy
        });
        assert!(
            gui.app().state.agent.running(),
            "stopping the answer stopped the agent as well"
        );
        assert!(
            gui.app().state.agent.status.contains("cancelled"),
            "the panel does not say the turn was stopped: {:?}",
            gui.app().state.agent.status
        );
        // And the conversation says it too: the status line is a word in the corner, and the answer
        // it ended is where a person looks afterwards.
        assert!(
            gui.app().state.agent.transcript.iter().any(|line| matches!(
                line,
                Line::Note(text) if text.contains("answer stopped")
            )),
            "the stopped answer left no line in the conversation: {:?}",
            gui.app().state.agent.transcript
        );
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn typing_stop_ends_the_answer_and_not_the_agent() {
        // The same door as the foot's button, taken from the keyboard: `/stop` is the panel's own
        // word, so it ends the turn in flight and never reaches the agent as a prompt.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // The stand-in thinks for five seconds on this word: a turn with time to be stopped.
        gui.app_mut().state.agent.input = "slow".to_owned();
        gui.app_mut().state.agent.send();
        wait(&mut gui, "the answer being written", |gui| {
            gui.app().state.agent.busy
        });

        gui.app_mut().state.agent.input = "/stop".to_owned();
        gui.app_mut().state.agent.send();
        assert!(
            gui.app().state.agent.input.is_empty(),
            "the command stayed in the field: {:?}",
            gui.app().state.agent.input
        );
        wait(&mut gui, "the answer stopping", |gui| {
            !gui.app().state.agent.busy
        });
        assert!(
            gui.app().state.agent.running(),
            "stopping the answer stopped the agent as well"
        );
        assert!(
            gui.app().state.agent.status.contains("cancelled"),
            "the panel does not say the turn was stopped: {:?}",
            gui.app().state.agent.status
        );
        // And the conversation says it too: the status line is a word in the corner, and the answer
        // it ended is where a person looks afterwards.
        assert!(
            gui.app().state.agent.transcript.iter().any(|line| matches!(
                line,
                Line::Note(text) if text.contains("answer stopped")
            )),
            "the stopped answer left no line in the conversation: {:?}",
            gui.app().state.agent.transcript
        );
        // The command is not a message: nothing called `/stop` was said to the agent.
        assert!(
            !gui.app()
                .state
                .agent
                .transcript
                .iter()
                .any(|line| matches!(line, Line::You(text) if text.contains("/stop"))),
            "the command was sent to the agent as a prompt"
        );
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn stop_says_so_when_there_is_nothing_to_stop() {
        // An idle panel is not sent a word an agent may not know, and the command leaves no trace
        // in the conversation.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        let said = gui.app().state.agent.transcript.len();
        gui.app_mut().state.agent.input = "/stop".to_owned();
        gui.app_mut().state.agent.send();
        assert_eq!(
            gui.app().state.agent.status,
            "no answer to stop",
            "an idle panel answered a command with something else"
        );
        assert_eq!(
            gui.app().state.agent.transcript.len(),
            said,
            "the command was written into the conversation"
        );
        assert!(
            !gui.app().state.agent.busy,
            "a command that stopped nothing started a turn"
        );
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn the_panels_own_stop_is_offered_with_the_agents_commands() {
        // A word a person can type and cannot find is a word only somebody who already knows it can
        // use: `/stop` is the panel's own, the agent never hears of it, so it is not in the agent's
        // answer and has to be offered beside it — and picking it has to work, which it does not if
        // the completed text is not read as the command.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // A slash, and the list of commands appears over the field.
        gui.app_mut().state.agent.input = "/".to_owned();
        gui.settle();
        assert!(
            painted_text(&gui, "/stop  stop the answer being written"),
            "the panel's own /stop is not in the list of commands"
        );
        // What is typed narrows the list, and the row is still the one asked for.
        gui.app_mut().state.agent.input = "/sto".to_owned();
        gui.settle();
        assert!(
            painted_text(&gui, "/stop  stop the answer being written"),
            "the panel's own /stop is not found by the first letters of its name"
        );

        // A turn with time in it, and the command taken from the list the way a person takes it.
        gui.app_mut().state.agent.input = "slow".to_owned();
        gui.app_mut().state.agent.send();
        wait(&mut gui, "the answer being written", |gui| {
            gui.app().state.agent.busy
        });
        gui.app_mut().state.agent.input = "/sto".to_owned();
        gui.settle();
        gui.harness
            .get_by_label("/stop  stop the answer being written")
            .click();
        gui.settle();
        // The row writes the command out with the space a command that takes something would want.
        // This one takes nothing, and the space costs nothing: `send` trims what was typed before
        // it reads the word, which is what makes the completed row a command and not a message.
        assert_eq!(
            gui.app().state.agent.input,
            "/stop ",
            "the picked row did not write the command into the field"
        );
        gui.app_mut().state.agent.send();
        assert!(
            gui.app().state.agent.input.is_empty(),
            "the picked command stayed in the field"
        );
        wait(&mut gui, "the answer stopping", |gui| {
            !gui.app().state.agent.busy
        });
        assert!(
            gui.app().state.agent.running(),
            "stopping the answer stopped the agent as well"
        );
        assert!(
            gui.app().state.agent.status.contains("cancelled"),
            "the picked command stopped nothing: {:?}",
            gui.app().state.agent.status
        );
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn a_restored_session_that_is_still_working_offers_to_stop_it() {
        // The agent a person stopped may have been in the middle of a turn: the session
        // comes back writing, and nothing will announce the end of a turn this panel never
        // started. The words are the whole account of the work — so the foot's button and
        // its clock follow the words, and the silence is what ends it. A button that said
        // "Send" over an answer being written is an offer to talk over it.
        let Some(mut gui) = with_agent_env(&[("ACP_TEST_RESUME_WORKS", "1")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // Stopped and started again: the restoration a person does by hand.
        gui.harness.get_by_label("Stop").click();
        wait(&mut gui, "the agent stopping", |gui| {
            !gui.app().state.agent.running()
        });
        gui.harness.get_by_label("Start").click();

        // The restored work is writing: the foot offers to stop it, and the clock runs.
        wait(&mut gui, "the restored work", |gui| {
            gui.app().state.agent.working()
        });
        gui.settle();
        assert!(
            gui.harness.query_by_label("Cancel").is_some(),
            "the restored work cannot be stopped from the foot"
        );
        let running = gui
            .app()
            .state
            .agent
            .elapsed()
            .expect("no clock for the restored work");
        std::thread::sleep(Duration::from_millis(250));
        gui.settle();
        let later = gui.app().state.agent.elapsed().expect("the clock");
        assert!(
            later > running,
            "the clock of the restored work is standing still: {running:?} then {later:?}"
        );

        // Quiet means the answer is over: the figure is kept and the foot sends again.
        wait(&mut gui, "the foot going back to Send", |gui| {
            gui.harness.query_by_label("Send").is_some()
                && gui.harness.query_by_label("Cancel").is_none()
        });
        let done = gui
            .app()
            .state
            .agent
            .elapsed()
            .expect("no figure for the finished work");
        std::thread::sleep(Duration::from_millis(300));
        gui.settle();
        assert_eq!(
            gui.app().state.agent.elapsed().expect("the figure"),
            done,
            "the clock of a finished turn kept running"
        );
        gui.app_mut().state.agent.stop();
    }

    fn answer(gui: &Gui) -> String {
        gui.app()
            .state
            .agent
            .transcript
            .iter()
            .filter_map(|line| match line {
                crate::agent::Line::Agent(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// What the agent said last: the line an answer about the session is, and not the whole
    /// replayed history the panel may have come back with.
    fn last_answer(gui: &Gui) -> String {
        gui.app()
            .state
            .agent
            .transcript
            .iter()
            .rev()
            .find_map(|line| match line {
                crate::agent::Line::Agent(text) => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// What the panel said about a switch of model or level, in the order it said it.
    fn switches(gui: &Gui) -> Vec<String> {
        gui.app()
            .state
            .agent
            .transcript
            .iter()
            .filter_map(|line| match line {
                crate::agent::Line::Note(text)
                    if text.starts_with("model: ") || text.starts_with("thinking: ") =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_project_keeps_the_agent_that_was_on_duty_and_opens_it_again() {
        // Who was working belongs to the project, like the layout: the next launch opens
        // that agent as though the person had pressed Start the moment the panel was in
        // front of them. An agent the file no longer knows is left alone.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();

        let config = tempfile::tempdir().unwrap();
        let mut first = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: Some(config),
        };
        first.settle();
        first
            .harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        first.settle();
        first.harness.get_by_label("Start").click();
        wait(&mut first, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        // The window closes: the workspace is written on close, and it says who was on duty.
        first.app_mut().state.save_workspace(None, 1000.0, true);
        drop(first);

        // The next launch: the agent is up before a finger is lifted, and it is running
        // the way the button would be told to.
        let config = tempfile::tempdir().unwrap();
        let mut second = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: Some(config),
        };
        second
            .harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        wait_stepping(&mut second, "the agent opening on its own", |gui| {
            gui.app().state.agent.running() && gui.app().state.agent.status.starts_with("ready")
        });
        assert!(
            second.harness.query_by_label("Stop").is_some(),
            "the agent did not open on its own"
        );
    }

    #[test]
    fn the_project_keeps_the_conversation_and_picks_it_up_next_time() {
        // A conversation is worth keeping: an agent that has read the project once knows
        // it. The id goes into `.andy-ide`, beside the layout, and the next launch asks
        // the agent to pick it up instead of starting from nothing.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();

        let mut first = {
            let config = tempfile::tempdir().unwrap();
            let mut gui = Gui {
                harness: window(
                    project.path(),
                    config.path(),
                    &[("a.txt", "one\n")],
                    Some("a.txt"),
                ),
                _project: tempfile::tempdir().unwrap(),
                _config: Some(config),
            };
            gui.settle();
            gui
        };
        first
            .harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        first.settle();
        first.harness.get_by_label("Start").click();
        wait(&mut first, "the session", |gui| {
            gui.app().state.agent.session.is_some()
        });

        let kept = std::fs::read_to_string(place.join("agent-session.json"))
            .expect("the project kept no conversation");
        assert!(
            kept.contains("stand-in-session"),
            "the id is not in the file: {kept}"
        );
        assert!(
            kept.contains("stand-in"),
            "the file does not say whose conversation it is: {kept}"
        );

        // The window closes — the agent process goes with it — and the project is opened
        // again, as on the next launch. The workspace is written on close, so the closing
        // window says who was on duty.
        first.app_mut().state.save_workspace(None, 1000.0, true);
        drop(first);

        let mut second = {
            let config = tempfile::tempdir().unwrap();
            let mut gui = Gui {
                harness: window(
                    project.path(),
                    config.path(),
                    &[("a.txt", "one\n")],
                    Some("a.txt"),
                ),
                _project: tempfile::tempdir().unwrap(),
                _config: Some(config),
            };
            gui.settle();
            gui
        };
        second
            .harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        // Nothing is pressed: the agent that was on duty when the window closed opens on
        // its own, as though the person had pressed Start the moment the panel was in
        // front of them, and the conversation it kept comes with it.
        wait(
            &mut second,
            "the conversation coming back on its own",
            |gui| gui.app().state.agent.status.contains("resumed"),
        );
        assert!(
            second.harness.query_by_label("Stop").is_some(),
            "the reopened window did not open its agent by itself"
        );

        // And the agent itself agrees: this is the conversation it kept, not a new one.
        second.app_mut().state.agent.input = "session".to_owned();
        second.settle();
        second.harness.get_by_label("Send").click();
        wait(&mut second, "the answer about the session", |gui| {
            answer(gui).contains("loaded")
        });
        assert_eq!(last_answer(&second), "stand-in-session loaded");
    }

    #[test]
    fn the_setup_row_makes_room_for_the_conversation_while_the_agent_runs() {
        // The row of the name and the command is the desk the agent is set up at; a running
        // agent is not being set up there, and the strip is only a row the conversation did
        // not ask for. It comes back when the agent stops, because the next setup happens
        // then.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        assert!(
            gui.harness.query_by_label("Name").is_some(),
            "the setup row is not there before the start"
        );
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        assert!(
            gui.harness.query_by_label("Name").is_none(),
            "the setup row is still there while the agent runs"
        );
        gui.harness.get_by_label("Stop").click();
        wait(&mut gui, "the agent stopping", |gui| {
            !gui.app().state.agent.running()
        });
        gui.settle();
        assert!(
            gui.harness.query_by_label("Name").is_some(),
            "the setup row did not come back after the stop"
        );
    }

    #[test]
    fn the_connection_says_what_it_is_doing() {
        // A start that is slow is a start the panel has to speak for: between "Start" and
        // "ready" it says which step it is at, so a person watching does not have to guess
        // whether the agent is coming up or never going to.
        let Some(mut gui) = with_agent_env(&[("ACP_TEST_INIT_DELAY_MS", "600")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait_stepping(&mut gui, "the step about the agent", |gui| {
            gui.harness
                .query_by_label_contains("Getting agent parameters")
                .is_some()
        });
        // The step is being held: the agent deliberately answers slowly, and the panel is
        // still saying it waits for the parameters.
        gui.settle();
        assert!(
            gui.harness
                .query_by_label_contains("Getting agent parameters")
                .is_some(),
            "the step vanished while the agent was still slow: {:?}",
            gui.app().state.agent.status
        );
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.settle();
        assert!(
            gui.harness
                .query_by_label_contains("Getting agent parameters")
                .is_none(),
            "the step stayed after the start finished"
        );
    }

    #[test]
    fn a_restored_session_brings_back_the_words_of_both_sides() {
        // On `session/load` an agent replays the conversation it kept, and the replay carries
        // the person's own words as well as its answers — one chunk per message with the role,
        // like Hermes' (`acp_adapter/server.py::_history_replay_updates`). Drawn into the same
        // line, the words of both sides would read as a conversation that was all answers, and
        // a person opening the panel would find half of what they said gone.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        std::fs::write(
            place.join("agent-session.json"),
            "{\"agent\":\"stand-in\",\"session\":\"kept-42\"}\n",
        )
        .unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: Some(config),
        };
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the conversation coming back", |gui| {
            gui.app().state.agent.status.contains("resumed")
        });

        let lines = gui.app().state.agent.transcript.clone();
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::You(text) if text == "why is the sky blue?"
            )),
            "the person's own words did not come back: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::Agent(text) if text == "Because air scatters blue light."
            )),
            "the answer did not come back in a line of its own: {lines:?}"
        );

        // And a fresh answer after the restore starts a line of its own, instead of growing
        // into the replayed answer as though both were one message.
        gui.app_mut().state.agent.input = "session".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer about the session", |gui| {
            last_answer(gui).contains("loaded")
        });
        assert_eq!(last_answer(&gui), "kept-42 loaded");
    }

    #[test]
    fn a_row_the_agent_wrote_itself_is_an_aside_and_not_the_words_of_the_person() {
        // The runtime hands a background-process receipt to the model as a `role="user"` row,
        // and the summary of a compacted context the same way, so a replay sends them as
        // ordinary user chunks: a restored conversation used to show those walls as the words
        // of the person. Nothing on the row says otherwise — Hermes marks none of them — so the
        // panel tells them apart by the shape of their opening words, and draws an aside of the
        // agent instead. The stand-in sends all three kinds when it is asked for them
        // (`ACP_TEST_NOTICES`).
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n\n\
                 [agent.env]\nACP_TEST_NOTICES = \"1\"\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        std::fs::write(
            place.join("agent-session.json"),
            "{\"agent\":\"stand-in\",\"session\":\"kept-42\"}\n",
        )
        .unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: Some(config),
        };
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the conversation coming back", |gui| {
            gui.app().state.agent.status.contains("resumed")
        });

        let lines = gui.app().state.agent.transcript.clone();
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::Notice { kind, text }
                    if kind == "background process"
                        && text == "[IMPORTANT: Background process proc_1 completed normally (exit code 0)."
            )),
            "a receipt is not a line of its own: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::Notice { kind, text }
                    if kind == "background process"
                        && text == "[IMPORTANT: Background process proc_2 completed normally (exit code 0)."
            )),
            "the second receipt is not a line of its own: {lines:?}"
        );
        // And the summary of a compacted context: a wall meant for the model, of which a person
        // is told that it happened and how much it took.
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::Notice { kind, text }
                    if kind == "context compaction" && text.contains("lines)")
            )),
            "the summary of a compacted context is not a line of its own: {lines:?}"
        );
        assert!(
            !lines.iter().any(|line| match line {
                crate::agent::Line::You(text) =>
                    text.contains("Background process") || text.contains("CONTEXT COMPACTION"),
                _ => false,
            }),
            "a service row came back as the words of the person: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::You(text) if text == "why is the sky blue?"
            )),
            "the person lost their own words: {lines:?}"
        );

        // And it is painted where the conversation is, in the weak line the panel gives the
        // business of the agent.
        let panel = gui.app().state.agent.shown_rect.expect("the panel");
        let drawn = gui.harness.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text)
                if text.galley.job.text.contains("context compacted")
                    && text.pos.x >= panel.left()
                    && text.pos.y >= panel.top()
                    && text.pos.y <= panel.bottom())
        });
        assert!(drawn, "the aside is not drawn in the panel");
        // And the wall itself is nowhere on the screen.
        let wall = gui.harness.output().shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Text(text)
                if text.galley.job.text.contains("Earlier turns were compacted"))
        });
        assert!(!wall, "the wall of the summary was drawn into the panel");
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn a_new_session_does_not_pick_up_the_conversation_the_project_kept() {
        // `Start` resumes what the project saved. "New session" must end that, including
        // the copy on disk: otherwise the next launch brings the old conversation back.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        // A conversation an earlier run left behind.
        std::fs::write(
            place.join("agent-session.json"),
            "{\"agent\":\"stand-in\",\"session\":\"kept-42\"}\n",
        )
        .unwrap();

        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: Some(config),
        };
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the kept conversation coming back", |gui| {
            gui.app().state.agent.status.contains("resumed")
        });
        gui.app_mut().state.agent.input = "session".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer about the session", |gui| {
            answer(gui).contains("loaded")
        });
        assert_eq!(last_answer(&gui), "kept-42 loaded");

        gui.harness.get_by_label("New session").click();
        wait(&mut gui, "the new conversation", |gui| {
            gui.app()
                .state
                .agent
                .status
                .contains("ready, session stand-in-session")
        });
        assert!(
            !gui.app().state.agent.status.contains("resumed"),
            "the fresh session was announced as a resumed one: {}",
            gui.app().state.agent.status
        );

        gui.app_mut().state.agent.input = "session".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer about the new session", |gui| {
            answer(gui).contains("new")
        });
        assert_eq!(answer(&gui), "stand-in-session new");

        let kept = std::fs::read_to_string(place.join("agent-session.json"))
            .expect("the project kept no conversation");
        assert!(
            kept.contains("stand-in-session") && !kept.contains("kept-42"),
            "the old conversation is still the one on disk: {kept}"
        );
    }

    #[test]
    fn folding_a_provider_does_not_dismiss_the_model_list() {
        // The list is grouped by provider, and each group folds. Folding one is how a
        // person looks past it at another, so a click on a group's own header must leave
        // the menu open — egui closes a menu on any click inside it by default.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the models", |gui| {
            gui.app().state.agent.models.len() == 4
        });

        gui.harness.get_by_label_contains("Small ▾").click();
        gui.settle();
        assert!(
            gui.harness.query_by_label_contains("Hermes 4").is_some(),
            "the list did not open"
        );
        // The provider is on the group's own line, not on every row under it.
        assert!(
            gui.harness.query_by_label("Hermes 4").is_some(),
            "the model row is not named by the model alone"
        );
        assert!(
            gui.harness.query_by_label_contains("Nous \u{b7}").is_none(),
            "the provider is repeated on every model row"
        );

        // Fold the "nous" group: its model goes, the list and the other provider stay.
        gui.harness.get_by_label("nous").click();
        gui.settle();
        assert!(
            gui.harness.query_by_label_contains("Hermes 4").is_none(),
            "the group did not fold"
        );
        assert!(
            gui.harness.query_by_label_contains("GPT-5").is_some(),
            "the list closed when a provider group was folded"
        );
        assert!(
            gui.harness.query_by_label_contains("Large").is_some(),
            "the list closed when a provider group was folded"
        );

        // Unfolding is the same click, and it must not dismiss the list either.
        gui.harness.get_by_label("nous").click();
        gui.settle();
        assert!(
            gui.harness.query_by_label_contains("Hermes 4").is_some(),
            "the group did not unfold, or the list closed"
        );

        // And a model that is actually chosen still ends the visit.
        gui.harness.get_by_label_contains("GPT-5").click();
        wait(&mut gui, "the model switching", |gui| {
            gui.app().state.agent.current_model.as_deref() == Some("openai/gpt-5")
        });
        assert!(
            gui.harness.query_by_label_contains("Hermes 4").is_none(),
            "the list stayed open after a model was chosen"
        );
    }

    #[test]
    fn the_model_list_scrolls_when_it_is_longer_than_the_window() {
        // A long list is why the grouping exists at all, and a list that cannot be
        // scrolled leaves the providers at the bottom unreachable.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        // The stand-in offers thirty models when it is told to, which is longer than the
        // box the panel gives the list.
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n\n\
                 [agent.env]\nACP_TEST_MANY_MODELS = \"1\"\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: Some(config),
        };
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the long list of models", |gui| {
            gui.app().state.agent.models.len() == 30
        });

        gui.harness.get_by_label_contains("Small ▾").click();
        gui.settle();
        let before = gui
            .harness
            .query_by_label_contains("Large")
            .expect("the list did not open")
            .rect()
            .min
            .y;

        // The pointer has to be over the list: egui only sends the wheel to what is
        // under it.
        gui.harness.get_by_label("Nous 1").hover();
        gui.harness.step();
        for _ in 0..6 {
            gui.harness.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -60.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::default(),
            });
            gui.harness.step();
        }

        // The entries moved up — or the first ones went out of view entirely, which is the
        // same thing said by a list that scrolled.
        let moved = match gui.harness.query_by_label_contains("Large") {
            Some(node) => node.rect().min.y < before,
            None => true,
        };
        assert!(moved, "the wheel did not move the model list");
        assert!(
            gui.app().state.agent.models_open,
            "the list closed while it was scrolled"
        );
    }

    #[test]
    fn a_model_pick_acknowledges_a_turn_lost_when_the_agent_restarted() {
        // A session whose turn was lost when the agent restarted refuses everything with
        // `unknown_execution` — a model pick, a fork of it, a new turn — and only `/discard <id>` frees
        // it. The panel reads the id out of the agent's own sentence, acknowledges the turn and asks for
        // the pick again, so neither the conversation nor the model is lost to a restart.
        let Some(mut gui) =
            with_agent_env(&[("ACP_TEST_LOST_TURN", "f663a7ac266646a3b8c3b4d1ef7b4a96")])
        else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the models and settings", |gui| {
            gui.app().state.agent.models.len() == 4 && gui.app().state.agent.options.len() == 2
        });

        gui.harness.get_by_label_contains("Small ▾").click();
        gui.settle();
        gui.harness.get_by_label_contains("GPT-5").click();
        wait(&mut gui, "the model switching", |gui| {
            gui.app().state.agent.current_model.as_deref() == Some("openai/gpt-5")
        });

        let notes: Vec<String> = gui
            .app()
            .state
            .agent
            .transcript
            .iter()
            .filter_map(|line| match line {
                crate::agent::Line::Note(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            notes.iter().any(|text| text.contains("lost a turn")),
            "the panel never said the turn was lost: {notes:?}"
        );
        assert_eq!(
            switches(&gui),
            vec!["model: OpenAI \u{b7} GPT-5".to_owned()],
            "the model the person picked was not the one that answered"
        );
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn a_change_of_model_or_thinking_is_said_in_the_conversation() {
        // A switch changes what answers and how hard it thinks. Nothing else in the panel
        // says so in the conversation, and an answer written by a model a person did not
        // ask for reads as a mistake.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the models and settings", |gui| {
            gui.app().state.agent.models.len() == 4 && gui.app().state.agent.options.len() == 2
        });
        assert!(
            switches(&gui).is_empty(),
            "a switch was announced before one happened: {:?}",
            switches(&gui)
        );

        gui.harness.get_by_label_contains("Small ▾").click();
        gui.settle();
        gui.harness.get_by_label_contains("GPT-5").click();
        wait(&mut gui, "the model switching", |gui| {
            gui.app().state.agent.current_model.as_deref() == Some("openai/gpt-5")
        });
        assert_eq!(
            switches(&gui),
            vec!["model: OpenAI \u{b7} GPT-5".to_owned()],
            "the model switch was not said in the conversation"
        );

        // The level of thinking: a setting of its own, with the levels the agent names.
        gui.harness.get_by_label_contains("default ▾").click();
        gui.settle();
        gui.harness.get_by_label("high").click();
        wait(&mut gui, "the level changing", |gui| {
            gui.app()
                .state
                .agent
                .options
                .iter()
                .find(|option| option.id == "reasoning_effort")
                .and_then(|option| option.current.as_deref())
                == Some("high")
        });
        assert_eq!(
            switches(&gui),
            vec![
                "model: OpenAI \u{b7} GPT-5".to_owned(),
                "thinking: high".to_owned()
            ],
            "the level was not said in the conversation"
        );
    }

    #[test]
    fn an_agent_that_offers_no_level_says_so_instead_of_offering_one() {
        // Hermes 0.22.5 offers the edit policy over ACP and nothing else: there the level
        // belongs to the model in the Hermes profile. A panel that offered its own levels
        // anyway would offer levels the agent has never heard of.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = [\"--no-levels\"]\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: Some(config),
        };
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the models and the edit policy", |gui| {
            gui.app().state.agent.models.len() == 4 && gui.app().state.agent.options.len() == 1
        });
        assert!(
            crate::agent::thought_level(&gui.app().state.agent.options).is_none(),
            "a level of thinking was read out of an agent that offers none"
        );

        // The line is there, and it is not a menu: pressing it offers nothing, because
        // there is nothing to offer.
        gui.harness.get_by_label_contains("thinking —").click();
        gui.settle();
        assert!(
            gui.harness.query_by_label("high").is_none(),
            "the panel offered levels the agent does not have"
        );

        // What the agent does offer is still a menu: the edit policy, which is a mode.
        gui.harness.get_by_label_contains("Default ▾").click();
        gui.settle();
        assert!(
            gui.harness.query_by_label_contains("Don't Ask").is_some(),
            "the modes the agent offers are not offered"
        );
    }

    #[test]
    fn alt_0_shows_the_panel_with_the_agents_from_the_file() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();

        let names: Vec<String> = gui
            .app()
            .state
            .agent
            .registry
            .agents
            .iter()
            .map(|agent| agent.name.clone())
            .collect();
        assert_eq!(
            names,
            vec!["stand-in".to_owned()],
            "the panel did not read agents.toml"
        );
        assert_eq!(gui.app().state.agent.chosen.as_deref(), Some("stand-in"));
        assert!(
            gui.harness.query_by_label("Start").is_some(),
            "there is no way to start the agent"
        );
    }

    /// Two entries are two processes and two conversations: moving the list to the second and
    /// pressing Start must not leave the words of the first on screen, because the agent in front
    /// has never seen them — and the next message would go to a stranger while the panel looked as
    /// though it remembered. The figure of the conversation just left goes with the words.
    #[test]
    fn another_agent_from_the_list_does_not_inherit_the_conversation_on_screen() {
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n\n[agent.env]\nACP_TEST_USAGE = \"1000:8000\"\n\n[[agent]]\nname = \"stand-in (2)\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy(),
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the first agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // Something said, so that the panel has a conversation to carry over — and a figure of
        // its context, which the stand-in sends at the end of a turn when it is asked to.
        gui.app_mut().state.agent.input = "hello".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the words of the first agent", |gui| {
            gui.app()
                .state
                .agent
                .transcript
                .iter()
                .any(|line| matches!(line, crate::agent::Line::You(text) if text == "hello"))
        });
        wait(&mut gui, "the figure of the conversation", |gui| {
            gui.app().state.agent.context_usage().is_some()
        });

        // The list, and the second entry started from it.
        // The list of agents is a combo box: it carries the chosen name as its value and no
        // label, so it is found by its role.
        gui.harness
            .get_by_role(egui::accesskit::Role::ComboBox)
            .click();
        gui.settle();
        gui.harness.get_by_label("stand-in (2)").click();
        gui.settle();
        assert_eq!(
            gui.app().state.agent.chosen.as_deref(),
            Some("stand-in (2)"),
            "the list did not move to the second entry"
        );
        // The words of the first agent are gone with it, and the one just named is opened
        // without the button: choosing an agent is asking for it.
        assert!(
            gui.app().state.agent.transcript.is_empty(),
            "the words of the first agent are still on screen: {:?}",
            gui.app().state.agent.transcript
        );
        assert!(
            gui.app().state.agent.context_usage().is_none(),
            "the figure of the conversation just left is still shown"
        );
        wait(&mut gui, "the second agent connecting by itself", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        assert!(
            gui.harness.query_by_label("Stop").is_some(),
            "the second agent was not opened by the choice alone"
        );
    }

    /// Two entries are two conversations, and the project keeps one per entry: coming back to an
    /// agent asks it for the id that entry kept, not for the one the other has just opened.
    #[test]
    fn each_agent_of_the_list_comes_back_to_its_own_conversation() {
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let place = project.path().join(".andy-ide");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(
            place.join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n\n[[agent]]\nname = \"stand-in (2)\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy(),
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        // What the project kept for each of the two entries.
        std::fs::write(
            place.join("agent-session.json"),
            "{\"sessions\": {\"stand-in\": \"kept-one\", \"stand-in (2)\": \"kept-two\"}}\n",
        )
        .unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(
            &mut gui,
            "the first entry resuming its conversation",
            |gui| gui.app().state.agent.status.contains("resumed"),
        );
        gui.app_mut().state.agent.input = "session".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer about the first conversation", |gui| {
            answer(gui).contains("loaded")
        });
        assert_eq!(last_answer(&gui), "kept-one loaded");

        // The other entry, and the conversation of its own.
        gui.harness
            .get_by_role(egui::accesskit::Role::ComboBox)
            .click();
        gui.settle();
        gui.harness.get_by_label("stand-in (2)").click();
        gui.settle();
        wait(
            &mut gui,
            "the second entry resuming its conversation",
            |gui| gui.app().state.agent.status.contains("resumed"),
        );
        gui.app_mut().state.agent.input = "session".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(
            &mut gui,
            "the answer about the second conversation",
            |gui| answer(gui).contains("loaded"),
        );
        assert_eq!(last_answer(&gui), "kept-two loaded");

        // And the record still holds both, each under its own agent.
        let kept = std::fs::read_to_string(place.join("agent-session.json"))
            .expect("the project kept no conversation");
        assert!(
            kept.contains("kept-one") && kept.contains("kept-two"),
            "one entry took the record of the other: {kept}"
        );
    }

    #[test]
    fn a_command_typed_into_the_field_is_what_runs() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();

        // A command that is in no file anywhere: typed, and started as typed.
        let typed = format!("{:?} --not-an-argument-it-knows", stand_in().unwrap());
        gui.app_mut().state.agent.command = typed.clone();
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the typed agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "hello".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer from the typed agent", |gui| {
            !answer(gui).is_empty()
        });
        assert_eq!(answer(&gui), "Hello");

        // An unreadable command is refused in words, before anything is spawned.
        gui.app_mut().state.agent.stop();
        gui.app_mut().state.agent.command = "agent \"unfinished".to_owned();
        gui.settle();
        gui.harness.get_by_label("Start").click();
        gui.settle();
        assert!(
            !gui.app().state.agent.running(),
            "an unreadable command was started"
        );
        assert!(
            gui.app().state.agent.status.contains("never closed"),
            "the refusal is not in words: {:?}",
            gui.app().state.agent.status
        );
    }

    #[test]
    fn remember_writes_the_typed_command_into_the_file() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();

        let typed = format!("{:?}", stand_in().unwrap());
        gui.app_mut().state.agent.command = typed.clone();
        gui.settle();
        gui.harness.get_by_label("Remember").click();
        gui.settle();

        let place = gui._project.path().join(".andy-ide").join("agents.toml");
        let text = std::fs::read_to_string(&place).expect("the file");
        assert!(
            text.contains("acp_test_agent"),
            "the typed command is not in the file: {text}"
        );
        let read = ide_agents::Registry::load(&place).expect("reading it back");
        // The name is the one in the field, not one guessed from the program: the entry
        // that was there keeps its name and takes the new command.
        let saved = read
            .get("stand-in")
            .unwrap_or_else(|| panic!("the agent did not come back: {:?}", read.agents));
        assert_eq!(
            saved.command,
            stand_in().unwrap().to_string_lossy(),
            "the command was not saved"
        );
    }

    #[test]
    fn enter_in_the_agent_field_stays_out_of_the_editor() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        let before = gui.app().state.active_buffer().unwrap().text().to_owned();
        // The last text field in the panel is the one that talks to the agent: the
        // command field is drawn above it.
        let fields = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput);
        let last = fields.last().expect("the message field");
        last.click();
        gui.settle();
        gui.harness.event(egui::Event::Text("hi".to_owned()));
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        assert_eq!(
            gui.app().state.active_buffer().unwrap().text(),
            before,
            "the Enter meant for the agent put a newline in the editor"
        );
        assert!(
            gui.app()
                .state
                .agent
                .transcript
                .iter()
                .any(|line| matches!(line, crate::agent::Line::You(text) if text == "hi")),
            "the message was not sent: {:?}",
            gui.app().state.agent.transcript
        );
    }

    #[test]
    fn a_question_gets_an_answer_that_streams_in() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "hello".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer", |gui| !answer(gui).is_empty());

        assert_eq!(answer(&gui), "Hello", "the pieces did not add up");
        assert!(
            gui.harness.query_by_label_contains("Hello").is_some(),
            "the answer is not on screen"
        );
        wait(&mut gui, "the turn ending", |gui| {
            !gui.app().state.agent.busy
        });
    }

    #[test]
    fn an_answer_is_read_as_markdown_while_it_arrives() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "markdown".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer", |gui| !answer(gui).is_empty());

        // The text keeps its Markdown, the screen does not show the markers: what is
        // drawn is the rendered form, not the source.
        assert_eq!(answer(&gui), "**bold** and `code`");
        assert!(
            gui.harness.query_by_label_contains("**bold**").is_none(),
            "the answer is on screen as Markdown source, not as Markdown"
        );
        assert!(
            gui.harness.query_by_label_contains("bold").is_some(),
            "the bold word is not on screen at all"
        );
    }

    #[test]
    fn the_keyboard_stays_in_the_field_after_a_message_is_sent() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        let before = gui.app().state.active_buffer().unwrap().text().to_owned();
        let fields = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput);
        fields.last().expect("the message field").click();
        gui.settle();
        gui.harness.event(egui::Event::Text("one".to_owned()));
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        // The next thing typed, with no click in between, is a message and not code.
        gui.harness.event(egui::Event::Text("next".to_owned()));
        gui.settle();
        assert_eq!(
            gui.app().state.agent.input,
            "next",
            "the field lost the keyboard after sending: focus={:?} editor={:?} status={:?}",
            gui.harness.ctx.memory(|memory| memory.focused()),
            gui.app()
                .state
                .active_buffer()
                .map(|buffer| buffer.text().to_owned()),
            gui.app().state.agent.status
        );
        assert_eq!(
            gui.app().state.active_buffer().unwrap().text(),
            before,
            "the next message was typed into the file"
        );

        // The keyboard is still the field's own: nothing else has taken it between the
        // send and now.
        assert_eq!(
            gui.harness.ctx.memory(|memory| memory.focused()),
            Some(egui::Id::unique("agent-message")),
            "the field does not hold the keyboard after sending"
        );
    }

    #[test]
    fn a_message_typed_mid_answer_is_queued_and_then_sent() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "slow".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        gui.settle();
        assert!(gui.app().state.agent.busy, "the agent is not answering yet");

        // Written while the answer is still coming: kept, and the field keeps the keys.
        let fields = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput);
        fields.last().expect("the message field").click();
        gui.settle();
        gui.harness.event(egui::Event::Text("next".to_owned()));
        gui.settle();
        assert_eq!(gui.app().state.agent.input, "next");
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        assert!(
            gui.app().state.agent.status.contains("queued"),
            "the message was not queued: {:?}",
            gui.app().state.agent.status
        );

        // And it goes out by itself when the answer ends — nobody has to press Enter twice.
        wait(&mut gui, "the queued message going out", |gui| {
            gui.app()
                .state
                .agent
                .transcript
                .iter()
                .any(|line| matches!(line, crate::agent::Line::You(text) if text == "next"))
        });
    }

    #[test]
    fn the_status_line_names_the_model_the_level_and_the_context() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        // What it offers arrived with the session, before anything was asked: the models,
        // the edit modes, and the settings — of which the level of thinking is one.
        wait(&mut gui, "the models and modes", |gui| {
            gui.app().state.agent.models.len() == 4
                && gui.app().state.agent.modes.len() == 3
                && gui.app().state.agent.options.len() == 2
        });
        assert_eq!(
            gui.app()
                .state
                .agent
                .models
                .iter()
                .map(|model| model.name.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Small",
                "Large",
                "Nous \u{b7} Hermes 4",
                "OpenAI \u{b7} GPT-5"
            ]
        );
        assert_eq!(
            gui.app().state.agent.current_model.as_deref(),
            Some("small")
        );
        assert!(
            gui.harness.query_by_label_contains("⏱").is_some(),
            "the status line is not drawn at all"
        );
        assert!(
            gui.harness.query_by_label_contains("Small").is_some(),
            "the model is not on the status line"
        );
        assert!(
            gui.harness.query_by_label_contains("default").is_some(),
            "the level of thinking is not on the status line"
        );

        // Choosing another model asks the agent, and the line follows the answer.
        gui.harness.get_by_label_contains("Small ▾").click();
        gui.settle();
        gui.harness.get_by_label_contains("Large").click();
        wait(&mut gui, "the model switching", |gui| {
            gui.app().state.agent.current_model.as_deref() == Some("large")
        });

        // A turn: the timer runs, and the context figure arrives with the answer.
        gui.app_mut().state.agent.input = "model".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer and its figure", |gui| {
            gui.app().state.agent.usage.is_some()
        });
        // The mode the agent reports is its edit policy, which is what ACP modes carry.
        assert_eq!(answer(&gui), "large / ask", "the switch did not arrive");
        assert!(
            gui.app().state.agent.elapsed().is_some(),
            "the turn left no time behind"
        );
        assert!(
            gui.harness.query_by_label_contains("42% of 100k").is_some(),
            "the context figure is not on the status line: {:?}",
            gui.app().state.agent.usage
        );
        assert!(
            gui.harness.query_by_label_contains("⏱").is_some(),
            "the timer is not on the status line"
        );
    }

    #[test]
    fn the_name_given_by_hand_is_the_one_the_list_shows() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();

        // A name of its own: two agents run from one binary are two entries to a person,
        // and a name taken from the program cannot tell them apart.
        gui.app_mut().state.agent.name = "Fast stand-in".to_owned();
        gui.settle();
        gui.harness.get_by_label("Remember").click();
        gui.settle();

        let place = gui._project.path().join(".andy-ide").join("agents.toml");
        let text = std::fs::read_to_string(&place).expect("the file");
        assert!(
            text.contains("Fast stand-in"),
            "the name is not in the file: {text}"
        );
        let read = ide_agents::Registry::load(&place).expect("reading it back");
        assert!(
            read.get("Fast stand-in").is_some(),
            "the agent did not come back under its name: {:?}",
            read.agents
        );
    }

    #[test]
    fn the_name_and_the_command_are_on_one_row() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();

        let fields = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::TextInput);
        // The message field is the field of several lines, and it is the last row of all.
        let message = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .last()
            .expect("the message field")
            .rect();
        let rows: Vec<egui::Rect> = fields.map(|field| field.rect()).collect();
        assert!(
            rows.len() >= 2,
            "the name and the command are not both on screen: {rows:?}"
        );
        let (name, command) = (rows[0], rows[1]);
        let middle = |rect: egui::Rect| rect.center().y;
        assert!(
            (middle(name) - middle(command)).abs() < 1.0,
            "the fields are on two rows: {name:?} and {command:?}"
        );
        assert!(
            name.right() <= command.left(),
            "the fields overlap: {name:?} and {command:?}"
        );
        assert!(
            message.top() > command.bottom(),
            "the message field is not on a row of its own: {message:?}"
        );
    }

    #[test]
    fn a_selection_in_the_panel_is_copied_with_ctrl_insert() {
        // egui copies a label selection only when a copy *event* arrives, and the keyboard
        // backend makes one out of Ctrl+C alone. The editor holds the keyboard when
        // nothing else does, so the shortcut has to be recognised for the panel first.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.app_mut().state.agent.input = "hello".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the answer", |gui| !answer(gui).is_empty());
        gui.settle();

        // Select the words the agent said, the way a hand does: press, drag, release.
        let label = gui
            .harness
            .query_by_label_contains("Hello")
            .expect("the answer is not on screen")
            .rect();
        let from = egui::pos2(label.left() + 1.0, label.center().y);
        let to = egui::pos2(label.right() - 1.0, label.center().y);
        gui.harness.event(egui::Event::PointerMoved(from));
        gui.harness.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
        gui.harness.event(egui::Event::PointerMoved(to));
        gui.harness.step();
        gui.harness.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();

        gui.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::CTRL));
        gui.harness.event(egui::Event::Key {
            key: egui::Key::Insert,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL,
        });
        gui.harness.step();
        let output = gui.harness.output().clone();
        gui.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));

        let copied = output.platform_output.commands.iter().find_map(|command| {
            if let egui::OutputCommand::CopyText(text) = command {
                Some(text.clone())
            } else {
                None
            }
        });
        assert_eq!(
            copied.as_deref(),
            Some("Hello"),
            "Ctrl+Insert copied {copied:?} instead of the selected words"
        );
    }

    /// A press, a move and a release: how a hand picks words out.
    fn drag_with_the_left_button(gui: &mut Gui, from: egui::Pos2, to: egui::Pos2) {
        gui.harness.event(egui::Event::PointerMoved(from));
        gui.harness.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
        gui.harness.event(egui::Event::PointerMoved(to));
        gui.harness.step();
        gui.harness.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
    }

    /// The words picked out with the mouse stay picked out when the menu is asked for.
    ///
    /// This is the whole of Andy's report, and the trap was the menu itself: a popup that lands under the
    /// pointer takes the hover off the words, egui reads "a press with nothing hovered" as a click
    /// somewhere else, and the highlight went the moment the right button came down. The menu now opens a
    /// little away from the pointer — and this asks egui to copy what is still selected, after the press.
    #[test]
    fn the_words_picked_out_are_copied_when_the_left_button_comes_up() {
        let Some(mut gui) = with_agent() else {
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        {
            let agent = &mut gui.app_mut().state.agent;
            agent.transcript.clear();
            agent
                .transcript
                .push(Line::Agent("Hello world from the panel".to_owned()));
        }
        gui.settle();

        let words = gui
            .harness
            .query_by_label_contains("Hello world")
            .expect("нет надписи")
            .rect();
        let from = egui::pos2(words.left() + 2.0, words.center().y);
        let to = egui::pos2(words.left() + 40.0, words.center().y);
        drag_with_the_left_button(&mut gui, from, to);
        // Andy's way: letting the left button go *is* the copy. Nothing is asked of the menu — there is no
        // menu — and the words come out of egui's own selection, which is drawn from the same galleys it
        // hit-tests with, so what is copied is what was under the pointer.
        // The copy is asked for on the frame *after* the release — that is when the panel hands egui the
        // event — so the output has to be read on that frame: a settled window stopped mentioning it long
        // before. A few frames are tried, and the first one that says anything is the one that counts.
        let mut copied: Vec<String> = Vec::new();
        for _ in 0..4 {
            gui.harness.step();
            copied = gui
                .harness
                .output()
                .platform_output
                .commands
                .iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(words) => Some(words.clone()),
                    _ => None,
                })
                .collect();
            if !copied.is_empty() {
                break;
            }
        }
        assert!(
            copied.iter().any(|words| words == "Hello w"),
            "letting the button go copied {copied:?} instead of the words picked out"
        );
        // And the panel says so: a copy nobody is told about is a copy nobody trusts.
        gui.settle();
        assert!(
            gui.harness.query_by_label_contains("Скопировано").is_some(),
            "the panel copied the words and said nothing about it"
        );

        gui.harness.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
        gui.harness.event(egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
    }

    #[test]
    fn a_permission_is_a_question_with_buttons_and_the_turn_waits() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "ask".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the question", |gui| {
            gui.app().state.agent.asking.is_some()
        });

        let (_, request) = gui.app().state.agent.asking.clone().expect("a question");
        assert_eq!(request.title(), "Run the tests");
        assert!(
            gui.harness.query_by_label("Allow").is_some(),
            "the question is not on screen with its options"
        );

        gui.harness.get_by_label("Allow").click();
        wait(&mut gui, "the answer to the question", |gui| {
            answer(gui) == "allowed"
        });
        // The question and the answer stay in the conversation: the card itself vanishes when it is
        // answered, and Andy could not find either of them afterwards.
        assert!(
            gui.app().state.agent.transcript.iter().any(|line| matches!(
                line,
                Line::Note(text) if text.contains("asked") && text.contains("chose")
            )),
            "the question and the answer are not kept in the conversation: {:?}",
            gui.app().state.agent.transcript
        );
        assert!(
            gui.app().state.agent.asking.is_none(),
            "the question stayed after it was answered"
        );
    }

    #[test]
    fn a_switch_of_model_over_a_large_session_is_a_question_first() {
        // Hermes guards a switch of model on a large session with a permission request
        // (`model.switch_context_confirm_tokens`), and changes nothing until the person allows it. A panel
        // whose worker sat waiting on the change could not show the card — and the switch hung forever.
        let Some(mut gui) = with_agent_env(&[("ACP_TEST_CONFIRM_MODEL_SWITCH", "1")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent with its models", |gui| {
            gui.app().state.agent.status.starts_with("ready")
                && gui.app().state.agent.models.len() == 4
        });
        let opening = gui.app().state.agent.current_model.clone();

        // The switch is a question first: nothing changes until it is answered.
        gui.app_mut().state.agent.set_model("openai/gpt-5");
        gui.settle();
        wait(&mut gui, "the question about the switch", |gui| {
            gui.app().state.agent.asking.is_some()
        });
        assert!(
            gui.harness.query_by_label("Switch anyway").is_some(),
            "the confirmation is not on screen with its options"
        );
        assert_eq!(
            gui.app().state.agent.current_model.clone(),
            opening,
            "the model changed before the switch was allowed"
        );

        // Allowed: now it changes, and it is said in the conversation.
        gui.harness.get_by_label("Switch anyway").click();
        wait(&mut gui, "the model switching", |gui| {
            gui.app().state.agent.current_model.as_deref() == Some("openai/gpt-5")
        });
        assert_eq!(
            switches(&gui).last().map(String::as_str),
            Some("model: OpenAI \u{b7} GPT-5"),
            "the switch was not said in the conversation: {:?}",
            switches(&gui)
        );
    }

    #[test]
    fn the_agent_can_ask_the_person_to_choose_a_variant() {
        // ACP's elicitation: the agent cannot decide which way to go, offers variants,
        // and waits. The panel draws them as buttons and sends back the value, not the
        // title — the title is for the person, the value is for the agent.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "choose".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the variants", |gui| {
            gui.app().state.agent.choice.is_some()
        });
        let (_, request) = gui.app().state.agent.choice.clone().expect("a choice");
        assert_eq!(request.title(), "Which variant should I write?");
        assert!(
            gui.harness
                .query_by_label("Readable \u{2014} a few lines, with the reasoning behind them")
                .is_some(),
            "the variants are not on screen"
        );

        gui.harness
            .get_by_label("Readable \u{2014} a few lines, with the reasoning behind them")
            .click();
        wait(&mut gui, "the chosen variant coming back", |gui| {
            answer(gui).contains("readable")
        });
        assert_eq!(answer(&gui), "readable");
        assert!(
            gui.app().state.agent.choice.is_none(),
            "the choice stayed after it was answered"
        );
    }

    #[test]
    fn a_question_of_the_agent_reaches_the_desk_when_the_panel_is_away() {
        // What the notifications are for: the agent waits for an answer and the person is not
        // looking at the panel. A question is the one time the agent cannot go on without them.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let written = gui.app_mut().watch_notifications();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // The panel goes away before the question arrives.
        {
            let app = gui.app_mut();
            crate::app::hide_panel(&mut app.dock, &mut app.state, Tab::Agent);
        }
        gui.settle();
        gui.app_mut().state.agent.input = "choose".to_owned();
        gui.app_mut().state.agent.send();
        wait(&mut gui, "the question", |gui| {
            gui.app().state.agent.choice.is_some()
        });
        gui.settle();

        let shown = written.shown();
        assert_eq!(
            shown.len(),
            1,
            "the desk was told {shown:?} about one question"
        );
        assert_eq!(
            shown[0].0, "Ждём вашего ответа",
            "the title does not say the agent waits: {}",
            shown[0].0
        );
        assert_eq!(
            shown[0].1, "Which variant should I write?",
            "the body is not the question itself"
        );
    }

    #[test]
    fn a_question_reaches_the_desk_without_the_window_being_drawn() {
        // The window is drawn on demand, and one that is not on screen — another workspace, a person
        // away from the desk — is given no frames at all: egui cannot be woken into one, which is what
        // a repaint asked for from another thread found out on Wayland. So the desk is told by the
        // thread the agent speaks on, and this asks for exactly that: nothing is drawn after the
        // request, and the desk is told all the same.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let written = gui.app_mut().watch_notifications();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        // The person has walked off, and the panel is not the thing on screen: the notice is due.
        {
            let app = gui.app_mut();
            crate::app::hide_panel(&mut app.dock, &mut app.state, Tab::Agent);
        }
        gui.settle();
        assert!(
            !gui.app().state.agent.looking.lock().unwrap().panel_in_front,
            "the check did not manage to put the panel out of sight"
        );

        gui.app_mut().state.agent.input = "choose".to_owned();
        gui.app_mut().state.agent.send();

        // From here nothing is drawn at all.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while written.shown().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }

        let shown = written.shown();
        assert_eq!(
            shown.len(),
            1,
            "the desk was told {shown:?} about one question, frames or no frames"
        );
        assert_eq!(
            shown[0].0, "Ждём вашего ответа",
            "the title does not say the agent waits: {}",
            shown[0].0
        );
        assert_eq!(
            shown[0].1, "Which variant should I write?",
            "the body is not the question itself"
        );
    }

    #[test]
    fn the_window_says_how_long_the_agent_has_been_quiet() {
        // A turn that compacts its own context is silent for minutes, and a row sitting at
        // `answering…` all that time is what a hang looks like. Asked here: that the window says
        // the one thing it can see, where a person is looking.
        let mut gui = Gui::new(&[("a.rs", "fn a() {}\n")], Some("a.rs"));
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        {
            let agent = &mut gui.app_mut().state.agent;
            agent.status = "answering…".to_owned();
            agent.turn_in_flight_for(std::time::Duration::from_secs(90));
        }
        gui.settle();

        let sayings: Vec<String> = gui
            .harness
            .output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            sayings
                .iter()
                .any(|text| text.contains("no word from the agent for 1:30")),
            "the window did not say how long the agent has been quiet: {sayings:?}"
        );
    }

    /// Everything the record of the wire holds: this run's file, and the one it rotated away.
    fn the_wire_record() -> String {
        let path = crate::log::wire_path();
        let there = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap_or_default();
        format!("{}{}", there(path.with_extension("log.1")), there(path))
    }

    #[test]
    fn every_line_of_a_session_reaches_the_file_of_the_wire() {
        // The panel draws its reading of the protocol, and when the two disagree the lines are the
        // truth — a summary of a compacted context drawn as the words of a person was exactly such
        // a disagreement. What is asked here is that a session the window started writes both
        // directions into the file of the wire: a record never opened is no record at all when it
        // is needed.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // Each session opens its part of the record with a line naming the directory it was started
        // in, and that directory is this window's own project — so the part of the record after
        // that line is what *this* session wrote, and no earlier run can be mistaken for it.
        let started_in = gui._project.path().to_string_lossy().into_owned();
        let held = the_wire_record();
        let ours = held
            .rsplit_once(&format!("in {started_in}, every line of it below"))
            .map(|(_, rest)| rest)
            .unwrap_or("");
        assert!(
            !ours.trim().is_empty(),
            "the record holds nothing from this session: {held:?}"
        );
        assert!(
            ours.contains(r#""method":"initialize""#),
            "the handshake this window sent is not in the record: {ours:?}"
        );
        assert!(
            ours.contains("-> ") && ours.contains("<- "),
            "one of the two directions is missing from the record: {ours:?}"
        );
        assert!(
            ours.contains(r#""result""#),
            "the answers of the agent are missing from the record: {ours:?}"
        );
    }

    #[test]
    fn a_finished_turn_reaches_the_desk() {
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let written = gui.app_mut().watch_notifications();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        {
            let app = gui.app_mut();
            crate::app::hide_panel(&mut app.dock, &mut app.state, Tab::Agent);
        }
        gui.settle();

        gui.app_mut().state.agent.input = "hello".to_owned();
        gui.app_mut().state.agent.send();
        wait(&mut gui, "the turn ending", |gui| {
            !gui.app().state.agent.busy
        });
        gui.settle();

        let shown = written.shown();
        assert!(
            shown.iter().any(|(title, _)| title == "Ответ готов"),
            "the end of the turn was not told to the desk: {shown:?}"
        );
    }

    #[test]
    fn the_variants_are_inside_the_panel_whatever_the_window() {
        // The answer to a question has to be on screen. Laid out to what the dock *could*
        // give rather than to what is drawn, a card comes out wider than the panel and its
        // refusal is cut away; grown to its own height, its offers go past the bottom edge,
        // where egui clips them and they take no click — the question is there, the answers
        // are not, and the agent waits for an answer nobody can give.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "choose".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the variants", |gui| {
            gui.app().state.agent.choice.is_some()
        });

        let inside = |gui: &Gui, label: &str| {
            let panel = gui
                .app()
                .state
                .agent
                .shown_rect
                .expect("the panel is drawn");
            let node = gui
                .harness
                .query_by_label(label)
                .unwrap_or_else(|| panic!("{label} is not on screen at all"));
            let rect = node.rect();
            assert!(
                panel.x_range().contains(rect.left())
                    && panel.x_range().contains(rect.right() - 1.0),
                "{label} runs out of the panel: {rect:?} in {panel:?}"
            );
            assert!(
                panel.y_range().contains(rect.top())
                    && panel.y_range().contains(rect.bottom() - 1.0),
                "{label} is past the panel's edge: {rect:?} in {panel:?}"
            );
        };

        // A card that has to scroll keeps a scroll bar, and a scroll bar fades in and out:
        // `settle` runs until nothing asks to be drawn, which a fading bar never does. A
        // handful of frames is enough to lay the panel out.
        let lay_out = |gui: &mut Gui| {
            for _ in 0..10 {
                gui.harness.step();
            }
        };

        for size in [
            egui::vec2(1200.0, 800.0),
            egui::vec2(1000.0, 620.0),
            egui::vec2(820.0, 560.0),
        ] {
            gui.harness.set_size(size);
            lay_out(&mut gui);
            // The first answer: the part that has to be on screen for a person to answer
            // at all, in any panel that can hold it. The question above it is drawn with it
            // — the card scrolls as one piece — and the rest of the answers are a scroll
            // away rather than off the panel.
            inside(&gui, "Compact \u{2014} one line, no detail");
        }

        // In a panel with room, nothing is left to a scroll: every variant is on screen.
        gui.harness.set_size(egui::vec2(1200.0, 800.0));
        lay_out(&mut gui);
        inside(&gui, "Compact \u{2014} one line, no detail");
        inside(
            &gui,
            "Readable \u{2014} a few lines, with the reasoning behind them",
        );
        inside(&gui, "Formal \u{2014} a full report in the usual structure");
    }

    #[test]
    fn no_two_widgets_share_an_id_in_the_panel() {
        // egui warns about two widgets under one id by drawing a red box and a line marked
        // with a flame over them — but only in a debug build, which is how the editor is run
        // while it is being written. Two scroll areas are the easy pair to fall into: an
        // unnamed one takes its id from the ui it is drawn in, and the panel draws the
        // conversation and the question card in the same ui.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        ask_for_a_choice(&mut gui);

        let warnings = |gui: &Gui| {
            let mut found = Vec::new();
            for clipped in &gui.harness.output().shapes {
                match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.job.text.starts_with('\u{1f525}') => {
                        found.push(text.galley.job.text.clone());
                    }
                    egui::Shape::Rect(rect)
                        if rect.stroke.color == egui::Color32::from_rgb(255, 0, 0) =>
                    {
                        found.push(format!("a red box at {:?}", rect.rect));
                    }
                    _ => {}
                }
            }
            found
        };

        // With the card up — the card holds a scroll area of its own — and after it is gone.
        assert!(
            warnings(&gui).is_empty(),
            "egui is warning about the panel: {:?}",
            warnings(&gui)
        );
        gui.harness.get_by_label("None of these").click();
        wait(&mut gui, "the refusal coming back", |gui| {
            answer(gui).contains("none")
        });
        gui.harness.step();
        assert!(
            warnings(&gui).is_empty(),
            "egui is warning about the panel: {:?}",
            warnings(&gui)
        );
    }

    #[test]
    fn two_thoughts_of_one_length_do_not_share_an_id() {
        // Every block of thinking is named "Thinking…", and their id used to be built from
        // the length of what was thought. Two thoughts of equal length therefore landed on
        // one id, and egui drew its warning box over them — the red frames that covered the
        // whole transcript the moment a session was restored. A thought being written also
        // changed length with every chunk, which is the box that flickers while an answer
        // streams.
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        // Two thoughts of one length and different in their words: that is what a restored
        // conversation holds, and what one id for both would put a warning box over.
        let words = [
            "first", "thought", "about", "the", "parser", "in", "the", "file",
        ];
        let mut other = words;
        other[0] = "other";
        let first = words.join(" ");
        let second = other.join(" ");
        assert_eq!(
            first.len(),
            second.len(),
            "the two thoughts of this check have to be one length"
        );
        let transcript = &mut gui.app_mut().state.agent.transcript;
        transcript.push(crate::agent::Line::Thinking(first.to_owned()));
        transcript.push(crate::agent::Line::Thinking(second.to_owned()));
        gui.settle();

        assert!(
            warnings_of(&gui).is_empty(),
            "egui is warning about the thinking blocks: {:?}",
            warnings_of(&gui)
        );
    }

    #[test]
    fn a_table_of_long_cells_wraps_inside_the_panel() {
        // A cell of a table is a share of the panel wide and wraps inside it. The renderer
        // puts a cell in a container that never wraps, and three cells of a sentence each
        // made the table 240 px wider than the panel — a horizontal bar under a table with
        // nothing wide in it. A table that fits by dropping what it cannot draw would be no
        // better, so the cells are looked for as well as measured.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // A sentence long enough that three of them in a row want more room than the
        // panel has: with the renderer drawing the cells, this table came out 240 px too
        // wide.
        let sentence =
            "Every cell here is a phrase long enough to need wrapping somewhere in the line";
        let table = format!(
            "| what | why | how |\n| --- | --- | --- |\n| {s} | {s} | {s} |\n",
            s = sentence
        );
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table));
        gui.settle();

        let panel = gui.app().state.agent.shown_rect.expect("the panel");
        let mut columns: Vec<f32> = Vec::new();
        let mut widest: f32 = 0.0;
        for clipped in &gui.harness.output().shapes {
            if let egui::Shape::Text(text) = &clipped.shape {
                let inside = text.pos.x >= panel.left() - 40.0
                    && text.pos.y >= panel.top()
                    && text.pos.y <= panel.bottom();
                if !inside {
                    continue;
                }
                if text.galley.job.text.contains("Every cell") {
                    columns.push(text.pos.x);
                }
                widest = widest.max(text.pos.x + text.galley.size().x);
            }
        }
        columns.sort_by(|a, b| a.partial_cmp(b).unwrap());
        columns.dedup_by(|a, b| (*a - *b).abs() < 1.0);
        assert!(
            columns.len() >= 3,
            "the cells of the table are not drawn: {} of them are on screen",
            columns.len()
        );
        assert!(
            widest <= panel.right() + 1.0,
            "the table is wider than the panel: {widest:.1} against {:.1}",
            panel.right()
        );
        // A cell that wraps still keeps its column: the share is what holds the columns
        // apart, whether the cell fills it or wraps inside it.
        let share = panel.width() / columns.len() as f32;
        for pair in columns.windows(2) {
            assert!(
                pair[1] - pair[0] > share * 0.6,
                "two columns are squeezed together: {:.1} apart, a share is {share:.1}",
                pair[1] - pair[0]
            );
        }
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn a_table_column_is_never_narrower_than_its_longest_word() {
        // A word wider than the column it stands in is broken at an arbitrary character: the
        // renderer falls back from a word boundary to a dash, to punctuation and then to any
        // character at all, so the letters of one word stand on two lines with no hyphen
        // between them. Eight columns in a panel of this width gave every column the same
        // narrow share, and the long cell came out in pieces.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        let long = "pneumonoultramicroscopicsilicovolcanoconiosis";
        let heading = "| a | b | c | d | e | f | g | h |";
        let rule = "| --- | --- | --- | --- | --- | --- | --- | --- |";
        let row = format!("| 1 | {long} | 3 | 4 | 5 | 6 | 7 | 8 |");
        let table = format!("{heading}\n{rule}\n{row}\n");
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table));
        gui.settle();

        // The word is drawn at all: a table that is not drawn cuts nothing in half, and a check
        // of the words alone would pass on an empty panel.
        assert!(
            gui.harness.output().shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text)
                    if text.galley.job.text.contains(long))
            }),
            "the cell with the long word is not drawn"
        );
        let cut = words_cut_in_half(&gui, long);
        assert!(cut.is_empty(), "the table cuts a word in half: {cut:?}");
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn a_line_without_spaces_stays_inside_the_panel() {
        // Code and inline code carry lines with nowhere to break — a path, a hash, a URL —
        // and the answer is read in a panel, not in a page that scrolls sideways. What the
        // panel draws has to be no wider than the panel.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        for (name, body) in [
            ("a block of code", format!("```\n{}\n```", "x".repeat(300))),
            ("inline code", format!("see `{}` here", "y".repeat(300))),
        ] {
            gui.app_mut().state.agent.transcript.clear();
            gui.app_mut()
                .state
                .agent
                .transcript
                .push(crate::agent::Line::Agent(body));
            gui.settle();
            let panel = gui.app().state.agent.shown_rect.expect("the panel");
            let mut widest: f32 = 0.0;
            for clipped in &gui.harness.output().shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    if text.pos.x < panel.left()
                        || text.pos.y < panel.top()
                        || text.pos.y > panel.bottom()
                    {
                        continue;
                    }
                    widest = widest.max(text.pos.x + text.galley.size().x);
                }
            }
            assert!(
                widest <= panel.right() + 1.0,
                "{name} is wider than the panel: {widest:.1} against {:.1}",
                panel.right()
            );
        }
        gui.app_mut().state.agent.stop();
    }

    /// Where a piece of text of the panel was drawn, and how wide it is.
    fn drawn_at(gui: &Gui, needle: &str) -> Option<(f32, f32)> {
        let panel = gui.app().state.agent.shown_rect?;
        for clipped in &gui.harness.output().shapes {
            if let egui::Shape::Text(text) = &clipped.shape
                && text.galley.job.text == needle
                && text.pos.x >= panel.left()
                && text.pos.y >= panel.top()
                && text.pos.y <= panel.bottom()
            {
                return Some((text.pos.x, text.pos.x + text.galley.size().x));
            }
        }
        None
    }

    /// The words a painted line cut in half: a line of words that stops in the middle of one —
    /// the character after it is not a space, and there is more text after it.
    ///
    /// A defect of the table and not of the words: a column narrower than the longest word in it
    /// makes the renderer break that word at an arbitrary character.
    fn words_cut_in_half(gui: &Gui, needle: &str) -> Vec<String> {
        let mut cut: Vec<String> = Vec::new();
        for clipped in &gui.harness.output().shapes {
            let egui::Shape::Text(text) = &clipped.shape else {
                continue;
            };
            let source = text.galley.job.text.as_str();
            if !source.contains(needle) {
                continue;
            }
            let rows = &text.galley.rows;
            let mut cursor = 0usize;
            for (index, row) in rows.iter().enumerate() {
                let written: String = row.glyphs.iter().map(|glyph| glyph.chr).collect();
                if written.is_empty() {
                    continue;
                }
                let Some(at) = source.get(cursor..).and_then(|rest| rest.find(&written)) else {
                    continue;
                };
                let end = cursor + at + written.len();
                cursor = end;
                if index + 1 == rows.len() {
                    break;
                }
                let after = source.get(end..).and_then(|rest| rest.chars().next());
                if after.is_some_and(|chr| !chr.is_whitespace()) {
                    cut.push(word_at(source, end));
                }
            }
        }
        cut
    }

    /// The word a position stands in, for the message a failed check leaves behind.
    fn word_at(text: &str, at: usize) -> String {
        let before = text[..at]
            .rfind(char::is_whitespace)
            .map(|index| index + text[index..].chars().next().map_or(1, char::len_utf8))
            .unwrap_or(0);
        let after = text[at..]
            .find(char::is_whitespace)
            .map_or(text.len(), |index| at + index);
        text[before..after].to_owned()
    }

    /// The vertical lines of the panel between two x positions.
    fn vertical_lines_between(gui: &Gui, from: f32, to: f32) -> usize {
        gui.harness
            .output()
            .shapes
            .iter()
            .filter(|clipped| match &clipped.shape {
                egui::Shape::LineSegment { points, .. } => {
                    (points[0].x - points[1].x).abs() < 0.5
                        && (points[0].y - points[1].y).abs() > 10.0
                        && points[0].x > from
                        && points[0].x < to
                }
                _ => false,
            })
            .count()
    }

    /// The horizontal lines of the panel between two y positions.
    fn horizontal_lines_between(gui: &Gui, from: f32, to: f32) -> usize {
        gui.harness
            .output()
            .shapes
            .iter()
            .filter(|clipped| match &clipped.shape {
                egui::Shape::LineSegment { points, .. } => {
                    (points[0].y - points[1].y).abs() < 0.5
                        && (points[0].x - points[1].x).abs() > 10.0
                        && points[0].y > from
                        && points[0].y < to
                }
                _ => false,
            })
            .count()
    }

    /// What a table in the panel is made of: the words, the horizontal lines and the bands
    /// of its rows, all inside the panel.
    struct TableParts {
        /// The table's own frame: its left and right uprights.
        frame: (f32, f32),
        /// The foot of that frame.
        bottom: f32,
        words: Vec<(f32, f32, f32, f32, String)>,
        /// Every horizontal line of the panel: where it is, and where it runs.
        lines: Vec<(f32, f32, f32)>,
        bands: Vec<(f32, f32, f32, f32)>,
    }

    fn table_parts(gui: &Gui) -> TableParts {
        let panel = gui.app().state.agent.shown_rect.expect("the panel");
        let inside = |x: f32, y: f32| {
            x >= panel.left()
                && x <= panel.left() + panel.width() * 0.9
                && y >= panel.top()
                && y <= panel.bottom()
        };
        let mut frames: Vec<egui::Rect> = Vec::new();
        let mut parts = TableParts {
            frame: (f32::NAN, f32::NAN),
            bottom: f32::NAN,
            words: Vec::new(),
            lines: Vec::new(),
            bands: Vec::new(),
        };
        for clipped in &gui.harness.output().shapes {
            match &clipped.shape {
                egui::Shape::Text(text) => {
                    let y = text.pos.y;
                    let (x0, x1) = (text.pos.x, text.pos.x + text.galley.size().x);
                    if inside(text.pos.x, y) {
                        parts.words.push((
                            y,
                            y + text.galley.size().y,
                            x0,
                            x1,
                            text.galley.job.text.clone(),
                        ));
                    }
                }
                egui::Shape::LineSegment { points, .. } => {
                    let (x0, x1) = (points[0].x.min(points[1].x), points[0].x.max(points[1].x));
                    if (points[0].y - points[1].y).abs() < 0.5
                        && inside(x0, points[0].y)
                        && x1 - x0 > 60.0
                    {
                        parts.lines.push((points[0].y, x0, x1));
                    }
                }
                egui::Shape::Rect(rect) => {
                    // A band of a row is looked for by what it does — a strip where the words
                    // of a row are — rather than by its colour: the theme in hand may paint
                    // `faint_bg_color` see-through, and a band that is not seen is drawn in the
                    // same place. The table's own frame is one strip as tall as the whole
                    // table, a row's band is a row tall.
                    let tall = rect.rect.height() > 8.0 && rect.rect.height() < 70.0;
                    if tall && rect.rect.width() > 60.0 && inside(rect.rect.left(), rect.rect.top())
                    {
                        parts.bands.push((
                            rect.rect.top(),
                            rect.rect.bottom(),
                            rect.rect.left(),
                            rect.rect.right(),
                        ));
                    }
                    // The frame is drawn as one stroked rectangle around the whole table, and
                    // it is told apart by covering every word of it.
                    if rect.stroke.width > 0.0
                        && rect.rect.width() > 200.0
                        && rect.rect.height() > 60.0
                        && inside(rect.rect.left(), rect.rect.top())
                    {
                        frames.push(rect.rect);
                    }
                }
                _ => {}
            }
        }
        // The frame of the table: the stroked rectangle that holds the most of its words.
        // The panel has stroked rectangles of its own (the field below it, for one), and the
        // panel has words of its own too (its tabs), so the frame is chosen by how much of the
        // table it covers.
        let covers = |frame: &egui::Rect| {
            parts
                .words
                .iter()
                .filter(|(y0, y1, x0, x1, _)| {
                    *x0 >= frame.left() - 1.0
                        && *x1 <= frame.right() + 1.0
                        && *y0 >= frame.top() - 1.0
                        && *y1 <= frame.bottom() + 1.0
                })
                .count()
        };
        if let Some(frame) = frames
            .into_iter()
            .filter(|frame| covers(frame) >= 4)
            .max_by_key(|frame| covers(frame))
        {
            parts.frame = (frame.left(), frame.right());
            parts.bottom = frame.bottom();
        }
        parts
    }

    /// The words of a table, told apart from the words of the panel around it by what they say:
    /// the panel has words of its own (its tabs, its buttons).
    fn only_the_tables_words(parts: &mut TableParts) {
        let mine = |word: &str| word == "what" || word == "why" || word.contains("row");
        parts.words.retain(|(_, _, _, _, word)| mine(word));
    }

    /// Whether a y is within the rows of the table, give or take the room around them.
    /// Whether a piece of the panel — a line, a band — belongs to this table.
    ///
    /// A part of the table runs inside the table's own frame; the panel's own lines (a rule
    /// above its foot, the edge of a card) run past it, and one of them crossing the words of
    /// a table is not a defect of the table.
    fn a_part_of_the_table(parts: &TableParts, x0: f32, x1: f32) -> bool {
        let (left, right) = parts.frame;
        x1 - x0 > 60.0 && x0 >= left - 2.0 && x1 <= right + 2.0
    }

    fn within_the_rows(parts: &TableParts, y: f32) -> bool {
        let first = parts
            .words
            .iter()
            .map(|(y, ..)| *y)
            .fold(f32::INFINITY, f32::min);
        let last = parts
            .words
            .iter()
            .map(|(_, y, ..)| *y)
            .fold(f32::NEG_INFINITY, f32::max);
        y > first - 30.0 && y < last + 30.0
    }

    #[test]
    fn a_tables_lines_and_bands_reach_its_frame() {
        // A line that stops at the widest cell leaves a gap at either side of every row, and
        // a band does the same: both run from one side of the table's frame to the other.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let table = "| what | why |\n| --- | --- |\n| first row | a cell with enough words in it to wrap onto two lines and a bit more |\n| second row | two |\n| third row | another cell that wraps as well somewhere here indeed |\n";
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table.to_owned()));
        gui.settle();

        let mut parts = table_parts(&gui);
        only_the_tables_words(&mut parts);
        let (left, right) = parts.frame;
        assert!(
            left.is_finite() && right > left,
            "the table has no frame: {left:?}..{right:?}"
        );
        let (words_left, words_right) = parts.words.iter().fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(l, r), (_, _, x0, x1, _)| (l.min(*x0), r.max(*x1)),
        );
        assert!(
            words_left >= left - 2.0 && words_right <= right + 2.0,
            "the words run {words_left:.1}..{words_right:.1}, and the frame is {left:.1}..{right:.1}"
        );
        let mut lines = 0;
        for (y, x0, x1) in &parts.lines {
            if !a_part_of_the_table(&parts, *x0, *x1) {
                continue;
            }
            lines += 1;
            assert!(
                *x0 <= left + 2.0 && *x1 >= right - 2.0,
                "a line at y {y:.1} runs {x0:.1}..{x1:.1}, and the frame is {left:.1}..{right:.1}"
            );
        }
        assert!(lines >= 2, "the table has {lines} lines of its own");
        // A band of this table is bounded by two of its lines; the band of a button of the
        // panel around it is bounded by nothing, and a button is a hundred points wide.
        let of_the_table: Vec<f32> = parts
            .lines
            .iter()
            .filter(|(_, x0, x1)| *x0 >= left - 2.0 && *x1 <= right + 2.0)
            .map(|(y, ..)| *y)
            .collect();
        let mut bands = 0;
        for (top, bottom, x0, x1) in &parts.bands {
            let bounded = |y: f32| of_the_table.iter().any(|line| (*line - y).abs() < 1.5);
            if !bounded(*top) || !bounded(*bottom) {
                continue;
            }
            bands += 1;
            assert!(
                *x0 <= left + 2.0 && *x1 >= right - 2.0,
                "a band from y {top:.1} to {bottom:.1} runs {x0:.1}..{x1:.1}, and the frame is {left:.1}..{right:.1}"
            );
        }
        assert!(bands >= 1, "the table has no bands of its own");
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn a_band_of_the_last_row_reaches_the_foot_of_the_table() {
        // The frame of a table keeps a margin of its own around the rows, so a band that
        // stopped at the last cell left a strip of bare background between itself and the
        // frame — the shading of the last row is expected to run to the foot of the table.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let table = "| what | why |\n| --- | --- |\n| first row | a cell with enough words in it to wrap onto two lines and a bit more of them for certain |\n| second row | two |\n| third row | another cell long enough that it wraps as well, twice over and then once more |\n";
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table.to_owned()));
        gui.settle();

        let mut parts = table_parts(&gui);
        only_the_tables_words(&mut parts);
        let (left, right) = parts.frame;
        let foot_of_the_table = parts.bottom;
        assert!(
            left.is_finite() && foot_of_the_table.is_finite(),
            "the table has no frame: {left:?}..{right:?}, foot {foot_of_the_table:?}"
        );
        // The bands of this table, told from the bands of the panel around it by running from
        // one upright of the frame to the other.
        let mut bands: Vec<(f32, f32)> = parts
            .bands
            .iter()
            .filter(|(_, _, x0, x1)| (*x0 - left).abs() <= 2.0 && (*x1 - right).abs() <= 2.0)
            .map(|(top, bottom, ..)| (*top, *bottom))
            .collect();
        assert!(!bands.is_empty(), "the table has no bands");
        bands.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap());
        let (top, foot) = bands[bands.len() - 1];
        assert!(
            foot >= foot_of_the_table - 1.0,
            "the band of the last row runs {top:.1}..{foot:.1}, and the table ends at {foot_of_the_table:.1}"
        );
        assert!(
            foot <= foot_of_the_table + 0.5,
            "the band of the last row runs to {foot:.1}, past the table's own foot at {foot_of_the_table:.1}"
        );
    }

    #[test]
    fn a_row_stands_as_far_from_the_line_below_it_as_from_the_line_above() {
        // A cell is taller than its words by the same room at each end, so the line between two
        // rows is as far under the words of one as over the words of the next. A renderer
        // leaves a gap of its own after the last block of a cell, and left in it made the room
        // under the words half again the room above them — the line then sat low in its gap.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let table = "| what | why |\n| --- | --- |\n| first row | a cell with enough words in it to wrap onto two lines and a bit more of them for certain |\n| second row | two |\n| third row | another cell long enough that it wraps as well, twice over and then once more |\n";
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table.to_owned()));
        gui.settle();

        let mut parts = table_parts(&gui);
        only_the_tables_words(&mut parts);
        let (left, right) = parts.frame;
        let mut lines: Vec<f32> = parts
            .lines
            .iter()
            .filter(|(_, x0, x1)| *x0 >= left - 2.0 && *x1 <= right + 2.0)
            .map(|(y, ..)| *y)
            .collect();
        lines.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(lines.len() >= 3, "the table has {} lines", lines.len());

        // The rows of the table: the words of one row share a band of heights, and a row is
        // what stands between two of the lines. The band is what matters, not a word of it —
        // a row may hold a cell of two lines and a cell of two words, and the row is as tall as
        // the tallest of them.
        let mut words: Vec<(f32, f32)> = parts
            .words
            .iter()
            .map(|(top, bottom, ..)| (*top, *bottom))
            .collect();
        words.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut rows: Vec<(f32, f32)> = Vec::new();
        for (top, bottom) in words {
            match rows.last_mut() {
                Some(row) if top < row.1 => {
                    row.0 = row.0.min(top);
                    row.1 = row.1.max(bottom);
                }
                _ => rows.push((top, bottom)),
            }
        }
        assert!(rows.len() >= 4, "the table has {} rows", rows.len());

        let mut checked = 0;
        for (top, bottom) in &rows {
            let above = lines
                .iter()
                .filter(|y| **y <= *top)
                .max_by(|a, b| a.partial_cmp(b).unwrap());
            let below = lines
                .iter()
                .filter(|y| **y >= *bottom)
                .min_by(|a, b| a.partial_cmp(b).unwrap());
            let (Some(above), Some(below)) = (above, below) else {
                continue;
            };
            checked += 1;
            let over = top - above;
            let under = below - bottom;
            assert!(
                (over - under).abs() <= 1.0,
                "a row stands {over:.1} points under a line and {under:.1} points over one"
            );
        }
        assert!(
            checked >= 2,
            "too little of the table was checked: {checked} rows"
        );
    }

    #[test]
    fn the_light_theme_layers_the_window_instead_of_painting_it_white() {
        // White everywhere is not a light theme: the band the menu stands on, the strip the tabs
        // stand on, the panels and the page a person writes on have to read as separate surfaces,
        // or the window is one blank sheet.
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.rs", "fn main() {}\n")],
                Some("a.rs"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.app_mut().state.config.theme = ide_core::Theme::Light;
        gui.settle();
        gui.settle();

        // Every surface painted, by colour: the window, the strips, the panels, the page. A strip is
        // wide and thin, so what counts as a surface is width and area, not height.
        let mut surfaces: Vec<egui::Color32> = Vec::new();
        for clipped in &gui.harness.output().shapes {
            if let egui::Shape::Rect(rect) = &clipped.shape {
                let area = rect.rect.width() * rect.rect.height();
                if rect.fill == egui::Color32::TRANSPARENT
                    || rect.rect.width() < 150.0
                    || area < 8_000.0
                {
                    continue;
                }
                if !surfaces.contains(&rect.fill) {
                    surfaces.push(rect.fill);
                }
            }
        }

        let paper = crate::ui::theme::visuals(ide_core::Theme::Light).extreme_bg_color;
        assert!(
            surfaces.contains(&paper),
            "the page a person writes on was not painted: {surfaces:?}"
        );
        // The band the menu stands on: one of the things that used to be the same white as the page
        // and made the window read as one sheet. The strip the tabs stand on is the colour of the
        // panels by design, so it is not looked for on its own.
        let menu = crate::ui::theme::menu_fill(ide_core::Theme::Light);
        assert!(
            surfaces.contains(&menu),
            "the menu bar was not painted in its own colour {menu:?}: {surfaces:?}"
        );
        // Three surfaces at the least, and the page is the brightest of them, because it is what is
        // read.
        assert!(
            surfaces.len() >= 3,
            "the window is made of {} surfaces: {surfaces:?}",
            surfaces.len()
        );
        let brightest = surfaces
            .iter()
            .copied()
            .max_by(|a, b| luma(*a).partial_cmp(&luma(*b)).expect("a colour"))
            .expect("a surface");
        assert_eq!(
            brightest, paper,
            "the page is not the brightest surface: {surfaces:?}"
        );
        let apart = |a: egui::Color32, b: egui::Color32| {
            let gap = |x: u8, y: u8| (x as f32 - y as f32).abs();
            gap(a.r(), b.r())
                .max(gap(a.g(), b.g()))
                .max(gap(a.b(), b.b()))
        };
        let away = surfaces
            .iter()
            .filter(|colour| apart(**colour, paper) >= 10.0)
            .count();
        assert!(
            away >= 2,
            "only {away} of the surfaces stand clear of the page: {surfaces:?}"
        );
    }

    #[test]
    fn the_words_of_the_person_are_readable_in_both_themes() {
        // A request is a block with words on it, and the two colours must not be the same: drawn
        // in a fixed shade of grey, the block was dark on dark the moment the theme was light.
        // The check is the contrast between the words and the background they are drawn on.
        for theme in [ide_core::Theme::Dark, ide_core::Theme::Light] {
            let Some(mut gui) = with_agent() else {
                println!("the stand-in agent is not built: the check was skipped");
                return;
            };
            gui.app_mut().state.config.theme = theme;
            gui.harness
                .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
            gui.settle();
            gui.harness.get_by_label("Start").click();
            wait(&mut gui, "the agent starting", |gui| {
                gui.app().state.agent.status.starts_with("ready")
            });
            let words = "the words of the person";
            gui.app_mut().state.agent.transcript.clear();
            gui.app_mut()
                .state
                .agent
                .transcript
                .push(crate::agent::Line::You(words.to_owned()));
            gui.settle();

            let panel = gui.app().state.agent.shown_rect.expect("the panel");
            let shapes = &gui.harness.output().shapes;
            // The words, and the last rectangle drawn under them: the block they stand in.
            let mut found = None;
            let mut under = egui::Color32::TRANSPARENT;
            for clipped in shapes {
                match &clipped.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill != egui::Color32::TRANSPARENT
                            && rect.rect.width() > 40.0
                            && panel.contains(rect.rect.min) =>
                    {
                        under = rect.fill;
                    }
                    egui::Shape::Text(text)
                        if text.galley.job.text == words
                            && panel.contains(text.pos)
                            && text.pos.y >= panel.top() =>
                    {
                        let colour = text
                            .galley
                            .job
                            .sections
                            .first()
                            .map(|section| section.format.color)
                            .expect("the words have no colour");
                        found = Some((colour, under));
                    }
                    _ => {}
                }
            }
            let (colour, background) = found.unwrap_or_else(|| {
                panic!("the words of the person were not drawn in {theme:?}");
            });
            // A colour of their own, not the window's ordinary text: picking a request out of a
            // conversation is something done by looking.
            let plain = crate::ui::theme::visuals(theme).strong_text_color();
            assert_ne!(
                colour, plain,
                "in the {theme:?} theme the words of the person are painted like every other word"
            );
            // What the colours really look like: the block's fill is drawn half-transparent over
            // the window, and the words may be drawn over the block in turn.
            let window = crate::ui::theme::visuals(theme).panel_fill;
            let background = over(background, window);
            let colour = over(colour, background);
            let contrast = (luma(colour) - luma(background)).abs();
            assert!(
                contrast >= 60.0,
                "in the {theme:?} theme the words of the person are drawn {colour:?} on \
                 {background:?}: a contrast of {contrast:.0}"
            );
        }
    }

    /// A colour as it appears over another: what a half-transparent fill really looks like.
    fn over(top: egui::Color32, bottom: egui::Color32) -> egui::Color32 {
        let alpha = top.a() as f32 / 255.0;
        let mix = |above: u8, below: u8| {
            (above as f32 * alpha + below as f32 * (1.0 - alpha)).round() as u8
        };
        egui::Color32::from_rgb(
            mix(top.r(), bottom.r()),
            mix(top.g(), bottom.g()),
            mix(top.b(), bottom.b()),
        )
    }

    /// How bright a colour reads, the way an eye weighs the three channels.
    fn luma(colour: egui::Color32) -> f32 {
        0.299 * colour.r() as f32 + 0.587 * colour.g() as f32 + 0.114 * colour.b() as f32
    }

    #[test]
    fn the_conversations_of_the_project_can_be_listed_and_chosen() {
        // A panel that can only go forward leaves an earlier conversation out of reach. The button
        // asks the agent which ones it keeps, the list shows them, and a choice reopens that
        // conversation: its history arrives through the same replay a restored window gets.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".andy-ide")).unwrap();
        std::fs::write(
            project.path().join(".andy-ide").join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();

        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // Nothing is asked for until the button is pressed.
        assert!(
            !painted_text(&gui, "renaming a symbol across crates"),
            "the list of conversations was on screen before it was asked for"
        );
        gui.harness.get_by_label("Sessions").click();
        gui.settle();
        assert!(
            gui.app().state.agent.sessions_open,
            "the button did not open the list (running: {})",
            gui.app().state.agent.running()
        );
        show_the_whole_list(&mut gui);
        wait(&mut gui, "the conversations to arrive", |gui| {
            painted_text(gui, "renaming a symbol across crates")
        });
        // The conversations of other places are here as well: the list is not asked for by
        // directory (Hermes filters by `cwd` when one is named, which hides every conversation had
        // on another surface — the stand-in answers an empty page to a filtered question, so this
        // assertion is the one that caught it).
        assert!(
            gui.app()
                .state
                .agent
                .sessions
                .iter()
                .any(|session| session.cwd.as_deref() == Some("/home/agent/another-project")),
            "the list came back without the conversations that live elsewhere"
        );
        // The conversation in front is there too, though the stand-in did not name it: Hermes
        // lists a conversation only once it has history (acp_adapter/session.py skips the ones
        // with none), and the one just opened has none.
        assert!(
            painted_text(&gui, "this conversation"),
            "the conversation in front is missing from the list"
        );

        // And a choice moves the panel to that conversation: the stand-in answers a load with its
        // own history, the way Hermes replays a kept conversation.
        // The list is anchored to the button and the panel around it is still settling: a click
        // aimed at a rectangle from a frame that has moved lands on whatever is there now.
        for _ in 0..3 {
            gui.settle();
        }
        gui.harness
            .get_by_label("renaming a symbol across crates")
            .click();
        wait(&mut gui, "the conversation to come back", |gui| {
            painted_text(gui, "Because air scatters blue light.")
        });
        assert_eq!(
            gui.app().state.agent.session.as_deref(),
            Some("kept-7"),
            "the panel is not on the conversation that was chosen"
        );
    }

    #[test]
    fn a_figure_sent_after_a_session_is_loaded_is_shown() {
        // Hermes sends a `usage_update` right after a session is answered
        // (`acp_adapter/server.py::_session_response_fields` schedules it), and it can arrive
        // before the panel has anything else to show. A figure that arrives that way is shown.
        let Some(mut gui) = with_agent_env(&[("ACP_TEST_USAGE", "1000:8000")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        wait(&mut gui, "the figure the agent sent", |gui| {
            painted_text(gui, "ctx 12% of 8000")
        });
    }

    #[test]
    fn a_conversation_begun_here_survives_a_move_to_another() {
        // Moving between conversations used to put the agent down and take it up again, and an agent
        // holds the conversations it is serving: a conversation begun a moment ago, not yet written
        // down, went with the process and was missing from the agent's own list for good. Now the
        // move asks the agent that is up, so nothing is lost and the agent is not restarted.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        assert_eq!(
            gui.app().state.agent.connects(),
            1,
            "one agent was brought up"
        );

        gui.harness.get_by_label("New session").click();
        gui.settle();
        wait(&mut gui, "the fresh conversation", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        assert_eq!(
            gui.app().state.agent.connects(),
            1,
            "a fresh conversation put the agent down and took it up again"
        );
        let fresh = gui.app().state.agent.session.clone().expect("a session");

        // Something said in it: an agent lists a conversation only once it has history, so a fresh
        // one is not in its list until a turn has run.
        gui.app_mut().state.agent.input = "say something".to_owned();
        gui.app_mut().state.agent.send();
        wait(&mut gui, "the answer to the first question", |gui| {
            !gui.app().state.agent.busy
        });

        gui.harness.get_by_label("Sessions").click();
        wait(&mut gui, "the list of conversations", |gui| {
            gui.app()
                .state
                .agent
                .sessions
                .iter()
                .any(|session| session.id == fresh)
        });
        assert!(
            gui.app().state.agent.sessions.iter().any(|session| session
                .title
                .as_deref()
                .is_some_and(|title| title.contains("begun in this window"))),
            "the conversation begun here was not in the agent's list: {:?}",
            gui.app().state.agent.sessions
        );

        show_the_whole_list(&mut gui);
        // Off to another conversation, and back to the list.
        gui.harness
            .get_by_label_contains("renaming a symbol across crates")
            .click();
        wait(&mut gui, "the other conversation", |gui| {
            gui.app().state.agent.session.as_deref() != Some(fresh.as_str())
                && gui.app().state.agent.status.starts_with("ready")
        });
        assert_eq!(
            gui.app().state.agent.connects(),
            1,
            "the move to another conversation restarted the agent"
        );
        gui.harness.get_by_label("Sessions").click();
        wait(&mut gui, "the list again", |gui| {
            gui.app()
                .state
                .agent
                .sessions
                .iter()
                .any(|session| session.id == fresh)
        });
        assert!(
            gui.app().state.agent.sessions.iter().any(|session| session
                .title
                .as_deref()
                .is_some_and(|title| title.contains("begun in this window"))),
            "the conversation begun here was gone after the move: {:?}",
            gui.app().state.agent.sessions
        );
    }

    #[test]
    fn the_conversation_the_project_kept_is_opened_whatever_the_record_holds() {
        // The list is the project's own set, and that must never decide what a launch opens: the
        // conversation kept in `.andy-ide/agent-session.json` is what the project was doing last
        // time, and a record that does not name it — an empty one, one written by an older build,
        // one where a person moved elsewhere — cannot be allowed to hide it.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.join(".andy-ide")).unwrap();
        std::fs::write(
            root.join(".andy-ide").join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        // The agent that was on duty, the conversation it kept, and a record that names something
        // else entirely.
        let workspace = ide_core::Workspace::open(&root).unwrap();
        let mut state = workspace.read_state();
        state.agent = Some("stand-in".to_owned());
        state.session_ids = Some(vec!["a-conversation-of-another-day".to_owned()]);
        workspace.write_state(&state).unwrap();
        std::fs::write(
            root.join(".andy-ide").join("agent-session.json"),
            "{\"sessions\": {\"stand-in\": \"kept-7\"}}\n",
        )
        .unwrap();

        let mut gui = Gui {
            harness: window(&root, config.path(), &[("a.txt", "one\n")], Some("a.txt")),
            _project: project,
            _config: None,
        };
        // Nothing is pressed: a project that names its agent opens it, and the conversation it kept
        // comes back with it.
        wait(&mut gui, "the kept conversation coming back", |gui| {
            gui.app().state.agent.session.as_deref() == Some("kept-7")
                && gui.app().state.agent.status.starts_with("ready")
        });
        assert!(
            gui.app().state.agent.status.contains("resumed"),
            "the conversation was not taken up but begun again: {}",
            gui.app().state.agent.status
        );
        // And it is the project's from then on: the record holds it beside what it already said,
        // so the list offers it without being asked for the whole of the agent's answer.
        gui.app_mut().state.save_workspace(None, 100.0, true);
        let written = ide_core::Workspace::open(&root).unwrap().read_state();
        let kept = written.session_ids.unwrap_or_default();
        assert!(
            kept.iter().any(|id| id == "kept-7"),
            "the conversation the project kept is not in its record: {kept:?}"
        );
        assert!(
            kept.iter().any(|id| id == "a-conversation-of-another-day"),
            "the record was thrown away instead of added to: {kept:?}"
        );
    }

    #[test]
    fn the_sessions_list_offers_only_the_conversations_of_this_project() {
        // The agent lists every editor conversation it serves — its store knows no projects — so a
        // list drawn straight from that answer offered the conversations of every project at once.
        // Which of them are here is the project's own record, kept beside the names and figures.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.join(".andy-ide")).unwrap();
        std::fs::write(
            root.join(".andy-ide").join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        // One conversation written down for this project, and the agent's answer holding more.
        let workspace = ide_core::Workspace::open(&root).unwrap();
        let mut state = workspace.read_state();
        state.session_ids = Some(vec!["kept-7".to_owned()]);
        workspace.write_state(&state).unwrap();

        // The agent is made to say this conversation lives elsewhere: written down, it is still
        // this project's, and a conversation nobody here opened stays out.
        std::fs::write(
            root.join(".andy-ide").join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n\n\
                 [agent.env]\nACP_TEST_SESSIONS_ELSEWHERE = \"kept-7\"\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();

        let mut gui = Gui {
            harness: window(&root, config.path(), &[("a.txt", "one\n")], Some("a.txt")),
            _project: project,
            _config: None,
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.harness.get_by_label("Sessions").click();
        wait(
            &mut gui,
            "the conversation of this project to arrive",
            |gui| painted_text(gui, "renaming a symbol across crates"),
        );
        for _ in 0..3 {
            gui.settle();
        }

        assert!(
            !painted_text(&gui, "why the sky is blue"),
            "a conversation of another project is offered in this one"
        );
    }

    #[test]
    fn an_answer_is_laid_out_with_room_for_the_scrollbar_it_may_need() {
        // The words used to be laid out to the very last point of the viewport, and the vertical
        // scrollbar takes its width from that same edge: the conversation then had a horizontal bar a
        // few words wide on every long answer, which is a bar nobody can use. The words stop short of
        // the edge by the bar's own width, and the bar that is left belongs to whatever is genuinely
        // wider than the panel.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // A paragraph long enough to be laid out over and over, and none of it wider than a word.
        gui.app_mut().state.agent.input = "long".to_owned();
        gui.app_mut().state.agent.send();
        wait(&mut gui, "the answer", |gui| !gui.app().state.agent.busy);
        for _ in 0..4 {
            gui.settle();
        }
        let (content, window) = gui.app().state.agent.transcript_extent;
        assert!(
            content.x <= window.x,
            "the answer is wider than the conversation it was laid out in: \
             content {content:?} against window {window:?}"
        );
        assert!(
            window.x - content.x >= 8.0,
            "the words were laid out to the last point of the window, and the scrollbar that \
             may stand there has no room of its own: content {content:?} against window {window:?}"
        );
    }

    #[test]
    fn the_whole_of_the_agents_list_is_a_row_away_and_a_visit_binds_a_conversation() {
        // The list is the project's own set, and nothing else: the agent serves every conversation
        // of every project, including the ones had in this directory that nobody opens again — a
        // list drawn from it was the list of everything. The way out is a row, and what a person
        // opens from it stays with the project afterwards.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let root = gui._project.path().canonicalize().unwrap();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.harness.get_by_label("Sessions").click();
        wait(&mut gui, "the agent's answer", |gui| {
            !gui.app().state.agent.sessions_loading && !gui.app().state.agent.sessions.is_empty()
        });
        for _ in 0..3 {
            gui.settle();
        }
        // Nothing had here is offered on the strength of the agent's own word.
        assert!(
            !painted_text(&gui, "renaming a symbol across crates"),
            "a conversation nobody opened here was offered as this project's"
        );

        // The whole of the agent's answer is a row away.
        gui.harness
            .get_by_label_contains("all of the agent's conversations")
            .click();
        wait(&mut gui, "the whole list", |gui| {
            painted_text(gui, "renaming a symbol across crates")
        });
        for _ in 0..3 {
            gui.settle();
        }
        // And a visit to one of them binds it to the project for good.
        gui.harness
            .get_by_label("renaming a symbol across crates")
            .click();
        wait(&mut gui, "the conversation being taken up", |gui| {
            gui.app().state.agent.session.as_deref() == Some("kept-7")
        });
        gui.app_mut().state.save_workspace(None, 100.0, true);
        let written = ide_core::Workspace::open(&root).unwrap().read_state();
        let kept = written.session_ids.unwrap_or_default();
        assert!(
            kept.iter().any(|id| id == "kept-7"),
            "the conversation visited was not written down with the project: {kept:?}"
        );
        assert!(
            !kept.iter().any(|id| id == "kept-42"),
            "a conversation nobody visited was written down as this project's: {kept:?}"
        );
        // Opened again, the list is the project's own: the conversation just visited is there, the
        // one next to it in the agent's answer is not.
        gui.harness.get_by_label("Sessions").click();
        wait(&mut gui, "the project's own list", |gui| {
            painted_text(gui, "renaming a symbol across crates")
        });
        assert!(
            !painted_text(&gui, "why the sky is blue"),
            "the list came back as the whole of the agent's answer"
        );
    }

    #[test]
    fn a_conversation_opened_here_is_written_down_with_the_project() {
        // Every conversation the panel opens here is the project's, whatever the agent says about
        // it later: the record is written as the conversation is named, not at exit.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let root = gui._project.path().canonicalize().unwrap();
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let opened = gui
            .app()
            .state
            .agent
            .session
            .clone()
            .expect("the agent named no conversation");
        gui.app_mut().state.save_workspace(None, 100.0, true);
        let written = ide_core::Workspace::open(&root).unwrap().read_state();
        let kept = written.session_ids.unwrap_or_default();
        assert!(
            kept.iter().any(|id| id == &opened),
            "the conversation in front ({opened}) is not in the project's record: {kept:?}"
        );
    }

    #[test]
    fn the_conversation_in_front_can_be_renamed_too() {
        // The row for the conversation in front used to be labelled "this conversation" whatever the
        // person called it: a rename looked like nothing had happened, and it looked that way after
        // the next launch too, because the label was hard-coded and the name was never read back
        // from the project. The name is kept either way — this is about showing it.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".andy-ide")).unwrap();
        std::fs::write(
            project.path().join(".andy-ide").join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();

        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: tempfile::tempdir().unwrap(),
            _config: None,
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.harness.get_by_label("Sessions").click();
        wait(&mut gui, "the conversations to arrive", |gui| {
            painted_text(gui, "this conversation")
        });
        for _ in 0..3 {
            gui.settle();
        }

        // The first row is the conversation in front. A frame is given to it after the click: the
        // field that appears needs its frame to take the keyboard before anything is typed.
        gui.harness
            .get_all_by_label("rename")
            .next()
            .expect("a rename button")
            .click();
        gui.settle();
        gui.harness
            .event(egui::Event::Text("tables in the panel".to_owned()));
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        assert!(
            painted_text(&gui, "tables in the panel"),
            "the conversation in front kept its stand-in label after the rename"
        );
        // And it is written down where the next launch looks for it.
        gui.app_mut().state.save_workspace(None, 100.0, true);
        let written = ide_core::Workspace::open(&project.path().canonicalize().unwrap())
            .unwrap()
            .read_state();
        assert!(
            written
                .session_names
                .values()
                .any(|name| name == "tables in the panel"),
            "the name was not kept with the project: {:?}",
            written.session_names
        );
    }

    #[test]
    fn the_names_in_the_list_do_not_slide_when_the_pointer_moves() {
        // The rows were measured by `ui.available_width()` inside the scroll area, which fed the
        // area its own width back: every frame the rows grew a little, the content grew with them,
        // and the names slid off to the right as soon as the pointer made the panel redraw.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.harness.get_by_label("Sessions").click();
        show_the_whole_list(&mut gui);
        wait(&mut gui, "the conversations to arrive", |gui| {
            painted_text(gui, "renaming a symbol across crates")
        });
        for _ in 0..3 {
            gui.settle();
        }

        let before = gui
            .harness
            .query_by_label_contains("renaming a symbol across crates")
            .expect("the row of a conversation")
            .rect();
        // The pointer is moved about, as a person would: every frame of it repaints the panel.
        for pos in [
            egui::pos2(120.0, 200.0),
            egui::pos2(360.0, 320.0),
            egui::pos2(220.0, 430.0),
            egui::pos2(480.0, 260.0),
        ] {
            gui.harness.event(egui::Event::PointerMoved(pos));
            gui.settle();
        }
        let after = gui
            .harness
            .query_by_label_contains("renaming a symbol across crates")
            .expect("the row of a conversation")
            .rect();
        assert!(
            (before.min.x - after.min.x).abs() < 1.0
                && (before.width() - after.width()).abs() < 1.0,
            "the row moved while the pointer did: {before:?} became {after:?}"
        );
    }

    #[test]
    fn a_conversation_can_be_renamed_and_the_name_is_shown() {
        // The agent names a conversation after the first thing said in it — often not what it
        // turned out to be about — and ACP has no way to rename one. The name a person gives is
        // kept with the project, and the list shows it instead of the agent's.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent coming up", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.harness.get_by_label("Sessions").click();
        show_the_whole_list(&mut gui);
        wait(&mut gui, "the conversations to arrive", |gui| {
            painted_text(gui, "renaming a symbol across crates")
        });
        // The window settles before a click on a floating list: the panel around the anchor is
        // still moving, and a click aimed at a frame that has passed lands elsewhere.
        for _ in 0..3 {
            gui.settle();
        }

        // The first row is the conversation in front; renaming it takes the keyboard at once.
        gui.harness
            .get_all_by_label("rename")
            .next()
            .expect("a rename button")
            .click();
        gui.settle();
        gui.harness
            .event(egui::Event::Text("tables in the panel".to_owned()));
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        wait(&mut gui, "the new name to be shown", |gui| {
            gui.app()
                .state
                .agent
                .session_names
                .values()
                .any(|name| name == "tables in the panel")
        });
        let session = gui
            .app()
            .state
            .agent
            .session
            .clone()
            .expect("the conversation in front");
        assert_eq!(
            gui.app()
                .state
                .agent
                .session_names
                .get(&session)
                .map(String::as_str),
            Some("tables in the panel"),
            "the name was not kept for the conversation it was given to"
        );
    }

    #[test]
    fn the_context_figure_of_a_conversation_comes_back_when_it_is_opened() {
        // An agent names the size of its window only after the first exchange of a restored
        // conversation — Hermes' `_build_usage_update` returns nothing while its compressor has no
        // context length — so the panel used to read "ctx —" until something was asked. The figure
        // of each conversation is kept with the project and shown when that conversation comes
        // back: moving between conversations is exactly when a person wants to see it.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".andy-ide")).unwrap();
        std::fs::write(
            project.path().join(".andy-ide").join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        // The conversation the project kept, and the figure the agent sent for it last time.
        std::fs::write(
            project.path().join(".andy-ide").join("agent-session.json"),
            "{\"agent\": \"stand-in\", \"session\": \"kept-42\"}\n",
        )
        .unwrap();
        let workspace = ide_core::Workspace::open(&project.path().canonicalize().unwrap()).unwrap();
        workspace
            .write_state(&ide_core::WorkspaceState {
                tabs: Vec::new(),
                active: None,
                layout: None,
                hidden: None,
                agent: Some("stand-in".to_owned()),
                carets: Default::default(),
                view: Default::default(),
                contexts: [(
                    "kept-42".to_owned(),
                    ide_core::ContextSpan {
                        used: 12_345,
                        window: Some(200_000),
                    },
                )]
                .into_iter()
                .collect(),
                session_names: Default::default(),
                session_ids: None,
                git_repositories: Default::default(),
                company: Default::default(),
            })
            .unwrap();

        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("notes.rs", "let a = 1;\n")],
                Some("notes.rs"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        wait(&mut gui, "the conversation to be picked up", |gui| {
            gui.app().state.agent.session.as_deref() == Some("kept-42")
        });
        // Six per cent of two hundred thousand, as the figure says.
        assert!(
            painted_text(&gui, "ctx 6% of 200k"),
            "the figure of the conversation did not come back (the panel says {:?})",
            painted_text(&gui, "ctx —")
        );
    }

    #[test]
    fn a_mark_in_the_transcript_is_a_glyph_the_font_of_the_window_has() {
        // `↳` came out as an empty box: the fonts egui brings do not have it, and neither do they
        // have the arrows an editor wants. The window puts DejaVu Sans behind its own fonts, and
        // the signs are checked against the fonts the window really uses — the ones in its
        // context, not a page of Unicode and not a fresh default.
        let mut gui = Gui::new(&[("notes.rs", "let a = 1;\n")], Some("notes.rs"));
        gui.settle();
        // The font the transcript is written in: the proportional family at the body size. The
        // check goes through the window's own context, and `Fonts::has_glyphs` answers for the
        // font it is given by name — asking it about `TextStyle::Monospace` says no to every
        // character, `A` included, so only the family this panel is drawn with can be judged here.
        let font = egui::FontId::new(
            egui::TextStyle::Body.resolve(&egui::Style::default()).size,
            egui::FontFamily::Proportional,
        );
        for mark in ["↳", "↑", "↓", "←", "→", "×"] {
            let drawn = gui
                .harness
                .ctx
                .fonts_mut(|fonts| fonts.has_glyphs(&font, mark));
            assert!(
                drawn,
                "the mark {mark:?} is not drawn by the fonts of the window"
            );
        }
    }

    #[test]
    fn the_answer_of_the_agent_is_brighter_than_the_plain_text_of_the_dark_theme() {
        // The dark theme writes ordinary text in `#8C8C8C` on a `#1B1B1B` panel, which reads as
        // faint for the thing a person is here to read; the answer is drawn a step brighter.
        // Headings keep the theme's own strong colour, so the answer sits between plain text and a
        // heading and never above one, and the light theme is left exactly as the theme has it.
        //
        // The colour checked is the one really painted: a markdown paragraph lays its glyphs with
        // `Color32::PLACEHOLDER` sections, and a placeholder becomes the fallback colour of the
        // text shape (`epaint/tessellator.rs`), which is the text colour of the ui.
        for theme in [ide_core::Theme::Dark, ide_core::Theme::Light] {
            let mut gui = Gui::new(&[("notes.rs", "let a = 1;\n")], Some("notes.rs"));
            gui.app_mut().state.config.theme = theme;
            // Alt+0 is the page the agent is on: without it the panel has no rectangle on screen.
            gui.harness
                .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
            gui.settle();
            let answer = "the words of the answer of the agent";
            gui.app_mut().state.agent.transcript.clear();
            gui.app_mut()
                .state
                .agent
                .transcript
                .push(crate::agent::Line::Agent(answer.to_owned()));
            gui.settle();

            let panel = gui.app().state.agent.shown_rect.expect("the panel");
            let mut painted = None;
            for clipped in &gui.harness.output().shapes {
                if let egui::Shape::Text(text) = &clipped.shape
                    && text.galley.job.text == answer
                    && panel.contains(text.pos)
                {
                    painted = Some(text.fallback_color);
                }
            }
            let painted = painted
                .unwrap_or_else(|| panic!("the answer was not drawn in the {theme:?} theme"));

            let (plain, strong, fill) = match theme {
                ide_core::Theme::Dark => {
                    let visuals = egui::Visuals::dark();
                    (
                        visuals.text_color(),
                        visuals.strong_text_color(),
                        visuals.panel_fill,
                    )
                }
                ide_core::Theme::Light => {
                    let visuals = egui::Visuals::light();
                    (
                        visuals.text_color(),
                        visuals.strong_text_color(),
                        visuals.panel_fill,
                    )
                }
            };
            let luma = |colour: egui::Color32| {
                0.299 * colour.r() as f32 + 0.587 * colour.g() as f32 + 0.114 * colour.b() as f32
            };
            let step = luma(painted) - luma(plain);
            match theme {
                ide_core::Theme::Dark => {
                    assert!(
                        step > 20.0,
                        "the answer is painted {step:.0} brighter than plain text: too little to \
                         notice ({painted:?} against {plain:?})"
                    );
                    // A heading in this theme is the brightest thing there is, and the answer may
                    // not take its place. (In the light theme a heading is the *darkest* one, so
                    // this is a question of the dark theme alone — and there the theme is left as
                    // it is, which the check below says.)
                    assert!(
                        luma(painted) < luma(strong),
                        "the answer is painted {painted:?}, at or above a heading ({strong:?}): the \
                         block loses its shape"
                    );
                }
                ide_core::Theme::Light => assert_eq!(
                    painted, plain,
                    "the light theme has the answer painted in a colour of its own"
                ),
            }
            assert!(
                (luma(painted) - luma(fill)).abs() >= 60.0,
                "the answer is painted {painted:?} on {fill:?}, less than 60 apart"
            );
        }
    }

    #[test]
    fn the_emoji_of_the_service_answers_have_a_font_of_the_window_behind_them() {
        /// The first character of the heading of the context report: the one that was a box.
        const BRAIN: char = '\u{1F9E0}';
        // The agent writes `🧠 Context Window` for its context report and marks its status lines
        // with `🟠🟢🟡`. The NotoEmoji egui brings is older than those characters, DejaVu Sans has
        // no emoji at all, and a character that no font of the window has is drawn as an empty box
        // — which is what the brain of that heading was. OpenMoji Black goes behind both.
        //
        // The question asked here is the map of characters, not `has_glyphs`. `has_glyphs` answers
        // by comparing the face that owns a character with the face that carries the replacement
        // box `◻` (`epaint/text/font.rs`, false negative noted in its own comment) — and in this
        // window that face is NotoEmoji, which owns `✅`, `🔍`, `📊`, `⌛`, `🔒`, `🚀` and `⚠` as
        // well: they are drawn, and `has_glyphs` still says no to them.
        //
        // The family asked is the one this panel is drawn with: a `FontId` is answered for the
        // family it names, and the monospace one answers no to every character.
        let mut gui = Gui::new(&[("notes.rs", "let a = 1;\n")], Some("notes.rs"));
        gui.settle();
        let family = egui::FontFamily::Proportional;
        let emoji = [
            "\u{1F9E0}",
            "\u{1F7E0}",
            "\u{1F7E2}",
            "\u{1F7E1}",
            "\u{2705}",
            "\u{274C}",
            "\u{1F50D}",
            "\u{1F4CA}",
            "\u{26A0}",
            "\u{23F3}",
            "\u{1F512}",
            "\u{1F680}",
            "\u{1F3D7}",
            "\u{1F9EE}",
        ];
        for one in emoji {
            let character = one.chars().next().expect("one character");
            let fonts = gui.harness.ctx.fonts_mut(|fonts| {
                fonts
                    .characters(&family)
                    .get(&character)
                    .cloned()
                    .unwrap_or_default()
            });
            assert!(
                !fonts.is_empty(),
                "no font of the window has {one:?}: it is drawn as an empty box"
            );
        }

        // And the brain of that heading comes from the font added for the emoji, not from a
        // backward step of some other one.
        let brain = gui.harness.ctx.fonts_mut(|fonts| {
            fonts
                .characters(&family)
                .get(&BRAIN)
                .cloned()
                .unwrap_or_default()
        });
        assert!(
            brain.iter().any(|name| name == "openmoji-black"),
            "the brain is not drawn by the font added for the emoji: {brain:?}"
        );
    }

    #[test]
    fn an_agent_that_was_on_duty_comes_back_with_another_panel_in_front() {
        // A window draws no panel that is not on screen, and a project that remembers the agent
        // which was on duty opens its connection at start. That connection used to sit
        // unanswered, because the only place the replies were read was the panel itself.
        let Some(agent) = stand_in() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        let project = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".andy-ide")).unwrap();
        std::fs::write(
            project.path().join(".andy-ide").join("agents.toml"),
            format!(
                "[[agent]]\nname = \"stand-in\"\ncommand = {:?}\nargs = []\n",
                agent.to_string_lossy()
            ),
        )
        .unwrap();
        // The agent that was on duty when the window closed.
        let workspace = ide_core::Workspace::open(&project.path().canonicalize().unwrap()).unwrap();
        workspace
            .write_state(&ide_core::WorkspaceState {
                tabs: vec![std::path::PathBuf::from("a.txt")],
                active: Some(0),
                layout: None,
                hidden: None,
                agent: Some("stand-in".to_owned()),
                carets: Default::default(),
                view: Default::default(),
                contexts: Default::default(),
                session_names: Default::default(),
                session_ids: None,
                git_repositories: Default::default(),
                company: Default::default(),
            })
            .unwrap();

        // The window opens with the editor in front: the panel of the agent is not drawn.
        let mut gui = Gui {
            harness: window(
                project.path(),
                config.path(),
                &[("a.txt", "one\n")],
                Some("a.txt"),
            ),
            _project: project,
            _config: Some(config),
        };
        gui.settle();
        assert!(
            gui.app().state.agent.shown_rect.is_none(),
            "the panel of the agent was on screen after all"
        );
        wait(&mut gui, "the agent coming back on duty", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
    }

    #[test]
    fn a_tables_lines_keep_their_distance_from_the_words() {
        // A line between two rows is drawn halfway across the gap the table leaves between
        // them, and that gap is three points: a point and a half from the words of the row
        // above and the row below, close enough to read as a stroke through the text rather
        // than a boundary between two rows. Each cell therefore keeps room of its own at both
        // ends, and the line stands clear of every word it passes.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let table = "| what | why |\n| --- | --- |\n| first row | a cell with enough words in it to wrap onto two lines and a bit more of them for certain |\n| second row | two |\n| third row | another cell long enough that it wraps as well, twice over and then once more |\n";
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table.to_owned()));
        gui.settle();

        let mut parts = table_parts(&gui);
        let mine = |word: &str| word == "what" || word == "why" || word.contains("row");
        parts.words.retain(|(_, _, _, _, word)| mine(word));
        let (frame_left, frame_right) = parts.frame;
        // The lines of this table, told apart from the lines of the panel around it by running
        // from one upright of the table's frame to the other.
        let lines: Vec<f32> = parts
            .lines
            .iter()
            .filter(|(_, left, right)| {
                (*left - frame_left).abs() <= 2.0 && (*right - frame_right).abs() <= 2.0
            })
            .map(|(y, _, _)| *y)
            .collect();
        assert!(
            parts.words.len() >= 6 && lines.len() >= 3,
            "the table is not drawn: {} pieces of text, {} lines",
            parts.words.len(),
            lines.len()
        );

        // How close any line of the table comes to any word of it.
        let mut closest = f32::INFINITY;
        for line in &lines {
            for (top, bottom, ..) in &parts.words {
                if *bottom <= *line {
                    closest = closest.min(line - bottom);
                } else if *top >= *line {
                    closest = closest.min(top - line);
                }
            }
        }
        assert!(
            closest >= 3.0,
            "a line of the table stands {closest:.1} points from the words beside it"
        );
    }

    #[test]
    fn a_tables_lines_and_bands_do_not_cross_its_words() {
        // The line under a row and the edge of a band belong in the empty room between two
        // rows. Counted from `item_spacing`, the line landed inside the words of the next row
        // (y 616 while that row began at y 615) and the bands of the grid came from the row
        // heights of the frame before. Both are placed from what the cells took now, and
        // neither may touch a word.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let table = "| what | why |\n| --- | --- |\n| first row | a cell with enough words in it to wrap onto two lines and a bit more of them for certain |\n| second row | two |\n| third row | another cell long enough that it wraps as well, twice over and then once more |\n";
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table.to_owned()));
        gui.settle();

        // The words of this table, told apart from the words of the panel around it by what
        // they say: a band is looked for where these words are, and nowhere else — the panel
        // has bands of its own (its tabs, its buttons).
        let mut parts = table_parts(&gui);
        let mine = |word: &str| word == "what" || word == "why" || word.contains("row");
        parts.words.retain(|(_, _, _, _, word)| mine(word));
        // A band of this table runs from one side of its frame to the other — which is what
        // tells it apart from the bands of the panel around it (a tab, a button).
        let (frame_left, frame_right) = parts.frame;
        parts.bands.retain(|(_, _, left, right)| {
            (*left - frame_left).abs() <= 2.0 && (*right - frame_right).abs() <= 2.0
        });
        assert!(
            parts.words.len() >= 6,
            "the table is not drawn: {} pieces of text",
            parts.words.len()
        );
        assert!(
            parts
                .lines
                .iter()
                .filter(|(y, ..)| within_the_rows(&parts, *y))
                .count()
                >= 3,
            "the table has no lines"
        );
        assert!(!parts.bands.is_empty(), "the table has no bands");
        // No allowance: a line one point inside a word is a line drawn across it, which is
        // exactly what counting the gap from `item_spacing` produced.
        let crossing = |y: f32| {
            parts
                .words
                .iter()
                .any(|(top, bottom, _, _, _)| y > *top && y < *bottom)
        };
        for (y, x0, x1) in &parts.lines {
            if a_part_of_the_table(&parts, *x0, *x1) {
                assert!(
                    !crossing(*y),
                    "a line at {y:.1} is drawn across the words of a row"
                );
            }
        }
        for (top, bottom, _, _) in &parts.bands {
            assert!(
                !crossing(*top) && !crossing(*bottom),
                "a band runs from {top:.1} to {bottom:.1}, across the words of a row"
            );
            assert!(
                parts.lines.iter().any(|(y, ..)| (*y - top).abs() < 1.5),
                "the band starting at {top:.1} is not bounded by a line"
            );
        }
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn a_table_takes_only_the_room_its_words_need() {
        // A cell of a table takes the room its words need, not the whole column it could
        // have: a heading drawn across its whole column is what makes a column of two short
        // words as wide as the widest column of the table. The row still lines up under the
        // heading, and the columns stay apart.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let table = "| what | why | how |\n| --- | --- | --- |\n| first cell | second cell | third cell |\n";
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(table.to_owned()));
        gui.settle();

        let panel = gui.app().state.agent.shown_rect.expect("the panel");
        let heading = drawn_at(&gui, "what").expect("the heading is not drawn");
        let first = drawn_at(&gui, "first cell").expect("the first column is not drawn");
        let second = drawn_at(&gui, "second cell").expect("the second column is not drawn");
        let third = drawn_at(&gui, "third cell").expect("the third column is not drawn");
        assert!(
            (first.0 - heading.0).abs() < 8.0,
            "the row does not line up under the heading: {:.1} against {:.1}",
            first.0,
            heading.0
        );
        assert!(
            second.0 >= first.1,
            "the second column starts inside the first: {:.1} against {:.1}",
            second.0,
            first.1
        );
        assert!(
            third.1 < panel.left() + panel.width() * 0.4,
            "a table of three short cells takes {:.0} of the panel's {:.0} points",
            third.1 - panel.left(),
            panel.width()
        );

        // And the columns are drawn apart, not only laid out apart.
        assert!(
            vertical_lines_between(&gui, first.1, second.0) >= 1,
            "no line between the first column and the second"
        );
        assert!(
            vertical_lines_between(&gui, second.1, third.0) >= 1,
            "no line between the second column and the third"
        );
        assert!(
            horizontal_lines_between(&gui, heading.0.max(first.0), heading.0 + 30.0) >= 1
                || horizontal_lines_between(&gui, heading.0, heading.0 + 60.0) >= 1,
            "no line between the heading and the row"
        );
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn two_tables_in_one_answer_do_not_share_a_grid_id() {
        // An answer may carry more than one table, and each is a grid of its own: one id for
        // both is what egui answers with "Second use of GRID ID …" over the block, and the
        // rows of one table shuffle into the other.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let answer = "| what | why |\n| --- | --- |\n| first table | one |\n\n| how | when |\n| --- | --- |\n| second table | two |\n";
        gui.app_mut().state.agent.transcript.clear();
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(crate::agent::Line::Agent(answer.to_owned()));
        gui.settle();

        assert!(
            warnings_of(&gui).is_empty(),
            "egui is warning about the tables: {:?}",
            warnings_of(&gui)
        );
        let drawn = |needle: &str| {
            gui.harness.output().shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text)
                    if text.galley.job.text.contains(needle))
            })
        };
        assert!(drawn("first table"), "the first table is not drawn");
        assert!(drawn("second table"), "the second table is not drawn");
        gui.app_mut().state.agent.stop();
    }

    #[test]
    fn two_answers_with_a_table_do_not_share_a_grid_id() {
        // An answer's Markdown is drawn by a renderer that puts a Grid under the panel's
        // ui, and every answer in a conversation shares that ui: two answers carrying a
        // table landed on one Grid id, and egui answered "Second use of GRID ID …" over the
        // block. An answer's id is its place in the conversation now.
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        let table = "| a | b |\n| --- | --- |\n| 1 | 2 |";
        let transcript = &mut gui.app_mut().state.agent.transcript;
        transcript.push(crate::agent::Line::Agent(table.to_owned()));
        transcript.push(crate::agent::Line::Agent(table.to_owned()));
        gui.settle();

        assert!(
            warnings_of(&gui).is_empty(),
            "egui is warning about the answers: {:?}",
            warnings_of(&gui)
        );
    }

    #[test]
    fn the_card_is_as_tall_as_its_answers_and_never_the_whole_panel() {
        // The card grows with its answers and stops at a share of the panel: a question that
        // covers the whole panel takes the conversation with it, and the conversation is what
        // a person reads to decide which answer is right.
        let Some(mut few) = with_agent_env(&[("ACP_TEST_VARIANTS", "2")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        ask_for_a_choice(&mut few);
        // A window tall enough that the panel has room: the card is its content there, so a
        // card with two answers and a card with fourteen differ by what is in them.
        for gui in [&mut few] {
            gui.harness.set_size(egui::vec2(1200.0, 1400.0));
            for _ in 0..10 {
                gui.harness.step();
            }
        }
        let panel = few
            .app()
            .state
            .agent
            .shown_rect
            .expect("the panel is drawn");
        let short = few
            .app()
            .state
            .agent
            .card_rect
            .expect("the card is drawn")
            .height();

        let Some(mut many) = with_agent_env(&[("ACP_TEST_VARIANTS", "14")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        ask_for_a_choice(&mut many);
        for gui in [&mut many] {
            gui.harness.set_size(egui::vec2(1200.0, 1400.0));
            for _ in 0..10 {
                gui.harness.step();
            }
        }
        let tall = many
            .app()
            .state
            .agent
            .card_rect
            .expect("the card is drawn")
            .height();

        assert!(
            tall > short,
            "the card does not grow with its answers: {tall} against {short}"
        );
        for (height, answers) in [(short, 2), (tall, 14)] {
            assert!(
                height <= panel.height() * 0.75 + 2.0,
                "a card with {answers} answers took {height} of the panel's {}",
                panel.height()
            );
        }
    }

    #[test]
    fn the_question_stands_directly_above_the_field() {
        // A question drawn at the top of the panel is one a person reading the conversation walks
        // past: the answer belongs under the words that explain it, right above the field the
        // message goes in, and the conversation gives up the room for it rather than the card
        // being clipped at the panel's edge.
        let Some(mut gui) = with_agent_env(&[("ACP_TEST_VARIANTS", "4")]) else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        ask_for_a_choice(&mut gui);
        gui.harness.set_size(egui::vec2(1200.0, 2000.0));
        for _ in 0..10 {
            gui.harness.step();
        }
        let agent = &gui.app().state.agent;
        let panel = agent.shown_rect.expect("the panel is drawn");
        let card = agent.card_rect.expect("the card is drawn");
        let field = agent.field_rect.expect("the field is drawn");
        assert!(
            card.bottom() <= field.top() + 1.0,
            "the card is not above the field: the card ends at {} and the field starts at {}",
            card.bottom(),
            field.top()
        );
        assert!(
            field.top() - card.bottom() <= 24.0,
            "the card stands {} points above the field",
            field.top() - card.bottom()
        );
        assert!(
            card.top() > panel.top() + 60.0,
            "the card is at the panel's top: {} against {}",
            card.top(),
            panel.top()
        );
        assert!(
            panel.contains_rect(card),
            "the card is not inside the panel: {card:?} in {panel:?}"
        );
    }

    #[test]
    fn a_question_with_several_answers_shows_them_and_sends_the_ones_picked() {
        // Hermes asks for several answers by making the property an array of the same
        // strings. A client that only knew the flat shape drew the question and none of its
        // answers: a dialog with nothing to click. And one click cannot be the whole answer
        // to such a question, so the answers are switches and the answer is sent when it is
        // complete.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.app_mut().state.agent.input = "choose-many".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the question", |gui| {
            gui.app().state.agent.choice.is_some()
        });

        let tests = "Tests \u{2014} the whole suite";
        let docs = "Docs \u{2014} the reference page";
        let release = "Release \u{2014} a version of its own";
        for answer in [tests, docs, release] {
            assert!(
                gui.harness.query_by_label(answer).is_some(),
                "an answer of a question of several is not on screen: {answer}"
            );
        }

        // Two of them, and the question is still waiting: what goes back is the set.
        gui.harness.get_by_label(tests).click();
        gui.harness.step();
        gui.harness.get_by_label(docs).click();
        gui.harness.step();
        assert!(
            gui.app().state.agent.choice.is_some(),
            "one click answered a question of several"
        );
        assert_eq!(
            gui.app().state.agent.picked,
            vec![tests.to_owned(), docs.to_owned()],
            "the answers picked are not the ones switched on"
        );
        assert!(
            gui.harness.query_by_label(release).is_some(),
            "the answers went off screen while they were being chosen"
        );

        gui.harness.get_by_label("Answer").click();
        wait(&mut gui, "the answers coming back", |gui| {
            answer(gui).contains("chose:")
        });
        assert_eq!(
            answer(&gui),
            format!("chose: {tests}, {docs}"),
            "the agent was not told both of the answers picked"
        );
        // And the conversation keeps it. A card vanishes once it is answered, so without a row of its own a
        // reader cannot tell afterwards what was asked or what was decided — Andy's report.
        assert!(
            gui.app().state.agent.transcript.iter().any(|line| matches!(
                line,
                Line::Note(text)
                    if text.contains("asked") && text.contains(tests) && text.contains(docs)
            )),
            "the question and the answers picked are not kept in the conversation: {:?}",
            gui.app().state.agent.transcript
        );
        assert!(
            gui.app().state.agent.choice.is_none(),
            "the question stayed after it was answered"
        );
    }

    #[test]
    fn the_last_command_of_the_agent_can_be_reached_from_the_list() {
        // An agent offers more commands than the box shows at once — nine, here, against eight
        // rows — and the list used to stop at the eighth: the last one could not be seen, could
        // not be clicked, and the keyboard walked past a row nobody could look at. The list
        // scrolls now, and the picked row is brought into sight.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the commands", |gui| {
            gui.app().state.agent.commands.len() == 9
        });

        let fields = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput);
        fields.last().expect("the message field").click();
        gui.settle();
        gui.harness.event(egui::Event::Text("/".to_owned()));
        for _ in 0..6 {
            gui.harness.step();
        }

        // Down to the last command of all: the panel completes what it is on, so the row has to
        // be on screen for a person to know what they are about to send.
        for _ in 0..8 {
            gui.harness.key_press(egui::Key::ArrowDown);
            gui.settle();
        }
        assert_eq!(
            gui.app().state.agent.command_pick,
            8,
            "the keyboard did not reach the ninth command"
        );
        assert!(
            gui.harness.query_by_label_contains("/version").is_some(),
            "the last command of the agent is not on screen: the list does not scroll"
        );
    }

    #[test]
    fn the_commands_the_agent_offers_are_offered_back_when_a_slash_is_typed() {
        // The agent names its commands and says what they do (`available_commands_update`).
        // The panel offers them with the agent's own words while a slash is typed, and the
        // keyboard completes the one it is on — a command typed by hand is one typo away
        // from a prompt the agent reads as plain text.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the commands", |gui| {
            gui.app().state.agent.commands.len() == 9
        });

        // Nothing is offered until a slash is typed.
        gui.settle();
        assert!(
            gui.harness
                .query_by_label_contains("List available commands")
                .is_none(),
            "the commands are offered before they are asked for"
        );

        let fields = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput);
        fields.last().expect("the message field").click();
        gui.settle();
        gui.harness.event(egui::Event::Text("/".to_owned()));
        for _ in 0..6 {
            gui.harness.step();
        }
        assert!(
            gui.harness.query_by_label_contains("/help").is_some(),
            "the commands are not offered: the field says {:?}",
            gui.app().state.agent.input
        );
        assert!(
            gui.harness
                .query_by_label_contains("List available commands")
                .is_some(),
            "the commands are offered without what they do"
        );

        // What is typed narrows the list, and `Enter` completes the command it is on rather
        // than sending half of one.
        gui.harness.event(egui::Event::Text("mo".to_owned()));
        for _ in 0..4 {
            gui.harness.step();
        }
        assert!(
            gui.harness.query_by_label_contains("/model").is_some(),
            "the list did not narrow to what was typed"
        );
        assert!(
            gui.harness.query_by_label_contains("/help").is_none(),
            "the list kept the commands that do not match"
        );
        gui.harness.key_press(egui::Key::Enter);
        for _ in 0..4 {
            gui.harness.step();
        }
        assert_eq!(
            gui.app().state.agent.input,
            "/model ",
            "the command was not completed"
        );
        assert!(
            gui.app().state.agent.transcript.is_empty(),
            "completing a command sent it"
        );

        // And a command sent as a prompt is a prompt: the agent hears it.
        gui.harness.key_press(egui::Key::Enter);
        wait(&mut gui, "the command reaching the agent", |gui| {
            !gui.app().state.agent.transcript.is_empty()
        });
        assert!(
            gui.app()
                .state
                .agent
                .transcript
                .iter()
                .any(|line| matches!(line, crate::agent::Line::You(text) if text == "/model")),
            "the command was not sent as it was completed: {:?}",
            gui.app().state.agent.transcript
        );
    }

    #[test]
    fn the_field_is_three_lines_and_grows_with_shift_enter() {
        // A message to an agent is often more than one line, and a field of one line makes
        // every such message a single unreadable one. `Enter` sends — it is how a message is
        // sent everywhere else — and `Shift`+`Enter` is what makes a new line.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        let field = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .last()
            .expect("the message field");
        let rect = field.rect();
        assert!(
            rect.height() > 40.0,
            "the field is not three lines tall: {rect:?}"
        );
        let send = gui
            .harness
            .query_by_label("Send")
            .expect("the button that sends")
            .rect();
        assert!(
            send.top() >= rect.bottom() - 1.0,
            "the button is not under the field: {send:?} against {rect:?}"
        );

        field.click();
        gui.settle();
        gui.harness.event(egui::Event::Text("one".to_owned()));
        gui.harness.step();
        assert_eq!(
            gui.app().state.agent.input,
            "one",
            "the field did not take what was typed"
        );
        gui.harness
            .key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
        gui.harness.step();
        assert_eq!(
            gui.app().state.agent.input,
            "one\n",
            "Shift+Enter did not add a line"
        );
        gui.harness.event(egui::Event::Text("two".to_owned()));
        gui.harness.step();
        assert_eq!(
            gui.app().state.agent.input,
            "one\ntwo",
            "the line after Shift+Enter went somewhere else"
        );
        assert!(
            gui.app().state.agent.transcript.is_empty(),
            "Shift+Enter sent the message"
        );

        // Three lines are what it starts with, so a fourth is where it makes room: the field
        // is not a box of three lines with the rest hidden.
        for line in ["three", "four"] {
            gui.harness
                .key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
            gui.harness.step();
            gui.harness.event(egui::Event::Text(line.to_owned()));
            gui.harness.step();
        }
        assert_eq!(
            gui.app().state.agent.input,
            "one\ntwo\nthree\nfour",
            "the field stopped taking lines"
        );
        let taller = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .last()
            .expect("the message field")
            .rect();
        assert!(
            taller.height() > rect.height(),
            "the field did not grow with the lines in it: {taller:?} against {rect:?}"
        );

        gui.harness.key_press(egui::Key::Enter);
        wait(&mut gui, "the message going out", |gui| {
            !gui.app().state.agent.transcript.is_empty()
        });
    }

    #[test]
    fn a_request_is_drawn_in_a_block_of_its_own() {
        // An answer is read against the question it answers. The question is set in a block
        // of its own, so that it can be found again by looking at the conversation rather
        // than by reading all of it.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.app_mut().state.agent.input = "hello".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the request on screen", |gui| {
            gui.harness.query_by_label("hello").is_some()
        });

        let asked = gui
            .harness
            .query_by_label("hello")
            .expect("the request is not on screen")
            .rect();
        // The block is told by its place, not by a shade: the colour comes from the theme now,
        // and a fixed shade is exactly what made the words dark on dark under a light theme.
        // The smallest filled rectangle that holds the words is the block around them.
        let block = gui
            .harness
            .output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect)
                    if rect.fill != egui::Color32::TRANSPARENT
                        && rect.rect.contains_rect(asked) =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .min_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
            .expect("the request is not drawn in a block of its own");
        assert!(
            block.contains_rect(asked),
            "the request is outside the block: {block:?} against {asked:?}"
        );
    }

    #[test]
    fn a_question_with_nothing_to_pick_is_answered_by_writing() {
        // Hermes asks for free text with a bare string and nothing to choose between
        // (`acp_adapter/elicitation.py`). A card with a heading and a refusal is a question
        // nobody can answer, so such a question is drawn with somewhere to write the answer.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "ask-text".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the question", |gui| {
            gui.app().state.agent.choice.is_some()
        });
        assert!(
            gui.app()
                .state
                .agent
                .choice
                .as_ref()
                .is_some_and(|(_, request)| request.free_text),
            "a question with nothing to pick was not read as one to write"
        );

        // The field to write in is there, and the keyboard is in it: the question is what the
        // person has to deal with, not the message they might send next.
        let fields = gui
            .harness
            .get_all_by_role(egui::accesskit::Role::TextInput);
        let written = fields.last().expect("nowhere to write the answer");
        assert!(
            written.is_focused(),
            "the keyboard did not go to the card: {:?} is focused",
            gui.harness.ctx.memory(|memory| memory.focused())
        );

        gui.harness
            .event(egui::Event::Text("a name of my own".to_owned()));
        gui.harness.step();
        gui.harness.key_press(egui::Key::Enter);
        wait(&mut gui, "the answer reaching the agent", |gui| {
            answer(gui).contains("wrote:")
        });
        assert_eq!(
            answer(&gui),
            "wrote: a name of my own",
            "the agent heard something other than what was written"
        );
        assert!(
            gui.app().state.agent.choice.is_none(),
            "the question stayed after it was answered"
        );
        // The only thing sent as a message is the prompt that asked the question: the answer
        // went back as an answer, not as another prompt.
        assert_eq!(
            gui.app()
                .state
                .agent
                .transcript
                .iter()
                .filter(|line| matches!(line, crate::agent::Line::You(_)))
                .count(),
            1,
            "the answer was sent as a message as well: {:?}",
            gui.app().state.agent.transcript
        );
    }

    #[test]
    fn the_facts_under_the_field_are_one_row_in_a_narrow_panel() {
        // The foot of the panel is a field, a button and a row of facts. A row that wraps is
        // two rows, and the second one is a line the conversation loses — and it appears the
        // moment a figure in it gains a character, which the timer does several times a
        // second: the panel is repainted, the row wraps differently, and the foot grows while
        // the mouse is being moved and nothing else is happening.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        // A narrow dock, and the longest figures the panel ever shows: a model, a level, a
        // mode, and a context figure of six digits.
        gui.harness.set_size(egui::vec2(320.0, 700.0));
        // The longest facts the panel can be asked to show: a long model name and a context
        // figure of six digits, in a panel too narrow for all of them at once.
        gui.app_mut().state.agent.current_model = Some("a-model-id-that-is-long".to_owned());
        gui.app_mut().state.agent.models = vec![ide_agents::Model {
            id: "a-model-id-that-is-long".to_owned(),
            name: "a very long model name that takes a good deal of the row".to_owned(),
        }];
        gui.app_mut().state.agent.usage = Some(ide_agents::Usage {
            used: 42_000,
            window: Some(100_000),
            account: None,
        });
        gui.settle();
        let row = gui
            .app()
            .state
            .agent
            .status_rect
            .expect("the row of facts is not on screen");
        assert!(
            row.height() <= 24.0,
            "the row of facts wrapped: it is {:.1} px tall at {:.0} px wide (the row is {:?})",
            row.height(),
            row.width(),
            row
        );
    }

    #[test]
    fn the_foot_of_the_panel_is_the_field_and_one_row() {
        // What the field, the button and the facts take together is the height of the field plus
        // one row — the field grows a line at a time and the row does not move. Anything else in
        // it is a line the conversation is owed: a foot that is measured against the drawing
        // above it is a foot the conversation can push down.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        // The longest facts the panel can be asked to show: a long model name and a context
        // figure of six digits, in a panel too narrow for all of them at once.
        gui.app_mut().state.agent.current_model = Some("a-model-id-that-is-long".to_owned());
        gui.app_mut().state.agent.models = vec![ide_agents::Model {
            id: "a-model-id-that-is-long".to_owned(),
            name: "a very long model name that takes a good deal of the row".to_owned(),
        }];
        gui.app_mut().state.agent.usage = Some(ide_agents::Usage {
            used: 42_000,
            window: Some(100_000),
            account: None,
        });

        // A conversation long enough that the transcript takes what is left rather than what it
        // would like, in a narrow panel tall enough for the whole foot to be inside it.
        gui.harness.set_size(egui::vec2(320.0, 1400.0));
        for index in 0..40 {
            gui.app_mut()
                .state
                .agent
                .transcript
                .push(crate::agent::Line::Agent(format!(
                    "line {index}: some words that take a whole row of the panel by themselves"
                )));
        }
        gui.settle();
        let field = gui
            .app()
            .state
            .agent
            .field_rect
            .expect("the field is not on screen");
        // The face of the foot — the field, the row under it and the button — as it was drawn.
        // The field, and one row under it with its gaps: 34 px of room for a row of 20 and the
        // spacing around it. The reserve the conversation is told to leave (`below`) is this foot
        // and the separator above it, so the two are read apart: counted together, the separator
        // looked like a foot that had grown.
        let foot = gui.app().state.agent.foot;
        assert!(
            foot <= field.height() + 34.0,
            "the foot is {foot:.1} px tall for a field of {:.1} px",
            field.height()
        );
        // And the reserve is that foot, the separator above it and nothing else: a line kept back
        // for something else is a line of blank under the last row of the panel.
        let reserved = gui.app().state.agent.below;
        assert!(
            reserved <= foot + 24.0,
            "the reserve is {reserved:.1} px for a foot of {foot:.1} px"
        );
        // The row of facts ends at the panel's bottom: the empty line under it was what a person saw
        // and asked about, and nothing in the foot asks for it.
        let row = gui
            .app()
            .state
            .agent
            .status_rect
            .expect("the row of facts is not on screen");
        let panel = gui
            .app()
            .state
            .agent
            .shown_rect
            .expect("the panel is not on screen");
        assert!(
            panel.bottom() - row.bottom() <= 8.0,
            "the panel keeps {:.1} px of blank under its last row",
            panel.bottom() - row.bottom()
        );

        // And it does not move when the pointer does: the panel is repainted then and at no
        // other time, so a foot that is measured against the conversation grows on that frame
        // and stays grown.
        let before = (field, foot, gui.app().state.agent.below);
        for step in 0..8 {
            gui.harness.event(egui::Event::PointerMoved(egui::pos2(
                40.0 + step as f32,
                60.0,
            )));
            gui.harness.step();
        }
        let after = (
            gui.app().state.agent.field_rect.expect("the field"),
            gui.app().state.agent.foot,
            gui.app().state.agent.below,
        );
        assert_eq!(
            (before.0.top(), before.0.height()),
            (after.0.top(), after.0.height()),
            "the field moved when the pointer did: {before:?} became {after:?}"
        );
        assert!(
            (before.1 - after.1).abs() < 0.5 && (before.2 - after.2).abs() < 0.5,
            "the foot changed height when the pointer moved: {:.1}/{:.1} px became {:.1}/{:.1} px",
            before.1,
            after.1,
            before.2,
            after.2
        );
    }

    #[test]
    fn the_send_button_stands_at_the_right_edge() {
        // The button belongs to the field above it and to the edge the panel ends at: at the
        // left it looks like the beginning of another row of facts.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        let panel = gui
            .app()
            .state
            .agent
            .shown_rect
            .expect("the panel is not on screen");
        let send = gui.harness.get_by_label("Send").rect();
        assert!(
            (panel.right() - send.right()).abs() <= 12.0,
            "Send stands {:.1} px from the right edge of the panel (panel {:?}, button {:?})",
            panel.right() - send.right(),
            panel,
            send
        );
        assert!(
            send.left() > panel.center().x,
            "Send is not on the right half of the panel: {:?}",
            send
        );
    }

    #[test]
    fn a_panel_put_away_from_the_menu_keeps_what_was_in_it() {
        // The menu is the door for a panel that is not on screen at all, and putting a panel away
        // is not throwing it out: the conversation is still there when it comes back, because the
        // conversation was never the dock's.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        gui.app_mut().state.agent.input = "hello".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        // The answer, and not the question: a transcript that only holds the request is a turn
        // still running, and a turn still running adds to the conversation while the panel is
        // away — the snapshot has to be of a finished turn. `settle` then runs the frames until
        // nothing asks for another one, which is what the last chunk of an answer does.
        wait(&mut gui, "the greeting", |gui| !answer(gui).is_empty());
        gui.settle();
        let said = gui.app().state.agent.transcript.clone();
        assert!(
            said.iter()
                .any(|line| matches!(line, crate::agent::Line::You(_))),
            "the request is not part of the conversation: {said:?}"
        );

        // The panel's own line in the menu, unchecked.
        gui.harness.get_by_label("Panels").click();
        gui.settle();
        gui.harness.get_by_label("Agent\tAlt+0").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Agent).is_none(),
            "the panel is still in the dock"
        );
        assert!(
            gui.app().state.hidden.contains(&Tab::Agent),
            "the workspace did not remember that the panel was put away"
        );
        assert_eq!(
            gui.app().state.agent.transcript,
            said,
            "the conversation went away with the panel"
        );

        // And back it comes, with everything that was in it.
        gui.harness.get_by_label("Panels").click();
        gui.settle();
        gui.harness.get_by_label("Agent\tAlt+0").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Agent).is_some(),
            "the panel did not come back"
        );
        assert!(!gui.app().state.hidden.contains(&Tab::Agent));
        assert_eq!(gui.app().state.agent.transcript, said);
    }

    #[test]
    fn a_variant_can_be_refused() {
        // A question the agent is waiting on has to have a way out: an agent that hears
        // nothing waits forever, and a person who wants none of the variants has to be
        // able to say so.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });

        gui.app_mut().state.agent.input = "choose".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait(&mut gui, "the variants", |gui| {
            gui.app().state.agent.choice.is_some()
        });
        assert!(
            gui.harness.query_by_label("None of these").is_some(),
            "there is no way to refuse the variants"
        );

        gui.harness.get_by_label("None of these").click();
        wait(&mut gui, "the refusal coming back", |gui| {
            answer(gui).contains("none")
        });
        assert_eq!(
            answer(&gui),
            "none",
            "the agent was not told of the refusal"
        );
        assert!(
            gui.app().state.agent.choice.is_none(),
            "the choice stayed after it was refused"
        );
    }

    #[test]
    fn a_crashed_agent_is_started_again_with_the_conversation_restored() {
        // A process dying is not the conversation ending. The panel starts another one,
        // asks for the same session, and clears what was on screen first: the restored
        // agent replays its history, and keeping the old lines would draw them twice.
        let Some(mut gui) = with_agent() else {
            println!("the stand-in agent is not built: the check was skipped");
            return;
        };
        gui.harness
            .key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num0);
        gui.settle();
        gui.harness.get_by_label("Start").click();
        wait(&mut gui, "the agent starting", |gui| {
            gui.app().state.agent.status.starts_with("ready")
        });
        let session = gui.app().state.agent.session.clone().expect("a session");

        // A short wait so the test can see the panel waiting, and not just the restart.
        gui.app_mut().state.agent.reconnect_delay = Duration::from_millis(300);
        gui.app_mut().state.agent.input = "die".to_owned();
        gui.settle();
        gui.harness.get_by_label("Send").click();
        wait_stepping(&mut gui, "the crash being noticed", |gui| {
            gui.app().state.agent.waiting_to_reconnect()
        });
        assert!(
            !gui.app().state.agent.running(),
            "the panel still believes the dead agent is running"
        );

        wait_stepping(&mut gui, "the agent coming back", |gui| {
            gui.app().state.agent.running() && gui.app().state.agent.status.starts_with("ready")
        });
        assert_eq!(
            gui.app().state.agent.session.as_deref(),
            Some(session.as_str()),
            "the restarted agent was not asked for the same conversation"
        );
        // The restored session replays what it kept, and the replay carries the words of both
        // sides: the panel comes back to its conversation, not to a blank wall.
        let lines = gui.app().state.agent.transcript.clone();
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::You(text) if text == "why is the sky blue?"
            )),
            "the person's words were not restored after the restart: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| matches!(
                line,
                crate::agent::Line::Agent(text) if text == "Because air scatters blue light."
            )),
            "the answer was not restored after the restart: {lines:?}"
        );
        assert!(
            gui.app().state.agent.status.contains("resumed"),
            "the restarted agent did not pick the conversation up: {:?}",
            gui.app().state.agent.status
        );
    }
}

/// The hint belongs to the pointer's place in the text, and nowhere else.
#[cfg(test)]
mod the_hint_and_the_panels {
    use super::*;

    #[test]
    fn a_frame_that_draws_the_editor_says_so() {
        let mut gui = Gui::new(&[("a.rs", "use std::fmt;\n")], Some("a.rs"));
        gui.settle();
        assert!(
            gui.app().state.editor_drawn,
            "the editor did not mark itself drawn"
        );
    }

    #[test]
    fn the_hint_is_nothing_when_the_editor_did_not_draw() {
        let mut gui = Gui::new(&[("a.rs", "use std::fmt;\n")], Some("a.rs"));
        gui.settle();
        // A place under the pointer, as the view would have left it.
        gui.app_mut()
            .state
            .set_hover_for_test(0, 4, egui::pos2(300.0, 200.0));
        assert!(
            gui.app().state.hover_spot().is_some(),
            "the spot is not published while the editor is on screen"
        );

        // The next frame draws something else in its place: the spot means nothing, and
        // a hint left over from it would follow the pointer into another panel.
        gui.app_mut().state.editor_drawn = false;
        assert!(
            gui.app().state.hover_spot().is_none(),
            "the hint outlived the editor not being drawn"
        );
    }
}

/// The directory a shell opens in, and the line the agent panel keeps under the
/// conversation.
#[cfg(test)]
mod the_project_directory {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_until(gui: &mut Gui, what: &str, check: impl Fn(&Gui) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if check(gui) {
                return;
            }
            gui.settle();
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("{what} did not happen");
    }

    #[test]
    fn a_terminal_opens_in_the_project_and_not_where_the_editor_was_started() {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("a.txt"), "one\n").unwrap();
        let root = project.path().canonicalize().unwrap();
        let dir = project.path().to_path_buf();
        let config = tempfile::tempdir().unwrap();
        let mut gui = Gui {
            harness: window(&dir, config.path(), &[("a.txt", "one\n")], Some("a.txt")),
            _project: project,
            _config: Some(config),
        };
        gui.settle();
        assert_eq!(
            gui.app().state.terminal.cwd.as_deref(),
            Some(root.as_path()),
            "the terminal was told nothing about the project: {:?}",
            gui.app()
                .state
                .project
                .as_ref()
                .map(|project| project.root().to_path_buf())
        );

        let path = gui
            .app_mut()
            .dock
            .find_tab(&crate::ui::Tab::Terminal)
            .expect("the terminal tab");
        gui.app_mut().dock.set_active_tab(path).unwrap();
        gui.settle();
        let rect = gui
            .app()
            .state
            .terminal
            .shown_rect
            .expect("the terminal was drawn");
        for pressed in [true, false] {
            gui.harness.event(egui::Event::PointerButton {
                pos: rect.center(),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        gui.settle();
        gui.harness.event(egui::Event::Text("pwd\n".to_owned()));
        gui.settle();

        let expected = root.to_string_lossy().into_owned();
        wait_until(&mut gui, "the shell to say where it is", |gui| {
            gui.app().state.terminal.contents().contains(&expected)
        });
    }
}

/// The Markdown-image contract at the window, frozen by this cycle's spec-author (task
/// `t_0aaee2f7`): the window halves of A1, A4 and A7. Everything above this mod predates the
/// conveyor and stands as it was; this mod is this cycle's frozen zone, and no one edits it —
/// the coder's drawing card turns it green.
///
/// The window is driven the way `image_gui_tests.rs` drives the image-block door — the real
/// `App`, the real panels, queried as a tree of labelled widgets — with the same difference
/// the contract requires: the image cache is the manual one, and the source jobs run only
/// when this file pumps them, between frames. No thread, no clock, no network — which is
/// also how A4 is proven: a URL that is never loaded leaves no job in any queue.
mod markdown_images_gui {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use crate::agent::Line;
    use crate::app::App;
    use crate::images::{HEIGHT_CAP, KnownContent, TranscriptImages, run_source_job};

    /// How many frames a window may take to settle (the panel wakes itself whenever the agent
    /// speaks; the rest of this file settled on the same number).
    const SETTLING_STEPS: u64 = 16;

    /// A window on a project, with the image worker driven by hand.
    struct MdGui {
        harness: Harness<'static, App>,
        project: tempfile::TempDir,
        _config: tempfile::TempDir,
    }

    impl MdGui {
        fn new() -> Self {
            let project = tempfile::tempdir().expect("a project");
            let config = tempfile::tempdir().expect("a configuration directory");
            let mut app = App::with_config_dir(
                config.path().to_path_buf(),
                Some(project.path().to_path_buf()),
                None,
            );
            // These are transcript-rendering tests. The default layout leaves the editor active,
            // so select the agent panel before inserting the answer and pumping its source jobs.
            let agent = app
                .dock
                .find_tab(&crate::ui::Tab::Agent)
                .expect("the agent tab is in the layout");
            app.dock
                .set_active_tab(agent)
                .expect("activate the agent tab");
            // The window's own cache would run its jobs on a background worker; the test is
            // the worker, for the source door exactly as for the image-block door.
            app.state.agent.images = TranscriptImages::manual();
            let mut harness = Harness::builder()
                .with_step_dt(1.0 / 60.0)
                .with_max_steps(SETTLING_STEPS)
                .build_ui_state(|ui, app: &mut App| app.draw(ui), app);
            harness.set_size(egui::vec2(1200.0, 800.0));
            harness.run();
            Self {
                harness,
                project,
                _config: config,
            }
        }

        /// Runs frames until the window settles.
        fn settle(&mut self) {
            self.harness.run();
        }

        fn app(&self) -> &App {
            self.harness.state()
        }

        fn app_mut(&mut self) -> &mut App {
            self.harness.state_mut()
        }

        /// Runs the image worker's source side to completion, in this thread, between frames,
        /// recording every answer's key the way the worker loop does.
        fn pump_sources(&mut self, known: &mut KnownContent) {
            while let Some(job) = self.app_mut().state.agent.images.next_source_job() {
                let answer = run_source_job(job, None, known);
                if let Some(content_key) = answer.key {
                    known.record(&content_key);
                }
                self.app_mut()
                    .state
                    .agent
                    .images
                    .apply_source_result(answer);
            }
        }
    }

    /// A tiny deterministic PNG (the same fixture helper as `image_tests.rs`, kept here so
    /// each frozen file stands on its own).
    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let mut image = image::RgbaImage::new(width, height);
        for y in 0..height {
            for x in 0..width {
                image.put_pixel(x, y, image::Rgba([200, 40, 90, 255]));
            }
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("a tiny PNG encodes");
        bytes.into_inner()
    }

    /// M13 (A1, the window half): an answer whose Markdown links a local file renders the
    /// picture — fitted to the column, capped in height, its aspect kept — and the words
    /// around the link are still the agent's words.
    #[test]
    fn m13_a_markdown_link_renders_a_fitted_thumbnail() {
        let mut gui = MdGui::new();
        let tall = gui.project.path().join("tall.png");
        std::fs::write(&tall, png_bytes(80, 640)).expect("the tall fixture");
        let answer = format!(
            "Here is the chart you asked for:\n\n![tall chart](file://{})\n\nThe values are \
             in the picture.",
            tall.display()
        );
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(Line::Agent(answer));
        gui.settle();
        let mut known = KnownContent::default();
        gui.pump_sources(&mut known);
        gui.settle();

        let rect = gui
            .harness
            .query_all_by(|node| {
                node.role() == egui::accesskit::Role::Image
                    && node.label().is_some_and(|label| label.contains("tall.png"))
            })
            .next()
            .expect("the Markdown link did not render a thumbnail")
            .rect();
        let (w, h) = (rect.width(), rect.height());
        assert!(
            w > 0.0 && h > 0.0,
            "the Markdown image renders no frame: {w}x{h}"
        );
        assert!(
            (h - HEIGHT_CAP).abs() <= 1.5,
            "the Markdown thumbnail stands {h} tall, not capped at {HEIGHT_CAP}"
        );
        assert!(
            (w * 640.0 - h * 80.0).abs() <= 1.5 * 640.0,
            "the frame does not keep the image's aspect ratio: {w}x{h}"
        );
        // The words around the link are still the agent's words: the split does not eat the
        // prose the picture stood in.
        gui.harness
            .query_by_label_contains("Here is the chart you asked for")
            .expect("the answer's words around the image were lost");
    }

    /// M14 (A4, the window half): a remote URL renders a placeholder that says so, keeps the
    /// URL and the alt visible — and no job exists that could have fetched anything.
    #[test]
    fn m14_a_remote_url_renders_a_placeholder_and_loads_nothing() {
        let mut gui = MdGui::new();
        gui.app_mut().state.agent.transcript.push(Line::Agent(
            "The quarter's numbers:\n\n![the q4 board](https://example.test/charts/q4.png)"
                .to_owned(),
        ));
        gui.settle();

        gui.harness
            .query_by_label_contains("External URL not loaded")
            .expect("a remote URL did not say it is not loaded");
        gui.harness
            .query_by_label_contains("https://example.test/charts/q4.png")
            .expect("the placeholder does not keep the URL visible");
        gui.harness
            .query_by_label_contains("the q4 board")
            .expect("the alt did not caption the placeholder");
        // A4 is proven, not promised: there is no job in any queue that a worker could have
        // fetched with.
        assert_eq!(
            gui.app().state.agent.images.source_attempts(),
            0,
            "a remote URL dispatched a source job"
        );
        assert!(
            gui.app_mut().state.agent.images.next_source_job().is_none(),
            "a remote URL left a job in the queue"
        );
        // And no thumbnail was drawn for it.
        assert!(
            gui.harness
                .query_by_label_contains("image https://example.test/charts/q4.png")
                .is_none(),
            "a remote URL drew a thumbnail"
        );
    }

    /// M15 (A7, the window half): a click on a Markdown thumbnail opens the same save form the
    /// image-block door opens, and the Save writes the linked file's own bytes under the
    /// alt's name — never the thumbnail's pixels.
    #[test]
    fn m15_clicking_a_markdown_thumbnail_saves_the_original_under_the_alt() {
        let mut gui = MdGui::new();
        let original = png_bytes(80, 640);
        let deep = gui.project.path().join("deep.png");
        std::fs::write(&deep, original.clone()).expect("the original fixture");
        let answer = format!("![the answer.png](file://{})", deep.display());
        gui.app_mut()
            .state
            .agent
            .transcript
            .push(Line::Agent(answer));
        gui.settle();
        let mut known = KnownContent::default();
        gui.pump_sources(&mut known);
        gui.settle();

        gui.harness
            .query_all_by(|node| {
                node.role() == egui::accesskit::Role::Image
                    && node.label().is_some_and(|label| label.contains("deep.png"))
            })
            .next()
            .expect("the Markdown thumbnail is on screen")
            .click();
        gui.settle();
        gui.harness
            .query_by_label_contains("Save image")
            .expect("clicking the Markdown thumbnail does not open the save form");
        gui.harness
            .query_by_label("Save")
            .expect("the form's Save button")
            .click();
        gui.settle();
        gui.harness
            .query_by_label_contains("Saved")
            .expect("the form does not say the file was saved");

        let saved = std::fs::read(gui.project.path().join("the answer.png"))
            .expect("the save did not write the file under the alt's name");
        assert_eq!(
            saved, original,
            "the save did not write the linked file's original bytes"
        );
    }
}

/// The application title row: the window has no desktop frame outside macOS, so the menu row
/// has to carry the drag handle and the caption buttons itself.
mod the_window_title_row {
    use super::*;

    fn commands(harness: &Harness<'static, App>) -> Vec<egui::ViewportCommand> {
        harness
            .output()
            .viewport_output
            .values()
            .flat_map(|viewport| viewport.commands.clone())
            .collect()
    }

    #[test]
    fn the_menu_row_carries_the_window_buttons() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));

        gui.harness.get_by_label("Minimize window").click();
        gui.harness.step();
        let asked = commands(&gui.harness);
        assert!(
            asked
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Minimized(true))),
            "the minimize button did not ask the backend to minimize the window: {asked:?}"
        );

        gui.harness.get_by_label("Maximize window").click();
        gui.harness.step();
        let asked = commands(&gui.harness);
        assert!(
            asked
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Maximized(true))),
            "the maximize button did not ask the backend to maximize the window: {asked:?}"
        );

        gui.harness.get_by_label("Close window").click();
        gui.harness.step();
        let asked = commands(&gui.harness);
        assert!(
            asked
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Close)),
            "the close button did not ask the window to close: {asked:?}"
        );
    }

    #[test]
    fn dragging_the_empty_menu_row_moves_the_window() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        let bar = gui.harness.get_by_label("Window title bar").rect();
        let from = egui::pos2(bar.center().x, bar.top() + 6.0);
        gui.harness.event(egui::Event::PointerMoved(from));
        gui.harness.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        gui.harness.step();
        gui.harness
            .event(egui::Event::PointerMoved(egui::pos2(from.x + 12.0, from.y)));
        gui.harness.step();
        let asked = commands(&gui.harness);
        assert!(
            asked
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::StartDrag)),
            "dragging the empty title row did not start a window drag: {asked:?}"
        );
    }

    #[test]
    fn a_lost_release_does_not_latch_the_resize_edge() {
        // Wayland can deliver the release after an interactive resize later than the new frame.
        // egui then still believes the first drag is held, and `hovered()` is false for other
        // widgets; the edge has to answer the next press event itself.
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        let at = gui
            .harness
            .get_by_label("Resize window right edge")
            .rect()
            .center();
        let press = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        gui.harness.event(egui::Event::PointerMoved(at));
        gui.harness.event(press.clone());
        gui.harness.step();
        assert!(
            commands(&gui.harness).iter().any(|command| matches!(
                command,
                egui::ViewportCommand::BeginResize(egui::ResizeDirection::East)
            )),
            "the first press did not start a resize"
        );
        // No release in between: the compositor may still owe us one.
        gui.harness.event(press);
        gui.harness.step();
        assert!(
            commands(&gui.harness).iter().any(|command| matches!(
                command,
                egui::ViewportCommand::BeginResize(egui::ResizeDirection::East)
            )),
            "a later press on the same edge was swallowed by the stale drag state"
        );
    }

    #[test]
    fn the_window_buttons_stand_edge_to_edge() {
        let gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        let minimize = gui.harness.get_by_label("Minimize window").rect();
        let maximize = gui.harness.get_by_label("Maximize window").rect();
        let close = gui.harness.get_by_label("Close window").rect();
        let gap_one = maximize.left() - minimize.right();
        let gap_two = close.left() - maximize.right();
        assert!(
            gap_one.abs() <= 0.51 && gap_two.abs() <= 0.51,
            "the caption buttons have empty space between them: {gap_one:.1} and {gap_two:.1} points"
        );
    }

    #[test]
    fn the_window_edges_and_corners_start_a_resize() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        let wanted = [
            ("Resize window top edge", egui::ResizeDirection::North),
            ("Resize window bottom edge", egui::ResizeDirection::South),
            ("Resize window left edge", egui::ResizeDirection::West),
            ("Resize window right edge", egui::ResizeDirection::East),
            (
                "Resize window top-left corner",
                egui::ResizeDirection::NorthWest,
            ),
            (
                "Resize window top-right corner",
                egui::ResizeDirection::NorthEast,
            ),
            (
                "Resize window bottom-left corner",
                egui::ResizeDirection::SouthWest,
            ),
            (
                "Resize window bottom-right corner",
                egui::ResizeDirection::SouthEast,
            ),
        ];
        for (label, direction) in wanted {
            let at = gui.harness.get_by_label(label).rect().center();
            gui.harness.event(egui::Event::PointerMoved(at));
            gui.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            gui.harness.step();
            let asked = commands(&gui.harness);
            assert!(
                asked
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::BeginResize(got) if *got == direction)),
                "{label} did not ask for {direction:?}: {asked:?}"
            );
            gui.harness.step();
            let repeated = commands(&gui.harness);
            assert!(
                !repeated
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::BeginResize(_))),
                "{label} asked for a resize again while the button was still held: {repeated:?}"
            );
            gui.harness.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            gui.harness.step();
        }
    }
}

mod the_files_panel {
    use super::*;

    #[test]
    fn files_is_put_away_at_start_and_opens_from_the_menu() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], Some("a.txt"));
        assert!(
            gui.app().dock.find_tab(&Tab::Files).is_none(),
            "the Files panel took a place in a project that never asked for it"
        );

        gui.harness.get_by_label("Panels").click();
        gui.settle();
        gui.harness.get_by_label("Files").click();
        gui.settle();
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();

        assert!(
            gui.app().dock.find_tab(&Tab::Files).is_some(),
            "the Files panel did not come back from the Panels menu"
        );
    }

    #[test]
    fn enter_on_a_file_in_files_opens_it_in_the_editor() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], None);
        {
            let app = gui.app_mut();
            crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        }
        gui.settle();
        gui.app_mut().state.files.panes[0].select_name("a.txt");
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();

        let active = gui.active_tab().expect("no file was opened");
        assert!(
            active.ends_with("a.txt"),
            "the editor opened {active:?}, not a.txt"
        );
    }
}

mod the_files_panel_controls {
    use super::*;

    #[test]
    fn the_bottom_bar_has_the_file_buttons() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], None);
        {
            let app = gui.app_mut();
            crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        }
        gui.settle();
        for label in [
            "F2 Refresh",
            "F5 Copy",
            "F6 Move",
            "F7 New folder",
            "F8 Delete",
        ] {
            assert!(
                gui.harness.query_by_label(label).is_some(),
                "the Files bottom bar has no {label} button"
            );
        }
        gui.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
        gui.settle();
        assert!(
            gui.harness.query_by_label("Shift+F6 Rename").is_some(),
            "holding Shift did not turn F6 into Rename"
        );
        gui.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        gui.settle();
    }
}

mod the_files_scrollbar {
    use super::*;

    #[test]
    fn both_files_panes_use_the_same_narrow_scrollbar() {
        let names: Vec<String> = (0..80).map(|i| format!("file_{i:02}.txt")).collect();
        let pairs: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "x")).collect();
        let mut gui = Gui::new(&pairs, None);
        {
            let app = gui.app_mut();
            crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        }
        gui.settle();
        let bars: Vec<egui::Rect> = gui
            .harness
            .query_all_by_role(egui::accesskit::Role::ScrollBar)
            .map(|node| node.rect())
            .filter(|rect| rect.height() > rect.width() && rect.width() <= 6.0)
            .collect();
        assert_eq!(bars.len(), 2, "the two pane scrollbars: {bars:?}");
        assert!(
            (bars[0].width() - bars[1].width()).abs() < 0.01,
            "the pane scrollbars differ: {bars:?}"
        );
    }
}

mod the_files_dialogs_and_terminal {
    use super::*;

    #[test]
    fn enter_confirms_the_new_folder_dialog() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], None);
        {
            let app = gui.app_mut();
            crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        }
        gui.settle();
        gui.harness.key_press(egui::Key::F7);
        gui.settle();
        type_text(&mut gui, "made-by-enter");
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("project")
            .root()
            .to_path_buf();
        assert!(
            root.join("made-by-enter").is_dir(),
            "Enter did not confirm the New folder dialog"
        );
    }

    #[test]
    fn f1_opens_the_terminal_at_the_active_files_pane() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], None);
        {
            let app = gui.app_mut();
            crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        }
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("project")
            .root()
            .to_path_buf();
        let inside = root.join("from-files");
        std::fs::create_dir(&inside).unwrap();
        gui.app_mut().state.files.panes[0]
            .navigate(&inside, None)
            .unwrap();
        gui.settle();
        gui.harness.key_press(egui::Key::F1);
        gui.settle();
        assert!(
            gui.app().dock.find_tab(&Tab::Terminal).is_some(),
            "F1 did not bring the terminal panel back"
        );
        assert_eq!(
            gui.app_mut()
                .dock
                .find_active_focused()
                .map(|(_, tab)| *tab),
            Some(Tab::Terminal),
            "F1 did not put the terminal in front"
        );
        assert!(
            gui.app().state.terminal.pane_count() >= 1,
            "F1 did not open a shell"
        );
    }
}

mod the_files_selection_keys {
    use super::*;

    #[test]
    fn plus_selects_by_mask_star_inverts_and_slash_restores() {
        let mut gui = Gui::new(&[("a.txt", "a\n"), ("b.rs", "b\n")], None);
        {
            let app = gui.app_mut();
            crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        }
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Plus);
        gui.settle();
        assert!(
            gui.harness.query_by_label("Mask").is_some(),
            "Plus did not open the select-group dialog"
        );
        type_text(&mut gui, "*.txt");
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("project")
            .root()
            .to_path_buf();
        assert!(
            gui.app().state.files.panes[0]
                .marked
                .contains(&root.join("a.txt"))
        );
        assert!(
            !gui.app().state.files.panes[0]
                .marked
                .contains(&root.join("b.rs"))
        );

        gui.harness
            .input_mut()
            .events
            .push(egui::Event::Text("*".to_owned()));
        gui.settle();
        assert!(
            gui.app().state.files.panes[0]
                .marked
                .contains(&root.join("b.rs"))
        );
        assert!(
            !gui.app().state.files.panes[0]
                .marked
                .contains(&root.join("a.txt"))
        );

        gui.harness.key_press(egui::Key::Slash);
        gui.settle();
        assert!(
            gui.app().state.files.panes[0]
                .marked
                .contains(&root.join("a.txt"))
        );
        assert!(
            !gui.app().state.files.panes[0]
                .marked
                .contains(&root.join("b.rs"))
        );
    }
}

mod the_files_preview {
    use super::*;

    #[test]
    fn f3_shows_and_closes_the_preview_in_the_other_pane() {
        let mut gui = Gui::new(
            &[("notes.txt", "first\nsecond\n"), ("a.rs", "fn a() {}\n")],
            Some("a.rs"),
        );
        {
            let app = gui.app_mut();
            crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        }
        gui.settle();
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("project")
            .root()
            .to_path_buf();
        gui.app_mut().state.files.panes[0].select_name("notes.txt");
        gui.settle();
        gui.harness.key_press(egui::Key::F3);
        gui.settle();
        assert!(gui.app().state.files.previewing());
        let expected = root.join("notes.txt");
        assert_eq!(
            gui.app().state.files.preview_path(),
            Some(expected.as_path())
        );

        gui.app_mut().state.files.panes[0].select_name("a.rs");
        gui.settle();
        let expected = root.join("a.rs");
        assert_eq!(
            gui.app().state.files.preview_path(),
            Some(expected.as_path()),
            "the preview did not follow the cursor"
        );

        gui.harness.key_press(egui::Key::F3);
        gui.settle();
        assert!(!gui.app().state.files.previewing());
        assert_eq!(gui.app().state.files.preview_path(), None);
    }
}

mod the_files_favorites {
    use super::*;

    fn open_files(gui: &mut Gui) {
        let app = gui.app_mut();
        crate::app::show_panel(&mut app.dock, &mut app.state, Tab::Files);
        gui.settle();
    }

    #[test]
    fn f9_opens_favorites_and_enter_goes_to_the_current_project() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], None);
        open_files(&mut gui);
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("project")
            .root()
            .to_path_buf();
        let inside = root.join("inside");
        std::fs::create_dir(&inside).unwrap();
        gui.app_mut().state.files.panes[0]
            .navigate(&inside, None)
            .unwrap();
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F9);
        gui.settle();
        assert!(
            gui.app().state.files.favorite_paths().contains(&inside),
            "Shift+F9 did not add the current directory"
        );
        gui.harness.key_press(egui::Key::F9);
        gui.settle();
        assert!(gui.app().state.files.favorite_dialog_open());
        gui.harness.key_press(egui::Key::Home);
        gui.settle();
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        assert!(!gui.app().state.files.favorite_dialog_open());
        assert_eq!(gui.app().state.files.panes[0].path, root);
    }

    #[test]
    fn favorite_delete_asks_for_confirmation_and_escape_keeps_the_directory() {
        let mut gui = Gui::new(&[("a.txt", "one\n")], None);
        open_files(&mut gui);
        let root = gui
            .app()
            .state
            .project
            .as_ref()
            .expect("project")
            .root()
            .to_path_buf();
        let inside = root.join("inside");
        std::fs::create_dir(&inside).unwrap();
        gui.app_mut().state.files.panes[0]
            .navigate(&inside, None)
            .unwrap();
        gui.settle();
        gui.harness
            .key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F9);
        gui.settle();
        gui.harness.key_press(egui::Key::F9);
        gui.settle();
        gui.harness.key_press(egui::Key::Delete);
        gui.settle();
        assert!(
            gui.app().state.files.favorite_paths().contains(&inside),
            "Delete removed the favorite without confirmation"
        );
        gui.harness.key_press(egui::Key::Enter);
        gui.settle();
        assert!(
            !gui.app().state.files.favorite_paths().contains(&inside),
            "Enter did not confirm removing the favorite"
        );
        assert!(gui.app().state.files.favorite_dialog_open());
        gui.harness.key_press(egui::Key::Escape);
        gui.settle();
        assert!(!gui.app().state.files.favorite_dialog_open());
        assert_eq!(gui.app().state.files.panes[0].path, inside);
    }
}










