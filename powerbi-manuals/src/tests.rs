//! Offline unit tests and isolated UTCP stage / search-test / dry-run integration tests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};

use crate::generate::{
    self, DEFAULT_OAUTH_SCOPE, DELETE_NOTE, FILE_ANSWER, HINT, MANUAL_NAME, POST_READS,
    POWERBI_BASE_URL, POWERBI_TOKEN_VAR, TESTED_WRITES, UNTESTED_PREFIX,
};
use crate::search_test;

fn tools_by_name(manual: &Value) -> BTreeMap<String, Value> {
    manual["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|t| {
            (
                t["name"].as_str().expect("tool name").to_string(),
                t.clone(),
            )
        })
        .collect()
}

#[test]
fn generates_all_27_powerbi_tools_with_expected_contracts() {
    assert!(
        HINT.chars().count() <= 60,
        "utcp stage hint exceeds 60 chars: {} ({})",
        HINT.chars().count(),
        HINT
    );
    assert!(TESTED_WRITES.is_empty());

    let gen = generate::generate(false);
    let tools = tools_by_name(&gen.manual);
    assert_eq!(tools.len(), 26);
    assert_eq!(gen.report["total_tools"], 26);
    assert_eq!(gen.report["reads"], 20);
    assert_eq!(gen.report["writes"], 6);
    assert_eq!(gen.report["untested_writes"], 6);
    assert_eq!(gen.report["omitted_writes_in_read_only"], 0);
    assert_eq!(gen.report["oauth_default_scope"], DEFAULT_OAUTH_SCOPE);
    assert!(gen.scopes_markdown.contains(DEFAULT_OAUTH_SCOPE));

    let expected_auth = format!("Bearer ${{{POWERBI_TOKEN_VAR}}}");
    for (name, tool) in &tools {
        assert_eq!(
            tool["tool_call_template"]["headers"]["Authorization"], expected_auth,
            "{name} missing Authorization header"
        );
        let url = tool["tool_call_template"]["url"].as_str().unwrap();
        assert!(
            url.starts_with(POWERBI_BASE_URL),
            "{name} unexpected base URL: {url}"
        );
    }

    // Read-only POST DAX tools must NOT carry (untested) or untested tag
    for &dax_tool in POST_READS {
        let t = &tools[dax_tool];
        assert_eq!(t["tool_call_template"]["http_method"], "POST");
        let desc = t["description"].as_str().unwrap();
        assert!(
            !desc.starts_with(UNTESTED_PREFIX),
            "{dax_tool} is a read-only POST and must not be marked untested"
        );
        assert!(
            !t["tags"].as_array().unwrap().contains(&json!("untested")),
            "{dax_tool} must not carry untested tag"
        );
    }
    assert_eq!(
        tools["execute_dax_query"]["inputs"]["required"],
        json!(["groupId", "datasetId", "queries"])
    );
    assert_eq!(
        tools["execute_my_dax_query"]["inputs"]["required"],
        json!(["datasetId", "queries"])
    );

    // All 6 write mutations carry (untested) prefix and untested tag
    for write_name in [
        "create_workspace",
        "update_dataset_parameters",
        "refresh_dataset",
        "post_table_rows",
        "delete_table_rows",
        "start_report_export",
    ] {
        let t = &tools[write_name];
        let desc = t["description"].as_str().unwrap();
        assert!(
            desc.starts_with(UNTESTED_PREFIX),
            "{write_name} description missing {UNTESTED_PREFIX}: {desc}"
        );
        assert!(
            t["tags"].as_array().unwrap().contains(&json!("untested")),
            "{write_name} missing untested tag"
        );
    }

    // create_workspace targets workspaceV2=True
    assert_eq!(
        tools["create_workspace"]["tool_call_template"]["url"],
        format!("{POWERBI_BASE_URL}/groups?workspaceV2=True")
    );

    // delete_table_rows carries DELETE safety note
    let del_desc = tools["delete_table_rows"]["description"].as_str().unwrap();
    assert!(del_desc.ends_with(DELETE_NOTE), "got: {del_desc}");

    // start_report_export format enum
    assert_eq!(
        tools["start_report_export"]["inputs"]["properties"]["format"]["enum"],
        json!(["PDF", "PPTX", "PNG"])
    );

    // download_exported_report binary file contract
    let dl = &tools["download_exported_report"];
    assert_eq!(dl["tool_call_template"]["response_type"], "file");
    assert_eq!(dl["outputs"]["description"], FILE_ANSWER);
    for field in ["type", "path", "mime_type", "bytes", "filename"] {
        assert!(
            dl["outputs"]["properties"][field].is_object(),
            "download_exported_report missing outputs.properties.{field}"
        );
    }
}

