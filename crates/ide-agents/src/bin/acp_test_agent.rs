//! A stand-in agent, so the client can be tested without one installed.
//!
//! It speaks ACP over standard input and output, one JSON-RPC message per line, and does
//! exactly what the word in the prompt asks for. That is the whole point: a test can say
//! "ask permission" or "read a file" and check what the client did, without a real model,
//! a network, or a syntax for prompting.
//!
//! - `hello` — two chunks, then `end_turn`.
//! - `ask` — asks permission (with `allow_once` and `reject_once`), then says whether it
//!   was allowed.
//! - `choose` — offers three variants and says which one the person picked.
//! - `read` — asks the client for `a.txt`, and answers with what it was given.
//! - `write` — asks the client to write `written.txt`, and says whether it could.
//! - `slow` — waits five seconds before answering, and answers `cancelled` instead if
//!   `session/cancel` arrives while it waits.
//! - `die` — leaves without answering, the way a crashed agent does.
//! - anything else — echoes the words back as a single chunk.

use std::io::{BufRead, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

/// Whether the person stopped the turn being written.
///
/// An agent is not a request-and-answer pair: `session/cancel` arrives as a
/// notification *while* a turn is running, so it can only be noticed by a turn that
/// looks, and only a turn that looks can end as `cancelled` rather than `end_turn`.
static CANCELLED: AtomicBool = AtomicBool::new(false);

/// The conversations this process has begun and not written down anywhere.
///
/// A real agent keeps the conversations it is serving in memory and writes them out as the turns
/// end; a client that restarts the process to move between conversations loses the ones that are
/// only in memory. The stand-in holds them the same way, so a test can tell a move from a restart.
static FRESH: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// The conversations something has been said in. A real agent lists an in-memory conversation only
/// once it has history (`acp_adapter/session.py` skips one whose history is empty), so a client
/// cannot count on seeing a conversation it has just opened.
static SPOKEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Ends a turn, saying how much of the window it used: ACP has no field for this, so the
/// figure rides in `_meta`, the way a real agent would send it.
fn turn_answer(session: &str, id: Option<Value>) {
    // The context figure the way Hermes sends it at the end of a turn: a `usage_update`
    // notification, `size` the window and `used` what is spent from it
    // (`acp_adapter/server.py::_build_usage_update`). Not in the answer's `_meta` — that
    // is a shape no agent on the wire has been seen to use.
    send(json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": session,
            "update": {"sessionUpdate": "usage_update", "used": 42000, "size": 100000}
        }
    }));
    answer(id, json!({"stopReason": "end_turn"}));
}

/// Ends a turn the person stopped: the agent's own word for it, and nothing else.
fn turn_cancelled(session: &str, id: Option<Value>) {
    let _ = session;
    answer(id, json!({"stopReason": "cancelled"}));
}

/// The models the stand-in offers.
///
/// Four of them, spread over three providers, so a test can see the grouping. With
/// `ACP_TEST_MANY_MODELS` in its environment it offers a list far longer than a window,
/// which is what a test of scrolling needs.
fn models_offered() -> Value {
    if std::env::var_os("ACP_TEST_MANY_MODELS").is_none() {
        return json!([
            {"modelId": "small", "name": "Small"},
            {"modelId": "large", "name": "Large"},
            {"modelId": "nous/hermes-4", "name": "Nous \u{b7} Hermes 4"},
            {"modelId": "openai/gpt-5", "name": "OpenAI \u{b7} GPT-5"}
        ]);
    }
    let mut offered = vec![
        json!({"modelId": "small", "name": "Small"}),
        json!({"modelId": "large", "name": "Large"}),
    ];
    for index in 0..14 {
        offered.push(
            json!({"modelId": format!("nous/model-{index}"), "name": format!("Nous {index}")}),
        );
        offered.push(
            json!({"modelId": format!("openai/model-{index}"), "name": format!("OpenAI {index}")}),
        );
    }
    Value::Array(offered)
}

/// The levels Hermes offers for how hard a model thinks, in its own words.
///
/// ACP carries them as a *setting* (`thought_level`), not as a mode: the mode channel is the
/// edit policy, which is why the two are separate lists here, as they are in Hermes.
const EFFORTS: [&str; 9] = [
    "default", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// Whether the stand-in names its models in the field of its own that Hermes uses.
///
/// `--no-models` makes it answer by the book instead: no `models` field at all, the way the standard
/// carries the model — as one of the agent's settings, which is what `--model-as-setting` offers.
fn models_named() -> bool {
    !std::env::args().any(|arg| arg == "--no-models")
}

/// Whether the stand-in offers the model as a *setting*, the way the standard carries it.
fn model_as_setting() -> bool {
    std::env::args().any(|arg| arg == "--model-as-setting")
}

/// The path the stand-in asks the client for.
///
/// `ACP_TEST_ASK_PATH` makes it ask for a path of the test's choosing — a file outside the project, to see
/// whether the boundary holds.
fn asked_path(default: &str) -> String {
    std::env::var("ACP_TEST_ASK_PATH").unwrap_or_else(|_| default.to_owned())
}

/// The models as Hermes names them, or nothing when the stand-in answers by the book.
fn models_field(model: &str) -> Value {
    if !models_named() {
        return Value::Null;
    }
    json!({"currentModelId": model, "availableModels": models_offered()})
}

/// Whether the stand-in offers the level at all.
///
/// `--no-levels` makes it behave like Hermes 0.22.5 over ACP, which offers the edit policy
/// and nothing else: a client has to say so rather than offer a menu the agent refuses.
fn levels_offered() -> bool {
    !std::env::args().any(|arg| arg == "--no-levels")
}

/// The mode ACP names for an edit policy: the two channels carry the same choice in
/// Hermes, and the stand-in keeps them in step as Hermes does.
fn policy_mode(policy: &str) -> &'static str {
    match policy {
        "workspace_session" => "accept_edits",
        "session" => "dont_ask",
        _ => "default",
    }
}

