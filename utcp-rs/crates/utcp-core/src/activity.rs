use crate::paths::UtcpPaths;
use anyhow::Result;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

/// Default maximum size of `activity.jsonl` before rotating to `activity.jsonl.bak` (1 MiB, ~5,000 entries).
pub const MAX_ACTIVITY_LOG_BYTES: u64 = 1024 * 1024;

/// Longest `detail` text kept per activity entry (characters); longer text is cut with a marker.
pub const MAX_DETAIL_CHARS: usize = 4000;

/// Environment values shorter than this are never redacted (too likely to match ordinary text).
const MIN_REDACT_LEN: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityEntry {
    pub timestamp: String,
    pub mode: String,
    pub caller: String,
    pub command: String,
    pub target: String,
    pub ok: bool,
    pub status: String,
    pub latency_ms: f64,
    /// Full error text for failed calls (or the failed items of a batch); shown by TUI Tab 5 `Enter`.
    /// Secret-looking environment values are redacted and the text is capped at `MAX_DETAIL_CHARS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The approval decisions made for this call (MCP servers that ask first): a list of
    /// `{"who": "dialog" | "command" | "rule" | "agent", "choice", "server", "tool"}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<serde_json::Value>,
}

/// The current request's approval decisions, for its activity entry (`None` when there were none).
pub fn approvals_taken() -> Option<serde_json::Value> {
    let taken = crate::call_context::approvals();
    (!taken.is_empty()).then_some(serde_json::Value::Array(taken))
}

/// Prefix of a search entry's `detail` that lists the query words no tool has (`utcp log stats` counts them).
pub const UNKNOWN_WORDS_PREFIX: &str = "unknown words: ";

/// A search entry's `detail`: the query words no tool has, or `None` when every word matched something.
pub fn unknown_words_detail(words: &[String]) -> Option<String> {
    (!words.is_empty()).then(|| format!("{UNKNOWN_WORDS_PREFIX}{}", words.join(", ")))
}

fn is_secret_env_key(key: &str) -> bool {
    let k = key.to_ascii_uppercase();
    [
        "TOKEN",
        "KEY",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "AUTH",
        "CREDENTIAL",
        "COOKIE",
        "_PAT",
    ]
    .iter()
    .any(|needle| k.contains(needle))
}

/// Prepare error text for an activity entry: replace the values of secret-looking environment
/// variables (`*TOKEN*`, `*KEY*`, `*SECRET*`, ...) with `***REDACTED:<NAME>***`, then cap the length.
pub fn activity_detail(message: &str, env: &HashMap<String, String>) -> String {
    let mut secrets: Vec<(&String, &String)> = env
        .iter()
        .filter(|(k, v)| v.len() >= MIN_REDACT_LEN && is_secret_env_key(k))
        .collect();
    // Longest first, so a value that contains another secret is replaced whole.
    secrets.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    let mut text = message.to_string();
    for (name, value) in secrets {
        if text.contains(value.as_str()) {
            text = text.replace(value.as_str(), &format!("***REDACTED:{}***", name));
        }
    }
    if text.chars().count() > MAX_DETAIL_CHARS {
        let cut: String = text.chars().take(MAX_DETAIL_CHARS).collect();
        text = format!("{}\n... (cut at {} characters)", cut, MAX_DETAIL_CHARS);
    }
    text
}

/// The activity log's command name for a call: `call` or `dry-run`, with ` --staged` for a staged manual.
pub fn call_verb(dry_run: bool, staged: bool) -> &'static str {
    match (dry_run, staged) {
        (false, false) => "call",
        (true, false) => "dry-run",
        (false, true) => "call --staged",
        (true, true) => "dry-run --staged",
    }
}

/// `(ok, status, detail)` for a batch activity entry: status is `OK` when every item succeeded,
/// otherwise `<ok>/<total> OK`, and `detail` lists each failed item as `<id> <tool>: <error>`.
pub fn batch_activity_summary(
    items: &[crate::catalog::BatchResultItem],
    env: &HashMap<String, String>,
) -> (bool, String, Option<String>) {
    let ok_count = items.iter().filter(|i| i.ok).count();
    if ok_count == items.len() {
        return (true, "OK".to_string(), None);
    }
    let failures: Vec<String> = items
        .iter()
        .filter(|i| !i.ok)
        .map(|i| {
            format!(
                "{} {}: {}",
                i.id,
                i.tool,
                i.error.as_deref().unwrap_or(&i.status)
            )
        })
        .collect();
    (
        false,
        format!("{}/{} OK", ok_count, items.len()),
        Some(activity_detail(&failures.join("\n\n"), env)),
    )
}

