//! The list an answer holds, found the way `--fields` and `--where` find it, and the two notes that
//! point agents to `--fields`: one on `utcp schema` when the tool's outputs describe the list's items,
//! and one on `utcp call` and `batch` when a JSON answer is large and `--fields` was not given.
//!
//! Agents that pass `--fields` on the first call get small answers; agents that don't get the whole
//! answer (measured on 2026-11-30: the same list of Azure DevOps projects was 0.6k tokens with
//! `--fields` and 2.9k without). Both notes therefore end with a `--fields` example built from the
//! answer's own fields.

use serde_json::{Map, Value};

/// The top-level keys an answer's list is looked for under first, in this order (Azure DevOps
/// `value`, then the usual envelopes); else the answer's only list of objects.
pub const LIST_KEYS: [&str; 4] = ["value", "items", "results", "data"];

/// A JSON answer longer than this many characters of compact JSON (about 2,000 tokens) gets a note
/// naming its fields when `--fields` was not given.
pub const LARGE_ANSWER_NOTE_CHARS: usize = 8_000;

/// Most fields a note names before `and N more`.
const MAX_NOTED_FIELDS: usize = 12;

/// The fields that name an item in most APIs, compared ignoring case, in this order: the first one an item has is
/// the first key of a `--fields` example. This is the only list of field names the example uses; the second key,
/// the item's identifier, is chosen by how keys are written ([`identifier`]).
const NAME_LIKE: [&str; 8] = [
    "name",
    "title",
    "displayName",
    "display_name",
    "login",
    "key",
    "subject",
    "summary",
];

/// Endings that make a key identifier-like (`pullRequestId`, `node_id`, `userID`, `buildNumber`, `run_number`);
/// a key that is exactly `number` is one too (GitHub issues and pull requests).
const ID_ENDINGS: [&str; 5] = ["Id", "_id", "ID", "Number", "_number"];

/// The key of an object answer's list, the one `--fields`, `--where` and the large-answer note work on: its
/// `value`, `items`, `results` or `data` array (in that order), else its only array holding objects (with several,
/// none). On an empty page, where no array holds objects and every other top-level value is plain
/// (`{"total_count": 0, "workflow_runs": []}`), its only empty array. The answer itself, when it is an array, comes
/// before all of these; callers check that first. Outlines and `utcp schema` apply the same rule to a schema
/// ([`schema_list`], and the OpenAPI importer).
pub fn list_key(map: &Map<String, Value>) -> Option<&String> {
    for key in LIST_KEYS {
        if let Some((k, Value::Array(_))) = map.get_key_value(key) {
            return Some(k);
        }
    }
    let only = |keep: fn(&[Value]) -> bool| {
        let mut lists = map
            .iter()
            .filter(|(_, v)| v.as_array().is_some_and(|a| keep(a)))
            .map(|(k, _)| k);
        match (lists.next(), lists.next()) {
            (Some(key), None) => Some(key),
            _ => None,
        }
    };
    if lists_of_objects(map).next().is_some() {
        return only(|a| a.iter().any(Value::is_object));
    }
    let empty_page = map.values().all(|v| match v {
        Value::Array(a) => a.is_empty(),
        other => !other.is_object(),
    });
    if empty_page {
        only(|a| a.is_empty())
    } else {
        None
    }
}

/// The keys of the top-level arrays that hold objects.
pub fn lists_of_objects(map: &Map<String, Value>) -> impl Iterator<Item = &String> {
    map.iter()
        .filter(|(_, v)| v.as_array().is_some_and(|a| a.iter().any(Value::is_object)))
        .map(|(k, _)| k)
}

