//! MCP 2026-07-28 ("modern") request building and answer reading, beside the legacy client in
//! `mod.rs`. Modern requests carry their protocol version, client identity and capabilities in
//! every request's `_meta`; there is no `initialize` handshake and no session. Over HTTP the
//! version, the method, the tool name and parameters marked `x-mcp-header` are also mirrored into
//! headers. Spec: <https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning>.

use base64::Engine;
use serde_json::{json, Map, Value};

/// The modern protocol versions utcp speaks, newest first.
pub const MODERN_VERSIONS: &[&str] = &["2026-07-28"];

/// The value of a manual's provider `protocol` for a server that speaks only the legacy protocols.
pub const LEGACY: &str = "legacy";

/// `HeaderMismatch`: HTTP headers do not match the body, or are missing or malformed.
pub const HEADER_MISMATCH: i64 = -32020;
/// `MissingRequiredClientCapability`: the request needs a capability the client did not declare.
pub const MISSING_REQUIRED_CLIENT_CAPABILITY: i64 = -32021;
/// `UnsupportedProtocolVersion`: `data.supported` lists the versions the server speaks.
pub const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;

/// Which protocol era a server speaks, as utcp uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Era {
    /// `initialize` handshake (2024-11-05 over stdio, 2025-03-26 Streamable HTTP).
    Legacy,
    /// Per-request metadata, at this version (one of [`MODERN_VERSIONS`]).
    Modern(String),
}

impl Era {
    /// From a manual's provider `protocol` field. Missing (manuals written before 0.4.0) or
    /// unknown values are legacy, so nothing changes for them.
    pub fn from_field(field: Option<&str>) -> Self {
        match field {
            Some(v) if MODERN_VERSIONS.contains(&v) => Era::Modern(v.to_string()),
            _ => Era::Legacy,
        }
    }

    /// The provider `protocol` field for this era.
    pub fn field(&self) -> String {
        match self {
            Era::Legacy => LEGACY.to_string(),
            Era::Modern(v) => v.clone(),
        }
    }
}

/// Codes only a modern server sends (the spec reserves `-32020` to `-32099` for them).
pub fn is_modern_error_code(code: i64) -> bool {
    (-32099..=-32020).contains(&code)
}

/// The newest version both sides speak, from a server's list of versions.
/// `Some(Legacy)` when it lists only versions before 2026-07-28; `None` when it lists nothing
/// utcp speaks.
pub fn choose_era(supported: &[String]) -> Option<Era> {
    if let Some(v) = MODERN_VERSIONS
        .iter()
        .find(|v| supported.iter().any(|s| s == *v))
    {
        return Some(Era::Modern(v.to_string()));
    }
    supported
        .iter()
        .any(|s| s.as_str() < "2026-07-28")
        .then_some(Era::Legacy)
}

/// What a `server/discover` probe tells about the server's era.
///
/// `Ok(result)` is the probe's JSON-RPC result, `Err(error)` its JSON-RPC error object; any other
/// failure (no answer, an HTTP error without a JSON-RPC body, a timeout) is `None`. A legacy
/// server answers `server/discover` before `initialize` with an implementation-defined error or
/// not at all, so everything that is not recognizably modern is legacy.
pub fn era_from_probe(outcome: Option<Result<&Value, &Value>>) -> Result<Era, String> {
    let versions = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    match outcome {
        Some(Ok(result)) if result.get("supportedVersions").is_some() => {
            let supported = versions(result.get("supportedVersions"));
            choose_era(&supported).ok_or_else(|| unsupported(&supported))
        }
        Some(Err(error))
            if error.get("code").and_then(Value::as_i64) == Some(UNSUPPORTED_PROTOCOL_VERSION) =>
        {
            let supported = versions(error.pointer("/data/supported"));
            choose_era(&supported).ok_or_else(|| unsupported(&supported))
        }
        Some(Err(error))
            if error
                .get("code")
                .and_then(Value::as_i64)
                .is_some_and(is_modern_error_code) =>
        {
            // Modern, and the probe itself was refused for another modern reason: speak the
            // newest modern version and let the real request say more.
            Ok(Era::Modern(MODERN_VERSIONS[0].to_string()))
        }
        _ => Ok(Era::Legacy),
    }
}