/// Fast sentinel check (< 1 microsecond kernel dentry `stat()`):
/// Disk logging is strictly opt-in and OFF by default unless `logging.enabled` exists or `force_log` is true.
#[inline]
pub fn is_logging_enabled(paths: &UtcpPaths) -> bool {
    if std::env::var("UTCP_LOG")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
    {
        return true;
    }
    paths.logging_sentinel.exists()
}

/// Explicitly turn persistent disk activity logging on or off.
pub fn set_logging_enabled(paths: &UtcpPaths, enabled: bool) -> Result<()> {
    paths.ensure_dirs()?;
    if enabled {
        fs::write(&paths.logging_sentinel, b"1\n")?;
    } else if paths.logging_sentinel.exists() {
        let _ = fs::remove_file(&paths.logging_sentinel);
    }
    Ok(())
}

/// Clear `activity.jsonl` and `activity.jsonl.bak`.
pub fn clear_activity_logs(paths: &UtcpPaths) -> Result<()> {
    if paths.activity_log_file.exists() {
        fs::remove_file(&paths.activity_log_file)?;
    }
    if paths.activity_log_bak.exists() {
        fs::remove_file(&paths.activity_log_bak)?;
    }
    Ok(())
}

/// Append a single `ActivityEntry` with 1-backup rotation (`activity.jsonl` -> `activity.jsonl.bak`)
/// at `max_bytes` (default 1 MiB). Keeps at most 1 backup file.
pub fn append_activity_entry(paths: &UtcpPaths, entry: &ActivityEntry) -> Result<()> {
    append_activity_entry_with_cap(paths, entry, MAX_ACTIVITY_LOG_BYTES)
}

pub fn append_activity_entry_with_cap(
    paths: &UtcpPaths,
    entry: &ActivityEntry,
    max_bytes: u64,
) -> Result<()> {
    if let Some(parent) = paths.activity_log_file.parent() {
        fs::create_dir_all(parent)?;
    }

    // Serialize line in memory first
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');

    // Acquire short advisory lock on state dir lock file so direct-mode concurrent writers rotate safely
    let lock_path = paths.state_dir.join(".activity.lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)?;
    lock_file.lock_exclusive()?;

    let res = (|| -> Result<()> {
        if let Ok(meta) = fs::metadata(&paths.activity_log_file) {
            if meta.len() + (line.len() as u64) > max_bytes && meta.len() > 0 {
                if paths.activity_log_bak.exists() {
                    let _ = fs::remove_file(&paths.activity_log_bak);
                }
                fs::rename(&paths.activity_log_file, &paths.activity_log_bak)?;
            }
        }

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&paths.activity_log_file)?;
        file.write_all(&line)?;
        Ok(())
    })();

    let _ = FileExt::unlock(&lock_file);
    res
}

/// Read the most recent `limit` activity entries across `activity.jsonl.bak` and `activity.jsonl`
/// (returned newest-first for TUI / CLI display).
pub fn read_recent_activity(paths: &UtcpPaths, limit: usize) -> Vec<ActivityEntry> {
    let mut entries = Vec::new();
    read_jsonl_file(&paths.activity_log_bak, &mut entries);
    read_jsonl_file(&paths.activity_log_file, &mut entries);
    entries.reverse();
    if entries.len() > limit {
        entries.truncate(limit);
    }
    entries
}

fn read_jsonl_file(path: &Path, out: &mut Vec<ActivityEntry>) {
    let Ok(file) = fs::File::open(path) else {
        return;
    };
    let reader = BufReader::new(file);
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<ActivityEntry>(trimmed) {
            out.push(entry);
        }
    }
}

