//! The conversation panel: who is talking, what was said, and the question on screen.

use std::time::Duration;

use egui::Ui;
use shadcn_egui::components::button::{Button, ButtonSize, ButtonVariant};

use crate::agent::{ImageRef, Line, SaveDoor, SaveForm};
use crate::images::{
    HEIGHT_CAP, ImageEntry, ImageFailure, SaveError, SaveFlow, SaveFlowState, fit_image,
    format_name,
};
use crate::markdown_images::{ImageSource, MarkdownImage, Segment, split_answer};
use crate::state::AppState;
use ide_agents::{AgentCommand, Model};

/// The panel.
/// Which frame's copy belongs to the conversation rather than to the text in another panel.
///
/// `Event::Copy` is one event for the whole window, and every widget that can copy answers it. The
/// editor answered with the line under its caret, so words picked out of a conversation sometimes
/// came out as a line of code. Whoever asks for a copy says so here, and the editor leaves that
/// frame's copy to them.
pub fn copy_claim(frame: u64) -> egui::Id {
    egui::Id::unique(("the conversation's copy", frame))
}

/// Whether any text is selected in the conversation: a selectable label in the transcript,
/// or the read-only text edit that draws a code block.
pub fn selection_exists(ctx: &egui::Context) -> bool {
    if ctx
        .plugin::<egui::text_selection::LabelSelectionState>()
        .lock()
        .has_selection()
    {
        return true;
    }
    focused_text_selection(ctx)
}

fn focused_text_selection(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(|memory| memory.focused());
    focused
        .and_then(|id| egui::text_edit::TextEditState::load(ctx, id))
        .and_then(|state| state.cursor.char_range())
        .is_some_and(|range| range.primary != range.secondary)
}

pub fn panel(ui: &mut Ui, state: &mut AppState) {
    // Where the panel was drawn, for the tests that point at it.
    // Where the panel was drawn, for the tests that point at it. The agent itself is worked by
    // the window every frame (see `App::draw`): a panel that is not on screen is not drawn, and
    // its conversation would go unread.
    let panel_rect = ui.max_rect();
    state.agent.shown_rect = Some(panel_rect);
    state.agent.shown = true;
    if ui.input(|input| {
        input.pointer.primary_pressed()
            && input
                .pointer
                .press_origin()
                .is_some_and(|pos| panel_rect.contains(pos))
    }) {
        state.agent.press_in_panel = true;
    }
    // A panel drawn after a frame in which it was not drawn has just come to the front, and a person
    // who switches to the agent means to say something to it: the field takes the keyboard then, and
    // only then — a field that asked every frame would take it back from the editor every frame.
    // `at + 1 < frame` and not `at != frame - 1`: a panels is drawn more than once in some frames,
    // and the second drawing of the same frame is not a coming to the front.
    let frame = ui.ctx().cumulative_frame_nr();
    // Only while there is an agent to talk to: the field is disabled without one, and a disabled
    // field cannot hold the keys — asking for it there left the window asking on every frame.
    if state.agent.drawn_at.is_none_or(|at| at + 1 < frame) && state.agent.running() {
        state.agent.wants_focus = true;
    }
    state.agent.drawn_at = Some(frame);
    // The copy shortcut was taken before the editor drew, so that it did not copy a line of code
    // instead; here it becomes the event egui's text selection listens for, while the words are drawn.
    //
    // The words are egui's own selection, and that is the point: egui draws the highlight out of the same
    // galleys it hit-tests with, so what it copies and what a person sees picked out cannot disagree. The
    // panel's own reading of a drag could — it rebuilt the words' layout to find the character under the
    // pointer, and a rebuilt layout is not the one on screen. The panel only hands the event on.
    // The focus the copy borrowed last frame, given back: the copy event is gone by now, so a text
    // edit can have the keyboard again without taking the words with it.
    if let Some(focused) = state.agent.refocus.take() {
        ui.memory_mut(|memory| memory.request_focus(focused));
    }
    if state.agent.wants_copy {
        state.agent.wants_copy = false;
        // `Event::Copy` is one event for the whole window, and everything that can copy answers it. The
        // claim keeps the editor from answering with the line under its caret. A selection in a code
        // block lives in egui's read-only `TextEdit`, which only answers while it keeps the keyboard;
        // a selection in transcript labels answers without focus, so only then is the focus put down
        // for the copy and handed back on the next frame.
        let labels_selected = ui
            .ctx()
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection();
        let focused = ui.memory(|memory| memory.focused());
        let text_selected = focused
            .and_then(|id| egui::text_edit::TextEditState::load(ui.ctx(), id))
            .and_then(|state| state.cursor.char_range())
            .is_some_and(|range| range.primary != range.secondary);
        if labels_selected || text_selected {
            let frame = ui.ctx().cumulative_frame_nr();
            ui.ctx()
                .data_mut(|data| data.insert_temp(copy_claim(frame), true));
            if labels_selected && let Some(focused) = focused {
                ui.memory_mut(|memory| memory.surrender_focus(focused));
                state.agent.refocus = Some(focused);
            }
            ui.ctx()
                .input_mut(|input| input.events.push(egui::Event::Copy));
        }
    }
    let mut let_go_of_selection = false;
    // Andy's way: the words go into the clipboard the moment the left button comes up, and the panel says
    // so. The words themselves come back from the clipboard — the same ones egui copied out of the text it
    // drew — so the count in the notice is the true one.
    if let Some(asked_at) = state.agent.wanting_copy_text {
        let words = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Paste(words) => Some(words.clone()),
                _ => None,
            })
        });
        match words {
            Some(words) if !words.trim().is_empty() => {
                state.agent.copied = Some((words.chars().count(), std::time::Instant::now()));
                state.agent.wanting_copy_text = None;
            }
            Some(_) => {
                // The clipboard holds nothing: the release picked nothing out.
                state.agent.wanting_copy_text = None;
            }
            None if asked_at.elapsed() > Duration::from_millis(700) => {
                // No answer came: say nothing rather than guess, and let the highlight go all the same —
                // whatever was picked out is in the clipboard by now.
                state.agent.wanting_copy_text = None;
            }
            None => {
                // Still waiting for the window to answer, and the panel has to keep drawing or the answer
                // arrives to a window that never comes back for it.
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
        if state.agent.wanting_copy_text.is_none() {
            let_go_of_selection = true;
        }
    }
    // `Shift+Insert` pastes and `Ctrl+Insert` copies in every panel, and each panel maps them for
    // itself: the editor and the terminal read the key, and the field the agent is asked in is egui's
    // own text edit, which knows `Ctrl+V` and `Ctrl+C` and neither Insert habit. So the panel turns
    // both into what that field does read, while the field holds the keyboard. The field's id is the
    // one `input` gives it.
    if ui.memory(|memory| memory.has_focus(egui::Id::unique("agent-message"))) {
        let paste = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, egui::Key::Insert));
        let copy = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Insert));
        if paste {
            // The window owns the clipboard: it answers with a paste event, which the field inserts.
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        if copy {
            state.agent.wants_copy = true;
        }
    }
    // A restart that is due has to be looked at again: the panel is otherwise idle
    // between frames, and a timer nobody repaints for never fires.
    if state.agent.waiting_to_reconnect() {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }
    // A start in flight repaints itself, or its "\u{2026}" would sit still and the panel
    // would look stuck at a step it had finished a moment before.
    if state.agent.connecting {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }
    header(ui, state);
    state.agent.card_rect = None;
    transcript(ui, state);
    if let_go_of_selection {
        // The highlight has done its job: the words are in the clipboard, and a wash left behind would
        // say "picked out" when nothing is. Cleared after the conversation drew, because a copy still
        // arriving this frame must read the selection first.
        ui.ctx()
            .plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .clear_selection();
    }
    // Measured here, and not from the conversation's own end: the conversation's height is worked out
    // from this reserve, so a reserve worked out from the conversation is two numbers leaning on each
    // other. A separator is a fixed thing — measure it once and it is known.
    let before_separator = ui.cursor().top();
    ui.separator();
    let separator = ui.cursor().top() - before_separator;
    // The card the agent is waiting on is drawn under the conversation and directly over the
    // field: a card at the top of the panel is one a person reading the conversation walks past
    // — the question belongs with the words that explain it, next to the place the answer goes.
    //
    // Drawn under the conversation it has to fit into what the conversation left over, so the
    // conversation leaves room for it — the room the card took the frame before, and the gap
    // under it. A card that outgrew that room is a card hanging past the panel's edge, where it
    // is clipped and takes no click; the room is given up the moment the card is drawn, and the
    // frame that saw the card take a different room asks for the next one (see the foot below).
    question(ui, state);
    choice(ui, state);
    save_form(ui, state);
    // The field, the facts and the button are one foot, drawn together by `input`: the height
    // of the foot is the height of the field and one row, and nothing else may change it.
    // The foot is measured, not counted: what it took is what the conversation has to leave next
    // frame. Counted, the difference between the guess and the drawing is a gap under the last line.
    let foot_top = ui.cursor().top();
    input(ui, state);
    // The spacing egui leaves after the last row of the foot is not a part of it: counted in, the
    // reserve was three points too tall and those three points showed up as blank under the row of
    // facts — the last thing a person sees in the panel.
    state.agent.foot = (ui.cursor().top() - foot_top - ui.spacing().item_spacing.y).max(0.0);
    // The list of models floats in a layer of its own, above the button that opened it, and the
    // list of conversations the same way.
    models(ui, state);
    sessions(ui, state);
    // What the rows under the conversation take, for the conversation to leave next frame: the
    // field and the single row under it, and nothing else. Measured against the bottom of the
    // panel, the reserve also carried the panel's own padding, and it was measured against a
    // drawing the conversation itself had moved — two numbers each leaning on the other.
    if state.agent.field_rect.is_some() {
        // Everything under the conversation, measured where it ends: the separator, the card when one
        // waits, the leg under it and the foot. Counted instead, the parts left out of the sum are
        // left on screen as a gap under the last row, and the parts added twice push the foot past
        // the panel's edge.
        let card = state.agent.card_rect.map_or(0.0, |rect| rect.height());
        let form = state.agent.save_form_rect.map_or(0.0, |rect| rect.height());
        let below =
            (card + form + separator + state.agent.foot + ui.spacing().item_spacing.y).max(24.0);
        // Told to leave a room of one size and taking another: the conversation is drawn again in the
        // same frame with the new room, because nothing else would ever repaint for it. Once the room
        // it was given is the room it took, no further frame is asked for.
        if (below - state.agent.below).abs() > 0.5 {
            state.agent.below = below;
            ui.ctx().request_repaint();
        }
    }
    // A selection is copied when the primary button comes up, wherever the pointer went and whichever
    // block holds the selection. The copy itself is issued on the next frame, after the same frame's
    // drawing has had a chance to create the selection (a double click selects a word on that frame).
    if ui.input(|input| input.pointer.primary_released()) {
        let pressed_here = std::mem::take(&mut state.agent.press_in_panel);
        if pressed_here && selection_exists(ui.ctx()) {
            state.agent.wants_copy = true;
            state.agent.wanting_copy_text = Some(std::time::Instant::now());
            state.agent.copied = Some((0, std::time::Instant::now()));
            ui.ctx().request_repaint();
        }
    }
}

/// The colours the panel asks a person in: amber for a permission, blue for a choice among
/// variants. Nothing else in the panel uses either, so the colour alone says who is waiting.
const ASKING: egui::Color32 = egui::Color32::from_rgb(226, 192, 96);
const CHOOSING: egui::Color32 = egui::Color32::from_rgb(140, 190, 220);

/// The colour the words of a person are set in.
///
/// Amber in the dark theme, where a warm colour reads as *this is what was asked*, and a dark
/// amber in the light theme, where the same colour would wash out against the pale block. Chosen
/// against the block the words stand in — a shade of the theme now — rather than against the
/// window: a colour that holds up on the panel can still fail on the block.
fn request_text(ui: &Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_rgb(232, 198, 108)
    } else {
        egui::Color32::from_rgb(122, 84, 12)
    }
}

