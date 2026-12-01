//! A tool's `outputs`: an outline of its JSON answer, so an agent sees the answer's fields in `utcp schema` and can
//! keep only those it needs (`--fields`, `--where`) on its first call.
//!
//! The format is shared with utcp's OpenAPI importer and github-manuals:
//! - the answer's `type`;
//! - for an object, `properties` with each top-level field's `type` (with `format`, and `items.type` for a list);
//! - for the answer's list, the one utcp's `--fields` and `--where` pick (a root list, else the `value`, `items`,
//!   `results` or `data` list, else the only list of objects), `items.properties` with each item field's `type`
//!   (and `format`), one level;
//! - deeper objects are `{"type": "object"}`.
//!
//! Azure DevOps sends a list answer as `{"count": n, "value": [...]}` and a dictionary as `{"count": n, "value":
//! {...}}`; the spec describes only the list or dictionary. The outline shows what is sent. Both client libraries read
//! these answers through that wrapper (Go `UnmarshalCollectionBody`, Node `formatResponse(..., true)`), and every
//! other answer as it is.

use serde_json::{json, Map, Value};

use crate::generate::{resolve_ref, GenerateError, SCHEMA_FORMATS};
use crate::text::sorted_map;

type Result<T> = std::result::Result<T, GenerateError>;

/// The keys utcp looks for first when it picks an answer's list (`list_key` in utcp-core).
const LIST_KEYS: [&str; 4] = ["value", "items", "results", "data"];

/// A schema with its `$ref`s followed and its `allOf` parts merged. Properties stay unresolved.
#[derive(Default)]
struct Shape {
    ty: Option<String>,
    format: Option<String>,
    /// Own properties win over those of `allOf` parts.
    properties: Map<String, Value>,
    items: Option<Value>,
    /// An object of names to values (`additionalProperties`), without fixed properties.
    map: bool,
}

impl Shape {
    fn is_object(&self) -> bool {
        self.ty.as_deref() == Some("object")
    }
}

fn shape(spec: &Value, schema: &Value, seen: &mut Vec<String>) -> Result<Shape> {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let (name, target) = resolve_ref(spec, reference)?;
        if seen.contains(&name) {
            return Ok(Shape {
                ty: Some("object".into()),
                ..Shape::default()
            });
        }
        seen.push(name);
        let out = shape(spec, target, seen);
        seen.pop();
        return out;
    }
    let mut out = Shape::default();
    for part in schema
        .get("allOf")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let part = shape(spec, part, seen)?;
        out.properties.extend(part.properties);
    }
    if let Some(props) = schema.get("properties").and_then(Value::as_object) {
        for (name, prop) in props {
            out.properties.insert(name.clone(), prop.clone());
        }
    }
    let extra = schema
        .get("additionalProperties")
        .is_some_and(|a| a.is_object() || a == &Value::Bool(true));
    out.ty = match schema.get("type").and_then(Value::as_str) {
        Some(t) => Some(t.to_string()),
        None if !out.properties.is_empty() || extra => Some("object".into()),
        // An enum without a type is a string enum in these specs.
        None if schema.get("enum").is_some() => Some("string".into()),
        None => None,
    };
    out.format = schema
        .get("format")
        .and_then(Value::as_str)
        .filter(|f| SCHEMA_FORMATS.contains(f))
        .map(String::from);
    out.items = schema.get("items").filter(|i| i.is_object()).cloned();
    out.map = out.is_object() && extra && out.properties.is_empty();
    Ok(out)
}

/// One field: its type, format, and for a list the type of its items. Nothing deeper.
fn field(spec: &Value, schema: &Value) -> Result<Value> {
    let s = shape(spec, schema, &mut Vec::new())?;
    let mut out = Map::new();
    let Some(ty) = &s.ty else {
        return Ok(Value::Object(out));
    };
    out.insert("type".into(), json!(ty));
    if let Some(f) = &s.format {
        out.insert("format".into(), json!(f));
    }
    if ty == "array" {
        if let Some(items) = &s.items {
            let item = shape(spec, items, &mut Vec::new())?;
            if let Some(t) = item.ty {
                out.insert("items".into(), json!({"type": t}));
            }
        }
    }
    Ok(Value::Object(out))
}

fn fields(spec: &Value, s: &Shape) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    for (name, prop) in &s.properties {
        out.insert(name.clone(), field(spec, prop)?);
    }
    Ok(sorted_map(out))
}

