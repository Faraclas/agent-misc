//! What one tool call carries besides its arguments, for the transports that need it.
//!
//! The daemon and Direct Mode set a **request** scope around a request ([`with_request`]): the
//! caller (the agent that runs `utcp`, from [`crate::caller::detect_caller`]), the call's approval
//! options (`--approve`, `--approval-wait`), a signal that the caller went away, and the approval
//! decisions made for it. [`crate::catalog::execute_loaded_tool`] sets the **tool** scope: the
//! manual and tool, the tool's input schema, where `approvals.toml` is, and notes the transport has
//! for the caller. Both are tokio task-locals, so concurrent calls in the daemon never see each
//! other's, and the [`crate::transports::ClientTransport`] trait stays unchanged.
//!
//! Outside a scope (tests, library use) the getters return nothing and the transports behave as
//! before.

use serde_json::Value;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use crate::paths::UtcpPaths;

tokio::task_local! {
    static REQUEST: Request;
    static TOOL: ToolCall;
}

/// One request from a caller (`utcp call` or `utcp batch`, in the daemon or Direct Mode).
#[derive(Default)]
pub struct Request {
    pub caller: String,
    /// `--approve <choice>`: the agent's answer to an approval question.
    pub approve: Option<String>,
    /// `--approval-wait`: `Some(None)` waits as long as it takes, `Some(Some(d))` up to `d`.
    pub approval_wait: Option<Option<Duration>>,
    /// Becomes `true` when the caller hung up (the daemon sees its connection close).
    pub gone: Option<tokio::sync::watch::Receiver<bool>>,
    approvals: Mutex<Vec<Value>>,
}

impl Request {
    pub fn new(caller: &str) -> Self {
        Self {
            caller: caller.to_string(),
            ..Self::default()
        }
    }
}

/// The tool one call runs, as [`crate::catalog::execute_loaded_tool`] found it in the manual.
pub struct ToolCall {
    /// The tool's input schema as saved in the manual (JSON Schema object).
    pub input_schema: Value,
    /// `(paths, manual, tool)`: where the approval rules are, and what they are looked up for.
    approvals: Option<(UtcpPaths, String, String)>,
    notes: Mutex<Vec<String>>,
}

impl ToolCall {
    pub fn new(input_schema: Value) -> Self {
        Self {
            input_schema,
            approvals: None,
            notes: Mutex::new(Vec::new()),
        }
    }

    /// Lets the transport answer a server's approval questions for `manual.tool`.
    pub fn with_approvals(mut self, paths: &UtcpPaths, manual: &str, tool: &str) -> Self {
        self.approvals = Some((paths.clone(), manual.to_string(), tool.to_string()));
        self
    }
}

/// Runs `fut` as one request.
pub async fn with_request<F: Future>(request: Request, fut: F) -> F::Output {
    REQUEST.scope(request, fut).await
}

/// Runs `fut` with `caller` as the calling agent's name and no other request options.
pub async fn with_caller<F: Future>(caller: &str, fut: F) -> F::Output {
    with_request(Request::new(caller), fut).await
}

/// The calling agent's name, when a request set one.
pub fn caller() -> Option<String> {
    REQUEST.try_with(|r| r.caller.clone()).ok()
}

/// The agent's `--approve` answer for this request.
pub fn approve() -> Option<String> {
    REQUEST.try_with(|r| r.approve.clone()).ok().flatten()
}

/// The request's `--approval-wait`, when given.
pub fn approval_wait() -> Option<Option<Duration>> {
    REQUEST.try_with(|r| r.approval_wait).ok().flatten()
}

/// Completes when the caller went away (never, when nobody watches the connection).
pub async fn caller_gone() {
    let rx = REQUEST.try_with(|r| r.gone.clone()).ok().flatten();
    match rx {
        Some(mut rx) => {
            if rx.wait_for(|gone| *gone).await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        None => std::future::pending::<()>().await,
    }
}

/// Keeps an approval decision with the request, for its activity entry.
pub fn record_approval(decision: Value) {
    let _ = REQUEST.try_with(|r| {
        if let Ok(mut a) = r.approvals.lock() {
            a.push(decision);
        }
    });
}

/// The approval decisions made in this request so far.
pub fn approvals() -> Vec<Value> {
    REQUEST
        .try_with(|r| r.approvals.lock().map(|a| a.clone()).unwrap_or_default())
        .unwrap_or_default()
}

/// Runs `fut` as the call of `tool`; returns its output and the notes collected meanwhile.
pub async fn with_tool<F: Future>(tool: ToolCall, fut: F) -> (F::Output, Vec<String>) {
    TOOL.scope(tool, async {
        let out = fut.await;
        let notes = TOOL
            .try_with(|t| t.notes.lock().map(|n| n.clone()).unwrap_or_default())
            .unwrap_or_default();
        (out, notes)
    })
    .await
}

/// The input schema of the tool being called, when inside [`with_tool`].
pub fn input_schema() -> Option<Value> {
    TOOL.try_with(|t| t.input_schema.clone()).ok()
}

/// Where to find the approval rules for the tool being called, and its manual and tool name.
pub fn approvals_target() -> Option<(UtcpPaths, String, String)> {
    TOOL.try_with(|t| t.approvals.clone()).ok().flatten()
}

/// Adds a note for the caller to the current call (shown with its answer). Outside a tool call
/// it is dropped.
pub fn add_note(note: impl Into<String>) {
    let note = note.into();
    let _ = TOOL.try_with(|t| {
        if let Ok(mut notes) = t.notes.lock() {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scopes_are_per_task_and_empty_outside() {
        assert_eq!(caller(), None);
        assert_eq!(input_schema(), None);
        assert_eq!(approve(), None);
        add_note("dropped");
        record_approval(serde_json::json!({"x": 1}));

        let mut request = Request::new("zed");
        request.approve = Some("ALLOW_ONCE".into());
        request.approval_wait = Some(None);
        let (seen, notes) = with_request(request, async {
            let out = with_tool(
                ToolCall::new(serde_json::json!({"type": "object"})),
                async {
                    add_note("one");
                    add_note("one");
                    add_note("two");
                    record_approval(serde_json::json!({"who": "rule"}));
                    (caller(), input_schema(), approve(), approval_wait())
                },
            )
            .await;
            assert_eq!(approvals(), vec![serde_json::json!({"who": "rule"})]);
            out
        })
        .await;
        assert_eq!(seen.0.as_deref(), Some("zed"));
        assert_eq!(seen.1, Some(serde_json::json!({"type": "object"})));
        assert_eq!(seen.2.as_deref(), Some("ALLOW_ONCE"));
        assert_eq!(seen.3, Some(None));
        assert_eq!(notes, vec!["one".to_string(), "two".to_string()]);
        assert_eq!(caller(), None);
    }

    #[tokio::test]
    async fn caller_gone_fires_when_the_connection_closes() {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let mut request = Request::new("zed");
        request.gone = Some(rx);
        with_request(request, async move {
            let waited = tokio::time::timeout(Duration::from_millis(50), caller_gone()).await;
            assert!(waited.is_err(), "not gone yet");
            tx.send(true).unwrap();
            tokio::time::timeout(Duration::from_secs(1), caller_gone())
                .await
                .expect("gone");
        })
        .await;
    }
}