/// The colour the body of an answer is written in.
///
/// The dark theme sets ordinary text in `#8C8C8C` on a `#1B1B1B` panel, and the answer is what a
/// person is here to read: it is drawn a step brighter, while headings keep the theme's own strong
/// colour (white in the dark theme) and stay the brightest thing of the block. The light theme is
/// left alone — `#3C3C3C` on a pale panel has nothing to fix.
fn answer_ink(ui: &Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_gray(170)
    } else {
        ui.visuals().text_color()
    }
}

/// Whether the key was pressed with nothing else held.
///
/// egui's `consume_key` asks for the modifiers a shortcut *needs* and lets others be held
/// alongside, so `Shift`+`Enter` would answer to a plain `Enter` — and send a message, or
/// answer a question, instead of making the new line it is meant to make.
fn plain_key(ui: &mut Ui, key: egui::Key) -> bool {
    let nothing_held = ui.input(|input| input.modifiers == egui::Modifiers::NONE);
    nothing_held && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key))
}

/// The card's own measurements, in points: the padding inside its frame, its vertical inner
/// margin and its outline, the gap under its heading, the room its refusal row takes, and one
/// answer on one line with the gap under it.
///
/// A request's time as a clock reading, `hh:mm:ss.s`.
///
/// Seconds alone stop being readable past a minute or two, and a long turn is exactly when a person looks
/// at it: "754.3 s" says nothing that "00:12:34.3" does not say better.
fn clock_time(took: Duration) -> String {
    let total = took.as_secs_f64();
    let hours = (total / 3600.0).floor();
    let minutes = ((total - hours * 3600.0) / 60.0).floor();
    let seconds = total - hours * 3600.0 - minutes * 60.0;
    format!("{hours:02.0}:{minutes:02.0}:{seconds:04.1}")
}

/// The answers' window is worked out from what the heading actually took, not from an
/// estimate of it: the heading is a sentence of the agent's and it wraps to two lines as
/// easily as one, and an estimate that comes up short is a card taller than the panel.
const CARD_PAD: f32 = 10.0;
const CARD_MARGIN: f32 = 8.0;
const CARD_OUTLINE: f32 = 1.0;
const CARD_GAP: f32 = 6.0;
const CARD_ROW: f32 = 29.0;
const CARD_REFUSAL: f32 = 26.0;
/// Kept back beyond the arithmetic above, because the scroll area has a margin of its own and
/// being a little short of room is a card that keeps a row back — never a card off the panel.
const CARD_SLACK: f32 = 8.0;

/// The most of the panel's height a card may take. It is not all of it: a question that
/// covers the whole panel takes the conversation with it, and the conversation is what a
/// person reads to decide which answer is right.
const CARD_SHARE: f32 = 0.75;

/// One answer on offer: what goes back to the agent, what to show, and what to say about it.
struct Offer {
    /// The word the agent is sent.
    value: String,
    /// What the person reads.
    title: String,
    /// What the pointer says when it rests on the answer.
    hint: String,
}

/// The panel's own rect: what the panel is drawn as, which is what a card has to fit in.
///
/// `shown_rect` is written by the panel as it draws, and it is the drawn rect. egui's own
/// idea of the available space is larger in a dock, and a card that trusts it is drawn past
/// the panel's edge.
fn room_of(state: &AppState, ui: &Ui) -> egui::Rect {
    state.agent.shown_rect.unwrap_or_else(|| ui.clip_rect())
}

/// What a card says: the question, the answers, whose colour it is drawn in, and the way out.
struct Card<'a> {
    accent: egui::Color32,
    heading: &'a str,
    offers: &'a [Offer],
    /// Whether several answers may be chosen at once.
    multiple: bool,
    /// Whether the answer is written rather than picked.
    free_text: bool,
    /// The label of the way out of a question whose answers a person wants none of.
    refusal: &'a str,
    /// What the pointer says when it rests on the way out.
    refusal_hint: &'a str,
}

/// The agent waiting for a person, drawn as one card.
///
/// Both kinds of waiting look the same — a permission and a choice among variants are the
/// same event from the panel's side: the agent has stopped and only a person can start it
/// again. Two shapes for one situation would make a person learn both.
///
/// `room` is the panel's own rect — what is on screen — and not what egui offers as the
/// available space. In a dock the two are not the same: the available width is the room the
/// panel *could* be given, which is wider than the panel is drawn, and a card laid out to it
/// comes out wider than the panel, taking the refusal, which is right aligned, off the edge
/// with it.
///
/// Returns the answer when one was given — `Some(Some(values))` for the answers picked,
/// `Some(None)` for a refusal — and the rect the card was drawn in.
fn waiting_card(
    ui: &mut Ui,
    room: egui::Rect,
    card: &Card<'_>,
    picked: &mut Vec<String>,
    typed: &mut String,
    wants_focus: &mut bool,
) -> (Option<Option<Vec<String>>>, egui::Rect) {
    // Two points are taken off as well as the padding: the frame's own outline.
    let width = (room.width() - 2.0 * CARD_PAD - 2.0).max(80.0);
    // How much of the panel the card may take: a share of it, so that the conversation stays
    // visible — but never more than is left under the rows drawn before the card, and never so
    // little that a couple of answers do not show.
    let floor = CARD_REFUSAL + CARD_GAP + 2.0 * (CARD_MARGIN + CARD_OUTLINE) + 2.0 * CARD_ROW;
    let allowed = (room.height() * CARD_SHARE).max(floor);
    // Never taller than the room the panel has for it: a card that outgrows the room is a card whose
    // answers are drawn past the bottom edge, where egui clips them and they take no click. A card
    // with more answers than fit scrolls them (`agent-question` below).
    let window = allowed
        .min(ui.available_height())
        .min(room.height())
        .max(CARD_MARGIN * 2.0);

    let mut chosen = None;
    // The colours of the card come from the theme, like every other frame of a block in this
    // window: drawn in a fixed shade of grey, the words on it are dark on dark the moment the
    // theme is light.
    let frame = egui::Frame::group(ui.style())
        .stroke(egui::Stroke::new(
            CARD_OUTLINE,
            ui.visuals().widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(CARD_PAD as i8, CARD_MARGIN as i8))
        .show(ui, |ui| {
            // The card is as wide as the panel: a question that stops halfway across leaves
            // the eye to work out where it ends.
            ui.set_width(width);
            // Wrapped, not on one line: the agent's question is a sentence, and it has to
            // fit inside the card rather than run out of the panel's edge.
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("\u{25c6}").color(card.accent).small());
                ui.label(
                    egui::RichText::new(card.heading)
                        .color(card.accent)
                        .strong(),
                );
            });
            ui.add_space(CARD_GAP);
            // What is left for the answers, from what the heading took: the refusal row and
            // the frame's own margins are known, the heading is not.
            let taken = ui.min_rect().height() + CARD_GAP;
            let answers = (window
                - taken
                - CARD_REFUSAL
                - CARD_GAP
                - 2.0 * (CARD_MARGIN + CARD_OUTLINE)
                - CARD_SLACK)
                .max(CARD_ROW);
            // The answers scroll in a window of their own; the heading and the refusal stay
            // where they are, because the refusal is the way out of a question a person
            // wants none of the answers to, and the way out has to be on screen.
            //
            // The scroll area is named. An unnamed one takes its id from the ui it is drawn
            // in, and the conversation's scroll area is drawn in the same ui: two of them
            // under one id share their state and egui, in a debug build, draws a red box and
            // a `\u{1f525} ID clash` over both.
            if card.free_text {
                // Nothing to choose between: the answer is written, and `Enter` answers the
                // question the way it sends a message in the field under the conversation.
                let here = egui::Id::unique("agent-answer");
                // The key is read before the field is drawn: a field of one line hands the focus
                // back on `Enter`, and by the time it has drawn itself the key is spent.
                let answered =
                    ui.memory(|memory| memory.has_focus(here)) && plain_key(ui, egui::Key::Enter);
                let field = ui.add(
                    egui::TextEdit::singleline(typed)
                        .id(here)
                        .hint_text("Write the answer\u{2026}")
                        .desired_width(width),
                );
                if *wants_focus {
                    if field.has_focus() {
                        *wants_focus = false;
                    } else {
                        field.request_focus();
                        ui.ctx().request_repaint();
                    }
                }
                let written = typed.trim().to_owned();
                let pressed = ui
                    .add_enabled(
                        !written.is_empty(),
                        Button::new("Answer")
                            .variant(ButtonVariant::Default)
                            .size(ButtonSize::Xs),
                    )
                    .clicked();
                if !written.is_empty() && (pressed || answered) {
                    chosen = Some(Some(vec![written]));
                }
                ui.add_space(2.0);
            }
            if !card.free_text {
                egui::ScrollArea::vertical()
                    .id_salt("agent-question")
                    .max_height(answers)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(width);
                        for offer in card.offers {
                            // One line each, whatever the answer's length: the reasons for three
                            // answers and for thirty differ by nothing else in the panel, and the
                            // whole text is a pointer's rest away. Answers that wrap make a card
                            // as tall as the panel for no answer's sake.
                            // When several may be chosen, an answer is a switch rather than a
                            // button: pressing one leaves the question open, because the answer
                            // is the set of them.
                            let answer = if card.multiple {
                                let picked_already =
                                    picked.iter().any(|value| value == &offer.value);
                                egui::Button::selectable(picked_already, &offer.title)
                            } else {
                                egui::Button::new(&offer.title)
                            };
                            let answer = answer
                                .min_size(egui::vec2(width, 26.0))
                                .corner_radius(5)
                                .wrap_mode(egui::TextWrapMode::Truncate);
                            if ui.add(answer).on_hover_text(&offer.hint).clicked() {
                                if card.multiple {
                                    if let Some(at) =
                                        picked.iter().position(|value| value == &offer.value)
                                    {
                                        picked.remove(at);
                                    } else {
                                        picked.push(offer.value.clone());
                                    }
                                } else {
                                    chosen = Some(Some(vec![offer.value.clone()]));
                                }
                            }
                            ui.add_space(3.0);
                        }
                    });
            }
            ui.add_space(2.0);
            // The row is given the height of the button and no more. `with_layout` is handed
            // the whole available size and starts its child at the top of it, so a
            // right-aligned row left to itself stretches the card to the bottom of the panel
            // — the card would be as tall as the panel whatever it held.
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), CARD_REFUSAL),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if ui
                        .add(
                            Button::new(card.refusal)
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs),
                        )
                        .on_hover_text(card.refusal_hint)
                        .clicked()
                    {
                        chosen = Some(None);
                    }
                    // Several answers are gathered first and sent together: one click cannot
                    // mean "these, and also those".
                    if card.multiple {
                        let ready = !picked.is_empty();
                        let hint = if ready {
                            format!("the agent is told: {}", picked.join(", "))
                        } else {
                            "pick at least one answer first".to_owned()
                        };
                        let send = ui
                            .add_enabled(
                                ready,
                                Button::new("Answer")
                                    .variant(ButtonVariant::Default)
                                    .size(ButtonSize::Xs),
                            )
                            .on_hover_text(hint);
                        if send.clicked() {
                            chosen = Some(Some(picked.clone()));
                        }
                    }
                },
            );
        });
    (chosen, frame.response.rect)
}

