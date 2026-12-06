use anyhow::{anyhow, Result};
use reqwest::Url;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

use crate::auth::{ApiKeyAuth, AuthConfig, AuthType, BasicAuth, OAuth2Auth};
use crate::providers::base::{BaseProvider, ProviderType};
use crate::providers::http::HttpProvider;
use crate::tools::{Tool, ToolInputOutputSchema};

pub const VERSION: &str = "1.0";

/// Representation of a generated UTCP manual derived from an OpenAPI spec.
#[derive(Debug, Clone)]
pub struct UtcpManual {
    pub version: String,
    pub tools: Vec<Tool>,
}

/// Converts OpenAPI v2/v3 documents into UTCP tool definitions.
pub struct OpenApiConverter {
    spec: Value,
    spec_url: Option<String>,
    provider_name: String,
}

impl OpenApiConverter {
    /// Build a converter from an already loaded spec value.
    pub fn new(
        openapi_spec: Value,
        spec_url: Option<String>,
        provider_name: Option<String>,
    ) -> Self {
        let provider_name = provider_name
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| derive_provider_name(&openapi_spec));

        Self {
            spec: openapi_spec,
            spec_url,
            provider_name,
        }
    }

    /// Fetch and parse a remote OpenAPI document, inferring a provider name when missing.
    pub async fn new_from_url(spec_url: &str, provider_name: Option<String>) -> Result<Self> {
        let (spec, final_url) = load_spec_from_url(spec_url).await?;
        Ok(Self::new(spec, Some(final_url), provider_name))
    }

    /// Convert the OpenAPI document into a UTCP manual containing tools and metadata.
    pub fn convert(&self) -> UtcpManual {
        let mut tools = Vec::new();
        let base_url = self.base_url();

        if let Some(paths) = self.spec.get("paths").and_then(|v| v.as_object()) {
            for (raw_path, raw_item) in paths {
                if let Some(path_item) = raw_item.as_object() {
                    for (method, raw_op) in path_item {
                        let lower = method.to_ascii_lowercase();
                        if !matches!(lower.as_str(), "get" | "post" | "put" | "delete" | "patch") {
                            continue;
                        }

                        if let Some(op) = raw_op.as_object() {
                            if let Ok(Some(tool)) =
                                self.create_tool(raw_path, &lower, op, &base_url)
                            {
                                tools.push(tool);
                            }
                        }
                    }
                }
            }
        }

        UtcpManual {
            version: VERSION.to_string(),
            tools,
        }
    }

    fn base_url(&self) -> String {
        if let Some(servers) = self.spec.get("servers").and_then(|v| v.as_array()) {
            if let Some(first) = servers.first().and_then(|v| v.as_object()) {
                if let Some(url) = first.get("url").and_then(|v| v.as_str()) {
                    if !url.is_empty() {
                        return self.resolve_server_url(url);
                    }
                }
            }
        }

        if let Some(host) = self.spec.get("host").and_then(|v| v.as_str()) {
            let scheme = self
                .spec
                .get("schemes")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str())
                .unwrap_or("https");
            let base_path = self
                .spec
                .get("basePath")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            return format!("{}://{}{}", scheme, host, base_path);
        }

        if let Some(spec_url) = &self.spec_url {
            if let Ok(parsed) = Url::parse(spec_url) {
                if let Some(host) = parsed.host_str() {
                    if let Some(port) = parsed.port() {
                        return format!("{}://{}:{}", parsed.scheme(), host, port);
                    }
                    return format!("{}://{}", parsed.scheme(), host);
                }
            }
        }

        "/".to_string()
    }

    /// OpenAPI 3.x allows relative server URLs (e.g. `/api/v3`), which must be resolved against
    /// the URL the spec was fetched from. Without a spec URL there is no origin, so it is kept as-is.
    fn resolve_server_url(&self, url: &str) -> String {
        if Url::parse(url).is_ok() {
            return url.to_string();
        }
        self.spec_url
            .as_deref()
            .and_then(|spec_url| Url::parse(spec_url).ok())
            .and_then(|base| base.join(url).ok())
            .map(|resolved| resolved.to_string().trim_end_matches('/').to_string())
            .unwrap_or_else(|| url.to_string())
    }

    fn resolve_ref(&self, reference: &str) -> Result<Value> {
        if !reference.starts_with("#/") {
            return Err(anyhow!("only local refs supported, got {}", reference));
        }
        let pointer = &reference[1..];
        self.spec
            .pointer(pointer)
            .cloned()
            .ok_or_else(|| anyhow!("ref {} not found", reference))
    }

    fn resolve_schema(&self, schema: Value) -> Value {
        self.resolve_schema_within(schema, &mut Vec::new())
    }

    /// Expands `$ref`s recursively. `active` holds the references being expanded on the current path, so a schema
    /// that refers to itself (a tree node holding its children) stops there instead of overflowing the stack.
    fn resolve_schema_within(&self, schema: Value, active: &mut Vec<String>) -> Value {
        match schema {
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get("$ref").cloned() {
                    if active.contains(&reference) {
                        return recursive_ref_placeholder(&reference);
                    }
                    if let Ok(resolved) = self.resolve_ref(&reference) {
                        active.push(reference);
                        let out = self.resolve_schema_within(resolved, active);
                        active.pop();
                        return out;
                    }
                    return Value::Object(map);
                }

                let mut out = Map::new();
                for (k, v) in map {
                    out.insert(k, self.resolve_schema_within(v, active));
                }
                Value::Object(out)
            }
            Value::Array(arr) => Value::Array(
                arr.into_iter()
                    .map(|item| self.resolve_schema_within(item, active))
                    .collect(),
            ),
            other => other,
        }
    }

    /// Follows a chain of `$ref`s at the top of `value` only, leaving everything below it unexpanded.
    fn deref_shallow(&self, value: &Value) -> Map<String, Value> {
        let mut current = value.clone();
        for _ in 0..MAX_REF_HOPS {
            let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
                break;
            };
            match self.resolve_ref(reference) {
                Ok(next) => current = next,
                Err(_) => break,
            }
        }
        current.as_object().cloned().unwrap_or_default()
    }

    fn extract_auth(&self, operation: &Map<String, Value>) -> Option<AuthConfig> {
        let mut reqs = Vec::new();
        if let Some(op_sec) = operation.get("security").and_then(|v| v.as_array()) {
            if !op_sec.is_empty() {
                reqs = op_sec.clone();
            }
        }
        if reqs.is_empty() {
            if let Some(global) = self.spec.get("security").and_then(|v| v.as_array()) {
                reqs = global.clone();
            }
        }
        if reqs.is_empty() {
            return None;
        }

        let schemes = self.get_security_schemes().unwrap_or_default();
        for raw in reqs {
            if let Some(sec_map) = raw.as_object() {
                for name in sec_map.keys() {
                    if let Some(Value::Object(scheme)) = schemes.get(name) {
                        if let Some(auth) = self.create_auth_from_scheme(scheme) {
                            return Some(auth);
                        }
                    }
                }
            }
        }
        None
    }

    fn get_security_schemes(&self) -> Option<Map<String, Value>> {
        if let Some(components) = self.spec.get("components").and_then(|v| v.as_object()) {
            if let Some(security_schemes) = components
                .get("securitySchemes")
                .and_then(|v| v.as_object())
            {
                return Some(security_schemes.clone());
            }
        }
        if let Some(defs) = self
            .spec
            .get("securityDefinitions")
            .and_then(|v| v.as_object())
        {
            return Some(defs.clone());
        }
        None
    }

    fn create_auth_from_scheme(&self, scheme: &Map<String, Value>) -> Option<AuthConfig> {
        let typ = scheme
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        match typ.as_str() {
            "apikey" => {
                let location = scheme
                    .get("in")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let name = scheme
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if location.is_empty() || name.is_empty() {
                    return None;
                }
                let auth = ApiKeyAuth {
                    auth_type: AuthType::ApiKey,
                    api_key: format!("${{{}_API_KEY}}", self.provider_name.to_uppercase()),
                    var_name: name,
                    location,
                };
                Some(AuthConfig::ApiKey(auth))
            }
            "basic" => {
                let auth = BasicAuth {
                    auth_type: AuthType::Basic,
                    username: format!("${{{}_USERNAME}}", self.provider_name.to_uppercase()),
                    password: format!("${{{}_PASSWORD}}", self.provider_name.to_uppercase()),
                };
                Some(AuthConfig::Basic(auth))
            }
            "http" => {
                let scheme_name = scheme
                    .get("scheme")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                match scheme_name.as_str() {
                    "basic" => {
                        let auth = BasicAuth {
                            auth_type: AuthType::Basic,
                            username: format!(
                                "${{{}_USERNAME}}",
                                self.provider_name.to_uppercase()
                            ),
                            password: format!(
                                "${{{}_PASSWORD}}",
                                self.provider_name.to_uppercase()
                            ),
                        };
                        Some(AuthConfig::Basic(auth))
                    }
                    "bearer" => {
                        let auth = ApiKeyAuth {
                            auth_type: AuthType::ApiKey,
                            api_key: format!(
                                "Bearer ${{{}_API_KEY}}",
                                self.provider_name.to_uppercase()
                            ),
                            var_name: "Authorization".to_string(),
                            location: "header".to_string(),
                        };
                        Some(AuthConfig::ApiKey(auth))
                    }
                    _ => None,
                }
            }
            "oauth2" => {
                if let Some(flows) = scheme.get("flows").and_then(|v| v.as_object()) {
                    for raw_flow in flows.values() {
                        if let Some(flow) = raw_flow.as_object() {
                            if let Some(token_url) = flow.get("tokenUrl").and_then(|v| v.as_str()) {
                                let scope = flow
                                    .get("scopes")
                                    .and_then(|v| v.as_object())
                                    .map(|m| m.keys().cloned().collect::<Vec<_>>().join(" "));
                                let auth = OAuth2Auth {
                                    auth_type: AuthType::OAuth2,
                                    token_url: token_url.to_string(),
                                    client_id: format!(
                                        "${{{}_CLIENT_ID}}",
                                        self.provider_name.to_uppercase()
                                    ),
                                    client_secret: format!(
                                        "${{{}_CLIENT_SECRET}}",
                                        self.provider_name.to_uppercase()
                                    ),
                                    scope: optional_string(scope.unwrap_or_default()),
                                };
                                return Some(AuthConfig::OAuth2(auth));
                            }
                        }
                    }
                }

                if let Some(token_url) = scheme.get("tokenUrl").and_then(|v| v.as_str()) {
                    let scope = scheme
                        .get("scopes")
                        .and_then(|v| v.as_object())
                        .map(|m| m.keys().cloned().collect::<Vec<_>>().join(" "));
                    let auth = OAuth2Auth {
                        auth_type: AuthType::OAuth2,
                        token_url: token_url.to_string(),
                        client_id: format!("${{{}_CLIENT_ID}}", self.provider_name.to_uppercase()),
                        client_secret: format!(
                            "${{{}_CLIENT_SECRET}}",
                            self.provider_name.to_uppercase()
                        ),
                        scope: optional_string(scope.unwrap_or_default()),
                    };
                    return Some(AuthConfig::OAuth2(auth));
                }

                None
            }
            _ => None,
        }
    }

    fn create_tool(
        &self,
        path: &str,
        method: &str,
        op: &Map<String, Value>,
        base_url: &str,
    ) -> Result<Option<Tool>> {
        let op_id = op
            .get("operationId")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                let sanitized_path = path.trim_matches('/').replace('/', "_");
                format!("{}_{}", method.to_ascii_lowercase(), sanitized_path)
            });

        let description = op
            .get("summary")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                op.get("description")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();

        let tags = op
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let (input_schema, headers, body_field) = self.extract_inputs(op);
        let output_schema = self.extract_outputs(op);
        let auth = self.extract_auth(op);

        let provider = HttpProvider {
            base: BaseProvider {
                name: self.provider_name.clone(),
                provider_type: ProviderType::Http,
                auth,
                allowed_communication_protocols: None,
            },
            http_method: method.to_ascii_uppercase(),
            url: join_url(base_url, path),
            content_type: Some("application/json".to_string()),
            headers: None,
            body_field,
            header_fields: if headers.is_empty() {
                None
            } else {
                Some(headers)
            },
            body_type: None,
            response_type: None,
        };

        let provider_value = serde_json::to_value(provider)?;
        Ok(Some(Tool {
            name: op_id,
            description,
            inputs: input_schema,
            outputs: output_schema,
            tags,
            average_response_size: None,
            provider: Some(provider_value),
            annotations: None,
        }))
    }

    fn extract_inputs(
        &self,
        op: &Map<String, Value>,
    ) -> (ToolInputOutputSchema, Vec<String>, Option<String>) {
        let mut props: HashMap<String, Value> = HashMap::new();
        let mut required: Vec<String> = Vec::new();
        let mut headers = Vec::new();
        let mut body_field: Option<String> = None;

        if let Some(parameters) = op.get("parameters").and_then(|v| v.as_array()) {
            for raw_param in parameters {
                let param = self.resolve_schema(raw_param.clone());
                if let Some(param_obj) = param.as_object() {
                    let name = param_obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let location = param_obj
                        .get("in")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if name.is_empty() {
                        continue;
                    }
                    if location == "header" {
                        headers.push(name.clone());
                    }
                    if location == "body" {
                        body_field = Some(name.clone());
                    }

                    let schema_val = param_obj
                        .get("schema")
                        .cloned()
                        .unwrap_or_else(|| Value::Object(Map::new()));
                    let schema_obj = self.resolve_schema(schema_val);
                    let schema_map = schema_obj.as_object().cloned().unwrap_or_default();
                    let mut entry = Map::new();

                    if let Some(desc) = param_obj.get("description") {
                        entry.insert("description".to_string(), desc.clone());
                    }
                    if let Some(typ) = schema_map.get("type").or_else(|| param_obj.get("type")) {
                        entry.insert("type".to_string(), typ.clone());
                    }
                    for (k, v) in schema_map {
                        entry.insert(k, v);
                    }
                    if needs_default_type(&entry) {
                        entry.insert("type".to_string(), Value::String("object".to_string()));
                    }

                    props.insert(name.clone(), Value::Object(entry));
                    if param_obj
                        .get("required")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        required.push(name);
                    }
                }
            }
        }

        if let Some(request_body) = op.get("requestBody") {
            let rb = self.resolve_schema(request_body.clone());
            if let Some(rb_obj) = rb.as_object() {
                if let Some(content) = rb_obj.get("content").and_then(|v| v.as_object()) {
                    if let Some(app_json) =
                        content.get("application/json").and_then(|v| v.as_object())
                    {
                        if let Some(schema) = app_json.get("schema") {
                            let name = "body".to_string();
                            body_field = Some(name.clone());
                            let schema_obj = self.resolve_schema(schema.clone());
                            let schema_map = schema_obj.as_object().cloned().unwrap_or_default();
                            let mut entry = Map::new();
                            if let Some(desc) = rb_obj.get("description") {
                                entry.insert("description".to_string(), desc.clone());
                            }
                            for (k, v) in schema_map {
                                entry.insert(k, v);
                            }
                            if needs_default_type(&entry) {
                                entry.insert(
                                    "type".to_string(),
                                    Value::String("object".to_string()),
                                );
                            }
                            props.insert(name.clone(), Value::Object(entry));
                            if rb_obj
                                .get("required")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false)
                            {
                                required.push(name);
                            }
                        }
                    }
                }
            }
        }

        let schema = ToolInputOutputSchema {
            type_: "object".to_string(),
            properties: if props.is_empty() { None } else { Some(props) },
            required: if required.is_empty() {
                None
            } else {
                Some(required)
            },
            description: None,
            title: None,
            items: None,
            enum_: None,
            minimum: None,
            maximum: None,
            format: None,
        };

        (schema, headers, body_field)
    }

    fn extract_outputs(&self, op: &Map<String, Value>) -> ToolInputOutputSchema {
        let default_schema = ToolInputOutputSchema {
            type_: "object".to_string(),
            properties: None,
            required: None,
            description: None,
            title: None,
            items: None,
            enum_: None,
            minimum: None,
            maximum: None,
            format: None,
        };

        let responses = match op.get("responses").and_then(|v| v.as_object()) {
            Some(r) => r,
            None => return default_schema,
        };
        let Some(resp) = responses.get("200").or_else(|| responses.get("201")) else {
            return default_schema;
        };

        // The response's schema is outlined, not expanded: only `$ref`s on the way to it are followed here.
        let resp_obj = self.deref_shallow(resp);
        let fallback = resp_obj
            .get("description")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let schema = resp_obj
            .get("content")
            .and_then(|content| content.get("application/json"))
            .and_then(|app_json| app_json.get("schema"))
            .or_else(|| resp_obj.get("schema"));
        match schema {
            Some(schema) => self.build_schema_from_value(schema, fallback),
            None => default_schema,
        }
    }

    /// Outlines a response schema in the answer-outline format utcp shares with azdo-manuals and github-manuals:
    /// - the answer's `type` (one name) and `description`;
    /// - for an object, each field's `type` (a list of names when it has several), `format`, and a list's `items.type`;
    /// - for the answer's list (the answer itself when it is an array, else the field [`Self::list_key`] picks),
    ///   its items' fields the same way, one level;
    /// - nothing deeper: a nested object is `{"type": "object"}`.
    ///
    /// `$ref`, `allOf`, `oneOf` and `anyOf` are folded in ([`Shape`]): the alternatives of an answer list the fields
    /// of all of them, the first declaration of a field winning, since an agent choosing `--fields` needs every field
    /// it may get. An answer that is an object or a list is typed `object` with both `properties` and `items`, and its
    /// description says so ([`ALSO_LIST`]). No `required`, `title` or `enum`: the outline is there to pick fields, not
    /// to validate. Nothing reads output schemas to make a call, while a full expansion of a large API's responses
    /// runs to hundreds of KB per tool.
    fn build_schema_from_value(
        &self,
        schema: &Value,
        fallback_description: Option<String>,
    ) -> ToolInputOutputSchema {
        let shape = self.shape(schema);
        let kinds = shape.kinds();
        let object = shape.is("object");
        let list = shape.is("array");
        let type_ = match kinds.as_slice() {
            [Value::String(t)] => t.clone(),
            _ if object => "object".to_string(),
            [Value::String(t), ..] => t.clone(),
            _ => "object".to_string(),
        };
        let mut properties = None;
        if type_ == "object" {
            let mut fields = self.outline_fields(&shape);
            if let Some(key) = self.list_key(&shape) {
                let prop = &shape
                    .props
                    .iter()
                    .find(|(name, _)| *name == key)
                    .expect("a field")
                    .1;
                fields.insert(key, self.list_outline(&self.shape(prop)));
            }
            properties = (!fields.is_empty()).then_some(fields);
        }
        let items = if list {
            self.list_outline(&shape)
                .get("items")
                .and_then(Value::as_object)
                .map(|items| items.clone().into_iter().collect())
        } else {
            None
        };
        let mut description = shape
            .description
            .clone()
            .or(fallback_description)
            .filter(|d| !d.is_empty());
        if list && type_ != "array" {
            description = Some(match description {
                Some(d) if d.ends_with(['.', '!', '?']) => format!("{d} {ALSO_LIST}"),
                Some(d) => format!("{d}. {ALSO_LIST}"),
                None => ALSO_LIST.to_string(),
            });
        }
        ToolInputOutputSchema {
            type_,
            properties,
            required: None,
            description,
            title: None,
            items,
            enum_: None,
            minimum: None,
            maximum: None,
            format: None,
        }
    }

    /// `schema` with its `$ref`s, `allOf`, `oneOf` and `anyOf` folded in.
    fn shape(&self, schema: &Value) -> Shape {
        let mut shape = Shape::default();
        self.fold(&mut shape, schema, 0, true);
        shape
    }

    /// Adds what `schema` says to `shape`. `own` is false inside a `oneOf` / `anyOf` alternative, whose description
    /// describes only that alternative.
    fn fold(&self, shape: &mut Shape, schema: &Value, depth: usize, own: bool) {
        if depth > SHAPE_DEPTH {
            return;
        }
        let schema = self.deref_shallow(schema);
        let declared: Vec<&Value> = match schema.get("type") {
            Some(Value::Array(types)) => types.iter().collect(),
            Some(t @ Value::String(_)) => vec![t],
            _ => Vec::new(),
        };
        for t in declared {
            if !shape.types.contains(t) {
                shape.types.push(t.clone());
            }
        }
        if shape.format.is_none() {
            shape.format = schema.get("format").filter(|f| f.is_string()).cloned();
        }
        if own && shape.description.is_none() {
            shape.description = schema
                .get("description")
                .and_then(Value::as_str)
                .filter(|d| !d.is_empty())
                .map(str::to_string);
        }
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (name, prop) in props {
                if !shape.props.iter().any(|(n, _)| n == name) {
                    shape.props.push((name.clone(), prop.clone()));
                }
            }
        }
        if let Some(items) = schema.get("items") {
            shape.items.push(items.clone());
        }
        for (key, own) in [("allOf", own), ("oneOf", false), ("anyOf", false)] {
            for part in schema
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                self.fold(shape, part, depth + 1, own);
            }
        }
    }

    /// The items of every alternative of a list, as one shape.
    fn item_shape(&self, shape: &Shape) -> Shape {
        let mut items = Shape::default();
        for schema in &shape.items {
            self.fold(&mut items, schema, 0, true);
        }
        items
    }

    /// Each field of `shape`: its type (and format), and for a list its items' type. Nothing deeper.
    fn outline_fields(&self, shape: &Shape) -> HashMap<String, Value> {
        shape
            .props
            .iter()
            .map(|(name, prop)| {
                let field = self.shape(prop);
                let mut out = Map::new();
                if let Some(t) = field.type_value() {
                    out.insert("type".to_string(), t);
                }
                if let Some(format) = &field.format {
                    out.insert("format".to_string(), format.clone());
                }
                if field.is("array") {
                    if let Some(t) = self.item_shape(&field).type_value() {
                        out.insert("items".to_string(), json!({ "type": t }));
                    }
                }
                (name.clone(), Value::Object(out))
            })
            .collect()
    }

    /// A list: `type: array`, and its items' type and fields, one level.
    fn list_outline(&self, shape: &Shape) -> Value {
        let items = self.item_shape(shape);
        let mut item = Map::new();
        if let Some(t) = items.type_value() {
            item.insert("type".to_string(), t);
        }
        let fields = self.outline_fields(&items);
        if !fields.is_empty() {
            item.insert(
                "properties".to_string(),
                Value::Object(fields.into_iter().collect()),
            );
        }
        let mut out = Map::new();
        out.insert("type".to_string(), json!("array"));
        if !item.is_empty() {
            out.insert("items".to_string(), Value::Object(item));
        }
        Value::Object(out)
    }

    /// The field of an object answer that holds the answer's list, as utcp finds it in an answer
    /// ([`crate::answer_list::list_key`]): its `value`, `items`, `results` or `data` list, in that order, else its
    /// only list of objects (with several, none).
    fn list_key(&self, shape: &Shape) -> Option<String> {
        let lists: Vec<(&String, Shape)> = shape
            .props
            .iter()
            .map(|(name, prop)| (name, self.shape(prop)))
            .filter(|(_, field)| field.is("array"))
            .collect();
        for key in crate::answer_list::LIST_KEYS {
            if let Some((name, _)) = lists.iter().find(|(name, _)| name.as_str() == key) {
                return Some((*name).clone());
            }
        }
        let mut of_objects = lists
            .iter()
            .filter(|(_, field)| self.item_shape(field).is("object"));
        match (of_objects.next(), of_objects.next()) {
            (Some((name, _)), None) => Some((*name).clone()),
            _ => None,
        }
    }
}

