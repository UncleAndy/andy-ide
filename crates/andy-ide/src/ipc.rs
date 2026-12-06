//! The window's end of the terminal-state IPC: a Unix socket in the project's
//! `.andy-ide/` that answers requests in the window's own frame.
//!
//! The socket speaks JSON lines, one request in and one answer out:
//!
//! ```text
//! → {"id":1,"method":"tail_lines","params":{"ide_terminal_id":2,"lines":50}}
//! ← {"id":1,"result":{...}}   |   ← {"id":1,"error":"..."}
//! ```
//!
//! A listener thread accepts one connection per request, reads the line and hands
//! the request to the window; the window answers it in its own frame (`pump`), and
//! the listener thread writes the answer back. The window is woken through a
//! `Change` callback, the same way the terminal's sessions wake it.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The window's end of the IPC: a Unix socket that answers terminal-state
/// requests in the window's own frame.
pub struct IpcServer {
    path: PathBuf,
    shared: Arc<Mutex<Shared>>,
    answered: Arc<Condvar>,
    wake: Arc<Mutex<Option<Change>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// One request from the socket: a JSON line.
#[derive(serde::Deserialize)]
pub struct Request {
    pub id: u64,
    pub method: String,
    pub params: serde_json::Value,
}

/// The answer to one request, written back as a JSON line.
pub struct Response {
    pub id: u64,
    pub result: Result<serde_json::Value, String>,
}

/// The window's end of the wake: a call asks the window for a frame.
pub type Change = std::sync::Arc<dyn Fn() + Send + Sync>;

/// What the listener thread and the window's frame share.
struct Shared {
    /// Requests the listener thread has read and the window has not answered yet.
    pending: VecDeque<Request>,
    /// Answers the window's frame has written and the listener thread has not sent yet.
    responses: VecDeque<Response>,
}

/// How long a request waits for the window's frame before the listener thread
/// answers with an error of its own.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

impl IpcServer {
    /// Starts the server on `<root>/.andy-ide/ipc.sock`.
    ///
    /// A socket left by a crash is a file that cannot be bound again, so a stale
    /// one is removed first. The listener thread is started here and stopped by
    /// [`Drop`].
    pub fn start(root: &Path) -> Result<Self, String> {
        let dir = root.join(".andy-ide");
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
        let path = dir.join("ipc.sock");
        if path.exists() {
            std::fs::remove_file(&path).map_err(|error| {
                format!("cannot remove stale socket {}: {error}", path.display())
            })?;
        }
        let listener = UnixListener::bind(&path)
            .map_err(|error| format!("cannot bind {}: {error}", path.display()))?;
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
            std::thread::spawn(move || serve(listener, shared, answered, wake, stop))
        };
        Ok(Self {
            path,
            shared,
            answered,
            wake,
            stop,
            thread: Some(thread),
        })
    }

    /// Points the wake at the window that has just drawn a frame.
    ///
    /// The listener thread calls it when a request arrives, so the frame that
    /// answers the request is asked for even while the window is away.
    pub fn watch(&self, ctx: &egui::Context) {
        if let Ok(mut wake) = self.wake.lock()
            && wake.is_none()
        {
            let ctx = ctx.clone();
            *wake = Some(std::sync::Arc::new(move || ctx.request_repaint()));
        }
    }