/// The variants the agent offers, when it is waiting for one to be picked.
///
/// ACP calls this an elicitation: the agent cannot decide which way to go and asks the
/// person. What goes back is the variant's *value*; the title is for the person, and the
/// two are often not the same word.
fn choice(ui: &mut Ui, state: &mut AppState) {
    let Some((_, request)) = &state.agent.choice else {
        return;
    };
    let heading = request.title().to_owned();
    let offers: Vec<Offer> = request
        .options
        .iter()
        .map(|option| Offer {
            value: option.value.clone(),
            title: option.title.clone(),
            hint: if option.value == option.title {
                option.title.clone()
            } else {
                format!("{}\nthe agent is told: {}", option.title, option.value)
            },
        })
        .collect();
    // What the card may use: the panel less the foot under it — the field and its row come after the
    // card, and a card drawn to the whole panel would push them both past the edge.
    let foot = state.agent.field_rect.map_or(60.0, |rect| {
        rect.height() + ui.spacing().interact_size.y + 6.0
    });
    let panel = room_of(state, ui);
    let room = egui::Rect::from_min_max(panel.min, egui::pos2(panel.max.x, panel.max.y - foot));
    let multiple = request.multiple;
    let (answer, drawn) = waiting_card(
        ui,
        room,
        &Card {
            accent: CHOOSING,
            heading: &heading,
            offers: &offers,
            multiple,
            free_text: request.free_text,
            refusal: "None of these",
            refusal_hint: "the agent is told you wanted none of them",
        },
        &mut state.agent.picked,
        &mut state.agent.card_text,
        &mut state.agent.card_wants_focus,
    );
    state.agent.card_rect = Some(drawn);
    if let Some(answer) = answer {
        state.agent.answer_choice(answer);
    }
}

/// The models on offer, folded by provider, in a layer above the button that opened it.
///
/// It is its own area rather than a menu popup: a popup is laid out inside the rect it
/// measured on an earlier frame, and a scroll area that shrinks to that rect clips its own
/// last row — an entry that is on screen and yet takes no click. An area whose rectangle is
/// its content's own grows upward from the button and is drawn in full.
///
/// The rectangle is capped by `limit` and the rest scrolls, which is the whole point: an
/// agent wired to several providers offers more models than a panel can show.
fn models(ui: &mut Ui, state: &mut AppState) {
    let Some(anchor) = state.agent.model_button else {
        return;
    };
    if !state.agent.models_open || state.agent.models.is_empty() {
        return;
    }
    let choices = crate::agent::grouped(&state.agent.models);
    let mut asked = None;
    let mut chosen = false;
    // Never more than part of the window: a list that grew to fill it would cover the
    // conversation it belongs to.
    let limit = (ui.ctx().content_rect().height() * 0.4).max(120.0);
    // The box is given its height instead of asking for one. A scroll area reports the
    // height it was given, so a layer that sized itself from its content would shrink by
    // a row on every frame until its last entry fell outside — visible, and unclickable.
    // Counting the rows once settles it: the box is as tall as the rows are, up to the
    // cap, and only what is past the cap scrolls.
    let rows = choices
        .iter()
        .map(|(provider, group)| group.len() + usize::from(provider.is_some()))
        .sum::<usize>();
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    let margins = ui.spacing().menu_margin.sum().y;
    let height = (rows as f32 * row + margins).min(limit);
    let area = egui::Area::new(egui::Id::unique("agent-model-list"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(egui::pos2(anchor.left(), anchor.top() - 4.0))
        .default_size(egui::vec2(240.0, height))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(220.0);
                ui.set_min_height(height);
                egui::ScrollArea::vertical()
                    .id_salt("model-list")
                    .max_height(height)
                    .show(ui, |ui| {
                        for (provider, group) in &choices {
                            if let Some(provider) = provider {
                                egui::CollapsingHeader::new(provider)
                                    .id_salt(("provider", provider))
                                    .default_open(true)
                                    .show(ui, |ui| {
                                        for option in group {
                                            if pick(
                                                ui,
                                                option,
                                                state.agent.current_model.as_deref(),
                                                &mut asked,
                                            ) {
                                                chosen = true;
                                            }
                                        }
                                    });
                            } else {
                                for option in group {
                                    if pick(
                                        ui,
                                        option,
                                        state.agent.current_model.as_deref(),
                                        &mut asked,
                                    ) {
                                        chosen = true;
                                    }
                                }
                            }
                        }
                    });
            });
        });
    // Choosing ends the visit, and so does a click anywhere else or Escape — the way a
    // menu behaves, without a menu's sizing.
    // The click that opened the list is on the button, not "somewhere else": without
    // saying so, the list would shut on the very frame it opened.
    let clicked_outside = ui.input(|input| input.pointer.any_click())
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| !area.response.rect.contains(pos) && !anchor.contains(pos));
    if chosen || clicked_outside || ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        state.agent.models_open = false;
    }
    if let Some(asked) = asked {
        state.agent.set_model(&asked);
    }
}

/// The conversations this project kept, in a layer above the button that asked for them.
///
/// Drawn like the list of models, for the same reasons: an area of its own rather than a popup (a
/// popup is laid out inside the rectangle it measured on an earlier frame and clips its own last
/// row — an entry on screen that takes no click), a box as tall as its rows up to a cap, and a
/// close on a choice, on a click elsewhere or on Escape.
fn sessions(ui: &mut Ui, state: &mut AppState) {
    let Some(anchor) = state.agent.sessions_button else {
        return;
    };
    if !state.agent.sessions_open {
        return;
    }
    // What a row says: the name the agent gave the conversation, or its id when it named none,
    // and when it was last touched. The id is what a choice hands back.
    let mut rows: Vec<(String, String, String)> = state
        .agent
        .sessions
        .iter()
        // Only the conversations of this project, unless a person asked to see the whole of the
        // agent's answer: the agent serves every project, and its answer says nothing about which
        // conversations are this one's — the project's own record does.
        .filter(|session| {
            state.agent.all_sessions
                || state
                    .agent
                    .session_ids
                    .as_ref()
                    .is_some_and(|ids| ids.contains(&session.id))
        })
        .map(|session| {
            // The name a person gave the conversation, or the one the agent chose — which is the
            // first thing that was said in it, often not what it turned out to be about.
            let given = session
                .title
                .clone()
                .filter(|title| !title.trim().is_empty());
            (
                session.id.clone(),
                state.agent.session_name(&session.id, given.as_deref()),
                session.updated_at.clone().unwrap_or_default(),
            )
        })
        .collect();
    // The conversation that is answering is always offered, even when the agent left it out of its
    // own list. Hermes lists a conversation only once it has history (`acp_adapter/session.py`:
    // `if not s.history … continue`, and a stored one needs messages), so the one that was just
    // opened — the one a person is most likely to look for — is missing until something has been
    // asked in it.
    if let Some(current) = state.agent.session.clone()
        && !rows.iter().any(|(id, _, _)| id == &current)
    {
        // The name a person gave it, if any: "this conversation" is the stand-in for a conversation
        // that has no name yet, not a name that overrides the one it was given — a rename of the
        // conversation in front looked like nothing had happened.
        let label = state
            .agent
            .session_names
            .get(&current)
            .cloned()
            .unwrap_or_else(|| "this conversation".to_owned());
        rows.insert(0, (current, label, String::new()));
    }
    let mut chosen: Option<String> = None;
    // The row that shows the whole of the agent's answer, or takes it away again.
    let mut toggle_all = false;
    // The row being renamed, the name that has been typed for it, and whether the person gave up:
    // the list is drawn from a borrow of the panel's state, so what is typed is kept here and given
    // back at the end of the frame.
    let mut renaming: Option<(String, String)> = state.agent.session_rename.clone();
    let mut renamed: Option<(String, String)> = None;
    let mut given_up = false;
    // A rename that has just begun takes the keyboard: the person pressed the button to type, and
    // making them click the field first is a step nobody asked for.
    let rename_started = state.agent.session_rename.is_none() && renaming.is_some();
    // Never more than part of the window: a list that grew to fill it would cover the
    // conversation it belongs to.
    // Half the window rather than a strip: a person looking for yesterday's conversation scrolls
    // through a list, and a short window made even a list of fifty look like a handful.
    let limit = (ui.ctx().content_rect().height() * 0.5).max(160.0);
    // The width comes from the window, never from the content. Measuring a row by
    // `ui.available_width()` inside the scroll area fed the area its own width back: every frame
    // the rows grew a little, the content grew with them, and the names slid off to the right as
    // soon as the pointer made the panel redraw.
    let width = (ui.ctx().content_rect().width() * 0.34).clamp(280.0, 520.0);
    // Two rows are not rows of the list: the count at the top, so the number is not hidden by the
    // cap, and the switch to the whole of the agent's answer at the bottom.
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    let margins = ui.spacing().menu_margin.sum().y;
    let height = ((rows.len() + 2) as f32 * row + margins).min(limit);
    let area = egui::Area::new(egui::Id::unique("agent-session-list"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(egui::pos2(anchor.left(), anchor.top() - 4.0))
        .default_size(egui::vec2(width, height))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(width);
                ui.set_min_height(height);
                egui::ScrollArea::vertical()
                    .id_salt("session-list")
                    .max_height(height)
                    .show(ui, |ui| {
                        // How many there are, and that there are more than fit: a list is not read
                        // as "these are all of them" when the count says otherwise.
                        let counted = if state.agent.sessions_loading {
                            format!("looking\u{2026} {} so far", rows.len())
                        } else {
                            format!("{} conversations", rows.len())
                        };
                        ui.weak(counted);
                        ui.separator();
                        if rows.is_empty() {
                            ui.weak(if state.agent.sessions_loading {
                                "looking for conversations\u{2026}"
                            } else {
                                "no other conversation of this project"
                            });
                        }
                        let row_height = row - ui.spacing().item_spacing.y;
                        for (id, title, when) in &rows {
                            // The conversation that is answering is shown as taken: a click that
                            // would change nothing is not offered.
                            let current = state.agent.session.as_deref() == Some(id.as_str());
                            // A row being renamed becomes a field, in the row itself: the name is
                            // typed where the name is, so nothing jumps and no dialog opens.
                            if renaming
                                .as_ref()
                                .is_some_and(|(being_renamed, _)| being_renamed == id)
                            {
                                let draft =
                                    &mut renaming.as_mut().expect("the row is being renamed").1;
                                let room = (ui.available_width() - 120.0).max(120.0);
                                let field = ui.add_sized(
                                    egui::vec2(room, row_height),
                                    egui::TextEdit::singleline(draft)
                                        .hint_text("a name for this conversation"),
                                );
                                // The field keeps the keyboard while it is open: the message field
                                // below takes it back the moment it is free, and a name typed into
                                // the message field is a name sent to the agent.
                                if !field.has_focus() {
                                    field.request_focus();
                                }
                                let _ = rename_started;
                                // `Enter` in a single-line field does not take the focus away, and
                                // the panel below reads the key as "send the message": it is taken
                                // here, so that the name is kept and nothing is sent. `Escape` is
                                // taken the same way — it means "not now", not "close the list".
                                let enter = ui.input_mut(|input| {
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                                });
                                let escape = ui.input_mut(|input| {
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                                });
                                let saved =
                                    ui.button("save").clicked() || (field.has_focus() && enter);
                                if saved {
                                    renamed = Some((id.clone(), draft.clone()));
                                } else if escape || ui.button("cancel").clicked() {
                                    given_up = true;
                                }
                                continue;
                            }
                            // The row says the name the conversation is known by; the id and the
                            // date are in the hint, where they are read when wanted and take no
                            // room when they are not.
                            // The hint says which conversation this is and where it was had:
                            // the list now holds every surface, and the id alone does not tell a
                            // person whether it is the one they remember.
                            let mut hint = id.clone();
                            if let Some(where_it_lives) = state
                                .agent
                                .sessions
                                .iter()
                                .find(|session| session.id == *id)
                                .and_then(|session| session.cwd.clone())
                            {
                                hint.push_str(&format!("  ·  {where_it_lives}"));
                            }
                            if !when.is_empty() {
                                hint.push_str(&format!("  ·  {when}"));
                            }
                            // One row per conversation: the name to pick it by, and the way to
                            // rename it, side by side. Stacking them made every row two rows tall,
                            // and a click aimed at the name landed on the button beside it.
                            ui.horizontal(|ui| {
                                let room = 56.0;
                                // Measured against the list, not against what is inside it.
                                let wide = (width - room - 16.0).max(80.0);
                                let button = ui
                                    .add_enabled(
                                        !current,
                                        egui::Button::new(title.clone())
                                            .min_size(egui::vec2(wide, row_height)),
                                    )
                                    .on_hover_text(hint);
                                if button.clicked() {
                                    chosen = Some(id.clone());
                                }
                                // Renaming is offered on every row, the one in front included: a
                                // name a person cannot change is a name they are stuck with.
                                let rename = ui
                                    .add_sized([room, row_height], egui::Button::new("rename"))
                                    .on_hover_text("Give this conversation a name of your own");
                                if rename.clicked() {
                                    renaming = Some((
                                        id.clone(),
                                        state
                                            .agent
                                            .session_names
                                            .get(id)
                                            .cloned()
                                            .unwrap_or_default(),
                                    ));
                                }
                            });
                        }
                        // The whole of the agent's answer is a row away, never the default: a list
                        // of every conversation of every project is not a list of this one's, and a
                        // conversation nobody can reach is the other wrong answer.
                        ui.separator();
                        let others = state
                            .agent
                            .sessions
                            .iter()
                            .filter(|session| {
                                !state
                                    .agent
                                    .session_ids
                                    .as_ref()
                                    .is_some_and(|ids| ids.contains(&session.id))
                            })
                            .count();
                        let said = if state.agent.all_sessions {
                            "only this project's conversations".to_owned()
                        } else if others == 0 {
                            "all of the agent's conversations".to_owned()
                        } else {
                            format!("all of the agent's conversations (+{others})")
                        };
                        let switch = ui.add(
                            egui::Label::new(egui::RichText::new(said).weak())
                                .sense(egui::Sense::click()),
                        );
                        if switch.clicked() {
                            toggle_all = true;
                        }
                    });
            });
        });
    // Choosing ends the visit, and so does a click anywhere else or Escape — the way a menu
    // behaves, without a menu's sizing. The click that opened the list is on the button, not
    // "somewhere else": without saying so, the list would shut on the very frame it opened.
    let clicked_outside = ui.input(|input| input.pointer.any_click())
        && ui
            .ctx()
            .pointer_interact_pos()
            .is_some_and(|pos| !area.response.rect.contains(pos) && !anchor.contains(pos));
    if chosen.is_some() || clicked_outside || ui.input(|input| input.key_pressed(egui::Key::Escape))
    {
        state.agent.sessions_open = false;
    }
    // What was typed is given back: the draft while it is being typed, the name when it is kept,
    // nothing when the person gave up.
    if let Some((id, name)) = renamed {
        state.agent.rename_session(&id, &name);
    } else if given_up {
        state.agent.session_rename = None;
    } else {
        state.agent.session_rename = renaming;
    }
    if toggle_all {
        state.agent.all_sessions = !state.agent.all_sessions;
    }
    if let Some(id) = chosen {
        state.agent.switch_session(&id);
    }
}

