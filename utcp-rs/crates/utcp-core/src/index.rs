use crate::arguments::RequiredArgument;
use crate::paths::{write_atomic, UtcpPaths};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;

/// Format tag at the start of `search_index.bin`. Bump it whenever the layout or the meaning of a field changes (`4`:
/// precomputed [`SearchWords`] replace the lowercased `search_blob`; `5`: `read_only`, `SearchWords::name_alt`, no
/// repeated words; `6`: [`IndexedTool::required`]; `7`: [`SearchWords::args`]; `8`: [`SearchWords::service`] and
/// [`SearchWords::rest`], prose words also whole): a file with another tag is treated as missing and rebuilt from
/// the registry instead of failing to decode or giving stale results.
pub const SEARCH_INDEX_MAGIC: [u8; 8] = *b"UTCPIDX8";

/// Compact pre-computed binary catalog stored in `search_index.bin` via `bincode`
/// so `utcp list`, `utcp search`, and `utcp schema` execute synchronously in microseconds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchIndex {
    pub magic: [u8; 8],
    pub built_at_unix_ms: u64,
    pub manuals: Vec<IndexedManual>,
    pub tools: Vec<IndexedTool>,
    /// How many tools have each word ([`count_words`]), sorted by word: the rare-word weights and the unknown
    /// words of a search, counted once when the index is built instead of on every query.
    pub word_counts: Vec<WordCount>,
}

/// One word of [`SearchIndex::word_counts`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WordCount {
    pub word: String,
    /// Tools with the word in any searchable field (an IDF document count).
    pub tools: u32,
    /// Some tool has it in its name or first sentence, where a longer query word may match its start.
    pub head: bool,
}

/// [`SearchIndex::word_counts`] of `tools`.
pub fn count_words<'a>(tools: impl IntoIterator<Item = &'a IndexedTool>) -> Vec<WordCount> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut counts: BTreeMap<&str, (u32, bool)> = BTreeMap::new();
    for t in tools {
        let w = &t.words;
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for word in [
            &w.name,
            &w.summary,
            &w.description,
            &w.manual,
            &w.meta,
            &w.args,
        ]
        .into_iter()
        .flat_map(|f| each(f))
        .chain(alt_forms(&w.name_alt).map(|(alt, _)| alt))
        {
            seen.insert(word);
        }
        for word in seen {
            counts.entry(word).or_default().0 += 1;
        }
        for word in each(&w.name).chain(each(&w.summary)) {
            counts.entry(word).or_default().1 = true;
        }
    }
    counts
        .into_iter()
        .map(|(word, (tools, head))| WordCount {
            word: word.to_string(),
            tools,
            head,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedManual {
    pub name: String,
    pub source_url: String,
    pub cached: bool,
    pub cached_file: Option<String>,
    pub sha256: String,
    pub fetched_at: String,
    pub protocols: Vec<String>,
    pub tool_count: usize,
    pub file_size_bytes: u64,
    pub required_env_vars: Vec<String>,
    /// Every env var name this manual can read (`catalog::manual_env_var_names`): the allow-list
    /// the CLI uses to send the daemon only the caller variables it may need.
    #[serde(default)]
    pub env_var_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedTool {
    /// Qualified name (`<manual>.<tool>`)
    pub qualified_name: String,
    pub manual_name: String,
    pub tool_name: String,
    pub protocol: String,
    pub description: String,
    pub tags: Vec<String>,
    /// Pre-serialized JSON string of the tool's `inputs` schema
    pub input_schema_json: String,
    /// Pre-serialized JSON string of the tool's `outputs` schema
    pub output_schema_json: String,
    /// The words [`rank`] scores, computed once when the index is built.
    pub words: SearchWords,
    /// The tool only reads: an HTTP `GET` or `HEAD`. Equal scores rank it before tools that change things.
    #[serde(default)]
    pub read_only: bool,
    /// The arguments `utcp call` refuses the tool without ([`crate::arguments::required_arguments`]), which
    /// `utcp search` shows after the name.
    #[serde(default)]
    pub required: Vec<RequiredArgument>,
    /// The summed rarity weights of the words of the tool name and of the first sentence ([`fill_cover_weights`]):
    /// the query-independent half of the coverage in [`score`], computed when the index is built.
    #[serde(default)]
    pub cover_weights: [f64; 2],
}

/// Fills every tool's [`IndexedTool::cover_weights`] from `counts` (the [`count_words`] of exactly these tools).
pub fn fill_cover_weights(tools: &mut [IndexedTool], counts: &[WordCount]) {
    let n = tools.len();
    for t in tools.iter_mut() {
        t.cover_weights = cover_weights(&t.words, n, counts);
    }
}

fn cover_weights(w: &SearchWords, n: usize, counts: &[WordCount]) -> [f64; 2] {
    let sum = |field: &str| each(field).map(|x| word_weight(n, counts, x)).sum();
    [sum(&w.name), sum(&w.summary)]
}

/// A tool's searchable words, as [`words`] splits them. Each field is one string of words separated by
/// single spaces, which keeps `search_index.bin` small and quick to load.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchWords {
    /// Words of the tool name, in order, each once.
    pub name: String,
    /// Words of the description's first sentence, in order, each once.
    pub summary: String,
    /// Every word of the description; sorted, no repeats.
    pub description: String,
    /// Words of the manual name; sorted, no repeats.
    pub manual: String,
    /// Words of the tool's tags and the manual's hint; sorted, no repeats.
    pub meta: String,
    /// The words that name the tool's service: the first word of the manual name (its family: `msgraph` of
    /// `msgraph_mail`) and the capitalised words of the manual's hint (`Outlook`, `OneDrive`, `Azure DevOps`).
    /// The hint's lowercase words (`messages, folders`) only describe it, and stay in `meta`. Sorted, no repeats.
    #[serde(default)]
    pub service: String,
    /// Other forms of the name's words that the tool's manual uses, as `other>name_word` (`repository>repo`);
    /// sorted. Filled by [`link_word_forms`].
    #[serde(default)]
    pub name_alt: String,
    /// Words of the input argument names (top level, and the fields of a `body` object); sorted, no repeats.
    #[serde(default)]
    pub args: String,
    /// Words of the description after its first sentence, in order, repeats kept: where [`score`] looks for
    /// runs of the query's words.
    #[serde(default)]
    pub rest: String,
}

/// The words of a tool's argument names for [`SearchWords::args`]: the top-level input properties and the
/// properties of a `body` object, split like every other field (`searchCriteria.reviewerId` gives `search`,
/// `criteria`, `reviewer`, `id`).
pub fn argument_words(inputs: &serde_json::Value) -> String {
    let mut out = Vec::new();
    let props = inputs
        .get("properties")
        .and_then(serde_json::Value::as_object);
    for (name, schema) in props.into_iter().flatten() {
        out.extend(words(name));
        if name == "body" {
            let body = schema
                .get("properties")
                .and_then(serde_json::Value::as_object);
            for inner in body.into_iter().flatten().map(|(k, _)| k) {
                out.extend(words(inner));
            }
        }
    }
    sorted_set(out)
}

impl SearchWords {
    pub fn new(manual: &str, tool: &str, description: &str, tags: &[String], hint: &str) -> Self {
        let meta = format!("{} {hint}", tags.join(" "));
        Self {
            name: distinct(words(tool)),
            summary: distinct(text_words(crate::text::first_sentence(description))),
            description: sorted_set(text_words(description)),
            manual: sorted_set(words(manual)),
            meta: sorted_set(text_words(&meta)),
            service: sorted_set(
                words(manual)
                    .into_iter()
                    .take(1)
                    .chain(
                        hint.split(|c: char| !c.is_alphanumeric())
                            .filter(|raw| raw.chars().any(char::is_uppercase))
                            .flat_map(text_words),
                    )
                    .collect(),
            ),
            name_alt: String::new(),
            args: String::new(),
            rest: words(
                description
                    .get(crate::text::first_sentence(description).len()..)
                    .unwrap_or(""),
            )
            .join(" "),
        }
    }
}

/// Links the short and long forms each manual itself uses for one word, and fills every tool's
/// [`SearchWords::name_alt`] with them.
///
/// A manual shows a pair when one of its tools has a word of 3+ letters in its name and a longer word starting
/// with it in its first sentence: `get_repo`, "Get a repository." pairs `repo` with `repository`, and `list_issue`,
/// "List issues." pairs `issue` with `issues`. Pairs work both ways and only inside the manual that shows them,
/// so one manual's wording never changes how another's tools rank. There are no word lists: the pairs come from
/// the manuals' own text, and the same manuals always give the same pairs.
pub fn link_word_forms(tools: &mut [IndexedTool]) {
    use std::collections::{BTreeMap, BTreeSet};
    let mut forms: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for t in tools.iter() {
        let w = &t.words;
        for short in each(&w.name).filter(|s| s.chars().count() >= 3) {
            for long in each(&w.summary) {
                if long.len() > short.len() && long.starts_with(short) && !has(&w.name, long) {
                    let manual = t.manual_name.clone();
                    forms
                        .entry((manual.clone(), short.to_string()))
                        .or_default()
                        .insert(long.to_string());
                    forms
                        .entry((manual, long.to_string()))
                        .or_default()
                        .insert(short.to_string());
                }
            }
        }
    }
    for t in tools.iter_mut() {
        let mut alt = BTreeSet::new();
        for word in each(&t.words.name) {
            if let Some(others) = forms.get(&(t.manual_name.clone(), word.to_string())) {
                for other in others.iter().filter(|o| !has(&t.words.name, o)) {
                    alt.insert(format!("{other}>{word}"));
                }
            }
        }
        t.words.name_alt = alt.into_iter().collect::<Vec<_>>().join(" ");
    }
}

/// The words of a [`SearchWords`] field.
fn each(field: &str) -> impl Iterator<Item = &str> {
    field.split(' ').filter(|w| !w.is_empty())
}

fn has(field: &str, word: &str) -> bool {
    each(field).any(|w| w == word)
}

/// [`has`] for a sorted field ([`SearchWords::description`], `manual`, `meta`, `args`): stops at the first word
/// that sorts after `word`.
fn has_sorted(field: &str, word: &str) -> bool {
    for w in each(field) {
        match w.cmp(word) {
            std::cmp::Ordering::Less => {}
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Greater => return false,
        }
    }
    false
}

/// The lowercased words of `text`: runs of letters and digits of any alphabet, split where a lowercase letter
/// or digit is followed by an uppercase letter (`getRepo`) and before the last capital of a run followed by a
/// lowercase letter (`HTTPServer`). Only how text is written decides; there are no word lists, so every
/// manual and language is searched the same way.
pub(crate) fn words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            continue;
        }
        if !word.is_empty() && c.is_uppercase() {
            let before = chars[i - 1];
            let lower_next = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if before.is_lowercase() || before.is_numeric() || (before.is_uppercase() && lower_next)
            {
                out.push(std::mem::take(&mut word));
            }
        }
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// [`words`] of prose (descriptions, tags, hints), plus the whole of each word that [`words`] split by its
/// capitals: "OneDrive" gives `one`, `drive` and `onedrive`, so a query typed in lowercase (`onedrive`,
/// `sharepoint`) finds the name as the product writes it. Tool names keep [`words`] alone.
fn text_words(text: &str) -> Vec<String> {
    let mut out = words(text);
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        if words(raw).len() > 1 {
            out.push(raw.to_lowercase());
        }
    }
    out
}

