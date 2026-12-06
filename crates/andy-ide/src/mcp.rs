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
//! The window answers in its own frame, exactly as the Unix-socket server it replaced did:
//! the connection thread queues the request and waits, [`McpServer::pump`] runs
//! `Terminal::answer_ipc` while the window draws, and the answer goes back to the thread.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// The next id for a request to the window. Unique per process, so an answer left over
/// from a timed-out request can never be taken for a newer one: the window answers by id.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The address the agent's container uses for the host, unless told otherwise: the
/// `hermes-net` bridge gateway.
const DEFAULT_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(172, 18, 0, 1));

/// How long a request waits for the window's frame before the connection answers with an
/// error of its own. Generous because the window draws on demand: the answer comes with a
/// frame, and a paused or busy window can take a moment to draw one.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// How often the connection asks for a frame while it waits.
///
/// One repaint request is not enough: a request that arrives while the window is already
/// drawing is drained by the next frame, but the frame that is under way can have drained
/// the queue just before the request was pushed, and an idle window has no other reason
/// to draw. Asking again closes that gap (it was a real answer lost in a live check).
const WAKE_EVERY: Duration = Duration::from_secs(1);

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
    shared: Arc<Mutex<Shared>>,
    answered: Arc<Condvar>,
    wake: Arc<Mutex<Option<Change>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// The window's end of the wake: a connection asks the window for a frame.
pub type Change = Arc<dyn Fn() + Send + Sync>;

/// One request from the agent, waiting for the window's frame.
pub struct Request {
    id: u64,
    method: String,
    params: Value,
}

/// The window's answer to one request.
pub struct Response {
    id: u64,
    result: Result<Value, String>,
}

