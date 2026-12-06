//! The terminals as the MCP server reads them.
//!
//! The window owns its panes, and the agent's requests arrive on connection threads that
//! cannot wait for a frame: a window that is minimised, on another desktop, or otherwise
//! not drawing never runs one. So the window publishes what it has — the panes' ids, their
//! titles and a read-only handle on each screen — and the server answers from that copy, in
//! the thread the request arrived on. The screen itself lives in the session's parser,
//! behind a lock the reader thread already takes, so the reader that is not the window sees
//! the same text the window would draw.

use ide_term::ScreenView;

/// One terminal pane, as the `list` answer sees it.
#[derive(serde::Serialize)]
pub struct TerminalInfo {
    /// The stable id, the same one `ide_terminal_id` names.
    pub id: u64,
    /// What the tab says.
    pub title: String,
    /// Whether the shell is still running.
    pub alive: bool,
}

/// One pane as the agent may name it.
#[derive(Clone)]
pub struct PaneView {
    /// The stable id: what `ide_terminal_id` names.
    pub id: u64,
    /// What the tab says.
    pub title: String,
    /// The screen, read without the window.
    pub screen: ScreenView,
}

/// What the window publishes: its panes, and the one in front.
#[derive(Clone, Default)]
pub struct View {
    /// The panes, in the order of their tabs.
    pub panes: Vec<PaneView>,
    /// The pane in front, when there is one.
    pub active: Option<u64>,
}

impl View {
    /// Answers one request about the terminals.
    ///
    /// Methods: `list` (every pane), `active` (the pane in front, or null when none is
    /// open), `tail_lines` and `tail_calls` (the tail of one pane's screen, named by
    /// `ide_terminal_id` or the active one when the id is absent). `truncated` says the
    /// content held more than was asked for.
    pub fn answer(
        &self,
        method: &str,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        match method {
            "list" => Ok(serde_json::json!({ "terminals": self.list() })),
            "active" => Ok(serde_json::json!({ "id": self.active })),
            "tail_lines" => {
                let pane = self.pane_for(params)?;
                let lines = count_param(params, "lines", 1, 2000)?;
                let text = pane.screen.tail_lines(lines);
                let truncated = pane.screen.tail_lines(lines + 1) != text;
                Ok(serde_json::json!({ "text": text, "truncated": truncated }))
            }
            "tail_calls" => {
                let pane = self.pane_for(params)?;
                let calls = count_param(params, "calls", 1, 200)?;
                let text = pane.screen.tail_calls(calls);
                let truncated = pane.screen.tail_calls(calls + 1) != text;
                Ok(serde_json::json!({ "text": text, "truncated": truncated }))
            }
            _ => Err(format!("unknown method: {method}")),
        }
    }

    /// Every pane, for the `list` answer.
    pub fn list(&self) -> Vec<TerminalInfo> {
        self.panes
            .iter()
            .map(|pane| TerminalInfo {
                id: pane.id,
                title: pane.title.clone(),
                alive: pane.screen.is_alive(),
            })
            .collect()
    }

    /// The pane a request names: the one `ide_terminal_id` points at, or the active one
    /// when the id is absent.
    fn pane_for(&self, params: &serde_json::Value) -> Result<&PaneView, String> {
        match params.get("ide_terminal_id") {
            None => self
                .panes
                .iter()
                .find(|pane| Some(pane.id) == self.active)
                .ok_or_else(|| "no terminal is open".to_owned()),
            Some(id) => {
                let id = id
                    .as_u64()
                    .ok_or_else(|| "ide_terminal_id must be a number".to_owned())?;
                self.panes
                    .iter()
                    .find(|pane| pane.id == id)
                    .ok_or_else(|| format!("no terminal with id {id}"))
            }
        }
    }
}

/// A bounded count from a request's arguments.
fn count_param(
    params: &serde_json::Value,
    name: &str,
    min: u64,
    max: u64,
) -> Result<usize, String> {
    let value = params
        .get(name)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| format!("{name} must be a number"))?;
    if !(min..=max).contains(&value) {
        return Err(format!(
            "{name} must be between {min} and {max}, got {value}"
        ));
    }
    Ok(value as usize)
}
