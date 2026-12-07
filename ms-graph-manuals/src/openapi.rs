//! Fast, low-memory OpenAPI 3 YAML subset slicer for Microsoft Graph's ~45 MB `openapi.yaml`.
//!
//! `msgraph-metadata` `openapi/v1.0/openapi.yaml` has ~11,683 paths and ~5,367 schemas (~1,000,150 lines).
//! Parsing all 45 MB at once wastes seconds and hundreds of MB on thousands of unused Intune/Defender routes.
//! Instead, [`parse_subset`] indexes the 2-space `paths:` entries and 4-space `components/*:` entries in a
//! single byte pass, parses only the requested paths + seed schemas with `serde_norway`, and iteratively pulls
//! transitively referenced `#/components/<kind>/<name>` definitions until the `$ref` closure is complete.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

#[derive(Debug)]
pub struct SpecIndex<'a> {
    pub openapi_version: String,
    pub total_paths: usize,
    pub paths: BTreeMap<String, &'a str>,
    pub components: BTreeMap<(String, String), &'a str>,
}

fn unquote_yaml_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        trimmed[1..trimmed.len() - 1].replace("''", "'")
    } else if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

/// Index a YAML OpenAPI 3 document in one pass without deserializing unreferenced blocks.
pub fn index_yaml<'a>(raw_bytes: &'a [u8]) -> Result<SpecIndex<'a>, String> {
    let text = std::str::from_utf8(raw_bytes)
        .map_err(|e| format!("OpenAPI YAML is not valid UTF-8: {e}"))?;

    let mut openapi_version = String::new();
    let mut paths: BTreeMap<String, &'a str> = BTreeMap::new();
    let mut components: BTreeMap<(String, String), &'a str> = BTreeMap::new();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Top {
        Other,
        Paths,
        Components,
    }

    let mut top = Top::Other;
    let mut comp_section = String::new();
    let mut active_path: Option<(String, usize)> = None;
    let mut active_comp: Option<((String, String), usize)> = None;

    let flush_path =
        |active: &mut Option<(String, usize)>, end: usize, out: &mut BTreeMap<String, &'a str>| {
            if let Some((k, start)) = active.take() {
                out.insert(k, &text[start..end]);
            }
        };
    let flush_comp = |active: &mut Option<((String, String), usize)>,
                      end: usize,
                      out: &mut BTreeMap<(String, String), &'a str>| {
        if let Some((k, start)) = active.take() {
            out.insert(k, &text[start..end]);
        }
    };

    let mut offset = 0usize;
    for raw_line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += raw_line.len();
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = leading_spaces(line);
        if indent == 0 {
            flush_path(&mut active_path, line_start, &mut paths);
            flush_comp(&mut active_comp, line_start, &mut components);
            comp_section.clear();
            if let Some((k, rest)) = line.split_once(':') {
                match k.trim() {
                    "openapi" => openapi_version = unquote_yaml_key(rest),
                    "paths" => top = Top::Paths,
                    "components" => top = Top::Components,
                    _ => top = Top::Other,
                }
            }
            continue;
        }

        match top {
            Top::Paths if indent == 2 && trimmed.ends_with(':') => {
                flush_path(&mut active_path, line_start, &mut paths);
                let key = unquote_yaml_key(&trimmed[..trimmed.len() - 1]);
                active_path = Some((key, line_start));
            }
            Top::Components if indent == 2 && trimmed.ends_with(':') => {
                flush_comp(&mut active_comp, line_start, &mut components);
                comp_section = unquote_yaml_key(&trimmed[..trimmed.len() - 1]);
            }
            Top::Components
                if indent == 4 && !comp_section.is_empty() && trimmed.ends_with(':') =>
            {
                flush_comp(&mut active_comp, line_start, &mut components);
                let name = unquote_yaml_key(&trimmed[..trimmed.len() - 1]);
                active_comp = Some(((comp_section.clone(), name), line_start));
            }
            _ => {}
        }
    }
    flush_path(&mut active_path, text.len(), &mut paths);
    flush_comp(&mut active_comp, text.len(), &mut components);

    if !openapi_version.starts_with("3.") {
        return Err(format!(
            "expected OpenAPI 3.x YAML, got openapi={openapi_version:?}"
        ));
    }

    Ok(SpecIndex {
        openapi_version,
        total_paths: paths.len(),
        paths,
        components,
    })
}

