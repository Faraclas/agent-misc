//! Offline unit and UTCP load/dry-run tests for `ms-workiq-manuals`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use crate::generate::{
    self, EndpointTarget, COPILOT_CHAT_BASE_URL, COPILOT_V1_BASE_URL, HINT, MANUAL_NAME,
    WORKIQ_BASE_URL,
};
use crate::search_test;

#[test]
fn generates_workiq_and_copilot_chat_manuals() {
    assert!(
        HINT.chars().count() <= 60,
        "HINT is {} chars (must be <= 60)",
        HINT.chars().count()
    );

    let w = generate::generate(EndpointTarget::WorkIqRest);
    let w_tools = w.manual["tools"].as_array().unwrap();
    assert_eq!(w_tools.len(), 2);
    assert_eq!(w.report["total_tools"], 2);
    assert_eq!(w.report["live_verified_tools"], 0);
    assert_eq!(w.report["untested_tools"], 2);
    assert_eq!(
        w_tools[0]["tool_call_template"]["url"],
        format!("{WORKIQ_BASE_URL}/conversations")
    );
    assert_eq!(
        w_tools[1]["tool_call_template"]["url"],
        format!("{WORKIQ_BASE_URL}/conversations/{{conversationId}}/chat")
    );
    assert_eq!(
        w_tools[1]["inputs"]["required"],
        serde_json::json!(["conversationId", "message", "locationHint"])
    );
    assert!(
        w_tools[1]["inputs"]["properties"]["contextualResources"]["properties"]["webContext"]
            .is_object()
    );

    let c = generate::generate(EndpointTarget::CopilotChatGraph);
    let c_tools = c.manual["tools"].as_array().unwrap();
    assert_eq!(c_tools.len(), 5);
    assert_eq!(c.report["total_tools"], 5);
    assert_eq!(c.report["live_verified_tools"], 3);
    assert_eq!(c.report["untested_tools"], 2);

    assert_eq!(c_tools[0]["name"], "retrieve_context");
    assert_eq!(
        c_tools[0]["tool_call_template"]["url"],
        format!("{COPILOT_V1_BASE_URL}/retrieval")
    );
    assert!(!c_tools[0]["description"]
        .as_str()
        .unwrap()
        .starts_with("(untested)"));

    assert_eq!(c_tools[1]["name"], "list_meeting_ai_insights");
    assert_eq!(
        c_tools[1]["tool_call_template"]["url"],
        format!(
            "{COPILOT_V1_BASE_URL}/users/{{userId}}/onlineMeetings/{{onlineMeetingId}}/aiInsights"
        )
    );

    assert_eq!(c_tools[2]["name"], "get_meeting_ai_insight");
    assert_eq!(
        c_tools[2]["tool_call_template"]["url"],
        format!(
            "{COPILOT_V1_BASE_URL}/users/{{userId}}/onlineMeetings/{{onlineMeetingId}}/aiInsights/{{aiInsightId}}"
        )
    );

    assert_eq!(c_tools[3]["name"], "create_conversation");
    assert_eq!(
        c_tools[3]["tool_call_template"]["url"],
        format!("{COPILOT_CHAT_BASE_URL}/conversations")
    );
    assert!(c_tools[3]["description"]
        .as_str()
        .unwrap()
        .starts_with("(untested)"));

    assert_eq!(c_tools[4]["name"], "chat");
    assert_eq!(
        c_tools[4]["tool_call_template"]["url"],
        format!("{COPILOT_CHAT_BASE_URL}/conversations/{{conversationId}}/chat")
    );
    assert!(c_tools[4]["description"]
        .as_str()
        .unwrap()
        .starts_with("(untested)"));

    let cases = search_test::parse_cases(search_test::CASES).unwrap();
    assert_eq!(cases.len(), 6);
}

