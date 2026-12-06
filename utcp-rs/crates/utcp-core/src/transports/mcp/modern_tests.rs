//! The modern (2026-07-28) client against the Node fixture (`tests/fixtures/mock_mcp_server.cjs`)
//! in its modern-only, dual-era and legacy modes, over stdio and Streamable HTTP. The fixture logs
//! every request it gets (method, params, HTTP headers), so the tests check what utcp sent, and
//! it validates the modern headers and `_meta` as the spec requires.

use super::*;
use serde_json::json;
use std::io::BufRead;
use std::path::{Path, PathBuf};

fn fixture() -> PathBuf {
    std::env::var_os("UTCP_TEST_FIXTURES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("fixtures")
        })
        .join("mock_mcp_server.cjs")
}

fn base(name: &str) -> crate::providers::base::BaseProvider {
    crate::providers::base::BaseProvider {
        name: name.to_string(),
        provider_type: crate::providers::base::ProviderType::Mcp,
        auth: None,
        allowed_communication_protocols: None,
    }
}

/// The fixture over stdio with `flags`, logging to `log`; `protocol` as a manual would save it.
fn stdio(name: &str, flags: &[&str], log: &Path, protocol: Option<&str>) -> McpProvider {
    let mut args = vec![fixture().display().to_string()];
    args.extend(flags.iter().map(|f| f.to_string()));
    McpProvider {
        base: base(name),
        url: None,
        headers: None,
        command: Some("node".to_string()),
        args: Some(args),
        env_vars: Some(HashMap::from([(
            "MOCK_MCP_LOG_FILE".to_string(),
            log.display().to_string(),
        )])),
        protocol: protocol.map(str::to_string),
    }
}