fn collect_refs(val: &Value, out: &mut Vec<(String, String)>) {
    match val {
        Value::Object(map) => {
            if let Some(Value::String(r)) = map.get("$ref") {
                if let Some(rest) = r.strip_prefix("#/components/") {
                    if let Some((kind, name)) = rest.split_once('/') {
                        let name = name.replace("~1", "/").replace("~0", "~");
                        out.push((kind.to_string(), name));
                    }
                }
            }
            for v in map.values() {
                collect_refs(v, out);
            }
        }
        Value::Array(items) => {
            for v in items {
                collect_refs(v, out);
            }
        }
        _ => {}
    }
}

/// Extract a self-contained JSON OpenAPI document holding `wanted_paths` and `seed_schemas`,
/// plus all transitively referenced `#/components/*` definitions.
pub fn parse_subset(
    idx: &SpecIndex<'_>,
    wanted_paths: &BTreeSet<String>,
    seed_schemas: &BTreeSet<String>,
) -> Result<Value, String> {
    let mut paths_yaml = String::from("paths:\n");
    let mut has_paths = false;
    for path in wanted_paths {
        let Some(slice) = idx.paths.get(path) else {
            return Err(format!(
                "pinned OpenAPI spec does not contain path '{path}'"
            ));
        };
        paths_yaml.push_str(slice);
        if !paths_yaml.ends_with('\n') {
            paths_yaml.push('\n');
        }
        has_paths = true;
    }

    let paths_val = if has_paths {
        let doc: Value = serde_norway::from_str(&paths_yaml)
            .map_err(|e| format!("failed to parse selected OpenAPI paths YAML: {e}"))?;
        doc.get("paths").cloned().unwrap_or_else(|| json!({}))
    } else {
        json!({})
    };

    let mut queue: Vec<(String, String)> = Vec::new();
    collect_refs(&paths_val, &mut queue);
    for s in seed_schemas {
        queue.push(("schemas".to_string(), s.clone()));
    }

    let mut loaded: BTreeSet<(String, String)> = BTreeSet::new();
    let mut comp_map: BTreeMap<String, Map<String, Value>> = BTreeMap::new();

    while let Some((kind, name)) = queue.pop() {
        let key = (kind.clone(), name.clone());
        if !loaded.insert(key.clone()) {
            continue;
        }
        let Some(slice) = idx.components.get(&key) else {
            return Err(format!(
                "unresolvable OpenAPI component $ref '#/components/{kind}/{name}'"
            ));
        };
        let mut snippet = String::from("item:\n");
        snippet.push_str(slice);
        if !snippet.ends_with('\n') {
            snippet.push('\n');
        }
        let parsed: Value = serde_norway::from_str(&snippet)
            .map_err(|e| format!("failed to parse component {kind}/{name}: {e}"))?;
        let Some(entry) = parsed
            .get("item")
            .and_then(Value::as_object)
            .and_then(|m| m.get(&name))
            .cloned()
        else {
            return Err(format!(
                "component {kind}/{name} parsed without expected key"
            ));
        };
        collect_refs(&entry, &mut queue);
        comp_map.entry(kind).or_default().insert(name, entry);
    }

    let mut components_json = Map::new();
    for (kind, entries) in comp_map {
        components_json.insert(kind, Value::Object(entries));
    }

    Ok(json!({
        "openapi": idx.openapi_version,
        "paths": paths_val,
        "components": Value::Object(components_json),
    }))
}
