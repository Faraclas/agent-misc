//! Command line: `ms-workiq-manuals generate [--copilot-chat] [--out <dir>] [--stage]`, `search-test [--staged]`.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::Value;

use crate::generate::{self, EndpointTarget, HINT, MANUAL_NAME, WORKIQ_TOKEN_VAR};
use crate::search_test;
use crate::utcp;

const HELP_TEMPLATE: &str =
    "{about-with-newline}\n{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}";

const GETTING_STARTED: &str = "\
Getting started:
  1. ms-workiq-manuals generate --stage
     Writes workiq.utcp.json (or pass --copilot-chat for the Graph M365 Copilot Chat endpoint) and stages it in utcp.
  2. Configure WORKIQ_TOKEN in ~/.config/utcp/oauth.toml and sign in:
     utcp auth login WORKIQ_TOKEN   (then check with: utcp doctor)
  3. Review and test: utcp diff workiq, ms-workiq-manuals search-test --staged
  4. Activate:        utcp promote workiq";

/// Generate utcp HTTP manual (`workiq`) for Microsoft Work IQ REST and M365 Copilot Chat REST APIs.
#[derive(Parser)]
#[command(
    name = "ms-workiq-manuals",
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
    /// Write the `workiq` manual and `report.json`
    Generate(GenerateArgs),
    /// Check that agents find the `workiq` tools with `utcp search` (read-only)
    SearchTest(SearchTestArgs),
    /// Print help for this binary or one subcommand
    Help { command: Option<String> },
}

#[derive(Args)]
struct GenerateArgs {
    /// Output folder [default: ~/.local/share/ms-workiq-manuals]
    #[arg(long)]
    out: Option<PathBuf>,
    /// Target Graph-hosted Microsoft 365 Copilot Chat API (`https://graph.microsoft.com/beta/copilot`) instead of `workiq.svc.cloud.microsoft/rest`
    #[arg(long)]
    copilot_chat: bool,
    /// Stage `workiq` in utcp (`utcp stage`)
    #[arg(long)]
    stage: bool,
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

fn default_out_dir() -> PathBuf {
    let home = env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        return env_dir("LOCALAPPDATA")
            .unwrap_or_else(|| home.join("AppData").join("Local"))
            .join("ms-workiq-manuals")
            .join("manuals");
    }
    env_dir("XDG_DATA_HOME")
        .unwrap_or_else(|| home.join(".local").join("share"))
        .join("ms-workiq-manuals")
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
    let bin = utcp_bin(args.utcp.as_deref());
    if args.stage {
        utcp::check_version(&bin)?;
    }

    let target = if args.copilot_chat {
        EndpointTarget::CopilotChatGraph
    } else {
        EndpointTarget::WorkIqRest
    };
    let out_dir = args.out.unwrap_or_else(default_out_dir);
    let gen = generate::generate(target);

    let manual_path = out_dir.join(format!("{MANUAL_NAME}.utcp.json"));
    write_json(&manual_path, &gen.manual).map_err(|e| format!("{}: {e}", manual_path.display()))?;
    write_json(&out_dir.join("report.json"), &gen.report)
        .map_err(|e| format!("{}/report.json: {e}", out_dir.display()))?;
    write_atomic(&out_dir.join("scopes.md"), gen.scopes_markdown.as_bytes())
        .map_err(|e| format!("{}/scopes.md: {e}", out_dir.display()))?;

    println!(
        "Wrote {MANUAL_NAME} (2 tools, {}) to {}",
        target.label(),
        out_dir.display()
    );

    if args.stage {
        let p_str = manual_path.to_string_lossy();
        utcp::output(&bin, &["stage", MANUAL_NAME, &p_str, "--hint", HINT])?;
        println!("Staged '{MANUAL_NAME}' in utcp.");
        let has_token = utcp::secret_is_set(&bin, WORKIQ_TOKEN_VAR).unwrap_or(false);
        println!("\nNext steps:");
        if !has_token {
            println!("  1. Configure {WORKIQ_TOKEN_VAR} in ~/.config/utcp/oauth.toml and run: utcp auth login {WORKIQ_TOKEN_VAR}");
        }
        println!("  2. Inspect staged tools: utcp diff {MANUAL_NAME}");
        println!("  3. Check search ranking: ms-workiq-manuals search-test --staged");
        println!("  4. Activate manual:      utcp promote {MANUAL_NAME}");
    }

    Ok(())
}

fn run_search_test(args: SearchTestArgs) -> Result<i32, String> {
    let bin = utcp_bin(args.utcp.as_deref());
    utcp::check_version(&bin)?;
    let text = match &args.cases {
        Some(p) => fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?,
        None => search_test::CASES.to_string(),
    };
    let cases = search_test::parse_cases(&text)?;

    let mut list_cmd = vec!["list", "--json"];
    if args.staged {
        list_cmd.push("--staged");
    }
    let list_raw = utcp::output(&bin, &list_cmd)?;
    let list_val: Value =
        serde_json::from_slice(&list_raw).map_err(|e| format!("utcp list --json: {e}"))?;
    let mut registered = BTreeSet::new();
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

    let limit = search_test::LIMIT.max(args.top).to_string();
    let mut failures = 0usize;
    for case in &cases {
        let mut s_cmd = vec!["search", &case.query, "--limit", &limit, "--json"];
        if args.staged {
            s_cmd.push("--staged");
        }
        let raw = utcp::output(&bin, &s_cmd)?;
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
            Some((r, tool)) if r <= args.top => {
                println!("PASS  #{r:<2} {tool:<32} <- {}", case.query);
            }
            other => {
                failures += 1;
                let rank = other
                    .map(|(r, _)| format!("#{r:<2}"))
                    .unwrap_or_else(|| " - ".into());
                println!("FAIL  {rank} {:<32} <- {}", case.tools[0], case.query);
            }
        }
    }
    Ok(if failures == 0 { 0 } else { 1 })
}

pub fn main() -> i32 {
    let cli = Cli::parse();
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
