//! The MCP server for the IDE's terminal state: a stdio binary speaking
//! JSON-RPC 2.0 over newline-delimited messages (MCP's own wire, not LSP's
//! Content-Length framing), exposing four `ide_terminal_*` tools that ask
//! the IDE over its Unix socket.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use serde_json::{Value, json};

/// The next id for a request to the IDE. Unique per process, so a response
/// left over from a timed-out request can never be taken for a newer one:
/// the IDE answers by id, and every request used to be `1`.
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The four tools: (name, description, input schema).
static TOOLS: LazyLock<[(&str, &str, Value); 4]> = LazyLock::new(|| {
    [
        (
            "ide_terminal_list",
            "List the terminals open in the IDE: each entry has an id, a title and whether the shell is alive.",
            json!({"type": "object", "properties": {}}),
        ),
        (
            "ide_terminal_active",
            "The id of the terminal in front in the IDE, or null when none is open.",
            json!({"type": "object", "properties": {}}),
        ),
        (
            "ide_terminal_tail_lines",
            "The last N lines of a terminal's content (scrollback and screen).",
            json!({
                "type": "object",
                "properties": {
                    "ide_terminal_id": {
                        "type": "string",
                        "description": "The terminal to read; the active one when absent.",
                    },
                    "lines": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 2000,
                        "description": "How many lines to return.",
                    },
                },
            }),
        ),
        (
            "ide_terminal_tail_calls",
            "A terminal's content from the Nth-last entered command (the command and its output).",
            json!({
                "type": "object",
                "properties": {
                    "ide_terminal_id": {
                        "type": "string",
                        "description": "The terminal to read; the active one when absent.",
                    },
                    "calls": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 200,
                        "description": "How many entered commands to go back.",
                    },
                },
            }),
        ),
    ]
});

/// The `tools/list` answer: the four tools with their schemas.
fn tools() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, description, schema)| {
            json!({
                "name": name,
                "description": description,
                "inputSchema": schema,
            })
        })
        .collect()
}

/// Dispatches one MCP message and returns the answer to write back.
///
/// A notification (a message without an id, or `notifications/initialized`)
/// gets no answer: `Value::Null` is returned and the caller writes nothing.
fn handle(msg: &Value, socket: &Path) -> Value {
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        return error_response(
            msg.get("id").cloned().unwrap_or(Value::Null),
            -32600,
            "Invalid Request",
        );
    };
    let id = msg.get("id").cloned();
    match method {
        "initialize" => {
            let requested = msg
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str);
            let protocol = match requested {
                Some("2025-06-18") | Some("2024-11-05") => requested.expect("just matched"),
                _ => "2025-06-18",
            };
            response(
                id.unwrap_or(Value::Null),
                json!({
                    "protocolVersion": protocol,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "ide-terminal", "version": env!("CARGO_PKG_VERSION")},
                }),
            )
        }
        "notifications/initialized" => Value::Null,
        "ping" => response(id.unwrap_or(Value::Null), json!({})),
        "tools/list" => response(id.unwrap_or(Value::Null), json!({ "tools": tools() })),
        "tools/call" => {
            let params = msg.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let ide_method = match name {
                "ide_terminal_list" => "list",
                "ide_terminal_active" => "active",
                "ide_terminal_tail_lines" => "tail_lines",
                "ide_terminal_tail_calls" => "tail_calls",
                _ => {
                    return error_response(
                        id.unwrap_or(Value::Null),
                        -32602,
                        &format!("unknown tool: {name}"),
                    );
                }
            };
            let mut arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if matches!(ide_method, "tail_lines" | "tail_calls")
                && let Err(message) = normalize_terminal_id(&mut arguments)
            {
                return response(
                    id.unwrap_or(Value::Null),
                    json!({
                        "content": [{"type": "text", "text": message}],
                        "isError": true,
                    }),
                );
            }
            response(
                id.unwrap_or(Value::Null),
                call_ide(socket, ide_method, arguments),
            )
        }
        _ => match id {
            Some(id) => error_response(id, -32601, "Method not found"),
            None => Value::Null,
        },
    }
}

/// A successful JSON-RPC response.
fn response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// A JSON-RPC error response.
fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    })
}