/// The edit policy a mode stands for.
fn mode_policy(mode: &str) -> &'static str {
    match mode {
        "accept_edits" => "workspace_session",
        "dont_ask" => "session",
        _ => "ask",
    }
}

/// The settings on offer, as ACP's `configOptions`.
fn settings(effort: &str, policy: &str, model: &str) -> Value {
    let mut options = vec![json!({
        "id": "edit_approval_policy",
        "name": "Edits",
        "category": "mode",
        "type": "select",
        "currentValue": policy,
        "options": [
            {"value": "ask", "name": "Default"},
            {"value": "workspace_session", "name": "Accept Edits"},
            {"value": "session", "name": "Don't Ask"}
        ]
    })];
    // The model as a *setting*, the way the standard carries it: `models` is Hermes' own spelling of it,
    // and the typed SDK drops what it does not know — so this is where a panel's model menu comes from
    // when the agent answers by the book.
    if model_as_setting() {
        options.push(json!({
        "id": "model",
        "name": "Model",
        "category": "model",
        "type": "select",
        "currentValue": model,
        "options": models_offered()
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|offered| {
                Some(json!({
                    "value": offered.get("modelId")?.as_str()?,
                    "name": offered.get("name")?.as_str()?,
                }))
            })
            .collect::<Vec<_>>()
        }));
    }
    if levels_offered() {
        options.push(json!({
            "id": "reasoning_effort",
            "name": "Reasoning effort",
            "category": "thought_level",
            "type": "select",
            "currentValue": effort,
            "options": EFFORTS
                .iter()
                .map(|level| json!({"value": level, "name": level}))
                .collect::<Vec<_>>()
        }));
    }
    Value::Array(options)
}