/// The `(other form, name word)` pairs of a [`SearchWords::name_alt`].
fn alt_forms(field: &str) -> impl Iterator<Item = (&str, &str)> {
    each(field).filter_map(|x| x.split_once('>'))
}

fn distinct(words: Vec<String>) -> String {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for w in words {
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out.join(" ")
}

fn sorted_set(mut words: Vec<String>) -> String {
    words.sort_unstable();
    words.dedup();
    words.join(" ")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSummary {
    pub name: String,
    pub manual: String,
    pub protocol: String,
    pub description: String,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inputs: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outputs: Option<serde_json::Value>,
    /// From a staged manual (`utcp search --staged`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub staged: bool,
    /// The arguments a call must pass (`utcp search` only; `None` from `list` and from daemons of 0.2.8
    /// and older, which do not send it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<RequiredArgument>>,
}

/// A search's matches plus the query words no tool has ([`SearchIndex::search_outcome`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchOutcome {
    pub tools: Vec<ToolSummary>,
    /// Query words that match no tool at all, not even as the start of a word: the results can only match the
    /// query's other words, so the catalog may not do what was asked. Empty for exact and `<manual>.<prefix>`
    /// queries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_words: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSchemaDetail {
    pub name: String,
    pub manual: String,
    pub protocol: String,
    pub description: String,
    pub tags: Vec<String>,
    pub inputs: serde_json::Value,
    pub outputs: serde_json::Value,
}

impl Default for SearchIndex {
    fn default() -> Self {
        Self {
            magic: SEARCH_INDEX_MAGIC,
            built_at_unix_ms: 0,
            manuals: Vec::new(),
            tools: Vec::new(),
            word_counts: Vec::new(),
        }
    }
}

impl SearchIndex {
    /// Read `search_index.bin` directly from disk / OS page cache via `bincode`.
    pub fn load_from_disk(paths: &UtcpPaths) -> Result<Option<Self>> {
        if !paths.search_index_file.exists() {
            return Ok(None);
        }
        let bytes = fs::read(&paths.search_index_file).with_context(|| {
            format!(
                "Failed to read search index {}",
                paths.search_index_file.display()
            )
        })?;
        // bincode writes the `[u8; 8]` magic as the first 8 raw bytes; check it before decoding so an
        // index from an older layout is rebuilt rather than reported as corrupt.
        if bytes.get(..SEARCH_INDEX_MAGIC.len()) != Some(&SEARCH_INDEX_MAGIC[..]) {
            return Ok(None);
        }
        let index: Self =
            bincode::deserialize(&bytes).context("Failed to decode search_index.bin")?;
        if index.magic != SEARCH_INDEX_MAGIC {
            return Ok(None);
        }
        Ok(Some(index))
    }

    /// Union of every registered manual's `env_var_names`.
    pub fn env_var_names(&self) -> std::collections::BTreeSet<String> {
        self.manuals
            .iter()
            .flat_map(|m| m.env_var_names.iter().cloned())
            .collect()
    }

    /// Atomically serialize and save `search_index.bin`.
    pub fn save_to_disk(&self, paths: &UtcpPaths) -> Result<()> {
        let bytes = bincode::serialize(self).context("Failed to encode search_index.bin")?;
        write_atomic(&paths.search_index_file, &bytes)
    }

    /// List tools with optional manual filter.
    pub fn list_tools(&self, manual_filter: Option<&str>) -> Vec<ToolSummary> {
        self.tools
            .iter()
            .filter(|t| {
                manual_filter
                    .map(|m| t.manual_name.eq_ignore_ascii_case(m))
                    .unwrap_or(true)
            })
            .map(|t| ToolSummary {
                name: t.qualified_name.clone(),
                manual: t.manual_name.clone(),
                protocol: t.protocol.clone(),
                description: t.description.clone(),
                tags: t.tags.clone(),
                inputs: None,
                outputs: None,
                staged: false,
                required: None,
            })
            .collect()
    }

    /// [`Self::search`] over the tools agents would have after promoting every staged manual: the
    /// `staged` index's tools (marked `staged`) and this index's tools of manuals not staged.
    pub fn search_with_staged(
        &self,
        staged: &SearchIndex,
        query: &str,
        limit: usize,
        include_schemas: bool,
    ) -> Vec<ToolSummary> {
        let staged_manuals: std::collections::HashSet<&str> = staged
            .tools
            .iter()
            .map(|t| t.manual_name.as_str())
            .collect();
        let tools: Vec<(&IndexedTool, bool)> = self
            .tools
            .iter()
            .filter(|t| !staged_manuals.contains(t.manual_name.as_str()))
            .map(|t| (t, false))
            .chain(staged.tools.iter().map(|t| (t, true)))
            .collect();
        let counts = count_words(tools.iter().map(|(t, _)| *t));
        rank(&tools, &counts, false, query, limit, include_schemas).tools
    }

    /// [`Self::search_with_staged`] with the query words no tool has.
    pub fn search_with_staged_outcome(
        &self,
        staged: &SearchIndex,
        query: &str,
        limit: usize,
        include_schemas: bool,
    ) -> SearchOutcome {
        let staged_manuals: std::collections::HashSet<&str> = staged
            .tools
            .iter()
            .map(|t| t.manual_name.as_str())
            .collect();
        let tools: Vec<(&IndexedTool, bool)> = self
            .tools
            .iter()
            .filter(|t| !staged_manuals.contains(t.manual_name.as_str()))
            .map(|t| (t, false))
            .chain(staged.tools.iter().map(|t| (t, true)))
            .collect();
        let counts = count_words(tools.iter().map(|(t, _)| *t));
        rank(&tools, &counts, false, query, limit, include_schemas)
    }

    /// Ranked keyword/tag search returning compact 1-line summaries by default,
    /// or full JSON schemas when `include_schemas == true`.
    pub fn search(&self, query: &str, limit: usize, include_schemas: bool) -> Vec<ToolSummary> {
        self.search_outcome(query, limit, include_schemas).tools
    }

    /// [`Self::search`] with the query words no tool has.
    pub fn search_outcome(
        &self,
        query: &str,
        limit: usize,
        include_schemas: bool,
    ) -> SearchOutcome {
        let tools: Vec<(&IndexedTool, bool)> = self.tools.iter().map(|t| (t, false)).collect();
        if self.word_counts.is_empty() && !self.tools.is_empty() {
            let counts = count_words(&self.tools);
            return rank(&tools, &counts, false, query, limit, include_schemas);
        }
        rank(
            &tools,
            &self.word_counts,
            true,
            query,
            limit,
            include_schemas,
        )
    }

    /// Retrieve exact JSON input/output schema for a single tool (`<manual>.<tool>` or unambiguous `<tool>`).
    pub fn get_schema(&self, target: &str) -> Option<ToolSchemaDetail> {
        let found = self
            .tools
            .iter()
            .find(|t| t.qualified_name.eq_ignore_ascii_case(target))
            .or_else(|| {
                let mut matches = self
                    .tools
                    .iter()
                    .filter(|t| t.tool_name.eq_ignore_ascii_case(target));
                let first = matches.next()?;
                if matches.next().is_none() {
                    Some(first)
                } else {
                    None
                }
            })?;

        let inputs = serde_json::from_str(&found.input_schema_json)
            .unwrap_or_else(|_| serde_json::json!({"type": "object"}));
        let outputs = serde_json::from_str(&found.output_schema_json)
            .unwrap_or_else(|_| serde_json::json!({"type": "object"}));

        Some(ToolSchemaDetail {
            name: found.qualified_name.clone(),
            manual: found.manual_name.clone(),
            protocol: found.protocol.clone(),
            description: found.description.clone(),
            tags: found.tags.clone(),
            inputs,
            outputs,
        })
    }

    fn to_summary(t: &IndexedTool, staged: bool, include_schemas: bool) -> ToolSummary {
        let (inputs, outputs) = if include_schemas {
            (
                serde_json::from_str(&t.input_schema_json).ok(),
                serde_json::from_str(&t.output_schema_json).ok(),
            )
        } else {
            (None, None)
        };
        ToolSummary {
            name: t.qualified_name.clone(),
            manual: t.manual_name.clone(),
            protocol: t.protocol.clone(),
            description: t.description.clone(),
            tags: t.tags.clone(),
            inputs,
            outputs,
            staged,
            required: Some(t.required.clone()),
        }
    }
}

/// Score `tools` (each with whether it is staged) against `query`; see [`SearchIndex::search`].
/// `counted`: `counts` are the index's own, so each tool's [`IndexedTool::cover_weights`] hold; otherwise (a
/// staged search, an index built without counts) they are computed here.
fn rank(
    tools: &[(&IndexedTool, bool)],
    counts: &[WordCount],
    counted: bool,
    query: &str,
    limit: usize,
    include_schemas: bool,
) -> SearchOutcome {
    let outcome = |tools: Vec<ToolSummary>| SearchOutcome {
        tools,
        unknown_words: Vec::new(),
    };
    let q_trim = query.trim().to_ascii_lowercase();
    if q_trim.is_empty() {
        return outcome(
            tools
                .iter()
                .take(limit)
                .map(|&(t, staged)| SearchIndex::to_summary(t, staged, include_schemas))
                .collect(),
        );
    }

    // If the query is a single qualified `<manual>.<tool_prefix>` token (no whitespace),
    // scope strictly to `<manual>` so short tool words like `id` never match unrelated manuals!
    if !q_trim.chars().any(char::is_whitespace) {
        if let Some((manual_part, tool_part)) = q_trim.split_once('.') {
            if !manual_part.is_empty() {
                let mut scoped: Vec<(i64, &IndexedTool, bool)> = tools
                    .iter()
                    .filter(|(t, _)| t.manual_name.eq_ignore_ascii_case(manual_part))
                    .filter_map(|&(tool, staged)| {
                        let tname = tool.tool_name.to_ascii_lowercase();
                        if tool_part.is_empty() {
                            return Some((100, tool, staged));
                        }
                        if tname == tool_part {
                            Some((1000, tool, staged))
                        } else if tname.starts_with(tool_part) {
                            Some((500, tool, staged))
                        } else if tname.contains(tool_part) {
                            Some((250, tool, staged))
                        } else {
                            None
                        }
                    })
                    .collect();

                scoped.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| tie_break(a.1, b.1)));
                return outcome(
                    scoped
                        .into_iter()
                        .take(limit)
                        .map(|(_, t, staged)| SearchIndex::to_summary(t, staged, include_schemas))
                        .collect(),
                );
            }
        }
    }

    // Split the query as typed, before lowercasing, so `getRepo` is two words like the tool names.
    let mut terms: Vec<String> = Vec::new();
    for w in words(query) {
        if !terms.contains(&w) {
            terms.push(w);
        }
    }
    if terms.is_empty() {
        return outcome(Vec::new());
    }

    let weights = term_weights(tools.len(), counts, &terms);
    let n = tools.len();
    let weight = |word: &str| word_weight(n, counts, word);
    let cover = |tool: &IndexedTool| {
        if counted {
            tool.cover_weights
        } else {
            cover_weights(&tool.words, n, counts)
        }
    };
    let nears: Vec<Vec<&str>> = terms.iter().map(|t| near_words(counts, t)).collect();
    // Each tool's score, and the most its phrase bonus can add (see below).
    let scored: Vec<(f64, f64, &IndexedTool, bool)> = tools
        .iter()
        .filter_map(|&(tool, staged)| {
            score(tool, &q_trim, &terms, &weights, &nears, &weight, &cover)
                .map(|(s, most)| (s, most, tool, staged))
        })
        .collect();

    // A query that names a service (`gmail`, `outlook`, `azure devops`) ranks the tools that mention it first:
    // each tool keeps the share of its score that the service words it mentions (as a service, or in its name,
    // first sentence, tags or hint) earn, against the best tool's: half its score, plus half in proportion. A
    // query word names a service when some manuals have it as a service word and at least half the tools that
    // have the word at all are theirs: `gmail` and `outlook` do, `pages` (GitHub Pages, but also SharePoint,
    // OneNote and wiki pages) and `calendar` do not.
    let service_terms: Vec<(&str, f64)> = terms
        .iter()
        .zip(&weights)
        .filter(|(t, _)| {
            let own = tools
                .iter()
                .filter(|(tool, _)| has_sorted(&tool.words.service, t))
                .count();
            let all = counts
                .binary_search_by(|c| c.word.as_str().cmp(t.as_str()))
                .map_or(0, |i| counts[i].tools as usize);
            own > 0 && 2 * own >= all
        })
        .map(|(t, w)| (t.as_str(), *w))
        .collect();
    let named = |tool: &IndexedTool| -> f64 {
        let w = &tool.words;
        service_terms
            .iter()
            .filter(|(t, _)| {
                has_sorted(&w.service, t)
                    || has(&w.name, t)
                    || has(&w.summary, t)
                    || has_sorted(&w.meta, t)
            })
            .map(|(_, wt)| wt)
            .sum()
    };
    let best = scored.iter().map(|s| named(s.2)).fold(0.0, f64::max);
    let factor = |tool: &IndexedTool| {
        if best > 0.0 {
            0.5 + 0.5 * named(tool) / best
        } else {
            1.0
        }
    };
    // The phrase bonus only adds, and at most what the query words a tool matched could give, so a tool that could
    // not reach the `limit`-th score with it is not looked at: the same order, without reading every description
    // on every search.
    let mut ranked: Vec<(f64, f64, f64, &IndexedTool, bool)> = scored
        .into_iter()
        .map(|(s, most, tool, staged)| {
            let f = if s < 1e9 { factor(tool) } else { 1.0 };
            (s, most, f, tool, staged)
        })
        .collect();
    let mut low: Vec<f64> = ranked.iter().map(|r| r.0 * r.2).collect();
    let floor = if low.len() > limit && limit > 0 {
        let (_, nth, _) = low.select_nth_unstable_by(limit - 1, |a, b| b.total_cmp(a));
        *nth
    } else {
        f64::NEG_INFINITY
    };
    for r in &mut ranked {
        if r.0 < 1e9 && r.1 > 0.0 && (r.0 + r.1) * r.2 >= floor {
            r.0 += phrase_bonus(r.3, &terms, &weight);
        }
    }
    let mut scored: Vec<(f64, &IndexedTool, bool)> = ranked
        .into_iter()
        .map(|(s, _, f, tool, staged)| (s * f, tool, staged))
        .collect();

    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| tie_break(a.1, b.1)));

    let exact = scored.first().is_some_and(|s| s.0 >= 1e9);
    SearchOutcome {
        tools: scored
            .into_iter()
            .take(limit)
            .map(|(_, t, staged)| SearchIndex::to_summary(t, staged, include_schemas))
            .collect(),
        unknown_words: if exact {
            Vec::new()
        } else {
            unknown_words(counts, &terms)
        },
    }
}

