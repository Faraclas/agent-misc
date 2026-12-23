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
    for (name, read_only_tool, tool) in targeted_rest_tools(product.name, &auth) {
        if opts.read_only && !read_only_tool {
            left_out.push(name.to_string());
            continue;
        }
        let qualified = format!("{}.{name}", product.manual);
        let mut t = tool;
        if !TESTED.contains(&qualified.as_str()) {
            let desc = t["description"].as_str().unwrap_or("").to_string();
            t["description"] = Value::String(format!("(untested) {desc}"));
            if let Some(tags) = t["tags"].as_array_mut() {
                tags.push(json!("untested"));
            }
            untested.push(name.to_string());
        }
        out.push(t);
    }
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

/// Targeted Google REST tools for operations Google's Workspace MCP servers cannot perform (Rule 8).
/// Each tuple is `(tool_name, is_read_only, tool_json)`.
fn targeted_rest_tools(product: &str, auth: &str) -> Vec<(&'static str, bool, Value)> {
    match product {
        "gmail" => gmail_rest_tools(auth),
        "drive" => drive_rest_tools(auth),
        "people" => people_rest_tools(auth),
        "docs" => docs_rest_tools(auth),
        "calendar" => calendar_rest_tools(auth),
        _ => Vec::new(),
    }
}

