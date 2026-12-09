//! Command line: `ms-graph-manuals generate [--out <dir>] [--stage] [--read-only]`, `search-test [--staged]`, `pins`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::Value;

use crate::config::{Config, TOKEN_VAR};
use crate::generate;
use crate::http::ureq_transport;
use crate::search_test::{self, Totals};
use crate::source::{self, Pins};
use crate::text::{write_atomic, write_json};
use crate::utcp;

const HELP_TEMPLATE: &str =
    "{about-with-newline}\n{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}";

const GETTING_STARTED: &str = "\
Getting started (once per user):
  1. ms-graph-manuals generate --stage
     Writes the 10 Microsoft Graph manuals and stages them in utcp.
  2. Configure MSGRAPH_TOKEN in ~/.config/utcp/oauth.toml and sign in:
     utcp auth login MSGRAPH_TOKEN   (then check with: utcp doctor)
  3. Review and test the staged manuals: utcp diff 'msgraph_*', ms-graph-manuals search-test --staged
  4. Make them active for your agents: utcp promote 'msgraph_*'";

const HELP_EXAMPLES: &str = "\
Examples:
  ms-graph-manuals generate --stage
  ms-graph-manuals generate --read-only --stage
  ms-graph-manuals search-test --staged";

/// Generate utcp HTTP manuals for Microsoft Graph v1.0 from Microsoft's OpenAPI description.
#[derive(Parser)]
#[command(
    name = "ms-graph-manuals",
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
    /// Write the 10 Microsoft Graph manuals (no token needed)
    Generate(GenerateArgs),
    /// Check that agents find the right tools with utcp search (read-only)
    SearchTest(SearchTestArgs),
    /// Maintainers: pin another commit of microsoftgraph/msgraph-metadata
    Pins(PinsArgs),
    /// Print help for this binary or one subcommand
    Help { command: Option<String> },
}

#[derive(Args)]
struct GenerateArgs {
    /// Output folder for generated manuals [default: ~/.local/share/ms-graph-manuals]
    #[arg(long)]
    out: Option<PathBuf>,
    /// Cache folder for the downloaded OpenAPI YAML [default: ~/.cache/ms-graph-manuals]
    #[arg(long)]
    cache: Option<PathBuf>,
    /// Also stage every manual in utcp (`utcp stage`)
    #[arg(long)]
    stage: bool,
    /// utcp binary for `--stage` [default: utcp on PATH]
    #[arg(long)]
    utcp: Option<PathBuf>,
    /// Leave out all write tools (emit read-only manuals)
    #[arg(long)]
    read_only: bool,
    /// Override pins.json path (maintainers/tests)
    #[arg(long, hide = true)]
    pins: Option<PathBuf>,
}

#[derive(Args)]
pub(crate) struct SearchTestArgs {
    /// Include staged manuals in `utcp search` and `utcp list`
    #[arg(long)]
    pub(crate) staged: bool,
    /// utcp binary to run [default: utcp on PATH]
    #[arg(long)]
    pub(crate) utcp: Option<PathBuf>,
    /// Maximum 1-based rank counted as PASS [default: 5]
    #[arg(long, default_value_t = 5)]
    pub(crate) top: usize,
    /// Custom cases file [default: built-in tests/search-checks.txt]
    #[arg(long)]
    pub(crate) cases: Option<PathBuf>,
}

#[derive(Args)]
struct PinsArgs {
    /// Commit SHA or ref in microsoftgraph/msgraph-metadata
    #[arg(long)]
    commit: String,
    /// Graph API version folder [default: v1.0]
    #[arg(long, default_value = "v1.0")]
    api_version: String,
    /// Destination pins.json path [default: ./pins.json]
    #[arg(long, default_value = "pins.json")]
    out: PathBuf,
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

    let pins = Pins::load(args.pins.as_deref()).map_err(|e| e.to_string())?;
    let cache_dir = args.cache.unwrap_or_else(source::default_cache_dir);
    let out_dir = args.out.unwrap_or_else(source::default_out_dir);

    let mut transport = ureq_transport();
    let (raw_yaml, downloaded) =
        source::fetch_spec(&mut transport, &pins, &cache_dir).map_err(|e| e.to_string())?;
    if downloaded {
        println!(
            "Downloaded and verified {} ({:.1} MB)",
            pins.file,
            raw_yaml.len() as f64 / (1024.0 * 1024.0)
        );
    }

    let mut config = Config::real();
    config.read_only = args.read_only;