/// Ends the description of an answer that is an object or a list (GitHub's `get_content`: a file, or a directory's
/// entries): the same words github-manuals writes. The answer's `type` is one name, so it is `object`, with `items`
/// too.
pub const ALSO_LIST: &str = "Can also be a list; its items' fields are under items.";

/// Most `$ref`, `allOf`, `oneOf` and `anyOf` levels followed for one value's shape: a guard against cycles.
const SHAPE_DEPTH: usize = 8;

/// What a response schema says about one value, with `$ref`, `allOf`, `oneOf` and `anyOf` folded in: the types it
/// declares (in order, each once), its first format, its own description, its fields (in order; the first
/// declaration of a name wins) and the schemas of its list items.
#[derive(Default)]
struct Shape {
    types: Vec<Value>,
    format: Option<Value>,
    description: Option<String>,
    props: Vec<(String, Value)>,
    items: Vec<Value>,
}

impl Shape {
    /// The declared types, else `object` for a schema with only fields, `array` for one with only items.
    fn kinds(&self) -> Vec<Value> {
        if !self.types.is_empty() {
            self.types.clone()
        } else if !self.props.is_empty() {
            vec![json!("object")]
        } else if !self.items.is_empty() {
            vec![json!("array")]
        } else {
            Vec::new()
        }
    }