fn unsupported(supported: &[String]) -> String {
    format!(
        "the MCP server speaks protocol versions {}; utcp speaks {} and the legacy versions \
         (2024-11-05 to 2025-11-25)",
        if supported.is_empty() {
            "(none listed)".to_string()
        } else {
            supported.join(", ")
        },
        MODERN_VERSIONS.join(", ")
    )
}

/// `clientInfo.name`: `utcp`, plus the calling agent when known (`utcp (Zed)`). Servers show it
/// to the user (Google: "Allow utcp (Zed) to use send_message ..."), so it names who asks.
pub fn client_name(caller: Option<&str>) -> String {
    let agent = match caller.map(str::trim) {
        None | Some("") | Some("terminal") | Some("cli") => return "utcp".to_string(),
        Some("zed") => "Zed",
        Some("vscode") => "VS Code",
        Some("agy") => "Antigravity",
        Some("hermes") => "Hermes",
        Some(other) => other,
    };
    format!("utcp ({agent})")
}

/// The `_meta` every modern request carries.
pub fn request_meta(version: &str, caller: Option<&str>, capabilities: &Value) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientInfo": {
            "name": client_name(caller),
            "version": env!("CARGO_PKG_VERSION"),
        },
        "io.modelcontextprotocol/clientCapabilities": capabilities,
    })
}

/// `params` with the request `_meta` added (keys of an existing `_meta` other than the protocol
/// fields are kept).
pub fn with_meta(params: Value, meta: Value) -> Value {
    let mut params = match params {
        Value::Object(m) => m,
        Value::Null => Map::new(),
        other => return other,
    };
    let mut merged = match params.remove("_meta") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    if let Value::Object(m) = meta {
        merged.extend(m);
    }
    params.insert("_meta".to_string(), Value::Object(merged));
    Value::Object(params)
}

/// A header value as the spec's Value Encoding wants it: as-is when it is plain visible ASCII
/// (spaces and tabs allowed inside), else `=?base64?…?=` of its UTF-8 bytes. A plain value that
/// looks like the sentinel is encoded too, so it can't be mistaken for one.
pub fn header_value(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .bytes()
            .all(|b| b == b' ' || b == b'\t' || (0x21..=0x7e).contains(&b))
        && !value.starts_with([' ', '\t'])
        && !value.ends_with([' ', '\t'])
        && !(value.starts_with("=?base64?") && value.ends_with("?="));
    if plain {
        value.to_string()
    } else {
        format!(
            "=?base64?{}?=",
            base64::engine::general_purpose::STANDARD.encode(value.as_bytes())
        )
    }
}

/// One parameter the tool's schema marks with `x-mcp-header`: its header name part and the path
/// of `properties` keys that leads to it.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderParam {
    pub name: String,
    pub path: Vec<String>,
}

/// The `x-mcp-header` parameters of an input schema, or why the schema's use of it is invalid
/// (then the spec says the tool must be left out of `tools/list`).
pub fn header_params(input_schema: &Value) -> Result<Vec<HeaderParam>, String> {
    let mut found = Vec::new();
    collect_header_params(input_schema, &mut Vec::new(), &mut found)?;
    let mut seen = std::collections::HashSet::new();
    for p in &found {
        if !seen.insert(p.name.to_ascii_lowercase()) {
            return Err(format!(
                "x-mcp-header \"{}\" is used more than once",
                p.name
            ));
        }
    }
    Ok(found)
}

/// Walks a schema reachable from the root through `properties` keys alone.
fn collect_header_params(
    schema: &Value,
    path: &mut Vec<String>,
    found: &mut Vec<HeaderParam>,
) -> Result<(), String> {
    let Some(obj) = schema.as_object() else {
        return Ok(());
    };
    if let Some(value) = obj.get("x-mcp-header") {
        let name = value
            .as_str()
            .ok_or_else(|| "an x-mcp-header value is not a string".to_string())?;
        if path.is_empty() {
            return Err(format!("x-mcp-header \"{name}\" is on the schema root"));
        }
        let at = path.join(".");
        if name.is_empty() || !name.bytes().all(is_tchar) {
            return Err(format!(
                "x-mcp-header \"{name}\" on \"{at}\" is not a valid header name"
            ));
        }
        let ty = obj.get("type").and_then(Value::as_str);
        if !matches!(ty, Some("string" | "integer" | "boolean")) {
            return Err(format!(
                "x-mcp-header \"{name}\" on \"{at}\" is on a parameter of type {}, not string, \
                 integer or boolean",
                ty.unwrap_or("(none)")
            ));
        }
        found.push(HeaderParam {
            name: name.to_string(),
            path: path.clone(),
        });
    }
    for (key, value) in obj {
        match key.as_str() {
            "x-mcp-header" => {}
            "properties" => {
                if let Some(props) = value.as_object() {
                    for (prop, sub) in props {
                        path.push(prop.clone());
                        collect_header_params(sub, path, found)?;
                        path.pop();
                    }
                }
            }
            _ => reject_unreachable(value)?,
        }
    }
    Ok(())
}