/// The note for a JSON answer over [`LARGE_ANSWER_NOTE_CHARS`] when `--fields` was not given: its
/// size, its list (how many items, under which key), the fields there and a `--fields` example, as
/// in `the answer is 9.3 KB (24 items in value); their fields: id, name, ...; to keep fewer:
/// --fields value.name,value.id`. `tool` (`manual.tool` or the tool's own name) helps choose the
/// example's identifier ([`example_fields`]). `None` for a smaller answer, text, a list of plain
/// values, and an object answer with fewer than two fields to choose from.
pub fn large_answer_note(answer: &Value, tool: &str) -> Option<String> {
    if !answer.is_object() && !answer.is_array() {
        return None;
    }
    let compact = serde_json::to_string(answer).ok()?;
    if compact.chars().count() <= LARGE_ANSWER_NOTE_CHARS {
        return None;
    }
    let size = crate::transfer::human_size(compact.len() as u64);
    let (list, items): (Option<&String>, &[Value]) = match answer {
        Value::Array(items) => (None, items),
        Value::Object(map) => match list_key(map) {
            Some(key) => (Some(key), map[key].as_array().map(Vec::as_slice)?),
            None => {
                let fields = fields_of([map]);
                if fields.len() < 2 {
                    return None;
                }
                let (listed, example) = describe(&fields, "", tool)?;
                return Some(format!(
                    "the answer is {size}; its fields: {listed}; to keep fewer: --fields {example}"
                ));
            }
        },
        _ => return None,
    };
    let fields = fields_of(items.iter().filter_map(Value::as_object));
    let prefix = list.map(|k| format!("{k}.")).unwrap_or_default();
    let (listed, example) = describe(&fields, &prefix, tool)?;
    let count = format!(
        "{} item{}{}",
        items.len(),
        if items.len() == 1 { "" } else { "s" },
        list.map(|k| format!(" in {k}")).unwrap_or_default()
    );
    Some(format!(
        "the answer is {size} ({count}); their fields: {listed}; to keep fewer: --fields {example}"
    ))
}

/// Where a tool's `outputs` put the answer's list, by the rule [`list_key`] applies to answers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SchemaList<'a> {
    /// The answer is a list: `{"type": "array", "items": ...}`.
    Root(&'a Value),
    /// The answer is an object or a list (GitHub's `get_content`: a file, or a directory's entries), written as
    /// `"type": "object"` with both `properties` and `items` (what github-manuals and utcp's importer write, since a
    /// tool's `type` is one name there), or as a `type` list holding `object` and `array`. The value is `items`.
    ObjectOrList(&'a Value),
    /// The answer is an object whose field of this name holds the list; the value is that field's `items`.
    Key(&'a str, &'a Value),
}

/// The names a schema's `type` declares: one, or each of a list.
fn schema_types(schema: &Value) -> Vec<&str> {
    match schema.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

/// The answer's list in a tool's `outputs` ([`SchemaList`]): the answer itself when it is (or can be) a list; else
/// its `value`, `items`, `results` or `data` array field, in that order; else its only array field whose items are
/// objects (with several, none).
pub fn schema_list(outputs: &Value) -> Option<SchemaList<'_>> {
    let types = schema_types(outputs);
    let items = outputs.get("items").filter(|i| i.is_object());
    let is_object = types.contains(&"object") || outputs.get("properties").is_some();
    if let Some(items) = items {
        if (types.contains(&"array") || types.is_empty()) && !is_object {
            return Some(SchemaList::Root(items));
        }
        if is_object {
            return Some(SchemaList::ObjectOrList(items));
        }
    }
    let props = outputs.get("properties").and_then(Value::as_object)?;
    let arrays: Vec<(&String, &Value)> = props
        .iter()
        .filter(|(_, p)| schema_types(p).contains(&"array"))
        .filter_map(|(k, p)| Some((k, p.get("items")?)))
        .collect();
    for key in LIST_KEYS {
        if let Some((k, items)) = arrays.iter().find(|(k, _)| k.as_str() == key) {
            return Some(SchemaList::Key(k.as_str(), items));
        }
    }
    let mut of_objects = arrays.iter().filter(|(_, items)| {
        schema_types(items).contains(&"object") || items.get("properties").is_some()
    });
    match (of_objects.next(), of_objects.next()) {
        (Some((k, items)), None) => Some(SchemaList::Key(k.as_str(), items)),
        _ => None,
    }
}

/// The note `utcp schema` prints when a tool's `outputs` describe the fields of its answer's list
/// ([`schema_list`]): where the list is and a `--fields` example, as in `the answer's list is in value
/// (24 fields per item, see outputs); to keep fewer: --fields value.name,value.id`. For an answer that is an object or
/// a list, `the answer is an object or a list (as a list, 3 fields per item, see outputs); to keep fewer: --fields
/// name,path`: the same paths pick those fields from the object too. `tool` is the tool's name, as for
/// [`large_answer_note`].
pub fn schema_answer_note(outputs: &Value, tool: &str) -> Option<String> {
    let list = schema_list(outputs)?;
    let (key, items) = match list {
        SchemaList::Root(items) | SchemaList::ObjectOrList(items) => (None, items),
        SchemaList::Key(key, items) => (Some(key), items),
    };
    let props = items.get("properties").and_then(Value::as_object)?;
    let fields: Vec<(String, bool)> = props
        .iter()
        .map(|(k, p)| {
            let types = schema_types(p);
            (
                k.clone(),
                !types.iter().any(|t| matches!(*t, "object" | "array")),
            )
        })
        .collect();
    let prefix = key.map(|k| format!("{k}.")).unwrap_or_default();
    let example = example_fields(&fields, &prefix, tool)?;
    let n = fields.len();
    let per_item = format!(
        "{n} field{} per item, see outputs",
        if n == 1 { "" } else { "s" }
    );
    Some(match list {
        SchemaList::Key(key, _) => {
            format!("the answer's list is in {key} ({per_item}); to keep fewer: --fields {example}")
        }
        SchemaList::Root(_) => {
            format!("the answer is a list ({per_item}); to keep fewer: --fields {example}")
        }
        SchemaList::ObjectOrList(_) => format!(
            "the answer is an object or a list (as a list, {per_item}); to keep fewer: --fields {example}"
        ),
    })
}

/// Every key of `objects`, each once, in key order, with whether its first value is plain (not an
/// object or a list).
fn fields_of<'a>(objects: impl IntoIterator<Item = &'a Map<String, Value>>) -> Vec<(String, bool)> {
    let mut fields: Vec<(String, bool)> = Vec::new();
    for map in objects {
        for (k, v) in map {
            if !fields.iter().any(|(f, _)| f == k) {
                fields.push((k.clone(), !v.is_object() && !v.is_array()));
            }
        }
    }
    fields.sort_by(|a, b| a.0.cmp(&b.0));
    fields
}

