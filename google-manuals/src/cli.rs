//! Command line: `google-manuals generate [--stage]`, `check [--write <file>]`, `search-test [--staged]`, `help`.

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::Value;

use crate::check;
use crate::config::{SECRET_VAR, TOKEN_VAR};
use crate::generate::{self, GenerateError, Generated, Options};
use crate::http::ureq_transport;
use crate::search_test::{self, Totals};
use crate::tools::Reviewed;
use crate::utcp;

const HELP_TEMPLATE: &str =
    "{about-with-newline}\n{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}";

const GETTING_STARTED: &str = "\
Getting started (once per user):
  1. google-manuals generate --stage
     Writes the manuals and stages them in utcp (agents do not see them yet), plus the sign-in profile to copy.
  2. Make a Google OAuth client and sign in: README, \"The sign-in\"; then utcp auth login GOOGLE_WORKSPACE_TOKEN
  3. Review and try the staged manuals: utcp diff 'google_*', utcp call --staged google_people.get_user_profile
  4. Make them active for your agents: utcp promote 'google_*'
generate prints these steps again when it is done. After upgrading google-manuals, run step 1 again, check what
changes with utcp diff 'google_*', then step 4.";

const HELP_EXAMPLES: &str = "\
Examples:
  google-manuals help                prints this message
  google-manuals help generate       prints the help for the generate command
  google-manuals generate --help     the same";

const GENERATE_LONG: &str = "\
Write the manuals for Google Workspace's MCP servers.

Asks each server for its tools through utcp (utcp import-mcp; no sign-in is needed for this) and writes one utcp
manual per server, report.json, and two snippets to copy into utcp's configuration: oauth.toml.snippet (the sign-in
profile GOOGLE_WORKSPACE_TOKEN with the scopes these manuals need) and approvals.toml.snippet (who answers Google's
approval questions). Needs utcp 0.4.0 or newer.

With --stage the manuals go to utcp's staging area, where agents do not see them yet: review them with
utcp diff 'google_*', try them with utcp call --staged, then make them active with utcp promote 'google_*'.

Example (writes, stages, and prints what to do next):
  google-manuals generate --stage

Run it again to update the manuals, for example after upgrading google-manuals.";

const CHECK_LONG: &str = "\
Maintainers: compare Google's servers with the tools google-manuals was reviewed against (google-tools.json).

For each server, lists the tools that are new, missing, or changed (read or write, or their OAuth scopes), and the
tools the sign-in profile's scopes can't run. Reads no account data (no sign-in needed). Exits with 1 when anything
differs. --write <file> saves what Google lists now in that format (review the diff, then rebuild).";

const SEARCH_TEST_LONG: &str = "\
Check that agents find the right tools with utcp search (read-only).

Runs utcp search for each case (a query and the tools that count as a right answer) and prints the rank of the best
one, then the totals. A case whose manuals are not registered in utcp is skipped. Exits with 1 when a case that is
not marked as a known miss is not in the top N. It only reads: nothing is staged, promoted or changed.

Cases file format, one case per line (# starts a comment):
  <query> -> <manual>.<tool> | <manual>.<tool> [known miss: <reason>]

Example (after generate --stage, before utcp promote):
  google-manuals search-test --staged";

/// Generate utcp manuals for Google Workspace's MCP servers.
#[derive(Parser)]
#[command(
    name = "google-manuals",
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
    /// Write the manuals and the sign-in profile (no sign-in needed)
    #[command(long_about = GENERATE_LONG)]
    Generate(GenerateArgs),
    /// Check that agents find the right tools with utcp search (read-only)
    #[command(long_about = SEARCH_TEST_LONG)]
    SearchTest(SearchTestArgs),
    /// Maintainers: compare Google's servers with the reviewed tool list
    #[command(long_about = CHECK_LONG)]
    Check(CheckArgs),
    /// Print this message, or the help for one command
    Help {
        /// The command to print the help for
        command: Option<String>,
    },
}

