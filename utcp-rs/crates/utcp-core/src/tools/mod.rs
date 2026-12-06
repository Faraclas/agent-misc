use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Minimal JSON Schema-like description for tool inputs/outputs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInputOutputSchema {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<HashMap<String, serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<HashMap<String, serde_json::Value>>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

/// Canonical tool definition used by UTCP transports and repositories.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub description: String,
    #[serde(deserialize_with = "schema_with_refs_inlined")]
    pub inputs: ToolInputOutputSchema,
    #[serde(deserialize_with = "schema_with_refs_inlined")]
    pub outputs: ToolInputOutputSchema,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average_response_size: Option<i64>,
    #[serde(rename = "tool_provider", skip_serializing_if = "Option::is_none")]
    pub provider: Option<serde_json::Value>,
    /// MCP tool annotations (`title`, `readOnlyHint`, `destructiveHint`, ...) as the server sent them; only a JSON
    /// object is kept (see [`object_annotations`]). Not part of upstream rs-utcp's `Tool` (issues/025).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<serde_json::Value>,
}

/// `annotations` to keep: the whole value when it is a JSON object (unknown hints survive), else `None`.
pub fn object_annotations(value: Option<serde_json::Value>) -> Option<serde_json::Value> {
    value.filter(serde_json::Value::is_object)
}

/// A tool's `inputs` or `outputs` as any manual gives them, with local `$ref`s inlined ([`inline_local_refs`])
/// before the `$defs` they point into are dropped with the other keywords [`ToolInputOutputSchema`] doesn't keep.
fn schema_with_refs_inlined<'de, D>(deserializer: D) -> Result<ToolInputOutputSchema, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = serde_json::Value::deserialize(deserializer)?;
    serde_json::from_value(inline_local_refs(raw)).map_err(serde::de::Error::custom)
}

/// Most `$ref`s followed one inside another on one path before the rest is left as it is (a guard against chains
/// that never end).
const MAX_REF_DEPTH: usize = 32;

/// `schema` with its local `$ref`s (`#/$defs/Name`, `#/definitions/Name`, any `#/...` pointer into `schema`)
/// replaced by what they point to, so the saved schema needs no `$defs`: MCP servers built with Pydantic and the
/// like put every nested object there, and [`ToolInputOutputSchema`] keeps only the usual keywords. A `$ref`'s
/// sibling keywords (JSON Schema 2020-12: `description`, `readOnly`, ...) win over the target's. A reference met
/// again inside its own expansion becomes a short note instead; other references are left as they are.
pub fn inline_local_refs(mut schema: serde_json::Value) -> serde_json::Value {
    fn has_ref(node: &serde_json::Value) -> bool {
        match node {
            serde_json::Value::Object(map) => map.contains_key("$ref") || map.values().any(has_ref),
            serde_json::Value::Array(items) => items.iter().any(has_ref),
            _ => false,
        }
    }
    fn expand(
        node: &serde_json::Value,
        root: &serde_json::Value,
        active: &mut Vec<String>,
    ) -> serde_json::Value {
        use serde_json::Value;
        match node {
            Value::Object(map) => {
                let local = map
                    .get("$ref")
                    .and_then(Value::as_str)
                    .filter(|r| r.starts_with("#/") || *r == "#");
                if let Some(reference) = local {
                    let target = if active.iter().any(|a| a == reference) {
                        Some(crate::openapi::recursive_ref_placeholder(reference))
                    } else if active.len() >= MAX_REF_DEPTH {
                        None
                    } else {
                        root.pointer(&reference[1..]).map(|target| {
                            active.push(reference.to_string());
                            let out = expand(target, root, active);
                            active.pop();
                            out
                        })
                    };
                    if let Some(Value::Object(mut merged)) = target {
                        for (k, v) in map {
                            if k != "$ref" {
                                merged.insert(k.clone(), expand(v, root, active));
                            }
                        }
                        merged.remove("$defs");
                        merged.remove("definitions");
                        return Value::Object(merged);
                    }
                }
                Value::Object(
                    map.iter()
                        .map(|(k, v)| (k.clone(), expand(v, root, active)))
                        .collect(),
                )
            }
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| expand(v, root, active)).collect())
            }
            other => other.clone(),
        }
    }
    if !has_ref(&schema) {
        if let Some(obj) = schema.as_object_mut() {
            obj.remove("$defs");
            obj.remove("definitions");
        }
        return schema;
    }
    let mut body = schema.clone();
    if let Some(obj) = body.as_object_mut() {
        obj.remove("$defs");
        obj.remove("definitions");
    }
    expand(&body, &schema, &mut Vec::new())
}

/// Strategy abstraction used to search tools by query string.
#[async_trait]
pub trait ToolSearchStrategy: Send + Sync {
    /// Return tools matching the query string, limited to `limit` results when non-zero.
    async fn search_tools(&self, query: &str, limit: usize) -> Result<Vec<Tool>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn local_refs_are_inlined_with_their_siblings_winning() {
        let schema = json!({
            "type": "object",
            "properties": {
                "action": {"$ref": "#/$defs/Action", "description": "What to do.", "readOnly": true},
                "labels": {"type": "array", "items": {"$ref": "#/definitions/Label"}}
            },
            "$defs": {"Action": {"type": "object", "description": "An action.", "properties": {
                "label": {"$ref": "#/definitions/Label"}
            }}},
            "definitions": {"Label": {"type": "string", "pattern": "^L"}}
        });
        assert_eq!(
            inline_local_refs(schema),
            json!({
                "type": "object",
                "properties": {
                    "action": {"type": "object", "description": "What to do.", "readOnly": true, "properties": {
                        "label": {"type": "string", "pattern": "^L"}
                    }},
                    "labels": {"type": "array", "items": {"type": "string", "pattern": "^L"}}
                }
            })
        );
    }

    #[test]
    fn a_recursive_ref_stops_and_other_refs_stay() {
        let schema = json!({
            "type": "object",
            "properties": {
                "root": {"$ref": "#/$defs/Node"},
                "remote": {"$ref": "https://example.com/schema.json"},
                "missing": {"$ref": "#/$defs/Nowhere"},
                "definitions": {"type": "string"}
            },
            "$defs": {"Node": {"type": "object", "properties": {
                "children": {"type": "array", "items": {"$ref": "#/$defs/Node"}}
            }}}
        });
        let out = inline_local_refs(schema);
        let props = &out["properties"];
        assert_eq!(
            props["root"]["properties"]["children"]["items"]["description"],
            json!("Recursive: the same schema as `Node` above, not expanded again.")
        );
        assert_eq!(
            props["remote"],
            json!({"$ref": "https://example.com/schema.json"})
        );
        assert_eq!(props["missing"], json!({"$ref": "#/$defs/Nowhere"}));
        assert_eq!(
            props["definitions"],
            json!({"type": "string"}),
            "a field named `definitions` stays"
        );
        assert!(out.get("$defs").is_none());
    }

    #[test]
    fn a_manual_tool_with_defs_keeps_its_nested_fields() {
        let tool: Tool = serde_json::from_value(json!({
            "name": "t",
            "description": "",
            "inputs": {
                "type": "object",
                "properties": {"criteria": {"$ref": "#/$defs/C"}},
                "$defs": {"C": {"type": "object", "properties": {"from": {"type": "string"}}}}
            },
            "outputs": {"type": "object"},
            "tags": []
        }))
        .unwrap();
        assert_eq!(
            tool.inputs.properties.unwrap()["criteria"],
            json!({"type": "object", "properties": {"from": {"type": "string"}}})
        );
    }
}
