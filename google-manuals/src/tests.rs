//! Offline tests: utcp's import of a server (tests/fixtures/import/: real `utcp import-mcp` output, trimmed, with
//! hand-written texts) in, exact manuals out (tests/fixtures/expected/; rewrite them with UPDATE_EXPECTED=1 and review
//! the diff). `check` runs against a fake transport answering from `google-tools.json`.
//!
//! The utcp load test runs the `utcp` from UTCP_BIN, else from PATH, in a throwaway setup, and is skipped when there is
//! none or it is older than 0.4.0 (CI sets REQUIRE_UTCP=1 to make it fail instead). GOOGLE_MANUALS_TEST_FIXTURES
//! points the compiled test binary at a copy of tests/fixtures/, so it can run without the source tree.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use crate::check;
use crate::cli::{date_of_day, help_alias, next_steps, which};
use crate::config::{
    product, Product, NOTES, PRODUCTS, SUMMARIES, TESTED, TOKEN_VAR, WORKSPACE_SCOPES,
};
use crate::generate::{self, Options};
use crate::http::{Request, Response, Transport};
use crate::search_test;
use crate::tools::{self, Reviewed, ToolInfo};
use crate::utcp;

fn fixtures() -> PathBuf {
    if let Some(dir) = std::env::var_os("GOOGLE_MANUALS_TEST_FIXTURES") {
        return PathBuf::from(dir);
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

const FIXTURE_PRODUCTS: [&str; 3] = ["gmail", "tasks", "people"];

fn imported(p: &Product) -> Value {
    let path = fixtures().join("import").join(format!("{}.json", p.manual));
    serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()
}

/// Compares `actual` with the expected file, or writes it with UPDATE_EXPECTED=1.
fn expect_file(name: &str, actual: &str) {
    let path = fixtures().join("expected").join(name);
    if std::env::var_os("UPDATE_EXPECTED").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (UPDATE_EXPECTED=1 writes it)", path.display()));
    assert!(
        expected == actual,
        "{name} differs from {}; rerun with UPDATE_EXPECTED=1 and review the diff",
        path.display()
    );
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap() + "\n"
}

fn generated(opts: &Options) -> Vec<(&'static Product, generate::Generated)> {
    let reviewed = Reviewed::built_in();
    FIXTURE_PRODUCTS
        .iter()
        .map(|n| {
            let p = product(n).unwrap();
            (
                p,
                generate::manual(p, &imported(p), &reviewed, opts).unwrap(),
            )
        })
        .collect()
}

// The reviewed tool list and the configuration

#[test]
fn the_built_in_tool_list_parses_and_writes_back_the_same() {
    let reviewed = Reviewed::built_in();
    assert_eq!(reviewed.checked.len(), 10, "{}", reviewed.checked);
    let names: BTreeSet<&str> = reviewed.servers.keys().map(String::as_str).collect();
    let products: BTreeSet<&str> = PRODUCTS.iter().map(|p| p.name).collect();
    assert_eq!(names, products);
    assert_eq!(
        reviewed.servers.values().map(|s| s.len()).sum::<usize>(),
        93
    );
    let again = Reviewed::parse(&pretty(&reviewed.to_json())).unwrap();
    assert_eq!(again, reviewed);
    // Every scope is a short name or a full URL Google lists as is (Gmail's https://mail.google.com/).
    for (product, tools) in &reviewed.servers {
        for (name, t) in tools {
            assert!(!t.scopes.is_empty(), "{product}.{name}");
            assert!(t.scopes.iter().all(|s| !s.is_empty()), "{product}.{name}");
        }
    }
}

#[test]
fn every_tool_is_covered_by_the_scopes_its_profile_asks_for() {
    let reviewed = Reviewed::built_in();
    for p in &PRODUCTS {
        let mut full: Vec<&str> = p.scopes.to_vec();
        let mut read: Vec<&str> = p.read_scopes.to_vec();
        full.extend(WORKSPACE_SCOPES);
        read.extend(WORKSPACE_SCOPES);
        for (name, t) in &reviewed.servers[p.name] {
            assert_eq!(tools::uncovered(t, &full), None, "{}.{name}", p.manual);
            if t.read_only {
                assert_eq!(
                    tools::uncovered(t, &read),
                    None,
                    "{}.{name} (read-only)",
                    p.manual
                );
            }
        }
        // Only the Workspace directory needs a scope beyond the personal profile.
        for (name, t) in &reviewed.servers[p.name] {
            if tools::uncovered(t, p.scopes).is_some() {
                assert_eq!(
                    format!("{}.{name}", p.manual),
                    "google_people.search_directory_people"
                );
            }
        }
    }
}

#[test]
fn the_configuration_names_real_tools() {
    let reviewed = Reviewed::built_in();
    let exists = |qualified: &str| {
        let (manual, tool) = qualified.split_once('.').unwrap();
        PRODUCTS
            .iter()
            .find(|p| p.manual == manual)
            .is_some_and(|p| reviewed.servers[p.name].contains_key(tool))
    };
    for t in TESTED {
        assert!(exists(t), "TESTED: {t}");
    }
    for (t, _) in NOTES.iter().chain(SUMMARIES) {
        assert!(exists(t), "NOTES/SUMMARIES: {t}");
    }
    let mut seen = BTreeSet::new();
    assert!(
        TESTED.iter().all(|t| seen.insert(*t)),
        "TESTED has duplicates"
    );
    // Untested: the three tools Google refuses on a personal account.
    let untested: Vec<String> = PRODUCTS
        .iter()
        .flat_map(|p| {
            reviewed.servers[p.name]
                .keys()
                .map(move |t| format!("{}.{t}", p.manual))
        })
        .filter(|t| !TESTED.contains(&t.as_str()))
        .collect();
    assert_eq!(
        untested,
        [
            "google_drive.get_shared_drive_metadata",
            "google_chat.send_message",
            "google_people.search_directory_people",
        ]
    );
}

#[test]
fn the_search_cases_name_real_tools() {
    let reviewed = Reviewed::built_in();
    let cases = search_test::parse_cases(search_test::CASES).unwrap();
    assert!(cases.len() >= 30);
    for case in &cases {
        // Other families' tools (a query that names no product also accepts Microsoft 365's) are checked by
        // search-test against what is registered, not here.
        for t in case.tools.iter().filter(|t| t.starts_with("google_")) {
            let (manual, tool) = t.split_once('.').unwrap();
            let p = PRODUCTS.iter().find(|p| p.manual == manual).unwrap();
            let is_extra_rest = matches!(
                (p.name, tool),
                ("gmail", "get_attachment")
                    | (
                        "drive",
                        "upload_file_content"
                            | "upload_file_revision_media"
                            | "download_file_media"
                            | "export_file_media"
                    )
                    | ("people", "list_contacts" | "get_contact")
                    | ("docs", "read_doc_tabs")
                    | (
                        "calendar",
                        "list_events_rest"
                            | "get_event_rest"
                            | "create_event_rest"
                            | "patch_event_rest"
                    )
            );
            assert!(
                reviewed.servers[p.name].contains_key(tool) || is_extra_rest,
                "line {}: {t}",
                case.line
            );
        }
    }
}

// Generating

#[test]
fn generated_manuals_match_the_expected_files() {
    let opts = Options::all();
    let all = generated(&opts);
    for (p, g) in &all {
        expect_file(&format!("{}.utcp.json", p.manual), &pretty(&g.manual));
    }
    let reviewed = Reviewed::built_in();
    expect_file(
        "report.json",
        &pretty(&generate::report(&all, &opts, &reviewed)),
    );
    expect_file("oauth.toml.snippet", &generate::oauth_snippet(&opts));
    expect_file("approvals.toml.snippet", &generate::approvals_snippet());
}

#[test]
fn every_tool_sends_the_sign_ins_token_and_keeps_its_protocol() {
    for (p, g) in generated(&Options::all()) {
        let tools = g.manual["tools"].as_array().unwrap();
        let expected_len = match p.name {
            "gmail" => 4,
            "people" => 5,
            _ => 3,
        };
        assert_eq!(tools.len(), expected_len, "{}", p.manual);
        for t in tools {
            for key in ["provider", "tool_call_template"] {
                assert_eq!(
                    t[key]["headers"]["Authorization"],
                    format!("Bearer ${{{TOKEN_VAR}}}"),
                    "{}.{} {key}",
                    p.manual,
                    t["name"]
                );
            }
            if t["provider"]["provider_type"] == "mcp" {
                for key in ["provider", "tool_call_template"] {
                    assert_eq!(t[key]["url"], tools::url(p));
                }
                let want = if p.name == "people" {
                    "legacy"
                } else {
                    "2026-07-28"
                };
                assert_eq!(t["provider"]["protocol"], want);
            }
        }
        assert_eq!(
            g.report["protocol"],
            if p.name == "people" {
                "legacy"
            } else {
                "2026-07-28"
            }
        );
    }
}

#[test]
fn untested_tools_say_so_and_notes_and_summaries_are_added() {
    let all = generated(&Options::all());
    let tool = |manual: &str, name: &str| -> Value {
        let (_, g) = all.iter().find(|(p, _)| p.manual == manual).unwrap();
        g.manual["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()
            .clone()
    };
    let dir = tool("google_people", "search_directory_people");
    let text = dir["description"].as_str().unwrap();
    assert!(text.starts_with("(untested) Fixture description"), "{text}");
    assert!(text.contains("Note (google-manuals, from live tests): Google Workspace accounts only"));
    assert_eq!(dir["tags"], json!(["mcp", "google", "people", "untested"]));
    let contacts = tool("google_people", "search_contacts");
    let text = contacts["description"].as_str().unwrap();
    assert!(text.starts_with("Finds a contact"), "{text}");
    assert!(!text.contains("(untested)"));
    assert_eq!(contacts["tags"], json!(["mcp", "google", "people"]));
    let label = tool("google_gmail", "create_label");
    assert!(label["description"]
        .as_str()
        .unwrap()
        .ends_with("The new label's id is in labelId of the answer."));
    // The input schema is utcp's, untouched (its $defs already inlined by utcp).
    let filter = tool("google_gmail", "create_filter");
    let (_, g) = (0, imported(product("gmail").unwrap()));
    let raw = g["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "create_filter")
        .unwrap();
    assert_eq!(filter["inputs"], raw["inputs"]);
    assert_eq!(filter["annotations"], raw["annotations"]);
}

#[test]
fn read_only_leaves_out_writes_and_asks_for_read_scopes() {
    let opts = Options {
        read_only: true,
        ..Options::all()
    };
    for (p, g) in generated(&opts) {
        for t in g.manual["tools"].as_array().unwrap() {
            assert_eq!(
                t["annotations"]["readOnlyHint"], true,
                "{}.{}",
                p.manual, t["name"]
            );
        }
        let left: Vec<&str> = g.report["left_out_read_only"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let expected: &[&str] = match p.name {
            "gmail" => &["create_label", "create_filter"],
            "tasks" => &["create_task", "delete_task"],
            _ => &[],
        };
        let mut left_sorted = left.clone();
        left_sorted.sort();
        let mut expected_sorted = expected.to_vec();
        expected_sorted.sort();
        assert_eq!(left_sorted, expected_sorted, "{}", p.manual);
    }
    let scopes = generate::scopes(&opts);
    assert!(scopes.iter().any(|s| s.ends_with("/gmail.readonly")));
    assert!(!scopes
        .iter()
        .any(|s| s.ends_with("/gmail.modify") || s.ends_with("/tasks")));
    assert!(scopes.iter().any(|s| s.ends_with("/tasks.readonly")));
}

#[test]
fn products_and_workspace_pick_the_scopes() {
    let opts = Options {
        products: Options::parse_products("people, docs,docs").unwrap(),
        read_only: false,
        workspace: true,
    };
    assert_eq!(
        opts.products.iter().map(|p| p.name).collect::<Vec<_>>(),
        ["docs", "people"]
    );
    let scopes = generate::scopes(&opts);
    assert_eq!(
        scopes,
        [
            "https://www.googleapis.com/auth/documents",
            "https://www.googleapis.com/auth/contacts.readonly",
            "https://www.googleapis.com/auth/userinfo.profile",
            "https://www.googleapis.com/auth/directory.readonly",
        ]
    );
    let snippet = generate::oauth_snippet(&opts);
    assert!(snippet.contains("[profiles.GOOGLE_WORKSPACE_TOKEN]"));
    assert!(snippet.contains("client_secret = \"${GOOGLE_WORKSPACE_CLIENT_SECRET}\""));
    assert!(snippet.contains("  \"https://www.googleapis.com/auth/directory.readonly\",\n]"));
    // Every Google scope is asked for once across products that share one.
    let all = generate::scopes(&Options::all());
    let unique: BTreeSet<&String> = all.iter().collect();
    assert_eq!(unique.len(), all.len());
    let err = Options::parse_products("gmail,sites").unwrap_err();
    assert!(
        err.contains("unknown product 'sites'") && err.contains("gmail, drive"),
        "{err}"
    );
    assert!(Options::parse_products(" , ").is_err());
}

#[test]
fn tools_new_or_gone_since_the_review_are_reported() {
    let mut reviewed = Reviewed::built_in();
    let tasks = reviewed.servers.get_mut("tasks").unwrap();
    tasks.remove("delete_task");
    tasks.insert(
        "move_task".into(),
        ToolInfo {
            read_only: false,
            scopes: vec!["tasks".into()],
        },
    );
    let p = product("tasks").unwrap();
    let g = generate::manual(p, &imported(p), &reviewed, &Options::all()).unwrap();
    assert_eq!(g.report["new_since_review"], json!(["delete_task"]));
    let gone: Vec<&str> = g.report["gone_since_review"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(gone.contains(&"move_task"), "{gone:?}");
    // An import without tools is an error that names the manual.
    let err = generate::manual(p, &json!({"tools": []}), &reviewed, &Options::all()).unwrap_err();
    assert!(err.0.starts_with("google_tasks: "), "{}", err.0);
}

#[test]
fn drive_adds_targeted_rest_streaming_upload_tools_except_in_read_only_mode() {
    let reviewed = Reviewed::built_in();
    let p = product("drive").unwrap();
    let sample_import = json!({
        "tools": [{
            "name": "get_file_metadata",
            "description": "Read Drive file metadata.",
            "annotations": {"readOnlyHint": true},
            "inputs": {"type": "object", "properties": {"fileId": {"type": "string"}}, "required": ["fileId"]},
            "outputs": {"type": "object"},
            "provider": {"name": "google_drive", "provider_type": "mcp", "protocol": "2026-07-28", "url": "https://drivemcp.googleapis.com/mcp/v1"},
            "tool_call_template": {"name": "google_drive", "call_template_type": "mcp", "protocol": "2026-07-28", "url": "https://drivemcp.googleapis.com/mcp/v1"}
        }]
    });

    let full = generate::manual(p, &sample_import, &reviewed, &Options::all()).unwrap();
    let tools = full.manual["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "get_file_metadata",
            "upload_file_content",
            "upload_file_revision_media",
            "download_file_media",
            "export_file_media"
        ]
    );
    let rev = &tools[2];
    assert_eq!(rev["tool_call_template"]["call_template_type"], "http");
    assert_eq!(rev["tool_call_template"]["http_method"], "PATCH");
    assert_eq!(rev["tool_call_template"]["body_type"], "file");
    assert_eq!(rev["tool_call_template"]["body_field"], "body");
    assert_eq!(
        rev["tool_call_template"]["headers"]["Authorization"],
        "Bearer ${GOOGLE_WORKSPACE_TOKEN}"
    );
    assert!(rev["description"]
        .as_str()
        .unwrap()
        .starts_with("(untested) "));

    let ro = Options {
        read_only: true,
        ..Options::all()
    };
    let ro_gen = generate::manual(p, &sample_import, &reviewed, &ro).unwrap();
    let ro_names: Vec<&str> = ro_gen.manual["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(
        ro_names,
        [
            "get_file_metadata",
            "download_file_media",
            "export_file_media"
        ]
    );
    let left_out: Vec<&str> = ro_gen.report["left_out_read_only"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(left_out.contains(&"upload_file_content"));
    assert!(left_out.contains(&"upload_file_revision_media"));
}

#[test]
fn calendar_adds_targeted_rest_tools_and_omits_writes_in_read_only_mode() {
    let reviewed = Reviewed::built_in();
    let p = product("calendar").unwrap();
    let sample_import = json!({
        "tools": [{
            "name": "list_calendars",
            "description": "List calendars.",
            "annotations": {"readOnlyHint": true},
            "inputs": {"type": "object", "properties": {}},
            "outputs": {"type": "object"},
            "provider": {"name": "google_calendar", "provider_type": "mcp", "protocol": "2026-07-28", "url": "https://calendarmcp.googleapis.com/mcp/v1"},
            "tool_call_template": {"name": "google_calendar", "call_template_type": "mcp", "protocol": "2026-07-28", "url": "https://calendarmcp.googleapis.com/mcp/v1"}
        }]
    });

    let full = generate::manual(p, &sample_import, &reviewed, &Options::all()).unwrap();
    let names: Vec<&str> = full.manual["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "list_calendars",
            "list_events_rest",
            "get_event_rest",
            "create_event_rest",
            "patch_event_rest"
        ]
    );

    let ro = Options {
        read_only: true,
        ..Options::all()
    };
    let ro_gen = generate::manual(p, &sample_import, &reviewed, &ro).unwrap();
    let ro_names: Vec<&str> = ro_gen.manual["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(
        ro_names,
        ["list_calendars", "list_events_rest", "get_event_rest"]
    );
}

// check

/// A transport that answers `tools/list` and the protected-resource metadata from `reviewed`.
fn fake_google(reviewed: Reviewed) -> Transport {
    Box::new(move |req: &Request| {
        let p = PRODUCTS
            .iter()
            .find(|p| {
                req.url
                    .starts_with(tools::url(p).split("/mcp/").next().unwrap())
            })
            .ok_or_else(|| format!("unexpected URL {}", req.url))?;
        let server = &reviewed.servers[p.name];
        let body = if req.method == "POST" {
            assert!(req
                .headers
                .iter()
                .any(|(k, v)| k == "Mcp-Method" && v == "tools/list"));
            let tools: Vec<Value> = server
                .iter()
                .map(
                    |(name, t)| json!({"name": name, "annotations": {"readOnlyHint": t.read_only}}),
                )
                .collect();
            json!({"jsonrpc": "2.0", "id": 1, "result": {"tools": tools}})
        } else {
            let tool = req.url.rsplit('/').next().unwrap();
            let scopes: Vec<String> = server[tool]
                .scopes
                .iter()
                .map(|s| {
                    if s.starts_with("https://") {
                        s.clone()
                    } else {
                        format!("https://www.googleapis.com/auth/{s}")
                    }
                })
                .collect();
            json!({"resource": "x", "scopes_supported": scopes})
        };
        Ok(Response {
            status: 200,
            body: body.to_string().into_bytes(),
        })
    })
}

#[test]
fn check_passes_when_google_lists_what_was_reviewed() {
    let reviewed = Reviewed::built_in();
    let mut transport = fake_google(reviewed.clone());
    let result = check::run(&mut transport, &reviewed, "2027-01-02");
    assert_eq!(result.failures, 0, "{:?}", result.lines);
    assert_eq!(
        result.lines.last().unwrap(),
        "93 tools listed; RESULT: PASS"
    );
    assert_eq!(result.live.checked, "2027-01-02");
    assert_eq!(result.live.servers, reviewed.servers);
}

#[test]
fn check_reports_new_missing_changed_and_uncovered_tools() {
    let reviewed = Reviewed::built_in();
    let mut google = reviewed.clone();
    let tasks = google.servers.get_mut("tasks").unwrap();
    tasks.remove("delete_task");
    tasks.insert(
        "move_task".into(),
        ToolInfo {
            read_only: false,
            scopes: vec!["tasks".into()],
        },
    );
    tasks.get_mut("get_task").unwrap().read_only = false;
    let gmail = google.servers.get_mut("gmail").unwrap();
    gmail.get_mut("list_labels").unwrap().scopes = vec!["gmail.labels.readonly".into()];
    let mut transport = fake_google(google);
    let result = check::run(&mut transport, &reviewed, "2027-01-02");
    assert_eq!(result.failures, 2, "{:?}", result.lines);
    let text = result.lines.join("\n");
    for want in [
        "google_tasks: CHANGED (9 tools)",
        "  new      move_task (write)",
        "  missing  delete_task",
        "  changed  get_task: now write (was read)",
        "  changed  list_labels: scopes now gmail.labels.readonly",
        "  scopes   list_labels: the sign-in profile can't run it (needs one of: gmail.labels.readonly)",
        "RESULT: 2 server(s) changed or failed",
    ] {
        assert!(text.contains(want), "missing {want:?} in:\n{text}");
    }
}

#[test]
fn check_reports_a_server_it_cannot_read() {
    let reviewed = Reviewed::built_in();
    let mut transport: Transport = Box::new(|_: &Request| Err("connection refused".into()));
    let result = check::run(&mut transport, &reviewed, "2027-01-02");
    assert_eq!(result.failures, PRODUCTS.len());
    assert!(result.lines[0].contains("google_gmail: could not read it: connection refused"));
    // What was reviewed is kept for a server that could not be read.
    assert_eq!(result.live.servers, reviewed.servers);
}

// The command line and utcp's answers

#[test]
fn dates_are_civil_utc_dates() {
    assert_eq!(date_of_day(0), "1970-01-01");
    assert_eq!(date_of_day(11_016), "2000-02-29");
    assert_eq!(date_of_day(20_793), "2026-12-06");
}

#[test]
fn command_help_works_both_ways() {
    let args = |v: &[&str]| {
        v.iter()
            .map(Into::into)
            .collect::<Vec<std::ffi::OsString>>()
    };
    assert_eq!(
        help_alias(args(&["google-manuals", "generate", "help"])),
        args(&["google-manuals", "help", "generate"])
    );
    assert_eq!(
        help_alias(args(&["google-manuals", "nope", "help"])),
        args(&["google-manuals", "nope", "help"])
    );
    let text = crate::cli::help(Some("generate")).to_string();
    assert!(
        text.contains("--read-only") && text.contains("--workspace"),
        "{text}"
    );
}

#[test]
fn next_steps_follow_the_sign_in_state() {
    let (o, a) = (Path::new("o.snippet"), Path::new("a.snippet"));
    let none = next_steps(None, o, a).join("\n");
    assert!(
        none.contains("Make a Google OAuth client")
            && none.contains("Copy the profile from o.snippet")
    );
    let out = next_steps(Some(false), o, a).join("\n");
    assert!(
        out.starts_with("Sign in") && !out.contains("Make a Google OAuth client"),
        "{out}"
    );
    let signed_in = next_steps(Some(true), o, a);
    assert!(
        signed_in[0].starts_with("Decide who answers"),
        "{signed_in:?}"
    );
    assert!(signed_in
        .last()
        .unwrap()
        .contains("utcp promote 'google_*'"));
}

#[test]
fn the_profile_state_comes_from_doctor() {
    let doctor = json!({"doctor": {"oauth": {"profiles": [
        {"name": "OTHER", "signed_in": true},
        {"name": "GOOGLE_WORKSPACE_TOKEN", "signed_in": false}
    ]}}});
    assert_eq!(utcp::profile_state_in(&doctor, TOKEN_VAR), Some(false));
    assert_eq!(utcp::profile_state_in(&doctor, "OTHER"), Some(true));
    assert_eq!(utcp::profile_state_in(&doctor, "NONE"), None);
    assert_eq!(
        utcp::profile_state_in(&json!({"doctor": {}}), TOKEN_VAR),
        None
    );
}

// utcp load test

fn find_utcp() -> Option<PathBuf> {
    let path = std::env::var_os("UTCP_BIN")
        .map(PathBuf::from)
        .or_else(|| which("utcp"));
    let found = path.clone().filter(|p| p.is_file());
    let usable = match &found {
        None => Err(format!("no utcp binary (UTCP_BIN={path:?})")),
        Some(p) => utcp::check_version(p),
    };
    match usable {
        Ok(()) => found,
        Err(e) if std::env::var_os("REQUIRE_UTCP").is_some() => {
            panic!("REQUIRE_UTCP is set but there is no usable utcp: {e}")
        }
        Err(e) => {
            eprintln!("skipped: {e} (set UTCP_BIN)");
            None
        }
    }
}

/// The expected manuals stage in a throwaway utcp, keep their schemas, and a staged dry run sends the sign-in's
/// variable (redacted) to the server.
#[test]
fn utcp_stages_the_manuals_and_a_dry_run_sends_the_token() {
    let Some(bin) = find_utcp() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| -> String {
        let mut cmd = Command::new(&bin);
        cmd.env(TOKEN_VAR, "not-a-real-token");
        for name in ["config", "cache", "state"] {
            cmd.env(
                format!("UTCP_{}_DIR", name.to_uppercase()),
                tmp.path().join(name),
            );
        }
        let out = cmd.arg("--direct").args(args).output().unwrap();
        assert!(
            out.status.success(),
            "utcp {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    for (p, g) in generated(&Options::all()) {
        let file = tmp.path().join(format!("{}.utcp.json", p.manual));
        fs::write(&file, pretty(&g.manual)).unwrap();
        run(&["stage", p.manual, file.to_str().unwrap(), "--hint", p.hint]);
        for t in g.manual["tools"].as_array().unwrap() {
            let full = format!("{}.{}", p.manual, t["name"].as_str().unwrap());
            let schema: Value = serde_json::from_str(&run(&["schema", "--staged", &full])).unwrap();
            assert_eq!(schema["inputs"], t["inputs"], "{full}");
        }
    }
    let dry: Value = serde_json::from_str(&run(&[
        "call",
        "--staged",
        "google_tasks.list_task_lists",
        "{}",
        "--dry-run",
    ]))
    .unwrap();
    assert_eq!(dry["protocol"], "mcp");
    assert_eq!(
        dry["provider"]["url"],
        "https://tasksmcp.googleapis.com/mcp/v1"
    );
    assert_eq!(dry["provider"]["protocol"], "2026-07-28");
    assert_eq!(
        dry["provider"]["headers"]["Authorization"],
        "Bearer ***REDACTED:GOOGLE_WORKSPACE_TOKEN***"
    );
    assert!(!dry.to_string().contains("not-a-real-token"));
}
