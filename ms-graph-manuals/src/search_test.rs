//! `search-test`: verify `utcp search` finds the expected Microsoft Graph tools for natural agent queries.

use std::collections::BTreeSet;

pub const CASES: &str = include_str!("../tests/search-checks.txt");
pub const LIMIT: usize = 10;

const KNOWN_MISS: &str = "[known miss:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub line: usize,
    pub query: String,
    pub tools: Vec<String>,
    pub known_miss: Option<String>,
}

pub fn parse_cases(text: &str) -> Result<Vec<Case>, String> {
    let mut cases = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let body = raw.split('#').next().unwrap_or_default().trim();
        if body.is_empty() {
            continue;
        }
        let err = |why: &str| format!("line {line}: {why}: {}", raw.trim());
        let (rest, known_miss) = match body.find('[') {
            None => (body, None),
            Some(at) => {
                let reason = body[at..]
                    .strip_prefix(KNOWN_MISS)
                    .and_then(|m| m.strip_suffix(']'))
                    .map(str::trim)
                    .filter(|r| !r.is_empty() && !r.contains(['[', ']']))
                    .ok_or_else(|| err("a '[' must start a trailing [known miss: <reason>]"))?;
                (body[..at].trim_end(), Some(reason.to_string()))
            }
        };
        let (query, tools) = rest
            .split_once("->")
            .ok_or_else(|| err("expected <query> -> <tool> | <tool>"))?;
        let query = query.trim();
        if query.is_empty() {
            return Err(err("the query is empty"));
        }
        if tools.contains("->") {
            return Err(err("more than one ->"));
        }
        let tools: Vec<String> = tools.split('|').map(|t| t.trim().to_string()).collect();
        if let Some(bad) = tools.iter().find(|t| !is_tool_name(t)) {
            return Err(err(&format!(
                "'{bad}' is not a tool name (<manual>.<tool>)"
            )));
        }
        cases.push(Case {
            line,
            query: query.to_string(),
            tools,
            known_miss,
        });
    }
    if cases.is_empty() {
        return Err("no cases".into());
    }
    Ok(cases)
}

fn is_tool_name(name: &str) -> bool {
    match name.split_once('.') {
        Some((manual, tool)) => {
            !manual.is_empty()
                && !tool.is_empty()
                && !tool.contains('.')
                && !name.contains(char::is_whitespace)
        }
        None => false,
    }
}

pub fn manual_of(tool: &str) -> &str {
    tool.split_once('.').map_or(tool, |(manual, _)| manual)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail,
    Known,
    Skip,
}

impl Outcome {
    pub fn word(self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::Known => "KNOWN",
            Outcome::Skip => "SKIP",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row<'a> {
    pub case: &'a Case,
    pub rank: Option<usize>,
    pub tool: &'a str,
    pub outcome: Outcome,
    pub first: Option<String>,
}

pub fn evaluate<'a>(
    case: &'a Case,
    results: &[String],
    registered: &BTreeSet<String>,
    top: usize,
) -> Row<'a> {
    let wanted: Vec<&'a str> = case
        .tools
        .iter()
        .map(String::as_str)
        .filter(|t| registered.contains(manual_of(t)))
        .collect();
    let Some(&first_wanted) = wanted.first() else {
        return Row {
            case,
            rank: None,
            tool: &case.tools[0],
            outcome: Outcome::Skip,
            first: None,
        };
    };
    let best = wanted
        .iter()
        .filter_map(|t| results.iter().position(|r| r == t).map(|i| (i + 1, *t)))
        .min();
    let (rank, tool) = match best {
        Some((rank, tool)) => (Some(rank), tool),
        None => (None, first_wanted),
    };
    let outcome = match (rank, &case.known_miss) {
        (Some(r), _) if r <= top => Outcome::Pass,
        (_, Some(_)) => Outcome::Known,
        _ => Outcome::Fail,
    };
    let first = (outcome != Outcome::Pass)
        .then(|| results.first().cloned())
        .flatten();
    Row {
        case,
        rank,
        tool,
        outcome,
        first,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Totals {
    pub cases: usize,
    pub skipped: usize,
    pub top1: usize,
    pub top3: usize,
    pub top5: usize,
    pub failures: usize,
    pub known: usize,
}

impl Totals {
    pub fn of(rows: &[Row]) -> Totals {
        let mut t = Totals {
            cases: rows.len(),
            ..Totals::default()
        };
        for row in rows {
            match row.outcome {
                Outcome::Skip => t.skipped += 1,
                Outcome::Fail => t.failures += 1,
                Outcome::Known => t.known += 1,
                Outcome::Pass => {}
            }
            let within = |n| row.rank.is_some_and(|r| r <= n);
            t.top1 += usize::from(within(1));
            t.top3 += usize::from(within(3));
            t.top5 += usize::from(within(5));
        }
        t
    }
}
