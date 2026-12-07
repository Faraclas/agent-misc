//! Text formatting and atomic JSON/file writing helpers.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\[([^\]]+)\]\([^)\s]+(?:\s+"[^"]*")?\)"#).unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</?[a-zA-Z][^>]*>").unwrap());
static READ_ONLY_TAIL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(\s*Read-only\.)+\s*$").unwrap());

/// Strip Markdown links and HTML tags, collapse whitespace, and trim to `limit` chars at a word boundary.
pub fn clean_text(raw: &str, limit: usize) -> String {
    let s = LINK.replace_all(raw, "$1");
    let s = TAG.replace_all(&s, " ");
    let mut collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > limit {
        let head: String = collapsed.chars().take(limit.saturating_sub(3)).collect();
        let cut = match head.rfind(' ') {
            Some(i) => head[..i].to_string(),
            None => head,
        };
        collapsed = cut.trim_end_matches([',', ';', ':', '.']).to_string() + "...";
    }
    if !collapsed.is_empty() && !collapsed.ends_with(['.', '!', '?']) {
        collapsed.push('.');
    }
    collapsed
}

/// Returns true if a Graph schema property description marks it read-only.
pub fn is_marked_read_only(desc: &str) -> bool {
    let lower = desc.to_ascii_lowercase();
    lower.contains("read-only.")
        || lower.ends_with("read-only")
        || lower.contains("returned only on $select") && lower.contains("read-only")
}

/// Strip redundant trailing "Read-only." markers for cleaner field summaries when desired.
pub fn trim_read_only_repeats(desc: &str) -> String {
    if READ_ONLY_TAIL.is_match(desc) {
        let base = READ_ONLY_TAIL.replace(desc, "");
        if base.is_empty() {
            "Read-only.".to_string()
        } else {
            format!("{} Read-only.", base.trim_end())
        }
    } else {
        desc.to_string()
    }
}

/// Write bytes atomically via a sibling temporary file.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

/// Serialize pretty JSON with trailing newline atomically.
pub fn write_json(path: &Path, value: &Value) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}