/// The fixture as a Streamable HTTP server; killed when dropped.
struct HttpServer {
    child: std::process::Child,
    url: String,
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn http_server(flags: &[&str], log: &Path) -> HttpServer {
    let mut child = std::process::Command::new("node")
        .arg(fixture())
        .arg("--http")
        .args(flags)
        .env("MOCK_MCP_LOG_FILE", log)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("start node");
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .expect("read PORT line");
    let port = line
        .trim()
        .strip_prefix("PORT ")
        .expect("PORT line")
        .to_string();
    HttpServer {
        child,
        url: format!("http://127.0.0.1:{port}/mcp"),
    }
}

fn http(name: &str, url: &str, protocol: Option<&str>) -> McpProvider {
    McpProvider {
        base: base(name),
        url: Some(url.to_string()),
        headers: None,
        command: None,
        args: None,
        env_vars: None,
        protocol: protocol.map(str::to_string),
    }
}

/// The requests the fixture logged, in order.
fn logged(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn methods(log: &Path) -> Vec<String> {
    logged(log)
        .iter()
        .map(|e| e["method"].as_str().unwrap().to_string())
        .collect()
}

async fn call(
    transport: &McpTransport,
    prov: &McpProvider,
    tool: &str,
    args: Value,
) -> Result<Value> {
    let args: HashMap<String, Value> = serde_json::from_value(args).unwrap();
    transport
        .call_tool(&format!("{}.{tool}", prov.base.name), args, prov)
        .await
}

/// A call as `execute_loaded_tool` makes it: inside a tool scope with the tool's input schema
/// and the caller set; returns the outcome and the notes for the caller.
async fn call_as(
    caller: &str,
    transport: &McpTransport,
    prov: &McpProvider,
    tool: &str,
    schema: Value,
    args: Value,
) -> (Result<Value>, Vec<String>) {
    crate::call_context::with_caller(
        caller,
        crate::call_context::with_tool(
            crate::call_context::ToolCall::new(schema),
            call(transport, prov, tool, args),
        ),
    )
    .await
}

fn tool_names(found: &McpDiscovery) -> Vec<String> {
    let mut names: Vec<String> = found.tools.iter().map(|t| t.name.clone()).collect();
    names.sort();
    names
}

fn modern_meta_of(entry: &Value) -> &Value {
    &entry["params"]["_meta"]
}

// ---- stdio ----------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_modern_server_is_found_and_spoken_to_without_initialize() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let discovery_prov = stdio("modstdio", &["--modern"], &log, None);

    let transport = McpTransport::new();
    let found = transport.discover(&discovery_prov).await.unwrap();
    assert_eq!(found.protocol, "2026-07-28");
    // stdio clients may ignore `x-mcp-header`, so nothing is left out.
    assert!(tool_names(&found).contains(&"bad_header".to_string()));
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    assert_eq!(methods(&log), ["server/discover", "tools/list"]);
    transport
        .deregister_tool_provider(&discovery_prov)
        .await
        .unwrap();

    // A call as the saved manual makes it: modern from the first request, no probe.
    std::fs::remove_file(&log).unwrap();
    let prov = stdio("modstdio", &["--modern"], &log, Some("2026-07-28"));
    let transport = McpTransport::new();
    let (who, notes) = call_as(
        "zed",
        &transport,
        &prov,
        "whoami",
        json!({"type": "object"}),
        json!({}),
    )
    .await;
    let who = who.unwrap();
    assert_eq!(who["clientInfo"]["name"], "utcp (Zed)");
    assert_eq!(who["clientInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(who["clientCapabilities"], json!({}));
    // The protocol plumbing is not passed on.
    assert!(who.get("resultType").is_none(), "{who}");
    assert!(who.get("_meta").is_none(), "{who}");
    assert!(notes.is_empty(), "{notes:?}");

    let echoed = call(&transport, &prov, "echo", json!({"tag": 7}))
        .await
        .unwrap();
    assert_eq!(echoed["tag"], 7);
    assert_eq!(
        methods(&log),
        ["server/discover", "tools/call", "tools/call"]
    );
    for entry in logged(&log) {
        assert_eq!(
            modern_meta_of(&entry)["io.modelcontextprotocol/protocolVersion"],
            "2026-07-28"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_legacy_and_dual_servers_are_told_apart_by_the_probe() {
    let dir = tempfile::tempdir().unwrap();

    let legacy_log = dir.path().join("legacy");
    let legacy = stdio("legstdio", &[], &legacy_log, None);
    let transport = McpTransport::new();
    let found = transport.discover(&legacy).await.unwrap();
    assert_eq!(found.protocol, "legacy");
    assert!(!tool_names(&found).contains(&"whoami".to_string()));
    // The probe is refused ("no such method"), then the legacy handshake.
    assert_eq!(
        methods(&legacy_log),
        ["server/discover", "initialize", "tools/list"]
    );
    transport.deregister_tool_provider(&legacy).await.unwrap();

    let dual_log = dir.path().join("dual");
    let dual = stdio("dualstdio", &["--dual"], &dual_log, None);
    let transport = McpTransport::new();
    let found = transport.discover(&dual).await.unwrap();
    assert_eq!(found.protocol, "2026-07-28");
    assert_eq!(methods(&dual_log), ["server/discover", "tools/list"]);
    transport.deregister_tool_provider(&dual).await.unwrap();

    // A manual written before 0.4.0 (no `protocol`) keeps the legacy handshake, without a probe.
    let old_log = dir.path().join("old");
    let old = stdio("oldstdio", &["--dual"], &old_log, None);
    let transport = McpTransport::new();
    call(&transport, &old, "echo", json!({"tag": 1}))
        .await
        .unwrap();
    assert_eq!(methods(&old_log), ["initialize", "tools/call"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_server_that_changed_era_is_still_reached_and_the_caller_told() {
    let dir = tempfile::tempdir().unwrap();

    // Saved as legacy, now modern-only: `initialize` is refused, the probe finds 2026-07-28.
    let log = dir.path().join("upgraded");
    let prov = stdio("upgraded", &["--modern"], &log, Some("legacy"));
    let transport = McpTransport::new();
    let (out, notes) = call_as(
        "terminal",
        &transport,
        &prov,
        "echo",
        json!({"type": "object"}),
        json!({"tag": 3}),
    )
    .await;
    assert_eq!(out.unwrap()["tag"], 3);
    assert_eq!(
        methods(&log),
        ["initialize", "server/discover", "tools/call"]
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains("MCP 2026-07-28") && notes[0].contains("utcp refresh upgraded"),
        "{notes:?}"
    );

    // Saved as modern, now legacy-only: the probe is refused, the legacy handshake works.
    let log = dir.path().join("downgraded");
    let prov = stdio("downgraded", &[], &log, Some("2026-07-28"));
    let transport = McpTransport::new();
    let (out, notes) = call_as(
        "terminal",
        &transport,
        &prov,
        "echo",
        json!({"type": "object"}),
        json!({"tag": 4}),
    )
    .await;
    assert_eq!(out.unwrap()["tag"], 4);
    assert_eq!(
        methods(&log),
        ["server/discover", "initialize", "tools/call"]
    );
    assert!(
        notes.len() == 1 && notes[0].contains("legacy MCP protocol"),
        "{notes:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_modern_server_errors_reach_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let prov = stdio("moderr", &["--modern"], &log, Some("2026-07-28"));
    let transport = McpTransport::new();
    let err = transport
        .mcp_request(&prov, "prompts/list", json!({}))
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("-32601"), "{err:#}");
}

// ---- Streamable HTTP --------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_modern_server_gets_the_protocol_headers_and_no_session() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let server = http_server(&["--modern"], &log);

    let transport = McpTransport::new();
    let found = transport
        .discover(&http("modhttp", &server.url, None))
        .await
        .unwrap();
    assert_eq!(found.protocol, "2026-07-28");
    // HTTP clients must leave out a tool with an invalid `x-mcp-header`, and say so.
    let names = tool_names(&found);
    assert!(names.contains(&"regional".to_string()), "{names:?}");
    assert!(!names.contains(&"bad_header".to_string()), "{names:?}");
    assert_eq!(found.warnings.len(), 1, "{:?}", found.warnings);
    assert!(
        found.warnings[0].contains("bad_header"),
        "{:?}",
        found.warnings
    );

    let prov = http("modhttp", &server.url, Some("2026-07-28"));
    let transport = McpTransport::new();
    let regional = found
        .tools
        .iter()
        .find(|t| t.name == "regional")
        .map(|t| serde_json::to_value(&t.inputs).unwrap())
        .unwrap();
    // A value that needs the Base64 sentinel in its header.
    let (out, _) = call_as(
        "zed",
        &transport,
        &prov,
        "regional",
        regional.clone(),
        json!({"region": "Zürich"}),
    )
    .await;
    assert_eq!(out.unwrap()["region"], "Zürich");
    let (who, _) = call_as(
        "zed",
        &transport,
        &prov,
        "whoami",
        json!({"type": "object"}),
        json!({}),
    )
    .await;
    assert_eq!(who.unwrap()["clientInfo"]["name"], "utcp (Zed)");

    let entries = logged(&log);
    let call_entry = entries
        .iter()
        .find(|e| e["params"]["name"] == "regional")
        .unwrap();
    let headers = &call_entry["headers"];
    assert_eq!(headers["mcp-protocol-version"], "2026-07-28");
    assert_eq!(headers["mcp-method"], "tools/call");
    assert_eq!(headers["mcp-name"], "regional");
    assert_eq!(headers["mcp-param-region"], "=?base64?WsO8cmljaA==?=");
    for entry in &entries {
        assert!(entry["headers"].get("mcp-session-id").is_none(), "{entry}");
        assert_eq!(
            modern_meta_of(entry)["io.modelcontextprotocol/protocolVersion"],
            "2026-07-28"
        );
    }

    // Without the tool's schema the `Mcp-Param-Region` header is missing: the server refuses,
    // and the error says what to do.
    let err = call(&transport, &prov, "regional", json!({"region": "x"}))
        .await
        .unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("utcp refresh"), "{msg}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_legacy_and_dual_servers_are_told_apart_by_the_probe() {
    let dir = tempfile::tempdir().unwrap();

    let legacy_log = dir.path().join("legacy");
    let legacy = http_server(&[], &legacy_log);
    let transport = McpTransport::new();
    let found = transport
        .discover(&http("leghttp", &legacy.url, None))
        .await
        .unwrap();
    assert_eq!(found.protocol, "legacy");
    assert_eq!(
        methods(&legacy_log),
        [
            "server/discover",
            "initialize",
            "notifications/initialized",
            "tools/list"
        ]
    );

    let dual_log = dir.path().join("dual");
    let dual = http_server(&["--dual"], &dual_log);
    let transport = McpTransport::new();
    let found = transport
        .discover(&http("dualhttp", &dual.url, None))
        .await
        .unwrap();
    assert_eq!(found.protocol, "2026-07-28");
    assert_eq!(methods(&dual_log), ["server/discover", "tools/list"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_server_that_needs_approvals_says_so_outside_a_tool_call() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let server = http_server(&["--modern"], &log);
    let prov = http("guard", &server.url, Some("2026-07-28"));
    let transport = McpTransport::new();
    // No tool scope: no approvals possible, so no elicitation capability is declared.
    let err = call(&transport, &prov, "guarded", json!({"to": "x"}))
        .await
        .unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("needs a client capability") && msg.contains("elicitation"),
        "{msg}"
    );
    let entry = &logged(&log)[0];
    assert_eq!(
        modern_meta_of(entry)["io.modelcontextprotocol/clientCapabilities"],
        json!({})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_server_that_changed_era_is_still_reached_and_the_caller_told() {
    let dir = tempfile::tempdir().unwrap();

    // Saved as modern, now legacy-only: the modern request gets a plain 400, utcp falls back.
    let log = dir.path().join("downgraded");
    let server = http_server(&[], &log);
    let prov = http("downhttp", &server.url, Some("2026-07-28"));
    let transport = McpTransport::new();
    let (out, notes) = call_as(
        "terminal",
        &transport,
        &prov,
        "echo",
        json!({"type": "object"}),
        json!({"tag": 5}),
    )
    .await;
    assert_eq!(out.unwrap()["tag"], 5);
    assert!(
        notes.len() == 1 && notes[0].contains("utcp refresh downhttp"),
        "{notes:?}"
    );
    // The next call goes straight to the legacy session.
    call(&transport, &prov, "echo", json!({"tag": 6}))
        .await
        .unwrap();
    assert_eq!(
        methods(&log),
        [
            "tools/call",
            "initialize",
            "notifications/initialized",
            "tools/call",
            "tools/call"
        ]
    );

    // Saved as legacy, now modern-only: `initialize` is refused, the probe finds 2026-07-28.
    let log = dir.path().join("upgraded");
    let server = http_server(&["--modern"], &log);
    let prov = http("uphttp", &server.url, Some("legacy"));
    let transport = McpTransport::new();
    let (out, notes) = call_as(
        "terminal",
        &transport,
        &prov,
        "echo",
        json!({"type": "object"}),
        json!({"tag": 8}),
    )
    .await;
    assert_eq!(out.unwrap()["tag"], 8);
    assert!(
        notes.len() == 1 && notes[0].contains("MCP 2026-07-28"),
        "{notes:?}"
    );
    assert_eq!(
        methods(&log),
        ["initialize", "server/discover", "tools/call"]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tool_error_results_are_errors_in_both_eras() {
    let dir = tempfile::tempdir().unwrap();
    for (flags, protocol) in [(&[][..], None), (&["--modern"][..], Some("2026-07-28"))] {
        let log = dir.path().join(format!("log{}", flags.len()));
        let prov = stdio("fails", flags, &log, protocol);
        let transport = McpTransport::new();
        let err = call(&transport, &prov, "fails", json!({}))
            .await
            .unwrap_err();
        assert_eq!(
            format!("{err:#}"),
            "the tool reported an error: it broke",
            "{flags:?}"
        );
        transport.deregister_tool_provider(&prov).await.unwrap();
    }
}
