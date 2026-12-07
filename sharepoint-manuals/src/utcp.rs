//! `utcp` binary version check and execution helpers for `sharepoint-manuals`.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

pub const MIN_VERSION: (u64, u64, u64) = (0, 2, 8);

#[derive(Debug, Clone)]
pub struct Utcp {
    pub bin: PathBuf,
    pub envs: Vec<(String, PathBuf)>,
    pub direct: bool,
}

impl Utcp {
    pub fn new(bin: PathBuf) -> Self {
        Self {
            bin,
            envs: Vec::new(),
            direct: false,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.bin);
        for (k, v) in &self.envs {
            cmd.env(k, v);
        }
        if self.direct {
            cmd.arg("--direct");
        }
        cmd
    }

    pub fn version(&self) -> Option<(u64, u64, u64)> {
        version(&self.bin)
    }

    pub fn check_version(&self) -> Result<(), String> {
        check_version(&self.bin)
    }

    pub fn output(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let out = self
            .command()
            .args(args)
            .output()
            .map_err(|e| format!("cannot run {}: {e}", self.bin.display()))?;
        if !out.status.success() {
            return Err(format!(
                "utcp {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(out.stdout)
    }

    pub fn secret_is_set(&self, var: &str) -> Option<bool> {
        let out = self.command().args(["doctor", "--json"]).output().ok()?;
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
}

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
    Utcp::new(bin.to_path_buf()).output(args)
}

pub fn secret_is_set(bin: &Path, var: &str) -> Option<bool> {
    Utcp::new(bin.to_path_buf()).secret_is_set(var)
}
