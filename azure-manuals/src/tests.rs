//! Offline unit and UTCP load, search, and dry-run tests for `azure-manuals`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};

use crate::cli::{self, GenerateArgs, SearchTestArgs};
use crate::generate::{
    self, AZURE_AI_HINT, AZURE_AI_MANUAL, AZURE_CORE_HINT, AZURE_CORE_MANUAL, AZURE_SCOPE,
    AZURE_TOKEN_VAR, BASE_URL, DELETE_NOTE, MANUALS, UNTESTED,
};
use crate::search_test;

#[test]
fn generates_expected_azure_core_and_ai_contracts() {
    assert!(AZURE_CORE_HINT.chars().count() <= 60);
    assert!(AZURE_AI_HINT.chars().count() <= 60);

    let gen = generate::generate(false);
    assert_eq!(gen.manuals.len(), 2);
    assert_eq!(gen.report["total_tools"], 30);
    assert_eq!(gen.report["read_only"], false);
    assert_eq!(gen.report["omitted_writes_in_read_only"], 0);
    assert_eq!(gen.report["manual_tool_counts"]["azure_core"], 17);
    assert_eq!(gen.report["manual_tool_counts"]["azure_ai"], 13);

    let core_tools = gen.manuals[AZURE_CORE_MANUAL]["tools"].as_array().unwrap();
    let ai_tools = gen.manuals[AZURE_AI_MANUAL]["tools"].as_array().unwrap();
    assert_eq!(core_tools.len(), 17);
    assert_eq!(ai_tools.len(), 13);

    let expected_header = format!("Bearer ${{{AZURE_TOKEN_VAR}}}");
    let mut write_names = BTreeSet::new();

    for (manual_name, tools) in [(AZURE_CORE_MANUAL, core_tools), (AZURE_AI_MANUAL, ai_tools)] {
        for t in tools {
            let name = t["name"].as_str().unwrap();
            let desc = t["description"].as_str().unwrap();
            let url = t["tool_call_template"]["url"].as_str().unwrap();
            let method = t["tool_call_template"]["http_method"].as_str().unwrap();
            let auth = t["tool_call_template"]["headers"]["Authorization"]
                .as_str()
                .unwrap();

            assert_eq!(auth, expected_header);
            assert!(url.starts_with(BASE_URL), "{manual_name}.{name}: {url}");
            assert!(
                url.contains("?api-version="),
                "{manual_name}.{name} missing api-version: {url}"
            );
            assert!(
                !url.contains("listKeys"),
                "{manual_name}.{name} must never expose listKeys"
            );

            let tags: Vec<&str> = t["tags"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();

            if matches!(method, "PUT" | "PATCH" | "DELETE") {
                write_names.insert(format!("{manual_name}.{name}"));
                assert!(
                    desc.starts_with(&format!("{UNTESTED} ")),
                    "{manual_name}.{name} write tool must start with {UNTESTED}"
                );
                assert!(tags.contains(&"untested"));
            } else {
                assert!(
                    !desc.starts_with(UNTESTED),
                    "{manual_name}.{name} read tool should not be marked untested"
                );
                assert!(!tags.contains(&"untested"));
            }

            if method == "DELETE" {
                assert_eq!(
                    format!("{manual_name}.{name}"),
                    "azure_ai.delete_deployment"
                );
                assert!(desc.contains(DELETE_NOTE));
            }
        }
    }

    assert_eq!(
        write_names,
        BTreeSet::from([
            "azure_core.create_or_update_resource_group".to_string(),
            "azure_ai.create_or_update_ai_account".to_string(),
            "azure_ai.create_or_update_deployment".to_string(),
            "azure_ai.delete_deployment".to_string(),
        ])
    );

    assert!(gen.scopes_markdown.contains(AZURE_TOKEN_VAR));
    assert!(gen.scopes_markdown.contains(AZURE_SCOPE));
    for line in gen.scopes_markdown.lines() {
        assert!(
            line.chars().count() <= 120,
            "scopes.md line > 120 chars: {line}"
        );
    }

    let excluded = gen.report["excluded_by_design"].as_array().unwrap();
    assert!(excluded
        .iter()
        .any(|e| e["category"] == "secret_and_key_retrieval"));
    assert!(excluded
        .iter()
        .any(|e| e["category"] == "destructive_resource_deletes"));
}

#[test]
fn read_only_keeps_cost_post_and_omits_writes() {
    let gen = generate::generate(true);
    assert_eq!(gen.report["read_only"], true);
    assert_eq!(gen.report["total_tools"], 26);
    assert_eq!(gen.report["omitted_writes_in_read_only"], 4);
    assert_eq!(gen.report["manual_tool_counts"]["azure_core"], 16);
    assert_eq!(gen.report["manual_tool_counts"]["azure_ai"], 10);

    let core_tools = gen.manuals[AZURE_CORE_MANUAL]["tools"].as_array().unwrap();
    let ai_tools = gen.manuals[AZURE_AI_MANUAL]["tools"].as_array().unwrap();

    assert!(core_tools
        .iter()
        .any(|t| t["name"] == "query_subscription_cost"
            && t["tool_call_template"]["http_method"] == "POST"));
    assert!(!core_tools
        .iter()
        .any(|t| t["name"] == "create_or_update_resource_group"));
    assert!(!ai_tools.iter().any(|t| matches!(
        t["name"].as_str(),
        Some("create_or_update_ai_account" | "create_or_update_deployment" | "delete_deployment")
    )));
}

#[test]
fn cli_generate_writes_files_to_temp_dir() {
    let tmp = tempfile::tempdir().unwrap();
    cli::run_generate(GenerateArgs {
        out: Some(tmp.path().to_path_buf()),
        stage: false,
        read_only: false,
        utcp: None,
    })
    .unwrap();

    for file in [
        "azure_core.utcp.json",
        "azure_ai.utcp.json",
        "report.json",
        "scopes.md",
    ] {
        assert!(tmp.path().join(file).is_file(), "missing {file}");
    }
}

#[test]
fn search_checks_file_has_twelve_valid_cases() {
    let cases = search_test::parse_cases(search_test::CASES).unwrap();
    assert_eq!(cases.len(), 12);

    let gen = generate::generate(false);
    let mut known = BTreeSet::new();
    for (m_name, manual) in &gen.manuals {
        for t in manual["tools"].as_array().unwrap() {
            known.insert(format!("{m_name}.{}", t["name"].as_str().unwrap()));
        }
    }

    for case in &cases {
        for target in &case.tools {
            assert!(
                known.contains(target),
                "line {}: unknown target tool {target}",
                case.line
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
    cli::run_generate(GenerateArgs {
        out: Some(out_dir.clone()),
        stage: false,
        read_only: false,
        utcp: None,
    })
    .unwrap();

    let cfg_dir = tmp.path().join("cfg");
    let cache_dir = tmp.path().join("cache");
    let state_dir = tmp.path().join("state");
    let sock_path = tmp.path().join("utcp.sock");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(
        cfg_dir.join(".env"),
        format!("{AZURE_TOKEN_VAR}=dummy-token\n"),
    )
    .unwrap();

    let run_utcp = |args: &[&str]| -> Result<Vec<u8>, String> {
        let out = Command::new(&bin)
            .env("UTCP_CONFIG_DIR", &cfg_dir)
            .env("UTCP_CACHE_DIR", &cache_dir)
            .env("UTCP_STATE_DIR", &state_dir)
            .env("UTCP_SOCKET_PATH", &sock_path)
            .arg("--direct")
            .args(args)
            .output()
            .map_err(|e| format!("failed to run {}: {e}", bin.display()))?;
        if !out.status.success() {
            return Err(format!(
                "utcp --direct {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(out.stdout)
    };

    for m in MANUALS {
        let manual_file = out_dir.join(format!("{}.utcp.json", m.name));
        run_utcp(&[
            "stage",
            m.name,
            manual_file.to_str().unwrap(),
            "--hint",
            m.hint,
        ])
        .unwrap();
    }

    let search_code = cli::run_search_test_with(
        &SearchTestArgs {
            staged: true,
            utcp: Some(bin.clone()),
            top: 5,
            cases: None,
        },
        run_utcp,
    )
    .unwrap();
    assert_eq!(search_code, 0, "search-test --staged had failing queries");

    let sub_id = "00000000-0000-0000-0000-000000000000";

    // 1. Read-only POST: query_subscription_cost
    let cost_raw = run_utcp(&[
        "call",
        "--staged",
        "--dry-run",
        "azure_core.query_subscription_cost",
        &json!({
            "subscriptionId": sub_id,
            "type": "ActualCost",
            "timeframe": "MonthToDate",
            "dataset": {
                "granularity": "Daily",
                "aggregation": {
                    "totalCost": { "name": "Cost", "function": "Sum" }
                }
            }
        })
        .to_string(),
    ])
    .unwrap();
    let cost_dry: Value = serde_json::from_slice(&cost_raw).unwrap();
    assert_eq!(cost_dry["method"], "POST");
    assert_eq!(
        cost_dry["url"],
        format!("{BASE_URL}/subscriptions/{sub_id}/providers/Microsoft.CostManagement/query?api-version=2023-11-01")
    );
    assert!(cost_dry["body"]["subscriptionId"].is_null());
    assert_eq!(cost_dry["body"]["type"], "ActualCost");

    // 2. GET with optional query params: list_model_capacities
    let cap_raw = run_utcp(&[
        "call",
        "--staged",
        "--dry-run",
        "azure_ai.list_model_capacities",
        &json!({
            "subscriptionId": sub_id,
            "modelFormat": "OpenAI",
            "modelName": "gpt-4o"
        })
        .to_string(),
    ])
    .unwrap();
    let cap_dry: Value = serde_json::from_slice(&cap_raw).unwrap();
    assert_eq!(cap_dry["method"], "GET");
    assert!(cap_dry["url"]
        .as_str()
        .unwrap()
        .contains("modelCapacities?api-version=2024-10-01"));

    // 3. PUT deployment provisioning: create_or_update_deployment
    let dep_raw = run_utcp(&[
        "call",
        "--staged",
        "--dry-run",
        "azure_ai.create_or_update_deployment",
        &json!({
            "subscriptionId": sub_id,
            "resourceGroupName": "rg-ai-demo",
            "accountName": "aoai-demo",
            "deploymentName": "gpt-4o-prod",
            "sku": { "name": "GlobalStandard", "capacity": 50 },
            "properties": {
                "model": { "format": "OpenAI", "name": "gpt-4o", "version": "2024-11-20" }
            }
        })
        .to_string(),
    ])
    .unwrap();
    let dep_dry: Value = serde_json::from_slice(&dep_raw).unwrap();
    assert_eq!(dep_dry["method"], "PUT");
    assert_eq!(dep_dry["body"]["sku"]["name"], "GlobalStandard");
    assert_eq!(dep_dry["body"]["properties"]["model"]["name"], "gpt-4o");

    // 4. DELETE model deployment: delete_deployment
    let del_raw = run_utcp(&[
        "call",
        "--staged",
        "--dry-run",
        "azure_ai.delete_deployment",
        &json!({
            "subscriptionId": sub_id,
            "resourceGroupName": "rg-ai-demo",
            "accountName": "aoai-demo",
            "deploymentName": "gpt-4o-prod"
        })
        .to_string(),
    ])
    .unwrap();
    let del_dry: Value = serde_json::from_slice(&del_raw).unwrap();
    assert_eq!(del_dry["method"], "DELETE");

    // With the manuals active and none staged (another generator staged its own), `search-test --staged`
    // still finds them: `search --staged` searches the active manuals too.
    let other = tmp.path().join("other.utcp.json");
    fs::write(
        &other,
        r#"{"manual_version":"1.0.0","utcp_version":"1.0.0","tools":[{"name":"ping","description":"Ping.","inputs":{"type":"object"},"outputs":{"type":"object"},"tool_call_template":{"call_template_type":"http","http_method":"GET","url":"https://example.com/ping"}}]}"#,
    )
    .unwrap();
    let promoted = MANUALS.iter().map(|m| m.name).collect::<Vec<_>>();
    run_utcp(&[["promote"].as_slice(), promoted.as_slice()].concat()).unwrap();
    run_utcp(&["stage", "other", other.to_str().unwrap()]).unwrap();
    let search_code = cli::run_search_test_with(
        &SearchTestArgs {
            staged: true,
            utcp: Some(bin.clone()),
            top: 5,
            cases: None,
        },
        run_utcp,
    )
    .unwrap();
    assert_eq!(
        search_code, 0,
        "search-test --staged missed the active manuals"
    );
}
