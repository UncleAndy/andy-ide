//! The MCP server the agent talks to: streamable HTTP on the docker bridge.
//!
//! The agent lives in the `hermes-agent` container and cannot spawn this window — a GUI
//! process on the host, with no display in the container. Its MCP client therefore reaches
//! the window over the network: the endpoint is bound to the bridge address the container
//! uses for the host (`172.18.0.1` for the `hermes-net` bridge, or `ANDY_IDE_MCP_ADDR`),
//! and the ACP client hands the agent `http://<address>/mcp` when a conversation opens.
//!
//! The server speaks MCP's streamable HTTP: a `POST /mcp` carries one JSON-RPC message, a
//! request is answered with `200` and a JSON body, a notification with `202` and none. The
//! server stays stateless — no `Mcp-Session-Id` — so the client never opens the GET stream
//! and never sends `DELETE`.
//!
//! The answer does not wait for a frame. The screen a terminal shows is kept by the
//! session's parser, which the reader thread fills without any help from the draw loop, and
//! the window publishes its panes into a [`crate::terminals::View`] — the ids, the titles and
//! a read-only handle on each screen — together with the project it has in front, with
//! [`McpServer::publish`]. A connection thread answers from that copy, in the thread the
//! request arrived on.
//!
//! The first version of this server answered in the window's frame instead: the connection
//! queued a request and waited while the window drew. That answered nothing at all whenever
//! the window was not drawing — minimised, on another desktop, or with a compositor that
//! sends no frame callbacks — and every call from the agent timed out after ten seconds in a
//! window that had simply been left in the background.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};

use crate::terminals::View;

/// The address the agent's container uses for the host, unless told otherwise: the
/// `hermes-net` bridge gateway.
const DEFAULT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(172, 18, 0, 1));

