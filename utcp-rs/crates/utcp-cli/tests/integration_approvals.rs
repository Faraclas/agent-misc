//! Approvals (0.4.0): an MCP server that asks before running a tool (MCP 2026-07-28 elicitation)
//! gets its answer the way `approvals.toml` says: a dialog, a command, a rule, or the calling
//! agent (exit status 3, then `--approve`). Against the Node mock server's `guarded` tool, which
//! asks like Google's Workspace servers do, binds its `requestState` to the arguments, and refuses
//! a call without the elicitation capability. The dialog and the approval command are a fake
//! (`fake_approver.cjs`) that logs what it was shown and answers as told.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn utcp_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_utcp"))
}

fn fixture(name: &str) -> String {
    std::env::var_os("UTCP_TEST_FIXTURES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("utcp-core")
                .join("tests")
                .join("fixtures")
        })
        .join(name)
        .display()
        .to_string()
}

struct Env {
    tmp: TempDir,
}

impl Env {
    /// A separate setup with the modern mock server imported as `mail`.
    fn new() -> Self {
        let env = Self {
            tmp: TempDir::new().unwrap(),
        };
        let out = env
            .cmd(&[])
            .args([
                "import-mcp",
                "mail",
                "--command",
                "node",
                "--arg",
                &fixture("mock_mcp_server.cjs"),
                "--arg=--modern",
                "-e",
                &format!("MOCK_MCP_LOG_FILE={}", env.path("server.log").display()),
                "--register",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        env
    }

    fn path(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }

    /// `utcp` in this setup, with a display (the dialog checks for one) and `extra` env.
    fn cmd(&self, extra: &[(&str, &str)]) -> Command {
        let root = self.tmp.path();
        let mut c = Command::new(utcp_bin());
        c.env("UTCP_CONFIG_DIR", root.join("config"))
            .env("UTCP_CACHE_DIR", root.join("cache"))
            .env("UTCP_STATE_DIR", root.join("state"))
            .env("UTCP_MEDIA_DIR", root.join("media"))
            .env("HOME", root.join("home"))
            .env("USERPROFILE", root.join("home"))
            .env("UTCP_CALLER", "zed")
            .env("DISPLAY", ":0")
            .env("FAKE_APPROVER_LOG", root.join("approver.log"))
            .env("FAKE_APPROVER_PID_FILE", root.join("approver.pids"));
        #[cfg(unix)]
        c.env("UTCP_SOCKET_PATH", root.join("utcp.sock"));
        #[cfg(windows)]
        c.env(
            "UTCP_SOCKET_PATH",
            format!(
                r"\\.\pipe\utcp-approvals-{}",
                root.file_name().unwrap().to_string_lossy()
            ),
        );
        for (k, v) in extra {
            c.env(k, v);
        }
        c
    }

    fn approvals(&self, toml: &str) {
        let dialog = format!(
            "[ask]\ndialog = [\"node\", {:?}]\ncommand = [\"node\", {:?}]\n",
            fixture("fake_approver.cjs"),
            fixture("fake_approver.cjs")
        );
        // The test's own `[ask]` keys go after the dialog/command lines.
        let text = match toml.split_once("[ask]\n") {
            Some((before, after)) => format!("{before}{dialog}{after}"),
            None => format!("{toml}\n{dialog}"),
        };
        std::fs::write(self.path("config/approvals.toml"), text).unwrap();
    }

    fn call(&self, args: &[&str], extra: &[(&str, &str)]) -> Output {
        let mut c = self.cmd(extra);
        c.args(["call", "mail.guarded", r#"{"to":"ana@example.com"}"#]);
        c.args(args);
        c.output().unwrap()
    }

    fn approver_runs(&self) -> Vec<Value> {
        lines(&self.path("approver.log"))
    }

    /// The `tools/call` requests the server got.
    fn server_calls(&self) -> Vec<Value> {
        lines(&self.path("server.log"))
            .into_iter()
            .filter(|e| e["method"] == "tools/call")
            .collect()
    }
}

fn lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn ok_json(o: &Output) -> Value {
    assert!(o.status.success(), "stderr: {}", stderr(o));
    serde_json::from_str(&stdout(o)).unwrap()
}

#[test]
fn the_user_answers_in_a_dialog() {
    let env = Env::new();
    env.approvals("[rules]\n\"mail\" = \"ask\"\n");

    let out = env.call(&["--direct"], &[("FAKE_APPROVER_ANSWER", "Allow once")]);
    let answer = ok_json(&out);
    assert_eq!(answer["approvedWith"], "ALLOW_ONCE");
    assert_eq!(answer["args"]["to"], "ana@example.com");
    // The dialog showed who asks, the server's message (Markdown as text) and the question, with
    // one button per choice; a lasting grant says so.
    let runs = env.approver_runs();
    assert_eq!(runs.len(), 1);
    let argv: Vec<String> = runs[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect();
    let text = argv.iter().find(|a| a.starts_with("--text=")).unwrap();
    assert!(
        text.contains("the local MCP server of 'mail' asks before running guarded"),
        "{text}"
    );
    assert!(text.contains("Send to ana@example.com"), "{text}");
    assert!(text.contains("Allow utcp (Zed) to use guarded?"), "{text}");
    assert!(
        argv.contains(&"--extra-button=Allow once".to_string()),
        "{argv:?}"
    );
    assert!(
        argv.contains(&"--extra-button=Always allow this tool (kept by the server)".to_string())
    );
    assert!(argv.contains(&"--extra-button=Don't allow".to_string()));
    assert!(argv.contains(&"--timeout=120".to_string()), "{argv:?}");
    // Two requests: the question, then the same call with the answer.
    let calls = env.server_calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0]["params"]["arguments"],
        calls[1]["params"]["arguments"]
    );
    assert!(calls[0]["params"].get("requestState").is_none());
    assert!(calls[1]["params"]["requestState"].is_string());
    assert_eq!(
        calls[1]["params"]["inputResponses"]["approval_choice"],
        serde_json::json!({"action": "accept", "content": {"approval_choice": "ALLOW_ONCE"}})
    );
    assert_eq!(
        calls[0]["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"],
        serde_json::json!({"elicitation": {"form": {}}})
    );

    // "Don't allow" is sent, and the call fails saying who declined.
    let out = env.call(&["--direct"], &[("FAKE_APPROVER_ANSWER", "Don't allow")]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("Not approved: the user declined guarded (mail)"),
        "{}",
        stderr(&out)
    );
    assert_eq!(env.server_calls().len(), 4);

    // Closing the dialog sends nothing more.
    let out = env.call(&["--direct"], &[("FAKE_APPROVER_ANSWER", "close")]);
    assert!(
        stderr(&out).contains("Not approved: the dialog was closed"),
        "{}",
        stderr(&out)
    );
    assert_eq!(env.server_calls().len(), 5, "only the question was asked");
}

#[test]
fn an_unanswered_dialog_times_out_and_is_closed() {
    let env = Env::new();
    env.approvals("");
    let started = Instant::now();
    let out = env.call(
        &["--direct", "--approval-wait", "1"],
        &[("FAKE_APPROVER_ANSWER", "wait")],
    );
    assert!(started.elapsed() < Duration::from_secs(20));
    let err = stderr(&out);
    assert!(err.contains("Not approved: not answered in time"), "{err}");
    assert!(err.contains("--approval-wait"), "{err}");
    assert_eq!(
        env.server_calls().len(),
        1,
        "nothing was sent after the question"
    );
    let pid: u32 = std::fs::read_to_string(env.path("approver.pids"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(wait_until_stopped(pid), "the dialog was left open");
    assert!(run_err_text(&env, &["--approval-wait", "soon"]).contains("whole seconds or `forever`"));
}

fn run_err_text(env: &Env, args: &[&str]) -> String {
    let out = env.call(args, &[]);
    assert!(!out.status.success());
    stderr(&out)
}

fn wait_until_stopped(pid: u32) -> bool {
    for _ in 0..250 {
        if stopped(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn stopped(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let zombie = stat
            .rsplit(')')
            .next()
            .unwrap_or("")
            .trim_start()
            .starts_with('Z');
        stat.is_empty() || zombie
    }
    #[cfg(windows)]
    {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .unwrap();
        !String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    }
}

#[test]
fn rules_answer_without_asking() {
    let env = Env::new();
    env.approvals("[rules]\n\"mail.guarded\" = \"allow-once\"\n");
    assert_eq!(
        ok_json(&env.call(&["--direct"], &[]))["approvedWith"],
        "ALLOW_ONCE"
    );

    // A rule never picks a lasting grant: with only ALWAYS on offer, allow-once declines.
    let out = env.call(
        &["--direct"],
        &[("MOCK_MCP_APPROVAL_CHOICES", "ALLOW_TOOL_ALWAYS,DENY_ONCE")],
    );
    let err = stderr(&out);
    assert!(
        err.contains("declined") && err.contains("no one-time approval"),
        "{err}"
    );

    env.approvals("default = \"allow-once\"\n[rules]\n\"mail*\" = \"deny\"\n");
    let err = stderr(&env.call(&["--direct"], &[]));
    assert!(
        err.contains("Not approved: the approval rule declined guarded (mail)"),
        "{err}"
    );
    assert!(err.contains("Don't retry it"), "{err}");
    assert!(env.approver_runs().is_empty(), "no dialog for rules");
}

#[test]
fn the_calling_agent_answers_with_approve() {
    let env = Env::new();
    env.approvals("[rules]\n\"mail\" = \"agent\"\n");

    // The question, as JSON on stdout, exit status 3.
    let out = env.call(&["--direct"], &[]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    let q: Value = serde_json::from_str(&stdout(&out)).unwrap();
    let q = &q["approval_required"];
    assert_eq!(q["tool"], "mail.guarded");
    assert_eq!(q["question"], "Allow utcp (Zed) to use guarded?");
    assert_eq!(
        q["choices"],
        serde_json::json!(["ALLOW_ONCE", "DENY_ONCE"]),
        "no lasting grants"
    );
    assert!(q["answer_with"].as_str().unwrap().contains("--approve"));

    let answer = ok_json(&env.call(&["--direct", "--approve", "ALLOW_ONCE"], &[]));
    assert_eq!(answer["approvedWith"], "ALLOW_ONCE");
    let err = stderr(&env.call(&["--direct", "--approve", "DENY_ONCE"], &[]));
    assert!(err.contains("the calling agent declined"), "{err}");
    let err = stderr(&env.call(&["--direct", "--approve", "ALLOW_TOOL_ALWAYS"], &[]));
    assert!(
        err.contains("not allowed") && err.contains("Nothing was sent"),
        "{err}"
    );

    // `--approve` where the rule is not `agent` is refused before anything is sent.
    env.approvals("[rules]\n\"mail\" = \"ask\"\n");
    let before = env.server_calls().len();
    let err = stderr(&env.call(&["--direct", "--approve", "ALLOW_ONCE"], &[]));
    assert!(
        err.contains("works only for tools whose approval rule is `agent`"),
        "{err}"
    );
    assert!(err.contains("\"mail\" in approvals.toml"), "{err}");
    assert_eq!(env.server_calls().len(), before);
}

#[test]
fn a_command_answers_and_no_display_is_a_clear_error() {
    let env = Env::new();
    env.approvals("[ask]\nvia = \"command\"\n");
    let out = env.call(
        &["--direct"],
        &[
            ("FAKE_APPROVER_MODE", "command"),
            ("FAKE_APPROVER_ANSWER", "ALLOW_ONCE"),
        ],
    );
    assert_eq!(ok_json(&out)["approvedWith"], "ALLOW_ONCE");
    let asked: Value =
        serde_json::from_str(env.approver_runs()[0]["stdin"].as_str().unwrap()).unwrap();
    assert_eq!(asked["tool"], "guarded");
    assert_eq!(asked["manual"], "mail");
    assert_eq!(asked["question"], "Allow utcp (Zed) to use guarded?");
    assert_eq!(asked["choices"][0]["value"], "ALLOW_ONCE");
    assert_eq!(asked["timeout_secs"], 120);

    #[cfg(unix)]
    {
        env.approvals("");
        let mut c = env.cmd(&[]);
        c.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
        c.args(["--direct", "call", "mail.guarded", "{}"]);
        let err = stderr(&c.output().unwrap());
        assert!(err.contains("no display"), "{err}");
        assert!(err.contains("approvals.toml"), "{err}");
    }
}

#[test]
fn the_daemon_asks_the_same_way_and_records_the_decision() {
    let env = Env::new();
    let daemon = |what: &str| {
        let out = env.cmd(&[]).args(["daemon", what]).output().unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
    };
    env.approvals("[rules]\n\"mail\" = \"agent\"\n");
    daemon("start");
    let out = env.call(&[], &[]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert!(stdout(&out).contains("approval_required"));
    let answer = ok_json(&env.call(&["--approve", "ALLOW_ONCE"], &[]));
    assert_eq!(answer["approvedWith"], "ALLOW_ONCE");
    let recent = env
        .cmd(&[])
        .args(["log", "recent", "--json"])
        .output()
        .unwrap();
    let recent: Value = serde_json::from_slice(&recent.stdout).unwrap();
    let approved = recent
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["ok"] == true && e["target"] == "mail.guarded")
        .expect("the approved call");
    assert_eq!(approved["approval"][0]["who"], "agent");
    assert_eq!(approved["approval"][0]["choice"], "ALLOW_ONCE");

    // A caller that goes away while the dialog is open: the dialog is closed, nothing is sent.
    // The daemon shows the dialog with its own environment, so it is started with the fake that
    // never answers.
    daemon("stop");
    let out = env
        .cmd(&[("FAKE_APPROVER_ANSWER", "wait")])
        .args(["daemon", "start"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    env.approvals("");
    let before = env.server_calls().len();
    let mut child = env
        .cmd(&[])
        .args(["call", "mail.guarded", "{}"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pids = env.path("approver.pids");
    let started = Instant::now();
    while std::fs::read_to_string(&pids)
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        assert!(started.elapsed() < Duration::from_secs(20), "no dialog");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        child.try_wait().unwrap().is_none(),
        "the call is waiting for the dialog"
    );
    let pid: u32 = std::fs::read_to_string(&pids)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(!stopped(pid), "the dialog is open");
    child.kill().unwrap();
    let _ = child.wait();
    assert!(wait_until_stopped(pid), "the dialog stayed open");
    assert_eq!(env.server_calls().len(), before + 1, "only the question");
    daemon("stop");
}
