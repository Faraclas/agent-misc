//! Answering a server's questions before it runs a tool (MCP 2026-07-28 elicitation through
//! Multi Round-Trip Requests): who answers, from `approvals.toml`, and how.
//!
//! A server such as Google's Workspace MCP servers may answer a `tools/call` with
//! `resultType: "input_required"` and an `elicitation/create` form: "Allow utcp (Zed) to use
//! send_message?" with choices such as `ALLOW_ONCE` and `DENY_ONCE`. The transport hands each
//! question here; the rule for the tool decides who answers:
//!
//! - `ask`: the user, in a desktop dialog (zenity or kdialog on Linux, Windows Forms through
//!   PowerShell on Windows) or through a program the user names (`[ask] via = "command"`);
//! - `allow-once` / `deny`: utcp, from the rule;
//! - `agent`: the calling agent, by repeating the call with `--approve <choice>`. Without it the call
//!   ends with [`ApprovalRequired`] (exit status 3), which carries the question.
//!
//! A timeout, a closed dialog, or a caller that went away answers nothing: the server runs nothing
//! until it gets an approving retry. Every decision is kept in the request's record
//! ([`crate::call_context::record_approval`]).

use anyhow::{anyhow, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

use crate::paths::UtcpPaths;

/// The start of an [`ApprovalRequired`] error's text; the CLI prints the JSON after it and exits 3.
pub const APPROVAL_REQUIRED_PREFIX: &str = "approval_required: ";

/// Rounds of questions one call may go through before utcp gives up (Google's sample uses 3).
pub const MAX_ROUNDS: usize = 3;

const DEFAULT_TIMEOUT_SECS: u64 = 120;

/// Who answers a server's question for a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Ask,
    AllowOnce,
    Deny,
    Agent,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Ask => "ask",
            Mode::AllowOnce => "allow-once",
            Mode::Deny => "deny",
            Mode::Agent => "agent",
        }
    }
}

/// How `ask` reaches the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Via {
    #[default]
    Dialog,
    Command,
}

/// One rule: a mode, and for `ask` optionally its own way to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub mode: Mode,
    pub via: Option<Via>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum RuleValue {
    Mode(Mode),
    Ask {
        #[allow(dead_code)]
        ask: Via,
    },
}

impl From<&RuleValue> for Rule {
    fn from(v: &RuleValue) -> Self {
        match v {
            RuleValue::Mode(mode) => Rule {
                mode: *mode,
                via: None,
            },
            RuleValue::Ask { ask } => Rule {
                mode: Mode::Ask,
                via: Some(*ask),
            },
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default = "default_mode")]
    default: Mode,
    #[serde(default)]
    rules: BTreeMap<String, RuleValue>,
    #[serde(default)]
    ask: AskSettings,
    #[serde(default)]
    agent: AgentSettings,
}

fn default_mode() -> Mode {
    Mode::Ask
}

/// `[ask]`: how the user is asked.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskSettings {
    /// Seconds to wait for the answer; `0` waits as long as it takes.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// `dialog` (default) or `command`.
    #[serde(default)]
    pub via: Via,
    /// The dialog program and its first arguments (default: `zenity`, else `kdialog`, on `PATH`).
    /// A program named `kdialog` is spoken to as kdialog, any other as zenity.
    #[serde(default)]
    pub dialog: Option<Vec<String>>,
    /// For `via = "command"`: the program and its arguments. It gets the question as JSON on
    /// stdin and prints the choice (or `decline` / `cancel`) as its first line.
    #[serde(default)]
    pub command: Option<Vec<String>>,
}

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

impl Default for AskSettings {
    fn default() -> Self {
        Self {
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            via: Via::Dialog,
            dialog: None,
            command: None,
        }
    }
}

/// `[agent]`: what an agent may answer.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSettings {
    #[serde(default = "default_agent_choices")]
    pub choices: Vec<String>,
}

fn default_agent_choices() -> Vec<String> {
    vec!["ALLOW_ONCE".to_string(), "DENY_ONCE".to_string()]
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self {
            choices: default_agent_choices(),
        }
    }
}

/// `approvals.toml`, or its defaults when there is none (`default = "ask"`, a dialog, 120 s).
#[derive(Debug, Clone)]
pub struct ApprovalsConfig {
    pub default: Mode,
    rules: BTreeMap<String, Rule>,
    pub ask: AskSettings,
    pub agent: AgentSettings,
}