    fn is(&self, kind: &str) -> bool {
        self.kinds().iter().any(|k| k == kind)
    }

    /// `type` as declared: one name, or a list of names for several.
    fn type_value(&self) -> Option<Value> {
        let mut kinds = self.kinds();
        match kinds.len() {
            0 => None,
            1 => kinds.pop(),
            _ => Some(Value::Array(kinds)),
        }
    }
}

/// Load an OpenAPI/Swagger document from a URL, handling JSON or YAML.
pub async fn load_spec_from_url(raw_url: &str) -> Result<(Value, String)> {
    crate::security::validate_url_security(raw_url, false)?;
    let client = crate::security::build_secure_http_client();
    let resp =
        crate::transports::rate_limit::reject_rate_limited(client.get(raw_url).send().await?)
            .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(anyhow!("unexpected HTTP status: {}", status));
    }

    let final_url = resp.url().to_string();
    let bytes = resp.bytes().await?;
    parse_spec_bytes(&bytes).map(|val| (val, final_url))
}

/// Parse raw JSON or YAML OpenAPI/UTCP bytes into a `serde_json::Value`.
pub fn parse_spec_bytes(bytes: &[u8]) -> Result<Value> {
    if let Ok(json_spec) = serde_json::from_slice::<Value>(bytes) {
        return Ok(json_spec);
    }

    let yaml_value: serde_norway::Value = serde_norway::from_slice(bytes)
        .map_err(|err| anyhow!("failed to parse as JSON or YAML: {}", err))?;
    let json_value = serde_json::to_value(yaml_value)?;
    Ok(json_value)
}