/// How agents use utcp, from activity entries (`utcp log stats`): whether searches find words the manuals have,
/// how often a search leads to a call, how often a call works the first time, and whether agents read the
/// schema before calling. Entries are grouped per caller (`copilot`, `zed`, ...); a later entry links to an
/// earlier one of the same caller only within [`STATS_LINK_SECS`].
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ActivityStats {
    pub entries: usize,
    pub first: Option<String>,
    pub last: Option<String>,
    /// Entries per caller, most first.
    pub callers: Vec<(String, usize)>,
    pub searches: usize,
    /// Searches with a query word no tool has ([`UNKNOWN_WORDS_PREFIX`]).
    pub searches_with_unknown_words: usize,
    /// Those words with how often they were searched, most first (at most 20).
    pub unknown_words: Vec<(String, usize)>,
    /// Searches the same caller followed with a `call` or `batch`.
    pub searches_then_call: usize,
    pub schema_reads: usize,
    /// `call` entries (not dry runs or staged calls).
    pub calls: usize,
    pub calls_ok: usize,
    /// Calls with no `schema` read of that tool by the same caller before them.
    pub calls_without_schema: usize,
    /// Attempts at a tool: a call, plus the caller's calls of the same tool that follow a failure of it.
    pub attempts: usize,
    /// Attempts whose first call worked.
    pub first_try_ok: usize,
    /// Attempts whose first call failed and a later one worked.
    pub fixed_after_failure: usize,
    /// Tools with the most failed calls, most first (at most 10).
    pub failing_tools: Vec<(String, usize)>,
    pub batches: usize,
    pub batches_ok: usize,
}

/// How far apart (seconds) two entries of one caller may be and still be linked: a search to the call it led
/// to, a schema read to its call, a failed call to its retry.
pub const STATS_LINK_SECS: i64 = 30 * 60;

