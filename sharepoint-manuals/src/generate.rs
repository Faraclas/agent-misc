//! Hand-authored contract generator for SharePoint Online REST APIs (`/_api/`).
//!
//! Microsoft Graph v1.0 covers basic site, list, and drive CRUD (`ms-graph-manuals`), while modern
//! SharePoint `.aspx` page authoring (`CanvasContent1` webparts, draft/checkout/publish, comments),
//! full KQL search with refiners (`/_api/search/query`), SharePoint site groups/roles, navigation,
//! and Recycle Bin restore live on the tenant's SharePoint Online REST surface (`https://<host>/.../_api/`).

use serde_json::{json, Map, Value};

pub const MANUAL_NAME: &str = "sharepoint";
pub const HINT: &str = "SharePoint pages, webparts, search, groups, recycle bin";
pub const SHAREPOINT_TOKEN_VAR: &str = "SHAREPOINT_TOKEN";
pub const ODATA_JSON_MIME: &str = "application/json;odata=nometadata";
pub const DELETE_SAFETY_NOTE: &str = "Delete only what the user asked for or what you created.";

/// Write tools verified live against a sandbox SharePoint site. Any write tool not listed here
/// receives `(untested) ` at the start of its `description` and `"untested"` in `tags`.
pub const TESTED_WRITES: &[&str] = &[
    "create_site_page",
    "checkout_site_page",
    "save_site_page_draft",
    "publish_site_page",
    "delete_site_page",
    "post_page_comment",
    "ensure_site_user",
    "restore_recycle_bin_item",
];

pub struct Generated {
    pub host: String,
    pub manual: Value,
    pub report: Value,
    pub scopes_markdown: String,
}

struct ToolSpec {
    name: &'static str,
    method: &'static str,
    url_path: &'static str,
    description: &'static str,
    tags: &'static [&'static str],
    inputs: Value,
    outputs: Value,
}

/// Validate and normalize a SharePoint Online DNS hostname (e.g. `contoso.sharepoint.com`).
pub fn validate_host(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err(
            "--host cannot be empty (expected a DNS hostname such as contoso.sharepoint.com)"
                .into(),
        );
    }
    if raw.len() > 253 {
        return Err(format!(
            "invalid --host '{raw}': hostname exceeds 253 characters"
        ));
    }
    if !raw
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err(format!(
            "invalid --host '{raw}': expected a clean DNS hostname \
             (ASCII letters, digits, '-', and '.', with no scheme, port, '/', ':', '@', or whitespace)"
        ));
    }
    if !raw.contains('.') {
        return Err(format!(
            "invalid --host '{raw}': hostname must contain at least one '.' \
             (for example contoso.sharepoint.com)"
        ));
    }
    let labels: Vec<&str> = raw.split('.').collect();
    for label in &labels {
        if label.is_empty() {
            return Err(format!(
                "invalid --host '{raw}': hostname has an empty label"
            ));
        }
        if label.len() > 63 {
            return Err(format!(
                "invalid --host '{raw}': label '{label}' exceeds 63 characters"
            ));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(format!(
                "invalid --host '{raw}': label '{label}' cannot start or end with '-'"
            ));
        }
    }
    if labels
        .last()
        .is_some_and(|tld| tld.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(format!(
            "invalid --host '{raw}': expected a DNS hostname, not a numeric IP address"
        ));
    }
    Ok(raw.to_ascii_lowercase())
}

fn collection_prop() -> Value {
    json!({
        "type": "string",
        "enum": ["sites", "teams"],
        "description": "SharePoint managed path collection ('sites' or 'teams')."
    })
}

fn site_prop() -> Value {
    json!({
        "type": "string",
        "description": "SharePoint site URL segment without slashes (e.g. 'Engineering' for /sites/Engineering)."
    })
}

fn page_id_prop() -> Value {
    json!({
        "type": "integer",
        "description": "Numeric SharePoint page ID in SitePages (from list_site_pages or create_site_page)."
    })
}

fn value_list_output(item_props: Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "value": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": item_props
                }
            }
        }
    })
}