    let generated = generate::generate(&raw_yaml, &config, &pins).map_err(|e| e.to_string())?;
    fs::create_dir_all(&out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;

    for (name, manual) in &generated.manuals {
        let path = out_dir.join(format!("{name}.utcp.json"));
        write_json(&path, manual).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let report_path = out_dir.join("report.json");
    write_json(&report_path, &generated.report)
        .map_err(|e| format!("{}: {e}", report_path.display()))?;
    let scopes_path = out_dir.join("scopes.md");
    write_atomic(&scopes_path, generated.scopes_markdown.as_bytes())
        .map_err(|e| format!("{}: {e}", scopes_path.display()))?;

    println!(
        "Wrote {} manuals ({} tools{}) to {}",
        generated.manuals.len(),
        generated.report["total_tools"],
        if args.read_only { ", read-only" } else { "" },
        out_dir.display()
    );

    if args.stage {
        for m in &config.manuals {
            let path = out_dir.join(format!("{}.utcp.json", m.name));
            let path_s = path.to_string_lossy();
            utcp::output(&bin, &["stage", m.name, &path_s, "--hint", m.hint])?;
        }
        println!("Staged {} manuals in utcp.", config.manuals.len());
        let has_token = utcp::secret_is_set(&bin, TOKEN_VAR).unwrap_or(false);
        println!("\nNext steps:");
        if !has_token {
            println!("  1. Configure {TOKEN_VAR} in ~/.config/utcp/oauth.toml and run: utcp auth login {TOKEN_VAR}");
        }
        println!("  2. Inspect staged tools: utcp diff 'msgraph_*'");
        println!("  3. Check search ranking: ms-graph-manuals search-test --staged");
        println!("  4. Activate manuals:     utcp promote 'msgraph_*'");
    }

    Ok(())
}

fn registered_manuals(bin: &Path, staged: bool) -> Result<BTreeSet<String>, String> {
    // `search --staged` searches the active manuals with the staged ones (a staged manual replaces its
    // active version), so a case may name either list's manuals.
    let mut lists = vec![vec!["list", "--json"]];
    if staged {
        lists.push(vec!["list", "--staged", "--json"]);
    }
    let mut set = BTreeSet::new();
    let collect = |arr: Option<&Vec<Value>>, set: &mut BTreeSet<String>| {
        if let Some(items) = arr {
            for item in items {
                if let Some(name) = item
                    .get("name")
                    .and_then(Value::as_str)
                    .or_else(|| item.as_str())
                {
                    set.insert(name.to_string());
                }
            }
        }
    };
    for cmd in &lists {
        let raw = utcp::output(bin, cmd)?;
        let v: Value =
            serde_json::from_slice(&raw).map_err(|e| format!("utcp list --json: {e}"))?;
        collect(v.as_array(), &mut set);
        collect(v.get("manuals").and_then(Value::as_array), &mut set);
        collect(v.get("staged").and_then(Value::as_array), &mut set);
    }
    Ok(set)
}

fn search_tools(
    bin: &Path,
    query: &str,
    limit: usize,
    staged: bool,
) -> Result<Vec<String>, String> {
    let lim = limit.to_string();
    let mut cmd = vec!["search", query, "--limit", &lim, "--json"];
    if staged {
        cmd.push("--staged");
    }
    let raw = utcp::output(bin, &cmd)?;
    let v: Value = serde_json::from_slice(&raw).map_err(|e| format!("utcp search --json: {e}"))?;
    let arr = v
        .as_array()
        .or_else(|| v.get("results").and_then(Value::as_array))
        .or_else(|| v.get("tools").and_then(Value::as_array));
    let mut names = Vec::new();
    if let Some(items) = arr {
        for item in items {
            if let Some(n) = item.get("name").and_then(Value::as_str) {
                names.push(n.to_string());
            }
        }
    }
    Ok(names)
}

pub(crate) fn run_search_test(args: SearchTestArgs) -> Result<i32, String> {
    let bin = utcp_bin(args.utcp.as_deref());
    utcp::check_version(&bin)?;
    let text = match &args.cases {
        Some(p) => fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?,
        None => search_test::CASES.to_string(),
    };
    let cases = search_test::parse_cases(&text)?;
    let registered = registered_manuals(&bin, args.staged)?;
    let limit = search_test::LIMIT.max(args.top);

    let mut results_store = Vec::new();
    for case in &cases {
        let names = if case
            .tools
            .iter()
            .any(|t| registered.contains(search_test::manual_of(t)))
        {
            search_tools(&bin, &case.query, limit, args.staged)?
        } else {
            Vec::new()
        };
        results_store.push(names);
    }

    let rows: Vec<_> = cases
        .iter()
        .zip(results_store.iter())
        .map(|(c, r)| search_test::evaluate(c, r, &registered, args.top))
        .collect();

    for row in &rows {
        let rank = row
            .rank
            .map(|r| format!("#{r:<2}"))
            .unwrap_or_else(|| " - ".into());
        let extra = match (&row.outcome, &row.first) {
            (search_test::Outcome::Fail, Some(first)) => format!(" (first: {first})"),
            _ => String::new(),
        };
        println!(
            "{:<5} {} {:<42} <- {}{}",
            row.outcome.word(),
            rank,
            row.tool,
            row.case.query,
            extra
        );
    }

    let totals = Totals::of(&rows);
    let ran = totals.cases.saturating_sub(totals.skipped);
    println!(
        "\n{ran}/{} searched ({} skipped): top-1 {}, top-3 {}, top-5 {}, known {}, failed {}",
        totals.cases,
        totals.skipped,
        totals.top1,
        totals.top3,
        totals.top5,
        totals.known,
        totals.failures
    );
    if ran == 0 {
        return Err(
            "no search case names a registered manual: generate and stage (or register) the msgraph_* manuals first"
                .into(),
        );
    }
    Ok(if totals.failures == 0 { 0 } else { 1 })
}

fn run_pins(args: PinsArgs) -> Result<(), String> {
    let current = Pins::load(None).map_err(|e| e.to_string())?;
    let mut transport = ureq_transport();
    let updated = source::discover_pins(&mut transport, &current, &args.commit, &args.api_version)
        .map_err(|e| e.to_string())?;
    write_json(&args.out, &updated.to_json())
        .map_err(|e| format!("{}: {e}", args.out.display()))?;
    println!(
        "Pinned {} @ {} ({} bytes, sha256 {}) -> {}",
        updated.file,
        &updated.commit[..12],
        updated.length,
        &updated.sha256[..16],
        args.out.display()
    );
    Ok(())
}

pub fn main() -> i32 {
    let cli = Cli::parse();
    let res = match cli.command {
        Cmd::Generate(args) => run_generate(args).map(|()| 0),
        Cmd::SearchTest(args) => run_search_test(args),
        Cmd::Pins(args) => run_pins(args).map(|()| 0),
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
