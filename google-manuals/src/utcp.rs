//! Running utcp: the version check, `utcp import-mcp` (which reads a server's tools), `utcp stage`, whether the
//! sign-in profile exists, and running utcp for its output (`search-test`).

use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// The oldest utcp that runs these manuals: 0.4.0 speaks MCP 2026-07-28 (the Google servers other than People),
/// answers Google's approval questions (`approvals.toml`), inlines the `$defs` of their schemas, signs in with OAuth
/// (`oauth.toml`) and makes a tool that reports an error fail the call.
pub const MIN_VERSION: (u64, u64, u64) = (0, 4, 0);

/// "0.4.0", for messages.
pub fn min_version_text() -> String {
    let (a, b, c) = MIN_VERSION;
    format!("{a}.{b}.{c}")
}

/// The version `utcp --version` prints ("utcp 0.4.0"), or `None` when it cannot be run or read.
pub fn version(bin: &Path) -> Option<(u64, u64, u64)> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let word = text.split_whitespace().nth(1)?;
    let core = word.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// `Ok(())` when `bin` is utcp [`MIN_VERSION`] or newer, else why not.
pub fn check_version(bin: &Path) -> Result<(), String> {
    match version(bin) {
        Some(v) if v >= MIN_VERSION => Ok(()),
        Some((a, b, c)) => Err(format!(
            "{} is utcp {a}.{b}.{c}; utcp {} or newer is needed",
            bin.display(),
            min_version_text()
        )),
        None => Err(format!(
            "cannot read the version of {} (utcp --version); utcp {} or newer is needed",
            bin.display(),
            min_version_text()
        )),
    }
}

/// What `bin args` prints on standard output, or why it could not run or failed (with utcp's error output).
pub fn output(bin: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
    if !out.status.success() {
        return Err(format!(
            "utcp {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// `utcp import-mcp <manual> --url <url> -o <file>`: asks the server for its tools (no sign-in needed; Google answers
/// `tools/list` without one) and writes utcp's manual for them, then reads it back. utcp finds the server's protocol
/// version, keeps the tools' annotations and inlines their `$defs`.
pub fn import_mcp(bin: &Path, manual: &str, url: &str, file: &Path) -> Result<Value, String> {
    let file_arg = file.to_string_lossy();
    output(
        bin,
        &[
            "--direct",
            "import-mcp",
            manual,
            "--url",
            url,
            "-o",
            file_arg.as_ref(),
        ],
    )?;
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let _ = std::fs::remove_file(file);
    serde_json::from_str(&text)
        .map_err(|e| format!("utcp import-mcp {manual} wrote no manual: {e}"))
}

/// `utcp stage <manual> <file> --hint <hint>`.
pub fn stage(bin: &Path, manual: &str, file: &Path, hint: &str) -> Result<(), String> {
    let file_arg = file.to_string_lossy();
    output(bin, &["stage", manual, file_arg.as_ref(), "--hint", hint]).map(|_| ())
}

/// Whether utcp's `oauth.toml` has the profile `name` and whether it is signed in, from `utcp doctor --json`. `None`
/// when doctor cannot be run or read, or has no such profile.
pub fn profile_state(bin: &Path, name: &str) -> Option<bool> {
    let out = Command::new(bin).args(["doctor", "--json"]).output().ok()?;
    let doctor: Value = serde_json::from_slice(&out.stdout).ok()?;
    profile_state_in(&doctor, name)
}

pub(crate) fn profile_state_in(doctor: &Value, name: &str) -> Option<bool> {
    doctor["doctor"]["oauth"]["profiles"]
        .as_array()?
        .iter()
        .find(|p| p["name"] == name)
        .map(|p| p["signed_in"] == true)
}
