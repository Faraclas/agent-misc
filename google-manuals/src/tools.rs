//! `google-tools.json`: the tools google-manuals was reviewed against, embedded at build time. Each tool has its
//! `readOnlyHint` and the scopes Google lists for it (any one of them is enough).

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::config::{Product, PRODUCTS};

/// The file built into the binary.
pub const BUILT_IN: &str = include_str!("../google-tools.json");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolInfo {
    pub read_only: bool,
    /// Short scope names (`gmail.readonly`), sorted.
    pub scopes: Vec<String>,
}

/// One server's tools by name.
pub type ServerTools = BTreeMap<String, ToolInfo>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed {
    /// When the tools were last compared with Google's servers (`YYYY-MM-DD`).
    pub checked: String,
    /// Per product name.
    pub servers: BTreeMap<String, ServerTools>,
}

impl Reviewed {
    pub fn built_in() -> Reviewed {
        Reviewed::parse(BUILT_IN).expect("google-tools.json is valid (a test checks it)")
    }

    pub fn parse(text: &str) -> Result<Reviewed, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let checked = v["checked"]
            .as_str()
            .ok_or("no \"checked\" date")?
            .to_string();
        let mut servers = BTreeMap::new();
        for (product, server) in v["servers"].as_object().ok_or("no \"servers\"")? {
            let mut tools = ServerTools::new();
            for (name, t) in server["tools"]
                .as_object()
                .ok_or_else(|| format!("{product}: no \"tools\""))?
            {
                let scopes = t["scopes"]
                    .as_array()
                    .ok_or_else(|| format!("{product}.{name}: no \"scopes\""))?
                    .iter()
                    .map(|s| s.as_str().map(String::from))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| format!("{product}.{name}: a scope is not a string"))?;
                let read_only = t["read_only"]
                    .as_bool()
                    .ok_or_else(|| format!("{product}.{name}: no \"read_only\""))?;
                tools.insert(name.clone(), ToolInfo { read_only, scopes });
            }
            servers.insert(product.clone(), tools);
        }
        Ok(Reviewed { checked, servers })
    }

    /// The file's text: `servers` in [`PRODUCTS`] order, each with its URL.
    pub fn to_json(&self) -> Value {
        let mut servers = serde_json::Map::new();
        for p in &PRODUCTS {
            let Some(tools) = self.servers.get(p.name) else {
                continue;
            };
            let tools: serde_json::Map<String, Value> = tools
                .iter()
                .map(|(name, t)| {
                    (
                        name.clone(),
                        json!({"read_only": t.read_only, "scopes": t.scopes}),
                    )
                })
                .collect();
            servers.insert(p.name.into(), json!({"url": url(p), "tools": tools}));
        }
        json!({
            "_about": "The Google Workspace MCP tools google-manuals was reviewed against: each tool's readOnlyHint and \
                       the OAuth scopes Google lists for it (any one is enough; from \
                       /.well-known/oauth-protected-resource/<tool>). `google-manuals check` compares Google's servers \
                       with this file; `check --write` rewrites it (maintainers).",
            "checked": self.checked,
            "servers": servers,
        })
    }
}

/// The server's MCP endpoint (`/mcp/v1`, the one with approvals; `/mcp/v1self` has fewer tools).
pub fn url(p: &Product) -> String {
    match p.name {
        "people" => "https://people.googleapis.com/mcp/v1".to_string(),
        name => format!("https://{name}mcp.googleapis.com/mcp/v1"),
    }
}

/// Why `scopes` (a product's sign-in scopes) don't let `tool` run, or `None` when one of its scopes is among them.
pub fn uncovered(tool: &ToolInfo, scopes: &[&str]) -> Option<String> {
    if tool.scopes.iter().any(|s| scopes.contains(&s.as_str())) {
        None
    } else {
        Some(format!("needs one of: {}", tool.scopes.join(", ")))
    }
}
