//! Offline unit and UTCP load tests for `ms-graph-manuals` (no network access).

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use crate::config::{
    AnswerFormat, BodyKind, Config, ExtraParam, ManualConf, ToolSource, ToolSpec, API_VERSION,
};
use crate::generate::{self, DELETE_NOTE, UNTESTED};
use crate::http::{Request, Response};
use crate::search_test;
use crate::source::{self, Pins};
use crate::text::write_json;

const MINI_SPEC: &[u8] = include_bytes!("../tests/fixtures/mini-openapi.yaml");

fn mini_pins() -> Pins {
    Pins {
        repository: "microsoftgraph/msgraph-metadata".into(),
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        commit_date: "2026-12-01T00:00:00Z".into(),
        file: "openapi/v1.0/openapi.yaml".into(),
        api_version: API_VERSION.into(),
        sha256: source::sha256_hex(MINI_SPEC),
        length: MINI_SPEC.len() as u64,
    }
}

fn mini_config(read_only: bool) -> Config {
    const IF_MATCH_REQ: ExtraParam = ExtraParam {
        name: "If-Match",
        kind: "string",
        required: true,
        description: "Current eTag.",
    };
    const DRIVE_ID: ExtraParam = ExtraParam {
        name: "drive-id",
        kind: "string",
        required: true,
        description: "Drive ID.",
    };
    const PARENT_ID: ExtraParam = ExtraParam {
        name: "parent-id",
        kind: "string",
        required: true,
        description: "Parent folder ID.",
    };
    const FILENAME: ExtraParam = ExtraParam {
        name: "filename",
        kind: "string",
        required: true,
        description: "File name.",
    };
    const SECTION_ID: ExtraParam = ExtraParam {
        name: "onenoteSection-id",
        kind: "string",
        required: true,
        description: "Section ID.",
    };
    const HTML_BODY: ExtraParam = ExtraParam {
        name: "body",
        kind: "string",
        required: true,
        description: "HTML page content.",
    };

    Config {
        manuals: vec![
            ManualConf {
                name: "msgraph_files",
                title: "Files",
                hint: "OneDrive and SharePoint files",
            },
            ManualConf {
                name: "msgraph_search",
                title: "Search",
                hint: "Microsoft 365 search",
            },
            ManualConf {
                name: "msgraph_onenote",
                title: "OneNote",
                hint: "OneNote pages",
            },
            ManualConf {
                name: "msgraph_tasks",
                title: "Tasks",
                hint: "Planner tasks",
            },
            ManualConf {
                name: "msgraph_users",
                title: "Users",
                hint: "Microsoft 365 users",
            },
        ],
        tools: vec![
            ToolSpec {
                manual: "msgraph_users",
                name: "get_me",
                method: "GET",
                source: ToolSource::OpenApi {
                    path: "/me",
                    url_override: None,
                },
                summary: "Get signed-in user profile.",
                scopes: &["User.Read"],
                body_kind: BodyKind::None,
                answer_format: AnswerFormat::Auto,
                header_fields: &[],
                required_headers: &[],
                static_headers: &[],
                extra_params: &[],
                tested_write: false,
                tags: &["users"],
            },
            ToolSpec {
                manual: "msgraph_search",
                name: "search_query",
                method: "POST",
                source: ToolSource::OpenApi {
                    path: "/search/query",
                    url_override: None,
                },
                summary: "Search across Microsoft 365.",
                scopes: &["Files.Read.All"],
                body_kind: BodyKind::Json,
                answer_format: AnswerFormat::Auto,
                header_fields: &[],
                required_headers: &[],
                static_headers: &[],
                extra_params: &[],
                tested_write: false,
                tags: &["search"],
            },
            ToolSpec {
                manual: "msgraph_files",
                name: "download_item",
                method: "GET",
                source: ToolSource::OpenApi {
                    path: "/drives/{drive-id}/items/{driveItem-id}/content",
                    url_override: None,
                },
                summary: "Download file bytes.",
                scopes: &["Files.Read.All"],
                body_kind: BodyKind::None,
                answer_format: AnswerFormat::BinaryFile,
                header_fields: &[],
                required_headers: &[],
                static_headers: &[],
                extra_params: &[],
                tested_write: false,
                tags: &["files"],
            },
            ToolSpec {
                manual: "msgraph_files",
                name: "upload_new_item",
                method: "PUT",
                source: ToolSource::Overlay {
                    url_path: "/drives/{drive-id}/items/{parent-id}:/{filename}:/content?@microsoft.graph.conflictBehavior=fail",
                    body_schema: None,
                    response_schema: Some("microsoft.graph.driveItem"),
                    is_collection: false,
                },
                summary: "Upload new file without overwriting.",
                scopes: &["Files.ReadWrite.All"],
                body_kind: BodyKind::FileUpload,
                answer_format: AnswerFormat::Auto,
                header_fields: &[],
                required_headers: &[],
                static_headers: &[],
                extra_params: &[DRIVE_ID, PARENT_ID, FILENAME],
                tested_write: true,
                tags: &["files", "upload"],
            },
            ToolSpec {
                manual: "msgraph_files",
                name: "replace_item_content",
                method: "PUT",
                source: ToolSource::OpenApi {
                    path: "/drives/{drive-id}/items/{driveItem-id}/content",
                    url_override: None,
                },
                summary: "Conditionally replace file bytes with If-Match.",
                scopes: &["Files.ReadWrite.All"],
                body_kind: BodyKind::FileUpload,
                answer_format: AnswerFormat::Auto,
                header_fields: &["If-Match"],
                required_headers: &["If-Match"],
                static_headers: &[],
                extra_params: &[IF_MATCH_REQ],
                tested_write: true,
                tags: &["files", "replace"],
            },
            ToolSpec {
                manual: "msgraph_onenote",
                name: "create_page",
                method: "POST",
                source: ToolSource::OpenApi {
                    path: "/me/onenote/sections/{onenoteSection-id}/pages",
                    url_override: None,
                },
                summary: "Create OneNote HTML page.",
                scopes: &["Notes.ReadWrite"],
                body_kind: BodyKind::HtmlText,
                answer_format: AnswerFormat::Auto,
                header_fields: &[],
                required_headers: &[],
                static_headers: &[("Content-Type", "text/html")],
                extra_params: &[SECTION_ID, HTML_BODY],
                tested_write: false,
                tags: &["onenote"],
            },
            ToolSpec {
                manual: "msgraph_tasks",
                name: "update_planner_task",
                method: "PATCH",
                source: ToolSource::OpenApi {
                    path: "/planner/tasks/{plannerTask-id}",
                    url_override: None,
                },
                summary: "Update Planner task.",
                scopes: &["Tasks.ReadWrite"],
                body_kind: BodyKind::Json,
                answer_format: AnswerFormat::Auto,
                header_fields: &["If-Match"],
                required_headers: &["If-Match"],
                static_headers: &[],
                extra_params: &[IF_MATCH_REQ],
                tested_write: false,
                tags: &["planner"],
            },
            ToolSpec {
                manual: "msgraph_tasks",
                name: "delete_planner_task",
                method: "DELETE",
                source: ToolSource::OpenApi {
                    path: "/planner/tasks/{plannerTask-id}",
                    url_override: None,
                },
                summary: "Delete Planner task.",
                scopes: &["Tasks.ReadWrite"],
                body_kind: BodyKind::None,
                answer_format: AnswerFormat::Auto,
                header_fields: &["If-Match"],
                required_headers: &["If-Match"],
                static_headers: &[],
                extra_params: &[IF_MATCH_REQ],
                tested_write: false,
                tags: &["planner", "delete"],
            },
        ],
        excluded_groups: Vec::new(),
        read_only,
    }
}