fn main() {
    // One reader for the whole program: two `lines()` iterators over the same input
    // each keep a buffer of their own, and the answer to a request of ours can land in
    // the buffer nobody is looking at.
    // The input is read on a thread of its own, into a queue the turn can look at while it
    // runs. A stand-in that blocked on its input until the answer was written could never
    // be stopped: `session/cancel` is a notification, and it arrives *while* the turn is
    // running (`acp_adapter` reads it in its own loop for the same reason).
    let (lines_tx, lines_rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if lines_tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut next_id = 100;
    // What the conversation is set to, so a test can see a switch reach the agent.
    let mut model = "small".to_owned();
    // The edit policy, which ACP calls the mode, and the level of thinking, which it calls
    // a setting. Hermes' words for both.
    let mut policy = "ask".to_owned();
    let mut effort = "default".to_owned();
    // A turn lost when the agent restarted: the session refuses everything with `unknown_execution`
    // until the lost turn is acknowledged (`/discard <id>`), the way a Hermes session does.
    let mut lost_turn = std::env::var("ACP_TEST_LOST_TURN").ok();
    // The directory the client handed over when it opened the session.
    let mut cwd = String::new();
    // What it claimed it would do for us, and what it said about files.
    let mut caps = String::new();
    // The conversation it is in, and whether it was resumed rather than started.
    let mut session_name = "stand-in-session".to_owned();
    let mut resumed = false;
    while let Ok(line) = lines_rx.recv() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        // The id is opaque and may be a string: the standard allows both, the official SDK sends a UUID,
        // and a stand-in that only knew numbers would answer such a client with silence.
        let id = message.get("id").cloned().filter(|id| !id.is_null());
        match method.as_str() {
            "initialize" => {
                // A start that is slow on purpose, for the test that watches the panel say
                // what it is doing while the agent comes up.
                if let Some(delay) = std::env::var("ACP_TEST_INIT_DELAY_MS")
                    .ok()
                    .and_then(|delay| delay.parse::<u64>().ok())
                {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
                caps = message
                    .get("params")
                    .and_then(|params| params.get("clientCapabilities"))
                    .map(|capabilities| capabilities.to_string())
                    .unwrap_or_default();
                // An agent that can be asked to pick up a conversation it kept: without this
                // the client has no business sending `session/load`.
                answer(
                    id,
                    json!({
                        "protocolVersion": 1,
                        "agentCapabilities": {"loadSession": true}
                    }),
                );
            }
            // The conversations this agent keeps for a directory: what a client is offered
            // before it picks one. Hermes answers from its own store with the same fields
            // (`acp_adapter/server.py::list_sessions`), two at a time with a cursor.
            "session/list" => {
                // A directory filter, the way Hermes has one: a session is offered only when its
                // own cwd is the one asked about. The conversations here were had elsewhere — the
                // same reason a real list looked empty next to the project's own window.
                let asked = message
                    .get("params")
                    .and_then(|params| params.get("cwd"))
                    .and_then(Value::as_str);
                if asked.is_some() {
                    answer(id, json!({"sessions": [], "nextCursor": null}));
                    continue;
                }
                let cursor = message
                    .get("params")
                    .and_then(|params| params.get("cursor"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                // What this process holds in memory comes first, as a real agent offers it.
                let spoken = SPOKEN
                    .lock()
                    .map(|spoken| spoken.clone())
                    .unwrap_or_default();
                let held: Vec<(String, String, String)> = FRESH
                    .lock()
                    .map(|fresh| {
                        fresh
                            .iter()
                            .filter(|(id, _)| spoken.iter().any(|said| said == id))
                            .map(|(id, title)| (id.clone(), title.clone(), String::new()))
                            .collect()
                    })
                    .unwrap_or_default();
                let kept = [
                    ("kept-42", "why the sky is blue", "2026-10-29T18:04:00Z"),
                    (
                        "kept-7",
                        "renaming a symbol across crates",
                        "2026-10-28T09:12:00Z",
                    ),
                    (
                        "kept-1",
                        "the first conversation of this project",
                        "2026-10-27T20:00:00Z",
                    ),
                ];
                let listed: Vec<(String, String, String)> = held
                    .iter()
                    .cloned()
                    .chain(kept.iter().map(|(id, title, at)| {
                        ((*id).to_owned(), (*title).to_owned(), (*at).to_owned())
                    }))
                    .collect();
                // The cursor names the last row of the last page, wherever that row came from:
                // counting from the in-memory conversations keeps the pages from overlapping.
                let start = cursor
                    .as_deref()
                    .and_then(|cursor| listed.iter().position(|(id, _, _)| id == cursor))
                    .map(|index| index + 1)
                    .unwrap_or(0);
                let page: Vec<Value> = listed
                    .iter()
                    .skip(start)
                    .take(2)
                    .map(|(id, title, at)| {
                        // Where each conversation was had. A real agent reports the directory the
                        // conversation was started in, so most of them are this project's own —
                        // `kept-42` was had elsewhere, which is what says the list is not asked
                        // for by directory. `ACP_TEST_SESSIONS_ELSEWHERE` names others.
                        let elsewhere = std::env::var("ACP_TEST_SESSIONS_ELSEWHERE")
                            .unwrap_or_default()
                            .split(',')
                            .any(|named| named.trim() == id);
                        let home = if elsewhere || id == "kept-42" || cwd.is_empty() {
                            "/home/agent/another-project".to_owned()
                        } else {
                            cwd.clone()
                        };
                        json!({
                            "sessionId": id,
                            "cwd": home,
                            "title": title,
                            "updatedAt": at
                        })
                    })
                    .collect();
                let next = if start + page.len() < kept.len() {
                    json!(
                        page.last()
                            .and_then(|row| row.get("sessionId"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                    )
                } else {
                    Value::Null
                };
                answer(id, json!({"sessions": page, "nextCursor": next}));
            }
            // A conversation kept from an earlier run: the client names it, the agent picks
            // it up. A name it does not know is refused, and the client falls back.
            "session/load" => {
                let wanted = message
                    .get("params")
                    .and_then(|params| params.get("sessionId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                cwd = message
                    .get("params")
                    .and_then(|params| params.get("cwd"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if wanted.starts_with("forgotten") {
                    if let Some(id) = id {
                        send(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {"code": -32602, "message": "no such session"}
                        }));
                    }
                    continue;
                }
                session_name = wanted;
                resumed = true;
                // A kept conversation is replayed before the load is answered, the way Hermes
                // replays it (`acp_adapter/server.py::_history_replay_updates`): one chunk per
                // message, the person's own words with their own role. A session restored to
                // a panel that only heard the answers would read as half the conversation.
                for (role, said) in [
                    ("user_message_chunk", "why is the sky blue?"),
                    ("agent_message_chunk", "Because air scatters blue light."),
                ] {
                    send(json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": session_name,
                            "update": {
                                "sessionUpdate": role,
                                "content": {"type": "text", "text": said}
                            }
                        }
                    }));
                }
                // Rows the runtime wrote itself, for the checks that ask for them: an ordinary
                // replay is what an agent sends, and a check that counts what is painted does
                // not want extra lines. They travel as the `role="user"` rows a real runtime
                // hands the model, and the panel has only their opening words to go by.
                if std::env::var_os("ACP_TEST_NOTICES").is_some() {
                    // A background-process receipt: the wall is meant for the model, and the
                    // panel keeps an aside out of its first line.
                    send(json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": session_name,
                            "update": {
                                "sessionUpdate": "user_message_chunk",
                                "content": {"type": "text", "text": "[IMPORTANT: Background process proc_1 completed normally (exit code 0).\nOutput:\nall good]"}
                            }
                        }
                    }));
                    // The same receipt again, as a row of the run before it.
                    send(json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": session_name,
                            "update": {
                                "sessionUpdate": "user_message_chunk",
                                "content": {"type": "text", "text": "[IMPORTANT: Background process proc_2 completed normally (exit code 0).\nOutput:\nall good]"}
                            }
                        }
                    }));
                    // And the summary of a compacted context: handed to the model as a
                    // `role="user"` row like the rest, and the longest wall of the three.
                    send(json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "sessionId": session_name,
                            "update": {
                                "sessionUpdate": "user_message_chunk",
                                "content": {"type": "text", "text": "[CONTEXT COMPACTION — REFERENCE ONLY] Earlier turns were compacted into the summary below.\n\n- a kept turn\n- another kept turn\n\n--- END OF CONTEXT SUMMARY — respond to the message below, not the summary above ---"}
                            }
                        }
                    }));
                }
                // A session whose work was still running when the agent was stopped
                // comes back writing: the words arrive with no turn of the client's
                // asking for them, which is the case the panel reads from what it hears.
                let working = std::env::var_os("ACP_TEST_RESUME_WORKS").is_some();
                answer(
                    id,
                    json!({
                        "sessionId": session_name,
                        "models": models_field(&model),
                        "modes": {
                            "currentModeId": policy_mode(&policy),
                            "availableModes": [
                                {"id": "default", "name": "Default"},
                                {"id": "accept_edits", "name": "Accept Edits"},
                                {"id": "dont_ask", "name": "Don't Ask"}
                            ]
                        },
                        "configOptions": settings(&effort, &policy, &model)
                    }),
                );
                if working {
                    for word in ["still ", "working", " on it"] {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                        chunk(&session_name, word);
                    }
                }
                // The commands it offers, announced once the session is up, the way Hermes
                usage_if_asked(&session_name);
                // does it (`acp_adapter/commands.py::_send_available_commands_update`): the
                // names and descriptions of the real ones.
                send(json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": session_name,
                        "update": {
                            "sessionUpdate": "available_commands_update",
                            "availableCommands": [
                                {"name": "help", "description": "List available commands"},
                                {"name": "model",
                                 "description": "Show current model and provider, or switch models",
                                 "input": {"hint": "model name to switch to"}},
                                {"name": "tools", "description": "List available tools with descriptions"},
                                {"name": "context", "description": "Show conversation message counts by role"},
                                {"name": "reset", "description": "Clear conversation history"},
                                {"name": "compress", "description": "Compress conversation context"},
                                {"name": "steer",
                                 "description": "Inject guidance into the currently running agent turn",
                                 "input": {"hint": "guidance for the active turn"}},
                                {"name": "queue",
                                 "description": "Queue a prompt to run after the current turn finishes",
                                 "input": {"hint": "prompt to run next"}},
                                {"name": "version", "description": "Show Hermes version"}
                            ]
                        }
                    }
                }));
            }
            "session/new" => {
                // A project the agent cannot work in: a real one answers `session/new` with
                // `invalid_params` and a sentence about the request, which is all a person
                // gets — the panel is what has to name the folder.
                if let Ok(why) = std::env::var("ACP_TEST_REFUSE_NEW") {
                    send(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {"code": -32602, "message": why}
                    }));
                    continue;
                }
                resumed = false;
                session_name = "stand-in-session".to_owned();
                if let Ok(mut fresh) = FRESH.lock()
                    && !fresh.iter().any(|(id, _)| id == &session_name)
                {
                    fresh.push((
                        session_name.clone(),
                        "a conversation begun in this window".to_owned(),
                    ));
                }
                cwd = message
                    .get("params")
                    .and_then(|params| params.get("cwd"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if let Some(meta) = message.get("params").and_then(|params| params.get("_meta")) {
                    caps = format!("{caps} {meta}");
                }
                // A real agent offers choices here; the stand-in offers two of each so a
                // test can see both menus and watch a switch reach the agent.
                answer(
                    id,
                    json!({
                        "sessionId": session_name,
                        "models": models_field(&model),
                        "modes": {
                            "currentModeId": policy_mode(&policy),
                            "availableModes": [
                                {"id": "default", "name": "Default"},
                                {"id": "accept_edits", "name": "Accept Edits"},
                                {"id": "dont_ask", "name": "Don't Ask"}
                            ]
                        },
                        "configOptions": settings(&effort, &policy, &model)
                    }),
                );
                // The commands it offers, announced once the session is up, the way Hermes
                usage_if_asked(&session_name);
                // does it (`acp_adapter/commands.py::_send_available_commands_update`): the
                // names and descriptions of the real ones.
                send(json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": session_name,
                        "update": {
                            "sessionUpdate": "available_commands_update",
                            "availableCommands": [
                                {"name": "help", "description": "List available commands"},
                                {"name": "model",
                                 "description": "Show current model and provider, or switch models",
                                 "input": {"hint": "model name to switch to"}},
                                {"name": "tools", "description": "List available tools with descriptions"},
                                {"name": "context", "description": "Show conversation message counts by role"},
                                {"name": "reset", "description": "Clear conversation history"},
                                {"name": "compress", "description": "Compress conversation context"},
                                {"name": "steer",
                                 "description": "Inject guidance into the currently running agent turn",
                                 "input": {"hint": "guidance for the active turn"}},
                                {"name": "queue",
                                 "description": "Queue a prompt to run after the current turn finishes",
                                 "input": {"hint": "prompt to run next"}},
                                {"name": "version", "description": "Show Hermes version"}
                            ]
                        }
                    }
                }));
            }
            // The settings the client offers to change. The reply carries the whole list
            // read back, the way Hermes answers.
            "session/set_config_option" => {
                let params = message.get("params");
                let config = params
                    .and_then(|params| params.get("configId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let value = params
                    .and_then(|params| params.get("value"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let session = params
                    .and_then(|params| params.get("sessionId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if config == "model"
                    && let Some(lost) = lost_turn.clone()
                {
                    refused_lost_turn(&session, id, &lost);
                    continue;
                }
                // Hermes puts a switch of model over a large session to the person first; the stand-in mirrors
                // that when asked to, so the panel's handling of a change that is a question first is covered.
                if config == "model"
                    && std::env::var_os("ACP_TEST_CONFIRM_MODEL_SWITCH").is_some()
                    && !confirm(
                        &lines_rx,
                        &mut next_id,
                        &session,
                        "Large Context Switch Warning",
                    )
                {
                    answer_error(id, "the switch was cancelled");
                    continue;
                }
                match config {
                    "model" => model = value,
                    "reasoning_effort" => effort = value,
                    "edit_approval_policy" => policy = value,
                    _ => {}
                }
                // Hermes answers a setting change with the whole list read back *and* broadcasts it as an
                // update, so a panel hears about the change twice. The stand-in must do both or the panel's
                // reading of that broadcast — which is where a frozen model read as a switch back — goes
                // untested.
                send(json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": session,
                        "update": {
                            "sessionUpdate": "config_option_update",
                            "configOptions": settings(&effort, &policy, &model)
                        }
                    }
                }));
                answer(
                    id,
                    json!({"configOptions": settings(&effort, &policy, &model)}),
                );
            }
            "session/set_model" => {
                let session = message
                    .get("params")
                    .and_then(|params| params.get("sessionId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if let Some(lost) = lost_turn.clone() {
                    refused_lost_turn(&session, id, &lost);
                    continue;
                }
                if std::env::var_os("ACP_TEST_CONFIRM_MODEL_SWITCH").is_some()
                    && !confirm(
                        &lines_rx,
                        &mut next_id,
                        &session,
                        "Large Context Switch Warning",
                    )
                {
                    answer_error(id, "the switch was cancelled");
                    continue;
                }
                if let Some(chosen) = message
                    .get("params")
                    .and_then(|params| params.get("modelId"))
                    .and_then(Value::as_str)
                {
                    model = chosen.to_owned();
                }
                answer(id, json!({}));
            }
            "session/set_mode" => {
                if let Some(chosen) = message
                    .get("params")
                    .and_then(|params| params.get("modeId"))
                    .and_then(Value::as_str)
                {
                    policy = mode_policy(chosen).to_owned();
                }
                // Hermes answers a mode change with its `edits` setting and never with the mode
                // notification of its own (`acp_adapter/modes.py`): a client that listened only for
                // `current_mode_update` would keep showing the mode it had asked to leave.
                let session = message
                    .get("params")
                    .and_then(|params| params.get("sessionId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                send(json!({
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": session,
                        "update": {
                            "sessionUpdate": "config_option_update",
                            "configOptions": settings(&effort, &policy, &model)
                        }
                    }
                }));
                answer(id, json!({}));
            }
            "session/prompt" => {
                if let Ok(mut spoken) = SPOKEN.lock()
                    && !spoken.iter().any(|said| said == &session_name)
                {
                    spoken.push(session_name.clone());
                }
                // A new turn is not a stopped one, whatever the last one ended as.
                CANCELLED.store(false, Ordering::SeqCst);
                let text = message
                    .get("params")
                    .and_then(|params| params.get("prompt"))
                    .and_then(Value::as_array)
                    .and_then(|prompt| prompt.first())
                    .and_then(|block| block.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let session = message
                    .get("params")
                    .and_then(|params| params.get("sessionId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                // `/discard <id>` acknowledges the lost turn: nothing is answered, and the session takes
                // work again — as in Hermes, where the command is a control and not a prompt of the model.
                if let Some(lost) = lost_turn.clone()
                    && text.trim().starts_with("/discard")
                    && text.contains(&lost)
                {
                    lost_turn = None;
                    answer(id, json!({"stopReason": "end_turn"}));
                    continue;
                }
                match text.trim() {
                    "hello" => {
                        thought(&session, "pondering the greeting");
                        chunk(&session, "Hel");
                        chunk(&session, "lo");
                        turn_answer(&session, id);
                    }
                    "markdown" => {
                        chunk(&session, "**bold** and `code`");
                        turn_answer(&session, id);
                    }
                    // A paragraph with nothing in it that is wide on purpose: it wraps, and it has to
                    // wrap inside the panel. The check reads the scroll area's own width, so the words
                    // have to be long enough to reach the right edge several times over.
                    "long" => {
                        chunk(
                            &session,
                            "The quick brown fox jumps over the lazy dog, and then it keeps going \
                             because a paragraph that stops at the edge of the panel says nothing \
                             about the edge: it has to be long enough to be laid out again and \
                             again, word by word, until the last line of it ends somewhere in the \
                             middle of the column and nowhere near the border of the panel.",
                        );
                        turn_answer(&session, id);
                    }
                    // A code block wide on purpose: the words do not wrap, and the conversation is
                    // meant to grow a horizontal bar for it rather than break the lines.
                    "wide" => {
                        // A block that cannot be laid out narrower, whatever room it is given: one
                        // unbroken token, the shape of a long path or a hash in a log. This is what a
                        // horizontal bar is for — the line is not wrapped, the conversation scrolls.
                        chunk(
                            &session,
                            "```text\n\
                             C:/build/checkout/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.txt\n\
                             ```",
                        );
                        turn_answer(&session, id);
                    }
                    // A compaction, held open for a while when the check asks for one: the panel is
                    // meant to show it in the history and hold its field until it ends.
                    "compress" => {
                        compaction(&session, "c1", "in_progress");
                        if let Ok(ms) = std::env::var("ACP_TEST_COMPACT_MS")
                            && let Ok(ms) = ms.trim().parse::<u64>()
                        {
                            std::thread::sleep(std::time::Duration::from_millis(ms));
                        }
                        compaction(&session, "c1", "completed");
                        chunk(&session, "Compacted.");
                        turn_answer(&session, id);
                    }
                    "ask" => {
                        next_id += 1;
                        let asked = next_id;
                        request(
                            asked,
                            "session/request_permission",
                            json!({
                                "sessionId": session,
                                "toolCall": {"toolCallId": "t1", "title": "Run the tests"},
                                "options": [
                                    {"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                                    {"optionId": "no", "name": "Reject", "kind": "reject_once"}
                                ]
                            }),
                        );
                        let allowed = wait_for_answer(&lines_rx, asked);
                        let allowed = allowed
                            .and_then(|value| value.get("outcome").cloned())
                            .and_then(|outcome| outcome.get("optionId").cloned())
                            .and_then(|option| option.as_str().map(str::to_owned))
                            .map(|option| option == "yes")
                            .unwrap_or(false);
                        chunk(&session, if allowed { "allowed" } else { "refused" });
                        turn_answer(&session, id);
                    }
                    "ask-text" => {
                        next_id += 1;
                        let asked = next_id;
                        // A question with nothing to choose between: Hermes asks for it with a
                        // bare string and no values (`acp_adapter/elicitation.py`, where the
                        // schema is `{"type": "string"}` when no choices were offered).
                        request(
                            asked,
                            "elicitation/create",
                            json!({
                                "sessionId": session,
                                "mode": "form",
                                "message": "What should I call it?",
                                "requestedSchema": {
                                    "type": "object",
                                    "properties": {"answer": {"type": "string"}},
                                    "required": ["answer"]
                                }
                            }),
                        );
                        let written = wait_for_answer(&lines_rx, asked)
                            .and_then(|value| value.get("content").cloned())
                            .and_then(|content| content.get("answer").cloned())
                            .and_then(|answer| answer.as_str().map(str::to_owned))
                            .unwrap_or_else(|| "none".to_owned());
                        chunk(&session, &format!("wrote: {written}"));
                        turn_answer(&session, id);
                    }
                    "choose-many" => {
                        next_id += 1;
                        let asked = next_id;
                        // The shape Hermes sends when several answers may be chosen: the
                        // same strings, as the items of an array.
                        request(
                            asked,
                            "elicitation/create",
                            json!({
                                "sessionId": session,
                                "mode": "form",
                                "message": "Which of these should I do?",
                                "requestedSchema": {
                                    "type": "object",
                                    "properties": {
                                        "answer": {
                                            "type": "array",
                                            "items": {"type": "string", "enum": [
                                                "Tests \u{2014} the whole suite",
                                                "Docs \u{2014} the reference page",
                                                "Release \u{2014} a version of its own"
                                            ]}
                                        }
                                    },
                                    "required": ["answer"]
                                }
                            }),
                        );
                        let picked = wait_for_answer(&lines_rx, asked)
                            .and_then(|value| value.get("content").cloned())
                            .and_then(|content| content.get("answer").cloned())
                            .and_then(|answer| answer.as_array().cloned())
                            .map(|answer| {
                                answer
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_else(|| "none".to_owned());
                        chunk(
                            &session,
                            &if picked.is_empty() {
                                "none".to_owned()
                            } else {
                                format!("chose: {picked}")
                            },
                        );
                        turn_answer(&session, id);
                    }
                    "choose" => {
                        next_id += 1;
                        let asked = next_id;
                        // How many answers to offer: three with their own names, or as many
                        // as a test asks for, so that a card can be made taller than the
                        // panel it is drawn in.
                        let count = std::env::var("ACP_TEST_VARIANTS")
                            .ok()
                            .and_then(|count| count.parse::<usize>().ok())
                            .unwrap_or(3);
                        let answers: Vec<Value> = (0..count)
                            .map(|index| match index {
                                0 => json!({"const": "compact", "title": "Compact \u{2014} one line, no detail"}),
                                1 => json!({"const": "readable", "title": "Readable \u{2014} a few lines, with the reasoning behind them"}),
                                2 => json!({"const": "formal", "title": "Formal \u{2014} a full report in the usual structure"}),
                                other => json!({
                                    "const": format!("answer-{other}"),
                                    "title": format!("Answer {other} \u{2014} a choice of its own, written out at length")
                                }),
                            })
                            .collect();
                        request(
                            asked,
                            "elicitation/create",
                            json!({
                                "sessionId": session,
                                "mode": "form",
                                "message": "Which variant should I write?",
                                "requestedSchema": {
                                    "type": "object",
                                    "properties": {
                                        "variant": {
                                            "type": "string",
                                            "oneOf": answers
                                        }
                                    },
                                    "required": ["variant"]
                                }
                            }),
                        );
                        let chosen = wait_for_answer(&lines_rx, asked)
                            .and_then(|value| value.get("content").cloned())
                            .and_then(|content| content.get("variant").cloned())
                            .and_then(|variant| variant.as_str().map(str::to_owned))
                            .unwrap_or_else(|| "none".to_owned());
                        chunk(&session, &chosen);
                        turn_answer(&session, id);
                    }
                    "read" => {
                        next_id += 1;
                        let asked = next_id;
                        request(
                            asked,
                            "fs/read_text_file",
                            json!({"sessionId": session, "path": asked_path("a.txt")}),
                        );
                        let content = wait_for_answer(&lines_rx, asked)
                            .and_then(|value| value.get("content").cloned())
                            .and_then(|content| content.as_str().map(str::to_owned))
                            .unwrap_or_else(|| "nothing".to_owned());
                        chunk(&session, &content);
                        turn_answer(&session, id);
                    }
                    "write" => {
                        next_id += 1;
                        let asked = next_id;
                        request(
                            asked,
                            "fs/write_text_file",
                            json!({
                                "sessionId": session,
                                "path": asked_path("written.txt"),
                                "content": "from the agent\n"
                            }),
                        );
                        let written = wait_for_answer(&lines_rx, asked)
                            .map(|value| !value.is_null())
                            .unwrap_or(false);
                        chunk(&session, if written { "written" } else { "write refused" });
                        turn_answer(&session, id);
                    }
                    // The directory the client opened the session in, and what it is set to:
                    // so a test can see the hand-over and the switches arrive.
                    "where" => {
                        chunk(&session, &cwd);
                        turn_answer(&session, id);
                    }
                    // What the client said about files and terminals when it opened the
                    // session: an agent that is not told works on the wrong machine.
                    "caps" => {
                        chunk(&session, &caps);
                        turn_answer(&session, id);
                    }
                    // Which conversation this is, and how it was opened: a test can tell a
                    // resumed session from a fresh one without reading the agent's mind.
                    "session" => {
                        let how = if resumed { "loaded" } else { "new" };
                        chunk(&session, &format!("{session_name} {how}"));
                        turn_answer(&session, id);
                    }
                    "model" => {
                        chunk(&session, &format!("{model} / {policy}"));
                        turn_answer(&session, id);
                    }
                    "slow" => {
                        // Five seconds of thinking, unless the person stops it. The stop is
                        // heard while the turn runs — it comes as a notification, and a turn
                        // that only looks after its answer is a turn that cannot be stopped.
                        // Nothing else is asked of the stand-in mid-turn; anything else that
                        // arrives while it thinks is dropped, which is its licence.
                        let deadline =
                            std::time::Instant::now() + std::time::Duration::from_secs(5);
                        while std::time::Instant::now() < deadline
                            && !CANCELLED.load(Ordering::SeqCst)
                        {
                            match lines_rx.recv_timeout(std::time::Duration::from_millis(20)) {
                                Ok(line) => {
                                    let method = serde_json::from_str::<Value>(&line)
                                        .ok()
                                        .and_then(|message| {
                                            message
                                                .get("method")
                                                .and_then(Value::as_str)
                                                .map(str::to_owned)
                                        });
                                    if method.as_deref() == Some("session/cancel") {
                                        CANCELLED.store(true, Ordering::SeqCst);
                                    }
                                }
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        }
                        if CANCELLED.swap(false, Ordering::SeqCst) {
                            turn_cancelled(&session, id);
                        } else {
                            turn_answer(&session, id);
                        }
                    }
                    "die" => {
                        std::process::exit(3);
                    }
                    other => {
                        chunk(&session, other);
                        turn_answer(&session, id);
                    }
                }
            }
            // The person stopped the answer: the turn ends as the agent's own word for
            // it, and the session goes on being a session.
            "session/cancel" => {
                CANCELLED.store(true, Ordering::SeqCst);
            }
            _ => {
                if let Some(id) = id {
                    send(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {"code": -32601, "message": "no such method"}
                    }));
                }
            }
        }
    }
}

/// One `session/update` notification carrying text.
/// Sends a `usage_update` when the run asks for one (`ACP_TEST_USAGE=used:size`), the way Hermes
/// does after a session is loaded (`acp_adapter/server.py::_send_usage_update`).
fn usage_if_asked(session: &str) {
    let Some(spec) = std::env::var_os("ACP_TEST_USAGE") else {
        return;
    };
    let spec = spec.to_string_lossy().to_string();
    let (used, size) = spec.split_once(':').unwrap_or((spec.as_str(), ""));
    let used: u64 = used.trim().parse().unwrap_or(0);
    let mut update = serde_json::Map::new();
    update.insert("sessionUpdate".to_owned(), json!("usage_update"));
    update.insert("used".to_owned(), json!(used));
    if let Ok(size) = size.trim().parse::<u64>() {
        update.insert("size".to_owned(), json!(size));
    }
    send(json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": session, "update": Value::Object(update)}
    }));
}

fn chunk(session: &str, text: &str) {
    send(json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": session,
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": text}
            }
        }
    }));
}