/// The `terms` no tool matches in any way [`score`] counts: no tool has the word, and (for words of 4+
/// characters) no name or first-sentence word starts with it.
fn unknown_words(counts: &[WordCount], terms: &[String]) -> Vec<String> {
    terms
        .iter()
        .filter(|term| {
            let at = counts.partition_point(|c| c.word.as_str() < term.as_str());
            let rest = &counts[at..];
            let known = rest.first().is_some_and(|c| &c.word == *term)
                || term.chars().count() >= 4
                    && rest
                        .iter()
                        .take_while(|c| c.word.starts_with(term.as_str()))
                        .any(|c| c.head);
            !known
        })
        .cloned()
        .collect()
}

/// [`scan_field`] for a sorted field: stops after the words that sort at or after `term` and start with it (its
/// longer near forms), since every later word is neither.
fn scan_sorted<'a>(field: &'a str, term: &str, near: &[&str]) -> (bool, Option<&'a str>) {
    let mut found = None;
    for x in each(field) {
        if x == term {
            return (true, None);
        }
        if x > term && !x.starts_with(term) {
            break;
        }
        if found.is_none() && !near.is_empty() && near.contains(&x) {
            found = Some(x);
        }
    }
    (false, found)
}

/// One pass over a field's words: whether it has `term` itself, else its first word among `near` (the
/// [`near_words`] of `term`).
fn scan_field<'a>(field: &'a str, term: &str, near: &[&str]) -> (bool, Option<&'a str>) {
    let mut found = None;
    for x in each(field) {
        if x == term {
            return (true, None);
        }
        if found.is_none() && !near.is_empty() && near.contains(&x) {
            found = Some(x);
        }
    }
    (false, found)
}