/// The line under the conversation: how long the turn takes, which model answers, how
/// hard it is thinking, and how much of its window is spent.
///
/// Everything here is read from the agent and never guessed: an agent that says nothing
/// about its context window gets a dash, not an invented number. The two choices are
/// menus rather than labels because a model or a level that cannot be changed is a fact
/// about the agent, and one that can is a decision about the answer being written.
fn status(ui: &mut Ui, state: &mut AppState) {
    // One row, always. A wrapped row is a second row, and the second row is the height of the
    // panel's foot, which belongs to the field alone — and a row that wraps is a row that grows
    // by itself: the moment a figure in it gains a character, the timer does that several times
    // a second, the row comes out a line taller, and the panel is repainted only when something
    // moves. That is the foot growing while the mouse is moved. What does not fit is left out,
    // with an ellipsis saying so: a fact that is off the edge and a fact not drawn are the same
    // fact, and only one of them costs the conversation a line.
    let mut dropped = false;
    let row = ui.horizontal(|ui| {
        'facts: {
            let elapsed = match state.agent.elapsed() {
                Some(took) => format!("⏱ {}", clock_time(took)),
                None => "⏱ —".to_owned(),
            };
            if !room_for(ui, &elapsed) {
                dropped = true;
                break 'facts;
            }
            ui.label(elapsed);
            // A copy nobody is told about is a copy nobody trusts: the words went into the clipboard when
            // the left button came up, and the panel says so for a few seconds after.
            if let Some((count, when)) = state.agent.copied {
                if when.elapsed() < Duration::from_secs(3) {
                    let said = if count == 0 {
                        "Скопировано в буфер".to_owned()
                    } else {
                        format!("Скопировано: {count} знаков")
                    };
                    if room_for(ui, &said) {
                        ui.label(said);
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                } else {
                    state.agent.copied = None;
                }
            }
            if state.agent.busy {
                // A running timer has to be repainted to move, and the panel is otherwise
                // idle while an answer is coming.
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            ui.separator();

            let model = state.agent.current_model.clone();
            if !room_for(ui, "model — a model name") {
                dropped = true;
                break 'facts;
            }
            if state.agent.models.is_empty() {
                ui.weak("model —");
            } else {
                let shown = model
                    .as_deref()
                    .and_then(|id| {
                        state
                            .agent
                            .models
                            .iter()
                            .find(|model| model.id == id)
                            .map(|model| model.name.clone())
                    })
                    .unwrap_or_else(|| "model —".to_owned());
                // A button rather than a combo box: the name of the model is then part of the
                // button's own text, so it is on screen and readable, not only inside a list
                // that has to be opened to find out what is answering. The list itself is
                // drawn by `models`, above this line.
                let button = ui
                    .button(format!("{shown} ▾"))
                    .on_hover_text("Choose the model that answers");
                state.agent.model_button = Some(button.rect);
                if button.clicked() {
                    state.agent.models_open = !state.agent.models_open;
                }
            }
            ui.separator();

            // How hard the model thinks. The agent names the levels it has — ACP carries them
            // as a setting of its own, `thought_level`, and Hermes' are none, minimal, low,
            // medium, high, xhigh, max and ultra. An agent that offers no such setting gets a
            // button that says so rather than a menu of levels it would refuse: Hermes 0.22.5
            // over ACP offers only the edit policy, and there the level belongs to the model
            // in the Hermes profile.
            if !room_for(ui, "thinking — a level") {
                dropped = true;
                break 'facts;
            }
            match crate::agent::thought_level(&state.agent.options) {
                Some(option) => {
                    let config = option.id.clone();
                    let current = option.current.clone();
                    let choices = option.choices.clone();
                    let shown = option.current_name().unwrap_or_else(|| option.name.clone());
                    let mut asked = None;
                    ui.menu_button(format!("{shown} ▾"), |ui| {
                        for choice in &choices {
                            let chosen = current.as_deref() == Some(choice.value.as_str());
                            if ui.selectable_label(chosen, &choice.name).clicked() && !chosen {
                                asked = Some(choice.value.clone());
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text(format!("{}: what the agent offers here", option.name));
                    if let Some(asked) = asked {
                        state.agent.set_setting(&config, &asked);
                    }
                }
                None => {
                    ui.add_enabled(false, egui::Button::new("thinking —"))
                    .on_disabled_hover_text(
                        "this agent does not offer a level of thinking over ACP; Hermes sets it \
                         for a model in its own profile (agent.reasoning_overrides)",
                    );
                }
            }
            ui.separator();

            // What the agent may do without asking: ACP's modes, which are the edit policy and
            // never a level of thinking.
            let mode = state.agent.current_mode.clone();
            if !room_for(ui, "mode — a mode name") {
                dropped = true;
                break 'facts;
            }
            let permissions: Vec<_> = state.agent.modes.clone();
            if permissions.is_empty() {
                ui.weak("mode —");
            } else {
                let shown = mode
                    .as_deref()
                    .and_then(|id| {
                        permissions
                            .iter()
                            .find(|mode| mode.id == id)
                            .map(|mode| mode.name.clone())
                    })
                    .unwrap_or_else(|| "mode —".to_owned());
                let choices = permissions.clone();
                let mut asked = None;
                ui.menu_button(format!("{shown} ▾"), |ui| {
                    for option in &choices {
                        let chosen = mode.as_deref() == Some(option.id.as_str());
                        if ui.selectable_label(chosen, &option.name).clicked() && !chosen {
                            asked = Some(option.id.clone());
                            ui.close();
                        }
                    }
                });
                if let Some(asked) = asked {
                    state.agent.set_mode(&asked);
                }
            }
            // What is left on the agent's account, in its provider's own words: the figure here, the
            // whole block on hover. It comes before `ctx` on purpose: the combined limits figure is
            // wider than the old balance and at a normal window width it is what the row would drop
            // first — the account's allowance is the fact a person came to this row to read.
            let credits = state.agent.credits_of_the_model();
            let limits = state.agent.limits_of_the_model();
            let spoke = state.agent.usage.is_some();
            let elsewhere = state.agent.account_elsewhere();
            // What is left on the account: the windows in one figure, and the money beside them in
            // brackets when the provider reports both; a provider with only one shows that one.
            let figure = crate::credits::account_figure(&limits, credits.as_deref());
            let said = figure.clone().unwrap_or_else(|| "$\u{2014}".to_owned());
            if figure.is_some() || elsewhere || spoke {
                ui.separator();
                if !room_for(ui, &said) {
                    dropped = true;
                    break 'facts;
                }
                match &figure {
                    Some(figure) => {
                        ui.label(figure).on_hover_text(account_tip(state));
                    }
                    // The agent handed over the accounting of another provider: the figure is not
                    // the money of this model, and the lines on hover say whose it is.
                    None if elsewhere => {
                        ui.weak(&said).on_hover_text(elsewhere_tip(state));
                    }
                    // The agent spoke of the session and said nothing about its account: said in a
                    // word, because a figure that is absent cannot be told from one on its way.
                    None => {
                        ui.weak(&said).on_hover_text(
                            "The account: unknown - the agent has said nothing about it",
                        );
                    }
                }
            }
            ui.separator();

            let usage_text = match state.agent.context_usage() {
                Some(usage) => match usage.window {
                    // A percentage of nothing is not a number; without a window only the count is
                    // shown.
                    Some(window) if window > 0 => format!(
                        "ctx {}% of {}",
                        (usage.used.saturating_mul(100) / window).min(100),
                        short_tokens(window)
                    ),
                    _ => format!("ctx {} tokens", short_tokens(usage.used)),
                },
                None => "ctx —".to_owned(),
            };
            if !room_for(ui, &usage_text) {
                dropped = true;
                break 'facts;
            }
            match state.agent.context_usage() {
                Some(usage) => {
                    let text = match usage.window {
                        // A percentage of nothing is not a number; without a window only the
                        // count is shown.
                        Some(window) if window > 0 => format!(
                            "ctx {}% of {}",
                            (usage.used.saturating_mul(100) / window).min(100),
                            short_tokens(window)
                        ),
                        _ => format!("ctx {} tokens", short_tokens(usage.used)),
                    };
                    ui.label(text);
                }
                None => {
                    ui.weak("ctx —");
                }
            }
            if dropped {
                // The row is one row: what was left out is said by a mark in it, never by a
                // second row under it.
                ui.weak("\u{2026}");
            }
        }
    });
    state.agent.status_rect = Some(row.response.rect);
}

/// What the account's tooltip says: the provider's own lines, as they arrived, and a word about their
/// age when the agent warns they are old. Nothing is paraphrased, so a provider nobody has written code
/// for yet is still read correctly by the person looking at it.
fn account_tip(state: &AppState) -> String {
    let mut tip = "The agent's account, in its provider's own words:".to_owned();
    for line in &state.agent.credits_lines {
        tip.push('\n');
        tip.push_str(line);
    }
    if state.agent.credits_stale {
        tip.push_str("\n(the agent says these may be out of date)");
    }
    tip
}

/// What the account tooltip says when the block belongs to another provider: whose money the lines
/// are, and then the lines themselves — the figure is not shown, and nothing the agent said is lost.
fn elsewhere_tip(state: &AppState) -> String {
    let owner = crate::credits::named_provider(&state.agent.credits_lines)
        .or(state.agent.credits_provider.as_deref())
        .unwrap_or("another provider");
    let mut tip = format!(
        "The account: not this model — the agent sent the accounting of {owner}, and the provider of \
         this model has said nothing about its balance."
    );
    tip.push_str("\n\n");
    tip.push_str(&account_tip(state));
    tip
}

/// Whether a fact of this shape has room in the row that is left, measured the way egui will
/// draw it, with a margin for the padding a button adds around its text.
fn room_for(ui: &Ui, text: &str) -> bool {
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let width = ui
        .painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::FontId::proportional(height),
            egui::Color32::PLACEHOLDER,
        )
        .size()
        .x;
    // The padding of a button, the separator that follows it, and the ellipsis that may have to
    // come after everything: a fact that fits exactly is a fact that pushes the mark off.
    ui.available_width() >= width + 46.0
}

/// Tokens, small enough to read at a glance: `4200`, `42k`, `1.2M`.
fn short_tokens(tokens: u64) -> String {
    if tokens < 10_000 {
        tokens.to_string()
    } else if tokens < 1_000_000 {
        format!("{}k", tokens / 1000)
    } else {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    }
}

/// The command that starts the agent, the menu that fills it in, and the buttons.
///
/// The command is a field and not a label: an ACP agent is any program that speaks the
/// protocol, and the list of them is never complete. The menu writes a command into the
/// field — choosing `Hermes` fills in `hermes acp` — and the field is what runs.
fn header(ui: &mut Ui, state: &mut AppState) {
    let header_height = f32::from(
        state
            .config
            .header_height
            .clamp(ide_core::HEADER_HEIGHT_MIN, ide_core::HEADER_HEIGHT_MAX),
    );
    // A status that does not fit the row is drawn under it, on as many lines as it needs. The
    // refusal an agent answers a project with is a paragraph, and a paragraph laid out in a row
    // runs past the edge of the window: the end of it is a fact nobody can read.
    let mut under: Option<String> = None;
    super::top_band(ui, header_height, |ui| {
        ui.horizontal_centered(|ui| {
            let chosen = state
                .agent
                .chosen
                .clone()
                .unwrap_or_else(|| "no agent".to_owned());
            let mut named = chosen.clone();
            let choice = egui::ComboBox::from_id_salt("agent-choice")
                .selected_text(chosen.clone())
                .show_ui(ui, |ui| {
                    for agent in &state.agent.registry.agents {
                        ui.selectable_value(&mut named, agent.name.clone(), &agent.name);
                    }
                });
            // The combo has no visible label of its own, so its accessible name is set here:
            // without a name a screen reader sees a nameless box, and the test harness refuses it.
            choice.response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Agent");
                info.current_text_value = Some(chosen.clone());
                info
            });
            if named != chosen {
                // Another agent is another conversation, and the one chosen is opened at once.
                state.agent.switch_agent(&named);
            }

            // The button says what the panel is doing, not only what a process is doing: between one
            // attempt of the reconnect loop and the next there is no process, and `Start` sitting there
            // was a button that could only begin the same broken attempt again.
            let in_hand = state.agent.in_hand();
            let label = if in_hand { "Stop" } else { "Start" };
            let start_variant = if in_hand {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Default
            };
            if ui
                .add(
                    Button::new(label)
                        .variant(start_variant)
                        .size(ButtonSize::Xs),
                )
                .on_hover_text("Start the agent, or stop it and the attempts to bring it back")
                .clicked()
            {
                if in_hand {
                    state.agent.stop();
                    state.agent.status = "stopped".to_owned();
                } else {
                    state.agent.start();
                }
            }
            let running = state.agent.running();
            let sessions_button = ui
                .add_enabled(
                    running,
                    Button::new("Sessions")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs),
                )
                .on_hover_text("Move to another conversation this project kept");
            state.agent.sessions_button = Some(sessions_button.rect);
            if sessions_button.clicked() {
                state.agent.open_sessions();
            }
            if ui
                .add(
                    Button::new("New session")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Xs),
                )
                .on_hover_text("Forget the conversation this project kept and start a fresh one")
                .clicked()
            {
                state.agent.new_session();
            }
            if ui
                .add_enabled(
                    !running,
                    Button::new("Remember")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Xs),
                )
                .on_hover_text("Write this command into agents.toml")
                .clicked()
            {
                state.agent.remember();
            }
            ui.separator();
            if state.agent.connecting {
                // The steps of a start, and a mark that moves: the step says what is happening,
                // and the moving mark is the proof that it still is. A line that sits still
                // while a real agent takes its time to answer looks like a hang.
                let phase = state.agent.connecting_step();
                let dots = match (ui.input(|input| input.time) * 2.0) as usize % 3 {
                    0 => "\u{2026}",
                    1 => "..",
                    _ => ".",
                };
                let said = format!("{phase}{dots}");
                if room_for(ui, &said) {
                    ui.weak(said);
                } else {
                    under = Some(said);
                }
            } else {
                // The line of a turn in flight has to move, and to say the one thing the panel can see
                // of a long silence: how long it has been. A row sitting at `answering…` while the agent
                // is quiet for minutes is what a hang looks like, which is the whole complaint this
                // answers. The repaint is asked for here too, where the line is drawn, so that a window
                // too narrow for the facts row still counts.
                let saying = state.agent.saying();
                if state.agent.busy {
                    ui.ctx().request_repaint_after(Duration::from_millis(200));
                }
                if room_for(ui, &saying) {
                    ui.weak(saying);
                } else {
                    under = Some(saying);
                }
            }
        });
    });
    if let Some(said) = under {
        // The full width of the panel and as many lines as the words need: a status that runs
        // off the right edge is a status nobody can read to the end.
        let drawn = ui.add(egui::Label::new(egui::RichText::new(said).weak()).wrap());
        #[cfg(test)]
        {
            state.agent.status_line_rect = Some(drawn.rect);
        }
        #[cfg(not(test))]
        let _ = drawn;
    }
    // The row of the name and the command is the desk the agent is set up at; a running
    // agent is not being set up — the fields are read-only then anyway — and the strip is
    // only a row the conversation did not ask for. It comes back when the agent stops,
    // because that is when the next setup happens. There is no separate field for the
    // terminal: the terminal belongs to the agent, and the editor only has to say where
    // the project is and that files are worked on through it.
    // The row the agent is set up at comes back the moment it is no longer in hand: while it is
    // trying, the command is what is being tried, and it is not edited under the attempt's feet.
    if state.agent.in_hand() {
        ui.add_space(6.0);
        return;
    }
    let in_hand = state.agent.in_hand();
    ui.horizontal(|ui| {
        ui.label("Name");
        let name_width = (ui.available_width() * 0.3).max(60.0);
        ui.add_enabled(
            !in_hand,
            egui::TextEdit::singleline(&mut state.agent.name)
                .hint_text("Hermes")
                .desired_width(name_width),
        )
        .on_hover_text("What the list calls this agent");

        ui.separator();
        ui.label("Command");
        let width = (ui.available_width() - 8.0).max(80.0);
        ui.add_enabled(
            !in_hand,
            egui::TextEdit::singleline(&mut state.agent.command)
                .hint_text("hermes acp")
                .desired_width(width),
        )
        .on_hover_text("The program that speaks ACP, with its arguments");
    });
    ui.add_space(6.0);
}

