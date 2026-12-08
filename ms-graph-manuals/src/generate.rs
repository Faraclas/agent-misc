//! Build the 10 Microsoft Graph v1.0 UTCP manuals, `scopes.md`, and `report.json` from the pinned OpenAPI YAML.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use indexmap::IndexMap;
use regex::Regex;
use serde_json::{json, Map, Value};

use crate::config::{
    AnswerFormat, BodyKind, Config, ToolSource, ToolSpec, API_VERSION, BASE_URL, TOKEN_VAR,
};
use crate::openapi::{index_yaml, parse_subset};
use crate::source::Pins;
use crate::text::{clean_text, is_marked_read_only, trim_read_only_repeats};

pub const UNTESTED: &str = "(untested)";
pub const DELETE_NOTE: &str = "Delete only what the user asked for or what you created.";
pub const FILE_ANSWER: &str = "A file. utcp saves it (to the Downloads folder, or the path given with --out) and \
                               prints {\"type\": \"file\", \"path\", \"mime_type\", \"bytes\", \"filename\"}.";
pub const NO_CONTENT: &str = "No content: the call answers null when it worked.";
pub const UTCP_MAX_HINT_CHARS: usize = 60;

const MAX_FIELD_DESC: usize = 360;
const INPUT_DEPTH: usize = 2;
const OUTPUT_DEPTH: usize = 2;
const MAX_WRITE_PROPS: usize = 120;
const MAX_OUTPUT_PROPS: usize = 40;

#[derive(Debug)]
pub struct GenerateError(pub String);

impl fmt::Display for GenerateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GenerateError {}

type Result<T> = std::result::Result<T, GenerateError>;

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(GenerateError(msg.into()))
}

pub struct Generated {
    pub manuals: IndexMap<String, Value>,
    pub report: Value,
    pub scopes_markdown: String,
}

fn is_read_post(spec: &ToolSpec) -> bool {
    matches!(
        (spec.manual, spec.name),
        ("msgraph_search", "search_query")
            | ("msgraph_calendar", "get_schedule")
            | ("msgraph_calendar", "find_meeting_times")
            | ("msgraph_presence", "get_presences_by_user_id")
    )
}

pub fn is_write_tool(spec: &ToolSpec) -> bool {
    spec.method != "GET" && !is_read_post(spec)
}

fn resolve_ref<'a>(doc: &'a Value, reference: &str) -> Option<&'a Value> {
    let rest = reference.strip_prefix("#/")?;
    let mut cur = doc;
    for seg in rest.split('/') {
        let key = seg.replace("~1", "/").replace("~0", "~");
        cur = cur.get(&key)?;
    }
    Some(cur)
}

fn deref<'a>(doc: &'a Value, mut node: &'a Value) -> &'a Value {
    for _ in 0..12 {
        if let Some(r) = node.get("$ref").and_then(Value::as_str) {
            if let Some(target) = resolve_ref(doc, r) {
                node = target;
                continue;
            }
        }
        break;
    }
    node
}

/// Merge `allOf` object properties and required lists for Graph's OData inheritance chains.
fn flatten_object_schema(
    doc: &Value,
    schema: &Value,
    visited: &mut BTreeSet<String>,
) -> (Map<String, Value>, Vec<String>) {
    let mut props = Map::new();
    let mut req = Vec::new();

    if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
        if !visited.insert(r.to_string()) {
            return (props, req);
        }
        if let Some(target) = resolve_ref(doc, r) {
            let (p, rq) = flatten_object_schema(doc, target, visited);
            props.extend(p);
            req.extend(rq);
        }
        visited.remove(r);
        return (props, req);
    }

    if let Some(all_of) = schema.get("allOf").and_then(Value::as_array) {
        for branch in all_of {
            let (p, rq) = flatten_object_schema(doc, branch, visited);
            props.extend(p);
            for k in rq {
                if k != "@odata.type" && !req.contains(&k) {
                    req.push(k);
                }
            }
        }
    }

    if let Some(obj_props) = schema.get("properties").and_then(Value::as_object) {
        for (k, v) in obj_props {
            props.insert(k.clone(), v.clone());
        }
    }
    if let Some(r_arr) = schema.get("required").and_then(Value::as_array) {
        for item in r_arr.iter().filter_map(Value::as_str) {
            if item != "@odata.type" && !req.contains(&item.to_string()) {
                req.push(item.to_string());
            }
        }
    }

    (props, req)
}