/// Targeted Google Calendar REST v3 tools: Google's Calendar MCP server omits `extendedProperties`
/// (`private`/`shared`), `privateExtendedProperty` filtering, and writable `eventLabelId` / `eventLabelVersion`.
fn calendar_rest_tools(auth: &str) -> Vec<(&'static str, bool, Value)> {
    let headers = json!({"Authorization": auth});
    let list_template = json!({
        "name": "google_calendar",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://www.googleapis.com/calendar/v3/calendars/{calendarId}/events",
        "headers": headers
    });
    let get_template = json!({
        "name": "google_calendar",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://www.googleapis.com/calendar/v3/calendars/{calendarId}/events/{eventId}",
        "headers": headers
    });
    let create_template = json!({
        "name": "google_calendar",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "POST",
        "url": "https://www.googleapis.com/calendar/v3/calendars/{calendarId}/events",
        "body_field": "body",
        "headers": headers
    });
    let patch_template = json!({
        "name": "google_calendar",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "PATCH",
        "url": "https://www.googleapis.com/calendar/v3/calendars/{calendarId}/events/{eventId}",
        "body_field": "body",
        "headers": headers
    });
    let event_body_schema = json!({
        "type": "object",
        "description": "Google Calendar REST v3 Event resource JSON (supports summary, description, location, start, end, colorId, eventLabelId, extendedProperties: {private: {...}, shared: {...}}, recurrence, attendees, reminders)."
    });
    let event_label_version_prop = json!({
        "type": "integer",
        "description": "Set to 1 to read or write custom event labels (eventLabelId) on Calendar REST v3."
    });
    let send_updates_prop = json!({
        "type": "string",
        "description": "Whether to send notifications about the event change: all, externalOnly, or none."
    });
    vec![
        (
            "list_events_rest",
            true,
            json!({
                "name": "list_events_rest",
                "description": "List Google Calendar events via Calendar REST v3 with extendedProperties support and privateExtendedProperty / sharedExtendedProperty filtering (key=value). Use this instead of list_events when syncing feeds by source UID or reading extendedProperties / eventLabelId.",
                "tags": ["http", "google", "calendar"],
                "annotations": {"readOnlyHint": true},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "calendarId": {"type": "string", "description": "Calendar ID (use 'primary' for the primary calendar, or an ID from list_calendars)."},
                        "privateExtendedProperty": {"type": "string", "description": "Filter by private extended property formatted as key=value (for example: sourceUid=feed-123)."},
                        "sharedExtendedProperty": {"type": "string", "description": "Filter by shared extended property formatted as key=value."},
                        "timeMin": {"type": "string", "description": "Lower bound (RFC3339 timestamp) for an event's end time."},
                        "timeMax": {"type": "string", "description": "Upper bound (RFC3339 timestamp) for an event's start time."},
                        "q": {"type": "string", "description": "Free-text search terms."},
                        "singleEvents": {"type": "boolean", "description": "Whether to expand recurring events into instances."},
                        "orderBy": {"type": "string", "description": "Order of events returned: startTime (requires singleEvents=true) or updated."},
                        "maxResults": {"type": "integer", "description": "Maximum number of events returned on one page (up to 2500)."},
                        "pageToken": {"type": "string", "description": "Token specifying which result page to return."},
                        "showDeleted": {"type": "boolean", "description": "Whether to include deleted/cancelled events."},
                        "eventLabelVersion": event_label_version_prop,
                        "fields": {"type": "string", "description": "Optional Google API fields selector."}
                    },
                    "required": ["calendarId"]
                },
                "outputs": {
                    "type": "object",
                    "properties": {
                        "items": {"type": "array"},
                        "nextPageToken": {"type": "string"}
                    }
                },
                "provider": list_template,
                "tool_call_template": list_template
            }),
        ),
        (
            "get_event_rest",
            true,
            json!({
                "name": "get_event_rest",
                "description": "Get one Google Calendar event via Calendar REST v3, returning full extendedProperties (private and shared) and eventLabelId (pass eventLabelVersion=1 for custom event labels).",
                "tags": ["http", "google", "calendar"],
                "annotations": {"readOnlyHint": true},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "calendarId": {"type": "string", "description": "Calendar ID ('primary' or an ID from list_calendars)."},
                        "eventId": {"type": "string", "description": "Event ID."},
                        "eventLabelVersion": event_label_version_prop,
                        "fields": {"type": "string", "description": "Optional Google API fields selector."}
                    },
                    "required": ["calendarId", "eventId"]
                },
                "outputs": {"type": "object"},
                "provider": get_template,
                "tool_call_template": get_template
            }),
        ),
        (
            "create_event_rest",
            false,
            json!({
                "name": "create_event_rest",
                "description": "Create a Google Calendar event via Calendar REST v3 with extendedProperties.private / shared, eventLabelId (pass eventLabelVersion=1), and colorId. Use this instead of create_event when setting extendedProperties or custom event labels.",
                "tags": ["http", "google", "calendar"],
                "annotations": {"readOnlyHint": false},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "calendarId": {"type": "string", "description": "Calendar ID ('primary' or an ID from list_calendars)."},
                        "body": event_body_schema,
                        "eventLabelVersion": event_label_version_prop,
                        "sendUpdates": send_updates_prop,
                        "conferenceDataVersion": {"type": "integer", "description": "Set to 1 to support conferenceData creation."},
                        "fields": {"type": "string", "description": "Optional Google API fields selector."}
                    },
                    "required": ["calendarId", "body"]
                },
                "outputs": {"type": "object"},
                "provider": create_template,
                "tool_call_template": create_template
            }),
        ),
        (
            "patch_event_rest",
            false,
            json!({
                "name": "patch_event_rest",
                "description": "Patch a Google Calendar event via Calendar REST v3 (events.patch). Supports setting extendedProperties.private / shared (natively merging keys and preserving unrelated properties unless explicitly set to null), eventLabelId (pass eventLabelVersion=1), and colorId.",
                "tags": ["http", "google", "calendar"],
                "annotations": {"readOnlyHint": false},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "calendarId": {"type": "string", "description": "Calendar ID ('primary' or an ID from list_calendars)."},
                        "eventId": {"type": "string", "description": "Event ID to patch."},
                        "body": event_body_schema,
                        "eventLabelVersion": event_label_version_prop,
                        "sendUpdates": send_updates_prop,
                        "conferenceDataVersion": {"type": "integer", "description": "Set to 1 to support conferenceData updates."},
                        "fields": {"type": "string", "description": "Optional Google API fields selector."}
                    },
                    "required": ["calendarId", "eventId", "body"]
                },
                "outputs": {"type": "object"},
                "provider": patch_template,
                "tool_call_template": patch_template
            }),
        ),
    ]
}