/// [`ActivityStats`] of `entries` (any order).
pub fn activity_stats(entries: &[ActivityEntry]) -> ActivityStats {
    use std::collections::BTreeMap;
    let time = |e: &ActivityEntry| {
        chrono::DateTime::parse_from_rfc3339(&e.timestamp)
            .map(|t| t.timestamp())
            .unwrap_or(0)
    };
    let instant = |e: &ActivityEntry| {
        chrono::DateTime::parse_from_rfc3339(&e.timestamp)
            .map(|t| (t.timestamp(), t.timestamp_subsec_nanos()))
            .unwrap_or_default()
    };
    let mut sorted: Vec<&ActivityEntry> = entries.iter().collect();
    sorted.sort_by_key(|e| instant(e));
    let top = |counts: BTreeMap<String, usize>, n: usize| {
        let mut v: Vec<(String, usize)> = counts.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(n);
        v
    };
    let mut s = ActivityStats {
        entries: sorted.len(),
        first: sorted.first().map(|e| e.timestamp.clone()),
        last: sorted.last().map(|e| e.timestamp.clone()),
        ..ActivityStats::default()
    };
    let mut callers = BTreeMap::new();
    let mut unknown = BTreeMap::new();
    let mut failing = BTreeMap::new();
    // Per caller: when it last searched (not yet followed by a call), read each tool's schema, and the open
    // attempt at each tool (when its last call was, and whether the attempt began with a failure).
    let mut open_search: HashMap<&str, i64> = HashMap::new();
    let mut schema_at: HashMap<(&str, &str), i64> = HashMap::new();
    let mut attempt: HashMap<(&str, &str), (i64, bool, bool)> = HashMap::new();
    for e in &sorted {
        let at = time(e);
        let caller = e.caller.as_str();
        *callers.entry(e.caller.clone()).or_insert(0) += 1;
        match e.command.as_str() {
            "search" => {
                s.searches += 1;
                if let Some(words) = e
                    .detail
                    .as_deref()
                    .and_then(|d| d.strip_prefix(UNKNOWN_WORDS_PREFIX))
                {
                    s.searches_with_unknown_words += 1;
                    for w in words.split(", ").filter(|w| !w.is_empty()) {
                        *unknown.entry(w.to_string()).or_insert(0) += 1;
                    }
                }
                open_search.insert(caller, at);
            }
            "schema" => {
                s.schema_reads += 1;
                schema_at.insert((caller, e.target.as_str()), at);
            }
            "call" | "batch" => {
                if let Some(searched) = open_search.remove(caller) {
                    if at - searched <= STATS_LINK_SECS {
                        s.searches_then_call += 1;
                    }
                }
                if e.command == "batch" {
                    s.batches += 1;
                    s.batches_ok += usize::from(e.ok);
                    continue;
                }
                let tool = e.target.as_str();
                s.calls += 1;
                s.calls_ok += usize::from(e.ok);
                if !e.ok {
                    *failing.entry(e.target.clone()).or_insert(0) += 1;
                }
                let read = schema_at
                    .get(&(caller, tool))
                    .is_some_and(|&r| at - r <= STATS_LINK_SECS);
                s.calls_without_schema += usize::from(!read);
                let key = (caller, tool);
                match attempt.get_mut(&key) {
                    // A retry: the attempt's last call failed and this one is soon after it.
                    Some((last, failed_first, fixed))
                        if *failed_first && !*fixed && at - *last <= STATS_LINK_SECS =>
                    {
                        *last = at;
                        if e.ok {
                            *fixed = true;
                            s.fixed_after_failure += 1;
                        }
                    }
                    _ => {
                        s.attempts += 1;
                        s.first_try_ok += usize::from(e.ok);
                        attempt.insert(key, (at, !e.ok, false));
                    }
                }
            }
            _ => {}
        }
    }
    s.callers = top(callers, usize::MAX);
    s.unknown_words = top(unknown, 20);
    s.failing_tools = top(failing, 10);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn test_paths(tmp: &TempDir) -> UtcpPaths {
        std::env::remove_var("UTCP_LOG");
        let base = tmp.path();
        UtcpPaths {
            config_dir: base.join("config"),
            cache_dir: base.join("cache"),
            state_dir: base.join("state"),
            media_dir: base.join("media"),
            config_file: base.join("config/.utcp_config.json"),
            settings_file: base.join("config/settings.toml"),
            env_file: base.join("config/.env"),
            lock_file: base.join("config/.utcp.lock"),
            manuals_dir: base.join("cache/manuals"),
            search_index_file: base.join("cache/search_index.bin"),
            logging_sentinel: base.join("state/logging.enabled"),
            activity_log_file: base.join("state/activity.jsonl"),
            activity_log_bak: base.join("state/activity.jsonl.bak"),
            socket_endpoint: base.join("cache/utcp.sock").to_string_lossy().into_owned(),
            daemon_pid_file: base.join("state/daemon.pid"),
            separate_setup: true,
        }
    }

    #[test]
    fn logging_is_off_by_default_and_rotates_with_single_backup() {
        let tmp = TempDir::new().unwrap();
        let paths = test_paths(&tmp);
        assert!(!is_logging_enabled(&paths));

        set_logging_enabled(&paths, true).unwrap();
        assert!(is_logging_enabled(&paths));

        for i in 0..20 {
            let entry = ActivityEntry {
                timestamp: format!("2026-11-13T00:00:{:02}Z", i),
                mode: "direct".into(),
                caller: "zed".into(),
                command: "call".into(),
                target: format!("demo.tool_{}", i),
                ok: true,
                status: "200 OK".into(),
                latency_ms: 1.2,
                detail: None,
                approval: None,
            };
            append_activity_entry_with_cap(&paths, &entry, 600).unwrap();
        }

        assert!(paths.activity_log_file.exists());
        assert!(paths.activity_log_bak.exists());
        let recent = read_recent_activity(&paths, 50);
        assert!(!recent.is_empty());
        assert_eq!(recent[0].target, "demo.tool_19");

        set_logging_enabled(&paths, false).unwrap();
        assert!(!is_logging_enabled(&paths));
    }

    #[test]
    fn activity_detail_redacts_secret_env_values_and_caps_length() {
        let mut env = HashMap::new();
        env.insert("GITHUB_TOKEN".to_string(), "ghp_abcdefgh12345".to_string());
        env.insert("MY_API_KEY".to_string(), "sk-live-999999".to_string());
        env.insert("HOME".to_string(), "/home/someone".to_string());
        env.insert("SHORT_TOKEN".to_string(), "abc".to_string());

        let msg = "401 for Bearer ghp_abcdefgh12345 (key sk-live-999999) in /home/someone, abc";
        let out = activity_detail(msg, &env);
        assert!(!out.contains("ghp_abcdefgh12345"), "{out}");
        assert!(!out.contains("sk-live-999999"), "{out}");
        assert!(out.contains("***REDACTED:GITHUB_TOKEN***"), "{out}");
        assert!(out.contains("***REDACTED:MY_API_KEY***"), "{out}");
        assert!(
            out.contains("/home/someone"),
            "non-secret vars stay readable: {out}"
        );
        assert!(
            out.ends_with(", abc"),
            "short values are not redacted: {out}"
        );

        let long = "x".repeat(MAX_DETAIL_CHARS + 50);
        let cut = activity_detail(&long, &HashMap::new());
        assert!(cut.starts_with(&"x".repeat(MAX_DETAIL_CHARS)));
        assert!(cut.ends_with(&format!("(cut at {} characters)", MAX_DETAIL_CHARS)));
    }

    #[test]
    fn old_log_lines_without_detail_still_parse() {
        let line = r#"{"timestamp":"t","mode":"daemon","caller":"zed","command":"call","target":"a.b","ok":false,"status":"ERR","latency_ms":1.0}"#;
        let entry: ActivityEntry = serde_json::from_str(line).unwrap();
        assert!(entry.detail.is_none());
        assert!(!serde_json::to_string(&entry).unwrap().contains("detail"));
    }
    fn entry(
        secs: i64,
        caller: &str,
        command: &str,
        target: &str,
        ok: bool,
        detail: Option<&str>,
    ) -> ActivityEntry {
        ActivityEntry {
            timestamp: chrono::DateTime::from_timestamp(1_800_000_000 + secs, 0)
                .unwrap()
                .to_rfc3339(),
            mode: "daemon".into(),
            caller: caller.into(),
            command: command.into(),
            target: target.into(),
            ok,
            status: String::new(),
            latency_ms: 1.0,
            detail: detail.map(String::from),
            approval: None,
        }
    }

    /// Searches, unknown words, search then call, schema before call, first-try success and fixes after a
    /// failure, per caller and within the link window; the input order does not matter.
    #[test]
    fn activity_stats_count_how_agents_use_utcp() {
        let mut entries = vec![
            entry(0, "zed", "search", "list builds", true, None),
            entry(10, "zed", "schema", "p.list_builds", true, None),
            entry(
                20,
                "zed",
                "call",
                "p.list_builds",
                false,
                Some("Nothing was sent"),
            ),
            entry(30, "zed", "call", "p.list_builds", true, None),
            entry(40, "zed", "call", "p.list_builds", true, None),
            entry(
                50,
                "copilot",
                "search",
                "post to slack",
                true,
                Some("unknown words: slack"),
            ),
            entry(
                60,
                "copilot",
                "search",
                "slack pods",
                true,
                Some("unknown words: slack, pods"),
            ),
            entry(70, "copilot", "call", "p.get_build", true, None),
            entry(80, "copilot", "batch", "2 calls", false, None),
            entry(90, "copilot", "call", "p.get_log", false, None),
            entry(
                90 + STATS_LINK_SECS + 1,
                "copilot",
                "call",
                "p.get_log",
                true,
                None,
            ),
            entry(200, "zed", "dry-run", "p.get_build", true, None),
        ];
        entries.reverse();
        let s = activity_stats(&entries);
        assert_eq!(s.entries, 12);
        assert_eq!(
            s.callers,
            [("copilot".to_string(), 6), ("zed".to_string(), 6)]
        );
        assert_eq!((s.searches, s.searches_with_unknown_words), (3, 2));
        assert_eq!(
            s.unknown_words,
            [("slack".to_string(), 2), ("pods".to_string(), 1)]
        );
        assert_eq!(
            s.searches_then_call, 2,
            "zed's search and copilot's second one"
        );
        assert_eq!((s.schema_reads, s.calls, s.calls_ok), (1, 6, 4));
        assert_eq!(s.calls_without_schema, 3, "copilot's three calls");
        // zed: one attempt at list_builds that failed and was fixed, then a new attempt that worked;
        // copilot: get_build worked, get_log failed, and its next call came too late to count as a retry.
        assert_eq!(
            (s.attempts, s.first_try_ok, s.fixed_after_failure),
            (5, 3, 1)
        );
        assert_eq!(
            s.failing_tools,
            [
                ("p.get_log".to_string(), 1),
                ("p.list_builds".to_string(), 1)
            ]
        );
        assert_eq!((s.batches, s.batches_ok), (1, 0));
        assert_eq!(activity_stats(&[]), ActivityStats::default());
    }
}