/// Everything said so far, the newest at the bottom.
///
/// The answer is read as Markdown while it is still arriving: an answer that talks about
/// code without a code block is an answer nobody wants to read twice, and waiting for the
/// turn to end to render it would mean watching plain text turn into prose.
///
/// The reasoning is folded away behind one marker per stretch: it is how the answer was
/// worked out, not the answer, and a panel that pours it into the same column makes the
/// answer harder to find.
fn transcript(ui: &mut Ui, state: &mut AppState) {
    /// How much narrower than the room the words are laid out: the width of the vertical scrollbar
    /// with a point or two of air, so that a wrapped line has somewhere to end.
    const WRAP_SLACK: f32 = 20.0;
    /// The least a column of words is laid out in, however narrow the panel is.
    const WRAP_LEAST: f32 = 120.0;

    let lines = state.agent.transcript.clone();
    let times = state.agent.transcript_times.clone();
    // What the rows below the conversation took last frame, and a line's worth more: the field
    // grows a line at a time, and the room for that line has to be given up on the frame it is
    // typed, not the one after it.
    // The foot's own height is measured now, so nothing is kept back beyond the layout's own gap:
    // a line held for a field that may grow was a line of blank under the last row of the panel.
    let below = state.agent.below + ui.spacing().item_spacing.y;
    // While the agent waits for an answer the card stands under the conversation, so the conversation
    // gives up its floor: the question is what has to be answered, and its answers have to be inside
    // the panel — in a short panel a floor here is exactly the room the answer needs.
    let waiting = state.agent.asking.is_some() || state.agent.choice.is_some();
    let floor = if waiting { 0.0 } else { 60.0 };
    let height = (ui.available_height() - below).max(floor);
    // A right-click is not a reason to lose the selection — nothing but a new drag, or a click that
    // picks nothing out, writes it. The reading itself happens *after* the conversation has been drawn
    // (below): it works from the line rectangles, and the frame before's are stale the moment a line
    // grows — an answer arriving mid-drag moved them under the pointer.
    // A scroll area with nothing to scroll still takes room of its own — a panel left with a card and
    // no room for the conversation must not hand that card a sliver of what the answer needs.
    if height > 0.0 {
        // Read only by the checks (`AgentState::transcript_extent`): a bar a few words wide is
        // easier to measure than to see.
        let shown = egui::ScrollArea::both()
            .id_salt("agent-transcript")
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                // The words wrap a little inside the viewport, never at its very edge: the vertical
                // scrollbar takes its width from that same edge, so an answer laid out to the last
                // point of the room it was given made the conversation grow a horizontal bar a few
                // words wide — on every answer, for nothing. A bar belongs to what is wide on
                // purpose: a code block, a table, a diagram.
                let wrap = (ui.available_width() - WRAP_SLACK).max(WRAP_LEAST);
                ui.set_max_width(wrap);
                // The conversation's words are drawn by egui's own labels (the markdown viewer among
                // them), and the selection is egui's own too, deliberately: it draws the highlight out of
                // the same galleys it hit-tests with, so what is picked out and what sits under the
                // pointer cannot disagree. The panel's own reading of a drag could disagree — it rebuilt
                // the words' layout to find the character under the pointer, and a rebuilt layout is not
                // the one on screen.
                ui.style_mut().interaction.selectable_labels = true;
                for (index, line) in lines.iter().enumerate() {
                    let at = times.get(index).map(String::as_str).unwrap_or("");
                    let _ = ui.allocate_ui(egui::vec2(ui.available_width(), 0.0), |ui| {
                        match line {
                            Line::You(text) => {
                                // The request is a block of its own, square and set in bold: an answer
                                // is read against the question, and the question has to be findable by
                                // looking rather than by reading.
                                // A shade above the panel and square corners, so that the question and
                                // the answer are two things and not one column of words — the shade and
                                // the edge from the theme, against the words of the person, which are
                                // drawn from the theme as well.
                                egui::Frame::group(ui.style())
                                    .corner_radius(0)
                                    .inner_margin(egui::Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        time_label(ui, at);
                                        super::markdown::bold_label_in(
                                            ui,
                                            text,
                                            true,
                                            request_text(ui),
                                        );
                                    });
                                ui.add_space(2.0);
                            }
                            Line::Agent(text) => {
                                ui.horizontal(|ui| {
                                    ui.strong("Agent");
                                    if !at.is_empty() {
                                        ui.add_space(6.0);
                                        time_label(ui, at);
                                    }
                                });
                                // An id of its own per answer, from its place in the conversation:
                                // several answers share the panel's ui, and a Grid under a shared
                                // id is what egui answers with "Second use of GRID ID …" over the
                                // block.
                                //
                                // The body is drawn in `answer_ink`, one step brighter than the theme's
                                // ordinary text: a markdown paragraph lays its glyphs with
                                // `Color32::PLACEHOLDER` sections, and what those glyphs look like is
                                // decided by the text colour of the ui (`epaint/tessellator.rs`: a
                                // placeholder becomes the fallback colour of the shape).
                                // The answer's images are walked in here, on the render frame, before
                                // the renderer could degrade them to alt text (S14): the words come
                                // back as text segments and are drawn by the renderer exactly as
                                // they stood, each under an id of its own place, and every image is
                                // drawn by the corridor an image block takes.
                                let segments = split_answer(text);
                                for (place, segment) in segments.iter().enumerate() {
                                    match segment {
                                        Segment::Text(words) => {
                                            ui.scope(|ui| {
                                                ui.visuals_mut()
                                                    .widgets
                                                    .noninteractive
                                                    .fg_stroke
                                                    .color = answer_ink(ui);
                                                super::markdown::answer(
                                                    ui,
                                                    &mut state.commonmark,
                                                    egui::Id::unique((
                                                        "agent-answer",
                                                        index,
                                                        place,
                                                    )),
                                                    words,
                                                );
                                            });
                                        }
                                        Segment::Image(image) => {
                                            draw_markdown_image(ui, state, image, wrap);
                                        }
                                    }
                                }
                            }
                            Line::Image(image) => {
                                time_label(ui, at);
                                draw_image_line(ui, state, image, wrap);
                            }
                            Line::Thinking(thought) => {
                                // The id is the block's place in the conversation, not the length
                                // of what was thought: a restored conversation holds thoughts of
                                // equal length, and a thought being written changes length with
                                // every chunk — two blocks on one id is what egui draws its warning
                                // box over (red frames over the transcript after a session is
                                // restored, and a box that flickers while an answer streams).
                                time_label(ui, at);
                                egui::CollapsingHeader::new("Thinking…")
                                    .id_salt(("thinking", index))
                                    .default_open(false)
                                    .show(ui, |ui| {
                                        chrome(ui, egui::RichText::new(thought.as_str()).weak());
                                    });
                            }
                            Line::Tool(text) => {
                                let line = if at.is_empty() {
                                    format!("  ↳ {text}")
                                } else {
                                    format!("  {at}  ↳ {text}")
                                };
                                chrome(ui, egui::RichText::new(line).weak());
                            }
                            Line::ToolCall(call) => {
                                // A call with detail under it opens on the click: the header alone
                                // says what was asked, the detail says what it ran and what came
                                // back — and while it runs, how long it has been running, which
                                // is what tells a long command from a hung one.
                                if call.detail.is_empty() {
                                    let line = if at.is_empty() {
                                        format!("  ↳ {}", call.header)
                                    } else {
                                        format!("  {at}  ↳ {}", call.header)
                                    };
                                    chrome(ui, egui::RichText::new(line).weak());
                                } else {
                                    let elapsed = if call.running {
                                        format!(" · {}", elapsed_words(call.started.elapsed()))
                                    } else {
                                        String::new()
                                    };
                                    let label = if at.is_empty() {
                                        format!("  ↳ {}{elapsed}", call.header)
                                    } else {
                                        format!("  {at}  ↳ {}{elapsed}", call.header)
                                    };
                                    // Unindented, so the detail runs the full width of the
                                    // panel: the header keeps its place, and the frame
                                    // below leaves a small margin around the text.
                                    // The salt carries the call's own id, not only
                                    // its place: places renumber when lines are
                                    // inserted, and two headers on one id is what
                                    // egui paints red over the transcript.
                                    egui::CollapsingHeader::new(label)
                                        .id_salt(("tool-call", index, call.id.as_str()))
                                        .default_open(false)
                                        .show_unindented(ui, |ui| {
                                            ui.push_id(
                                                egui::Id::unique((
                                                    "tool-call-detail",
                                                    call.id.as_str(),
                                                )),
                                                |ui| {
                                                    egui::Frame::group(ui.style())
                                                        .fill(detail_fill(ui))
                                                        .stroke(egui::Stroke::new(
                                                            1.0,
                                                            ui.visuals()
                                                                .widgets
                                                                .noninteractive
                                                                .bg_stroke
                                                                .color,
                                                        ))
                                                        .corner_radius(4)
                                                        .inner_margin(egui::Margin::symmetric(8, 6))
                                                        .show(ui, |ui| {
                                                            // Full width, and no inner scroll: the frame
                                                            // takes the room it needs and the transcript
                                                            // scrolls as a whole. A frame left to size
                                                            // itself to its longest line stops short
                                                            // of the panel's edge.
                                                            ui.set_width(ui.available_width());
                                                            for piece in &call.detail {
                                                                for line in
                                                                    detail_piece_lines(piece)
                                                                {
                                                                    ui.monospace(line);
                                                                }
                                                            }
                                                        });
                                                },
                                            );
                                        });
                                    if call.running {
                                        ui.ctx().request_repaint();
                                    }
                                }
                            }
                            Line::Note(text) => {
                                time_label(ui, at);
                                chrome(
                                    ui,
                                    egui::RichText::new(text.as_str())
                                        .color(egui::Color32::from_rgb(200, 120, 90)),
                                );
                            }
                            Line::Notice { kind, text } => {
                                // A service row of the conversation: the weak aside the panel gives
                                // the business of the agent, with the kind of the row under the
                                // pointer. Never a block, because it is not the words of the person.
                                let line = if at.is_empty() {
                                    format!("  ↳ {text}")
                                } else {
                                    format!("  {at}  ↳ {text}")
                                };
                                chrome(ui, egui::RichText::new(line).weak())
                                    .on_hover_text(format!("service row: {kind}"));
                            }
                        }
                    });
                    // Where the line really is, in the window's own coordinates, and how its words
                    // were laid out: a pointer is turned into a place inside a line by laying those
                    // words out again the same way. A `Response::rect` is always in window space,
                }
            });
        // What the conversation came out at: the window reads it to give a picture the room it
        // needs, and the check about the wrap reads it because a bar a few words wide is the one
        // thing the eye is worse at than a figure.
        state.agent.transcript_extent = (shown.content_size, shown.inner_rect.size());
    }
}

