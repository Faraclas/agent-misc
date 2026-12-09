//! Command line: `azure-manuals generate [--out <dir>] [--stage] [--read-only]`, `search-test [--staged]`.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::Value;

use crate::generate::{self, AZURE_TOKEN_VAR, MANUALS};
use crate::search_test;
use crate::utcp;

const HELP_TEMPLATE: &str =
    "{about-with-newline}\n{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}";

const GETTING_STARTED: &str = "\
Getting started:
  1. azure-manuals generate --stage
     Writes azure_core.utcp.json and azure_ai.utcp.json (pass --read-only to omit writes) and stages both in utcp.
  2. Configure AZURE_TOKEN in ~/.config/utcp/oauth.toml and sign in:
     utcp auth login AZURE_TOKEN   (then check with: utcp doctor)
  3. Review and test: utcp diff 'azure_*', azure-manuals search-test --staged
  4. Activate:        utcp promote 'azure_*'";

const HELP_EXAMPLES: &str = "\
Examples:
  azure-manuals generate --stage
  azure-manuals generate --read-only --stage
  azure-manuals search-test --staged";

/// Generate utcp HTTP manuals (`azure_core`, `azure_ai`) for Azure Resource Manager, Azure AI Foundry, and OpenAI.
#[derive(Parser)]
#[command(
    name = "azure-manuals",
    version,
    about,
    help_template = HELP_TEMPLATE,
    before_help = GETTING_STARTED,
    after_help = HELP_EXAMPLES,
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Write `azure_core.utcp.json`, `azure_ai.utcp.json`, `scopes.md`, and `report.json`
    Generate(GenerateArgs),
    /// Check that agents find the `azure_*` tools with `utcp search` (read-only)
    SearchTest(SearchTestArgs),
    /// Print help for this binary or one subcommand
    Help { command: Option<String> },
}

#[derive(Args)]
pub struct GenerateArgs {
    /// Output folder [default: ~/.local/share/azure-manuals]
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Stage `azure_core` and `azure_ai` in utcp (`utcp stage`)
    #[arg(long)]
    pub stage: bool,
    /// Omit write mutations while keeping GET tools and read-only POST queries (`query_subscription_cost`)
    #[arg(long)]
    pub read_only: bool,
    /// utcp binary for `--stage` [default: utcp on PATH]
    #[arg(long)]
    pub utcp: Option<PathBuf>,
}

#[derive(Args)]
pub struct SearchTestArgs {
    /// Include staged manuals in `utcp search` and `utcp list`
    #[arg(long)]
    pub staged: bool,
    /// utcp binary to run [default: utcp on PATH]
    #[arg(long)]
    pub utcp: Option<PathBuf>,
    /// Maximum 1-based rank counted as PASS [default: 5]
    #[arg(long, default_value_t = 5)]
    pub top: usize,
    /// Custom cases file [default: built-in tests/search-checks.txt]
    #[arg(long)]
    pub cases: Option<PathBuf>,
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn default_out_dir() -> PathBuf {
    let home = env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        return env_dir("LOCALAPPDATA")
            .unwrap_or_else(|| home.join("AppData").join("Local"))
            .join("azure-manuals")
            .join("manuals");
    }
    env_dir("XDG_DATA_HOME")
        .unwrap_or_else(|| home.join(".local").join("share"))
        .join("azure-manuals")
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

pub fn run_generate(args: GenerateArgs) -> Result<(), String> {
    let bin = utcp_bin(args.utcp.as_deref());
    if args.stage {
        utcp::check_version(&bin)?;
    }

    let out_dir = args.out.unwrap_or_else(default_out_dir);
    let gen = generate::generate(args.read_only);

    for (name, manual) in &gen.manuals {
        let manual_path = out_dir.join(format!("{name}.utcp.json"));
        write_json(&manual_path, manual).map_err(|e| format!("{}: {e}", manual_path.display()))?;
    }
    write_json(&out_dir.join("report.json"), &gen.report)
        .map_err(|e| format!("{}/report.json: {e}", out_dir.display()))?;
    write_atomic(&out_dir.join("scopes.md"), gen.scopes_markdown.as_bytes())
        .map_err(|e| format!("{}/scopes.md: {e}", out_dir.display()))?;

    println!(
        "Wrote {} manuals ({} tools{}) to {}",
        gen.manuals.len(),
        gen.report["total_tools"],
        if args.read_only { ", read-only" } else { "" },
        out_dir.display()
    );

    if args.stage {
        for m in MANUALS {
            let manual_path = out_dir.join(format!("{}.utcp.json", m.name));
            let p_str = manual_path.to_string_lossy();
            utcp::output(&bin, &["stage", m.name, &p_str, "--hint", m.hint])?;
        }
        println!("Staged {} manuals in utcp.", MANUALS.len());
        let has_token = utcp::secret_is_set(&bin, AZURE_TOKEN_VAR).unwrap_or(false);
        println!("\nNext steps:");
        if !has_token {
            println!(
                "  1. Configure {AZURE_TOKEN_VAR} in ~/.config/utcp/oauth.toml and run: utcp auth login {AZURE_TOKEN_VAR}"
            );
        }
        println!("  2. Inspect staged tools: utcp diff 'azure_*'");
        println!("  3. Check search ranking: azure-manuals search-test --staged");
        println!("  4. Activate manuals:     utcp promote 'azure_*'");
    }

    Ok(())
}

pub fn run_search_test_with<F>(args: &SearchTestArgs, mut exec: F) -> Result<i32, String>
where
    F: FnMut(&[&str]) -> Result<Vec<u8>, String>,
{
    let text = match &args.cases {
        Some(p) => fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?,
        None => search_test::CASES.to_string(),
    };
    let cases = search_test::parse_cases(&text)?;

    // `search --staged` searches the active manuals with the staged ones (a staged manual replaces its
    // active version), so the manuals a case may name are both lists' names: a manual that was not staged
    // again is still searched.
    let mut lists = vec![vec!["list", "--json"]];
    if args.staged {
        lists.push(vec!["list", "--staged", "--json"]);
    }
    let mut registered = BTreeSet::new();
    for list_cmd in &lists {
        let list_raw = exec(list_cmd)?;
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

    let limit = search_test::LIMIT.max(args.top).to_string();
    let mut failures = 0usize;
    for case in &cases {
        let mut s_cmd = vec!["search", &case.query, "--limit", &limit, "--json"];
        if args.staged {
            s_cmd.push("--staged");
        }
        let raw = exec(&s_cmd)?;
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
                println!("PASS  #{r:<2} {tool:<38} <- {}", case.query);
            }
            other => {
                failures += 1;
                let rank = other
                    .map(|(r, _)| format!("#{r:<2}"))
                    .unwrap_or_else(|| " - ".into());
                println!("FAIL  {rank} {:<38} <- {}", case.tools[0], case.query);
            }
        }
    }
    Ok(if failures == 0 { 0 } else { 1 })
}

pub fn run_search_test(args: SearchTestArgs) -> Result<i32, String> {
    let bin = utcp_bin(args.utcp.as_deref());
    utcp::check_version(&bin)?;
    run_search_test_with(&args, |cmd| utcp::output(&bin, cmd))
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