#[test]
fn real_config_hints_and_pins_are_valid() {
    let pins = Pins::load(None).expect("pins.json must parse");
    assert_eq!(pins.api_version, API_VERSION);
    let cfg = Config::real();
    assert_eq!(cfg.manuals.len(), 12);
    for m in &cfg.manuals {
        assert!(
            m.hint.chars().count() <= generate::UTCP_MAX_HINT_CHARS,
            "hint too long for {}: {}",
            m.name,
            m.hint
        );
    }
    let cases = search_test::parse_cases(search_test::CASES).expect("search-checks.txt must parse");
    let known_tools: std::collections::BTreeSet<String> = cfg
        .tools
        .iter()
        .map(|t| format!("{}.{}", t.manual, t.name))
        .collect();
    for c in &cases {
        for t in &c.tools {
            assert!(
                known_tools.contains(t),
                "search-checks.txt line {} names unknown tool '{t}'",
                c.line
            );
        }
    }
}

#[test]
fn generates_expected_contracts_from_mini_spec() {
    let pins = mini_pins();
    let gen = generate::generate(MINI_SPEC, &mini_config(false), &pins).expect("generate ok");
    assert_eq!(gen.manuals.len(), 5);
    assert_eq!(gen.report["total_tools"], 8);

    // 1. $select normalized to string and cyclic manager ref terminated cleanly
    let users = &gen.manuals["msgraph_users"]["tools"];
    let get_me = &users[0];
    assert_eq!(get_me["inputs"]["properties"]["$select"]["type"], "string");
    assert!(get_me["outputs"]["properties"]["displayName"].is_object());
    assert!(get_me["outputs"]["properties"]["id"].is_object());

    // 2. Binary upload & conditional replace contracts
    let files = gen.manuals["msgraph_files"]["tools"].as_array().unwrap();
    let dl = files.iter().find(|t| t["name"] == "download_item").unwrap();
    assert!(dl["inputs"]["properties"].get("$format").is_none());
    assert!(dl["outputs"]["description"]
        .as_str()
        .unwrap()
        .contains("--out"));

    let up = files
        .iter()
        .find(|t| t["name"] == "upload_new_item")
        .unwrap();
    assert!(!up["description"].as_str().unwrap().starts_with(UNTESTED));
    assert_eq!(up["tool_call_template"]["body_type"], "file");
    assert_eq!(up["tool_call_template"]["body_field"], "body");
    assert!(up["tool_call_template"]["url"]
        .as_str()
        .unwrap()
        .contains("@microsoft.graph.conflictBehavior=fail"));

    let rep = files
        .iter()
        .find(|t| t["name"] == "replace_item_content")
        .unwrap();
    assert_eq!(rep["tool_call_template"]["body_type"], "file");
    assert_eq!(
        rep["tool_call_template"]["header_fields"],
        serde_json::json!(["If-Match"])
    );
    assert!(rep["inputs"]["required"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("If-Match")));

    // 3. OneNote HTML page creation uses text body + text/html header
    let onenote = &gen.manuals["msgraph_onenote"]["tools"][0];
    assert_eq!(onenote["tool_call_template"]["body_type"], "text");
    assert_eq!(
        onenote["tool_call_template"]["headers"]["Content-Type"],
        "text/html"
    );
    assert!(onenote["description"]
        .as_str()
        .unwrap()
        .starts_with(UNTESTED));

    // 4. Write body strips Read-only. fields and @odata.type from required; DELETE carries note
    let tasks = gen.manuals["msgraph_tasks"]["tools"].as_array().unwrap();
    let upd = tasks
        .iter()
        .find(|t| t["name"] == "update_planner_task")
        .unwrap();
    assert!(upd["inputs"]["properties"]["title"].is_object());
    assert!(upd["inputs"]["properties"].get("createdBy").is_none());
    assert!(upd["inputs"]["properties"].get("id").is_none());
    assert!(!upd["inputs"]["required"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("@odata.type")));

    let del = tasks
        .iter()
        .find(|t| t["name"] == "delete_planner_task")
        .unwrap();
    assert!(del["description"].as_str().unwrap().contains(DELETE_NOTE));
}