    /// Answers the pending requests in the window's own frame.
    ///
    /// The answers are written by the listener thread, which is waiting on the
    /// shared state for the response with the request's id.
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

impl Drop for IpcServer {
    fn drop(&mut self) {
        // The listener is non-blocking, so the stop flag is all the listener thread
        // needs to leave `accept`; the socket file is removed only after the thread
        // is gone, so nothing is left to answer a client.
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The listener thread: one connection per request, answered in the window's frame.
fn serve(
    listener: UnixListener,
    shared: Arc<Mutex<Shared>>,
    answered: Arc<Condvar>,
    wake: Arc<Mutex<Option<Change>>>,
    stop: Arc<AtomicBool>,
) {
    // The listener is non-blocking so the loop can notice the stop flag: a thread
    // parked in `accept` cannot be told to leave, and a connection of its own is
    // not a reliable way to wake it.
    let _ = listener.set_nonblocking(true);
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = answer_one(stream, &shared, &answered, &wake);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            // The listener was closed: the server is going away.
            Err(_) => break,
        }
    }
}

/// Reads one request, hands it to the window and writes the answer back.
fn answer_one(
    mut stream: UnixStream,
    shared: &Arc<Mutex<Shared>>,
    answered: &Arc<Condvar>,
    wake: &Arc<Mutex<Option<Change>>>,
) -> std::io::Result<()> {
    let mut line = String::new();
    let read = BufReader::new(stream.try_clone()?).read_line(&mut line)?;
    if read == 0 {
        // The client went away without a request.
        return Ok(());
    }
    let request: Request = match serde_json::from_str(line.trim()) {
        Ok(request) => request,
        Err(error) => {
            // A line that is not a request gets an error answer, so the client does
            // not wait out its timeout for a reply nobody will write.
            let answer = serde_json::json!({
                "id": serde_json::Value::Null,
                "error": error.to_string(),
            });
            writeln!(stream, "{answer}")?;
            return Ok(());
        }
    };
    let id = request.id;
    {
        let mut shared = shared.lock().unwrap_or_else(|poison| poison.into_inner());
        shared.pending.push_back(request);
    }
    // The window is woken so the frame that answers the request is asked for: a
    // request that arrives while the window is away has nobody to answer it.
    if let Ok(wake) = wake.lock()
        && let Some(change) = wake.as_ref()
    {
        change();
    }
    let response = wait_for_answer(id, shared, answered);
    let answer = match response.result {
        Ok(result) => serde_json::json!({ "id": response.id, "result": result }),
        Err(error) => serde_json::json!({ "id": response.id, "error": error }),
    };
    writeln!(stream, "{answer}")
}

/// Waits for the window's frame to answer the request with this id.
///
/// The frame writes the answer and notifies; a request the window never answers
/// (the window is gone, or the frame never came) times out so the client is not
/// left hanging on a socket nobody will write to.
fn wait_for_answer(id: u64, shared: &Arc<Mutex<Shared>>, answered: &Arc<Condvar>) -> Response {
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    let mut shared = shared.lock().unwrap_or_else(|poison| poison.into_inner());
    loop {
        if let Some(index) = shared
            .responses
            .iter()
            .position(|response| response.id == id)
        {
            return shared
                .responses
                .remove(index)
                .expect("the position was just found");
        }
        let now = Instant::now();
        if now >= deadline {
            return Response {
                id,
                result: Err("the window did not answer in time".to_owned()),
            };
        }
        let (guard, timeout) = answered
            .wait_timeout(shared, deadline - now)
            .unwrap_or_else(|poison| poison.into_inner());
        shared = guard;
        if timeout.timed_out() {
            return Response {
                id,
                result: Err("the window did not answer in time".to_owned()),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    /// The socket path of a server on a tempdir.
    fn socket_path(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join(".andy-ide").join("ipc.sock")
    }

    #[test]
    fn a_request_is_answered_in_the_windows_frame() {
        // The transport: a client writes one JSON line, the window answers it in its own
        // frame (`pump`), and the client reads the answer back.
        let dir = tempfile::tempdir().unwrap();
        let mut server = IpcServer::start(dir.path()).unwrap();
        let mut stream = UnixStream::connect(server.path.clone()).unwrap();
        writeln!(stream, r#"{{"id":1,"method":"list","params":{{}}}}"#).unwrap();

        // The listener thread hands the request to the window; the frame is `pump`.
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.pending() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(server.pending() > 0, "the request never reached the window");
        let terminal = crate::ui::terminal::Terminal::new();
        server.pump(&terminal);

        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        let answer: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], 1);
        assert_eq!(answer["result"]["terminals"], serde_json::json!([]));
    }

    #[test]
    fn a_stale_socket_is_removed_at_start() {
        // A socket left by a crash is a file that cannot be bound again: the server
        // removes it and starts on the same path.
        let dir = tempfile::tempdir().unwrap();
        let path = socket_path(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "left by a crash").unwrap();
        let server = IpcServer::start(dir.path()).unwrap();
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_socket(),
            "the stale file was not replaced by a socket"
        );
        drop(server);
        assert!(!path.exists(), "the socket file outlived the server");
    }

    #[test]
    fn dropping_the_server_removes_the_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = socket_path(&dir);
        {
            let _server = IpcServer::start(dir.path()).unwrap();
            assert!(path.exists(), "the server did not create its socket");
        }
        assert!(!path.exists(), "the socket file outlived the server");
    }
}