/// The refusal Hermes answers on a conversation whose turn was lost when it restarted.
///
/// The sentence is the agent's own (`acp_adapter/gateway_server.py::_unknown_recovery`), ids and all: the
/// panel has nothing else to read the cure from, so the stand-in says it word for word.
fn refused_lost_turn(session: &str, id: Option<Value>, lost: &str) {
    chunk(
        session,
        &format!(
            "unknown_execution: do not resend accepted input; a turn in this session was lost when the \
             gateway restarted and its outcome is unknown (your input is accepted and kept). Send \
             `/discard {lost}` here (or `hermes sessions discard {session}` in a terminal), then continue."
        ),
    );
    let Some(id) = id else { return };
    send(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": -32603, "message": "Internal error", "data": {"details": "unknown_execution"}}
    }));
}

/// One `session/update` notification carrying a compaction's phase, the way the standard spells it.
fn compaction(session: &str, id: &str, status: &str) {
    send(json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": session,
            "update": {
                "sessionUpdate": "compaction_update",
                "compactionId": id,
                "status": status
            }
        }
    }));
}

/// One `session/update` notification carrying a piece of reasoning.
fn thought(session: &str, text: &str) {
    send(json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": session,
            "update": {
                "sessionUpdate": "agent_thought_chunk",
                "content": {"type": "text", "text": text}
            }
        }
    }));
}