#[test]
fn read_only_keeps_search_post_and_omits_writes() {
    let pins = mini_pins();
    let gen = generate::generate(MINI_SPEC, &mini_config(true), &pins).expect("read_only ok");
    assert_eq!(gen.report["total_tools"], 3); // get_me, search_query, download_item
    assert_eq!(gen.report["omitted_writes_in_read_only"], 5);
    assert_eq!(
        gen.manuals["msgraph_search"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        gen.manuals["msgraph_tasks"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn fetch_spec_rejects_hash_mismatch_and_uses_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let pins = mini_pins();

    let mut bad_transport: crate::http::Transport = Box::new(|_req: &Request| {
        Ok(Response {
            status: 200,
            headers: Vec::new(),
            body: b"tampered".to_vec(),
        })
    });
    let err = source::fetch_spec(&mut bad_transport, &pins, tmp.path()).unwrap_err();
    assert!(err.to_string().contains("does not match the pinned file"));

    let mut good_transport: crate::http::Transport = Box::new(|_req: &Request| {
        Ok(Response {
            status: 200,
            headers: Vec::new(),
            body: MINI_SPEC.to_vec(),
        })
    });
    let (bytes, downloaded) = source::fetch_spec(&mut good_transport, &pins, tmp.path()).unwrap();
    assert!(downloaded);
    assert_eq!(bytes, MINI_SPEC);

    let mut fail_if_called: crate::http::Transport =
        Box::new(|_req: &Request| Err("network must not be called on cache hit".into()));
    let (_, downloaded2) = source::fetch_spec(&mut fail_if_called, &pins, tmp.path()).unwrap();
    assert!(!downloaded2);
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
    crate::utcp::check_version(&bin).expect("UTCP_BIN version check");

    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&out_dir).unwrap();

    let gen = generate::generate(MINI_SPEC, &mini_config(false), &mini_pins()).unwrap();
    let cfg = mini_config(false);
    for m in &cfg.manuals {
        let p = out_dir.join(format!("{}.utcp.json", m.name));
        write_json(&p, &gen.manuals[m.name]).unwrap();
    }

    let utcp_cfg = tmp.path().join("utcp-cfg");
    let utcp_cache = tmp.path().join("utcp-cache");
    let utcp_state = tmp.path().join("utcp-state");
    fs::create_dir_all(&utcp_cfg).unwrap();
    fs::write(utcp_cfg.join(".env"), "MSGRAPH_TOKEN=dummy-test-token\n").unwrap();

    for m in &cfg.manuals {
        let p = out_dir.join(format!("{}.utcp.json", m.name));
        let status = Command::new(&bin)
            .env("UTCP_CONFIG_DIR", &utcp_cfg)
            .env("UTCP_CACHE_DIR", &utcp_cache)
            .env("UTCP_STATE_DIR", &utcp_state)
            .env("UTCP_SOCKET_PATH", tmp.path().join("utcp.sock"))
            .args([
                "--direct",
                "stage",
                m.name,
                p.to_str().unwrap(),
                "--hint",
                m.hint,
            ])
            .status()
            .unwrap();
        assert!(status.success(), "utcp stage failed for {}", m.name);
    }

    let dry = Command::new(&bin)
        .env("UTCP_CONFIG_DIR", &utcp_cfg)
        .env("UTCP_CACHE_DIR", &utcp_cache)
        .env("UTCP_STATE_DIR", &utcp_state)
        .env("UTCP_SOCKET_PATH", tmp.path().join("utcp.sock"))
        .args([
            "--direct",
            "call",
            "--staged",
            "--dry-run",
            "msgraph_files.replace_item_content",
            r#"{"drive-id":"d1","driveItem-id":"i1","If-Match":"\"etag1\"","body":{"file":"/tmp/a.bin"}}"#,
        ])
        .output()
        .unwrap();
    assert!(
        dry.status.success(),
        "dry-run failed: {}",
        String::from_utf8_lossy(&dry.stderr)
    );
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

/// With the manuals active and none staged (another generator staged its own), `search-test --staged`
/// still searches them (`search --staged` searches the active manuals too); and a run where no case names a
/// registered manual is an error, not a pass.
#[cfg(unix)]
#[test]
fn search_test_staged_finds_the_active_manuals() {
    let Some(bin) = std::env::var_os("UTCP_BIN").map(PathBuf::from) else {
        assert!(
            std::env::var_os("REQUIRE_UTCP").is_none(),
            "REQUIRE_UTCP=1 set, but UTCP_BIN is missing"
        );
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let cfg_dir = tmp.path().join("cfg");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(cfg_dir.join(".env"), "MSGRAPH_TOKEN=dummy-test-token\n").unwrap();
    let utcp = isolated_utcp(&bin, tmp.path(), &cfg_dir);
    let cases = tmp.path().join("cases.txt");
    fs::write(&cases, "my microsoft 365 profile -> msgraph_users.get_me\n").unwrap();
    let args = |staged| crate::cli::SearchTestArgs {
        staged,
        utcp: Some(utcp.clone()),
        top: 5,
        cases: Some(cases.clone()),
    };
    assert!(
        crate::cli::run_search_test(args(true)).is_err(),
        "a run with no registered manual must fail"
    );

    let cfg = mini_config(false);
    let gen = generate::generate(MINI_SPEC, &cfg, &mini_pins()).unwrap();
    let run = |a: &[&str]| {
        let st = Command::new(&utcp).args(a).status().unwrap();
        assert!(st.success(), "utcp {a:?} failed");
    };
    for m in &cfg.manuals {
        let path = tmp.path().join(format!("{}.utcp.json", m.name));
        write_json(&path, &gen.manuals[m.name]).unwrap();
        run(&["register", m.name, path.to_str().unwrap(), "--hint", m.hint]);
    }
    let other = tmp.path().join("other.utcp.json");
    fs::write(&other, r#"{"manual_version":"1.0.0","utcp_version":"1.0.0","tools":[{"name":"ping","description":"Ping.","inputs":{"type":"object"},"outputs":{"type":"object"},"tool_call_template":{"call_template_type":"http","http_method":"GET","url":"https://example.com/ping"}}]}"#).unwrap();
    run(&["stage", "other", other.to_str().unwrap()]);
    assert_eq!(
        crate::cli::run_search_test(args(true)).unwrap(),
        0,
        "search-test --staged missed the active manuals"
    );
}