impl Default for ApprovalsConfig {
    fn default() -> Self {
        Self {
            default: Mode::Ask,
            rules: BTreeMap::new(),
            ask: AskSettings::default(),
            agent: AgentSettings::default(),
        }
    }
}

impl ApprovalsConfig {
    pub fn parse(text: &str) -> Result<Self> {
        let raw: RawConfig = toml::from_str(text).map_err(|e| anyhow!("{}", e.message()))?;
        if raw.ask.via == Via::Command && raw.ask.command.is_none() {
            return Err(anyhow!(
                "[ask] via = \"command\" needs [ask] command = [\"program\", ...]"
            ));
        }
        let rules: BTreeMap<String, Rule> = raw
            .rules
            .iter()
            .map(|(k, v)| (k.clone(), Rule::from(v)))
            .collect();
        if rules.values().any(|r| r.via == Some(Via::Command)) && raw.ask.command.is_none() {
            return Err(anyhow!(
                "a rule with ask = \"command\" needs [ask] command = [\"program\", ...]"
            ));
        }
        Ok(Self {
            default: raw.default,
            rules,
            ask: raw.ask,
            agent: raw.agent,
        })
    }

    /// `<config>/approvals.toml`; its defaults when the file does not exist.
    pub fn load(paths: &UtcpPaths) -> Result<Self> {
        let file = paths.approvals_file();
        match std::fs::read_to_string(&file) {
            Ok(text) => Self::parse(&text).map_err(|e| anyhow!("{}: {e:#}", file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(anyhow!("{}: {e}", file.display())),
        }
    }

    /// The rule for `manual.tool` and the key it came from (`None`: `default`). The most specific
    /// key wins: the tool, then the manual, then the longest matching `prefix*`.
    pub fn rule_for(&self, manual: &str, tool: &str) -> (Rule, Option<String>) {
        let exact = format!("{manual}.{tool}");
        for key in [exact.as_str(), manual] {
            if let Some(rule) = self.rules.get(key) {
                return (*rule, Some(key.to_string()));
            }
        }
        let pattern = self
            .rules
            .iter()
            .filter_map(|(k, r)| {
                let prefix = k.strip_suffix('*')?;
                manual.starts_with(prefix).then_some((k, r))
            })
            .max_by_key(|(k, _)| k.len());
        match pattern {
            Some((k, r)) => (*r, Some(k.clone())),
            None => (
                Rule {
                    mode: self.default,
                    via: None,
                },
                None,
            ),
        }
    }

    /// How long `ask` waits: `--approval-wait` when given, else `[ask] timeout_secs`. `None` is no
    /// limit.
    pub fn ask_timeout(&self) -> Option<Duration> {
        match crate::call_context::approval_wait() {
            Some(wait) => wait,
            None => (self.ask.timeout_secs > 0).then(|| Duration::from_secs(self.ask.timeout_secs)),
        }
    }
}

/// `--approval-wait`: whole seconds, or `forever`. `None` is no limit.
pub fn parse_wait(text: &str) -> Result<Option<Duration>> {
    let t = text.trim();
    if t.eq_ignore_ascii_case("forever") {
        return Ok(None);
    }
    t.parse::<u64>()
        .map(|s| {
            if s == 0 {
                None
            } else {
                Some(Duration::from_secs(s))
            }
        })
        .map_err(|_| anyhow!("--approval-wait takes whole seconds or `forever`, not '{text}'"))
}

/// How long a caller may wait for a daemon's answer to a call that may stop for an approval:
/// the approval wait plus a minute for the call itself. `None` is no limit.
pub fn call_wait(paths: &UtcpPaths, approval_wait: Option<&str>) -> Option<Duration> {
    let wait = match approval_wait.and_then(|w| parse_wait(w).ok()) {
        Some(w) => w,
        None => ApprovalsConfig::load(paths)
            .unwrap_or_default()
            .ask_timeout(),
    };
    wait.map(|w| w + Duration::from_secs(60))
}

/// The agent must answer: the call ends with exit status 3 and this question as JSON on stdout.
#[derive(Debug)]
pub struct ApprovalRequired(pub Value);

impl std::fmt::Display for ApprovalRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{APPROVAL_REQUIRED_PREFIX}{}", self.0)
    }
}