/// The fill of a tool call's detail: the theme's code background, black in the dark
/// theme, where a terminal's output stands on black by default. The light theme
/// keeps the code token, so the area stays in the colour scheme either way.
/// The lines a detail piece draws as: the section headings get a colon and
/// a blank line around them, so the command and the result read as sections
/// of the block rather than as more of the same text.
fn detail_piece_lines(piece: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for line in piece.split('\n') {
        if line == "command" {
            lines.push("command:".to_owned());
            lines.push(String::new());
        } else if line.eq_ignore_ascii_case("terminal result") {
            lines.push(String::new());
            lines.push(format!("{line}:"));
            lines.push(String::new());
        } else if line.starts_with("- **exit_code:**") {
            lines.push(String::new());
            lines.push(line.to_owned());
        } else {
            lines.push(line.to_owned());
        }
    }
    lines
}

fn detail_fill(ui: &egui::Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::BLACK
    } else {
        ui.visuals().code.bg_color
    }
}

/// How long a call has been running, in the words the header carries.
fn elapsed_words(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

/// The source an image line names on screen: the agent's own name, then the leaf of the
/// source URI, then the MIME the format arrived with. The source is always shown — never
/// fetched, never guessed — wherever the image stands (A5).
fn source_of(image: &ImageRef) -> String {
    if let Some(name) = image.agent_filename.as_deref()
        && !name.trim().is_empty()
    {
        return name.to_owned();
    }
    if let Some(uri) = image.source_uri.as_deref()
        && !uri.starts_with("data:")
        && let Some(leaf) = uri.rsplit('/').next().filter(|leaf| !leaf.is_empty())
    {
        return leaf.to_owned();
    }
    format_name(&image.mime_type)
}

/// The accessibility label the thumbnail carries: the source is the only thing a person has to
/// know to tell one image from another at a glance.
fn label_of(image: &ImageRef) -> String {
    format!("image {}", source_of(image))
}

/// The words a failure placeholder names: never a panic, never a silent nothing — the reason
/// the cache kept, said in the placeholder's own words (A5, A6).
fn failure_message(reason: &ImageFailure) -> String {
    match reason {
        ImageFailure::MissingFile => "Missing file".to_owned(),
        ImageFailure::InvalidBase64 => {
            "Not a valid base64: the payload cannot be decoded".to_owned()
        }
        ImageFailure::CorruptPng => "The PNG is corrupt".to_owned(),
        ImageFailure::InvalidDimensions => "The image carries no usable dimensions".to_owned(),
        ImageFailure::SizeLimit => "The image is too large for this build".to_owned(),
        ImageFailure::UnsupportedFormat { format } => {
            format!("Cannot decode {format} in this build")
        }
        // (task t_0aaee2f7, S20) The Markdown door's three reasons. Placeholder arms, required
        // to compile: no image block ever answers them, so no existing line of behaviour
        // reaches one. The coder's drawing card fills them with S20's words.
        ImageFailure::UnreadableFile => "Cannot read the file".to_owned(),
        ImageFailure::ExternalUrl => "External URL not loaded".to_owned(),
        ImageFailure::UnsupportedSource => "Unsupported source".to_owned(),
    }
}

/// The words a save error names in the form (A4): shown, never a panic.
fn error_text(error: &SaveError) -> String {
    match error {
        SaveError::TargetExists => "The file already exists".to_owned(),
        SaveError::MissingDirectory => "That directory is not on this machine".to_owned(),
        SaveError::PermissionDenied => "That directory is not writable".to_owned(),
        SaveError::PublishFailed(reason) => format!("The file could not be written: {reason}"),
    }
}

/// Uploads the ready entry's pixels to a texture, once. The cache holds the raw pixels only
/// between the answer and this upload; the texture is the UI thread's own artifact and never
/// part of the entry (S13).
fn upload_texture(
    ui: &mut Ui,
    state: &mut AppState,
    image: &ImageRef,
) -> Option<egui::TextureHandle> {
    let (content_key, pixels) = state.agent.images.texture_pixels(image)?;
    let size = [pixels.width() as usize, pixels.height() as usize];
    let rgba = pixels.as_raw();
    let image_data = egui::ColorImage::from_rgba_unmultiplied(size, rgba);
    let name = format!(
        "image-{}",
        content_key
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let handle = ui
        .ctx()
        .load_texture(name, image_data, egui::TextureOptions::default());
    state.agent.images.set_texture(content_key, handle.clone());
    state.agent.images.clear_pixels(&content_key);
    Some(handle)
}

/// The source of a Markdown image as the word line under a placeholder says it (S20): a file as
/// the link wrote its path, a `data:` link as the name of its claimed format, a remote link as
/// its URL, a refused one as the source it named.
fn source_of_markdown(image: &MarkdownImage) -> String {
    match &image.source {
        ImageSource::File(path) => path.to_string_lossy().into_owned(),
        ImageSource::Data { mime_type, .. } => format_name(mime_type),
        ImageSource::Remote { url } => url.clone(),
        ImageSource::Unsupported { source } => source.clone(),
    }
}

/// What a reader with no eyes is told the picture is — the same `image {source}` label an image
/// block's thumbnail carries, so both doors answer one query the same number of times.
fn label_of_markdown(image: &MarkdownImage) -> String {
    format!("image {}", source_of_markdown(image))
}

/// Uploads a Markdown image's ready pixels and drops them, the mirror of the image block's
/// upload: the texture is UI-thread work, the entry keeps only what it answers.
fn upload_source_texture(
    ui: &mut Ui,
    state: &mut AppState,
    image: &MarkdownImage,
) -> Option<egui::TextureHandle> {
    let (content_key, pixels) = state.agent.images.texture_pixels_source(image)?;
    let name = format!(
        "markdown-{}",
        content_key
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let image_data = egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    );
    let handle = ui
        .ctx()
        .load_texture(name, image_data, egui::TextureOptions::default());
    state.agent.images.set_texture(content_key, handle.clone());
    state.agent.images.clear_pixels(&content_key);
    Some(handle)
}

/// Opens the save form for one Markdown image of an answer: the form the image-block door opens,
/// filled from this link's key and the name its alt gives it (S21).
fn open_source_save_form(state: &mut AppState, image: &MarkdownImage) {
    let content_key = state.agent.images.content_key_of_source(image);
    let directory = state
        .project
        .as_ref()
        .map(|project| project.root().to_path_buf());
    state.agent.save_form = Some(SaveForm {
        door: SaveDoor::Link(image.clone()),
        flow: SaveFlow::open_source(image, content_key.as_ref(), directory.as_deref()),
    });
}

/// One image of an answer's Markdown, drawn by the corridor an image block's line takes (S14).
///
/// The standing of the source is read on every frame; the file itself is read at most once per
/// source text, in the reader thread (S18). The ready thumbnail shows its source only through the
/// `image {source}` label — mirroring [`draw_image_line`] — so the weak word line belongs to the
/// pending and failed placeholders and to the degraded fallbacks, never under a drawn picture.
fn draw_markdown_image(ui: &mut Ui, state: &mut AppState, image: &MarkdownImage, wrap: f32) {
    let images = &mut state.agent.images;
    images.pump_sources();
    images.request_source(image, images.generation());
    let entry = images.entry_of_source(image).cloned();
    let source = source_of_markdown(image);
    match entry {
        Some(ImageEntry::Ready { dimensions, .. }) => {
            let uploaded = state
                .agent
                .images
                .entry_of_source(image)
                .is_some_and(|entry| matches!(entry, ImageEntry::Ready { texture: None, .. }));
            let handle = if uploaded {
                upload_source_texture(ui, state, image)
            } else {
                match state.agent.images.entry_of_source(image) {
                    Some(ImageEntry::Ready {
                        texture: Some(handle),
                        ..
                    }) => Some(handle.clone()),
                    _ => None,
                }
            };
            let fitted = handle.and_then(|handle| {
                fit_image(dimensions, wrap, HEIGHT_CAP)
                    .ok()
                    .map(|size| (handle, size))
            });
            match fitted {
                Some((handle, (width, height))) => {
                    let response = ui.add(
                        egui::Image::from_texture(&handle)
                            .fit_to_exact_size(egui::vec2(width.max(1.0), height.max(1.0)))
                            .maintain_aspect_ratio(false)
                            .sense(egui::Sense::click())
                            .alt_text(label_of_markdown(image)),
                    );
                    if response.clicked() {
                        open_source_save_form(state, image);
                    }
                }
                // The degraded branch an image block also keeps: no texture, or no size it could
                // stand in this width. The word line is all that is left.
                None => {
                    chrome(ui, egui::RichText::new(source.as_str()).weak());
                }
            }
        }
        Some(ImageEntry::Failed { reason, .. }) => {
            let ink = ui.visuals().error_fg_color;
            chrome(ui, egui::RichText::new(failure_message(&reason)).color(ink));
            chrome(ui, egui::RichText::new(source.as_str()).weak());
            if !image.alt.is_empty() {
                chrome(ui, egui::RichText::new(image.alt.as_str()).weak());
            }
            let savable = state
                .agent
                .images
                .entry_of_source(image)
                .and_then(ImageEntry::save_bytes)
                .is_some();
            if savable && ui.button("Save image").clicked() {
                open_source_save_form(state, image);
            }
        }
        Some(ImageEntry::Pending) | None => {
            chrome(ui, egui::RichText::new("Loading image…").weak());
            chrome(ui, egui::RichText::new(source.as_str()).weak());
            if !image.alt.is_empty() {
                chrome(ui, egui::RichText::new(image.alt.as_str()).weak());
            }
        }
    }
}

/// Opens the save form for one line's image: directory prefilled with the workspace root, name
/// prefilled with the suggestion, bytes still the agent's (A3).
fn open_save_form(state: &mut AppState, image: &ImageRef) {
    let content_key = state.agent.images.content_key_of(image);
    let directory = state
        .project
        .as_ref()
        .map(|project| project.root().to_path_buf());
    state.agent.save_form = Some(SaveForm {
        door: SaveDoor::Block(image.clone()),
        flow: SaveFlow::open(image, content_key.as_ref(), directory.as_deref()),
    });
}

fn draw_image_line(ui: &mut Ui, state: &mut AppState, image: &ImageRef, wrap: f32) {
    let images = &mut state.agent.images;
    images.pump();
    images.request_image(image, images.generation());
    let entry = images.entry_of(image).cloned();
    match entry {
        Some(ImageEntry::Ready { dimensions, .. }) => {
            // The texture is uploaded on the frame the entry is first ready; thereafter the
            // entry holds it and this line only draws.
            let needs_upload = state
                .agent
                .images
                .entry_of(image)
                .map(|e| matches!(e, ImageEntry::Ready { texture: None, .. }))
                == Some(true);
            if needs_upload {
                let _ = upload_texture(ui, state, image);
            }
            let handle = state
                .agent
                .images
                .entry_of(image)
                .and_then(|entry| match entry {
                    ImageEntry::Ready {
                        texture: Some(handle),
                        ..
                    } => Some(handle.clone()),
                    _ => None,
                });
            let Some(handle) = handle else {
                // The entry is decoded but the texture could not be made: keep the source
                // visible, never a silent nothing (A5).
                let _ = ui.add(egui::Label::new(
                    egui::RichText::new(source_of(image)).weak(),
                ));
                return;
            };
            let Some((fit_width, fit_height)) = fit_image(dimensions, wrap, HEIGHT_CAP).ok() else {
                let _ = ui.add(egui::Label::new(
                    egui::RichText::new(source_of(image)).weak(),
                ));
                return;
            };
            let response = ui.add(
                egui::Image::from_texture(&handle)
                    .fit_to_exact_size(egui::vec2(fit_width.max(1.0), fit_height.max(1.0)))
                    .maintain_aspect_ratio(false)
                    .sense(egui::Sense::click())
                    .alt_text(label_of(image)),
            );
            if response.clicked() {
                open_save_form(state, image);
            }
            ui.add_space(2.0);
        }
        Some(ImageEntry::Failed { reason, .. }) => {
            let message = failure_message(&reason);
            let _ = ui.add(egui::Label::new(
                egui::RichText::new(message).color(egui::Color32::from_rgb(224, 122, 122)),
            ));
            let _ = ui.add(egui::Label::new(
                egui::RichText::new(source_of(image)).weak(),
            ));
            // The bytes are still the agent's file: a save is offered exactly when some exist (A5).
            let saveable = state
                .agent
                .images
                .entry_of(image)
                .and_then(|entry| entry.save_bytes())
                .is_some();
            if saveable
                && ui
                    .add(
                        Button::new("Save image")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Xs),
                    )
                    .clicked()
            {
                open_save_form(state, image);
            }
            ui.add_space(2.0);
        }
        _ => {
            // Alone: no answer yet, so the placeholder names the wait and keeps the source.
            let _ = ui.add(egui::Label::new(
                egui::RichText::new("Loading image…").weak(),
            ));
            let _ = ui.add(egui::Label::new(
                egui::RichText::new(source_of(image)).weak(),
            ));
            ui.add_space(2.0);
        }
    }
}

/// The in-panel save form: the directory and the name on screen before any write, Cancel
/// only before the commit point, every error shown rather than a panic (A3, A4).
fn save_form(ui: &mut Ui, state: &mut AppState) {
    let Some(mut form) = state.agent.save_form.take() else {
        state.agent.save_form_rect = None;
        return;
    };
    let mut cancel = false;
    let mut close = false;
    let mut save = false;

    let drawn = ui
        .scope(|ui| {
            egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(84, 96, 128)))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong("Save image");
                    ui.add(egui::Label::new(
                        egui::RichText::new(format!(
                            "Directory: {}",
                            form.flow.directory.to_string_lossy()
                        ))
                        .weak(),
                    ));
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(&mut form.flow.filename)
                                .hint_text("File name"),
                        );
                    });
                    match form.flow.state() {
                        SaveFlowState::Failed(error) => {
                            let _ = ui.add(egui::Label::new(
                                egui::RichText::new(error_text(error))
                                    .color(egui::Color32::from_rgb(224, 122, 122)),
                            ));
                        }
                        SaveFlowState::Done => {
                            let _ = ui.add(egui::Label::new(
                                egui::RichText::new("Saved")
                                    .color(egui::Color32::from_rgb(122, 198, 130)),
                            ));
                        }
                        SaveFlowState::Saving => {
                            let _ =
                                ui.add(egui::Label::new(egui::RichText::new("Writing…").weak()));
                        }
                        _ => {}
                    }
                    ui.horizontal(|ui| {
                        let can_save = matches!(
                            form.flow.state(),
                            SaveFlowState::Editing | SaveFlowState::Failed(_)
                        );
                        if can_save
                            && ui
                                .add(
                                    Button::new("Save")
                                        .variant(ButtonVariant::Default)
                                        .size(ButtonSize::Xs),
                                )
                                .clicked()
                        {
                            save = true;
                        }
                        match form.flow.state() {
                            SaveFlowState::Editing
                                if ui
                                    .add(
                                        Button::new("Cancel")
                                            .variant(ButtonVariant::Ghost)
                                            .size(ButtonSize::Xs),
                                    )
                                    .clicked() =>
                            {
                                cancel = true;
                            }
                            SaveFlowState::Done | SaveFlowState::Failed(_)
                                if ui
                                    .add(
                                        Button::new("Close")
                                            .variant(ButtonVariant::Outline)
                                            .size(ButtonSize::Xs),
                                    )
                                    .clicked() =>
                            {
                                close = true;
                            }
                            _ => {}
                        }
                    });
                })
                .response
        })
        .inner;
    state.agent.save_form_rect = Some(drawn.rect);

    if cancel {
        form.flow.cancel();
        close = true;
    }
    if save {
        let original = match &form.door {
            SaveDoor::Block(image) => state
                .agent
                .images
                .entry_of(image)
                .and_then(|entry| entry.save_bytes())
                .cloned(),
            SaveDoor::Link(image) => state
                .agent
                .images
                .entry_of_source(image)
                .and_then(|entry| entry.save_bytes())
                .cloned(),
        };
        let Some(original) = original else {
            // Nothing left to write — the form closes instead of inventing bytes (A4).
            state.agent.save_form = None;
            state.agent.save_form_rect = None;
            return;
        };
        form.flow.commit(original);
    }
    if close {
        state.agent.save_form = None;
        state.agent.save_form_rect = None;
    } else {
        state.agent.save_form = Some(form);
    }
}

