//! Pinned Microsoft Graph OpenAPI v1.0 YAML download, SHA-256 verification, and cache paths.
//!
//! Downloaded on demand from `raw.githubusercontent.com/microsoftgraph/msgraph-metadata` and verified
//! against `pins.json` before caching or parsing. Nothing from Microsoft is stored in this repository.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::http::{Request, Transport};
use crate::text::write_atomic;

pub const USER_AGENT: &str = concat!(
    "ms-graph-manuals/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/Faraclas/agent-misc)"
);
pub const PINS: &str = include_str!("../pins.json");
const RAW_BASE: &str = "https://raw.githubusercontent.com";
const API_BASE: &str = "https://api.github.com";

#[derive(Debug)]
pub struct SourceError(pub String);

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceError {}

type Result<T> = std::result::Result<T, SourceError>;

fn fail<T>(msg: impl Into<String>) -> Result<T> {
    Err(SourceError(msg.into()))
}

#[derive(Clone, Debug)]
pub struct Pins {
    pub repository: String,
    pub commit: String,
    pub commit_date: String,
    pub file: String,
    pub api_version: String,
    pub sha256: String,
    pub length: u64,
}

impl Pins {
    pub fn parse(text: &str) -> Result<Pins> {
        let v: Value = serde_json::from_str(text)
            .map_err(|e| SourceError(format!("pins file: not valid JSON ({e})")))?;
        let s = |k: &str| -> Result<String> {
            match v[k].as_str() {
                Some(s) if !s.is_empty() => Ok(s.to_string()),
                _ => fail(format!("pins file: '{k}' is missing")),
            }
        };
        Ok(Pins {
            repository: s("repository")?,
            commit: s("commit")?,
            commit_date: s("commit_date")?,
            file: s("file")?,
            api_version: s("api_version")?,
            sha256: s("sha256")?,
            length: v["length"].as_u64().unwrap_or(0),
        })
    }

    pub fn load(path: Option<&Path>) -> Result<Pins> {
        match path {
            None => Pins::parse(PINS),
            Some(p) => {
                let text = fs::read_to_string(p)
                    .map_err(|e| SourceError(format!("{}: {e}", p.display())))?;
                Pins::parse(&text)
            }
        }
    }

    pub fn url(&self) -> String {
        format!(
            "{RAW_BASE}/{}/{}/{}",
            self.repository, self.commit, self.file
        )
    }

    pub fn source_json(&self) -> Value {
        serde_json::json!({
            "repository": self.repository,
            "commit": self.commit,
            "commit_date": self.commit_date,
            "file": self.file,
            "sha256": self.sha256,
        })
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "repository": self.repository,
            "commit": self.commit,
            "commit_date": self.commit_date,
            "file": self.file,
            "api_version": self.api_version,
            "sha256": self.sha256,
            "length": self.length,
        })
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn home_dir() -> PathBuf {
    env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .unwrap_or_else(|| PathBuf::from("."))
}

fn local_app_data() -> PathBuf {
    env_dir("LOCALAPPDATA").unwrap_or_else(|| home_dir().join("AppData").join("Local"))
}

pub fn default_cache_dir() -> PathBuf {
    if cfg!(windows) {
        return local_app_data().join("ms-graph-manuals").join("cache");
    }
    env_dir("XDG_CACHE_HOME")
        .unwrap_or_else(|| home_dir().join(".cache"))
        .join("ms-graph-manuals")
}

pub fn default_out_dir() -> PathBuf {
    if cfg!(windows) {
        return local_app_data().join("ms-graph-manuals").join("manuals");
    }
    env_dir("XDG_DATA_HOME")
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
        .join("ms-graph-manuals")
}

fn get(transport: &mut Transport, url: &str, accept: &str) -> Result<Vec<u8>> {
    let req = Request {
        method: "GET",
        url: url.to_string(),
        headers: vec![
            ("User-Agent".into(), USER_AGENT.into()),
            ("Accept".into(), accept.into()),
        ],
        body: None,
    };
    let resp = transport(&req).map_err(|e| SourceError(format!("cannot download {url} ({e})")))?;
    if resp.status != 200 {
        return fail(format!("{url} answered HTTP {}", resp.status));
    }
    Ok(resp.body)
}

pub fn fetch_spec(
    transport: &mut Transport,
    pins: &Pins,
    cache_dir: &Path,
) -> Result<(Vec<u8>, bool)> {
    let cached = cache_dir.join(format!("{}.yaml", pins.sha256));
    if let Ok(data) = fs::read(&cached) {
        if sha256_hex(&data) == pins.sha256 {
            return Ok((data, false));
        }
    }
    let url = pins.url();
    let data = get(transport, &url, "application/octet-stream")?;
    let got = sha256_hex(&data);
    if got != pins.sha256 {
        return fail(format!(
            "{url} does not match the pinned file (SHA-256 {got}, expected {}); nothing was used",
            pins.sha256
        ));
    }
    fs::create_dir_all(cache_dir)
        .map_err(|e| SourceError(format!("{}: {e}", cache_dir.display())))?;
    write_atomic(&cached, &data).map_err(|e| SourceError(format!("{}: {e}", cached.display())))?;
    Ok((data, true))
}

pub fn discover_pins(
    transport: &mut Transport,
    current: &Pins,
    commit: &str,
    api_version: &str,
) -> Result<Pins> {
    let url = format!("{API_BASE}/repos/{}/commits/{commit}", current.repository);
    let info: Value = serde_json::from_slice(&get(transport, &url, "application/vnd.github+json")?)
        .map_err(|e| SourceError(format!("{url}: not JSON ({e})")))?;
    let full = info["sha"].as_str().unwrap_or("").to_string();
    if full.len() != 40 {
        return fail(format!("{url}: no commit sha in the answer"));
    }
    let date = info["commit"]["committer"]["date"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let mut pins = Pins {
        commit: full,
        commit_date: date,
        file: format!("openapi/{api_version}/openapi.yaml"),
        api_version: api_version.to_string(),
        sha256: String::new(),
        length: 0,
        ..current.clone()
    };
    let data = get(transport, &pins.url(), "application/octet-stream")?;
    let head = std::str::from_utf8(&data[..data.len().min(512)])
        .map_err(|_| SourceError(format!("{} is not UTF-8", pins.url())))?;
    if !head.lines().any(|l| l.starts_with("openapi: 3.")) {
        return fail(format!(
            "{} is not an OpenAPI 3 YAML description",
            pins.url()
        ));
    }
    pins.length = data.len() as u64;
    pins.sha256 = sha256_hex(&data);
    Ok(pins)
}