/// Targeted Gmail REST v1 attachment fetch: Google's Gmail MCP server returns attachment metadata only and rejects
/// RAW format on messages with attachments.
fn gmail_rest_tools(auth: &str) -> Vec<(&'static str, bool, Value)> {
    let headers = json!({"Authorization": auth});
    let template = json!({
        "name": "google_gmail",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://gmail.googleapis.com/gmail/v1/users/me/messages/{messageId}/attachments/{id}",
        "headers": headers
    });
    vec![(
        "get_attachment",
        true,
        json!({
            "name": "get_attachment",
            "description": "Download a Gmail message attachment payload by messageId and attachment id (Gmail REST v1 users.messages.attachments.get). First call google_gmail.get_message to get each attachment's id and filename. Returns JSON {size, data} where data is urlsafe base64-encoded bytes.",
            "tags": ["http", "google", "gmail"],
            "annotations": {"readOnlyHint": true},
            "inputs": {
                "type": "object",
                "properties": {
                    "messageId": {"type": "string", "description": "Gmail message ID containing the attachment."},
                    "id": {"type": "string", "description": "Attachment ID from google_gmail.get_message."}
                },
                "required": ["messageId", "id"]
            },
            "outputs": {
                "type": "object",
                "properties": {
                    "size": {"type": "integer"},
                    "data": {"type": "string", "description": "Base64url-encoded attachment bytes."}
                }
            },
            "provider": template,
            "tool_call_template": template
        }),
    )]
}

/// Targeted People REST v1 tools: Google's People MCP `search_contacts` requires a query, caps at 30 results, and
/// returns only `{name, email}`, dropping phone numbers and extra email addresses.
fn people_rest_tools(auth: &str) -> Vec<(&'static str, bool, Value)> {
    let headers = json!({"Authorization": auth});
    let list_template = json!({
        "name": "google_people",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://people.googleapis.com/v1/people/me/connections",
        "headers": headers
    });
    let get_template = json!({
        "name": "google_people",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://people.googleapis.com/v1/{resourceName}",
        "headers": headers
    });
    vec![
        (
            "list_contacts",
            true,
            json!({
                "name": "list_contacts",
                "description": "List Google Contacts with full requested fields including phone numbers, multiple email addresses, and organizations (People REST v1 people.connections.list). Use this instead of search_contacts when you need phone numbers, full contact listings, or more than 30 results.",
                "tags": ["http", "google", "people"],
                "annotations": {"readOnlyHint": true},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "personFields": {"type": "string", "description": "Comma-separated fields to return (for example: names,emailAddresses,phoneNumbers,organizations)."},
                        "pageSize": {"type": "integer", "description": "Number of contacts per page (1-1000, default 100)."},
                        "pageToken": {"type": "string", "description": "Pagination token from a previous response's nextPageToken."},
                        "sortOrder": {"type": "string", "description": "Optional sort order: LAST_MODIFIED_ASCENDING, LAST_MODIFIED_DESCENDING, FIRST_NAME_ASCENDING, or LAST_NAME_ASCENDING."}
                    },
                    "required": ["personFields"]
                },
                "outputs": {
                    "type": "object",
                    "properties": {
                        "connections": {"type": "array"},
                        "nextPageToken": {"type": "string"},
                        "totalPeople": {"type": "integer"}
                    }
                },
                "provider": list_template,
                "tool_call_template": list_template
            }),
        ),
        (
            "get_contact",
            true,
            json!({
                "name": "get_contact",
                "description": "Read full details (phone numbers, all email addresses, organizations, addresses) for one Google Contact by resourceName such as people/c12345 (People REST v1 people.get).",
                "tags": ["http", "google", "people"],
                "annotations": {"readOnlyHint": true},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "resourceName": {"type": "string", "description": "Contact resource name from list_contacts (for example: people/c1234567890)."},
                        "personFields": {"type": "string", "description": "Comma-separated fields to return (for example: names,emailAddresses,phoneNumbers,organizations)."}
                    },
                    "required": ["resourceName", "personFields"]
                },
                "outputs": {"type": "object"},
                "provider": get_template,
                "tool_call_template": get_template
            }),
        ),
    ]
}