/// An answer the spec tells nothing about, or an object without fixed fields.
fn unknown() -> Value {
    json!({"type": "object"})
}

fn object(properties: Map<String, Value>) -> Value {
    if properties.is_empty() {
        return unknown();
    }
    json!({"type": "object", "properties": properties})
}

/// A list: its items' fields when they are objects, else their type.
fn list(spec: &Value, items: Option<&Value>) -> Result<Value> {
    let Some(items) = items else {
        return Ok(json!({"type": "array"}));
    };
    let item = shape(spec, items, &mut Vec::new())?;
    let items = if item.is_object() && !item.properties.is_empty() {
        object(fields(spec, &item)?)
    } else {
        field(spec, items)?
    };
    Ok(json!({"type": "array", "items": items}))
}

/// The field utcp takes as an object answer's list: `value`, `items`, `results` or `data` when it is a list, else the
/// only list of objects.
fn list_key(spec: &Value, s: &Shape) -> Result<Option<String>> {
    let lists: Vec<(&String, Shape)> = s
        .properties
        .iter()
        .map(|(name, prop)| Ok((name, shape(spec, prop, &mut Vec::new())?)))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|(_, p)| p.ty.as_deref() == Some("array"))
        .collect();
    if let Some(key) = LIST_KEYS
        .iter()
        .find(|k| lists.iter().any(|(name, _)| name == *k))
    {
        return Ok(Some(key.to_string()));
    }
    let mut of_objects = Vec::new();
    for (name, p) in &lists {
        if let Some(items) = &p.items {
            if shape(spec, items, &mut Vec::new())?.is_object() {
                of_objects.push(*name);
            }
        }
    }
    Ok(match of_objects.as_slice() {
        [only] => Some(only.to_string()),
        _ => None,
    })
}

/// The outline of an answer described by `schema`, wrapped as `{"count", "value"}` when the service wraps it.
pub(crate) fn outline(spec: &Value, schema: &Value, wrapped: bool) -> Result<Value> {
    let s = shape(spec, schema, &mut Vec::new())?;
    let answer = match s.ty.as_deref() {
        None => unknown(),
        Some("array") => list(spec, s.items.as_ref())?,
        Some("object") if s.map || s.properties.is_empty() => unknown(),
        Some("object") => {
            let mut props = fields(spec, &s)?;
            if let Some(key) = list_key(spec, &s)? {
                let items = shape(spec, &s.properties[&key], &mut Vec::new())?.items;
                props.insert(key, list(spec, items.as_ref())?);
            }
            object(props)
        }
        Some(_) => field(spec, schema)?,
    };
    if !wrapped {
        return Ok(answer);
    }
    Ok(json!({"type": "object", "properties": {"count": {"type": "integer"}, "value": answer}}))
}

/// The schema of an operation's answer: that of its first 2xx response that has one.
fn answer_schema(op: &Value) -> Option<&Value> {
    let responses = op.get("responses")?.as_object()?;
    let mut codes: Vec<&String> = responses.keys().filter(|c| c.starts_with('2')).collect();
    codes.sort();
    codes
        .into_iter()
        .find_map(|c| responses[c].get("schema").filter(|s| s.is_object()))
}

/// The outline of an operation's JSON answer. `replaced` is the answer as the service sends it, where the spec is
/// wrong (config `answer_overrides`). A list or dictionary is wrapped unless the operation says otherwise
/// (`x-azdo-manuals.wrapped`, set for client-library operations from how the library reads the answer).
pub(crate) fn answer(spec: &Value, op: &Value, replaced: Option<&Value>) -> Result<Value> {
    if let Some(schema) = replaced {
        return outline(spec, schema, false);
    }
    let Some(schema) = answer_schema(op) else {
        return Ok(unknown());
    };
    // A file's bytes (`"format": "Stream"`, `"StreamContent"`) on a tool that asks for JSON: the spec describes the
    // file, not the JSON answer.
    let format = schema.get("format").and_then(Value::as_str).unwrap_or("");
    if schema.get("type").and_then(Value::as_str) == Some("string") && format.starts_with("Stream")
    {
        return Ok(unknown());
    }
    let wrapped = match op
        .get("x-azdo-manuals")
        .and_then(|x| x.get("wrapped"))
        .and_then(Value::as_bool)
    {
        Some(w) => w,
        None => {
            let s = shape(spec, schema, &mut Vec::new())?;
            s.ty.as_deref() == Some("array") || s.map
        }
    };
    outline(spec, schema, wrapped)
}