/// The words of `counts` (every word of the searched tools) that are a [`near_form`] of `term`, looked up once
/// per search: longer words that start with it, and `term` without its last one or two characters.
fn near_words<'a>(counts: &'a [WordCount], term: &str) -> Vec<&'a str> {
    let at = counts.partition_point(|c| c.word.as_str() < term);
    let mut out: Vec<&str> = counts[at..]
        .iter()
        .take_while(|c| c.word.starts_with(term))
        .map(|c| c.word.as_str())
        .filter(|w| near_form(term, w))
        .collect();
    let mut cut = term;
    for _ in 0..2 {
        let Some((i, _)) = cut.char_indices().last() else {
            break;
        };
        cut = &cut[..i];
        if let Ok(i) = counts.binary_search_by(|c| c.word.as_str().cmp(cut)) {
            if near_form(term, &counts[i].word) {
                out.push(counts[i].word.as_str());
            }
        }
    }
    out
}

/// `term` and `word` differ only at the end of the longer, by one character when the shorter has 4 characters and
/// by up to two when it has 5 or more (`emails` and `email`, `files` and `file`, `branches` and `branch`): a near
/// form that scores a little below the word itself. `repo` and `report` stay different words.
fn near_form(term: &str, word: &str) -> bool {
    // Byte checks first (most pairs fail them), characters only for the few that pass.
    let (short, long) = if term.len() < word.len() {
        (term, word)
    } else {
        (word, term)
    };
    let gap = long.len() - short.len();
    if gap == 0 || gap > 8 || short.len() < 4 || !long.as_bytes().starts_with(short.as_bytes()) {
        return false;
    }
    let extra = long[short.len()..].chars().count();
    let size = short.chars().count();
    size >= 4 && (extra == 1 || (extra == 2 && size >= 5))
}

/// Order of tools with equal scores: tools that only read first, then the shorter qualified name, then the name.
fn tie_break(a: &IndexedTool, b: &IndexedTool) -> std::cmp::Ordering {
    b.read_only
        .cmp(&a.read_only)
        .then_with(|| a.qualified_name.len().cmp(&b.qualified_name.len()))
        .then_with(|| a.qualified_name.cmp(&b.qualified_name))
}

/// How much each query word counts: its inverse document frequency among the `n` tools being searched,
/// `ln(1 + N/df) / ln(1 + N)` (df of them with the word anywhere, from [`count_words`]; 1 for a word in one tool,
/// near 0 for a word in every tool). Rare words decide the ranking and common ones ("a", "in", "list",
/// "project") weigh little, without a word list: the counts come from the manuals themselves, so they hold for
/// any language and catalog. A staged search counts the staged manuals.
fn term_weights(n: usize, counts: &[WordCount], terms: &[String]) -> Vec<f64> {
    terms
        .iter()
        .map(|term| word_weight(n, counts, term))
        .collect()
}

/// One word's weight for [`term_weights`] and the coverage in [`score`].
fn word_weight(n: usize, counts: &[WordCount], word: &str) -> f64 {
    let n = n.max(1) as f64;
    let df = counts
        .binary_search_by(|c| c.word.as_str().cmp(word))
        .map_or(0, |i| counts[i].tools)
        .max(1) as f64;
    (1.0 + n / df).ln() / (1.0 + n).ln()
}

