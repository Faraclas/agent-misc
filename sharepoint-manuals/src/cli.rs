//! Command line: `sharepoint-manuals generate --host <hostname> [--out <dir>] [--stage] [--read-only] [--utcp <path>]`,
//! `search-test [--staged] [--utcp <path>] [--top <N>] [--cases <path>]`, `help [command]`.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::Value;

use crate::generate::{self, HINT, MANUAL_NAME, SHAREPOINT_TOKEN_VAR};
use crate::search_test;
use crate::utcp::Utcp;

const HELP_TEMPLATE: &str =
    "{about-with-newline}\n{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}";

const GETTING_STARTED: &str = "\
Getting started (once per SharePoint Online tenant):
  1. sharepoint-manuals generate --host contoso.sharepoint.com --stage
     Writes sharepoint.utcp.json, scopes.md, and report.json, and stages sharepoint in utcp.
  2. Configure SHAREPOINT_TOKEN in ~/.config/utcp/oauth.toml (scope https://<host>/.default) and sign in:
     utcp auth login SHAREPOINT_TOKEN   (then check with: utcp doctor)
  3. Review and test: utcp diff sharepoint, sharepoint-manuals search-test --staged
  4. Activate:        utcp promote sharepoint";

/// Generate utcp HTTP manual (`sharepoint`) for SharePoint Online REST APIs.
#[derive(Parser)]
#[command(
    name = "sharepoint-manuals",
    version,
    about,
    help_template = HELP_TEMPLATE,
    before_help = GETTING_STARTED,
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Write `sharepoint.utcp.json`, `scopes.md`, and `report.json` for a SharePoint Online host
    Generate(GenerateArgs),
    /// Check that agents find the `sharepoint` tools with `utcp search` (read-only)
    SearchTest(SearchTestArgs),
    /// Print help for this binary or one subcommand
    Help { command: Option<String> },
}

#[derive(Args)]
struct GenerateArgs {
    /// SharePoint Online hostname (e.g. `contoso.sharepoint.com`)
    #[arg(long)]
    host: String,
    /// Output folder [default: ~/.local/share/sharepoint-manuals/<host>]
    #[arg(long)]
    out: Option<PathBuf>,
    /// Stage `sharepoint` in utcp (`utcp stage`)
    #[arg(long)]
    stage: bool,
    /// Omit write tools and emit a read-only manual
    #[arg(long)]
    read_only: bool,
    /// utcp binary for `--stage` [default: utcp on PATH]
    #[arg(long)]
    utcp: Option<PathBuf>,
}

#[derive(Args)]
struct SearchTestArgs {
    /// Include staged manuals in `utcp search` and `utcp list`
    #[arg(long)]
    staged: bool,
    /// utcp binary to run [default: utcp on PATH]
    #[arg(long)]
    utcp: Option<PathBuf>,
    /// Maximum 1-based rank counted as PASS [default: 5]
    #[arg(long, default_value_t = 5)]
    top: usize,
    /// Custom cases file [default: built-in tests/search-checks.txt]
    #[arg(long)]
    cases: Option<PathBuf>,
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn default_out_dir(host: &str) -> PathBuf {
    let home = env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        return env_dir("LOCALAPPDATA")
            .unwrap_or_else(|| home.join("AppData").join("Local"))
            .join("sharepoint-manuals")
            .join("manuals")
            .join(host);
    }
    env_dir("XDG_DATA_HOME")
        .unwrap_or_else(|| home.join(".local").join("share"))
        .join("sharepoint-manuals")
        .join(host)
}

fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

fn write_json(path: &Path, value: &Value) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    text.push('\n');
    write_atomic(path, text.as_bytes())
}

fn utcp_bin(arg: Option<&Path>) -> PathBuf {
    arg.map(Path::to_path_buf)
        .or_else(|| std::env::var_os("UTCP_BIN").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("utcp"))
}