/// The local clock time beside a transcript row, small and weak; nothing when a line arrived
/// without a stamp (a line put there by a test that bypasses the conversation's own intake).
fn time_label(ui: &mut Ui, at: &str) {
    if !at.is_empty() {
        ui.add(egui::Label::new(
            egui::RichText::new(at).weak().monospace().size(11.0),
        ));
    }
}

/// A row of the panel's own: drawn, read, and not part of what a hand can pick out.
///
/// The words of the conversation are the person's and the agent's. A drag that goes past an answer — a
/// hand a line further than it meant — must not carry the panel's own rows with it: the note a stopped
/// answer leaves, a tool's receipt, a service row. A copy that held a line nobody selected read as a
/// panel that copied the wrong thing, and the rows after an answer are exactly where a hand overshoots.
fn chrome(ui: &mut Ui, text: egui::RichText) -> egui::Response {
    ui.add(egui::Label::new(text).selectable(false))
}

/// The permission question, when the agent is waiting on one.
fn question(ui: &mut Ui, state: &mut AppState) {
    let Some((_, request)) = &state.agent.asking else {
        return;
    };
    let heading = request.title().to_owned();
    let offers: Vec<Offer> = request
        .options
        .iter()
        .map(|option| Offer {
            value: option.option_id.clone(),
            title: option.name.clone(),
            // The id is what the agent hears, and it is the thing a person is agreeing to.
            hint: format!("the agent is told: {}", option.option_id),
        })
        .collect();
    // What the card may use: the panel less the foot under it — the field and its row come after the
    // card, and a card drawn to the whole panel would push them both past the edge.
    let foot = state.agent.field_rect.map_or(60.0, |rect| {
        rect.height() + ui.spacing().interact_size.y + 6.0
    });
    let panel = room_of(state, ui);
    let room = egui::Rect::from_min_max(panel.min, egui::pos2(panel.max.x, panel.max.y - foot));
    let mut none = Vec::new();
    let mut nothing_written = String::new();
    let mut no_focus = false;
    let (answer, drawn) = waiting_card(
        ui,
        room,
        &Card {
            accent: ASKING,
            heading: &heading,
            offers: &offers,
            multiple: false,
            free_text: false,
            refusal: "Refuse",
            refusal_hint: "the agent is told no",
        },
        &mut none,
        &mut nothing_written,
        &mut no_focus,
    );
    state.agent.card_rect = Some(drawn);
    // A permission is answered with one option or with none: the card hands back a list for
    // the shape of a question that allows several, and this one never does.
    if let Some(answer) = answer {
        state
            .agent
            .answer(answer.and_then(|values| values.into_iter().next()));
    }
}