/// How well `tool` answers a query (`None`: no query word matched). `query` is the trimmed, lowercased query,
/// `terms` its [`words`] (no repeats).
///
/// An exact tool or qualified name wins outright. Otherwise each term scores where it matches best: a word of
/// the manual name 8 (10 when the tool name has it too), of the tool name 10, another form of a tool-name word
/// that the manual uses 9 ([`link_word_forms`]: `repository` for `get_repo`), a near form of a tool-name word 8
/// ([`near_form`]: `emails` for `email`, `file` for `files`), of the first sentence 6 (a near form 5), of the tags
/// or hint 3 (a near form 2.5), of the rest of the description 1, the start of a name or first-sentence word
/// (terms of 4+ characters) 2, so `invoice` finds `invoices`, or an argument name 1 (`reviewer` finds the tool
/// with a `searchCriteria.reviewerId` filter). A near form weighs as the word it matched, never more than the
/// term. Words otherwise match whole: `id` never matches `validate`, `port` never matches `report`. Each term's
/// points are multiplied by its weight ([`term_weights`]: rare words count more).
/// The total is scaled by the share of terms that matched, then precision is added: up to 6 for how much of the
/// tool name the query covers and up to 4 for the first sentence (each word once, weighed by its rarity, so a
/// tool loses little for common words the query leaves out; another form counts), and 8 more when the query's
/// words are exactly the first sentence's words (order and repeats ignored), so `get a repository`
/// finds the tool whose first sentence is "Get a repository." before tools that merely have `repository` in
/// their names. [`rank`] then adds [`phrase_bonus`] and weighs by the services the query names. Callers break
/// ties by the shorter qualified name.
fn score(
    tool: &IndexedTool,
    query: &str,
    terms: &[String],
    weights: &[f64],
    nears: &[Vec<&str>],
    weight: &dyn Fn(&str) -> f64,
    cover: &dyn Fn(&IndexedTool) -> [f64; 2],
) -> Option<(f64, f64)> {
    if tool.qualified_name.eq_ignore_ascii_case(query) || tool.tool_name.eq_ignore_ascii_case(query)
    {
        return Some((1e9, 0.0));
    }
    let weight_of = weight;
    let w = &tool.words;
    let mut total = 0.0;
    let mut matched = 0usize;
    // The summed weights of the terms this tool has anywhere: a phrase can only be made of them.
    let mut matched_weight = 0.0;
    for ((term, weight), near) in terms.iter().zip(weights).zip(nears) {
        let term = term.as_str();
        // A near form weighs as the word it matched: `projects` is rarer than `project`, but a tool with
        // `project` should not gain from that. One pass per field finds the word itself or a near form.
        let scan = |field| scan_field(field, term, near);
        let near_of = |x: Option<&str>, points: f64| x.map(|x| (points, weight_of(x).min(*weight)));
        let found = if has_sorted(&w.manual, term) {
            Some((if has(&w.name, term) { 10.0 } else { 8.0 }, *weight))
        } else {
            let (in_name, name_near) = scan(&w.name);
            if in_name {
                Some((10.0, *weight))
            } else if alt_forms(&w.name_alt).any(|(alt, _)| alt == term) {
                Some((9.0, *weight))
            } else if name_near.is_some() {
                near_of(name_near, 8.0)
            } else {
                let (in_summary, summary_near) = scan(&w.summary);
                if in_summary {
                    Some((6.0, *weight))
                } else if summary_near.is_some() {
                    near_of(summary_near, 5.0)
                } else {
                    let (in_meta, meta_near) = scan_sorted(&w.meta, term, near);
                    if in_meta {
                        Some((3.0, *weight))
                    } else if meta_near.is_some() {
                        near_of(meta_near, 2.5)
                    } else if has_sorted(&w.description, term) {
                        Some((1.0, *weight))
                    } else if term.chars().count() >= 4
                        && each(&w.name)
                            .chain(each(&w.summary))
                            .any(|x| x.starts_with(term))
                    {
                        Some((2.0, *weight))
                    } else if has_sorted(&w.args, term) {
                        Some((1.0, *weight))
                    } else {
                        None
                    }
                }
            }
        };
        let term_weight = *weight;
        let Some((points, weight)) = found else {
            continue;
        };
        total += points * weight;
        matched += 1;
        matched_weight += term_weight;
    }
    if matched == 0 {
        return None;
    }
    total *= matched as f64 / terms.len() as f64;
    let asked_for = |x: &str| {
        terms.iter().any(|t| t == x)
            || alt_forms(&w.name_alt).any(|(alt, word)| word == x && terms.iter().any(|t| t == alt))
    };
    // The share of a field's words the query asks for, each word weighed by its rarity, so a tool loses
    // little for common words the query leaves out ("for", "repo") and much for rare ones ("events").
    let coverage = |field: &str, all: f64| {
        let asked: f64 = each(field).filter(|x| asked_for(x)).map(weight).sum();
        if all == 0.0 {
            0.0
        } else {
            asked / all
        }
    };
    let [name_all, summary_all] = cover(tool);
    total += 6.0 * coverage(&w.name, name_all) + 4.0 * coverage(&w.summary, summary_all);
    let summary_is_query = !w.summary.is_empty()
        && each(&w.summary).all(|x| terms.iter().any(|t| t == x))
        && terms.iter().all(|t| has(&w.summary, t));
    if summary_is_query {
        total += 8.0;
    }
    // The most [`phrase_bonus`] can add for this tool.
    let most_phrase = if matched >= 2 {
        2.0 * matched_weight
    } else {
        0.0
    };
    Some((total, most_phrase))
}

