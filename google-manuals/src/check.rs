//! `check` (maintainers): are Google's servers still what google-manuals was reviewed against? For each server it
//! asks for the tool list (`tools/list` over MCP 2026-07-28; Google answers it without a sign-in) and each tool's
//! scopes (`/.well-known/oauth-protected-resource/<tool>`), and compares them with `google-tools.json`. It also checks
//! that the scopes google-manuals asks for let every tool run. Reads no account data.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::config::{Product, PRODUCTS};
use crate::http::{Request, Transport};
use crate::tools::{self, Reviewed, ServerTools, ToolInfo};

const META: &str = r#"{"io.modelcontextprotocol/protocolVersion": "2026-07-28",
"io.modelcontextprotocol/clientInfo": {"name": "google-manuals check", "version": "1"},
"io.modelcontextprotocol/clientCapabilities": {}}"#;

/// A tool list page, or why there is none.
fn tools_page(transport: &mut Transport, url: &str, cursor: Option<&str>) -> Result<Value, String> {
    let meta: Value = serde_json::from_str(META).expect("META is JSON");
    let mut params = json!({ "_meta": meta });
    if let Some(c) = cursor {
        params["cursor"] = json!(c);
    }
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": params});
    let resp = transport(&Request {
        method: "POST",
        url: url.to_string(),
        headers: vec![
            ("Content-Type".into(), "application/json".into()),
            (
                "Accept".into(),
                "application/json, text/event-stream".into(),
            ),
            ("MCP-Protocol-Version".into(), "2026-07-28".into()),
            ("Mcp-Method".into(), "tools/list".into()),
        ],
        body: Some(body.to_string().into_bytes()),
    })?;
    if resp.status != 200 {
        return Err(format!("tools/list: HTTP {}", resp.status));
    }
    let v: Value = serde_json::from_slice(&resp.body).map_err(|e| format!("tools/list: {e}"))?;
    v.get("result")
        .cloned()
        .ok_or_else(|| format!("tools/list: no result ({})", v["error"]))
}

/// The scopes Google lists for `tool` (short names, sorted).
fn tool_scopes(transport: &mut Transport, url: &str, tool: &str) -> Result<Vec<String>, String> {
    let origin = url.split("/mcp/").next().unwrap_or(url);
    let resp = transport(&Request {
        method: "GET",
        url: format!("{origin}/.well-known/oauth-protected-resource/{tool}"),
        headers: vec![("Accept".into(), "application/json".into())],
        body: None,
    })?;
    if resp.status != 200 {
        return Err(format!(
            "{tool}: protected-resource metadata: HTTP {}",
            resp.status
        ));
    }
    let v: Value = serde_json::from_slice(&resp.body).map_err(|e| format!("{tool}: {e}"))?;
    let mut scopes: Vec<String> = v["scopes_supported"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| {
            s.strip_prefix(crate::config::SCOPE_PREFIX)
                .unwrap_or(s)
                .to_string()
        })
        .collect();
    scopes.sort();
    Ok(scopes)
}

/// What one server lists now.
pub fn live_server(transport: &mut Transport, product: &Product) -> Result<ServerTools, String> {
    let url = tools::url(product);
    let mut tools = ServerTools::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = tools_page(transport, &url, cursor.as_deref())?;
        for t in page["tools"].as_array().into_iter().flatten() {
            let Some(name) = t["name"].as_str() else {
                continue;
            };
            let read_only = t["annotations"]["readOnlyHint"] == true;
            let scopes = tool_scopes(transport, &url, name)?;
            tools.insert(name.to_string(), ToolInfo { read_only, scopes });
        }
        match page["nextCursor"].as_str() {
            Some(c) if !c.is_empty() => cursor = Some(c.to_string()),
            _ => break,
        }
    }
    Ok(tools)
}

/// The differences for one server, one line each (empty when it is as reviewed).
pub fn compare(
    product: &Product,
    reviewed: Option<&ServerTools>,
    live: &ServerTools,
) -> Vec<String> {
    let empty = ServerTools::new();
    let reviewed = reviewed.unwrap_or(&empty);
    let mut lines = Vec::new();
    for (name, t) in live {
        match reviewed.get(name) {
            None => lines.push(format!("  new      {name} ({})", kind(t))),
            Some(r) if r.read_only != t.read_only => lines.push(format!(
                "  changed  {name}: now {} (was {})",
                kind(t),
                kind(r)
            )),
            Some(r) if r.scopes != t.scopes => lines.push(format!(
                "  changed  {name}: scopes now {} (were {})",
                t.scopes.join(", "),
                r.scopes.join(", ")
            )),
            Some(_) => {}
        }
    }
    for name in reviewed.keys().filter(|n| !live.contains_key(*n)) {
        lines.push(format!("  missing  {name}"));
    }
    for (name, t) in live {
        let mut full: Vec<&str> = product.scopes.to_vec();
        full.extend(crate::config::WORKSPACE_SCOPES);
        if let Some(why) = tools::uncovered(t, &full) {
            lines.push(format!(
                "  scopes   {name}: the sign-in profile can't run it ({why})"
            ));
        } else if t.read_only {
            let mut read: Vec<&str> = product.read_scopes.to_vec();
            read.extend(crate::config::WORKSPACE_SCOPES);
            if let Some(why) = tools::uncovered(t, &read) {
                lines.push(format!(
                    "  scopes   {name}: the --read-only profile can't run it ({why})"
                ));
            }
        }
    }
    lines
}

fn kind(t: &ToolInfo) -> &'static str {
    if t.read_only {
        "read"
    } else {
        "write"
    }
}

/// The result of `check`: the printed lines, how many servers differ or failed, and what Google lists now.
pub struct CheckResult {
    pub lines: Vec<String>,
    pub failures: usize,
    pub live: Reviewed,
}

pub fn run(transport: &mut Transport, reviewed: &Reviewed, today: &str) -> CheckResult {
    let mut lines = Vec::new();
    let mut failures = 0;
    let mut servers = BTreeMap::new();
    let mut total = 0;
    for p in &PRODUCTS {
        match live_server(transport, p) {
            Err(e) => {
                lines.push(format!("{}: could not read it: {e}", p.manual));
                failures += 1;
                if let Some(old) = reviewed.servers.get(p.name) {
                    servers.insert(p.name.to_string(), old.clone());
                }
            }
            Ok(live) => {
                let diffs = compare(p, reviewed.servers.get(p.name), &live);
                let status = if diffs.is_empty() { "ok" } else { "CHANGED" };
                lines.push(format!("{}: {status} ({} tools)", p.manual, live.len()));
                lines.extend(diffs.iter().cloned());
                failures += usize::from(!diffs.is_empty());
                total += live.len();
                servers.insert(p.name.to_string(), live);
            }
        }
    }
    lines.push(format!(
        "{total} tools listed; {}",
        if failures == 0 {
            "RESULT: PASS".to_string()
        } else {
            format!("RESULT: {failures} server(s) changed or failed")
        }
    ));
    CheckResult {
        lines,
        failures,
        live: Reviewed {
            checked: today.to_string(),
            servers,
        },
    }
}
