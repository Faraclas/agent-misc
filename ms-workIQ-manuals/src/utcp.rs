//! `utcp` binary version check and execution helpers for `ms-workiq-manuals`.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

pub const MIN_VERSION: (u64, u64, u64) = (0, 2, 8);

pub fn min_version_text() -> String {
    let (a, b, c) = MIN_VERSION;
    format!("{a}.{b}.{c}")
}

pub fn version(bin: &Path) -> Option<(u64, u64, u64)> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let word = text.split_whitespace().nth(1)?;
    let core = word.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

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

pub fn secret_is_set(bin: &Path, var: &str) -> Option<bool> {
    let out = Command::new(bin).args(["doctor", "--json"]).output().ok()?;
    let doctor: Value = serde_json::from_slice(&out.stdout).ok()?;
    let mut found = None;
    for c in doctor["doctor"]["credentials"].as_array()? {
        if c["env_var"] == var {
            if c["is_set"] == true {
                return Some(true);
            }
            found = Some(false);
        }
    }
    found
}