fn run_generate(args: GenerateArgs) -> Result<(), String> {
    let gen = generate::generate(&args.host, args.read_only)?;
    let utcp = Utcp::new(utcp_bin(args.utcp.as_deref()));
    if args.stage {
        utcp.check_version()?;
    }

    let out_dir = args.out.unwrap_or_else(|| default_out_dir(&gen.host));
    let manual_path = out_dir.join(format!("{MANUAL_NAME}.utcp.json"));
    write_json(&manual_path, &gen.manual).map_err(|e| format!("{}: {e}", manual_path.display()))?;
    write_json(&out_dir.join("report.json"), &gen.report)
        .map_err(|e| format!("{}/report.json: {e}", out_dir.display()))?;
    write_atomic(&out_dir.join("scopes.md"), gen.scopes_markdown.as_bytes())
        .map_err(|e| format!("{}/scopes.md: {e}", out_dir.display()))?;

    let tool_count = gen.report["total_tools"].as_u64().unwrap_or(0);
    let mode = if args.read_only {
        format!("{}, read-only", gen.host)
    } else {
        gen.host.clone()
    };
    println!(
        "Wrote {MANUAL_NAME} ({tool_count} tools, {mode}) to {}",
        out_dir.display()
    );

    if args.stage {
        let p_str = manual_path.to_string_lossy();
        utcp.output(&["stage", MANUAL_NAME, &p_str, "--hint", HINT])?;
        println!("Staged '{MANUAL_NAME}' in utcp.");
        let has_token = utcp.secret_is_set(SHAREPOINT_TOKEN_VAR).unwrap_or(false);
        println!("\nNext steps:");
        if !has_token {
            println!(
                "  1. Configure {SHAREPOINT_TOKEN_VAR} in ~/.config/utcp/oauth.toml \
                 (scope https://{}/.default) and run: utcp auth login {SHAREPOINT_TOKEN_VAR}",
                gen.host
            );
        }
        println!("  2. Inspect staged tools: utcp diff {MANUAL_NAME}");
        println!("  3. Check search ranking: sharepoint-manuals search-test --staged");
        println!("  4. Activate manual:      utcp promote {MANUAL_NAME}");
    }

    Ok(())
}

pub(crate) fn run_search_test_with(
    utcp: &Utcp,
    staged: bool,
    top: usize,
    cases_path: Option<&Path>,
) -> Result<i32, String> {
    utcp.check_version()?;
    let text = match cases_path {
        Some(p) => fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?,
        None => search_test::CASES.to_string(),
    };
    let cases = search_test::parse_cases(&text)?;

    // `search --staged` searches the active manuals with the staged ones (a staged manual replaces its
    // active version), so the manuals a case may name are both lists' names: a manual that was not staged
    // again is still searched.
    let mut lists = vec![vec!["list", "--json"]];
    if staged {
        lists.push(vec!["list", "--staged", "--json"]);
    }
    let mut registered = BTreeSet::new();
    for list_cmd in &lists {
        let list_raw = utcp.output(list_cmd)?;
        let list_val: Value =
            serde_json::from_slice(&list_raw).map_err(|e| format!("utcp list --json: {e}"))?;
        for arr in [
            list_val.as_array(),
            list_val.get("manuals").and_then(Value::as_array),
            list_val.get("staged").and_then(Value::as_array),
        ]
        .into_iter()
        .flatten()
        {
            for item in arr {
                if let Some(name) = item
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| item.as_str())
                {
                    registered.insert(name.to_string());
                }
            }
        }
    }

    let limit = search_test::LIMIT.max(top).to_string();
    let mut failures = 0usize;
    for case in &cases {
        let mut s_cmd = vec!["search", &case.query, "--limit", &limit, "--json"];
        if staged {
            s_cmd.push("--staged");
        }
        let raw = utcp.output(&s_cmd)?;
        let val: Value =
            serde_json::from_slice(&raw).map_err(|e| format!("utcp search --json: {e}"))?;
        let arr = val
            .as_array()
            .or_else(|| val.get("results").and_then(Value::as_array))
            .or_else(|| val.get("tools").and_then(Value::as_array));
        let mut names = Vec::new();
        if let Some(items) = arr {
            for item in items {
                if let Some(n) = item.get("name").and_then(Value::as_str) {
                    names.push(n.to_string());
                }
            }
        }
        match search_test::rank_of(case, &names, &registered) {
            Some((r, tool)) if r <= top => {
                println!("PASS  #{r:<2} {tool:<36} <- {}", case.query);
            }
            other => {
                failures += 1;
                let rank = other
                    .map(|(r, _)| format!("#{r:<2}"))
                    .unwrap_or_else(|| " - ".into());
                println!("FAIL  {rank} {:<36} <- {}", case.tools[0], case.query);
            }
        }
    }
    Ok(if failures == 0 { 0 } else { 1 })
}

fn run_search_test(args: SearchTestArgs) -> Result<i32, String> {
    let utcp = Utcp::new(utcp_bin(args.utcp.as_deref()));
    run_search_test_with(&utcp, args.staged, args.top, args.cases.as_deref())
}

pub fn run_from<I, T>(itr: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(itr) {
        Ok(c) => c,
        Err(e) => {
            let _ = e.print();
            return e.exit_code();
        }
    };
    let res = match cli.command {
        Cmd::Generate(args) => run_generate(args).map(|()| 0),
        Cmd::SearchTest(args) => run_search_test(args),
        Cmd::Help { command } => {
            let mut cmd = Cli::command();
            match command {
                None => {
                    let _ = cmd.print_help();
                    println!();
                    Ok(0)
                }
                Some(sub) => match cmd.find_subcommand_mut(&sub) {
                    Some(sc) => {
                        let _ = sc.print_long_help();
                        println!();
                        Ok(0)
                    }
                    None => Err(format!("unknown subcommand '{sub}'")),
                },
            }
        }
    };
    match res {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("error: {msg}");
            1
        }
    }
}

pub fn main() -> i32 {
    run_from(std::env::args_os())
}