/// Anything under `items`, `oneOf`, `$defs`, `if`, ... is not reachable through `properties`
/// alone, so an `x-mcp-header` there is invalid.
fn reject_unreachable(value: &Value) -> Result<(), String> {
    match value {
        Value::Object(obj) => {
            if let Some(Value::String(name)) = obj.get("x-mcp-header") {
                return Err(format!(
                    "x-mcp-header \"{name}\" is not reachable through `properties` alone"
                ));
            }
            obj.values().try_for_each(reject_unreachable)
        }
        Value::Array(items) => items.iter().try_for_each(reject_unreachable),
        _ => Ok(()),
    }
}

fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// `Mcp-Param-*` headers for a call: each `x-mcp-header` parameter that has a non-null value in
/// `args`.
pub fn param_headers(params: &[HeaderParam], args: &Value) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    for p in params {
        let mut v = args;
        let mut present = true;
        for key in &p.path {
            match v.get(key) {
                Some(next) => v = next,
                None => {
                    present = false;
                    break;
                }
            }
        }
        if !present {
            continue;
        }
        let text = match v {
            Value::String(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        headers.push((format!("Mcp-Param-{}", p.name), header_value(&text)));
    }
    headers
}

/// `Accept-Language` from the system locale (`LC_ALL`, `LC_MESSAGES`, `LANG`): `de_DE.UTF-8`
/// becomes `de-DE`. `None` for `C`/`POSIX` or when unset. Servers localize their prompts with it.
pub fn accept_language() -> Option<String> {
    let raw = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.trim().is_empty())?;
    language_tag(&raw)
}

fn language_tag(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next()?.trim();
    if base.is_empty() || base.eq_ignore_ascii_case("C") || base.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    let tag = base.replace('_', "-");
    tag.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        .then_some(tag)
}

/// A modern result as the agent sees it: without the protocol plumbing `resultType: "complete"`
/// and `_meta["io.modelcontextprotocol/serverInfo"]` (an empty `_meta` goes too). Other `_meta`
/// keys stay; servers put useful detail there (Google: `google.com/error`).
pub fn clean_result(mut result: Value) -> Value {
    if let Some(obj) = result.as_object_mut() {
        if obj.get("resultType").and_then(Value::as_str) == Some("complete") {
            obj.remove("resultType");
        }
        let empty_meta = match obj.get_mut("_meta").and_then(Value::as_object_mut) {
            Some(meta) => {
                meta.remove("io.modelcontextprotocol/serverInfo");
                meta.is_empty()
            }
            None => false,
        };
        if empty_meta {
            obj.remove("_meta");
        }
    }
    result
}