/// A request of our own, answered by the client.
fn request(id: u64, method: &str, params: Value) {
    send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
}

/// The answer to request `id`, reading and ignoring whatever else arrives meanwhile.
/// Waits for the client's answer to a question of ours.
///
/// The queue is the one the reading thread fills — the same queue a running turn listens
/// to — so a question asked mid-turn is answered mid-turn rather than after it.
fn wait_for_answer(lines: &std::sync::mpsc::Receiver<String>, id: u64) -> Option<Value> {
    while let Ok(line) = lines.recv() {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message.get("id").and_then(Value::as_u64) == Some(id) && message.get("method").is_none()
        {
            return Some(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }
    None
}

/// An answer to one of the client's requests.
/// Answers a request: the id goes back exactly as it came.
///
/// An id is opaque to both sides — a number for our own client, a UUID string for the official SDK — so it
/// is carried, not read.
fn answer(id: Option<Value>, result: Value) {
    let Some(id) = id else { return };
    send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

/// Answers one of the client's requests with a refusal.
fn answer_error(id: Option<Value>, message: &str) {
    let Some(id) = id else { return };
    send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": message}}));
}

/// Puts a switch of model to the person, the way Hermes does over a large session, and reads the answer.
///
/// True when they allowed it. The request's own shape is Hermes's: an `other` tool call whose title is the
/// warning, with `allow_once` / `reject_once` named "Switch anyway" and "Cancel".
fn confirm(
    lines: &std::sync::mpsc::Receiver<String>,
    next_id: &mut u64,
    session: &str,
    title: &str,
) -> bool {
    *next_id += 1;
    let asked = *next_id;
    request(
        asked,
        "session/request_permission",
        json!({
            "sessionId": session,
            "toolCall": {"toolCallId": "model-confirm", "title": title, "kind": "other"},
            "options": [
                {"optionId": "allow_once", "name": "Switch anyway", "kind": "allow_once"},
                {"optionId": "deny", "name": "Cancel", "kind": "reject_once"}
            ]
        }),
    );
    wait_for_answer(lines, asked)
        .and_then(|value| value.get("outcome").cloned())
        .and_then(|outcome| outcome.get("optionId").cloned())
        .and_then(|option| option.as_str().map(str::to_owned))
        .as_deref()
        == Some("allow_once")
}

/// One line out.
fn send(message: Value) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}