impl std::error::Error for ApprovalRequired {}

/// The question in an error's text (from this process or the daemon's answer), if it is one.
pub fn approval_required_in(text: &str) -> Option<Value> {
    let at = text.find(APPROVAL_REQUIRED_PREFIX)?;
    let rest = text[at + APPROVAL_REQUIRED_PREFIX.len()..].lines().next()?;
    serde_json::from_str::<Value>(rest)
        .ok()
        .filter(|v| v.get("approval_required").is_some())
}

/// One question of an `input_required` result: an `elicitation/create` form with one choice.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    /// Its key in `inputRequests` (the answer goes under the same key).
    pub key: String,
    /// The form's field the choice goes into (Google: `approval_choice`).
    pub field: String,
    /// The server's description of the action, as plain text.
    pub message: String,
    /// The question itself ("Allow utcp (Zed) to use send_message?").
    pub title: String,
    /// `(value, label)` in the server's order.
    pub choices: Vec<(String, String)>,
}

/// The questions of an `input_required` result. Only forms with a single choice field are
/// understood; anything else (free text, sampling, a URL to open) is refused with what it was.
pub fn questions(result: &Value) -> Result<Vec<Question>> {
    let Some(requests) = result.get("inputRequests").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (key, request) in requests {
        let method = request.get("method").and_then(Value::as_str).unwrap_or("?");
        if method != "elicitation/create" {
            return Err(anyhow!(
                "the MCP server asks for '{method}', which utcp can't answer"
            ));
        }
        let params = &request["params"];
        let mode = params.get("mode").and_then(Value::as_str).unwrap_or("form");
        if mode != "form" {
            return Err(anyhow!(
                "the MCP server asks the user to open a page ({mode} elicitation), which utcp \
                 can't do"
            ));
        }
        let schema = &params["requestedSchema"];
        let props = schema.get("properties").and_then(Value::as_object);
        let single = props.filter(|p| p.len() == 1).and_then(|p| p.iter().next());
        let Some((field, prop)) = single else {
            let fields: Vec<&String> = props.map(|p| p.keys().collect()).unwrap_or_default();
            return Err(anyhow!(
                "the MCP server asks for a form utcp can't fill in (fields: {})",
                fields
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        };
        let values: Vec<String> = prop
            .get("enum")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if values.is_empty() {
            return Err(anyhow!(
                "the MCP server asks for '{field}', which is not a choice utcp can give"
            ));
        }
        let names: Vec<String> = prop
            .get("enumNames")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let choices = values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                (
                    v.clone(),
                    names.get(i).cloned().unwrap_or_else(|| v.clone()),
                )
            })
            .collect();
        out.push(Question {
            key: key.clone(),
            field: field.clone(),
            message: plain_text(params.get("message").and_then(Value::as_str).unwrap_or("")),
            title: prop
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Allow this action?")
                .to_string(),
            choices,
        });
    }
    Ok(out)
}

/// Markdown as plain text for a dialog: `**bold**`, `__x__` and backticks dropped, `[text](url)`
/// as `text (url)`.
pub fn plain_text(markdown: &str) -> String {
    let mut s = markdown
        .replace("**", "")
        .replace("__", "")
        .replace('`', "");
    while let Some(open) = s.find('[') {
        let Some(mid) = s[open..].find("](").map(|i| open + i) else {
            break;
        };
        let Some(close) = s[mid..].find(')').map(|i| mid + i) else {
            break;
        };
        let text = s[open + 1..mid].to_string();
        let url = s[mid + 2..close].to_string();
        s.replace_range(open..=close, &format!("{text} ({url})"));
    }
    s.lines()
        .map(|l| l.trim_end().trim_start_matches(['#', ' ']).to_string())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// What the call is, for the questions and the record.
#[derive(Debug, Clone)]
pub struct Asker<'a> {
    pub manual: &'a str,
    pub tool: &'a str,
    /// The server, as people know it: `Gmail (gmailmcp.googleapis.com)`.
    pub server: String,
}