/// The fields as a note lists them (the example's first, then the rest in key order, up to
/// [`MAX_NOTED_FIELDS`]) and the `--fields` example, each path starting with `prefix`.
fn describe(fields: &[(String, bool)], prefix: &str, tool: &str) -> Option<(String, String)> {
    let picked = pick_example(fields, tool);
    if picked.is_empty() {
        return None;
    }
    let ordered: Vec<&str> = picked
        .iter()
        .copied()
        .chain(
            fields
                .iter()
                .map(|(f, _)| f.as_str())
                .filter(|f| !picked.contains(f)),
        )
        .collect();
    let mut listed = ordered
        .iter()
        .take(MAX_NOTED_FIELDS)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    if ordered.len() > MAX_NOTED_FIELDS {
        listed.push_str(&format!(" and {} more", ordered.len() - MAX_NOTED_FIELDS));
    }
    Some((listed, join_example(&picked, prefix)))
}

/// The `--fields` example for `fields` ([`pick_example`]), as one comma-separated value with `prefix`
/// on each path. `None` when no field can be written in `--fields`.
fn example_fields(fields: &[(String, bool)], prefix: &str, tool: &str) -> Option<String> {
    let picked = pick_example(fields, tool);
    (!picked.is_empty()).then(|| join_example(&picked, prefix))
}