/// The MCP schema advertises `ide_terminal_id` as a string, but the IDE's
/// socket protocol parses it as a number (`as_u64`). Convert the string form
/// to the number before forwarding; a number passes through; a string that
/// does not parse is an error the caller turns into `isError: true`.
fn normalize_terminal_id(arguments: &mut Value) -> Result<(), String> {
    let Some(id) = arguments.get_mut("ide_terminal_id") else {
        return Ok(());
    };
    match id {
        Value::Number(_) => Ok(()),
        Value::String(text) => match text.parse::<u64>() {
            Ok(number) => {
                *id = json!(number);
                Ok(())
            }
            Err(_) => Err(format!(
                "ide_terminal_id must be a number, got the string {text:?}"
            )),
        },
        other => Err(format!("ide_terminal_id must be a number, got {other}")),
    }
}

/// Asks the IDE over its Unix socket and wraps the answer for `tools/call`.
///
/// The socket speaks JSON lines: one request in, one answer out. The answer is
/// returned as text content; a failure (the IDE is not running, it did not
/// answer in time, or it answered with an error) is `isError: true`.
fn call_ide(socket: &Path, method: &str, params: Value) -> Value {
    let mut stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        Err(error) => {
            return json!({
                "content": [{"type": "text", "text": format!("andy-ide is not running: {error}")}],
                "isError": true,
            });
        }
    };
    if let Err(error) = stream.set_read_timeout(Some(Duration::from_secs(5))) {
        return json!({
            "content": [{"type": "text", "text": format!("cannot set the read timeout: {error}")}],
            "isError": true,
        });
    }
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let request = json!({ "id": id, "method": method, "params": params });
    if let Err(error) = writeln!(stream, "{request}") {
        return json!({
            "content": [{"type": "text", "text": format!("cannot write to andy-ide: {error}")}],
            "isError": true,
        });
    }
    let mut line = String::new();
    match BufReader::new(stream).read_line(&mut line) {
        Ok(0) => {
            return json!({
                "content": [{"type": "text", "text": "andy-ide closed the connection without an answer".to_owned()}],
                "isError": true,
            });
        }
        Ok(_) => {}
        Err(error) => {
            return json!({
                "content": [{"type": "text", "text": format!("andy-ide did not answer: {error}")}],
                "isError": true,
            });
        }
    }
    let answer: Value = match serde_json::from_str(line.trim()) {
        Ok(answer) => answer,
        Err(error) => {
            return json!({
                "content": [{"type": "text", "text": format!("andy-ide answered with something that is not JSON: {error}")}],
                "isError": true,
            });
        }
    };
    if let Some(error) = answer.get("error") {
        return json!({
            "content": [{"type": "text", "text": error.to_string()}],
            "isError": true,
        });
    }
    let text = answer.get("result").cloned().unwrap_or(answer);
    json!({
        "content": [{"type": "text", "text": text.to_string()}],
        "isError": false,
    })
}

/// Serves one MCP session: reads newline-delimited JSON-RPC messages and
/// writes the answers back the same way.
///
/// MCP's stdio transport is one bare JSON object per line — not the
/// `Content-Length` framing LSP uses. A server that waited for a length
/// header deadlocked against every real client: the client sent a line and
/// waited for the answer, the server waited for a header that never came.
fn serve(reader: &mut impl BufRead, writer: &mut impl Write, socket: &Path) -> anyhow::Result<()> {
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return Ok(()), // EOF: the client closed stdin
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
        let message: Value = match serde_json::from_str(line.trim()) {
            Ok(message) => message,
            Err(error) => {
                eprintln!("ide-mcp: message is not JSON: {error}");
                return Ok(());
            }
        };
        let answer = handle(&message, socket);
        if !answer.is_null() {
            writeln!(writer, "{answer}")?;
            writer.flush()?;
        }
    }
}

