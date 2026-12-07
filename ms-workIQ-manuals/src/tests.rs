//! Offline unit and UTCP load/dry-run tests for `ms-workiq-manuals`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use crate::generate::{
    self, EndpointTarget, COPILOT_CHAT_BASE_URL, HINT, MANUAL_NAME, WORKIQ_BASE_URL,
};
use crate::search_test;

#[test]
fn generates_workiq_and_copilot_chat_manuals() {
    assert!(HINT.chars().count() <= 60);

    let w = generate::generate(EndpointTarget::WorkIqRest);
    let tools = w.manual["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    assert_eq!(
        tools[0]["tool_call_template"]["url"],
        format!("{WORKIQ_BASE_URL}/conversations")
    );
    assert_eq!(
        tools[1]["tool_call_template"]["url"],
        format!("{WORKIQ_BASE_URL}/conversations/{{conversationId}}/chat")
    );
    assert_eq!(
        tools[1]["inputs"]["required"],
        serde_json::json!(["conversationId", "message", "locationHint"])
    );
    assert!(
        tools[1]["inputs"]["properties"]["contextualResources"]["properties"]["webContext"]
            .is_object()
    );

    let c = generate::generate(EndpointTarget::CopilotChatGraph);
    assert_eq!(
        c.manual["tools"][0]["tool_call_template"]["url"],
        format!("{COPILOT_CHAT_BASE_URL}/conversations")
    );

    let cases = search_test::parse_cases(search_test::CASES).unwrap();
    assert_eq!(cases.len(), 3);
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
    let gen = generate::generate(EndpointTarget::WorkIqRest);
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

    let dry = Command::new(&bin)
        .env("UTCP_CONFIG_DIR", &cfg_dir)
        .env("UTCP_CACHE_DIR", tmp.path().join("cache"))
        .env("UTCP_STATE_DIR", tmp.path().join("state"))
        .env("UTCP_SOCKET_PATH", tmp.path().join("utcp.sock"))
        .args([
            "--direct",
            "call",
            "--staged",
            "--dry-run",
            "workiq.chat",
            r#"{"conversationId":"conv-123","message":{"text":"Summarize Q4 plan"},"locationHint":{"timeZone":"America/Chicago"},"contextualResources":{"webContext":{"isWebEnabled":false}}}"#,
        ])
        .output()
        .unwrap();
    assert!(
        dry.status.success(),
        "dry-run failed: {}",
        String::from_utf8_lossy(&dry.stderr)
    );
}