fn join_example(picked: &[&str], prefix: &str) -> String {
    picked
        .iter()
        .map(|f| format!("{prefix}{f}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The keys of a `--fields` example, from an item's `fields` (each with whether it is plain: not an
/// object or a list) and the name of the tool that answers:
/// 1. the item's name-like field: the first of [`NAME_LIKE`] it has;
/// 2. its identifier ([`identifier`]); without a name-like field, two identifiers by the same rule;
/// 3. when that leaves fewer than two keys, the first other plain fields, then any others.
///
/// An item with one field gives just that one. Only plain fields are chosen in steps 1 and 2, and
/// fields with a comma in their name never (`--fields` splits at commas). "First" is key order: utcp
/// keeps a JSON object's keys sorted, so a server's declaration order is not known.
fn pick_example<'a>(fields: &'a [(String, bool)], tool: &str) -> Vec<&'a str> {
    let usable: Vec<&'a (String, bool)> = fields.iter().filter(|(f, _)| !f.contains(',')).collect();
    if usable.len() <= 1 {
        return usable.iter().map(|(f, _)| f.as_str()).collect();
    }
    let plain: Vec<&'a str> = usable
        .iter()
        .filter(|(_, plain)| *plain)
        .map(|(f, _)| f.as_str())
        .collect();
    let mut picked: Vec<&'a str> = Vec::new();
    if let Some(name) = NAME_LIKE
        .iter()
        .find_map(|want| plain.iter().find(|f| f.eq_ignore_ascii_case(want)))
    {
        picked.push(name);
    }
    let tool_words = crate::index::words(tool.split_once('.').map_or(tool, |(_, t)| t));
    while picked.len() < 2 {
        match identifier(&plain, &picked, &tool_words) {
            Some(id) => picked.push(id),
            None => break,
        }
    }
    for only_plain in [true, false] {
        for (f, plain) in &usable {
            if picked.len() < 2 && (*plain || !only_plain) && !picked.contains(&f.as_str()) {
                picked.push(f);
            }
        }
    }
    picked
}

/// The item's identifier among the `plain` keys not yet `picked`: `id` (any case) when it has one;
/// else the identifier-like key ([`ID_ENDINGS`], or exactly `number`) whose words best match the
/// tool's words (`pullRequestId` for `get_pull_requests_by_project`: `pull` and `request`, which
/// matches `requests` since one starts with the other), the shorter key on a tie, then the first;
/// when none shares a word with the tool, the first identifier-like key.
fn identifier<'a>(plain: &[&'a str], picked: &[&str], tool_words: &[String]) -> Option<&'a str> {
    let free = |f: &&&'a str| !picked.contains(*f);
    if let Some(id) = plain
        .iter()
        .filter(free)
        .find(|f| f.eq_ignore_ascii_case("id"))
    {
        return Some(id);
    }
    let candidates: Vec<&'a str> = plain
        .iter()
        .filter(free)
        .filter(|f| {
            **f == "number"
                || ID_ENDINGS
                    .iter()
                    .any(|e| f.ends_with(e) && f.len() > e.len())
        })
        .copied()
        .collect();
    let score = |key: &str| {
        crate::index::words(key)
            .iter()
            .filter(|w| !matches!(w.as_str(), "id" | "number"))
            .filter(|w| tool_words.iter().any(|t| same_word(w, t)))
            .count()
    };
    let mut best: Option<(&'a str, usize)> = None;
    for key in &candidates {
        let s = score(key);
        let better = match best {
            None => true,
            Some((b, bs)) => s > bs || (s == bs && key.len() < b.len()),
        };
        if s > 0 && better {
            best = Some((key, s));
        }
    }
    best.map(|(k, _)| k).or_else(|| candidates.first().copied())
}

