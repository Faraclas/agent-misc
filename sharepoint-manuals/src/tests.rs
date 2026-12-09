//! Offline unit and UTCP stage/search/dry-run tests for `sharepoint-manuals`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::cli;
use crate::generate::{
    self, DELETE_SAFETY_NOTE, HINT, MANUAL_NAME, ODATA_JSON_MIME, SHAREPOINT_TOKEN_VAR,
};
use crate::search_test;
use crate::utcp::Utcp;

const TEST_HOST: &str = "contoso.sharepoint.com";

fn tools_by_name(manual: &Value) -> BTreeMap<String, Value> {
    manual["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap().to_string(), t.clone()))
        .collect()
}

#[test]
fn validates_sharepoint_hostnames() {
    assert_eq!(
        generate::validate_host("contoso.sharepoint.com").unwrap(),
        "contoso.sharepoint.com"
    );
    assert_eq!(
        generate::validate_host("Contoso-Gov.SharePoint.us").unwrap(),
        "contoso-gov.sharepoint.us"
    );

    for bad in [
        "",
        "contoso",
        "localhost",
        "https://contoso.sharepoint.com",
        "contoso.sharepoint.com/sites/Eng",
        "contoso.sharepoint.com:443",
        "user@contoso.sharepoint.com",
        "contoso sharepoint.com",
        " contoso.sharepoint.com",
        ".contoso.sharepoint.com",
        "contoso.sharepoint.com.",
        "contoso..sharepoint.com",
        "-contoso.sharepoint.com",
        "contoso-.sharepoint.com",
        "127.0.0.1",
    ] {
        assert!(
            generate::validate_host(bad).is_err(),
            "expected '{bad}' to be rejected"
        );
    }
}

#[test]
fn generates_full_and_read_only_sharepoint_manuals() {
    assert!(
        HINT.chars().count() <= 60,
        "HINT is {} chars (must be <= 60)",
        HINT.chars().count()
    );

    // Default `generate` marks all 8 live-verified writes tested; `generate_with(..., &[])` marks writes untested.
    let shipped = generate::generate(TEST_HOST, false).unwrap();
    assert_eq!(shipped.report["untested_writes"], 0);

    let full = generate::generate_with(TEST_HOST, false, &[]).unwrap();
    let tools = tools_by_name(&full.manual);
    assert_eq!(tools.len(), 24);
    assert_eq!(full.report["total_tools"], 24);
    assert_eq!(full.report["reads"], 16);
    assert_eq!(full.report["writes"], 8);
    assert_eq!(full.report["untested_writes"], 8);
    assert_eq!(
        full.report["default_scope"],
        "https://contoso.sharepoint.com/.default"
    );

    let expected_auth = format!("Bearer ${{{SHAREPOINT_TOKEN_VAR}}}");
    for (name, tool) in &tools {
        let tpl = &tool["tool_call_template"];
        let method = tpl["http_method"].as_str().unwrap();
        let headers = tpl["headers"].as_object().unwrap();
        assert_eq!(headers["Authorization"], expected_auth, "{name}");
        assert_eq!(headers["Accept"], ODATA_JSON_MIME, "{name}");

        let desc = tool["description"].as_str().unwrap();
        let tags: Vec<&str> = tool["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();

        if method == "GET" {
            assert!(!headers.contains_key("Content-Type"), "{name}");
            assert!(!desc.starts_with("(untested) "), "{name}");
            assert!(!tags.contains(&"untested"), "{name}");
        } else {
            assert_eq!(headers["Content-Type"], ODATA_JSON_MIME, "{name}");
            assert!(desc.starts_with("(untested) "), "{name}: {desc}");
            assert!(tags.contains(&"untested"), "{name}");
        }

        if name.starts_with("delete_") {
            assert!(desc.ends_with(DELETE_SAFETY_NOTE), "{name}: {desc}");
        }
    }

    assert_eq!(
        tools["get_site_page"]["tool_call_template"]["url"],
        "https://contoso.sharepoint.com/{collection}/{site}/_api/sitepages/pages({page_id})"
    );
    assert_eq!(
        tools["save_site_page_draft"]["inputs"]["required"],
        json!(["collection", "site", "page_id", "Title", "CanvasContent1"])
    );
    assert_eq!(
        tools["search_site_and_tenant"]["tool_call_template"]["url"],
        "https://contoso.sharepoint.com/_api/search/query"
    );
    assert_eq!(
        tools["restore_recycle_bin_item"]["tool_call_template"]["url"],
        "https://contoso.sharepoint.com/{collection}/{site}/_api/web/recyclebin('{item_id}')/restore"
    );

    // Verified writes drop `(untested)` while keeping DELETE safety note.
    let partially_tested =
        generate::generate_with(TEST_HOST, false, &["create_site_page", "delete_site_page"])
            .unwrap();
    let pt_tools = tools_by_name(&partially_tested.manual);
    assert!(!pt_tools["create_site_page"]["description"]
        .as_str()
        .unwrap()
        .starts_with("(untested) "));
    assert!(pt_tools["delete_site_page"]["description"]
        .as_str()
        .unwrap()
        .ends_with(DELETE_SAFETY_NOTE));
    assert_eq!(partially_tested.report["untested_writes"], 6);
    assert!(generate::generate_with(TEST_HOST, false, &["get_web"]).is_err());

    // `--read-only` omits all 8 write tools and keeps all 16 read tools.
    let ro = generate::generate(TEST_HOST, true).unwrap();
    let ro_tools = tools_by_name(&ro.manual);
    assert_eq!(ro_tools.len(), 16);
    assert_eq!(ro.report["reads"], 16);
    assert_eq!(ro.report["writes"], 0);
    assert_eq!(
        ro.report["excluded_when_read_only"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert!(ro_tools.contains_key("get_site_page"));
    assert!(ro_tools.contains_key("search_site_and_tenant"));
    assert!(!ro_tools.contains_key("create_site_page"));
    assert!(!ro_tools.contains_key("delete_site_page"));
}

#[test]
fn cli_writes_expected_files_and_validates_cases() {
    let cases = search_test::parse_cases(search_test::CASES).unwrap();
    assert_eq!(cases.len(), 10);

    let full = generate::generate(TEST_HOST, false).unwrap();
    let known = tools_by_name(&full.manual);
    for c in &cases {
        for t in &c.tools {
            let (m, tool) = t.split_once('.').unwrap();
            assert_eq!(m, MANUAL_NAME);
            assert!(
                known.contains_key(tool),
                "unknown tool in search-checks: {t}"
            );
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    let code = cli::run_from([
        "sharepoint-manuals",
        "generate",
        "--host",
        TEST_HOST,
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert!(out_dir.join("sharepoint.utcp.json").is_file());
    assert!(out_dir.join("scopes.md").is_file());
    assert!(out_dir.join("report.json").is_file());

    let bad_code = cli::run_from([
        "sharepoint-manuals",
        "generate",
        "--host",
        "https://contoso.sharepoint.com",
        "--out",
        out_dir.to_str().unwrap(),
    ]);
    assert_eq!(bad_code, 1);

    assert_eq!(
        cli::default_out_dir(TEST_HOST)
            .file_name()
            .and_then(|s| s.to_str()),
        Some(TEST_HOST)
    );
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

    let tmp = tempfile::tempdir().unwrap();
    let cfg_dir = tmp.path().join("cfg");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(cfg_dir.join(".env"), "SHAREPOINT_TOKEN=dummy-token\n").unwrap();

    let utcp = Utcp {
        bin,
        envs: vec![
            ("UTCP_CONFIG_DIR".into(), cfg_dir),
            ("UTCP_CACHE_DIR".into(), tmp.path().join("cache")),
            ("UTCP_STATE_DIR".into(), tmp.path().join("state")),
            ("UTCP_SOCKET_PATH".into(), tmp.path().join("utcp.sock")),
        ],
        direct: true,
    };
    utcp.check_version().unwrap();

    let manual_file = tmp.path().join("sharepoint.utcp.json");
    let gen = generate::generate(TEST_HOST, false).unwrap();
    fs::write(
        &manual_file,
        serde_json::to_string_pretty(&gen.manual).unwrap(),
    )
    .unwrap();

    utcp.output(&[
        "stage",
        MANUAL_NAME,
        manual_file.to_str().unwrap(),
        "--hint",
        HINT,
    ])
    .unwrap();

    let search_code = cli::run_search_test_with(&utcp, true, 5, None).unwrap();
    assert_eq!(search_code, 0, "search-test --staged had failing queries");

    // Verify dry-run request construction across GET, POST (body + zero-body), and DELETE.
    let dry_search = utcp
        .output(&[
            "call",
            "--staged",
            "--dry-run",
            "sharepoint.search_site_and_tenant",
            r#"{"querytext":"'LabVIEW path:https://contoso.sharepoint.com/sites/Eng'","rowlimit":10,"refiners":"'FileType,Author'"}"#,
        ])
        .unwrap();
    let search_preview: Value = serde_json::from_slice(&dry_search).unwrap();
    assert_eq!(search_preview["method"], "GET");
    assert_eq!(
        search_preview["url"],
        "https://contoso.sharepoint.com/_api/search/query"
    );
    assert_eq!(search_preview["query"]["rowlimit"], "10");

    let dry_save = utcp
        .output(&[
            "call",
            "--staged",
            "--dry-run",
            "sharepoint.save_site_page_draft",
            r#"{"collection":"sites","site":"Engineering","page_id":7,"Title":"Architecture","CanvasContent1":"<div>Hello</div>"}"#,
        ])
        .unwrap();
    let save_preview: Value = serde_json::from_slice(&dry_save).unwrap();
    assert_eq!(save_preview["method"], "POST");
    assert_eq!(
        save_preview["body"],
        json!({"Title": "Architecture", "CanvasContent1": "<div>Hello</div>"})
    );

    let dry_publish = utcp
        .output(&[
            "call",
            "--staged",
            "--dry-run",
            "sharepoint.publish_site_page",
            r#"{"collection":"sites","site":"Engineering","page_id":7}"#,
        ])
        .unwrap();
    let publish_preview: Value = serde_json::from_slice(&dry_publish).unwrap();
    assert_eq!(publish_preview["method"], "POST");
    assert_eq!(publish_preview["body"], json!({}));

    let dry_delete = utcp
        .output(&[
            "call",
            "--staged",
            "--dry-run",
            "sharepoint.delete_site_page",
            r#"{"collection":"sites","site":"Engineering","page_id":7}"#,
        ])
        .unwrap();
    let delete_preview: Value = serde_json::from_slice(&dry_delete).unwrap();
    assert_eq!(delete_preview["method"], "POST");
    assert!(delete_preview["url"]
        .as_str()
        .unwrap()
        .ends_with("/items(7)/recycle"));

    // With the manual active and none of it staged (another generator staged its own), `search-test --staged`
    // still finds it: `search --staged` searches the active manuals too.
    let other = tmp.path().join("other.utcp.json");
    fs::write(&other, r#"{"manual_version":"1.0.0","utcp_version":"1.0.0","tools":[{"name":"ping","description":"Ping.","inputs":{"type":"object"},"outputs":{"type":"object"},"tool_call_template":{"call_template_type":"http","http_method":"GET","url":"https://example.com/ping"}}]}"#).unwrap();
    utcp.output(&["promote", MANUAL_NAME]).unwrap();
    utcp.output(&["stage", "other", other.to_str().unwrap()])
        .unwrap();
    let search_code = cli::run_search_test_with(&utcp, true, 5, None).unwrap();
    assert_eq!(
        search_code, 0,
        "search-test --staged missed the active manual"
    );
}