/// The commands the panel answers itself, offered before the agent's own.
///
/// They never reach the agent — `/stop` ends the turn in flight through ACP `session/cancel` —
/// so they are not in the answer the agent gives, and a word a person can type and cannot find
/// is a word only somebody who already knows it can use.
fn own_commands() -> Vec<AgentCommand> {
    vec![AgentCommand {
        name: "stop".to_owned(),
        description: "stop the answer being written".to_owned(),
        // It takes nothing: the hint is what the row says a command wants after its name.
        hint: None,
    }]
}

/// The field, and the button that sends it.
fn input(ui: &mut Ui, state: &mut AppState) {
    /// One command row in the list: the height of a row, and how many are shown at most.
    const ROW: f32 = 20.0;
    const ROWS_SHOWN: usize = 8;

    let busy = !state.agent.running();
    // A compaction refuses the SEND, not the typing: `AgentState::send` turns a message away while
    // the agent rewrites the conversation, and the words stay in the field. The field itself stays
    // open because `/stop` is the one thing a person may still need to say in the middle of it —
    // the command has to be typed somewhere, and a field switched off for the whole compaction made
    // it unreachable exactly when it was worth the most.
    let held = busy;
    // A name of its own, so the keyboard can be asked back for it after a send.
    let id = egui::Id::unique("agent-message");
    let has_keyboard = ui.memory(|memory| memory.has_focus(id));

    // What is typed so far, if it is a command being typed: a slash, then the name, and
    // nothing else. A space means the argument has begun, and then there is nothing to offer.
    let typed = state
        .agent
        .input
        .strip_prefix('/')
        .filter(|rest| !rest.contains(' '));
    // Read out of the panel and owned here: the list is drawn after the field, and the field
    // is where the person is typing — a borrow of the commands would be in the way of it.
    let matches: Vec<AgentCommand> = match typed {
        Some(typed) => own_commands()
            .into_iter()
            .chain(state.agent.commands.iter().cloned())
            .filter(|command| {
                command
                    .name
                    .to_lowercase()
                    .starts_with(&typed.to_lowercase())
            })
            .collect(),
        None => Vec::new(),
    };
    if state.agent.command_pick >= matches.len() {
        state.agent.command_pick = 0;
    }

    // The keyboard is read before the field is drawn: in a field of several lines `Enter`
    // would otherwise go to a new line, and the key is spent by the time the field has drawn
    // itself. `Shift`+`Enter` is left alone, and that is what makes a new line.
    if has_keyboard && !matches.is_empty() {
        if plain_key(ui, egui::Key::ArrowDown) {
            state.agent.command_pick = (state.agent.command_pick + 1) % matches.len();
        }
        if plain_key(ui, egui::Key::ArrowUp) {
            state.agent.command_pick =
                (state.agent.command_pick + matches.len() - 1) % matches.len();
        }
        let complete = plain_key(ui, egui::Key::Enter) | plain_key(ui, egui::Key::Tab);
        if complete {
            state.agent.input = format!("/{} ", matches[state.agent.command_pick].name);
            state.agent.wants_focus = true;
            return;
        }
    }
    // Enter sends. Without the keyboard the field is not the one being typed in, and the key
    // belongs to whoever holds it.
    let enter = has_keyboard && plain_key(ui, egui::Key::Enter);

    // The field takes the width it can and three lines to start with: it is where a message of
    // several lines is written, and it grows by itself as the lines are added.
    let field = egui::TextEdit::multiline(&mut state.agent.input)
        .id(id)
        .hint_text("Ask the agent\u{2026}")
        .desired_rows(3)
        .desired_width(f32::INFINITY);
    let response = ui.add_enabled(!held, field);
    state.agent.field_rect = Some(response.rect);
    // The foot of the panel: one row under the field, the facts about the agent on the left and
    // the button that sends on the right. The height of the foot is then the height of the field
    // plus one row of a fixed height, and the conversation above it cannot change it.
    const SEND_ROOM: f32 = 88.0;
    let row_height = ui.spacing().interact_size.y;
    // An answer being written is what makes the foot's button a different button: the
    // person is either sending the next message or finishing with this one — and what is
    // being written is the agent's own account of it, not this panel's memory of asking.
    let answering = state.agent.working();
    if answering {
        // The answer ends while nothing is clicked, and the button has to come back: a
        // frame is asked for, so the silence is noticed even in an idle window.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
    let mut pressed = false;
    let mut cancels = false;
    ui.horizontal(|ui| {
        let facts_room = (ui.available_width() - SEND_ROOM).max(0.0);
        ui.allocate_ui_with_layout(
            egui::vec2(facts_room, row_height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| status(ui, state),
        );
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), row_height),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                if answering {
                    // Stopping the answer is not stopping the agent. The turn is asked to
                    // end (ACP `session/cancel`) and the process stays where it is — the
                    // button is the answer's door, not the session's.
                    if ui
                        .add(
                            Button::new("Cancel")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs),
                        )
                        .on_hover_text("Stop this answer; the agent stays running")
                        .clicked()
                    {
                        cancels = true;
                    }
                } else if ui
                    .add_enabled(
                        !held,
                        Button::new("Send")
                            .variant(ButtonVariant::Default)
                            .size(ButtonSize::Xs),
                    )
                    .clicked()
                {
                    pressed = true;
                }
            },
        );
    });

    if cancels {
        state.agent.cancel();
    }
    if enter || pressed {
        state.agent.send();
        // Sending is not leaving the field: the next message is typed here, not into a file.
        state.agent.wants_focus = true;
    }
    // Asked for on every frame until it is held, not once: a request is not the keyboard, and a panel
    // drawn later in the same frame asks louder. It stands *after* the send block on purpose — a
    // press on `Send` is also "a click anywhere else", and the click rule below would throw the flag
    // away before it was ever asked for. Nothing raises this while no agent runs: a disabled field
    // cannot hold the keys, and asking anyway keeps the window repainting for ever
    // (`ui::agent::panel` asks only while `running()`).
    if state.agent.wants_focus && state.agent.session_rename.is_none() {
        if response.has_focus() {
            state.agent.wants_focus = false;
        } else {
            response.request_focus();
            ui.ctx().request_repaint();
        }
    }
    // A click anywhere else means the person has left the field, and is obeyed at once: the
    // field does not hold the keyboard against a click.
    if ui.input(|input| input.pointer.any_click()) && !response.has_focus() {
        state.agent.wants_focus = false;
    }

    // The commands, over the field they are typed into, while they are being typed.
    if matches.is_empty() {
        return;
    }
    let rows = matches.len().min(ROWS_SHOWN);
    let height = rows as f32 * ROW + 8.0;
    let mut completed = None;
    egui::Area::new(egui::Id::unique("agent-commands"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(egui::pos2(response.rect.left(), response.rect.top() - 4.0))
        .default_size(egui::vec2(360.0, height))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(320.0);
                // The list scrolls rather than stopping at the eighth line: an agent may offer more
                // commands than fit, and a command that cannot be seen is a command that cannot be
                // reached — neither by the keyboard, which walks past the visible rows, nor by the
                // mouse, which has nothing to click.
                egui::ScrollArea::vertical()
                    .id_salt("agent-command-list")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (index, command) in matches.iter().enumerate() {
                            let row = egui::Button::selectable(
                                index == state.agent.command_pick,
                                format!("/{}  {}", command.name, command.description),
                            )
                            .min_size(egui::vec2(ui.available_width(), ROW))
                            .corner_radius(2);
                            let hint = match &command.hint {
                                Some(hint) => format!("/{} \u{2014} takes {}", command.name, hint),
                                None => format!("/{} takes nothing", command.name),
                            };
                            let drawn = ui.add(row).on_hover_text(hint);
                            // The picked row is brought into sight: the keyboard walks the whole
                            // list, and a highlight nobody can see is worse than no highlight.
                            if index == state.agent.command_pick {
                                ui.scroll_to_rect(drawn.rect, None);
                            }
                            if drawn.clicked() {
                                completed = Some(command.name.clone());
                            }
                        }
                    });
            });
        });
    if let Some(name) = completed {
        state.agent.input = format!("/{name} ");
        state.agent.wants_focus = true;
    }
}

fn pick(ui: &mut Ui, option: &Model, current: Option<&str>, asked: &mut Option<String>) -> bool {
    let chosen = current == Some(option.id.as_str());
    // The list is grouped by provider, so the row says only the model: the provider is
    // on the group's own line above it.
    let label = crate::agent::listed_name(&option.name);
    if ui.selectable_label(chosen, label).clicked() && !chosen {
        *asked = Some(option.id.clone());
        return true;
    }
    false
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    /// Seconds alone say nothing a clock reading does not say better: a long turn is where a person looks
    /// at this number, and "00:12:34.0" is read at a glance where "754.3 s" is not.
    #[test]
    fn a_time_is_read_as_a_clock() {
        let cases = [
            (Duration::from_millis(0), "00:00:00.0"),
            (Duration::from_millis(1500), "00:00:01.5"),
            (Duration::from_secs(75), "00:01:15.0"),
            (Duration::from_secs(754), "00:12:34.0"),
            (Duration::from_secs(3661), "01:01:01.0"),
        ];
        for (took, wanted) in cases {
            assert_eq!(clock_time(took), wanted, "для {took:?}");
        }
    }

    /// The detail's headings are sections: `command` gains a colon and a
    /// blank line after it, `terminal result` a colon and a blank line
    /// before it, and the exit-code line a blank line before it.
    #[test]
    fn detail_headings_get_colons_and_blank_lines() {
        assert_eq!(detail_piece_lines("command"), vec!["command:", ""]);
        assert_eq!(
            detail_piece_lines("running\nterminal result\n- **exit_code:** 0"),
            vec![
                "running",
                "",
                "terminal result:",
                "",
                "",
                "- **exit_code:** 0"
            ]
        );
        assert_eq!(detail_piece_lines("plain text"), vec!["plain text"]);
    }
}
