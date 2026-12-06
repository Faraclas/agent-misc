//! From utcp's imported manual of one server to the google-manuals manual, and the sign-in and approval snippets.
//! No network: `utcp import-mcp` (see [`crate::utcp::import_mcp`]) reads the server; everything here is offline.

use std::collections::BTreeSet;

use serde_json::{json, Map, Value};

use crate::config::{
    Product, NOTES, PRODUCTS, SCOPE_PREFIX, SECRET_VAR, SUMMARIES, TESTED, TOKEN_VAR,
    WORKSPACE_SCOPES,
};
use crate::tools::Reviewed;

/// What to generate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The servers, in [`PRODUCTS`] order.
    pub products: Vec<&'static Product>,
    /// Leave out every tool without `readOnlyHint: true`, and ask for read-only scopes.
    pub read_only: bool,
    /// Add the scopes only Google Workspace accounts have (the organization directory).
    pub workspace: bool,
}

impl Options {
    pub fn all() -> Options {
        Options {
            products: PRODUCTS.iter().collect(),
            read_only: false,
            workspace: false,
        }
    }

    /// `--products gmail,drive` (any order, each once).
    pub fn parse_products(list: &str) -> Result<Vec<&'static Product>, String> {
        let wanted: BTreeSet<&str> = list
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(bad) = wanted.iter().find(|w| crate::config::product(w).is_none()) {
            let known: Vec<&str> = PRODUCTS.iter().map(|p| p.name).collect();
            return Err(format!(
                "unknown product '{bad}' (the products: {})",
                known.join(", ")
            ));
        }
        if wanted.is_empty() {
            return Err("--products is empty".into());
        }
        Ok(PRODUCTS
            .iter()
            .filter(|p| wanted.contains(p.name))
            .collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateError(pub String);

/// One generated manual and what the report says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub manual: Value,
    pub report: Value,
}

fn is_read_only(tool: &Value) -> bool {
    tool["annotations"]["readOnlyHint"] == true
}

/// The manual for `product` from utcp's import of its server (`imported`), and its line in the report.
///
/// Each tool's provider and call template get `Authorization: Bearer ${GOOGLE_WORKSPACE_TOKEN}` (utcp fills it from
/// the sign-in), [`SUMMARIES`] go before the description, a tool not in [`TESTED`] gets `(untested)` and the tag `untested`, and [`NOTES`] are appended.
/// `reviewed` names the tools Google listed when google-manuals was last checked; others are reported as new.
pub fn manual(
    product: &Product,
    imported: &Value,
    reviewed: &Reviewed,
    opts: &Options,
) -> Result<Generated, GenerateError> {
    let err = |why: String| GenerateError(format!("{}: {why}", product.manual));
    let tools = imported["tools"]
        .as_array()
        .ok_or_else(|| err("utcp's import has no tools".into()))?;
    if tools.is_empty() {
        return Err(err("the server listed no tools".into()));
    }
    let known = reviewed.servers.get(product.name);
    let auth = format!("Bearer ${{{TOKEN_VAR}}}");
    let mut out = Vec::new();
    let (mut untested, mut new, mut left_out) = (Vec::new(), Vec::new(), Vec::new());
    for tool in tools {
        let name = tool["name"]
            .as_str()
            .ok_or_else(|| err("a tool has no name".into()))?;
        if opts.read_only && !is_read_only(tool) {
            left_out.push(name.to_string());
            continue;
        }
        let qualified = format!("{}.{name}", product.manual);
        let mut t = tool
            .as_object()
            .cloned()
            .ok_or_else(|| err(format!("tool {name} is not an object")))?;
        for key in ["provider", "tool_call_template"] {
            let block = t
                .get_mut(key)
                .and_then(Value::as_object_mut)
                .ok_or_else(|| err(format!("tool {name} has no {key}")))?;
            let headers = block
                .entry("headers")
                .or_insert_with(|| Value::Object(Map::new()));
            headers
                .as_object_mut()
                .ok_or_else(|| err(format!("tool {name}: {key}.headers is not an object")))?
                .insert("Authorization".into(), Value::String(auth.clone()));
        }
        let mut description = t
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim_end()
            .to_string();
        let mut tags: Vec<Value> = vec![json!("mcp"), json!("google"), json!(product.name)];
        if let Some((_, summary)) = SUMMARIES.iter().find(|(tool, _)| *tool == qualified) {
            description = format!("{summary} {description}");
        }
        if !TESTED.contains(&qualified.as_str()) {
            description = format!("(untested) {description}");
            tags.push(json!("untested"));
            untested.push(name.to_string());
        }
        if let Some((_, note)) = NOTES.iter().find(|(tool, _)| *tool == qualified) {
            description =
                format!("{description}\n\nNote (google-manuals, from live tests): {note}");
        }
        if known.is_some_and(|k| !k.contains_key(name)) {
            new.push(name.to_string());
        }
        t.insert("description".into(), Value::String(description));
        t.insert("tags".into(), Value::Array(tags));
        out.push(Value::Object(t));
    }
    let gone: Vec<String> = known
        .into_iter()
        .flat_map(|k| k.keys())
        .filter(|name| !tools.iter().any(|t| t["name"] == name.as_str()))
        .cloned()
        .collect();
    let protocol = out
        .first()
        .and_then(|t| t["provider"]["protocol"].as_str())
        .unwrap_or("legacy")
        .to_string();
    let manual = json!({
        "manual_version": "1.0.0",
        "utcp_version": "1.0.0",
        "info": {
            "title": format!("{} (Google Workspace MCP server)", product.manual),
            "version": env!("CARGO_PKG_VERSION"),
            "description": format!(
                "Google's {} MCP server ({}), generated by google-manuals {}. Calls need the sign-in profile {TOKEN_VAR} \
                 in utcp's oauth.toml.",
                product.name,
                crate::tools::url(product),
                env!("CARGO_PKG_VERSION")
            ),
        },
        "tools": out,
    });
    let report = json!({
        "url": crate::tools::url(product),
        "protocol": protocol,
        "hint": product.hint,
        "tools": manual["tools"].as_array().map_or(0, Vec::len),
        "untested": untested,
        "left_out_read_only": left_out,
        "new_since_review": new,
        "gone_since_review": gone,
    });
    Ok(Generated { manual, report })
}

/// The scopes the sign-in profile asks for: those of the chosen products (read-only ones with `--read-only`), plus
/// the Workspace-only ones with `--workspace`, each once, as full URLs.
pub fn scopes(opts: &Options) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let full = format!("{SCOPE_PREFIX}{s}");
        if !out.contains(&full) {
            out.push(full);
        }
    };
    for p in &opts.products {
        let list = if opts.read_only {
            p.read_scopes
        } else {
            p.scopes
        };
        list.iter().for_each(|s| add(s));
        if opts.workspace && p.name == "people" {
            WORKSPACE_SCOPES.iter().for_each(|s| add(s));
        }
    }
    out
}