/// A readable error for a JSON-RPC error a modern server sent.
pub fn describe_error(error: &Value) -> String {
    let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("(no message)");
    match code {
        MISSING_REQUIRED_CLIENT_CAPABILITY => {
            let caps = error
                .pointer("/data/requiredCapabilities")
                .map(Value::to_string)
                .unwrap_or_else(|| "(not listed)".to_string());
            format!(
                "the MCP server needs a client capability utcp did not offer for this call: {caps} \
                 ({message})"
            )
        }
        HEADER_MISMATCH => format!(
            "the MCP server refused the request headers ({message}); the tool's definition may \
             have changed: run `utcp refresh <manual>`"
        ),
        _ => format!("MCP error: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn era_field_round_trips_and_defaults_to_legacy() {
        assert_eq!(Era::from_field(None), Era::Legacy);
        assert_eq!(Era::from_field(Some("legacy")), Era::Legacy);
        assert_eq!(Era::from_field(Some("2099-01-01")), Era::Legacy);
        let modern = Era::from_field(Some("2026-07-28"));
        assert_eq!(modern, Era::Modern("2026-07-28".into()));
        assert_eq!(modern.field(), "2026-07-28");
        assert_eq!(Era::Legacy.field(), "legacy");
    }

    #[test]
    fn probe_outcomes_decide_the_era_as_the_spec_says() {
        // Google's answer (2026-12-05): a dual-era server.
        let google = json!({"resultType": "complete", "supportedVersions":
            ["2025-03-26", "2025-11-25", "2026-07-28", "2024-11-05", "2025-06-18"],
            "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "public"});
        assert_eq!(
            era_from_probe(Some(Ok(&google))),
            Ok(Era::Modern("2026-07-28".into()))
        );
        // A legacy server: method not found, invalid params, anything else, or nothing.
        for code in [-32601, -32602, -32600, -32000, -32002] {
            let e = json!({"code": code, "message": "x"});
            assert_eq!(era_from_probe(Some(Err(&e))), Ok(Era::Legacy), "{code}");
        }
        assert_eq!(era_from_probe(None), Ok(Era::Legacy));
        // A result that is not a DiscoverResult (a lax legacy server) is legacy.
        assert_eq!(era_from_probe(Some(Ok(&json!({})))), Ok(Era::Legacy));
        // Modern but not our version: use one it lists, or say what it speaks.
        let unsupported = json!({"code": -32022, "message": "Unsupported protocol version",
            "data": {"supported": ["2026-07-28", "2025-11-25"], "requested": "2026-07-28"}});
        assert_eq!(
            era_from_probe(Some(Err(&unsupported))),
            Ok(Era::Modern("2026-07-28".into()))
        );
        let future = json!({"code": -32022, "message": "Unsupported protocol version",
            "data": {"supported": ["2030-01-01"]}});
        let err = era_from_probe(Some(Err(&future))).unwrap_err();
        assert!(
            err.contains("2030-01-01") && err.contains("2026-07-28"),
            "{err}"
        );
        // A modern server that refuses the probe for another modern reason is still modern.
        let caps = json!({"code": -32021, "message": "missing capability"});
        assert_eq!(
            era_from_probe(Some(Err(&caps))),
            Ok(Era::Modern("2026-07-28".into()))
        );
        // A server that lists only legacy versions in its DiscoverResult.
        let old = json!({"supportedVersions": ["2025-11-25"]});
        assert_eq!(era_from_probe(Some(Ok(&old))), Ok(Era::Legacy));
    }

    #[test]
    fn client_name_names_the_agent() {
        assert_eq!(client_name(None), "utcp");
        assert_eq!(client_name(Some("terminal")), "utcp");
        assert_eq!(client_name(Some("cli")), "utcp");
        assert_eq!(client_name(Some("zed")), "utcp (Zed)");
        assert_eq!(client_name(Some("vscode")), "utcp (VS Code)");
        assert_eq!(client_name(Some("viper")), "utcp (viper)");
    }

    #[test]
    fn meta_is_added_and_other_meta_keys_kept() {
        let meta = request_meta("2026-07-28", Some("zed"), &json!({}));
        let p = with_meta(
            json!({"name": "t", "_meta": {"progressToken": 7}}),
            meta.clone(),
        );
        assert_eq!(p["name"], "t");
        assert_eq!(p["_meta"]["progressToken"], 7);
        assert_eq!(
            p["_meta"]["io.modelcontextprotocol/protocolVersion"],
            "2026-07-28"
        );
        assert_eq!(
            p["_meta"]["io.modelcontextprotocol/clientInfo"]["name"],
            "utcp (Zed)"
        );
        assert_eq!(
            p["_meta"]["io.modelcontextprotocol/clientCapabilities"],
            json!({})
        );
        let empty = with_meta(Value::Null, meta);
        assert!(empty["_meta"].is_object());
    }

    #[test]
    fn header_values_follow_the_spec_examples() {
        assert_eq!(header_value("us-west1"), "us-west1");
        assert_eq!(header_value("a b"), "a b");
        assert_eq!(
            header_value("Hello, 世界"),
            "=?base64?SGVsbG8sIOS4lueVjA==?="
        );
        assert_eq!(header_value(" padded "), "=?base64?IHBhZGRlZCA=?=");
        assert_eq!(header_value("line1\nline2"), "=?base64?bGluZTEKbGluZTI=?=");
        assert_eq!(
            header_value("=?base64?literal?="),
            "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="
        );
        assert_eq!(header_value(""), "=?base64??=");
    }

    #[test]
    fn x_mcp_header_params_are_found_validated_and_mirrored() {
        let schema = json!({"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
            "query": {"type": "string"},
            "opts": {"type": "object", "properties": {
                "dry": {"type": "boolean", "x-mcp-header": "Dry"},
                "n": {"type": "integer", "x-mcp-header": "N"}
            }}
        }});
        let mut params = header_params(&schema).unwrap();
        params.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(params.len(), 3);
        assert_eq!(params[0].path, vec!["opts", "dry"]);

        let headers = param_headers(
            &params,
            &json!({"region": "Zürich", "query": "q", "opts": {"n": 42, "dry": null}}),
        );
        let mut headers = headers;
        headers.sort();
        assert_eq!(
            headers,
            vec![
                ("Mcp-Param-N".to_string(), "42".to_string()),
                (
                    "Mcp-Param-Region".to_string(),
                    "=?base64?WsO8cmljaA==?=".to_string()
                ),
            ]
        );

        // No annotations: nothing to do.
        assert_eq!(
            header_params(&json!({"type": "object", "properties": {"a": {"type": "string"}}})),
            Ok(vec![])
        );
        // Invalid uses make the tool invalid.
        let bad = [
            json!({"properties": {"a": {"type": "number", "x-mcp-header": "A"}}}),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": "A B"}}}),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": ""}}}),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": "X"},
                                  "b": {"type": "string", "x-mcp-header": "x"}}}),
            json!({"properties": {"a": {"type": "array",
                "items": {"type": "string", "x-mcp-header": "A"}}}}),
            json!({"properties": {"a": {"oneOf": [{"type": "string", "x-mcp-header": "A"}]}}}),
            json!({"$defs": {"d": {"type": "string", "x-mcp-header": "A"}}}),
            json!({"type": "string", "x-mcp-header": "Root"}),
        ];
        for schema in bad {
            assert!(header_params(&schema).is_err(), "{schema}");
        }
    }

    #[test]
    fn language_tags_come_from_the_locale() {
        assert_eq!(language_tag("de_DE.UTF-8").as_deref(), Some("de-DE"));
        assert_eq!(language_tag("en_US").as_deref(), Some("en-US"));
        assert_eq!(language_tag("fr").as_deref(), Some("fr"));
        assert_eq!(language_tag("sr_RS@latin").as_deref(), Some("sr-RS"));
        assert_eq!(language_tag("C.UTF-8"), None);
        assert_eq!(language_tag("POSIX"), None);
        assert_eq!(language_tag(""), None);
    }

    #[test]
    fn results_lose_only_the_protocol_plumbing() {
        let r = clean_result(json!({"resultType": "complete", "content": [],
            "_meta": {"io.modelcontextprotocol/serverInfo": {"name": "s", "version": "1"}}}));
        assert_eq!(r, json!({"content": []}));
        let r = clean_result(json!({"resultType": "complete", "isError": true,
            "_meta": {"google.com/error": {"reason": "UserDeniedAction"},
                      "io.modelcontextprotocol/serverInfo": {"name": "s", "version": "1"}}}));
        assert_eq!(
            r,
            json!({"isError": true, "_meta": {"google.com/error": {"reason": "UserDeniedAction"}}})
        );
        let r = clean_result(json!({"resultType": "input_required"}));
        assert_eq!(r["resultType"], "input_required");
    }

    #[test]
    fn modern_errors_are_recognized_by_code() {
        for code in [-32020, -32021, -32022, -32099] {
            assert!(is_modern_error_code(code), "{code}");
        }
        for code in [-32601, -32602, -32000, -32019, -32100] {
            assert!(!is_modern_error_code(code), "{code}");
        }
        let msg = describe_error(&json!({"code": -32021, "message": "Missing capability",
            "data": {"requiredCapabilities": {"elicitation": {"form": {}}}}}));
        assert!(msg.contains("elicitation"), "{msg}");
    }
}
