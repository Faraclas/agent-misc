//! What one tool call carries besides its arguments, for the transports that need it.
//!
//! The daemon and Direct Mode set the **caller** (the agent that runs `utcp`, from
//! [`crate::caller::detect_caller`]) around a request; [`crate::catalog::execute_loaded_tool`]
//! sets the **tool** being called (its input schema) and collects **notes** the transport has for
//! the caller. Both are tokio task-locals, so concurrent calls in the daemon never see each
//! other's, and the [`crate::transports::ClientTransport`] trait stays unchanged.
//!
//! Outside a scope (tests, library use) the getters return nothing and the transports behave as
//! before.

use serde_json::Value;
use std::future::Future;
use std::sync::Mutex;

tokio::task_local! {
    static CALLER: String;
    static TOOL: ToolCall;
}

/// The tool one call runs, as [`crate::catalog::execute_loaded_tool`] found it in the manual.
pub struct ToolCall {
    /// The tool's input schema as saved in the manual (JSON Schema object).
    pub input_schema: Value,
    notes: Mutex<Vec<String>>,
}

impl ToolCall {
    pub fn new(input_schema: Value) -> Self {
        Self {
            input_schema,
            notes: Mutex::new(Vec::new()),
        }
    }
}

/// Runs `fut` with `caller` as the calling agent's name.
pub async fn with_caller<F: Future>(caller: &str, fut: F) -> F::Output {
    CALLER.scope(caller.to_string(), fut).await
}

/// The calling agent's name, when a request set one.
pub fn caller() -> Option<String> {
    CALLER.try_with(Clone::clone).ok()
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
        add_note("dropped");

        let (seen, notes) = with_caller("zed", async {
            with_tool(
                ToolCall::new(serde_json::json!({"type": "object"})),
                async {
                    add_note("one");
                    add_note("one");
                    add_note("two");
                    (caller(), input_schema())
                },
            )
            .await
        })
        .await;
        assert_eq!(seen.0.as_deref(), Some("zed"));
        assert_eq!(seen.1, Some(serde_json::json!({"type": "object"})));
        assert_eq!(notes, vec!["one".to_string(), "two".to_string()]);
        assert_eq!(caller(), None);
    }
}