fn tool_specs() -> Vec<ToolSpec> {
    vec![
        // --- Site & Web (4 read tools) ---
        ToolSpec {
            name: "get_web",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web",
            description: "Get SharePoint web metadata (Title, Description, ServerRelativeUrl, WebTemplate, Created).",
            tags: &["sharepoint", "site", "web", "metadata"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "$select": {
                        "type": "string",
                        "description": "Optional comma-separated web properties to select (e.g. 'Id,Title,Description,ServerRelativeUrl,WebTemplate,Created')."
                    }
                },
                "required": ["collection", "site"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Id": { "type": "string" },
                    "Title": { "type": "string" },
                    "Description": { "type": "string" },
                    "ServerRelativeUrl": { "type": "string" },
                    "Url": { "type": "string" },
                    "WebTemplate": { "type": "string" },
                    "Created": { "type": "string", "format": "date-time" }
                }
            }),
        },
        ToolSpec {
            name: "get_site_collection",
            method: "GET",
            url_path: "/{collection}/{site}/_api/site",
            description: "Get SharePoint site collection metadata (Id, Url, HubSiteId, IsHubSite, Usage).",
            tags: &["sharepoint", "site", "collection", "hub", "metadata"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "$select": {
                        "type": "string",
                        "description": "Optional comma-separated site collection properties to select (e.g. 'Id,Url,HubSiteId,IsHubSite,ReadOnly')."
                    }
                },
                "required": ["collection", "site"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Id": { "type": "string" },
                    "Url": { "type": "string" },
                    "HubSiteId": { "type": "string" },
                    "IsHubSite": { "type": "boolean" },
                    "Usage": { "type": "object" }
                }
            }),
        },
        ToolSpec {
            name: "get_current_user",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/currentuser",
            description: "Get the signed-in user's SharePoint site user record (numeric Id, Title, LoginName, Email, IsSiteAdmin).",
            tags: &["sharepoint", "user", "currentuser", "permissions"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop()
                },
                "required": ["collection", "site"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Id": { "type": "integer" },
                    "Title": { "type": "string" },
                    "LoginName": { "type": "string" },
                    "Email": { "type": "string" },
                    "UserPrincipalName": { "type": "string" },
                    "IsSiteAdmin": { "type": "boolean" }
                }
            }),
        },
        ToolSpec {
            name: "list_subwebs",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/webinfos",
            description: "List subsites directly beneath a SharePoint site.",
            tags: &["sharepoint", "site", "subwebs", "subsites"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop()
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "string" },
                "Title": { "type": "string" },
                "Description": { "type": "string" },
                "ServerRelativeUrl": { "type": "string" },
                "WebTemplate": { "type": "string" },
                "Created": { "type": "string", "format": "date-time" }
            })),
        },
        // --- Modern Site Pages & WebParts (9 tools: 3 reads, 6 writes) ---
        ToolSpec {
            name: "list_site_pages",
            method: "GET",
            url_path: "/{collection}/{site}/_api/sitepages/pages",
            description: "List modern SharePoint .aspx pages in SitePages (Id, Title, Url, FileName, PromotedState).",
            tags: &["sharepoint", "pages", "sitepages", "modern", "aspx"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "$select": {
                        "type": "string",
                        "description": "Optional comma-separated page properties to select (e.g. 'Id,Title,Url,FileName,PromotedState,Modified')."
                    },
                    "$top": {
                        "type": "integer",
                        "description": "Optional maximum number of pages to return."
                    }
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "integer" },
                "Title": { "type": "string" },
                "Url": { "type": "string" },
                "FileName": { "type": "string" },
                "PromotedState": { "type": "integer" },
                "Modified": { "type": "string", "format": "date-time" }
            })),
        },
        ToolSpec {
            name: "get_site_page",
            method: "GET",
            url_path: "/{collection}/{site}/_api/sitepages/pages({page_id})",
            description: "Get full modern SharePoint page content including CanvasContent1 webpart/HTML payload, LayoutWebpartsContent, Title, and Description.",
            tags: &["sharepoint", "pages", "sitepages", "modern", "webparts", "canvascontent1"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "page_id": page_id_prop()
                },
                "required": ["collection", "site", "page_id"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Id": { "type": "integer" },
                    "Title": { "type": "string" },
                    "Description": { "type": "string" },
                    "FileName": { "type": "string" },
                    "Url": { "type": "string" },
                    "PageLayoutType": { "type": "string" },
                    "PromotedState": { "type": "integer" },
                    "CanvasContent1": { "type": "string" },
                    "LayoutWebpartsContent": { "type": "string" }
                }
            }),
        },
        ToolSpec {
            name: "create_site_page",
            method: "POST",
            url_path: "/{collection}/{site}/_api/sitepages/pages",
            description: "Create a new modern SharePoint .aspx page draft in SitePages and return its numeric Id.",
            tags: &["sharepoint", "pages", "sitepages", "modern", "create"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "Title": {
                        "type": "string",
                        "description": "Title of the new modern SharePoint page."
                    },
                    "PageLayoutType": {
                        "type": "string",
                        "default": "Article",
                        "description": "Modern page layout type (default/example 'Article'; also 'Home' or 'SingleWebPartAppPage')."
                    },
                    "PromotedState": {
                        "type": "integer",
                        "description": "Optional promotion state: 0 for a regular page, 2 for a news post."
                    }
                },
                "required": ["collection", "site", "Title"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Id": { "type": "integer" },
                    "Title": { "type": "string" },
                    "FileName": { "type": "string" },
                    "Url": { "type": "string" },
                    "PageLayoutType": { "type": "string" },
                    "PromotedState": { "type": "integer" }
                }
            }),
        },
        ToolSpec {
            name: "checkout_site_page",
            method: "POST",
            url_path: "/{collection}/{site}/_api/sitepages/pages({page_id})/checkoutpage",
            description: "Check out an existing modern SharePoint page for editing before calling save_site_page_draft.",
            tags: &["sharepoint", "pages", "sitepages", "modern", "checkout"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "page_id": page_id_prop()
                },
                "required": ["collection", "site", "page_id"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Id": { "type": "integer" },
                    "Title": { "type": "string" }
                }
            }),
        },
        ToolSpec {
            name: "save_site_page_draft",
            method: "POST",
            url_path: "/{collection}/{site}/_api/sitepages/pages({page_id})/savepageasdraft",
            description: "Save HTML and webpart layout changes (CanvasContent1) to a checked-out modern SharePoint page draft.",
            tags: &["sharepoint", "pages", "sitepages", "modern", "webparts", "canvascontent1", "draft"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "page_id": page_id_prop(),
                    "Title": {
                        "type": "string",
                        "description": "Page title saved on the draft."
                    },
                    "CanvasContent1": {
                        "type": "string",
                        "description": "JSON-serialized array of modern webpart/text controls, e.g. '[{\"controlType\":4,\"id\":\"1212fc8d-dd6b-408a-8d5d-9f1cc787efbb\",\"position\":{\"controlIndex\":1,\"sectionIndex\":1,\"sectionFactor\":12,\"zoneIndex\":1,\"layoutIndex\":1},\"innerHTML\":\"<p>Hello</p>\"}]'."
                    },
                    "Description": {
                        "type": "string",
                        "description": "Optional short page description / summary."
                    },
                    "TopicHeader": {
                        "type": "string",
                        "description": "Optional topic header text shown above the page title."
                    },
                    "BannerImageUrl": {
                        "type": "string",
                        "description": "Optional header banner image URL."
                    },
                    "LayoutWebpartsContent": {
                        "type": "string",
                        "description": "Optional serialized title-area / layout webparts JSON string."
                    }
                },
                "required": ["collection", "site", "page_id", "Title", "CanvasContent1"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "value": { "type": "boolean" }
                }
            }),
        },
        ToolSpec {
            name: "publish_site_page",
            method: "POST",
            url_path: "/{collection}/{site}/_api/sitepages/pages({page_id})/publish",
            description: "Publish a modern SharePoint page draft so changes become visible to site readers.",
            tags: &["sharepoint", "pages", "sitepages", "modern", "publish"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "page_id": page_id_prop()
                },
                "required": ["collection", "site", "page_id"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "value": { "type": "boolean" }
                }
            }),
        },
        ToolSpec {
            name: "delete_site_page",
            method: "POST",
            url_path: "/{collection}/{site}/_api/web/lists/getbytitle('Site Pages')/items({page_id})/recycle",
            description: "Move a modern SharePoint page in Site Pages to the site Recycle Bin by numeric page ID (returns Recycle Bin item GUID in value).",
            tags: &["sharepoint", "pages", "sitepages", "modern", "delete", "recycle"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "page_id": page_id_prop()
                },
                "required": ["collection", "site", "page_id"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "value": { "type": "string" }
                }
            }),
        },
        ToolSpec {
            name: "list_page_comments",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/lists/getbytitle('Site Pages')/items({page_id})/comments",
            description: "List discussion comments posted on a modern SharePoint page.",
            tags: &["sharepoint", "pages", "comments", "discussion"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "page_id": page_id_prop()
                },
                "required": ["collection", "site", "page_id"]
            }),
            outputs: value_list_output(json!({
                "id": { "type": "string" },
                "text": { "type": "string" },
                "author": { "type": "object" },
                "createdDate": { "type": "string", "format": "date-time" },
                "likeCount": { "type": "integer" },
                "replyCount": { "type": "integer" }
            })),
        },
        ToolSpec {
            name: "post_page_comment",
            method: "POST",
            url_path: "/{collection}/{site}/_api/web/lists/getbytitle('Site Pages')/items({page_id})/comments",
            description: "Post a comment on a modern SharePoint page.",
            tags: &["sharepoint", "pages", "comments", "discussion", "post"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "page_id": page_id_prop(),
                    "text": {
                        "type": "string",
                        "description": "Comment text to post on the modern SharePoint page."
                    }
                },
                "required": ["collection", "site", "page_id", "text"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "text": { "type": "string" },
                    "createdDate": { "type": "string", "format": "date-time" }
                }
            }),
        },
        // --- Native SharePoint Search (2 read tools) ---
        ToolSpec {
            name: "search_site_and_tenant",
            method: "GET",
            url_path: "/_api/search/query",
            description: "Run a SharePoint Search REST KQL query with managed properties, refiners, and site/path scoping.",
            tags: &["sharepoint", "search", "kql", "refiners", "managed-properties"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "querytext": {
                        "type": "string",
                        "description": "SharePoint KQL query wrapped in single quotes, e.g. \"'LabVIEW path:https://contoso.sharepoint.com/sites/Eng'\"."
                    },
                    "rowlimit": {
                        "type": "integer",
                        "description": "Optional maximum number of search result rows to return (e.g. 10, max 500)."
                    },
                    "startrow": {
                        "type": "integer",
                        "description": "Optional zero-based starting row offset for paging results."
                    },
                    "selectproperties": {
                        "type": "string",
                        "description": "Optional comma-separated managed properties wrapped in single quotes, e.g. \"'Title,Path,Author,LastModifiedTime'\"."
                    },
                    "refiners": {
                        "type": "string",
                        "description": "Optional managed property refiners wrapped in single quotes, e.g. \"'FileType,Author'\"."
                    },
                    "refinementfilters": {
                        "type": "string",
                        "description": "Optional refinement filter expression wrapped in single quotes, e.g. \"'FileType:equals(\\\"aspx\\\")'\"."
                    },
                    "sortlist": {
                        "type": "string",
                        "description": "Optional managed property sort order wrapped in single quotes, e.g. \"'LastModifiedTime:descending'\"."
                    },
                    "trimduplicates": {
                        "type": "boolean",
                        "description": "Optional duplicate-trimming toggle (defaults to true on SharePoint Search)."
                    }
                },
                "required": ["querytext"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "PrimaryQueryResult": { "type": "object" },
                    "ElapsedTime": { "type": "integer" }
                }
            }),
        },
        ToolSpec {
            name: "search_suggestions",
            method: "GET",
            url_path: "/_api/search/suggest",
            description: "Get SharePoint search query and people suggestions.",
            tags: &["sharepoint", "search", "suggestions", "autocomplete"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "querytext": {
                        "type": "string",
                        "description": "Query prefix wrapped in single quotes, e.g. \"'architecture'\"."
                    },
                    "inumberofquerysuggestions": {
                        "type": "integer",
                        "description": "Optional maximum number of query suggestions to return (e.g. 5)."
                    }
                },
                "required": ["querytext"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Queries": { "type": "array", "items": { "type": "object" } },
                    "PeopleNames": { "type": "array", "items": { "type": "string" } }
                }
            }),
        },
        // --- Groups, Permissions & Users (5 tools: 4 reads, 1 write) ---
        ToolSpec {
            name: "list_site_groups",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/sitegroups",
            description: "List SharePoint permission groups (Owners, Members, Visitors, custom groups) on a site.",
            tags: &["sharepoint", "groups", "sitegroups", "permissions", "owners", "members"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop()
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "integer" },
                "Title": { "type": "string" },
                "Description": { "type": "string" },
                "OwnerTitle": { "type": "string" }
            })),
        },
        ToolSpec {
            name: "list_site_group_users",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/sitegroups/getbyid({group_id})/users",
            description: "List members of a SharePoint site group by numeric group ID.",
            tags: &["sharepoint", "groups", "users", "members", "permissions"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "group_id": {
                        "type": "integer",
                        "description": "Numeric SharePoint group ID from list_site_groups."
                    }
                },
                "required": ["collection", "site", "group_id"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "integer" },
                "Title": { "type": "string" },
                "LoginName": { "type": "string" },
                "Email": { "type": "string" },
                "IsSiteAdmin": { "type": "boolean" }
            })),
        },
        ToolSpec {
            name: "list_role_definitions",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/roledefinitions",
            description: "List permission levels (Full Control, Edit, Contribute, Read) defined on a SharePoint site.",
            tags: &["sharepoint", "permissions", "roles", "roledefinitions"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop()
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "integer" },
                "Name": { "type": "string" },
                "Description": { "type": "string" },
                "RoleTypeKind": { "type": "integer" }
            })),
        },
        ToolSpec {
            name: "list_role_assignments",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/roleassignments",
            description: "List principals and their assigned permission levels on a SharePoint site (requires Site Owner / Enumerate Permissions access on the site).",
            tags: &["sharepoint", "permissions", "roles", "roleassignments", "acl"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "$expand": {
                        "type": "string",
                        "description": "Optional related properties to expand, e.g. 'Member,RoleDefinitionBindings'."
                    }
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "PrincipalId": { "type": "integer" },
                "Member": { "type": "object" },
                "RoleDefinitionBindings": { "type": "array", "items": { "type": "object" } }
            })),
        },
        ToolSpec {
            name: "ensure_site_user",
            method: "POST",
            url_path: "/{collection}/{site}/_api/web/ensureuser",
            description: "Ensure an Entra user is registered in the SharePoint site user info list and return their numeric Id.",
            tags: &["sharepoint", "users", "ensureuser", "permissions"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "logonName": {
                        "type": "string",
                        "description": "User principal name or claims login (e.g. 'user@contoso.com')."
                    }
                },
                "required": ["collection", "site", "logonName"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "Id": { "type": "integer" },
                    "Title": { "type": "string" },
                    "LoginName": { "type": "string" },
                    "Email": { "type": "string" }
                }
            }),
        },
        // --- Recycle Bin & Navigation (4 tools: 3 reads, 1 write) ---
        ToolSpec {
            name: "list_recycle_bin",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/recyclebin",
            description: "List deleted files, folders, list items, and pages in the site's first-stage SharePoint Recycle Bin.",
            tags: &["sharepoint", "recycle-bin", "recyclebin", "deleted"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "$top": {
                        "type": "integer",
                        "description": "Optional maximum number of Recycle Bin items to return."
                    }
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "string" },
                "Title": { "type": "string" },
                "LeafName": { "type": "string" },
                "DirName": { "type": "string" },
                "DeletedDate": { "type": "string", "format": "date-time" },
                "ItemType": { "type": "integer" },
                "ItemState": { "type": "integer" }
            })),
        },
        ToolSpec {
            name: "restore_recycle_bin_item",
            method: "POST",
            url_path: "/{collection}/{site}/_api/web/recyclebin('{item_id}')/restore",
            description: "Restore a deleted file, page, or list item from the SharePoint Recycle Bin back to its original location.",
            tags: &["sharepoint", "recycle-bin", "recyclebin", "restore", "undelete"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop(),
                    "item_id": {
                        "type": "string",
                        "description": "Recycle Bin item GUID from list_recycle_bin (e.g. '11111111-2222-3333-4444-555555555555')."
                    }
                },
                "required": ["collection", "site", "item_id"]
            }),
            outputs: json!({ "type": "object" }),
        },
        ToolSpec {
            name: "list_quick_launch_nav",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/navigation/quicklaunch",
            description: "List left-sidebar Quick Launch navigation links on a SharePoint site.",
            tags: &["sharepoint", "navigation", "quicklaunch", "sidebar", "links"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop()
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "integer" },
                "Title": { "type": "string" },
                "Url": { "type": "string" },
                "IsExternal": { "type": "boolean" }
            })),
        },
        ToolSpec {
            name: "list_top_navigation",
            method: "GET",
            url_path: "/{collection}/{site}/_api/web/navigation/topnavigationbar",
            description: "List top navigation bar links on a SharePoint site.",
            tags: &["sharepoint", "navigation", "topnavigationbar", "navbar", "links"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "collection": collection_prop(),
                    "site": site_prop()
                },
                "required": ["collection", "site"]
            }),
            outputs: value_list_output(json!({
                "Id": { "type": "integer" },
                "Title": { "type": "string" },
                "Url": { "type": "string" },
                "IsExternal": { "type": "boolean" }
            })),
        },
    ]
}