/// The server's name for questions: the product for Google's Workspace hosts, else the host.
pub fn server_label(url: Option<&str>, manual: &str) -> String {
    let Some(host) = url.and_then(|u| reqwest::Url::parse(u).ok()?.host_str().map(str::to_string))
    else {
        return format!("the local MCP server of '{manual}'");
    };
    let product = match host.split('.').next().unwrap_or("") {
        "gmailmcp" => Some("Gmail"),
        "calendarmcp" => Some("Google Calendar"),
        "drivemcp" => Some("Google Drive"),
        "docsmcp" => Some("Google Docs"),
        "sheetsmcp" => Some("Google Sheets"),
        "slidesmcp" => Some("Google Slides"),
        "chatmcp" => Some("Google Chat"),
        "tasksmcp" => Some("Google Tasks"),
        "people" if host.ends_with("googleapis.com") => Some("Google People"),
        _ => None,
    };
    match product {
        Some(p) => format!("{p} ({host})"),
        None => host,
    }
}

/// How one question was answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// One of the server's choices.
    Choice(String),
    /// "No", without a choice (a dialog's Cancel, a command's `decline`).
    Decline,
    /// No answer: timeout, closed dialog, the caller went away.
    Cancel,
}

impl Answer {
    /// Whether the server would run the action with this answer.
    pub fn allows(&self) -> bool {
        matches!(self, Answer::Choice(c) if c.starts_with("ALLOW"))
    }

    fn word(&self) -> String {
        match self {
            Answer::Choice(c) => c.clone(),
            Answer::Decline => "decline".to_string(),
            Answer::Cancel => "cancel".to_string(),
        }
    }
}

/// A decision, and who made it (`dialog`, `command`, `rule`, `agent`).
#[derive(Debug, Clone)]
pub struct Decision {
    pub answer: Answer,
    pub who: &'static str,
    /// Why there is no answer, for `Cancel` (timeout, closed, no display ...).
    pub why: Option<String>,
}

/// The `inputResponses` entry for an answer (an `ElicitResult`).
pub fn elicit_result(q: &Question, answer: &Answer) -> Value {
    match answer {
        Answer::Choice(c) => json!({"action": "accept", "content": {q.field.clone(): c}}),
        Answer::Decline => json!({"action": "decline"}),
        Answer::Cancel => json!({"action": "cancel"}),
    }
}

/// Before anything is sent: `--approve` is only for tools whose rule is `agent`.
pub fn check_approve_flag(paths: &UtcpPaths, manual: &str, tool: &str) -> Result<()> {
    let Some(choice) = crate::call_context::approve() else {
        return Ok(());
    };
    let config = ApprovalsConfig::load(paths)?;
    let (rule, key) = config.rule_for(manual, tool);
    if rule.mode != Mode::Agent {
        return Err(anyhow!(
            "--approve {choice} works only for tools whose approval rule is `agent`; the rule for \
             {manual}.{tool} is `{}` ({}). Nothing was sent",
            rule.mode.name(),
            match key {
                Some(k) => format!("\"{k}\" in approvals.toml"),
                None => "the default".to_string(),
            }
        ));
    }
    if !config.agent.choices.iter().any(|c| c == &choice) {
        return Err(anyhow!(
            "--approve {choice} is not allowed; an agent may answer {} ([agent] choices in \
             approvals.toml). Nothing was sent",
            config.agent.choices.join(", ")
        ));
    }
    Ok(())
}