#[test]
fn stages_and_dry_runs_in_utcp_when_available() {
    let bin = match std::env::var_os("UTCP_BIN") {
        Some(p) => PathBuf::from(p),
        None => {
            if std::env::var_os("REQUIRE_UTCP").is_some() {
                panic!("REQUIRE_UTCP=1 set, but UTCP_BIN is missing");
            }
            return;
        }
    };
    crate::utcp::check_version(&bin).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let manual_file = tmp.path().join("workiq.utcp.json");
    let gen = generate::generate(EndpointTarget::CopilotChatGraph);
    fs::write(
        &manual_file,
        serde_json::to_string_pretty(&gen.manual).unwrap(),
    )
    .unwrap();

    let cfg_dir = tmp.path().join("cfg");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(cfg_dir.join(".env"), "WORKIQ_TOKEN=dummy-token\n").unwrap();

    let st = Command::new(&bin)
        .env("UTCP_CONFIG_DIR", &cfg_dir)
        .env("UTCP_CACHE_DIR", tmp.path().join("cache"))
        .env("UTCP_STATE_DIR", tmp.path().join("state"))
        .env("UTCP_SOCKET_PATH", tmp.path().join("utcp.sock"))
        .args([
            "--direct",
            "stage",
            MANUAL_NAME,
            manual_file.to_str().unwrap(),
            "--hint",
            HINT,
        ])
        .status()
        .unwrap();
    assert!(st.success());

    for (tool, args) in [
        (
            "workiq.retrieve_context",
            r#"{"queryString":"LabVIEW","dataSource":"sharePoint","maximumNumberOfResults":2}"#,
        ),
        (
            "workiq.list_meeting_ai_insights",
            r#"{"userId":"00000000-0000-0000-0000-000000000000","onlineMeetingId":"meeting-1"}"#,
        ),
        (
            "workiq.get_meeting_ai_insight",
            r#"{"userId":"00000000-0000-0000-0000-000000000000","onlineMeetingId":"meeting-1","aiInsightId":"insight-1"}"#,
        ),
        (
            "workiq.chat",
            r#"{"conversationId":"conv-123","message":{"text":"Summarize Q4 plan"},"locationHint":{"timeZone":"America/Chicago"},"contextualResources":{"webContext":{"isWebEnabled":false}}}"#,
        ),
    ] {
        let dry = Command::new(&bin)
            .env("UTCP_CONFIG_DIR", &cfg_dir)
            .env("UTCP_CACHE_DIR", tmp.path().join("cache"))
            .env("UTCP_STATE_DIR", tmp.path().join("state"))
            .env("UTCP_SOCKET_PATH", tmp.path().join("utcp.sock"))
            .args(["--direct", "call", "--staged", "--dry-run", tool, args])
            .output()
            .unwrap();
        assert!(
            dry.status.success(),
            "dry-run failed for {tool}: {}",
            String::from_utf8_lossy(&dry.stderr)
        );
    }
}

/// A `utcp` for `--utcp` that runs `bin` in the isolated setup under `root` (direct mode).
#[cfg(unix)]
fn isolated_utcp(bin: &std::path::Path, root: &std::path::Path, cfg: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = root.join("utcp-isolated.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nexport UTCP_CONFIG_DIR='{}' UTCP_CACHE_DIR='{}' UTCP_STATE_DIR='{}' UTCP_SOCKET_PATH='{}'\nexec '{}' --direct \"$@\"\n",
            cfg.display(),
            root.join("cache").display(),
            root.join("state").display(),
            root.join("utcp.sock").display(),
            bin.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

/// With `workiq` active and not staged (another generator staged its own), `search-test --staged` still
/// searches it: `search --staged` searches the active manuals too.
#[cfg(unix)]
#[test]
fn search_test_staged_finds_the_active_manual() {
    let Some(bin) = std::env::var_os("UTCP_BIN").map(PathBuf::from) else {
        assert!(
            std::env::var_os("REQUIRE_UTCP").is_none(),
            "REQUIRE_UTCP=1 set, but UTCP_BIN is missing"
        );
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("cfg");
    fs::create_dir_all(&cfg).unwrap();
    fs::write(cfg.join(".env"), "WORKIQ_TOKEN=dummy-token\n").unwrap();
    let utcp = isolated_utcp(&bin, tmp.path(), &cfg);
    let manual = tmp.path().join("workiq.utcp.json");
    let gen = crate::generate::generate(crate::generate::EndpointTarget::CopilotChatGraph);
    fs::write(&manual, serde_json::to_string_pretty(&gen.manual).unwrap()).unwrap();
    let other = tmp.path().join("other.utcp.json");
    fs::write(&other, r#"{"manual_version":"1.0.0","utcp_version":"1.0.0","tools":[{"name":"ping","description":"Ping.","inputs":{"type":"object"},"outputs":{"type":"object"},"tool_call_template":{"call_template_type":"http","http_method":"GET","url":"https://example.com/ping"}}]}"#).unwrap();
    let run = |args: &[&str]| {
        let st = Command::new(&utcp).args(args).status().unwrap();
        assert!(st.success(), "utcp {args:?} failed");
    };
    run(&[
        "register",
        MANUAL_NAME,
        manual.to_str().unwrap(),
        "--hint",
        HINT,
    ]);
    run(&["stage", "other", other.to_str().unwrap()]);
    let code = crate::cli::run_search_test(crate::cli::SearchTestArgs {
        staged: true,
        utcp: Some(utcp.clone()),
        top: 5,
        cases: None,
    })
    .unwrap();
    assert_eq!(code, 0, "search-test --staged missed the active manual");
}