/// `oauth.toml.snippet`: the sign-in profile to copy into utcp's `oauth.toml`.
pub fn oauth_snippet(opts: &Options) -> String {
    let scopes: Vec<String> = scopes(opts).iter().map(|s| format!("  \"{s}\",")).collect();
    format!(
        "# The sign-in profile for the google_* manuals, written by google-manuals {version}. Copy it into utcp's\n\
         # oauth.toml (utcp doctor shows the config folder), set client_id, then: utcp auth login {TOKEN_VAR}\n\
         # The client: a Desktop app OAuth client of your own Google Cloud project, with \"Use this client for an\n\
         # AI-powered agent\" selected (google-manuals README, \"The sign-in\").\n\
         [profiles.{TOKEN_VAR}]\n\
         issuer = \"https://accounts.google.com\"\n\
         client_id = \"<your client id>.apps.googleusercontent.com\"\n\
         # Google wants the client secret even from a desktop client. Store it as the secret {SECRET_VAR}\n\
         # (utcp's .env or secrets command), or write \"ask\" to type it at each sign-in.\n\
         client_secret = \"${{{SECRET_VAR}}}\"\n\
         redirect_uri = \"http://127.0.0.1\"\n\
         scopes = [\n{}\n]\n",
        scopes.join("\n"),
        version = env!("CARGO_PKG_VERSION"),
    )
}

/// `approvals.toml.snippet`: who answers Google's approval questions.
pub fn approvals_snippet() -> String {
    format!(
        "# Who answers the Google servers' approval questions (\"Allow utcp to use send_message?\"), written by\n\
         # google-manuals {version}. Copy it into utcp's approvals.toml. Without the file utcp asks you in a desktop\n\
         # dialog, which is what \"ask\" says. \"agent\" lets the calling agent answer (ALLOW_ONCE or DENY_ONCE\n\
         # only): for unattended agents you trust with these accounts. See utcp's operating guide, \"Approvals\".\n\
         [rules]\n\
         \"google_*\" = \"ask\"\n",
        version = env!("CARGO_PKG_VERSION"),
    )
}

/// The report: every manual's line, and the options it was generated with.
pub fn report(generated: &[(&Product, Generated)], opts: &Options, reviewed: &Reviewed) -> Value {
    let manuals: Map<String, Value> = generated
        .iter()
        .map(|(p, g)| (p.manual.to_string(), g.report.clone()))
        .collect();
    json!({
        "generator": format!("google-manuals {}", env!("CARGO_PKG_VERSION")),
        "reviewed": reviewed.checked,
        "read_only": opts.read_only,
        "workspace": opts.workspace,
        "scopes": scopes(opts),
        "manuals": manuals,
    })
}