/// Unwrap Graph's `anyOf: [{ $ref: ... }, { type: object, nullable: true }]` nullable wrapper.
fn unwrap_nullable_branch<'a>(doc: &'a Value, node: &'a Value) -> &'a Value {
    let node = deref(doc, node);
    if let Some(branches) = node.get("anyOf").and_then(Value::as_array) {
        for b in branches {
            let is_null_placeholder = b.get("nullable") == Some(&Value::Bool(true))
                && b.get("$ref").is_none()
                && b.get("properties").is_none()
                && b.get("enum").is_none();
            if !is_null_placeholder {
                return deref(doc, b);
            }
        }
    }
    node
}

fn shape_schema(
    doc: &Value,
    raw: &Value,
    depth: usize,
    for_write_body: bool,
    visited: &mut BTreeSet<String>,
) -> Value {
    let raw_desc = raw.get("description").and_then(Value::as_str).unwrap_or("");
    let target = unwrap_nullable_branch(doc, raw);
    let desc = if !raw_desc.is_empty() {
        raw_desc
    } else {
        target
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
    };

    let mut out = Map::new();

    if let Some(en) = target.get("enum").and_then(Value::as_array) {
        out.insert("type".into(), json!("string"));
        out.insert("enum".into(), Value::Array(en.clone()));
    } else if target.get("type") == Some(&json!("array")) || target.get("items").is_some() {
        out.insert("type".into(), json!("array"));
        if let Some(items) = target.get("items") {
            let item_schema = if depth > 0 {
                shape_schema(doc, items, depth - 1, for_write_body, visited)
            } else {
                let t = unwrap_nullable_branch(doc, items)
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("object");
                json!({ "type": t })
            };
            out.insert("items".into(), item_schema);
        }
    } else if target.get("allOf").is_some()
        || target.get("properties").is_some()
        || target.get("type") == Some(&json!("object"))
    {
        out.insert("type".into(), json!("object"));
        if depth > 0 {
            let (flat_props, flat_req) = flatten_object_schema(doc, target, visited);
            let max_props = if for_write_body {
                MAX_WRITE_PROPS
            } else {
                MAX_OUTPUT_PROPS
            };
            let mut shaped_props = Map::new();
            for (k, v) in flat_props {
                if k.starts_with("@odata.") && for_write_body {
                    continue;
                }
                let is_nav = v.get("x-ms-navigationProperty") == Some(&Value::Bool(true));
                if is_nav && (for_write_body || k != "fields") {
                    continue;
                }
                let p_desc = v.get("description").and_then(Value::as_str).unwrap_or("");
                if for_write_body
                    && (v.get("readOnly") == Some(&Value::Bool(true))
                        || is_marked_read_only(p_desc))
                {
                    continue;
                }
                if shaped_props.len() >= max_props {
                    break;
                }
                shaped_props.insert(k, shape_schema(doc, &v, depth - 1, for_write_body, visited));
            }
            if !shaped_props.is_empty() {
                let kept_req: Vec<Value> = flat_req
                    .into_iter()
                    .filter(|r| shaped_props.contains_key(r))
                    .map(Value::String)
                    .collect();
                out.insert("properties".into(), Value::Object(shaped_props));
                if !kept_req.is_empty() {
                    out.insert("required".into(), Value::Array(kept_req));
                }
            }
        }
    } else if let Some(prim) = target.get("type").and_then(Value::as_str) {
        out.insert("type".into(), Value::String(prim.to_string()));
        if let Some(fmt) = target.get("format").and_then(Value::as_str) {
            if matches!(
                fmt,
                "int32" | "int64" | "date-time" | "date" | "uri" | "uuid"
            ) {
                out.insert("format".into(), Value::String(fmt.to_string()));
            }
        }
    }
    // Untyped schemas (such as `microsoft.graph.Json` for 2D Excel cell arrays and open JSON values)
    // intentionally omit `"type"` so `utcp` treats them as `any` rather than coercing to string.

    if !desc.is_empty() {
        let cleaned = clean_text(&trim_read_only_repeats(desc), MAX_FIELD_DESC);
        if !cleaned.is_empty() {
            out.insert("description".into(), Value::String(cleaned));
        }
    }

    Value::Object(out)
}