/// Targeted Docs REST v1 multi-tab read: Google's Docs MCP `read_doc` does not expose `includeTabsContent=true`.
fn docs_rest_tools(auth: &str) -> Vec<(&'static str, bool, Value)> {
    let headers = json!({"Authorization": auth});
    let template = json!({
        "name": "google_docs",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://docs.googleapis.com/v1/documents/{documentId}?includeTabsContent=true",
        "headers": headers
    });
    vec![(
        "read_doc_tabs",
        true,
        json!({
            "name": "read_doc_tabs",
            "description": "Read a Google Doc with full multi-tab content (Docs REST v1 documents.get?includeTabsContent=true). Use this instead of read_doc when a document has multiple tabs and you need every tab's tabId and body.",
            "tags": ["http", "google", "docs"],
            "annotations": {"readOnlyHint": true},
            "inputs": {
                "type": "object",
                "properties": {
                    "documentId": {"type": "string", "description": "Google Docs document ID."}
                },
                "required": ["documentId"]
            },
            "outputs": {
                "type": "object",
                "properties": {
                    "documentId": {"type": "string"},
                    "title": {"type": "string"},
                    "tabs": {"type": "array"}
                }
            },
            "provider": template,
            "tool_call_template": template
        }),
    )]
}

/// Targeted Drive REST v3 streaming upload, download, and export tools, added because Google's Drive MCP server only
/// transfers inline `base64Content` in a single JSON-RPC call and cannot handle large binary files.
fn drive_rest_tools(auth: &str) -> Vec<(&'static str, bool, Value)> {
    let file_schema = json!({
        "type": "object",
        "description": "The local file to upload: {\"file\": \"<path>\"}. utcp streams its bytes directly without base64 or daemon IPC size limits. For files larger than max_upload_mb (default 100 MB), pass --max-upload-override or raise max_upload_mb in settings.toml.",
        "properties": {
            "file": {"type": "string", "description": "Path of the local file to upload."},
            "offset": {"type": "integer", "description": "Optional byte offset to start reading from (default 0)."},
            "length": {"type": "integer", "description": "Optional byte count to send (default: to end of file)."}
        },
        "required": ["file"]
    });
    let file_outputs = json!({
        "type": "object",
        "properties": {
            "id": {"type": "string"},
            "name": {"type": "string"},
            "mimeType": {"type": "string"},
            "kind": {"type": "string"}
        }
    });
    let headers = json!({
        "Authorization": auth
    });
    let create_template = json!({
        "name": "google_drive",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "POST",
        "url": "https://www.googleapis.com/upload/drive/v3/files?uploadType=media",
        "body_field": "body",
        "body_type": "file",
        "header_fields": ["Content-Type"],
        "headers": headers
    });
    let revision_template = json!({
        "name": "google_drive",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "PATCH",
        "url": "https://www.googleapis.com/upload/drive/v3/files/{fileId}?uploadType=media",
        "body_field": "body",
        "body_type": "file",
        "header_fields": ["Content-Type"],
        "headers": headers
    });
    let download_template = json!({
        "name": "google_drive",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://www.googleapis.com/drive/v3/files/{fileId}?alt=media",
        "headers": headers
    });
    let export_template = json!({
        "name": "google_drive",
        "provider_type": "http",
        "call_template_type": "http",
        "http_method": "GET",
        "url": "https://www.googleapis.com/drive/v3/files/{fileId}/export",
        "headers": headers
    });
    let content_type_prop = json!({
        "type": "string",
        "description": "MIME type of the uploaded file (for example: video/mp4, application/pdf, text/markdown). Defaults to application/octet-stream when omitted."
    });
    vec![
        (
            "upload_file_content",
            false,
            json!({
                "name": "upload_file_content",
                "description": "Stream a local file from disk to create a new Google Drive blob file (Drive REST v3 uploadType=media). Use this instead of create_file for large binary files (above ~20 MiB) that cannot fit in inline base64 MCP calls. Call google_drive.update_file afterwards to set title or parentId.",
                "tags": ["http", "google", "drive"],
                "annotations": {"readOnlyHint": false},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "body": file_schema,
                        "Content-Type": content_type_prop,
                        "supportsAllDrives": {"type": "boolean", "description": "Whether the requesting application supports both My Drives and shared drives."},
                        "fields": {"type": "string", "description": "Optional Drive fields selector (for example: id,name,mimeType,size)."}
                    },
                    "required": ["body"]
                },
                "outputs": file_outputs,
                "provider": create_template,
                "tool_call_template": create_template
            }),
        ),
        (
            "upload_file_revision_media",
            false,
            json!({
                "name": "upload_file_revision_media",
                "description": "Stream a local file from disk to upload a new revision for an existing Google Drive blob file while preserving its file id (Drive REST v3 PATCH uploadType=media). Use this instead of upload_file_revision for large binary files (above ~20 MiB). Needs the full drive scope for existing files not created by this OAuth client.",
                "tags": ["http", "google", "drive"],
                "annotations": {"readOnlyHint": false},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "fileId": {"type": "string", "description": "The existing Google Drive file ID to update in place."},
                        "body": file_schema,
                        "Content-Type": content_type_prop,
                        "keepRevisionForever": {"type": "boolean", "description": "Whether to pin this revision so Drive does not purge it automatically."},
                        "supportsAllDrives": {"type": "boolean", "description": "Whether the requesting application supports both My Drives and shared drives."},
                        "fields": {"type": "string", "description": "Optional Drive fields selector (for example: id,name,mimeType,size,headRevisionId)."}
                    },
                    "required": ["fileId", "body"]
                },
                "outputs": file_outputs,
                "provider": revision_template,
                "tool_call_template": revision_template
            }),
        ),
        (
            "download_file_media",
            true,
            json!({
                "name": "download_file_media",
                "description": "Stream a Google Drive binary blob file directly to disk using --out <path> (Drive REST v3 files.get?alt=media). Use this instead of download_file_content for large binary files (above ~20 MiB) that cannot fit in inline base64 MCP calls. For Google Docs/Sheets/Slides native files, use export_file_media instead.",
                "tags": ["http", "google", "drive"],
                "annotations": {"readOnlyHint": true},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "fileId": {"type": "string", "description": "The Google Drive file ID to download."},
                        "supportsAllDrives": {"type": "boolean", "description": "Whether the requesting application supports both My Drives and shared drives."},
                        "acknowledgeAbuse": {"type": "boolean", "description": "Acknowledge risk of downloading a file flagged as potential malware/spam."}
                    },
                    "required": ["fileId"]
                },
                "outputs": {"type": "object"},
                "provider": download_template,
                "tool_call_template": download_template
            }),
        ),
        (
            "export_file_media",
            true,
            json!({
                "name": "export_file_media",
                "description": "Export a Google Workspace native file (Google Docs, Sheets, or Slides) to a target MIME type and stream directly to disk using --out <path> (Drive REST v3 files.export). Common mimeTypes: application/pdf, application/vnd.openxmlformats-officedocument.wordprocessingml.document, application/vnd.openxmlformats-officedocument.spreadsheetml.sheet, text/csv, text/plain.",
                "tags": ["http", "google", "drive"],
                "annotations": {"readOnlyHint": true},
                "inputs": {
                    "type": "object",
                    "properties": {
                        "fileId": {"type": "string", "description": "The Google Drive file ID of the Docs/Sheets/Slides file to export."},
                        "mimeType": {"type": "string", "description": "Target export MIME type (for example: application/pdf, text/csv)."}
                    },
                    "required": ["fileId", "mimeType"]
                },
                "outputs": {"type": "object"},
                "provider": export_template,
                "tool_call_template": export_template
            }),
        ),
    ]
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