fn derive_provider_name(spec: &Value) -> String {
    let title = spec
        .get("info")
        .and_then(|v| v.as_object())
        .and_then(|info| info.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let base = if title.is_empty() {
        "openapi_provider".to_string()
    } else {
        title
    };
    let invalid = " -.,!?'\"\\\\/()[]{}#@$%^&*+=~`|;:<>";

    let mut output = String::new();
    for ch in base.chars() {
        if invalid.contains(ch) {
            output.push('_');
        } else {
            output.push(ch);
        }
    }
    if output.is_empty() {
        "openapi_provider".to_string()
    } else {
        output
    }
}

fn optional_string(s: String) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// Longest chain of `$ref`s to `$ref`s followed before giving up (guards against a reference loop).
const MAX_REF_HOPS: usize = 32;

/// A parameter or body schema gets `type: object` only when nothing else says what it holds. A `oneOf` of an integer
/// and a string (GitHub's `workflow_id`) is not an object.
fn needs_default_type(schema: &Map<String, Value>) -> bool {
    !["type", "oneOf", "anyOf", "allOf", "enum", "const", "not"]
        .iter()
        .any(|key| schema.contains_key(*key))
}

/// Stands in for a `$ref` met again inside its own expansion.
pub(crate) fn recursive_ref_placeholder(reference: &str) -> Value {
    let name = reference.rsplit('/').next().unwrap_or(reference);
    json!({ "description": format!("Recursive: the same schema as `{name}` above, not expanded again.") })
}

fn join_url(base: &str, path: &str) -> String {
    let trimmed_base = base.trim_end_matches('/');
    let trimmed_path = path.trim_start_matches('/');
    if trimmed_base.is_empty() {
        format!("/{}", trimmed_path)
    } else if trimmed_path.is_empty() {
        trimmed_base.to_string()
    } else {
        format!("{}/{}", trimmed_base, trimmed_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build_test_converter() -> OpenApiConverter {
        let spec = json!({
            "info": {"title": "Test"},
            "components": {
                "schemas": {
                    "Obj": {
                        "type": "object",
                        "properties": { "name": { "type": "string" } }
                    }
                },
                "securitySchemes": {
                    "apiKey": { "type": "apiKey", "name": "X-Token", "in": "header" },
                    "basicAuth": { "type": "http", "scheme": "basic" }
                }
            },
            "security": [ { "apiKey": [] } ]
        });

        OpenApiConverter::new(
            spec,
            Some("https://api.example.com/spec.json".to_string()),
            Some("test".to_string()),
        )
    }

    #[test]
    fn resolve_ref_and_schema() {
        let converter = build_test_converter();
        let obj = converter.resolve_ref("#/components/schemas/Obj").unwrap();
        assert_eq!(obj.get("type").and_then(|v| v.as_str()), Some("object"));
        assert!(converter.resolve_ref("#/bad/ref").is_err());

        let resolved = converter.resolve_schema(json!({"$ref": "#/components/schemas/Obj"}));
        assert_eq!(
            resolved
                .get("properties")
                .and_then(|v| v.get("name"))
                .and_then(|v| v.get("type"))
                .and_then(|v| v.as_str()),
            Some("string")
        );
    }

    #[test]
    fn create_auth_from_scheme_and_extract() {
        let converter = build_test_converter();
        let api_key = converter
            .create_auth_from_scheme(
                json!({"type": "apiKey", "in": "header", "name": "X"})
                    .as_object()
                    .unwrap(),
            )
            .unwrap();
        match api_key {
            AuthConfig::ApiKey(auth) => {
                assert_eq!(auth.var_name, "X");
                assert_eq!(auth.location, "header");
                assert_eq!(auth.api_key, "${TEST_API_KEY}");
            }
            _ => panic!("expected ApiKey auth"),
        }

        let basic = converter
            .create_auth_from_scheme(
                json!({"type": "http", "scheme": "basic"})
                    .as_object()
                    .unwrap(),
            )
            .unwrap();
        matches!(basic, AuthConfig::Basic(_));

        let bearer = converter
            .create_auth_from_scheme(
                json!({"type": "http", "scheme": "bearer"})
                    .as_object()
                    .unwrap(),
            )
            .unwrap();
        match bearer {
            AuthConfig::ApiKey(auth) => {
                assert_eq!(auth.var_name, "Authorization");
                assert!(auth.api_key.contains("${TEST_API_KEY}"));
            }
            _ => panic!("expected bearer api key auth"),
        }

        let mut op = Map::new();
        op.insert("security".to_string(), json!([{"basicAuth": []}]));
        let auth = converter.extract_auth(&op).unwrap();
        matches!(auth, AuthConfig::Basic(_));
    }

    #[test]
    fn inputs_outputs_and_create_tool() {
        let converter = build_test_converter();
        let op_value = json!({
            "operationId": "ping",
            "summary": "Ping",
            "tags": ["t"],
            "parameters": [
                { "name": "id", "in": "query", "required": true, "schema": { "type": "string" }},
                { "name": "X", "in": "header", "schema": { "type": "string" }}
            ],
            "requestBody": {
                "required": true,
                "content": {
                    "application/json": {
                        "schema": {
                            "type": "object",
                            "properties": { "foo": { "type": "string" } }
                        }
                    }
                }
            },
            "responses": {
                "200": {
                    "content": {
                        "application/json": {
                            "schema": {
                                "type": "object",
                                "description": "desc",
                                "properties": { "ok": { "type": "boolean" } }
                            }
                        }
                    }
                }
            }
        });
        let op = op_value.as_object().unwrap().clone();

        let (schema, headers, body) = converter.extract_inputs(&op);
        assert_eq!(schema.properties.as_ref().map(|m| m.len()), Some(3));
        assert_eq!(headers, vec!["X".to_string()]);
        assert_eq!(body.as_deref(), Some("body"));

        let out = converter.extract_outputs(&op);
        assert_eq!(out.type_, "object");
        assert!(out.properties.unwrap().contains_key("ok"));

        let tool = converter
            .create_tool("/ping", "get", &op, "https://api.example.com")
            .unwrap()
            .unwrap();
        assert_eq!(tool.name, "ping");
        let prov: HttpProvider = serde_json::from_value(tool.provider.unwrap()).unwrap();
        assert_eq!(prov.url, "https://api.example.com/ping");
    }

    #[test]
    fn relative_server_url_resolves_against_spec_url() {
        let spec = |server: &str| {
            json!({
                "info": {"title": "Pets"},
                "servers": [{"url": server}],
                "paths": {}
            })
        };
        let spec_url = Some("http://127.0.0.1:8765/api/v3/openapi.json".to_string());

        let abs = OpenApiConverter::new(spec("/api/v3"), spec_url.clone(), None);
        assert_eq!(abs.base_url(), "http://127.0.0.1:8765/api/v3");

        let rel = OpenApiConverter::new(spec("v2/"), spec_url.clone(), None);
        assert_eq!(rel.base_url(), "http://127.0.0.1:8765/api/v3/v2");

        let full = OpenApiConverter::new(spec("https://api.example.com/v1"), spec_url, None);
        assert_eq!(full.base_url(), "https://api.example.com/v1");

        let no_origin = OpenApiConverter::new(spec("/api/v3"), None, None);
        assert_eq!(no_origin.base_url(), "/api/v3");
    }

    #[test]
    fn convert_basic() {
        let spec = json!({
            "info": {"title": "Test API"},
            "servers": [{"url": "https://api.example.com"}],
            "paths": {
                "/ping": {
                    "get": {
                        "operationId": "ping",
                        "summary": "Ping",
                        "responses": {
                            "200": {
                                "content": {
                                    "application/json": {
                                        "schema": { "type": "object" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
        let converter = OpenApiConverter::new(spec, None, None);
        let manual = converter.convert();
        assert_eq!(manual.version, VERSION);
        assert_eq!(manual.tools.len(), 1);
        assert_eq!(manual.tools[0].name, "ping");
    }

    /// A spec shaped like GitHub's: shared response schemas, nested objects, lists, `allOf`, a `oneOf` parameter, and a
    /// schema that refers to itself.
    fn outline_test_converter() -> OpenApiConverter {
        let spec = json!({
            "info": {"title": "Outline"},
            "servers": [{"url": "https://api.example.com"}],
            "components": {
                "schemas": {
                    "owner": {
                        "type": "object",
                        "properties": {
                            "login": {"type": "string", "description": "Login name"},
                            "plan": {"type": "object", "properties": {"seats": {"type": "integer"}}}
                        }
                    },
                    "repo": {
                        "type": "object",
                        "description": "A repository",
                        "required": ["id"],
                        "properties": {
                            "id": {"type": "integer", "format": "int64"},
                            "owner": {"$ref": "#/components/schemas/owner"},
                            "topics": {"type": "array", "items": {"type": "string"}},
                            "license": {"anyOf": [{"type": "null"}, {"$ref": "#/components/schemas/owner"}]}
                        }
                    },
                    "full-repo": {
                        "allOf": [
                            {"$ref": "#/components/schemas/repo"},
                            {"type": "object", "properties": {"forks": {"type": "integer"}}}
                        ]
                    },
                    "node": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string"},
                            "children": {"type": "array", "items": {"$ref": "#/components/schemas/node"}}
                        }
                    }
                },
                "responses": {
                    "repo-list": {
                        "description": "Response",
                        "content": {"application/json": {"schema": {
                            "type": "array",
                            "items": {"$ref": "#/components/schemas/repo"}
                        }}}
                    }
                }
            },
            "paths": {
                "/repos": {
                    "get": {
                        "operationId": "list-repos",
                        "responses": {"200": {"$ref": "#/components/responses/repo-list"}}
                    }
                },
                "/repos/{id}": {
                    "get": {
                        "operationId": "get-repo",
                        "parameters": [{
                            "name": "id", "in": "path", "required": true,
                            "schema": {"oneOf": [{"type": "integer"}, {"type": "string"}]}
                        }],
                        "responses": {"200": {
                            "description": "Response",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/full-repo"}}}
                        }}
                    }
                },
                "/trees": {
                    "post": {
                        "operationId": "create-tree",
                        "requestBody": {"content": {"application/json": {"schema": {
                            "oneOf": [{"$ref": "#/components/schemas/node"}, {"type": "string"}]
                        }}}},
                        "responses": {"201": {
                            "description": "Created",
                            "content": {"application/json": {"schema": {"$ref": "#/components/schemas/node"}}}
                        }}
                    }
                }
            }
        });
        OpenApiConverter::new(spec, None, Some("outline".to_string()))
    }

    fn tool<'a>(manual: &'a UtcpManual, name: &str) -> &'a Tool {
        manual.tools.iter().find(|t| t.name == name).unwrap()
    }

    #[test]
    fn outputs_are_outlined_one_level_deep() {
        let manual = outline_test_converter().convert();

        let get = serde_json::to_value(&tool(&manual, "get-repo").outputs).unwrap();
        assert_eq!(
            get,
            json!({
                "type": "object",
                "description": "A repository",
                "properties": {
                    "id": {"type": "integer", "format": "int64"},
                    "owner": {"type": "object"},
                    "topics": {"type": "array", "items": {"type": "string"}},
                    "license": {"type": ["null", "object"]},
                    "forks": {"type": "integer"}
                }
            })
        );

        let list = serde_json::to_value(&tool(&manual, "list-repos").outputs).unwrap();
        assert_eq!(list["type"], "array");
        assert_eq!(list["description"], "Response");
        assert_eq!(list["items"]["type"], "object");
        assert_eq!(
            list["items"]["properties"]["owner"],
            json!({"type": "object"})
        );
        assert!(list["items"]["properties"]["owner"]
            .get("properties")
            .is_none());
    }

    #[test]
    fn one_of_parameter_is_not_typed_object() {
        let manual = outline_test_converter().convert();
        let inputs = serde_json::to_value(&tool(&manual, "get-repo").inputs).unwrap();
        assert_eq!(
            inputs["properties"]["id"],
            json!({"oneOf": [{"type": "integer"}, {"type": "string"}]})
        );
    }

    #[test]
    fn self_referencing_schema_stops_instead_of_overflowing() {
        let manual = outline_test_converter().convert();
        let create = tool(&manual, "create-tree");

        let inputs = serde_json::to_value(&create.inputs).unwrap();
        let body = &inputs["properties"]["body"];
        assert!(
            body.get("type").is_none(),
            "a oneOf body is not typed object"
        );
        let node = &body["oneOf"][0];
        assert_eq!(node["properties"]["name"]["type"], "string");
        let again = &node["properties"]["children"]["items"];
        assert!(again["description"]
            .as_str()
            .unwrap()
            .contains("Recursive: the same schema as `node`"));

        let outputs = serde_json::to_value(&create.outputs).unwrap();
        assert_eq!(
            outputs["properties"]["children"],
            json!({"type": "array", "items": {"type": "object", "properties": {
                "name": {"type": "string"},
                "children": {"type": "array", "items": {"type": "object"}}
            }}}),
            "the answer's list (its only list of objects) shows its items' fields, one level"
        );
    }

    /// A response shaped like Azure DevOps (`{count, value: [...]}`) and one shaped like GitHub (`{total_count,
    /// workflow_runs: [...]}`), with nested objects in the items.
    fn list_answers_converter() -> OpenApiConverter {
        let spec = json!({
            "info": {"title": "Lists"},
            "servers": [{"url": "https://api.example.com"}],
            "components": {"schemas": {
                "team": {"type": "object", "properties": {
                    "id": {"type": "string"}, "members": {"type": "array", "items": {"type": "object"}}}},
                "project": {"type": "object", "properties": {
                    "id": {"type": "string", "format": "uuid"},
                    "name": {"type": "string"},
                    "lastUpdateTime": {"type": "string", "format": "date-time"},
                    "defaultTeam": {"$ref": "#/components/schemas/team"},
                    "tags": {"type": "array", "items": {"type": "string"}}}},
                "run": {"allOf": [
                    {"type": "object", "properties": {"id": {"type": "integer"}}},
                    {"properties": {"head_commit": {"$ref": "#/components/schemas/team"}}}]}
            }},
            "paths": {
                "/projects": {"get": {"operationId": "get-projects", "responses": {"200": {
                    "description": "Projects",
                    "content": {"application/json": {"schema": {"type": "object", "properties": {
                        "count": {"type": "integer"},
                        "other": {"type": "array", "items": {"$ref": "#/components/schemas/team"}},
                        "value": {"type": "array", "items": {"$ref": "#/components/schemas/project"}}
                    }}}}}}}},
                "/runs": {"get": {"operationId": "list-runs", "responses": {"200": {
                    "description": "Runs",
                    "content": {"application/json": {"schema": {"type": "object", "properties": {
                        "total_count": {"type": "integer"},
                        "labels": {"type": "array", "items": {"type": "string"}},
                        "workflow_runs": {"type": "array", "items": {"$ref": "#/components/schemas/run"}}
                    }}}}}}}},
                "/pairs": {"get": {"operationId": "get-pairs", "responses": {"200": {
                    "description": "Two lists, neither the answer's",
                    "content": {"application/json": {"schema": {"type": "object", "properties": {
                        "left": {"type": "array", "items": {"$ref": "#/components/schemas/team"}},
                        "right": {"type": "array", "items": {"$ref": "#/components/schemas/team"}}
                    }}}}}}}}
            }
        });
        OpenApiConverter::new(spec, None, Some("lists".to_string()))
    }

    #[test]
    fn the_answer_list_items_are_outlined_one_level() {
        let manual = list_answers_converter().convert();

        let projects = serde_json::to_value(&tool(&manual, "get-projects").outputs).unwrap();
        assert_eq!(
            projects,
            json!({
                "type": "object",
                "description": "Projects",
                "properties": {
                    "count": {"type": "integer"},
                    "other": {"type": "array", "items": {"type": "object"}},
                    "value": {"type": "array", "items": {"type": "object", "properties": {
                        "id": {"type": "string", "format": "uuid"},
                        "name": {"type": "string"},
                        "lastUpdateTime": {"type": "string", "format": "date-time"},
                        "defaultTeam": {"type": "object"},
                        "tags": {"type": "array", "items": {"type": "string"}}
                    }}}
                }
            }),
            "`value` is the list even beside another list of objects; nested objects stay `object`"
        );

        let runs = serde_json::to_value(&tool(&manual, "list-runs").outputs).unwrap();
        assert_eq!(
            runs["properties"]["workflow_runs"]["items"],
            json!({"type": "object", "properties": {
                "id": {"type": "integer"},
                "head_commit": {"type": "object"}
            }}),
            "the only list of objects, its `allOf` merged"
        );
        assert_eq!(
            runs["properties"]["labels"],
            json!({"type": "array", "items": {"type": "string"}})
        );

        let pairs = serde_json::to_value(&tool(&manual, "get-pairs").outputs).unwrap();
        for side in ["left", "right"] {
            assert_eq!(
                pairs["properties"][side],
                json!({"type": "array", "items": {"type": "object"}}),
                "with two lists of objects, neither is the answer's"
            );
        }
    }

    #[test]
    fn an_outline_stays_small_however_deep_the_items_are() {
        // 30 item fields, each an object of 30 objects of 30 fields: about 1.6 MB expanded.
        let leaf: serde_json::Map<String, Value> = (0..30)
            .map(|i| {
                (
                    format!("leaf_{i:02}"),
                    json!({"type": "string", "description": "x".repeat(40)}),
                )
            })
            .collect();
        let mid: serde_json::Map<String, Value> = (0..30)
            .map(|i| {
                (
                    format!("mid_{i:02}"),
                    json!({"type": "object", "properties": leaf}),
                )
            })
            .collect();
        let item: serde_json::Map<String, Value> = (0..30)
            .map(|i| {
                (
                    format!("field_{i:02}"),
                    json!({"type": "object", "properties": mid}),
                )
            })
            .collect();
        let spec = json!({
            "info": {"title": "Deep"},
            "paths": {"/x": {"get": {"operationId": "get-x", "responses": {"200": {
                "description": "Deep",
                "content": {"application/json": {"schema": {"type": "object", "properties": {
                    "value": {"type": "array", "items": {"type": "object", "properties": item}}
                }}}}}}}}}
        });
        let manual = OpenApiConverter::new(spec, None, Some("deep".into())).convert();
        let outputs = serde_json::to_string(&manual.tools[0].outputs).unwrap();
        // Each item field costs its name and `{"type":"object"}`: about 40 bytes.
        assert!(outputs.len() < 30 * 40 + 200, "{} bytes", outputs.len());
    }

    /// Answers shaped like GitHub's: a private or a public user (`oneOf` two objects), a file or a directory (`oneOf`
    /// an object and a list), and an answer with a title, `required` and an enum.
    fn alternatives_converter() -> OpenApiConverter {
        let spec = json!({
            "info": {"title": "Alternatives"},
            "components": {"schemas": {
                "private-user": {"type": "object", "description": "Private User", "properties": {
                    "login": {"type": "string"}, "id": {"type": "integer", "format": "int64"},
                    "plan": {"type": "object", "properties": {"seats": {"type": "integer"}}}}},
                "public-user": {"type": "object", "description": "Public User", "properties": {
                    "login": {"type": ["string", "null"]}, "name": {"type": "string"},
                    "id": {"type": "string"}}},
                "entry": {"type": "object", "properties": {
                    "name": {"type": "string"}, "path": {"type": "string"}}}
            }},
            "paths": {
                "/user": {"get": {"operationId": "get-user", "responses": {"200": {
                    "description": "Response",
                    "content": {"application/json": {"schema": {"oneOf": [
                        {"$ref": "#/components/schemas/private-user"},
                        {"$ref": "#/components/schemas/public-user"}]}}}}}}},
                "/contents": {"get": {"operationId": "get-content", "responses": {"200": {
                    "description": "Response",
                    "content": {"application/json": {"schema": {"oneOf": [
                        {"type": "array", "items": {"$ref": "#/components/schemas/entry"}},
                        {"type": "object", "properties": {
                            "content": {"type": "string"}, "encoding": {"type": "string"}}}]}}}}}}},
                "/status": {"get": {"operationId": "get-status", "responses": {"200": {
                    "description": "Status",
                    "content": {"application/json": {"schema": {
                        "type": "object", "title": "Status", "required": ["state"],
                        "properties": {"state": {"type": "string", "enum": ["ok", "down"]},
                                       "since": {"type": "string", "format": "date-time"}}}}}}}}}
            }
        });
        OpenApiConverter::new(spec, None, Some("alt".into()))
    }

    #[test]
    fn answer_alternatives_are_merged_and_an_object_or_list_says_so() {
        let manual = alternatives_converter().convert();
        let out = |name: &str| serde_json::to_value(&tool(&manual, name).outputs).unwrap();

        assert_eq!(
            out("get-user"),
            json!({
                "type": "object",
                "description": "Response",
                "properties": {
                    "login": {"type": "string"},
                    "id": {"type": "integer", "format": "int64"},
                    "plan": {"type": "object"},
                    "name": {"type": "string"}
                }
            }),
            "every field of both, the first declaration winning; an alternative's description is not the answer's"
        );

        assert_eq!(
            out("get-content"),
            json!({
                "type": "object",
                "description": format!("Response. {ALSO_LIST}"),
                "properties": {"content": {"type": "string"}, "encoding": {"type": "string"}},
                "items": {"type": "object", "properties": {
                    "name": {"type": "string"}, "path": {"type": "string"}}}
            })
        );

        assert_eq!(
            out("get-status"),
            json!({
                "type": "object",
                "description": "Status",
                "properties": {
                    "state": {"type": "string"},
                    "since": {"type": "string", "format": "date-time"}
                }
            }),
            "no title, required or enum"
        );
    }
}