fn extract_placeholders(url: &str) -> Vec<String> {
    let re = Regex::new(r"(^|[^$])\{([A-Za-z0-9_.$-]+)\}").unwrap();
    let mut out = Vec::new();
    for cap in re.captures_iter(url) {
        let name = cap[2].to_string();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn normalize_param_schema(doc: &Value, param: &Value) -> (String, bool, Value) {
    let p = deref(doc, param);
    let name = p
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let loc = p.get("in").and_then(Value::as_str).unwrap_or("query");
    let required = loc == "path" || p.get("required") == Some(&Value::Bool(true));
    let raw_desc = p.get("description").and_then(Value::as_str).unwrap_or("");
    let schema = p.get("schema").map(|s| deref(doc, s));

    // OData comma-separated list options ($select, $expand, $orderby) are friendlier as strings.
    let is_odata_csv = matches!(name.as_str(), "$select" | "$expand" | "$orderby");
    let typ = if is_odata_csv {
        "string"
    } else {
        schema
            .and_then(|s| s.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("string")
    };

    let desc = if is_odata_csv && !raw_desc.is_empty() {
        format!(
            "{} (comma-separated).",
            clean_text(raw_desc, MAX_FIELD_DESC).trim_end_matches('.')
        )
    } else if !raw_desc.is_empty() {
        clean_text(raw_desc, MAX_FIELD_DESC)
    } else if loc == "path" {
        format!("Target {name} identifier.")
    } else {
        format!("Query option {name}.")
    };

    let mut prop = Map::new();
    prop.insert("type".into(), Value::String(typ.to_string()));
    prop.insert("description".into(), Value::String(desc));
    (name, required, Value::Object(prop))
}

fn build_tool(doc: &Value, spec: &ToolSpec) -> Result<Value> {
    let mut props: Map<String, Value> = Map::new();
    let mut required: Vec<String> = Vec::new();
    let mut has_query_params = false;
    let mut is_pageable = false;

    let (url_path, oa_op, overlay_body_schema, overlay_resp_schema, overlay_collection) =
        match &spec.source {
            ToolSource::OpenApi { path, url_override } => {
                let Some(path_item) = doc.get("paths").and_then(|p| p.get(*path)) else {
                    return err(format!(
                        "{}.{}: path '{}' missing from sliced OpenAPI document",
                        spec.manual, spec.name, path
                    ));
                };
                let method_lc = spec.method.to_ascii_lowercase();
                let Some(op) = path_item.get(&method_lc) else {
                    return err(format!(
                        "{}.{}: method {} missing on OpenAPI path '{}'",
                        spec.manual, spec.name, spec.method, path
                    ));
                };
                for arr_owner in [path_item, op] {
                    if let Some(params) = arr_owner.get("parameters").and_then(Value::as_array) {
                        for raw_p in params {
                            let p = deref(doc, raw_p);
                            let loc = p.get("in").and_then(Value::as_str).unwrap_or("query");
                            let pname = p.get("name").and_then(Value::as_str).unwrap_or("");
                            if pname.is_empty() {
                                continue;
                            }
                            if loc == "header" && !spec.header_fields.contains(&pname) {
                                continue;
                            }
                            if loc == "query" {
                                // Skip $format on binary download tools unless explicitly overlaid.
                                if spec.answer_format == AnswerFormat::BinaryFile
                                    && pname == "$format"
                                {
                                    continue;
                                }
                                has_query_params = true;
                            }
                            let (name, is_req, p_schema) = normalize_param_schema(doc, p);
                            props.insert(name.clone(), p_schema);
                            if is_req && !required.contains(&name) {
                                required.push(name);
                            }
                        }
                    }
                }
                if op.get("x-ms-pageable").is_some() {
                    is_pageable = true;
                }
                (url_override.unwrap_or(*path), Some(op), None, None, false)
            }
            ToolSource::Overlay {
                url_path,
                body_schema,
                response_schema,
                is_collection,
            } => (
                *url_path,
                None,
                *body_schema,
                *response_schema,
                *is_collection,
            ),
        };

    if overlay_collection {
        is_pageable = true;
    }

    if is_pageable && spec.method == "GET" && !props.contains_key("$skiptoken") {
        has_query_params = true;
        props.insert(
            "$skiptoken".into(),
            json!({
                "type": "string",
                "description": "Continuation token from a previous page's @odata.nextLink."
            }),
        );
    }

    // Request body handling
    let mut body_field: Option<&'static str> = None;
    let mut body_type: Option<&'static str> = None;

    match spec.body_kind {
        BodyKind::None => {}
        BodyKind::FileUpload => {
            body_type = Some("file");
            body_field = Some("body");
            props.insert(
                "body".into(),
                json!({
                    "type": "object",
                    "description": "Local file to upload: pass {\"file\": \"<local-path>\"}.",
                    "properties": {
                        "file": {
                            "type": "string",
                            "description": "Path to the local file whose bytes will be streamed."
                        }
                    },
                    "required": ["file"]
                }),
            );
            if !required.contains(&"body".to_string()) {
                required.push("body".into());
            }
        }
        BodyKind::HtmlText => {
            body_type = Some("text");
            body_field = Some("body");
        }
        BodyKind::WrappedJson => {
            body_field = Some("body");
        }
        BodyKind::Json => {
            let body_schema_val = if let Some(op) = oa_op {
                op.get("requestBody")
                    .map(|rb| deref(doc, rb))
                    .and_then(|rb| rb.get("content"))
                    .and_then(|c| c.get("application/json"))
                    .and_then(|m| m.get("schema"))
            } else if let Some(s_name) = overlay_body_schema {
                doc.get("components")
                    .and_then(|c| c.get("schemas"))
                    .and_then(|s| s.get(s_name))
            } else {
                None
            };

            if let Some(bs) = body_schema_val {
                let mut visited = BTreeSet::new();
                let shaped = shape_schema(doc, bs, INPUT_DEPTH, true, &mut visited);
                if has_query_params {
                    body_field = Some("body");
                    props.insert("body".into(), shaped);
                    if !required.contains(&"body".to_string()) {
                        required.push("body".into());
                    }
                } else if let Some(b_props) = shaped.get("properties").and_then(Value::as_object) {
                    for (k, v) in b_props {
                        if !props.contains_key(k) {
                            props.insert(k.clone(), v.clone());
                        }
                    }
                    if let Some(b_req) = shaped.get("required").and_then(Value::as_array) {
                        for r in b_req.iter().filter_map(Value::as_str) {
                            if !required.contains(&r.to_string()) {
                                required.push(r.to_string());
                            }
                        }
                    }
                } else {
                    body_field = Some("body");
                    props.insert("body".into(), shaped);
                }
            }
        }
    }

    // Apply explicit parameter overrides / additions
    for ep in spec.extra_params {
        props.insert(
            ep.name.to_string(),
            json!({
                "type": ep.kind,
                "description": ep.description,
            }),
        );
        if ep.required && !required.contains(&ep.name.to_string()) {
            required.push(ep.name.to_string());
        }
    }
    for &rh in spec.required_headers {
        if !required.contains(&rh.to_string()) {
            required.push(rh.to_string());
        }
    }

    let full_url = format!("{BASE_URL}{url_path}");
    for ph in extract_placeholders(&full_url) {
        if !props.contains_key(&ph) {
            props.insert(
                ph.clone(),
                json!({
                    "type": "string",
                    "description": format!("Target {ph} identifier."),
                }),
            );
        }
        if !required.contains(&ph) {
            required.push(ph);
        }
    }

    // Outputs schema
    let outputs = match spec.answer_format {
        AnswerFormat::BinaryFile => json!({
            "type": "object",
            "description": FILE_ANSWER,
            "properties": {
                "type": { "type": "string" },
                "path": { "type": "string" },
                "mime_type": { "type": "string" },
                "bytes": { "type": "integer" },
                "filename": { "type": "string" }
            }
        }),
        AnswerFormat::Text => json!({
            "type": "string",
            "description": "HTML document content."
        }),
        AnswerFormat::Auto => {
            if let Some(op) = oa_op {
                let responses = op.get("responses");
                let ok_resp = responses
                    .and_then(|r| {
                        r.get("2XX")
                            .or_else(|| r.get("200"))
                            .or_else(|| r.get("201"))
                    })
                    .map(|v| deref(doc, v));
                if let Some(resp_schema) = ok_resp
                    .and_then(|r| r.get("content"))
                    .and_then(|c| c.get("application/json"))
                    .and_then(|m| m.get("schema"))
                {
                    let mut visited = BTreeSet::new();
                    shape_schema(doc, resp_schema, OUTPUT_DEPTH, false, &mut visited)
                } else {
                    json!({ "type": "null", "description": NO_CONTENT })
                }
            } else if let Some(s_name) = overlay_resp_schema {
                let s_node = doc
                    .get("components")
                    .and_then(|c| c.get("schemas"))
                    .and_then(|s| s.get(s_name))
                    .ok_or_else(|| {
                        GenerateError(format!(
                            "{}.{}: schema '{s_name}' missing from OpenAPI components",
                            spec.manual, spec.name
                        ))
                    })?;
                let mut visited = BTreeSet::new();
                let item_shape = shape_schema(doc, s_node, OUTPUT_DEPTH, false, &mut visited);
                if overlay_collection {
                    json!({
                        "type": "object",
                        "properties": {
                            "@odata.nextLink": { "type": "string" },
                            "value": { "type": "array", "items": item_shape }
                        }
                    })
                } else {
                    item_shape
                }
            } else {
                json!({ "type": "null", "description": NO_CONTENT })
            }
        }
    };

    // Description & tags
    let is_write = is_write_tool(spec);
    let mut desc = String::new();
    if is_write && !spec.tested_write {
        desc.push_str(UNTESTED);
        desc.push(' ');
    }
    desc.push_str(spec.summary);
    if let Some((_, _, words)) = crate::config::PEOPLE_WORDS
        .iter()
        .find(|(m, t, _)| *m == spec.manual && *t == spec.name)
    {
        desc.push(' ');
        desc.push_str(words);
    }
    if spec.method == "DELETE" {
        desc.push(' ');
        desc.push_str(DELETE_NOTE);
    }
    if is_pageable && spec.method == "GET" {
        desc.push_str(" Paged responses return \"@odata.nextLink\"; pass its $skiptoken to fetch the next page.");
    }

    let mut tags: Vec<Value> = vec![json!("microsoft-graph"), json!("m365")];
    for &t in spec.tags {
        if !tags.iter().any(|x| x.as_str() == Some(t)) {
            tags.push(Value::String(t.to_string()));
        }
    }
    if is_write && !spec.tested_write {
        tags.push(json!("untested"));
    }

    let mut headers = Map::new();
    headers.insert(
        "Authorization".into(),
        json!(format!("Bearer ${{{TOKEN_VAR}}}")),
    );
    for &(hk, hv) in spec.static_headers {
        headers.insert(hk.to_string(), Value::String(hv.to_string()));
    }

    let mut template = Map::new();
    template.insert("call_template_type".into(), json!("http"));
    template.insert("http_method".into(), json!(spec.method));
    template.insert("url".into(), json!(full_url));
    template.insert("headers".into(), Value::Object(headers));
    if !spec.header_fields.is_empty() {
        template.insert(
            "header_fields".into(),
            Value::Array(
                spec.header_fields
                    .iter()
                    .map(|s| Value::String((*s).to_string()))
                    .collect(),
            ),
        );
    }
    if let Some(bt) = body_type {
        template.insert("body_type".into(), json!(bt));
    }
    if let Some(bf) = body_field {
        template.insert("body_field".into(), json!(bf));
    }

    let mut inputs = Map::new();
    inputs.insert("type".into(), json!("object"));
    inputs.insert("properties".into(), Value::Object(props));
    inputs.insert(
        "required".into(),
        Value::Array(required.into_iter().map(Value::String).collect()),
    );

    Ok(json!({
        "name": spec.name,
        "description": desc,
        "tags": tags,
        "inputs": Value::Object(inputs),
        "outputs": outputs,
        "tool_call_template": Value::Object(template),
    }))
}

pub fn generate(raw_yaml: &[u8], config: &Config, pins: &Pins) -> Result<Generated> {
    if pins.api_version != API_VERSION {
        return err(format!(
            "pins api_version is '{}', expected '{API_VERSION}'",
            pins.api_version
        ));
    }

    for m in &config.manuals {
        let len = m.hint.chars().count();
        if len == 0 || len > UTCP_MAX_HINT_CHARS {
            return err(format!(
                "manual '{}' hint length {} exceeds {UTCP_MAX_HINT_CHARS}",
                m.name, len
            ));
        }
    }

    let idx = index_yaml(raw_yaml).map_err(GenerateError)?;
    let mut wanted_paths = BTreeSet::new();
    let mut seed_schemas = BTreeSet::new();

    for t in &config.tools {
        if config.read_only && is_write_tool(t) {
            continue;
        }
        match &t.source {
            ToolSource::OpenApi { path, .. } => {
                wanted_paths.insert((*path).to_string());
            }
            ToolSource::Overlay {
                body_schema,
                response_schema,
                ..
            } => {
                if let Some(bs) = body_schema {
                    seed_schemas.insert((*bs).to_string());
                }
                if let Some(rs) = response_schema {
                    seed_schemas.insert((*rs).to_string());
                }
            }
        }
    }

    let sliced_doc = parse_subset(&idx, &wanted_paths, &seed_schemas).map_err(GenerateError)?;

    let mut by_manual: IndexMap<String, Vec<Value>> = IndexMap::new();
    for m in &config.manuals {
        by_manual.insert(m.name.to_string(), Vec::new());
    }

    let mut seen_names: BTreeSet<(String, String)> = BTreeSet::new();
    let mut report_tools = Vec::new();
    let mut omitted_read_only = 0usize;
    let mut overlay_count = 0usize;

    let mut read_scopes_by_manual: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut write_scopes_by_manual: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for spec in &config.tools {
        if !by_manual.contains_key(spec.manual) {
            return err(format!(
                "tool '{}' references unknown manual '{}'",
                spec.name, spec.manual
            ));
        }
        if !seen_names.insert((spec.manual.to_string(), spec.name.to_string())) {
            return err(format!(
                "duplicate tool name '{}.{}'",
                spec.manual, spec.name
            ));
        }
        if config.read_only && is_write_tool(spec) {
            omitted_read_only += 1;
            continue;
        }
        if matches!(spec.source, ToolSource::Overlay { .. }) {
            overlay_count += 1;
        }

        let scope_bucket = if is_write_tool(spec) {
            write_scopes_by_manual
                .entry(spec.manual.to_string())
                .or_default()
        } else {
            read_scopes_by_manual
                .entry(spec.manual.to_string())
                .or_default()
        };
        for &sc in spec.scopes {
            scope_bucket.insert(sc.to_string());
        }

        let tool_json = build_tool(&sliced_doc, spec)?;
        report_tools.push(json!({
            "manual": spec.manual,
            "name": spec.name,
            "method": spec.method,
            "write": is_write_tool(spec),
            "tested_write": spec.tested_write,
            "overlay": matches!(spec.source, ToolSource::Overlay { .. }),
            "scopes": spec.scopes,
        }));
        by_manual.get_mut(spec.manual).unwrap().push(tool_json);
    }

    let mut manuals = IndexMap::new();
    let mut manual_counts = Map::new();
    for m in &config.manuals {
        let tools = by_manual.swap_remove(m.name).unwrap_or_default();
        manual_counts.insert(m.name.to_string(), json!(tools.len()));
        manuals.insert(
            m.name.to_string(),
            json!({
                "utcp_version": "1.0.0",
                "manual_version": env!("CARGO_PKG_VERSION"),
                "description": format!(
                    "{} (Microsoft Graph REST API {}, source commit {}).",
                    m.title,
                    API_VERSION,
                    &pins.commit[..pins.commit.len().min(12)]
                ),
                "x_source": pins.source_json(),
                "tools": tools,
            }),
        );
    }

    let mut scopes_md = String::from(
        "# Microsoft Graph Delegated Scopes (`ms-graph-manuals`)\n\n\
         All generated manuals read `${MSGRAPH_TOKEN}` by default. In `utcp`, you can override a single\n\
         manual's token by configuring `<MANUAL_UPPER>_MSGRAPH_TOKEN` (for example\n\
         `MSGRAPH_ONENOTE_MSGRAPH_TOKEN` in `oauth.toml`).\n\n\
         | Manual | Read scopes (any sufficient option per endpoint) | Additional write scopes |\n\
         | --- | --- | --- |\n",
    );
    for m in &config.manuals {
        let r = read_scopes_by_manual
            .get(m.name)
            .map(|s| s.iter().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_else(|| "—".into());
        let w = write_scopes_by_manual
            .get(m.name)
            .map(|s| s.iter().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_else(|| "—".into());
        scopes_md.push_str(&format!("| `{}` | {} | {} |\n", m.name, r, w));
    }

    let excluded_json: Vec<Value> = config
        .excluded_groups
        .iter()
        .map(|g| json!({ "paths": g.prefix, "reason": g.reason }))
        .collect();

    let report = json!({
        "generator_version": env!("CARGO_PKG_VERSION"),
        "api_version": API_VERSION,
        "source": pins.source_json(),
        "openapi_total_paths": idx.total_paths,
        "selected_openapi_paths": wanted_paths.len(),
        "overlay_tools": overlay_count,
        "read_only": config.read_only,
        "omitted_writes_in_read_only": omitted_read_only,
        "total_tools": report_tools.len(),
        "manual_tool_counts": manual_counts,
        "tools": report_tools,
        "excluded": excluded_json,
    });

    Ok(Generated {
        manuals,
        report,
        scopes_markdown: scopes_md,
    })
}