fn main() -> anyhow::Result<()> {
    let socket = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            eprintln!("usage: ide-mcp <path-to-ipc.sock>");
            std::process::exit(2);
        });
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve(&mut stdin.lock(), &mut stdout.lock(), &socket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    /// A socket path that is never bound: a tool call must answer "not running".
    fn missing_socket() -> std::path::PathBuf {
        let dir = tempfile::tempdir().unwrap();
        dir.path().join("ipc.sock")
    }

    #[test]
    fn initialize_negotiates_the_protocol_version() {
        let socket = Path::new("/nonexistent");
        for (requested, expected) in [
            ("2025-06-18", "2025-06-18"),
            ("2024-11-05", "2024-11-05"),
            ("2026-01-01", "2025-06-18"),
            ("", "2025-06-18"),
        ] {
            let message = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {"protocolVersion": requested, "capabilities": {}},
            });
            let answer = handle(&message, socket);
            assert_eq!(
                answer["result"]["protocolVersion"], expected,
                "requested {requested:?}"
            );
            assert_eq!(
                answer["result"]["capabilities"]["tools"]["listChanged"],
                false
            );
            assert_eq!(answer["result"]["serverInfo"]["name"], "ide-terminal");
        }
    }

    #[test]
    fn the_initialized_notification_gets_no_answer() {
        let socket = Path::new("/nonexistent");
        let message = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(handle(&message, socket).is_null());
    }

    #[test]
    fn ping_answers_with_an_empty_result() {
        let socket = Path::new("/nonexistent");
        let message = json!({"jsonrpc": "2.0", "id": 3, "method": "ping"});
        let answer = handle(&message, socket);
        assert_eq!(answer["id"], 3);
        assert_eq!(answer["result"], json!({}));
    }

    #[test]
    fn tools_list_offers_the_four_terminal_tools() {
        let socket = Path::new("/nonexistent");
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let answer = handle(&message, socket);
        let tools = answer["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 4);
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "ide_terminal_list",
                "ide_terminal_active",
                "ide_terminal_tail_lines",
                "ide_terminal_tail_calls",
            ]
        );
        for tool in tools {
            assert!(
                tool["inputSchema"].is_object(),
                "{} has no inputSchema",
                tool["name"]
            );
        }
        let tail_lines = &tools[2]["inputSchema"]["properties"];
        assert_eq!(tail_lines["ide_terminal_id"]["type"], "string");
        assert_eq!(tail_lines["lines"]["type"], "integer");
        assert_eq!(tail_lines["lines"]["minimum"], 1);
        assert_eq!(tail_lines["lines"]["maximum"], 2000);
        let tail_calls = &tools[3]["inputSchema"]["properties"];
        assert_eq!(tail_calls["ide_terminal_id"]["type"], "string");
        assert_eq!(tail_calls["calls"]["type"], "integer");
        assert_eq!(tail_calls["calls"]["minimum"], 1);
        assert_eq!(tail_calls["calls"]["maximum"], 200);
    }

    #[test]
    fn an_unknown_method_is_a_method_not_found_error() {
        let socket = Path::new("/nonexistent");
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "no/such/method"});
        let answer = handle(&message, socket);
        assert_eq!(answer["error"]["code"], -32601);
    }

    #[test]
    fn an_unknown_tool_is_an_invalid_params_error() {
        let socket = Path::new("/nonexistent");
        let message = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "no_such_tool", "arguments": {}},
        });
        let answer = handle(&message, socket);
        assert_eq!(answer["error"]["code"], -32602);
    }

    #[test]
    fn a_tool_call_is_answered_by_the_ide_socket() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("ipc.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let request: Value = serde_json::from_str(line.trim()).unwrap();
            assert_eq!(request["method"], "list");
            writeln!(
                stream,
                r#"{{"id":1,"result":{{"terminals":[{{"id":1,"title":"bash","alive":true}}]}}}}"#
            )
            .unwrap();
        });
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {"name": "ide_terminal_list", "arguments": {}},
        });
        let answer = handle(&message, &socket);
        server.join().unwrap();
        assert_eq!(answer["result"]["isError"], false);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("terminals"), "got {text:?}");
    }

    #[test]
    fn two_calls_carry_different_ids() {
        // The regression this test holds: every request used to be `id: 1`, and
        // a response left over from a timed-out request was then taken by the
        // next call — the answers came back rotated. A unique id per request
        // makes the IDE's by-id matching safe.
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("ipc.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                let request: Value = serde_json::from_str(line.trim()).unwrap();
                seen.push(request["id"].as_u64().unwrap());
                writeln!(
                    stream,
                    "{{\"id\":{},\"result\":{{}}}}",
                    seen.last().unwrap()
                )
                .unwrap();
            }
            seen
        });
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {"name": "ide_terminal_list", "arguments": {}},
        });
        let _ = handle(&message, &socket);
        let _ = handle(&message, &socket);
        let seen = server.join().unwrap();
        assert_eq!(seen.len(), 2, "the server saw {seen:?}");
        assert_ne!(seen[0], seen[1], "the ids must differ: {seen:?}");
    }

    #[test]
    fn a_string_terminal_id_is_forwarded_as_the_number_the_ide_expects() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("ipc.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let request: Value = serde_json::from_str(line.trim()).unwrap();
            assert_eq!(request["method"], "tail_lines");
            assert_eq!(request["params"]["ide_terminal_id"], 3);
            assert_eq!(request["params"]["lines"], 5);
            writeln!(
                stream,
                r#"{{"id":1,"result":{{"text":"line one\nline two","truncated":false}}}}"#
            )
            .unwrap();
        });
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "ide_terminal_tail_lines",
                "arguments": {"ide_terminal_id": "3", "lines": 5},
            },
        });
        let answer = handle(&message, &socket);
        server.join().unwrap();
        assert_eq!(answer["result"]["isError"], false);
    }

    #[test]
    fn a_numeric_terminal_id_passes_through_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("ipc.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let request: Value = serde_json::from_str(line.trim()).unwrap();
            assert_eq!(request["method"], "tail_calls");
            assert_eq!(request["params"]["ide_terminal_id"], 3);
            assert_eq!(request["params"]["calls"], 5);
            writeln!(
                stream,
                r#"{{"id":1,"result":{{"text":"line one\nline two","truncated":false}}}}"#
            )
            .unwrap();
        });
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "ide_terminal_tail_calls",
                "arguments": {"ide_terminal_id": 3, "calls": 5},
            },
        });
        let answer = handle(&message, &socket);
        server.join().unwrap();
        assert_eq!(answer["result"]["isError"], false);
    }

    #[test]
    fn an_unparseable_terminal_id_is_an_is_error_result() {
        let socket = Path::new("/nonexistent");
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "ide_terminal_tail_lines",
                "arguments": {"ide_terminal_id": "abc", "lines": 5},
            },
        });
        let answer = handle(&message, socket);
        assert_eq!(answer["result"]["isError"], true);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("must be a number"), "got {text:?}");
    }

    #[test]
    fn a_tool_call_without_the_ide_answers_not_running() {
        let socket = missing_socket();
        let message = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "ide_terminal_list", "arguments": {}},
        });
        let answer = handle(&message, &socket);
        assert_eq!(answer["result"]["isError"], true);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("not running"), "got {text:?}");
    }

    #[test]
    fn the_wire_is_newline_delimited_json_not_content_length() {
        // The regression this test holds: MCP stdio is one bare JSON object per
        // line, and a server that waited for a Content-Length header (the LSP
        // habit) deadlocked against every real client.
        let socket = Path::new("/nonexistent");
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{}}}\n";
        let mut reader = std::io::Cursor::new(input.as_bytes());
        let mut output = Vec::new();
        serve(&mut reader, &mut output, socket).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(
            !text.contains("Content-Length"),
            "LSP framing leaked into the MCP wire: {text:?}"
        );
        assert!(text.ends_with('\n'), "the answer is not a line: {text:?}");
        let answer: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(answer["id"], 1);
        assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
    }

    #[test]
    fn several_messages_are_answered_in_order() {
        let socket = Path::new("/nonexistent");
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
        let mut reader = std::io::Cursor::new(input.as_bytes());
        let mut output = Vec::new();
        serve(&mut reader, &mut output, socket).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "one line per request: {lines:?}");
        assert!(lines[0].contains("\"id\":1"), "got {lines:?}");
        assert!(lines[1].contains("\"id\":2"), "got {lines:?}");
    }

    #[test]
    fn a_notification_gets_no_line() {
        let socket = Path::new("/nonexistent");
        let input = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";
        let mut reader = std::io::Cursor::new(input.as_bytes());
        let mut output = Vec::new();
        serve(&mut reader, &mut output, socket).unwrap();
        assert!(
            output.is_empty(),
            "a notification must not be answered: {output:?}"
        );
    }
}