/// Decides one question by the rule for the tool. `Err(ApprovalRequired)` when the agent must
/// answer and has not (`--approve`).
pub async fn decide(paths: &UtcpPaths, asker: &Asker<'_>, q: &Question) -> Result<Decision> {
    let config = ApprovalsConfig::load(paths)?;
    let (rule, _) = config.rule_for(asker.manual, asker.tool);
    let offered = |c: &str| q.choices.iter().any(|(v, _)| v == c);
    match rule.mode {
        Mode::AllowOnce => {
            // Never a lasting grant from a rule: only a one-time choice.
            let choice = if offered("ALLOW_ONCE") {
                Some("ALLOW_ONCE".to_string())
            } else {
                q.choices
                    .iter()
                    .map(|(v, _)| v)
                    .find(|v| v.starts_with("ALLOW") && !v.contains("ALWAYS"))
                    .cloned()
            };
            Ok(match choice {
                Some(c) => Decision {
                    answer: Answer::Choice(c),
                    who: "rule",
                    why: None,
                },
                None => Decision {
                    answer: Answer::Decline,
                    who: "rule",
                    why: Some("the server offered no one-time approval".to_string()),
                },
            })
        }
        Mode::Deny => Ok(Decision {
            answer: if offered("DENY_ONCE") {
                Answer::Choice("DENY_ONCE".to_string())
            } else {
                Answer::Decline
            },
            who: "rule",
            why: None,
        }),
        Mode::Agent => {
            let allowed: Vec<&(String, String)> = q
                .choices
                .iter()
                .filter(|(v, _)| config.agent.choices.contains(v))
                .collect();
            match crate::call_context::approve() {
                Some(choice) if allowed.iter().any(|(v, _)| *v == choice) => Ok(Decision {
                    answer: Answer::Choice(choice),
                    who: "agent",
                    why: None,
                }),
                Some(choice) => Err(anyhow!(
                    "--approve {choice} is not a choice here; the server offers {}",
                    allowed
                        .iter()
                        .map(|(v, _)| v.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
                None => Err(ApprovalRequired(json!({"approval_required": {
                    "server": asker.server,
                    "tool": format!("{}.{}", asker.manual, asker.tool),
                    "message": q.message,
                    "question": q.title,
                    "choices": allowed.iter().map(|(v, _)| v).collect::<Vec<_>>(),
                    "answer_with": format!(
                        "utcp call {}.{} '<the same arguments>' --approve <one of the choices>",
                        asker.manual, asker.tool
                    ),
                }}))
                .into()),
            }
        }
        Mode::Ask => {
            let via = rule.via.unwrap_or(config.ask.via);
            let timeout = config.ask_timeout();
            ask(&config, via, asker, q, timeout).await
        }
    }
}

/// One question to the user at a time, across all calls of this process.
static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn ask(
    config: &ApprovalsConfig,
    via: Via,
    asker: &Asker<'_>,
    q: &Question,
    timeout: Option<Duration>,
) -> Result<Decision> {
    let who = match via {
        Via::Dialog => "dialog",
        Via::Command => "command",
    };
    let asking = async {
        let _one_at_a_time = ASKING.lock().await;
        match via {
            Via::Dialog => run_dialog(config, asker, q, timeout).await,
            Via::Command => run_command(config, asker, q, timeout).await,
        }
    };
    let limited = async {
        match timeout {
            Some(t) => tokio::time::timeout(t, asking)
                .await
                .unwrap_or_else(|_| Ok((Answer::Cancel, Some("not answered in time".to_string())))),
            None => asking.await,
        }
    };
    let (answer, why) = tokio::select! {
        r = limited => r?,
        _ = crate::call_context::caller_gone() => {
            (Answer::Cancel, Some("the calling agent went away".to_string()))
        }
    };
    Ok(Decision { answer, who, why })
}

/// The dialog's text: who asks for what, the server's description, the question.
fn dialog_text(asker: &Asker<'_>, q: &Question) -> String {
    let mut text = format!(
        "{} asks before running {} (utcp manual {}).",
        asker.server, asker.tool, asker.manual
    );
    if !q.message.is_empty() {
        text.push_str("\n\n");
        text.push_str(&q.message);
    }
    text.push_str("\n\n");
    text.push_str(&q.title);
    text
}

/// A choice's button label; lasting grants say so.
fn button_label(value: &str, label: &str) -> String {
    if value.contains("ALWAYS") {
        format!("{label} (kept by the server)")
    } else {
        label.to_string()
    }
}

fn has_display() -> bool {
    if cfg!(windows) || cfg!(target_os = "macos") {
        return true;
    }
    ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

fn no_way_to_ask(asker: &Asker<'_>, why: &str) -> anyhow::Error {
    anyhow!(
        "{} asks for approval before running {}, and {why}. Nothing was done. Set a rule for \
         \"{}.{}\" (or \"{}\") in approvals.toml: allow-once, deny, or agent",
        asker.server,
        asker.tool,
        asker.manual,
        asker.tool,
        asker.manual
    )
}

fn on_path(program: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(program))
        .find(|p| p.is_file())
}

async fn run_dialog(
    config: &ApprovalsConfig,
    asker: &Asker<'_>,
    q: &Question,
    timeout: Option<Duration>,
) -> Result<(Answer, Option<String>)> {
    if !has_display() {
        return Err(no_way_to_ask(
            asker,
            "utcp has no display to show the question on (no DISPLAY or WAYLAND_DISPLAY)",
        ));
    }
    let text = dialog_text(asker, q);
    let title = format!("utcp: approve {}?", asker.tool);
    if cfg!(windows) && config.ask.dialog.is_none() {
        return run_windows_dialog(&title, &text, q).await;
    }
    let program: Vec<String> =
        match &config.ask.dialog {
            Some(p) if !p.is_empty() => p.clone(),
            _ => match ["zenity", "kdialog"].iter().find(|p| on_path(p).is_some()) {
                Some(p) => vec![p.to_string()],
                None => return Err(no_way_to_ask(
                    asker,
                    "no dialog program was found (install zenity or kdialog, or set [ask] dialog)",
                )),
            },
        };
    let kdialog = std::path::Path::new(&program[0])
        .file_name()
        .is_some_and(|n| n.to_string_lossy().contains("kdialog"));
    let mut cmd = tokio::process::Command::new(&program[0]);
    cmd.args(&program[1..]);
    if kdialog {
        cmd.args(["--title", &title, "--radiolist", &text]);
        for (v, label) in &q.choices {
            cmd.args([v.as_str(), &button_label(v, label), "off"]);
        }
    } else {
        cmd.args(["--question", "--switch", "--no-markup", "--title", &title]);
        cmd.arg(format!("--text={text}"));
        for (v, label) in &q.choices {
            cmd.arg(format!("--extra-button={}", button_label(v, label)));
        }
        if let Some(t) = timeout {
            cmd.arg(format!("--timeout={}", t.as_secs().max(1)));
        }
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = cmd
        .output()
        .await
        .map_err(|e| no_way_to_ask(asker, &format!("the dialog could not start ({e})")))?;
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if picked.is_empty() {
        return Ok((Answer::Cancel, Some("the dialog was closed".to_string())));
    }
    let answer = q
        .choices
        .iter()
        .find(|(v, label)| *v == picked || button_label(v, label) == picked)
        .map(|(v, _)| Answer::Choice(v.clone()))
        .unwrap_or(Answer::Cancel);
    Ok((answer, None))
}

/// Windows: a small Windows Forms dialog through PowerShell, one button per choice. The question
/// goes in through an environment variable, so nothing needs quoting.
async fn run_windows_dialog(
    title: &str,
    text: &str,
    q: &Question,
) -> Result<(Answer, Option<String>)> {
    const SCRIPT: &str = r#"
$q = $env:UTCP_APPROVAL | ConvertFrom-Json
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form
$f.Text = $q.title; $f.TopMost = $true; $f.AutoSize = $true; $f.StartPosition = 'CenterScreen'
$f.FormBorderStyle = 'FixedDialog'; $f.MaximizeBox = $false; $f.MinimizeBox = $false
$p = New-Object System.Windows.Forms.FlowLayoutPanel
$p.FlowDirection = 'TopDown'; $p.AutoSize = $true; $p.Padding = 12
$l = New-Object System.Windows.Forms.Label
$l.Text = $q.text; $l.AutoSize = $true; $l.MaximumSize = New-Object System.Drawing.Size(560, 0)
$p.Controls.Add($l)
$b = New-Object System.Windows.Forms.FlowLayoutPanel; $b.AutoSize = $true
$script:picked = ''
foreach ($c in $q.choices) {
  $btn = New-Object System.Windows.Forms.Button
  $btn.Text = $c.label; $btn.AutoSize = $true; $btn.Tag = $c.value
  $btn.Add_Click({ $script:picked = $this.Tag; $f.Close() })
  $b.Controls.Add($btn)
}
$p.Controls.Add($b); $f.Controls.Add($p)
[void]$f.ShowDialog()
[Console]::Out.Write($script:picked)
"#;
    let payload = json!({
        "title": title,
        "text": text,
        "choices": q.choices.iter().map(|(v, l)| json!({"value": v, "label": button_label(v, l)})).collect::<Vec<_>>(),
    });
    let mut cmd = tokio::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        SCRIPT,
    ])
    .env("UTCP_APPROVAL", payload.to_string())
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null())
    .kill_on_drop(true);
    crate::transports::hide_console_window(&mut cmd);
    let out = cmd
        .output()
        .await
        .map_err(|e| anyhow!("the approval dialog could not start (powershell.exe: {e})"))?;
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(match q.choices.iter().find(|(v, _)| *v == picked) {
        Some((v, _)) => (Answer::Choice(v.clone()), None),
        None => (Answer::Cancel, Some("the dialog was closed".to_string())),
    })
}

/// `via = "command"`: the question as JSON on stdin; the first line of stdout is the choice,
/// `decline` or `cancel`.
async fn run_command(
    config: &ApprovalsConfig,
    asker: &Asker<'_>,
    q: &Question,
    timeout: Option<Duration>,
) -> Result<(Answer, Option<String>)> {
    use tokio::io::AsyncWriteExt;
    let Some(program) = config.ask.command.as_ref().filter(|c| !c.is_empty()) else {
        return Err(no_way_to_ask(asker, "[ask] command is not set"));
    };
    let question = json!({
        "server": asker.server,
        "manual": asker.manual,
        "tool": asker.tool,
        "message": q.message,
        "question": q.title,
        "choices": q.choices.iter().map(|(v, l)| json!({"value": v, "label": l})).collect::<Vec<_>>(),
        "timeout_secs": timeout.map(|t| t.as_secs()),
    });
    let mut cmd = tokio::process::Command::new(crate::program::resolve_with_env(
        std::path::Path::new(&program[0]),
        None,
    ));
    cmd.args(&program[1..])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    crate::transports::hide_console_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| {
        no_way_to_ask(
            asker,
            &format!("the approval command could not start ({e})"),
        )
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(question.to_string().as_bytes()).await;
    }
    let out = child.wait_with_output().await?;
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    Ok(match first.as_str() {
        "decline" => (Answer::Decline, None),
        "" | "cancel" => (
            Answer::Cancel,
            Some("the approval command gave no answer".to_string()),
        ),
        c => match q.choices.iter().find(|(v, _)| v == c) {
            Some((v, _)) => (Answer::Choice(v.clone()), None),
            None => (
                Answer::Cancel,
                Some(format!(
                    "the approval command answered '{c}', which is not a choice"
                )),
            ),
        },
    })
}

/// Records a decision in the request's activity entry and returns the error the caller gets when
/// it doesn't allow the action (`None` when it does).
pub fn settle(asker: &Asker<'_>, decision: &Decision) -> Option<anyhow::Error> {
    crate::call_context::record_approval(json!({
        "who": decision.who,
        "choice": decision.answer.word(),
        "server": asker.server,
        "tool": format!("{}.{}", asker.manual, asker.tool),
    }));
    if decision.answer.allows() {
        return None;
    }
    let what = format!("{} ({})", asker.tool, asker.manual);
    Some(match (&decision.answer, &decision.why) {
        (Answer::Cancel, Some(why)) => anyhow!(
            "Not approved: {why}, so nothing was done ({what}). Repeat the call when the user can \
             answer{}",
            if why.contains("in time") {
                ", or give it longer with --approval-wait <seconds|forever>"
            } else {
                ""
            }
        ),
        _ => {
            anyhow!(
            "Not approved: the {} declined {what}{}. Don't retry it or use another tool for the \
             same action unless the user asks",
            match decision.who {
                "dialog" | "command" => "user",
                "rule" => "approval rule",
                _ => "calling agent",
            },
            decision.why.as_ref().map(|w| format!(" ({w})")).unwrap_or_default()
        )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google_form() -> Value {
        json!({"resultType": "input_required", "requestState": "opaque",
            "inputRequests": {"approval_choice": {"method": "elicitation/create", "params": {
                "mode": "form",
                "message": "**To:** ana@example.com\nSubject: [Plan](https://x.example/p)",
                "requestedSchema": {"type": "object", "required": ["approval_choice"],
                    "properties": {"approval_choice": {"type": "string",
                        "title": "Allow utcp (Zed) to use send_message?",
                        "enum": ["ALLOW_ONCE", "ALLOW_TOOL_ALWAYS", "DENY_ONCE"],
                        "enumNames": ["Allow once", "Always allow this tool", "Don't allow"]}}}}}}})
    }

    #[test]
    fn google_approval_forms_are_read() {
        let qs = questions(&google_form()).unwrap();
        assert_eq!(qs.len(), 1);
        let q = &qs[0];
        assert_eq!(q.key, "approval_choice");
        assert_eq!(q.field, "approval_choice");
        assert_eq!(q.title, "Allow utcp (Zed) to use send_message?");
        assert_eq!(
            q.message,
            "To: ana@example.com\nSubject: Plan (https://x.example/p)"
        );
        assert_eq!(
            q.choices[1],
            ("ALLOW_TOOL_ALWAYS".into(), "Always allow this tool".into())
        );
        assert_eq!(
            elicit_result(q, &Answer::Choice("ALLOW_ONCE".into())),
            json!({"action": "accept", "content": {"approval_choice": "ALLOW_ONCE"}})
        );
        assert_eq!(
            elicit_result(q, &Answer::Cancel),
            json!({"action": "cancel"})
        );
    }

    #[test]
    fn forms_utcp_cannot_fill_in_are_refused() {
        let url = json!({"inputRequests": {"x": {"method": "elicitation/create",
            "params": {"mode": "url", "url": "https://x"}}}});
        assert!(format!("{:#}", questions(&url).unwrap_err()).contains("open a page"));
        let sampling = json!({"inputRequests": {"x": {"method": "sampling/createMessage"}}});
        assert!(format!("{:#}", questions(&sampling).unwrap_err()).contains("sampling"));
        let text = json!({"inputRequests": {"x": {"method": "elicitation/create", "params": {
            "requestedSchema": {"properties": {"name": {"type": "string"}, "age": {"type": "integer"}}}}}}});
        assert!(format!("{:#}", questions(&text).unwrap_err()).contains("fields: age, name"));
        assert!(questions(&json!({"requestState": "s"})).unwrap().is_empty());
    }

    #[test]
    fn the_most_specific_rule_wins() {
        let c = ApprovalsConfig::parse(
            r#"
default = "deny"
[rules]
"google_*" = "ask"
"google_cal*" = "agent"
"google_calendar.create_event" = "allow-once"
"google_drive" = { ask = "command" }
[ask]
timeout_secs = 0
command = ["notify-me"]
"#,
        )
        .unwrap();
        let mode = |m: &str, t: &str| c.rule_for(m, t).0;
        assert_eq!(
            mode("google_calendar", "create_event").mode,
            Mode::AllowOnce
        );
        assert_eq!(mode("google_calendar", "list_events").mode, Mode::Agent);
        assert_eq!(mode("google_gmail", "send_message").mode, Mode::Ask);
        assert_eq!(
            mode("google_drive", "trash_file"),
            Rule {
                mode: Mode::Ask,
                via: Some(Via::Command)
            }
        );
        assert_eq!(mode("other", "x").mode, Mode::Deny);
        assert_eq!(c.rule_for("other", "x").1, None);
        assert_eq!(c.ask_timeout(), None, "0 waits as long as it takes");

        let d = ApprovalsConfig::default();
        assert_eq!(d.rule_for("any", "tool").0.mode, Mode::Ask);
        assert_eq!(d.ask_timeout(), Some(Duration::from_secs(120)));
        assert_eq!(d.agent.choices, ["ALLOW_ONCE", "DENY_ONCE"]);

        for bad in [
            "default = \"maybe\"",
            "[rules]\n\"x\" = \"sometimes\"",
            "[ask]\nvia = \"command\"",
            "[rules]\n\"x\" = { ask = \"command\" }",
            "unknown = 1",
        ] {
            assert!(ApprovalsConfig::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn approval_required_round_trips_through_error_text() {
        let q = json!({"approval_required": {"tool": "g.send", "choices": ["ALLOW_ONCE"]}});
        let err: anyhow::Error = ApprovalRequired(q.clone()).into();
        let text = format!("{:#}", err.context("calling g.send"));
        assert_eq!(approval_required_in(&text), Some(q));
        assert_eq!(approval_required_in("approval_required: not json"), None);
        assert_eq!(approval_required_in("other error"), None);
    }

    #[test]
    fn server_labels_name_the_product() {
        assert_eq!(
            server_label(Some("https://gmailmcp.googleapis.com/mcp/v1"), "g"),
            "Gmail (gmailmcp.googleapis.com)"
        );
        assert_eq!(
            server_label(Some("https://people.googleapis.com/mcp/v1"), "p"),
            "Google People (people.googleapis.com)"
        );
        assert_eq!(
            server_label(Some("http://127.0.0.1:9/mcp"), "m"),
            "127.0.0.1"
        );
        assert_eq!(server_label(None, "m"), "the local MCP server of 'm'");
    }
}
