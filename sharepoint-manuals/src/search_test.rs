//! `search-test` evaluation for `sharepoint-manuals`.

use std::collections::BTreeSet;

pub const CASES: &str = include_str!("../tests/search-checks.txt");
pub const LIMIT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub line: usize,
    pub query: String,
    pub tools: Vec<String>,
}

pub fn parse_cases(text: &str) -> Result<Vec<Case>, String> {
    let mut cases = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let body = raw.split('#').next().unwrap_or_default().trim();
        if body.is_empty() {
            continue;
        }
        let (query, tools) = body
            .split_once("->")
            .ok_or_else(|| format!("line {line}: expected <query> -> <tool>: {body}"))?;
        let query = query.trim().to_string();
        let tools: Vec<String> = tools.split('|').map(|t| t.trim().to_string()).collect();
        if query.is_empty() || tools.iter().any(|t| !t.contains('.')) {
            return Err(format!("line {line}: invalid case: {body}"));
        }
        cases.push(Case { line, query, tools });
    }
    if cases.is_empty() {
        return Err("no cases".into());
    }
    Ok(cases)
}

pub fn manual_of(tool: &str) -> &str {
    tool.split_once('.').map_or(tool, |(m, _)| m)
}

pub fn rank_of<'a>(
    case: &'a Case,
    results: &[String],
    registered: &BTreeSet<String>,
) -> Option<(usize, &'a str)> {
    case.tools
        .iter()
        .map(String::as_str)
        .filter(|t| registered.contains(manual_of(t)))
        .filter_map(|t| results.iter().position(|r| r == t).map(|i| (i + 1, t)))
        .min()
}