#[derive(Args)]
struct GenerateArgs {
    /// Folder for the manuals [default: ~/.local/share/google-manuals, on Windows
    /// %LOCALAPPDATA%\google-manuals\manuals]
    #[arg(long)]
    out: Option<PathBuf>,
    /// Also stage every manual in utcp (utcp stage), so you can review and try them before agents see them
    #[arg(long)]
    stage: bool,
    /// utcp binary [default: utcp on PATH]
    #[arg(long)]
    utcp: Option<PathBuf>,
    /// Only these servers, comma-separated: gmail, drive, docs, sheets, slides, calendar, chat, tasks, people
    #[arg(long, value_name = "LIST")]
    products: Option<String>,
    /// Leave out the write tools, and ask for read-only scopes
    #[arg(long)]
    read_only: bool,
    /// Add the scope only Google Workspace accounts can use (the organization directory, for
    /// google_people.search_directory_people)
    #[arg(long)]
    workspace: bool,
}

#[derive(Args)]
struct SearchTestArgs {
    /// Search the staged manuals too, as if they were promoted (utcp search --staged)
    #[arg(long)]
    staged: bool,
    /// Cases file [default: the cases built in, tests/search-checks.txt in the source]
    #[arg(long)]
    cases: Option<PathBuf>,
    /// A case passes when one of its tools is among the first N results (1 to 100)
    #[arg(long, value_name = "N", default_value_t = 3, value_parser = clap::value_parser!(u64).range(1..=100))]
    top: u64,
    /// utcp binary [default: utcp on PATH]
    #[arg(long)]
    utcp: Option<PathBuf>,
}

#[derive(Args)]
struct CheckArgs {
    /// Save what Google lists now to this file, in google-tools.json's format
    #[arg(long, value_name = "FILE")]
    write: Option<PathBuf>,
}

/// A failure reported as `google-manuals: <message>` with the given exit code.
struct Fail(i32, String);

impl From<GenerateError> for Fail {
    fn from(e: GenerateError) -> Fail {
        Fail(1, e.0)
    }
}

fn io_fail(path: &Path) -> impl Fn(std::io::Error) -> Fail + '_ {
    move |e| Fail(1, format!("{}: {e}", path.display()))
}

pub fn main() -> i32 {
    let cli = match Cli::try_parse_from(help_alias(std::env::args_os().collect())) {
        Ok(cli) => cli,
        Err(e) => reword(e).exit(),
    };
    let result = match cli.command {
        Cmd::Generate(a) => cmd_generate(a),
        Cmd::SearchTest(a) => cmd_search_test(a),
        Cmd::Check(a) => cmd_check(a),
        Cmd::Help { command } => help(command.as_deref()).exit(),
    };
    match result {
        Ok(code) => code,
        Err(Fail(code, msg)) => {
            eprintln!("google-manuals: {msg}");
            code
        }
    }
}

/// `google-manuals <command> help` means `google-manuals help <command>` (no command takes a positional argument).
pub(crate) fn help_alias(mut args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    if args.len() == 3 && args[2] == "help" {
        let known = Cli::command()
            .get_subcommands()
            .any(|c| args[1] == c.get_name());
        if known {
            args.swap(1, 2);
        }
    }
    args
}

/// The help of the whole program or of one command, as a clap "error" that prints it and exits with 0 (or, for an
/// unknown command, prints the error and exits with 2).
pub(crate) fn help(command: Option<&str>) -> clap::Error {
    let args = ["google-manuals"]
        .into_iter()
        .chain(command)
        .chain(["--help"]);
    match Cli::try_parse_from(args) {
        Err(e) => reword(e),
        Ok(_) => unreachable!("--help always stops parsing"),
    }
}

/// clap calls the commands "subcommands"; this tool calls them commands.
fn reword(e: clap::Error) -> clap::Error {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    if e.kind() != ErrorKind::InvalidSubcommand {
        return e;
    }
    let name = match e.get(ContextKind::InvalidSubcommand) {
        Some(ContextValue::String(name)) => name.clone(),
        _ => return e,
    };
    Cli::command().error(
        ErrorKind::InvalidSubcommand,
        format!("unknown command '{name}' (google-manuals help lists the commands)"),
    )
}