/// Whether two lowercased words are one word in two forms: equal, or one starting with the other
/// when the shorter has at least three letters (`request` and `requests`, `repo` and `repository`).
fn same_word(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    a == b || (short.chars().count() >= 3 && long.starts_with(short))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `n` items shaped like Azure DevOps projects, padded so the answer is large.
    fn projects(n: usize) -> Vec<Value> {
        (0..n)
            .map(|i| {
                json!({
                    "id": format!("{i:08}-0000-0000-0000-000000000000"),
                    "name": format!("Project {i}"),
                    "description": "x".repeat(300),
                    "url": format!("https://dev.azure.com/ni/_apis/projects/{i}"),
                    "state": "wellFormed",
                    "revision": i,
                    "visibility": "private",
                    "lastUpdateTime": "2026-11-30T00:00:00Z",
                    "_links": {"self": {"href": "x"}},
                })
            })
            .collect()
    }

    #[test]
    fn a_large_list_answer_names_its_list_fields_and_an_example() {
        let answer = json!({"count": 24, "value": projects(24)});
        let note = large_answer_note(&answer, "azdo_core.get_projects").unwrap();
        assert_eq!(
            note,
            format!(
                "the answer is {} (24 items in value); their fields: name, id, _links, description, \
                 lastUpdateTime, revision, state, url, visibility; to keep fewer: --fields value.name,value.id",
                crate::transfer::human_size(serde_json::to_string(&answer).unwrap().len() as u64)
            )
        );

        let root = Value::Array(projects(24));
        let note = large_answer_note(&root, "azdo_core.get_projects").unwrap();
        assert!(
            note.contains("(24 items); their fields: name, id,"),
            "{note}"
        );
        assert!(note.ends_with("to keep fewer: --fields name,id"), "{note}");

        // GitHub's wrapped list: the only list of objects.
        let runs: Vec<Value> = (0..40)
            .map(|i| {
                json!({"id": i, "display_title": "t".repeat(200), "status": "completed",
                            "head_sha": "abc", "conclusion": "success"})
            })
            .collect();
        let note = large_answer_note(
            &json!({"total_count": 40, "workflow_runs": runs}),
            "github_actions.list_workflow_runs_for_repo",
        )
        .unwrap();
        assert!(note.contains("(40 items in workflow_runs)"), "{note}");
        assert!(
            note.ends_with("--fields workflow_runs.id,workflow_runs.conclusion"),
            "an id, then the first plain field: {note}"
        );
    }

    #[test]
    fn a_large_object_answer_names_its_fields() {
        let mut map = Map::new();
        for i in 0..20 {
            map.insert(format!("field_{i:02}"), json!("y".repeat(500)));
        }
        map.insert("title".into(), json!("A build"));
        map.insert("nested".into(), json!({"a": 1}));
        let note = large_answer_note(&Value::Object(map), "m.get_it").unwrap();
        assert!(note.starts_with("the answer is "), "{note}");
        assert!(
            note.contains("; its fields: title, field_00, field_01,"),
            "{note}"
        );
        assert!(note.contains(" and 10 more; "), "{note}");
        assert!(
            note.ends_with("to keep fewer: --fields title,field_00"),
            "{note}"
        );
    }

    #[test]
    fn small_text_and_plain_answers_get_no_note() {
        assert_eq!(
            large_answer_note(&json!({"count": 2, "value": projects(2)}), "m.t"),
            None
        );
        assert_eq!(large_answer_note(&json!("t".repeat(20_000)), "m.t"), None);
        let lines: Vec<Value> = (0..2000).map(|i| json!(format!("line {i}"))).collect();
        assert_eq!(
            large_answer_note(&Value::Array(lines), "m.t"),
            None,
            "a log"
        );
        assert_eq!(
            large_answer_note(&json!({"blob": "z".repeat(20_000)}), "m.t"),
            None,
            "one field leaves nothing to choose"
        );
    }

    #[test]
    fn the_list_is_found_as_where_finds_it() {
        let m = |v: Value| v.as_object().unwrap().clone();
        let both = m(json!({"value": [], "items": [{"a": 1}]}));
        assert_eq!(list_key(&both).map(String::as_str), Some("value"));
        let only = m(json!({"total_count": 1, "jobs": [{"a": 1}], "tags": ["x"]}));
        assert_eq!(list_key(&only).map(String::as_str), Some("jobs"));
        let two = m(json!({"a": [{"x": 1}], "b": [{"y": 1}]}));
        assert_eq!(list_key(&two), None);
    }

    #[test]
    fn an_answer_that_is_an_object_or_a_list_is_noted_as_such() {
        let entry = json!({"type": "object", "properties": {
            "type": {"type": "string"}, "name": {"type": "string"}, "path": {"type": "string"}}});
        // As github-manuals and utcp's importer write it: `object` with `properties` and `items`.
        let written = json!({"type": "object",
            "description": "Can also be a list; its items' fields are under items.",
            "properties": {"type": {"type": "string"}, "content": {"type": "string"}},
            "items": entry});
        // As a `type` list, which utcp loads from a manual file as written.
        let listed = json!({"type": ["object", "array"],
            "properties": {"content": {"type": "string"}}, "items": entry});
        for outputs in [&written, &listed] {
            assert!(matches!(
                schema_list(outputs),
                Some(SchemaList::ObjectOrList(_))
            ));
            assert_eq!(
                schema_answer_note(outputs, "m.t").unwrap(),
                "the answer is an object or a list (as a list, 3 fields per item, see outputs); to keep \
                 fewer: --fields name,path"
            );
        }
        // A schema with only `items` is a list.
        let bare = json!({"items": entry});
        assert!(matches!(schema_list(&bare), Some(SchemaList::Root(_))));
        // A field typed as a list of types that holds `array` counts as a list.
        let nullable = json!({"type": "object", "properties": {
            "results": {"type": ["array", "null"], "items": entry}}});
        assert!(matches!(
            schema_list(&nullable),
            Some(SchemaList::Key("results", _))
        ));
    }

    #[test]
    fn schema_notes_point_to_the_list_and_an_example() {
        let item = json!({"type": "object", "properties": {
            "id": {"type": "string", "format": "uuid"}, "name": {"type": "string"},
            "url": {"type": "string"}, "_links": {"type": "object"}}});
        let wrapped = json!({"type": "object", "properties": {
            "count": {"type": "integer"},
            "value": {"type": "array", "items": item}}});
        assert_eq!(
            schema_answer_note(&wrapped, "m.t").unwrap(),
            "the answer's list is in value (4 fields per item, see outputs); to keep fewer: \
             --fields value.name,value.id"
        );
        let root = json!({"type": "array", "items": item});
        assert_eq!(
            schema_answer_note(&root, "m.t").unwrap(),
            "the answer is a list (4 fields per item, see outputs); to keep fewer: --fields name,id"
        );
        let runs = json!({"type": "object", "properties": {
            "total_count": {"type": "integer"},
            "labels": {"type": "array", "items": {"type": "string"}},
            "workflow_runs": {"type": "array", "items": item}}});
        assert!(schema_answer_note(&runs, "m.t")
            .unwrap()
            .starts_with("the answer's list is in workflow_runs (4 fields"));
        // No item fields described: nothing to say.
        for outputs in [
            json!({"type": "object"}),
            json!({"type": "object", "properties": {"value": {"type": "array", "items": {"type": "object"}}}}),
            json!({"type": "array", "items": {"type": "string"}}),
            json!({"type": "object", "properties": {"id": {"type": "integer"}, "name": {"type": "string"}}}),
        ] {
            assert_eq!(schema_answer_note(&outputs, "m.t"), None, "{outputs}");
        }
    }

    /// The keys of `item` as an answer's list would list them: in key order, with whether each is plain.
    fn keys_of(item: Value) -> Vec<(String, bool)> {
        fields_of([item.as_object().unwrap()])
    }

    /// The `--fields` example for real-shaped items (fields as Azure DevOps and GitHub send them).
    #[test]
    fn examples_pick_the_name_and_the_identifier_the_tool_is_about() {
        let azdo_pull_request = json!({
            "repository": {"id": "r"}, "pullRequestId": 7, "codeReviewId": 7, "status": "active",
            "createdBy": {"displayName": "x"}, "creationDate": "2026-11-30T00:00:00Z", "title": "Fix",
            "description": "d", "sourceRefName": "refs/heads/a", "targetRefName": "refs/heads/main",
            "mergeStatus": "succeeded", "isDraft": false, "mergeId": "m", "lastMergeSourceCommit": {},
            "reviewers": [], "url": "u", "supportsIterations": true, "artifactId": "vstfs:///x"});
        let azdo_project = json!({"id": "p", "name": "Core", "description": "d", "url": "u",
            "state": "wellFormed", "revision": 3, "visibility": "private",
            "lastUpdateTime": "2026-11-30T00:00:00Z"});
        let azdo_build = json!({"id": 9, "buildNumber": "20261130.1", "status": "completed",
            "result": "succeeded", "queueTime": "t", "startTime": "t", "finishTime": "t", "url": "u",
            "definition": {"id": 1, "name": "ci"}, "project": {"id": "p"}, "uri": "vstfs:///b",
            "sourceBranch": "refs/heads/main", "sourceVersion": "abc", "priority": "normal",
            "reason": "manual", "requestedFor": {}, "logs": {}, "repository": {}});
        let github_pull = json!({"url": "u", "id": 1, "node_id": "n", "html_url": "h", "number": 42,
            "state": "open", "locked": false, "title": "Fix", "user": {"login": "o"}, "body": "b",
            "labels": [], "created_at": "t", "merge_commit_sha": "s", "head": {}, "base": {},
            "draft": false, "author_association": "OWNER"});
        let workflow_run = json!({"id": 1, "name": "CI", "node_id": "n", "head_branch": "main",
            "head_sha": "s", "path": ".github/workflows/ci.yml", "run_number": 12, "event": "push",
            "display_title": "Fix", "status": "completed", "conclusion": "success",
            "workflow_id": 3, "check_suite_id": 4, "url": "u", "actor": {}, "repository": {}});
        let cases = [
            (
                azdo_pull_request,
                "azdo_git.get_pull_requests_by_project",
                "title,pullRequestId",
            ),
            (azdo_project, "azdo_core.get_projects", "name,id"),
            (azdo_build, "azdo_pipelines.get_builds", "id,buildNumber"),
            (github_pull, "github_issues_pulls.list_pulls", "title,id"),
            (
                workflow_run,
                "github_actions.list_workflow_runs_for_repo",
                "name,id",
            ),
        ];
        for (item, tool, expected) in cases {
            assert_eq!(
                example_fields(&keys_of(item), "", tool).as_deref(),
                Some(expected),
                "{tool}"
            );
        }
    }

    #[test]
    fn identifiers_follow_the_tool_name_then_key_order() {
        let keys = |names: &[&str]| -> Vec<(String, bool)> {
            names.iter().map(|n| (n.to_string(), true)).collect()
        };
        // No name-like field and no `id`: two identifiers, the one matching the tool's words first.
        let k = keys(&["artifactId", "buildId", "definitionId", "status"]);
        assert_eq!(
            pick_example(&k, "m.get_definition"),
            ["definitionId", "artifactId"]
        );
        // A tie on matched words: the shorter key.
        let k = keys(&["releaseDefinitionId", "releaseId", "status"]);
        assert_eq!(
            pick_example(&k, "m.get_release"),
            ["releaseId", "releaseDefinitionId"]
        );
        // `number` alone counts; `_number`, `ID` and `_id` endings too, but not a key that only ends in
        // `id` (`valid`).
        let k = keys(&["number", "state", "valid"]);
        assert_eq!(pick_example(&k, "m.get_issue"), ["number", "state"]);
        let k = keys(&["run_number", "userID", "node_id"]);
        assert_eq!(pick_example(&k, "m.get_user"), ["userID", "run_number"]);
        // A name-like field that is an object is not chosen; one field alone is suggested alone.
        let k = vec![
            ("name".to_string(), false),
            ("id".to_string(), true),
            ("x".to_string(), true),
        ];
        assert_eq!(pick_example(&k, "m.t"), ["id", "x"]);
        assert_eq!(pick_example(&keys(&["text"]), "m.t"), ["text"]);
        assert!(pick_example(&keys(&["a,b"]), "m.t").is_empty());
        // The words split as search splits them: `getPullRequests` is get/pull/requests.
        let k = keys(&["artifactId", "pullRequestId", "title"]);
        assert_eq!(
            pick_example(&k, "getPullRequests"),
            ["title", "pullRequestId"]
        );
    }

    #[test]
    fn the_large_answer_note_lists_the_chosen_keys_first() {
        let prs: Vec<Value> = (0..40)
            .map(|i| {
                json!({"artifactId": format!("a{i}"), "pullRequestId": i, "title": "t".repeat(200),
                            "status": "active", "codeReviewId": i})
            })
            .collect();
        let note = large_answer_note(
            &json!({"count": 40, "value": prs}),
            "azdo_git.get_pull_requests_by_project",
        )
        .unwrap();
        assert!(
            note.contains(
                "(40 items in value); their fields: title, pullRequestId, artifactId, codeReviewId, \
                 status; to keep fewer: --fields value.title,value.pullRequestId"
            ),
            "{note}"
        );
    }
}