#[test]
fn read_only_keeps_gets_and_dax_post_queries_while_omitting_writes() {
    let ro = generate::generate(true);
    let tools = tools_by_name(&ro.manual);
    assert_eq!(tools.len(), 20);
    assert_eq!(ro.report["total_tools"], 20);
    assert_eq!(ro.report["reads"], 20);
    assert_eq!(ro.report["writes"], 0);
    assert_eq!(ro.report["untested_writes"], 0);
    assert_eq!(ro.report["omitted_writes_in_read_only"], 6);

    // Both read-only DAX POST tools MUST remain present
    assert!(tools.contains_key("execute_dax_query"));
    assert!(tools.contains_key("execute_my_dax_query"));

    // All 6 write mutations MUST be omitted
    for write_name in [
        "create_workspace",
        "update_dataset_parameters",
        "refresh_dataset",
        "post_table_rows",
        "delete_table_rows",
        "start_report_export",
    ] {
        assert!(
            !tools.contains_key(write_name),
            "{write_name} must be omitted in --read-only mode"
        );
    }

    // Read-only scopes must not request ReadWrite permissions
    assert!(!ro.scopes_markdown.contains("ReadWrite"));
}

#[test]
fn search_checks_cases_are_valid_and_reference_emitted_tools() {
    let cases = search_test::parse_cases(search_test::CASES).expect("search-checks.txt must parse");
    assert_eq!(cases.len(), 10);

    let full = generate::generate(false);
    let known: BTreeSet<String> = full.manual["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| format!("{MANUAL_NAME}.{}", t["name"].as_str().unwrap()))
        .collect();

    for c in &cases {
        for t in &c.tools {
            assert!(
                known.contains(t),
                "tests/search-checks.txt line {} references unknown tool '{t}'",
                c.line
            );
        }
    }
}

#[test]
fn stages_searches_and_dry_runs_in_utcp_when_available() {
    let bin = match std::env::var_os("UTCP_BIN") {
        Some(p) => PathBuf::from(p),
        None => {
            if std::env::var_os("REQUIRE_UTCP").is_some() {
                panic!("REQUIRE_UTCP=1 set, but UTCP_BIN is missing");
            }
            return;
        }
    };
    crate::utcp::check_version(&bin).expect("UTCP_BIN version check");

    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let manual_file = out_dir.join("powerbi.utcp.json");
    let gen = generate::generate(false);
    fs::write(
        &manual_file,
        serde_json::to_string_pretty(&gen.manual).unwrap(),
    )
    .unwrap();
    fs::write(
        out_dir.join("report.json"),
        serde_json::to_string_pretty(&gen.report).unwrap(),
    )
    .unwrap();
    fs::write(out_dir.join("scopes.md"), &gen.scopes_markdown).unwrap();

    let cfg_dir = tmp.path().join("cfg");
    let cache_dir = tmp.path().join("cache");
    let state_dir = tmp.path().join("state");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(
        cfg_dir.join(".env"),
        format!("{POWERBI_TOKEN_VAR}=dummy-powerbi-token\n"),
    )
    .unwrap();

    #[cfg(unix)]
    let sock = tmp.path().join("utcp.sock").to_string_lossy().into_owned();
    #[cfg(windows)]
    let sock = format!(
        r"\\.\pipe\utcp-powerbi-test-{}",
        tmp.path().file_name().unwrap().to_string_lossy()
    );

    let run_isolated = |args: &[&str]| -> Result<Vec<u8>, String> {
        let out = Command::new(&bin)
            .env("UTCP_CONFIG_DIR", &cfg_dir)
            .env("UTCP_CACHE_DIR", &cache_dir)
            .env("UTCP_STATE_DIR", &state_dir)
            .env("UTCP_SOCKET_PATH", &sock)
            .arg("--direct")
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!(
                "utcp --direct {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(out.stdout)
    };

    // 1. Stage `powerbi` in isolated UTCP setup
    run_isolated(&[
        "stage",
        MANUAL_NAME,
        manual_file.to_str().unwrap(),
        "--hint",
        HINT,
    ])
    .expect("utcp stage failed");

    // 2. Run `search-test --staged` evaluation across all 10 built-in natural queries
    let cases = search_test::parse_cases(search_test::CASES).unwrap();
    let failures = crate::cli::evaluate_search_cases(&cases, 5, true, run_isolated)
        .expect("search-test evaluation failed");
    assert_eq!(failures, 0, "{failures} search-test case(s) failed");

    // 3. Dry-run representative GET (query), read-only POST (DAX), write POST, and binary download
    for (tool, args) in [
        (
            "powerbi.list_workspaces",
            r#"{"$filter":"state eq 'Active'","$top":10}"#,
        ),
        (
            "powerbi.execute_dax_query",
            r#"{"groupId":"00000000-0000-0000-0000-000000000001","datasetId":"00000000-0000-0000-0000-000000000002","queries":[{"query":"EVALUATE TOPN(5, 'Sales')"}],"serializerSettings":{"includeNulls":true}}"#,
        ),
        (
            "powerbi.start_report_export",
            r#"{"groupId":"00000000-0000-0000-0000-000000000001","reportId":"00000000-0000-0000-0000-000000000003","format":"PDF"}"#,
        ),
        (
            "powerbi.download_exported_report",
            r#"{"groupId":"00000000-0000-0000-0000-000000000001","reportId":"00000000-0000-0000-0000-000000000003","exportId":"exp-123"}"#,
        ),
    ] {
        let stdout = run_isolated(&["call", "--staged", "--dry-run", tool, args])
            .unwrap_or_else(|e| panic!("dry-run failed for {tool}: {e}"));
        let preview: Value = serde_json::from_slice(&stdout).expect("dry-run JSON");
        if tool == "powerbi.execute_dax_query" {
            // Confirm groupId/datasetId went to URL path and NOT duplicated in JSON body
            assert!(preview["body"].get("groupId").is_none());
            assert!(preview["body"].get("datasetId").is_none());
            assert_eq!(
                preview["body"]["queries"][0]["query"],
                "EVALUATE TOPN(5, 'Sales')"
            );
        }
        if tool == "powerbi.download_exported_report" {
            assert_eq!(preview["response_type"], "file");
        }
    }

    // With the manual active and none of it staged (another generator staged its own), `search-test --staged`
    // still finds it: `search --staged` searches the active manuals too.
    let other = tmp.path().join("other.utcp.json");
    fs::write(&other, r#"{"manual_version":"1.0.0","utcp_version":"1.0.0","tools":[{"name":"ping","description":"Ping.","inputs":{"type":"object"},"outputs":{"type":"object"},"tool_call_template":{"call_template_type":"http","http_method":"GET","url":"https://example.com/ping"}}]}"#).unwrap();
    run_isolated(&["promote", MANUAL_NAME]).expect("utcp promote failed");
    run_isolated(&["stage", "other", other.to_str().unwrap()]).expect("utcp stage failed");
    let failures = crate::cli::evaluate_search_cases(&cases, 5, true, run_isolated)
        .expect("search-test evaluation failed");
    assert_eq!(failures, 0, "search-test --staged missed the active manual");
}