/// What the connection threads and the window's frame share.
struct Shared {
    /// Requests the connection threads have read and the window has not answered yet.
    pending: VecDeque<Request>,
    /// Answers the window's frame has written and the connection threads have not sent yet.
    responses: VecDeque<Response>,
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
        match Self::start_on(host) {
            Ok(server) => Ok(server),
            Err(error) => {
                tracing::warn!("{error}; looking for a docker bridge");
                for candidate in bridge_addresses() {
                    if let Ok(server) = Self::start_on(candidate) {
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

    /// Starts the server on `host`, on a port the kernel picks.
    fn start_on(host: IpAddr) -> Result<Self, String> {
        let listener =
            TcpListener::bind((host, 0)).map_err(|error| format!("cannot bind {host}: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("cannot read the bound address: {error}"))?
            .port();
        // Non-blocking so the loop can notice the stop flag: a thread parked in `accept`
        // cannot be told to leave.
        let _ = listener.set_nonblocking(true);
        let shared = Arc::new(Mutex::new(Shared {
            pending: VecDeque::new(),
            responses: VecDeque::new(),
        }));
        let answered = Arc::new(Condvar::new());
        let wake = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let shared = Arc::clone(&shared);
            let answered = Arc::clone(&answered);
            let wake = Arc::clone(&wake);
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("mcp-http".to_owned())
                .spawn(move || accept(listener, shared, answered, wake, stop))
                .map_err(|error| format!("cannot start the MCP listener thread: {error}"))?
        };
        Ok(Self {
            host,
            port,
            shared,
            answered,
            wake,
            stop,
            thread: Some(thread),
        })
    }

    /// The URL the agent is given: the endpoint of this window's server.
    pub fn url(&self) -> String {
        format!("http://{}:{}/mcp", self.host, self.port)
    }

    /// Points the wake at the window that has just drawn a frame.
    ///
    /// A connection thread calls it when a request arrives, so the frame that answers the
    /// request is asked for even while the window is away.
    pub fn watch(&self, ctx: &egui::Context) {
        if let Ok(mut wake) = self.wake.lock()
            && wake.is_none()
        {
            let ctx = ctx.clone();
            *wake = Some(Arc::new(move || ctx.request_repaint()));
        }
    }

    /// Answers the pending requests in the window's own frame.
    ///
    /// The answers are read by the connection threads, which wait on the shared state for
    /// the response with the request's id.
    pub fn pump(&mut self, terminal: &crate::ui::terminal::Terminal) {
        let requests: Vec<Request> = {
            let mut shared = self
                .shared
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            shared.pending.drain(..).collect()
        };
        if requests.is_empty() {
            return;
        }
        let mut responses = Vec::with_capacity(requests.len());
        for request in requests {
            responses.push(Response {
                id: request.id,
                result: terminal.answer_ipc(&request.method, &request.params),
            });
        }
        {
            let mut shared = self
                .shared
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            shared.responses.extend(responses);
        }
        self.answered.notify_all();
    }

    /// How many requests are waiting for the window's frame.
    pub fn pending(&self) -> usize {
        self.shared
            .lock()
            .map(|shared| shared.pending.len())
            .unwrap_or(0)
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
fn accept(
    listener: TcpListener,
    shared: Arc<Mutex<Shared>>,
    answered: Arc<Condvar>,
    wake: Arc<Mutex<Option<Change>>>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let shared = Arc::clone(&shared);
                let answered = Arc::clone(&answered);
                let wake = Arc::clone(&wake);
                std::thread::spawn(move || {
                    if let Err(error) = answer_one(stream, &shared, &answered, &wake) {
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
fn answer_one(
    mut stream: TcpStream,
    shared: &Arc<Mutex<Shared>>,
    answered: &Arc<Condvar>,
    wake: &Arc<Mutex<Option<Change>>>,
) -> std::io::Result<()> {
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
    let ask = |method: &str, params: Value| -> Result<Value, String> {
        submit(method, params, shared, answered, wake)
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

/// Queues one request for the window and waits for its answer.
fn submit(
    method: &str,
    params: Value,
    shared: &Arc<Mutex<Shared>>,
    answered: &Arc<Condvar>,
    wake: &Arc<Mutex<Option<Change>>>,
) -> Result<Value, String> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    {
        let mut shared = shared.lock().unwrap_or_else(|poison| poison.into_inner());
        shared.pending.push_back(Request {
            id,
            method: method.to_owned(),
            params,
        });
    }
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    loop {
        // The window is woken so the frame that answers the request is asked for: a request
        // that arrives while the window is away has nobody to answer it. Asked again every
        // `WAKE_EVERY` while waiting, because one ask can land in a frame that already
        // drained the queue.
        if let Ok(wake) = wake.lock()
            && let Some(change) = wake.as_ref()
        {
            change();
        }
        let slice = Instant::now() + WAKE_EVERY;
        if let Some(response) = wait_for_answer(id, shared, answered, slice) {
            return response.result;
        }
        if Instant::now() >= deadline {
            return Err("the window did not answer in time".to_owned());
        }
    }
}

/// Waits up to `deadline` for the window's frame to answer the request with this id.
///
/// The frame writes the answer and notifies; `None` means the wait ran out and the caller
/// decides whether to ask for another frame or to give up.
fn wait_for_answer(
    id: u64,
    shared: &Arc<Mutex<Shared>>,
    answered: &Arc<Condvar>,
    deadline: Instant,
) -> Option<Response> {
    let mut shared = shared.lock().unwrap_or_else(|poison| poison.into_inner());
    loop {
        if let Some(index) = shared
            .responses
            .iter()
            .position(|response| response.id == id)
        {
            return Some(
                shared
                    .responses
                    .remove(index)
                    .expect("the position was just found"),
            );
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        let (guard, timeout) = answered
            .wait_timeout(shared, deadline - now)
            .unwrap_or_else(|poison| poison.into_inner());
        shared = guard;
        if timeout.timed_out() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    /// The server of a test: loopback, a port the kernel picked.
    fn server() -> (McpServer, SocketAddr) {
        let server = McpServer::start_on(IpAddr::V4(Ipv4Addr::LOCALHOST)).expect("the server");
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), server.port);
        (server, address)
    }

    /// Sends one HTTP request and reads the whole response (the server closes).
    fn request(address: SocketAddr, head: &str) -> (String, String) {
        let mut stream = TcpStream::connect(address).expect("connect");
        stream.write_all(head.as_bytes()).expect("write");
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read");
        split(&response)
    }

    /// One `POST /mcp` with a JSON body.
    fn post(address: SocketAddr, body: &str) -> (String, String) {
        post_to(address, "/mcp", body)
    }

    fn post_to(address: SocketAddr, path: &str, body: &str) -> (String, String) {
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: test\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        request(address, &head)
    }

    /// The status line and the body of a response.
    fn split(response: &str) -> (String, String) {
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((response, ""));
        (
            head.lines().next().unwrap_or_default().to_owned(),
            body.to_owned(),
        )
    }

    #[test]
    fn two_windows_get_two_endpoints() {
        // Every window starts its own server on a port the kernel picks, and each window
        // hands its agent its own URL: two projects never answer for each other, and no
        // window has to know that another exists.
        let first = McpServer::start_on(IpAddr::V4(Ipv4Addr::LOCALHOST)).expect("the first window");
        let second =
            McpServer::start_on(IpAddr::V4(Ipv4Addr::LOCALHOST)).expect("the second window");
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
    fn tools_list_offers_the_four_terminal_tools() {
        let ask = |_: &str, _: Value| -> Result<Value, String> { Ok(json!({})) };
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let answer = handle(&message, &ask);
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
    fn the_window_error_becomes_an_is_error_result() {
        let ask = |_: &str, _: Value| -> Result<Value, String> {
            Err("the window did not answer in time".to_owned())
        };
        let message = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": "ide_terminal_list", "arguments": {}},
        });
        let answer = handle(&message, &ask);
        assert_eq!(answer["result"]["isError"], true);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("did not answer"), "got {text:?}");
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
    fn a_tool_call_is_answered_in_the_windows_frame() {
        // The transport: a client posts a tool call, the window answers it in its own frame
        // (`pump`), and the client reads the answer back.
        let (mut server, address) = server();
        let body = r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"ide_terminal_list","arguments":{}}}"#;
        let head = format!(
            "POST /mcp HTTP/1.1\r\nHost: test\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut stream = TcpStream::connect(address).expect("connect");
        stream.write_all(head.as_bytes()).expect("write");

        // The connection thread hands the request to the window; the frame is `pump`.
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.pending() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(server.pending() > 0, "the request never reached the window");
        let terminal = crate::ui::terminal::Terminal::new();
        server.pump(&terminal);

        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read");
        let (status, body) = split(&response);
        assert_eq!(status, "HTTP/1.1 200 OK");
        let answer: Value = serde_json::from_str(&body).expect("the body is JSON");
        assert_eq!(answer["result"]["isError"], false);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("terminals"), "got {text:?}");
    }

    #[test]
    fn two_calls_are_answered_by_their_own_ids() {
        // The regression this test holds: answers used to be matched to the wrong request
        // when ids repeated. Two different calls, one pump, and each connection must read
        // the answer to its own question.
        let (mut server, address) = server();
        let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ide_terminal_list","arguments":{}}}"#;
        let active = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ide_terminal_active","arguments":{}}}"#;
        let mut first = TcpStream::connect(address).expect("connect");
        let mut second = TcpStream::connect(address).expect("connect");
        for (stream, body) in [(&mut first, list), (&mut second, active)] {
            let head = format!(
                "POST /mcp HTTP/1.1\r\nHost: test\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(head.as_bytes()).expect("write");
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.pending() < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(server.pending(), 2, "both requests must reach the window");
        let terminal = crate::ui::terminal::Terminal::new();
        server.pump(&terminal);

        let mut response = String::new();
        first.read_to_string(&mut response).expect("read");
        let (_, body) = split(&response);
        let answer: Value = serde_json::from_str(&body).expect("the body is JSON");
        assert_eq!(answer["id"], 1);
        assert!(
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("terminals")
        );

        let mut response = String::new();
        second.read_to_string(&mut response).expect("read");
        let (_, body) = split(&response);
        let answer: Value = serde_json::from_str(&body).expect("the body is JSON");
        assert_eq!(answer["id"], 2);
        assert!(
            answer["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"id\":null")
        );
    }
}