/// `shutil.which`: the first `name` (or `name.exe` on Windows) on PATH.
pub(crate) fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd")]
    } else {
        vec![name.to_string()]
    };
    std::env::split_paths(&path)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

fn find_utcp(given: Option<PathBuf>) -> Result<PathBuf, Fail> {
    let bin = given
        .or_else(|| which("utcp"))
        .ok_or_else(|| Fail(2, "no utcp binary (use --utcp)".into()))?;
    utcp::check_version(&bin).map_err(|e| Fail(2, e))?;
    Ok(bin)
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

pub fn default_out_dir() -> PathBuf {
    if cfg!(windows) {
        return env_dir("LOCALAPPDATA")
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
            .join("google-manuals")
            .join("manuals");
    }
    env_dir("XDG_DATA_HOME")
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
        .join("google-manuals")
}

pub fn write_json(path: &Path, value: &Value) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(value).expect("JSON values always serialize") + "\n";
    write_text(path, &text)
}

pub fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

fn cmd_generate(args: GenerateArgs) -> Result<i32, Fail> {
    let opts = Options {
        products: match &args.products {
            Some(list) => Options::parse_products(list).map_err(|e| Fail(2, e))?,
            None => Options::all().products,
        },
        read_only: args.read_only,
        workspace: args.workspace,
    };
    let utcp = find_utcp(args.utcp)?;
    let reviewed = Reviewed::built_in();
    let out = args.out.unwrap_or_else(default_out_dir);
    fs::create_dir_all(&out).map_err(io_fail(&out))?;
    let mut generated: Vec<(&crate::config::Product, Generated)> = Vec::new();
    for p in &opts.products {
        let scratch = out.join(format!(".import-{}.json", p.manual));
        let imported = utcp::import_mcp(&utcp, p.manual, &crate::tools::url(p), &scratch)
            .map_err(|e| Fail(1, format!("{}: {e}", p.manual)))?;
        let g = generate::manual(p, &imported, &reviewed, &opts)?;
        let path = out.join(format!("{}.utcp.json", p.manual));
        write_json(&path, &g.manual).map_err(io_fail(&path))?;
        generated.push((p, g));
    }
    let report = generate::report(&generated, &opts, &reviewed);
    let path = out.join("report.json");
    write_json(&path, &report).map_err(io_fail(&path))?;
    let oauth = out.join("oauth.toml.snippet");
    write_text(&oauth, &generate::oauth_snippet(&opts)).map_err(io_fail(&oauth))?;
    let approvals = out.join("approvals.toml.snippet");
    write_text(&approvals, &generate::approvals_snippet()).map_err(io_fail(&approvals))?;

    println!("Wrote {} manuals to {}:", generated.len(), out.display());
    let width = generated
        .iter()
        .map(|(p, _)| p.manual.len())
        .max()
        .unwrap_or(0);
    for (p, g) in &generated {
        let r = &g.report;
        let untested = r["untested"].as_array().map_or(0, Vec::len);
        let note = if untested > 0 {
            format!(", {untested} untested")
        } else {
            String::new()
        };
        println!(
            "  {:width$}  {:>3} tools{note}  {}",
            p.manual,
            r["tools"].to_string(),
            p.hint
        );
    }
    let new: Vec<String> = generated
        .iter()
        .flat_map(|(p, g)| {
            g.report["new_since_review"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(move |t| format!("{}.{t}", p.manual))
        })
        .collect();
    if !new.is_empty() {
        println!(
            "Google added tools since google-manuals was reviewed ({}); they are marked (untested): {}",
            reviewed.checked,
            new.join(", ")
        );
    }
    let staged = if args.stage {
        for (p, _) in &generated {
            let file = out.join(format!("{}.utcp.json", p.manual));
            utcp::stage(&utcp, p.manual, &file, p.hint)
                .map_err(|e| Fail(1, format!("utcp stage {} failed: {e}", p.manual)))?;
        }
        println!(
            "Staged the {} manuals in utcp. Agents do not see them until you promote them.",
            generated.len()
        );
        true
    } else {
        false
    };
    println!();
    let signed_in = utcp::profile_state(&utcp, TOKEN_VAR);
    println!("Next:");
    let mut steps = Vec::new();
    if !staged {
        steps.push("Stage the manuals in utcp: google-manuals generate --stage".to_string());
    }
    steps.extend(next_steps(signed_in, &oauth, &approvals));
    for (i, step) in steps.iter().enumerate() {
        println!("  {}. {step}", i + 1);
    }
    Ok(0)
}

/// The steps after staging: the sign-in (unless utcp is signed in), the approvals, then review and promote.
pub(crate) fn next_steps(signed_in: Option<bool>, oauth: &Path, approvals: &Path) -> Vec<String> {
    let mut steps = Vec::new();
    match signed_in {
        Some(true) => {}
        Some(false) => steps.push(format!(
            "Sign in (utcp has the profile {TOKEN_VAR}; if this google-manuals asks for other scopes than your\n     \
             profile, copy them from {}): utcp auth login {TOKEN_VAR}",
            oauth.display()
        )),
        None => {
            steps.push(format!(
                "Make a Google OAuth client for utcp (README, \"The sign-in\": a Desktop app client with \"Use this\n     \
                 client for an AI-powered agent\"), and store its secret as {SECRET_VAR} in utcp's .env or\n     \
                 secrets command"
            ));
            steps.push(format!(
                "Copy the profile from {} into utcp's oauth.toml, set client_id, then: utcp auth login {TOKEN_VAR}",
                oauth.display()
            ));
        }
    }
    steps.extend([
        format!(
            "Decide who answers Google's approval questions: {} (default without it: a desktop dialog)",
            approvals.display()
        ),
        "See what changes for your agents: utcp diff 'google_*'".to_string(),
        "Try a staged tool: utcp call --staged google_people.get_user_profile".to_string(),
        "Make them active for your agents: utcp promote 'google_*'".to_string(),
    ]);
    steps
}

fn cmd_search_test(args: SearchTestArgs) -> Result<i32, Fail> {
    let (text, source) = match &args.cases {
        Some(path) => (
            fs::read_to_string(path).map_err(io_fail(path))?,
            path.display().to_string(),
        ),
        None => (
            search_test::CASES.to_string(),
            "the built-in cases".to_string(),
        ),
    };
    let cases = search_test::parse_cases(&text).map_err(|e| Fail(2, format!("{source}: {e}")))?;
    let utcp = find_utcp(args.utcp)?;
    let top = usize::try_from(args.top).unwrap_or(usize::MAX);
    let mut run = |a: &[&str]| utcp::output(&utcp, a);
    let rows =
        search_test::run_cases(&cases, &mut run, args.staged, top).map_err(|e| Fail(1, e))?;
    let which = if args.staged {
        "the active and staged manuals"
    } else {
        "the active manuals"
    };
    println!("utcp search over {which}, {source}; a case passes in the top {top}:");
    for line in search_test::row_lines(&rows) {
        println!("{line}");
    }
    println!();
    let totals = Totals::of(&rows);
    for line in totals.lines(top) {
        println!("{line}");
    }
    Ok(if totals.failures > 0 { 1 } else { 0 })
}

fn cmd_check(args: CheckArgs) -> Result<i32, Fail> {
    let reviewed = Reviewed::built_in();
    let mut transport = ureq_transport();
    let result = check::run(&mut transport, &reviewed, &today());
    println!(
        "Google's servers compared with the tools reviewed on {}:",
        reviewed.checked
    );
    for line in &result.lines {
        println!("{line}");
    }
    if let Some(path) = &args.write {
        write_json(path, &result.live.to_json()).map_err(io_fail(path))?;
        println!("Wrote what Google lists now to {}.", path.display());
    }
    Ok(if result.failures > 0 { 1 } else { 0 })
}

/// Today's date in UTC, `YYYY-MM-DD`.
pub(crate) fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    date_of_day(i64::try_from(secs / 86_400).unwrap_or(0))
}

/// The civil date of a day counted from 1970-01-01 (Howard Hinnant's algorithm).
pub(crate) fn date_of_day(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