/// The five tools: (name, description, input schema).
static TOOLS: LazyLock<[(&str, &str, Value); 5]> = LazyLock::new(|| {
    [
        (
            "ide_project_info",
            "The project open in the IDE window: its root directory (the directory that holds `.andy-ide`), its name, and the path of that `.andy-ide` directory. Ask this to learn which project is current.",
            json!({"type": "object", "properties": {}}),
        ),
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

/// The `tools/list` answer: the five tools with their schemas.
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

/// Asks the window for one answer, by the IDE's own method name.
type Ask<'a> = dyn Fn(&str, Value) -> Result<Value, String> + 'a;

/// Dispatches one MCP message and returns the answer to write back.
///
/// A notification (a message without an id, or `notifications/initialized`) gets no
/// answer: `Value::Null` is returned and the caller writes nothing.
fn handle(msg: &Value, ask: &Ask<'_>) -> Value {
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
                "ide_project_info" => "project",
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
            let result = match ask(ide_method, arguments) {
                Ok(result) => json!({
                    "content": [{"type": "text", "text": result.to_string()}],
                    "isError": false,
                }),
                Err(message) => json!({
                    "content": [{"type": "text", "text": message}],
                    "isError": true,
                }),
            };
            response(id.unwrap_or(Value::Null), result)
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

/// The MCP schema advertises `ide_terminal_id` as a string, but the IDE's answers parse it
/// as a number (`as_u64`). Convert the string form to the number before forwarding; a
/// number passes through; a string that does not parse is an error the caller turns into
/// `isError: true`.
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

/// The window's end of the MCP server: a TCP listener on the docker bridge.
pub struct McpServer {
    /// The address the agent is told to use.
    host: IpAddr,
    /// The port the listener took; the agent's URL carries it.
    port: u16,
    /// What the window published: the panes, read by the connection threads.
    view: Arc<Mutex<View>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl McpServer {
    /// Starts the server on the bridge address the agent's container reaches.
    ///
    /// The address is `ANDY_IDE_MCP_ADDR` when set, else the `hermes-net` bridge gateway.
    /// When that address is not there to bind — a docker network recreated under a
    /// different subnet — the docker bridges are tried one by one, and the log names the
    /// one that was taken.
    pub fn start() -> Result<Self, String> {
        let host = configured_host();
        match Self::start_on(host, View::default()) {
            Ok(server) => Ok(server),
            Err(error) => {
                tracing::warn!("{error}; looking for a docker bridge");
                for candidate in bridge_addresses() {
                    if let Ok(server) = Self::start_on(candidate, View::default()) {
                        tracing::info!(
                            address = %server.url(),
                            "the MCP server is on a docker bridge instead"
                        );
                        return Ok(server);
                    }
                }
                Err(error)
            }
        }
    }

    /// Starts the server on `host`, with the panes the window will publish, on a port the
    /// kernel picks.
    fn start_on(host: IpAddr, view: View) -> Result<Self, String> {
        let listener =
            TcpListener::bind((host, 0)).map_err(|error| format!("cannot bind {host}: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("cannot read the bound address: {error}"))?
            .port();
        // Non-blocking so the loop can notice the stop flag: a thread parked in `accept`
        // cannot be told to leave.
        let _ = listener.set_nonblocking(true);
        let view = Arc::new(Mutex::new(view));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let view = Arc::clone(&view);
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("mcp-http".to_owned())
                .spawn(move || accept(listener, view, stop))
                .map_err(|error| format!("cannot start the MCP listener thread: {error}"))?
        };
        Ok(Self {
            host,
            port,
            view,
            stop,
            thread: Some(thread),
        })
    }

    /// The URL the agent is given: the endpoint of this window's server.
    pub fn url(&self) -> String {
        format!("http://{}:{}/mcp", self.host, self.port)
    }

    /// The server of a check: loopback, a port the kernel picked, on the view given.
    #[cfg(test)]
    pub(crate) fn on_loopback(view: View) -> Self {
        Self::start_on(IpAddr::V4(Ipv4Addr::LOCALHOST), view).expect("the loopback server")
    }

    /// Copies the window's panes and the project in front into what the connection threads
    /// read.
    ///
    /// Called every frame and once for every project put in front (`App::adopt_project`), and
    /// cheap by design: a pane's screen is a handle on the session's parser, not the text, so
    /// this copies a few ids, titles and pointers. The copy outlives the frame that wrote it,
    /// which is the point — the agent is answered while the window is away, and the text it
    /// reads is whatever the reader thread has parsed by then.
    pub fn publish(
        &self,
        terminal: &crate::ui::terminal::Terminal,
        project: Option<&std::path::Path>,
    ) {
        let mut published = terminal.published();
        published.project = project.map(crate::terminals::ProjectInfo::of);
        let mut view = self
            .view
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *view = published;
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        // The listener is non-blocking, so the stop flag is all the listener thread needs
        // to leave `accept`. Connection threads are left to time out on their own: they
        // hold only shared state, and none of it outlives the process.
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The address the agent's container reaches, unless told otherwise.
fn configured_host() -> IpAddr {
    match std::env::var("ANDY_IDE_MCP_ADDR") {
        Ok(text) => match text.trim().parse() {
            Ok(address) => address,
            Err(error) => {
                tracing::warn!(%text, %error, "ANDY_IDE_MCP_ADDR is not an IP address");
                DEFAULT_HOST
            }
        },
        Err(_) => DEFAULT_HOST,
    }
}

/// The docker bridge addresses on this host, in the order they are tried.
///
/// A bridge is a host interface named `docker0` or `br-<id>`; the address on it is what
/// the container uses as its gateway. Which bridge belongs to the agent's network is not
/// something a window can know, so every one is offered and the first that binds wins.
#[cfg(unix)]
fn bridge_addresses() -> Vec<IpAddr> {
    use std::ffi::CStr;

    let mut found = Vec::new();
    // SAFETY: `getifaddrs` owns the list until `freeifaddrs`; every pointer read here is
    // read while the list is alive.
    unsafe {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return found;
        }
        let mut cursor = head;
        while !cursor.is_null() {
            let entry = &*cursor;
            if !entry.ifa_addr.is_null() && (*entry.ifa_addr).sa_family as i32 == libc::AF_INET {
                let name = CStr::from_ptr(entry.ifa_name).to_string_lossy();
                if name == "docker0" || name.starts_with("br-") {
                    let address = &*(entry.ifa_addr as *const libc::sockaddr_in);
                    found.push(IpAddr::V4(Ipv4Addr::from(
                        address.sin_addr.s_addr.to_ne_bytes(),
                    )));
                }
            }
            cursor = entry.ifa_next;
        }
        libc::freeifaddrs(head);
    }
    found
}

#[cfg(not(unix))]
fn bridge_addresses() -> Vec<IpAddr> {
    Vec::new()
}

/// The listener thread: one thread per connection, each answered in the window's frame.
fn accept(listener: TcpListener, view: Arc<Mutex<View>>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let view = Arc::clone(&view);
                std::thread::spawn(move || {
                    if let Err(error) = answer_one(stream, &view) {
                        tracing::warn!(%error, "an MCP connection failed");
                    }
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            // The listener was closed: the server is going away.
            Err(_) => break,
        }
    }
}

/// Reads one HTTP request, hands its JSON-RPC message to the dispatcher and writes the
/// answer back.
fn answer_one(mut stream: TcpStream, view: &Arc<Mutex<View>>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        // The client went away without a request.
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();

    let mut content_length = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            break;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse::<usize>().ok();
        }
    }

    if target != "/mcp" {
        return reply(&mut stream, "404 Not Found", "text/plain", b"");
    }
    if method != "POST" {
        return reply(&mut stream, "405 Method Not Allowed", "text/plain", b"");
    }
    let Some(length) = content_length else {
        return reply(&mut stream, "411 Length Required", "text/plain", b"");
    };
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let message: Value = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(error) => {
            let answer = error_response(Value::Null, -32700, &format!("parse error: {error}"));
            return reply(
                &mut stream,
                "400 Bad Request",
                "application/json",
                answer.to_string().as_bytes(),
            );
        }
    };
    if message.get("id").is_none() {
        // MCP: the server must not answer a notification.
        return reply(&mut stream, "202 Accepted", "text/plain", b"");
    }
    // Answered here, in the thread the request arrived on: no frame has to be drawn for it,
    // so a window that is minimised or on another desktop answers just the same.
    // The copy is taken under the lock and the reading happens outside it: a long tail over
    // a big scrollback must not hold up the frame that publishes the next one.
    let ask = |method: &str, params: Value| -> Result<Value, String> {
        let published = {
            let view = view.lock().unwrap_or_else(|poison| poison.into_inner());
            view.clone()
        };
        published.answer(method, &params)
    };
    let answer = handle(&message, &ask);
    reply(
        &mut stream,
        "200 OK",
        "application/json",
        answer.to_string().as_bytes(),
    )
}

/// Writes one HTTP response and closes the connection, which is what `Connection: close`
/// promises: the MCP client opens a new one for its next request.
fn reply(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

/// Sends one HTTP request to a check's server and reads the whole response (the server
/// closes the connection).
#[cfg(test)]
fn request(address: std::net::SocketAddr, head: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).expect("connect");
    stream.write_all(head.as_bytes()).expect("write");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read");
    split(&response)
}

/// One `POST /mcp` with a JSON body.
#[cfg(test)]
fn post(address: std::net::SocketAddr, body: &str) -> (String, String) {
    post_to(address, "/mcp", body)
}

#[cfg(test)]
fn post_to(address: std::net::SocketAddr, path: &str, body: &str) -> (String, String) {
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: test\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    request(address, &head)
}

/// The status line and the body of a response.
#[cfg(test)]
fn split(response: &str) -> (String, String) {
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((response, ""));
    (
        head.lines().next().unwrap_or_default().to_owned(),
        body.to_owned(),
    )
}

/// One `tools/call` sent to a loopback server: the JSON the agent reads out of the answer, or
/// the plain message of an error.
#[cfg(test)]
pub(crate) fn call_tool(server: &McpServer, name: &str, arguments: Value) -> Value {
    let address = std::net::SocketAddr::new(server.host, server.port);
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    });
    let (_, answer) = post(address, &body.to_string());
    let answer: Value = serde_json::from_str(&answer).expect("the answer is JSON");
    let text = answer["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    /// The server of a test: loopback, a port the kernel picked, no panes published.
    fn server() -> (McpServer, SocketAddr) {
        server_with(View::default())
    }

    /// The server of a test, with the panes the window published.
    fn server_with(view: View) -> (McpServer, SocketAddr) {
        let server = McpServer::on_loopback(view);
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), server.port);
        (server, address)
    }

    #[test]
    fn two_windows_get_two_endpoints() {
        // Every window starts its own server on a port the kernel picks, and each window
        // hands its agent its own URL: two projects never answer for each other, and no
        // window has to know that another exists.
        let first = McpServer::start_on(IpAddr::V4(Ipv4Addr::LOCALHOST), View::default())
            .expect("the first window");
        let second = McpServer::start_on(IpAddr::V4(Ipv4Addr::LOCALHOST), View::default())
            .expect("the second window");
        assert_ne!(
            first.url(),
            second.url(),
            "two windows must not share an endpoint"
        );
        for server in [&first, &second] {
            let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), server.port);
            let (status, body) = post(
                address,
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}"#,
            );
            assert_eq!(
                status,
                "HTTP/1.1 200 OK",
                "{} answered {status}",
                server.url()
            );
            assert!(
                body.contains("ide-terminal"),
                "{} answered {body:?}",
                server.url()
            );
        }
    }

    #[test]
    fn initialize_negotiates_the_protocol_version() {
        let ask = |_: &str, _: Value| -> Result<Value, String> { Ok(json!({})) };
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
            let answer = handle(&message, &ask);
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
        let ask = |_: &str, _: Value| -> Result<Value, String> { Ok(json!({})) };
        let message = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(handle(&message, &ask).is_null());
    }

    #[test]
    fn ping_answers_with_an_empty_result() {
        let ask = |_: &str, _: Value| -> Result<Value, String> { Ok(json!({})) };
        let message = json!({"jsonrpc": "2.0", "id": 3, "method": "ping"});
        let answer = handle(&message, &ask);
        assert_eq!(answer["id"], 3);
        assert_eq!(answer["result"], json!({}));
    }

    #[test]
    fn tools_list_offers_the_project_and_the_four_terminal_tools() {
        let ask = |_: &str, _: Value| -> Result<Value, String> { Ok(json!({})) };
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let answer = handle(&message, &ask);
        let tools = answer["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 5);
        let names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "ide_project_info",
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
        let project = tools[0]["inputSchema"]["properties"].as_object().unwrap();
        assert!(project.is_empty(), "ide_project_info takes no argument");
        let tail_lines = &tools[3]["inputSchema"]["properties"];
        assert_eq!(tail_lines["ide_terminal_id"]["type"], "string");
        assert_eq!(tail_lines["lines"]["type"], "integer");
        assert_eq!(tail_lines["lines"]["minimum"], 1);
        assert_eq!(tail_lines["lines"]["maximum"], 2000);
        let tail_calls = &tools[4]["inputSchema"]["properties"];
        assert_eq!(tail_calls["ide_terminal_id"]["type"], "string");
        assert_eq!(tail_calls["calls"]["type"], "integer");
        assert_eq!(tail_calls["calls"]["minimum"], 1);
        assert_eq!(tail_calls["calls"]["maximum"], 200);
    }

    #[test]
    fn an_unknown_method_is_a_method_not_found_error() {
        let ask = |_: &str, _: Value| -> Result<Value, String> { Ok(json!({})) };
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "no/such/method"});
        let answer = handle(&message, &ask);
        assert_eq!(answer["error"]["code"], -32601);
    }

    #[test]
    fn an_unknown_tool_is_an_invalid_params_error() {
        let ask = |_: &str, _: Value| -> Result<Value, String> { Ok(json!({})) };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "no_such_tool", "arguments": {}},
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["error"]["code"], -32602);
    }

    #[test]
    fn a_tool_call_is_answered_by_the_window() {
        let ask = |method: &str, _: Value| -> Result<Value, String> {
            assert_eq!(method, "list");
            Ok(json!({"terminals": [{"id": 1, "title": "bash", "alive": true}]}))
        };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {"name": "ide_terminal_list", "arguments": {}},
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["result"]["isError"], false);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("terminals"), "got {text:?}");
    }

    #[test]
    fn a_string_terminal_id_is_forwarded_as_the_number_the_ide_expects() {
        let ask = |method: &str, params: Value| -> Result<Value, String> {
            assert_eq!(method, "tail_lines");
            assert_eq!(params["ide_terminal_id"], 3);
            assert_eq!(params["lines"], 5);
            Ok(json!({"text": "line one\nline two", "truncated": false}))
        };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "ide_terminal_tail_lines",
                "arguments": {"ide_terminal_id": "3", "lines": 5},
            },
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["result"]["isError"], false);
    }

    #[test]
    fn a_numeric_terminal_id_passes_through_unchanged() {
        let ask = |method: &str, params: Value| -> Result<Value, String> {
            assert_eq!(method, "tail_calls");
            assert_eq!(params["ide_terminal_id"], 3);
            assert_eq!(params["calls"], 5);
            Ok(json!({"text": "line one\nline two", "truncated": false}))
        };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "ide_terminal_tail_calls",
                "arguments": {"ide_terminal_id": 3, "calls": 5},
            },
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["result"]["isError"], false);
    }

    #[test]
    fn an_unparseable_terminal_id_is_an_is_error_result() {
        let ask =
            |_: &str, _: Value| -> Result<Value, String> { panic!("the window must not be asked") };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "ide_terminal_tail_lines",
                "arguments": {"ide_terminal_id": "abc", "lines": 5},
            },
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["result"]["isError"], true);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("must be a number"), "got {text:?}");
    }

    #[test]
    fn an_answer_error_becomes_an_is_error_result() {
        let ask =
            |_: &str, _: Value| -> Result<Value, String> { Err("no terminal is open".to_owned()) };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "ide_terminal_list", "arguments": {}},
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["result"]["isError"], true);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("no terminal"), "got {text:?}");
    }

    #[test]
    fn an_initialize_request_is_answered_over_http() {
        let (_server, address) = server();
        let (status, body) = post(
            address,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}"#,
        );
        assert_eq!(status, "HTTP/1.1 200 OK");
        let answer: Value = serde_json::from_str(&body).expect("the body is JSON");
        assert_eq!(answer["id"], 1);
        assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(answer["result"]["serverInfo"]["name"], "ide-terminal");
    }

    #[test]
    fn a_notification_is_accepted_without_a_body() {
        let (_server, address) = server();
        let (status, body) = post(
            address,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        );
        assert_eq!(status, "HTTP/1.1 202 Accepted");
        assert!(body.is_empty(), "a notification got a body: {body:?}");
    }

    #[test]
    fn a_get_is_not_allowed() {
        let (_server, address) = server();
        let (status, _) = request(address, "GET /mcp HTTP/1.1\r\nHost: test\r\n\r\n");
        assert_eq!(status, "HTTP/1.1 405 Method Not Allowed");
    }

    #[test]
    fn another_path_is_not_found() {
        let (_server, address) = server();
        let (status, _) = post_to(address, "/elsewhere", "{}");
        assert_eq!(status, "HTTP/1.1 404 Not Found");
    }

    #[test]
    fn a_request_without_a_length_is_refused() {
        let (_server, address) = server();
        let (status, _) = request(address, "POST /mcp HTTP/1.1\r\nHost: test\r\n\r\n");
        assert_eq!(status, "HTTP/1.1 411 Length Required");
    }

    #[test]
    fn a_broken_body_is_a_bad_request() {
        let (_server, address) = server();
        let (status, _) = post(address, "{not json");
        assert_eq!(status, "HTTP/1.1 400 Bad Request");
    }

    #[test]
    fn a_tool_call_is_answered_without_a_frame() {
        // The regression this test holds: the answer used to be computed in the window's
        // frame, so a window that was not drawing answered nothing and every call from the
        // agent timed out. Now the connection is answered from what the window published, and
        // nothing here pumps a frame at all.
        let (_server, address) = server();
        let body = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"ide_terminal_list","arguments":{}}}"#;
        let (status, body) = post(address, body);
        assert_eq!(status, "HTTP/1.1 200 OK");
        let answer: Value = serde_json::from_str(&body).expect("the body is JSON");
        assert_eq!(answer["result"]["isError"], false);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("terminals"), "got {text:?}");
    }

    #[test]
    fn the_screen_of_a_real_shell_is_read_without_a_frame() {
        // The whole path, with a shell that really runs: the window publishes its pane, the
        // connection answers from the parser, and no frame is ever drawn here.
        let mut terminal = crate::ui::terminal::Terminal::new();
        terminal.ensure_started(80, 24);
        let (server, address) = server();
        terminal
            .write(b"echo marker-4711\n")
            .expect("the shell takes the line");

        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide_terminal_tail_lines","arguments":{"lines":20}}}"#;
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let mut seen = String::new();
        while std::time::Instant::now() < deadline {
            server.publish(&terminal, None);
            let (_, answer) = post(address, body);
            if answer.contains("marker-4711") {
                seen = answer;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            seen.contains("marker-4711"),
            "the marker never reached the answer: {seen}"
        );
        terminal.restart();
    }

    #[test]
    fn two_calls_at_once_are_each_answered() {
        // Two connections, two different calls, no window in between: each answer belongs to
        // the request that asked for it.
        let (_server, address) = server();
        let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide_terminal_list","arguments":{}}}"#;
        let active = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ide_terminal_active","arguments":{}}}"#;
        let first = std::thread::spawn(move || post(address, list));
        let second = std::thread::spawn(move || post(address, active));

        let (_, body) = first.join().expect("the first connection");
        let answer: Value = serde_json::from_str(&body).expect("the body is JSON");
        assert_eq!(answer["id"], 1);
        assert!(
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("terminals")
        );

        let (_, body) = second.join().expect("the second connection");
        let answer: Value = serde_json::from_str(&body).expect("the body is JSON");
        assert_eq!(answer["id"], 2);
        assert!(
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"id\":null")
        );
    }

    #[test]
    fn the_project_in_front_is_answered_without_a_frame() {
        // What the agent asks at the very start of a conversation: which project is this.
        // The answer comes from what the window published, not from a frame, so a window
        // that has not drawn yet answers just the same.
        let project = tempfile::tempdir().expect("a project");
        let root = project.path();
        let (server, _address) = server();
        let terminal = crate::ui::terminal::Terminal::new();
        server.publish(&terminal, Some(root));

        let answer = call_tool(&server, "ide_project_info", json!({}));
        let project = &answer["project"];
        assert_eq!(project["root"], root.display().to_string());
        assert_eq!(
            project["name"],
            root.file_name().unwrap().to_string_lossy().as_ref()
        );
        assert_eq!(
            project["ide_dir"],
            root.join(".andy-ide").display().to_string()
        );
    }

    #[test]
    fn a_project_put_in_front_replaces_the_answer() {
        // A move to another project is the same errand as a launch: the next call names
        // the project in front now, never the one before it.
        let first = tempfile::tempdir().expect("the first project");
        let second = tempfile::tempdir().expect("the second project");
        let (server, _address) = server();
        let terminal = crate::ui::terminal::Terminal::new();
        server.publish(&terminal, Some(first.path()));
        server.publish(&terminal, Some(second.path()));

        let answer = call_tool(&server, "ide_project_info", json!({}));
        assert_eq!(
            answer["project"]["root"],
            second.path().display().to_string()
        );
    }

    #[test]
    fn a_window_without_a_project_says_null() {
        let (server, _address) = server();
        let answer = call_tool(&server, "ide_project_info", json!({}));
        assert_eq!(answer["project"], Value::Null);
    }

    #[test]
    fn the_project_call_reaches_the_view() {
        let ask = |method: &str, _: Value| -> Result<Value, String> {
            assert_eq!(method, "project");
            Ok(json!({"project": {"root": "/p", "name": "p", "ide_dir": "/p/.andy-ide"}}))
        };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {"name": "ide_project_info", "arguments": {}},
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["result"]["isError"], false);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("/p/.andy-ide"), "got {text:?}");
    }
}