pub fn generate(host: &str, read_only: bool) -> Result<Generated, String> {
    generate_with(host, read_only, TESTED_WRITES)
}

pub fn generate_with(
    raw_host: &str,
    read_only: bool,
    tested_writes: &[&str],
) -> Result<Generated, String> {
    let host = validate_host(raw_host)?;
    let base = format!("https://{host}");
    let auth_header = format!("Bearer ${{{SHAREPOINT_TOKEN_VAR}}}");
    let specs = tool_specs();

    for &name in tested_writes {
        let is_known_write = specs.iter().any(|s| s.name == name && s.method != "GET");
        if !is_known_write {
            return Err(format!(
                "TESTED_WRITES names '{name}', which is not a write tool in {MANUAL_NAME}"
            ));
        }
    }

    let mut tools = Vec::new();
    let mut excluded_writes = Vec::new();
    let mut reads = 0usize;
    let mut writes = 0usize;
    let mut untested_writes = 0usize;

    for spec in specs {
        let is_read = spec.method == "GET";
        if read_only && !is_read {
            excluded_writes.push(spec.name);
            continue;
        }

        let mut description = spec.description.to_string();
        if spec.method == "DELETE" || spec.name.starts_with("delete_") {
            description.push(' ');
            description.push_str(DELETE_SAFETY_NOTE);
        }

        let mut tags: Vec<Value> = spec.tags.iter().map(|&t| json!(t)).collect();
        if is_read {
            reads += 1;
        } else {
            writes += 1;
            if !tested_writes.contains(&spec.name) {
                description = format!("(untested) {description}");
                tags.push(json!("untested"));
                untested_writes += 1;
            }
        }

        let mut headers = Map::new();
        headers.insert("Authorization".into(), json!(auth_header));
        headers.insert("Accept".into(), json!(ODATA_JSON_MIME));
        if spec.method != "GET" {
            headers.insert("Content-Type".into(), json!(ODATA_JSON_MIME));
        }
        if spec.method == "DELETE" {
            headers.insert("If-Match".into(), json!("*"));
        }

        tools.push(json!({
            "name": spec.name,
            "description": description,
            "tags": tags,
            "inputs": spec.inputs,
            "outputs": spec.outputs,
            "tool_call_template": {
                "call_template_type": "http",
                "http_method": spec.method,
                "url": format!("{base}{}", spec.url_path),
                "headers": headers
            }
        }));
    }

    let scopes: Vec<String> = if read_only {
        vec![format!("{base}/AllSites.Read")]
    } else {
        vec![
            format!("{base}/AllSites.Read"),
            format!("{base}/AllSites.Write"),
            format!("{base}/AllSites.Manage"),
            format!("{base}/AllSites.FullControl"),
        ]
    };
    let default_scope = format!("{base}/.default");

    let mode_suffix = if read_only { " (read-only)" } else { "" };
    let manual = json!({
        "utcp_version": "1.0.0",
        "manual_version": env!("CARGO_PKG_VERSION"),
        "description": format!("{HINT} ({host}{mode_suffix})."),
        "tools": tools
    });

    let report = json!({
        "generator_version": env!("CARGO_PKG_VERSION"),
        "manual": MANUAL_NAME,
        "hint": HINT,
        "host": host,
        "base_url": base,
        "token_var": SHAREPOINT_TOKEN_VAR,
        "read_only": read_only,
        "total_tools": reads + writes,
        "reads": reads,
        "writes": writes,
        "untested_writes": untested_writes,
        "default_scope": default_scope,
        "required_scopes": scopes,
        "excluded_when_read_only": excluded_writes
    });

    let scopes_list = scopes
        .iter()
        .map(|s| format!("- `{s}`"))
        .collect::<Vec<_>>()
        .join("\n");
    let scopes_markdown = format!(
        "# Delegated Scopes (`sharepoint-manuals`)\n\n\
         Target host: **`{host}`** (`{base}`)\n\n\
         Token placeholder: `${{{SHAREPOINT_TOKEN_VAR}}}`\n\n\
         Recommended OAuth 2.0 scope for `~/.config/utcp/oauth.toml`:\n\
         - `{default_scope}` (plus `offline_access`)\n\n\
         Underlying Office 365 SharePoint Online delegated permissions:\n\
         {scopes_list}\n"
    );

    Ok(Generated {
        host,
        manual,
        report,
        scopes_markdown,
    })
}