/// Points for a run of 2+ query words, in the query's order, after the description's first sentence: the plain
/// sentence a manual adds with the words people use ("who am I, the current user, me") then counts for more than
/// its single words. Runs in the first sentence are left out: "pull requests" or "calendar events" are in many.
/// 2 points per weighed word of the longest-weighing run, so never more than twice the summed weights of the query
/// words the tool has.
fn phrase_bonus(tool: &IndexedTool, terms: &[String], weight: &dyn Fn(&str) -> f64) -> f64 {
    let w = &tool.words;
    if terms.len() < 2 || w.rest.is_empty() {
        return 0.0;
    }
    let text: Vec<&str> = each(&w.rest).collect();
    let mut best = 0.0f64;
    for start in 0..terms.len() - 1 {
        for i in 0..text.len() {
            let mut run = 0usize;
            while start + run < terms.len()
                && i + run < text.len()
                && text[i + run] == terms[start + run]
            {
                run += 1;
            }
            if run >= 2 {
                let wsum: f64 = terms[start..start + run].iter().map(|t| weight(t)).sum();
                best = best.max(wsum);
            }
        }
    }
    2.0 * best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tool(manual: &str, name: &str, desc: &str) -> IndexedTool {
        IndexedTool {
            qualified_name: format!("{}.{}", manual, name),
            manual_name: manual.to_string(),
            tool_name: name.to_string(),
            protocol: "http".to_string(),
            description: desc.to_string(),
            tags: vec![],
            input_schema_json: r#"{"type":"object"}"#.to_string(),
            output_schema_json: r#"{"type":"object"}"#.to_string(),
            words: SearchWords::new(manual, name, desc, &[], ""),
            read_only: false,
            required: Vec::new(),
            cover_weights: [0.0; 2],
        }
    }

    fn index_of(mut tools: Vec<IndexedTool>) -> SearchIndex {
        link_word_forms(&mut tools);
        let word_counts = count_words(&tools);
        fill_cover_weights(&mut tools, &word_counts);
        SearchIndex {
            word_counts,
            tools,
            ..SearchIndex::default()
        }
    }

    /// `search --staged` answers "what will agents find after promote": a staged manual replaces its
    /// active version, other active manuals stay, and staged results are marked.
    #[test]
    fn search_with_staged_replaces_the_active_version_and_marks_staged_tools() {
        let active = index_of(vec![
            sample_tool("gh", "list_issues", "List issues (old text)"),
            sample_tool("other", "issues_report", "Report on issues"),
        ]);
        let staged = index_of(vec![
            sample_tool("gh", "list_issues", "List issues for a repository"),
            sample_tool("gh", "get_issue", "Get one issue"),
        ]);
        let hits = active.search_with_staged(&staged, "issue", 10, false);
        let names: Vec<(&str, bool, &str)> = hits
            .iter()
            .map(|t| (t.name.as_str(), t.staged, t.description.as_str()))
            .collect();
        assert!(names.contains(&("gh.list_issues", true, "List issues for a repository")));
        assert!(names.contains(&("gh.get_issue", true, "Get one issue")));
        assert!(names.contains(&("other.issues_report", false, "Report on issues")));
        assert_eq!(
            hits.len(),
            3,
            "the active gh.list_issues is replaced: {names:?}"
        );
        let json = serde_json::to_value(&hits).unwrap();
        assert!(json
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t.get("staged").is_none()));
        assert!(active.search("issues", 10, false).iter().all(|t| !t.staged));
    }

    #[test]
    fn qualified_search_and_short_tokens_do_not_false_match_substrings() {
        let idx = SearchIndex {
            magic: SEARCH_INDEX_MAGIC,
            built_at_unix_ms: 0,
            manuals: vec![],
            tools: vec![
                sample_tool("context7", "resolve-library-id", "Resolve library ID"),
                sample_tool("context7", "query-docs", "Query documentation"),
                sample_tool("d2", "validate", "Validate diagram source"),
                sample_tool("d2", "themes", "List available theme IDs"),
            ],
            word_counts: vec![],
        };

        // Exact qualified query ONLY matches context7.resolve-library-id (never d2.validate!)
        let exact = idx.search("context7.resolve-library-id", 10, false);
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].name, "context7.resolve-library-id");

        // Manual prefix `context7.` returns all context7 tools in order
        let manual_scoped = idx.search("context7.", 10, false);
        assert_eq!(manual_scoped.len(), 2);

        // Short 2-char token `id` matches whole word `ID` in context7, NOT substring `val[id]ate` or `IDs`!
        let short_token = idx.search("id", 10, false);
        assert_eq!(short_token.len(), 1);
        assert_eq!(short_token[0].name, "context7.resolve-library-id");
    }

    fn tagged_tool(manual: &str, name: &str, desc: &str, tags: &[&str], hint: &str) -> IndexedTool {
        let tags: Vec<String> = tags.iter().map(|t| t.to_string()).collect();
        IndexedTool {
            words: SearchWords::new(manual, name, desc, &tags, hint),
            tags,
            ..sample_tool(manual, name, desc)
        }
    }

    fn names(idx: &SearchIndex, query: &str) -> Vec<String> {
        idx.search(query, 50, false)
            .into_iter()
            .map(|t| t.name)
            .collect()
    }

    /// A word most tools share ("get", "in", "project") weighs little and a rare one ("teams") much, so for
    /// `get teams in project` the one tool about teams ranks above every tool that matches only the common words,
    /// although those match more of the query. The weights come from the catalog searched, not from a word list.
    #[test]
    fn rare_query_words_count_more_than_common_ones() {
        let mut tools = vec![sample_tool("org", "get_teams", "Get a list of teams.")];
        for (i, thing) in [
            "builds",
            "boards",
            "feeds",
            "wikis",
            "queries",
            "pipelines",
            "repos",
        ]
        .iter()
        .enumerate()
        {
            tools.push(sample_tool(
                "org",
                &format!("get_project_{thing}"),
                &format!("Get the {thing} in a project (number {i})."),
            ));
        }
        let idx = index_of(tools);
        assert_eq!(names(&idx, "get teams in project")[0], "org.get_teams");
    }

    /// The word counts and coverage weights stored in the index rank exactly like counting on the fly (as a
    /// staged search does), and the unknown words are the same.
    #[test]
    fn stored_word_counts_rank_like_counting_on_the_fly() {
        let stored = index_of(vec![
            sample_tool("gh", "list_issues_for_repo", "List repository issues."),
            sample_tool("gh", "list_issue_events", "List issue events."),
            sample_tool("gh", "get_repo", "Get a repository."),
            sample_tool("ado", "get_teams", "Get a list of teams."),
            sample_tool(
                "ado",
                "get_project_teams_by_category",
                "Get teams in a project by category.",
            ),
        ]);
        let mut counted_here = stored.clone();
        counted_here.word_counts.clear();
        for t in &mut counted_here.tools {
            t.cover_weights = [0.0; 2];
        }
        for query in [
            "list issues",
            "get a repository",
            "teams in a project",
            "repo events slack",
        ] {
            let a = stored.search_outcome(query, 10, false);
            let b = counted_here.search_outcome(query, 10, false);
            let names =
                |o: &SearchOutcome| o.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
            assert_eq!(names(&a), names(&b), "{query}");
            assert_eq!(a.unknown_words, b.unknown_words, "{query}");
        }
        assert_eq!(
            stored
                .search_outcome("repo events slack", 10, false)
                .unknown_words,
            ["slack"]
        );
        let empty = SearchIndex::default();
        assert_eq!(
            empty.search_outcome("anything", 10, false).unknown_words,
            ["anything"]
        );
    }

    /// Argument names are searched (1 point, like the description): `pull requests by reviewer` finds the list
    /// with a `searchCriteria.reviewerId` filter first, and `creator` finds a `body` field.
    #[test]
    fn argument_names_are_searched() {
        let mut filtered = sample_tool("git", "get_pull_requests", "Get pull requests.");
        filtered.words.args = argument_words(&serde_json::json!({"properties": {
            "project": {}, "searchCriteria.reviewerId": {}, "body": {"properties": {"creatorId": {}}}}}));
        assert_eq!(
            filtered.words.args,
            "body creator criteria id project reviewer search"
        );
        let idx = index_of(vec![
            filtered,
            sample_tool("git", "get_pull_request", "Get one pull request."),
            sample_tool("git", "add_reviewer", "Add a reviewer to a pull request."),
        ]);
        let hits = names(&idx, "pull requests by reviewer");
        assert_eq!(hits[0], "git.get_pull_requests", "{hits:?}");
        assert_eq!(names(&idx, "creator"), ["git.get_pull_requests"]);
    }

    /// Words match whole: `port` never matches `report`, `get` never matches `target`. A term of 4+ letters
    /// may also match the start of a word, below a whole-word match: `repo` finds `report` after `get_repo`.
    #[test]
    fn search_matches_whole_words_not_substrings() {
        let idx = index_of(vec![
            sample_tool("store", "get_repo", "Get a repository."),
            sample_tool("store", "create_report", "Create a report about a target."),
        ]);
        assert_eq!(names(&idx, "report"), ["store.create_report"]);
        assert!(names(&idx, "port").is_empty());
        assert_eq!(
            names(&idx, "repo"),
            ["store.get_repo", "store.create_report"]
        );
        assert_eq!(names(&idx, "target"), ["store.create_report"]);
        assert_eq!(names(&idx, "get"), ["store.get_repo"]);
        assert!(names(&idx, "zzz nothing").is_empty());
    }

    /// Sorted fields are scanned only up to where the word would be, and still find it and its near forms on
    /// either side (`email` before `emails`, `files` after `file`).
    #[test]
    fn sorted_fields_stop_early_and_miss_nothing() {
        let field = sorted_set(
            ["zeta", "email", "alpha", "files", "inbox", "filesystem"]
                .map(String::from)
                .to_vec(),
        );
        assert!(has_sorted(&field, "alpha"));
        assert!(has_sorted(&field, "zeta"));
        assert!(!has_sorted(&field, "beta"));
        assert!(!has_sorted(&field, "zz"));
        assert_eq!(
            scan_sorted(&field, "emails", &["email"]),
            (false, Some("email"))
        );
        assert_eq!(
            scan_sorted(&field, "file", &["files"]),
            (false, Some("files"))
        );
        assert_eq!(scan_sorted(&field, "inbox", &[]), (true, None));
        assert_eq!(scan_sorted(&field, "mail", &["mails"]), (false, None));
    }

    /// A query word and a tool word that differ only at the end, by one letter (two for words of 5+ letters),
    /// match a little below the word itself, both ways: `emails` finds `email`, `file` finds `files`, `branches`
    /// finds `branch`. `report` never finds `repo`, and the word itself still ranks first.
    #[test]
    fn near_forms_match_both_ways_below_the_word_itself() {
        assert!(near_form("emails", "email"));
        assert!(near_form("file", "files"));
        assert!(near_form("branches", "branch"));
        assert!(!near_form("report", "repo"));
        assert!(!near_form("ids", "id"));
        assert!(!near_form("email", "email"));
        let idx = index_of(vec![
            sample_tool("mail", "list_email", "List email in the inbox."),
            sample_tool("other", "list_users", "List users."),
        ]);
        assert_eq!(names(&idx, "emails"), ["mail.list_email"]);
        let idx = index_of(vec![
            sample_tool("a", "list_files", "List files."),
            sample_tool("b", "get_file", "Get a file."),
        ]);
        assert_eq!(names(&idx, "file"), ["b.get_file", "a.list_files"]);
    }

    /// Prose keeps a word written with inner capitals whole too: "OneDrive" gives `one`, `drive` and
    /// `onedrive`, so the query `onedrive` finds it. Tool names split as before.
    #[test]
    fn a_product_written_with_capitals_is_found_as_one_word() {
        let idx = index_of(vec![
            sample_tool("files", "search_drive", "Search a OneDrive folder."),
            sample_tool("other", "get_drive", "Get a drive."),
        ]);
        assert_eq!(names(&idx, "onedrive"), ["files.search_drive"]);
    }

    /// A query that names a service (a capitalised word of a manual's hint, or the first word of its name) ranks
    /// the tools that mention it first, even when another manual's tool matches the rest of the query better.
    #[test]
    fn naming_a_service_ranks_its_tools_first() {
        let idx = index_of(vec![
            tagged_tool(
                "work_mail",
                "list_messages",
                "List messages in a mailbox.",
                &[],
                "Outlook mail",
            ),
            tagged_tool(
                "home_mail",
                "list_threads",
                "List email threads.",
                &[],
                "Gmail: mail, threads",
            ),
        ]);
        assert_eq!(names(&idx, "list messages")[0], "work_mail.list_messages");
        assert_eq!(
            names(&idx, "gmail list messages")[0],
            "home_mail.list_threads"
        );
    }

    /// A capitalised hint word names a service only when at least half the tools that have the word are that
    /// service's: GitHub's "Pages" does not, where wiki and site tools have pages too.
    #[test]
    fn a_word_many_services_share_names_none_of_them() {
        let idx = index_of(vec![
            tagged_tool(
                "gh",
                "get_site",
                "Get a site.",
                &[],
                "GitHub Actions, Pages",
            ),
            sample_tool("wiki", "list_pages", "List wiki pages."),
            sample_tool("wiki", "get_page_text", "Get the text of wiki pages."),
            sample_tool("sites", "list_site_pages", "List the pages of a site."),
        ]);
        assert_eq!(names(&idx, "list pages")[0], "wiki.list_pages");
    }

    /// The plain sentence a manual adds after the first one, in the words people use ("who am I, the current
    /// user, me"), counts when the query has those words in that order, above one of them in another tool's
    /// first sentence; and the result does not depend on how many results are asked for.
    #[test]
    fn words_people_use_count_in_their_order() {
        let idx = index_of(vec![
            sample_tool(
                "org",
                "get_engaged_users",
                "Get users who reacted to a comment.",
            ),
            sample_tool(
                "org",
                "get_connection_data",
                "Get the authenticated user. Who am I, the current user, me.",
            ),
        ]);
        assert_eq!(names(&idx, "who am i")[0], "org.get_connection_data");
        assert_eq!(
            idx.search("who am i", 1, false)[0].name,
            "org.get_connection_data"
        );
    }

    /// Names split where they are written apart: `_`, `-`, camelCase (`getRepo`, `HTTPServer`, `v2Items`),
    /// and letters of any alphabet stay in their word.
    #[test]
    fn search_splits_words_by_how_they_are_written_in_any_alphabet() {
        let idx = index_of(vec![
            sample_tool("api", "getRepo", "Get a repo."),
            sample_tool("api", "HTTPServerStatus", "Server status."),
            sample_tool("api", "list_v2Items", "List items."),
            sample_tool("api", "get-user", "Get a user."),
            sample_tool("karten", "größe_ändern", "Ändert die Größe."),
        ]);
        assert_eq!(names(&idx, "repo")[0], "api.getRepo");
        assert_eq!(names(&idx, "get repo")[0], "api.getRepo");
        assert_eq!(names(&idx, "getRepo")[0], "api.getRepo");
        assert_eq!(names(&idx, "server")[0], "api.HTTPServerStatus");
        assert_eq!(names(&idx, "http status")[0], "api.HTTPServerStatus");
        assert_eq!(names(&idx, "v2")[0], "api.list_v2Items");
        assert_eq!(names(&idx, "user")[0], "api.get-user");
        assert_eq!(names(&idx, "größe")[0], "karten.größe_ändern");
        assert_eq!(names(&idx, "Ändern")[0], "karten.größe_ändern");
    }

    /// Search knows no words: no stop words, plural rules or abbreviations, in any language. A query word of
    /// 4+ characters still finds the words it starts, so `invoice` finds `invoices`.
    #[test]
    fn search_uses_no_word_lists() {
        let idx = index_of(vec![
            sample_tool("store", "list_invoices", "List invoices."),
            sample_tool("store", "get_policy", "Get a policy."),
            sample_tool("store", "get_org", "Get an org."),
            sample_tool("store", "list_all", "List every item."),
        ]);
        assert_eq!(names(&idx, "invoice"), ["store.list_invoices"]);
        assert!(names(&idx, "policies").is_empty());
        assert!(names(&idx, "organization").is_empty());
        assert_eq!(names(&idx, "all")[0], "store.list_all");
        assert_eq!(names(&idx, "an org")[0], "store.get_org");
    }

    /// A word in the tool name beats the same word in the first sentence, which beats tags and the
    /// manual's hint, which beat the rest of the description.
    #[test]
    fn search_weighs_name_then_first_sentence_then_tags_and_hint_then_description() {
        let idx = index_of(vec![
            tagged_tool("crm", "rest", "Other text. Mentions an invoice.", &[], ""),
            tagged_tool("crm", "tagged", "Other text.", &["invoice"], ""),
            tagged_tool("crm", "summary", "Send an invoice.", &[], ""),
            tagged_tool("crm", "send_invoice", "Send it.", &[], ""),
            tagged_tool("books", "hinted", "Other text.", &[], "invoice and bills"),
        ]);
        let hits = names(&idx, "invoice");
        assert_eq!(
            &hits[..3],
            ["crm.send_invoice", "crm.summary", "crm.tagged"]
        );
        assert!(hits[3..].contains(&"books.hinted".to_string()));
        assert_eq!(hits.last().unwrap(), "crm.rest");
    }

    /// The tool whose name the query covers most ranks first; equal scores go to the shorter name, not the
    /// alphabetically first.
    #[test]
    fn search_prefers_close_names_and_breaks_ties_by_length() {
        let idx = index_of(vec![
            sample_tool(
                "store",
                "get_repo_ruleset_history",
                "Get the history of a ruleset.",
            ),
            sample_tool("store", "get_repo_secret", "Get a repository secret."),
            sample_tool("store", "get_repo", "Get a repository."),
            sample_tool("store", "b_item", "Item."),
            sample_tool("store", "aa_item", "Item."),
        ]);
        assert_eq!(names(&idx, "get a repository")[0], "store.get_repo");
        assert_eq!(names(&idx, "get repo")[0], "store.get_repo");
        assert_eq!(names(&idx, "item"), ["store.b_item", "store.aa_item"]);
    }

    /// A query whose words are exactly the first sentence's words finds that tool before tools that only
    /// have one of the query words in their names.
    #[test]
    fn search_prefers_a_first_sentence_that_is_exactly_the_query() {
        let idx = index_of(vec![
            sample_tool(
                "store",
                "get_repository_advisory",
                "Get a repository security advisory.",
            ),
            sample_tool(
                "store",
                "get_repository_advisory_comment",
                "Get a comment on a repository security advisory.",
            ),
            sample_tool("store", "get_repo", "Get a repository."),
        ]);
        assert_eq!(names(&idx, "get a repository")[0], "store.get_repo");
        assert_eq!(names(&idx, "Repository, get a")[0], "store.get_repo");
        assert_eq!(
            names(&idx, "get a repository security advisory")[0],
            "store.get_repository_advisory"
        );
    }

    /// A manual's own text links the short and long forms of a word: `get_repo` says "Get a repository.", so in
    /// that manual `repository` finds `repo` tools and `repo` finds `repository` tools, scored just below the
    /// name word itself. Other manuals are not affected.
    #[test]
    fn search_links_the_word_forms_each_manual_uses() {
        let idx = index_of(vec![
            sample_tool("vcs", "get_repo", "Get a repository."),
            sample_tool("vcs", "list_repos", "List repositories."),
            sample_tool("vcs", "get_repository_rule", "Get a repository rule."),
            sample_tool("vcs", "get_report", "Get a report."),
            sample_tool("vcs", "list_org_teams", "List an organization's teams."),
            sample_tool("shop", "get_org", "Get an org."),
        ]);
        assert_eq!(names(&idx, "get repository")[0], "vcs.get_repo");
        assert_eq!(names(&idx, "repositories")[0], "vcs.list_repos");
        let repo = names(&idx, "repo");
        assert_eq!(&repo[..2], ["vcs.get_repo", "vcs.get_repository_rule"]);
        assert_eq!(names(&idx, "organization"), ["vcs.list_org_teams"]);
    }

    /// The name-coverage bonus counts each word of the name once, so a name that repeats a query word does
    /// not beat the closer name.
    #[test]
    fn search_counts_each_name_word_once() {
        let idx = index_of(vec![
            sample_tool(
                "vcs",
                "request_pull_request_reviewers",
                "Request reviewers for a pull request.",
            ),
            sample_tool("vcs", "get_pull_request", "Get a pull request."),
        ]);
        assert_eq!(names(&idx, "pull request")[0], "vcs.get_pull_request");
    }

    /// Equal scores go to the tool that only reads before the one that changes things, then to the shorter
    /// name; the `<manual>.<prefix>` listing does the same.
    #[test]
    fn equal_scores_rank_tools_that_only_read_first() {
        let read = |manual: &str, name: &str, desc: &str| IndexedTool {
            read_only: true,
            ..sample_tool(manual, name, desc)
        };
        let idx = index_of(vec![
            sample_tool("ci", "delete_run_logs", "Delete run logs."),
            read("ci", "download_run_logs", "Download run logs."),
            sample_tool("ci", "stop_run", "Stop a run."),
            read("ci", "get_run", "Get a run."),
        ]);
        assert_eq!(
            &names(&idx, "run logs")[..2],
            ["ci.download_run_logs", "ci.delete_run_logs"]
        );
        assert_eq!(
            names(&idx, "ci.")[..2],
            ["ci.get_run", "ci.download_run_logs"]
        );
    }

    /// `<manual>.<prefix>` lists the tools starting with the prefix, shortest name first.
    #[test]
    fn scoped_search_breaks_ties_by_length() {
        let idx = index_of(vec![
            sample_tool("store", "get_branch", "Get a branch."),
            sample_tool("store", "get_alert_rule", "Get an alert rule."),
            sample_tool("store", "get_repo", "Get a repository."),
            sample_tool("store", "get_view", "Get a view."),
            sample_tool("store", "list_repos", "List repositories."),
        ]);
        assert_eq!(
            names(&idx, "store.get"),
            [
                "store.get_repo",
                "store.get_view",
                "store.get_branch",
                "store.get_alert_rule"
            ]
        );
    }

    /// A tool matching every query word beats one matching only some; a word of the manual name counts
    /// too, so naming the service picks its tool.
    #[test]
    fn search_rewards_matching_every_word_including_the_manual_name() {
        let idx = index_of(vec![
            sample_tool("shop", "get_order", "Get an order."),
            sample_tool("warehouse", "get_order", "Get an order."),
            sample_tool("warehouse", "cancel_order", "Cancel an order."),
        ]);
        assert_eq!(names(&idx, "warehouse order")[0], "warehouse.get_order");
        assert_eq!(names(&idx, "shop order")[0], "shop.get_order");
        assert_eq!(names(&idx, "cancel order")[0], "warehouse.cancel_order");
    }

    /// An exact tool or `<manual>.<tool>` name ranks first, ahead of tools that only share its words.
    #[test]
    fn search_ranks_exact_names_first() {
        let idx = index_of(vec![
            sample_tool("store", "list_all", "List every item."),
            sample_tool("store", "export", "Export items. Lists all of them."),
            sample_tool("store", "list", "Other text."),
        ]);
        assert_eq!(names(&idx, "every item")[0], "store.list_all");
        assert_eq!(names(&idx, "list")[0], "store.list");
        assert_eq!(names(&idx, "store.list")[0], "store.list");
    }

    fn paths_in(root: &std::path::Path) -> UtcpPaths {
        UtcpPaths {
            config_dir: root.join("config"),
            cache_dir: root.join("cache"),
            state_dir: root.join("state"),
            media_dir: root.join("media"),
            config_file: root.join("config/.utcp_config.json"),
            settings_file: root.join("config/settings.toml"),
            env_file: root.join("config/.env"),
            lock_file: root.join("config/.utcp.lock"),
            manuals_dir: root.join("cache/manuals"),
            search_index_file: root.join("search_index.bin"),
            logging_sentinel: root.join("state/logging.enabled"),
            activity_log_file: root.join("state/activity.jsonl"),
            activity_log_bak: root.join("state/activity.jsonl.bak"),
            socket_endpoint: root.join("utcp.sock").to_string_lossy().into_owned(),
            daemon_pid_file: root.join("state/daemon.pid"),
            separate_setup: true,
        }
    }

    // An index written in an older layout is reported as missing (so callers rebuild it), never
    // as a decode error; the current layout round-trips `env_var_names`.
    #[test]
    fn older_index_layout_is_rebuilt_and_env_var_names_round_trip() {
        let tmp = tempfile::TempDir::new().unwrap();
        let paths = paths_in(tmp.path());

        for old in [b"UTCPIDX2", b"UTCPIDX3", b"UTCPIDX5"] {
            let mut bytes = old.to_vec();
            bytes.extend_from_slice(&[0u8; 64]);
            fs::write(&paths.search_index_file, &bytes).unwrap();
            assert!(SearchIndex::load_from_disk(&paths).unwrap().is_none());
        }

        let manual = |name: &str, vars: &[&str]| IndexedManual {
            name: name.into(),
            source_url: String::new(),
            cached: true,
            cached_file: None,
            sha256: String::new(),
            fetched_at: String::new(),
            protocols: Vec::new(),
            tool_count: 0,
            file_size_bytes: 0,
            required_env_vars: Vec::new(),
            env_var_names: vars.iter().map(|v| v.to_string()).collect(),
        };
        let idx = SearchIndex {
            magic: SEARCH_INDEX_MAGIC,
            built_at_unix_ms: 1,
            manuals: vec![manual("a", &["A_KEY", "SHARED"]), manual("b", &["SHARED"])],
            tools: vec![],
            word_counts: vec![],
        };
        idx.save_to_disk(&paths).unwrap();
        let loaded = SearchIndex::load_from_disk(&paths).unwrap().unwrap();
        assert_eq!(
            loaded.env_var_names().into_iter().collect::<Vec<_>>(),
            ["A_KEY", "SHARED"]
        );
    }
}
