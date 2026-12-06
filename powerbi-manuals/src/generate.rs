//! Hand-authored UTCP HTTP manual generator for the Microsoft Power BI REST API (`v1.0/myorg`).
//!
//! Covers workspaces (`groups`), apps, capacities, datasets / semantic models, live synchronous DAX
//! queries (`executeQueries`), dataset parameters and refresh history, push dataset rows, reports,
//! pages, asynchronous PDF/PPTX/PNG export + binary download, and dashboards/tiles.

use std::collections::BTreeSet;

use serde_json::{json, Map, Value};

pub const MANUAL_NAME: &str = "powerbi";
pub const HINT: &str = "Power BI workspaces, datasets, DAX queries, reports";
pub const POWERBI_BASE_URL: &str = "https://api.powerbi.com/v1.0/myorg";
pub const POWERBI_TOKEN_VAR: &str = "POWERBI_TOKEN";
pub const DEFAULT_OAUTH_SCOPE: &str = "https://analysis.windows.net/powerbi/api/.default";
pub const SCOPE_RESOURCE_PREFIX: &str = "https://analysis.windows.net/powerbi/api";

pub const UNTESTED_PREFIX: &str = "(untested) ";
pub const DELETE_NOTE: &str = " Delete only what the user asked for or what you created.";
pub const FILE_ANSWER: &str =
    "A file. utcp saves it (to the Downloads folder, or the path given with --out) and prints \
     {\"type\": \"file\", \"path\", \"mime_type\", \"bytes\", \"filename\"}.";

/// Write operations verified end-to-end against a sandbox workspace. Empty until exercised live.
pub const TESTED_WRITES: &[&str] = &[];

/// `POST` endpoints whose sole effect is synchronous read-only query evaluation.
pub const POST_READS: &[&str] = &["execute_dax_query", "execute_my_dax_query"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnswerKind {
    Json,
    BinaryFile,
}

struct ToolDef {
    name: &'static str,
    method: &'static str,
    path: &'static str,
    summary: &'static str,
    tags: &'static [&'static str],
    scopes: &'static [&'static str],
    inputs: Value,
    outputs: Value,
    answer: AnswerKind,
}

pub struct Generated {
    pub manual: Value,
    pub report: Value,
    pub scopes_markdown: String,
}

pub fn is_read_tool(method: &str, name: &str) -> bool {
    method == "GET" || POST_READS.contains(&name)
}

fn group_id_prop() -> Value {
    json!({
        "type": "string",
        "format": "uuid",
        "description": "Target Power BI workspace (groupId) GUID."
    })
}

fn dataset_id_prop() -> Value {
    json!({
        "type": "string",
        "format": "uuid",
        "description": "Target Power BI dataset / semantic model (datasetId) GUID."
    })
}

fn report_id_prop() -> Value {
    json!({
        "type": "string",
        "format": "uuid",
        "description": "Target Power BI report (reportId) GUID."
    })
}

fn dashboard_id_prop() -> Value {
    json!({
        "type": "string",
        "format": "uuid",
        "description": "Target Power BI dashboard (dashboardId) GUID."
    })
}

fn dax_queries_prop() -> Value {
    json!({
        "type": "array",
        "description": "DAX queries to evaluate, e.g. [{\"query\": \"EVALUATE TOPN(100, 'Sales')\"}].",
        "items": {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "DAX query expression starting with EVALUATE (and optional DEFINE)."
                }
            },
            "required": ["query"]
        }
    })
}

fn dax_serializer_settings_prop() -> Value {
    json!({
        "type": "object",
        "description": "Optional serialization settings, e.g. {\"includeNulls\": true}.",
        "properties": {
            "includeNulls": {
                "type": "boolean",
                "description": "Include columns whose values are null/blank in returned row objects."
            }
        }
    })
}

fn dax_impersonated_user_prop() -> Value {
    json!({
        "type": "string",
        "description": "Optional UPN (user@domain) to impersonate when evaluating Row-Level Security (RLS) rules."
    })
}

fn dax_query_outputs() -> Value {
    json!({
        "type": "object",
        "properties": {
            "informationProtectionLabel": { "type": "object" },
            "results": {
                "type": "array",
                "description": "Query results matching the input queries array; each result holds tables[].rows[].",
                "items": {
                    "type": "object",
                    "properties": {
                        "tables": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "rows": {
                                        "type": "array",
                                        "items": { "type": "object" }
                                    },
                                    "error": { "type": "object" }
                                }
                            }
                        },
                        "error": { "type": "object" }
                    }
                }
            },
            "error": { "type": "object" }
        }
    })
}

fn odata_list_output(item_properties: Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "@odata.context": { "type": "string" },
            "value": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": item_properties
                }
            }
        }
    })
}

fn dataset_item_props() -> Value {
    json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "configuredBy": { "type": "string" },
        "isRefreshable": { "type": "boolean" },
        "isEffectiveIdentityRequired": { "type": "boolean" },
        "isOnPremGatewayRequired": { "type": "boolean" },
        "targetStorageMode": { "type": "string" },
        "createdDate": { "type": "string", "format": "date-time" },
        "webUrl": { "type": "string", "format": "uri" }
    })
}

fn report_item_props() -> Value {
    json!({
        "id": { "type": "string" },
        "name": { "type": "string" },
        "reportType": { "type": "string" },
        "datasetId": { "type": "string" },
        "datasetWorkspaceId": { "type": "string" },
        "webUrl": { "type": "string", "format": "uri" },
        "embedUrl": { "type": "string", "format": "uri" },
        "description": { "type": "string" }
    })
}

fn tool_definitions() -> Vec<ToolDef> {
    vec![
        // --- Workspaces, Apps & Capacities (5 tools: 4 reads, 1 write) ---
        ToolDef {
            name: "list_workspaces",
            method: "GET",
            path: "/groups",
            summary: "List Power BI workspaces (groups) the signed-in user belongs to.",
            tags: &["powerbi", "workspaces", "groups"],
            scopes: &["Workspace.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "$filter": {
                        "type": "string",
                        "description": "Optional OData filter expression, e.g. \"contains(name,'Sales')\"."
                    },
                    "$top": {
                        "type": "integer",
                        "description": "Optional maximum number of workspaces to return."
                    },
                    "$skip": {
                        "type": "integer",
                        "description": "Optional number of workspaces to skip."
                    }
                },
                "required": []
            }),
            outputs: odata_list_output(json!({
                "id": { "type": "string", "format": "uuid" },
                "name": { "type": "string" },
                "isReadOnly": { "type": "boolean" },
                "isOnDedicatedCapacity": { "type": "boolean" },
                "capacityId": { "type": "string" },
                "type": { "type": "string" },
                "state": { "type": "string" }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "create_workspace",
            method: "POST",
            path: "/groups?workspaceV2=True",
            summary: "Create a new Power BI v2 workspace.",
            tags: &["powerbi", "workspaces", "groups"],
            scopes: &["Workspace.ReadWrite.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Display name for the new Power BI v2 workspace."
                    }
                },
                "required": ["name"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "format": "uuid" },
                    "name": { "type": "string" },
                    "isOnDedicatedCapacity": { "type": "boolean" },
                    "type": { "type": "string" }
                }
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_workspace_users",
            method: "GET",
            path: "/groups/{groupId}/users",
            summary: "List users, groups, and service principals with access to a Power BI workspace.",
            tags: &["powerbi", "workspaces", "users", "permissions"],
            scopes: &["Workspace.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop()
                },
                "required": ["groupId"]
            }),
            outputs: odata_list_output(json!({
                "identifier": { "type": "string" },
                "displayName": { "type": "string" },
                "emailAddress": { "type": "string" },
                "groupUserAccessRight": { "type": "string" },
                "principalType": { "type": "string" }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_capacities",
            method: "GET",
            path: "/capacities",
            summary: "List Power BI Premium and Fabric capacities accessible to the user.",
            tags: &["powerbi", "capacities", "fabric"],
            scopes: &["Capacity.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
            outputs: odata_list_output(json!({
                "id": { "type": "string", "format": "uuid" },
                "displayName": { "type": "string" },
                "sku": { "type": "string" },
                "state": { "type": "string" },
                "region": { "type": "string" },
                "admins": { "type": "array", "items": { "type": "string" } }
            })),
            answer: AnswerKind::Json,
        },
        // --- Datasets / Semantic Models & Live DAX Queries (13 tools: 9 reads, 4 writes) ---
        ToolDef {
            name: "list_my_datasets",
            method: "GET",
            path: "/datasets",
            summary: "List Power BI datasets (semantic models) in the signed-in user's personal My Workspace.",
            tags: &["powerbi", "datasets", "semantic-models"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
            outputs: odata_list_output(dataset_item_props()),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_workspace_datasets",
            method: "GET",
            path: "/groups/{groupId}/datasets",
            summary: "List Power BI datasets (semantic models) in a workspace.",
            tags: &["powerbi", "datasets", "semantic-models", "workspaces"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop()
                },
                "required": ["groupId"]
            }),
            outputs: odata_list_output(dataset_item_props()),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "get_dataset",
            method: "GET",
            path: "/groups/{groupId}/datasets/{datasetId}",
            summary: "Get metadata, configuredBy, isRefreshable, and targetStorageMode for a Power BI dataset.",
            tags: &["powerbi", "datasets", "semantic-models"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop()
                },
                "required": ["groupId", "datasetId"]
            }),
            outputs: json!({
                "type": "object",
                "properties": dataset_item_props()
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "execute_dax_query",
            method: "POST",
            path: "/groups/{groupId}/datasets/{datasetId}/executeQueries",
            summary: "Execute a live DAX query (EVALUATE ...) against a Power BI semantic model in a workspace and return JSON rows.",
            tags: &["powerbi", "datasets", "semantic-models", "dax", "query"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop(),
                    "queries": dax_queries_prop(),
                    "serializerSettings": dax_serializer_settings_prop(),
                    "impersonatedUserName": dax_impersonated_user_prop()
                },
                "required": ["groupId", "datasetId", "queries"]
            }),
            outputs: dax_query_outputs(),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "execute_my_dax_query",
            method: "POST",
            path: "/datasets/{datasetId}/executeQueries",
            summary: "Execute a live DAX query (EVALUATE ...) against a Power BI dataset in My Workspace.",
            tags: &["powerbi", "datasets", "semantic-models", "dax", "query"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "datasetId": dataset_id_prop(),
                    "queries": dax_queries_prop(),
                    "serializerSettings": dax_serializer_settings_prop(),
                    "impersonatedUserName": dax_impersonated_user_prop()
                },
                "required": ["datasetId", "queries"]
            }),
            outputs: dax_query_outputs(),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_dataset_datasources",
            method: "GET",
            path: "/groups/{groupId}/datasets/{datasetId}/datasources",
            summary: "List upstream data sources connected to a Power BI dataset.",
            tags: &["powerbi", "datasets", "datasources"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop()
                },
                "required": ["groupId", "datasetId"]
            }),
            outputs: odata_list_output(json!({
                "datasourceType": { "type": "string" },
                "datasourceId": { "type": "string" },
                "gatewayId": { "type": "string" },
                "connectionDetails": { "type": "object" }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_dataset_parameters",
            method: "GET",
            path: "/groups/{groupId}/datasets/{datasetId}/parameters",
            summary: "List Power Query (M) parameters defined on a Power BI dataset.",
            tags: &["powerbi", "datasets", "parameters", "power-query"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop()
                },
                "required": ["groupId", "datasetId"]
            }),
            outputs: odata_list_output(json!({
                "name": { "type": "string" },
                "type": { "type": "string" },
                "currentValue": { "type": "string" },
                "isRequired": { "type": "boolean" },
                "suggestedValues": { "type": "array", "items": { "type": "string" } }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "update_dataset_parameters",
            method: "POST",
            path: "/groups/{groupId}/datasets/{datasetId}/Default.UpdateParameters",
            summary: "Update Power Query parameter values on a Power BI dataset.",
            tags: &["powerbi", "datasets", "parameters", "power-query"],
            scopes: &["Dataset.ReadWrite.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop(),
                    "updateDetails": {
                        "type": "array",
                        "description": "Parameter updates to apply: [{\"name\": \"...\", \"newValue\": \"...\"}].",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": {
                                    "type": "string",
                                    "description": "Parameter name."
                                },
                                "newValue": {
                                    "type": "string",
                                    "description": "New parameter value as text."
                                }
                            },
                            "required": ["name", "newValue"]
                        }
                    }
                },
                "required": ["groupId", "datasetId", "updateDetails"]
            }),
            outputs: json!({
                "type": "null",
                "description": "No response body (HTTP 200 OK)."
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_refresh_history",
            method: "GET",
            path: "/groups/{groupId}/datasets/{datasetId}/refreshes",
            summary: "List recent refresh runs, status, start/end times, and error details for a Power BI dataset.",
            tags: &["powerbi", "datasets", "refresh", "history"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop(),
                    "$top": {
                        "type": "integer",
                        "description": "Optional maximum number of recent refresh entries to return."
                    }
                },
                "required": ["groupId", "datasetId"]
            }),
            outputs: odata_list_output(json!({
                "requestId": { "type": "string" },
                "id": { "type": "integer" },
                "refreshType": { "type": "string" },
                "startTime": { "type": "string", "format": "date-time" },
                "endTime": { "type": "string", "format": "date-time" },
                "status": { "type": "string" },
                "serviceExceptionJson": { "type": "string" }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "refresh_dataset",
            method: "POST",
            path: "/groups/{groupId}/datasets/{datasetId}/refreshes",
            summary: "Trigger an on-demand data refresh for a Power BI dataset.",
            tags: &["powerbi", "datasets", "refresh"],
            scopes: &["Dataset.ReadWrite.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop(),
                    "notifyOption": {
                        "type": "string",
                        "enum": ["MailOnFailure", "MailOnCompletion", "NoNotification"],
                        "description": "Email notification option for the refresh run."
                    },
                    "type": {
                        "type": "string",
                        "description": "Optional enhanced refresh type (e.g. Full, ClearValues, Calculate, DataOnly, Automatic, Defragment)."
                    },
                    "objects": {
                        "type": "array",
                        "description": "Optional tables/partitions to refresh in an enhanced refresh.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "table": { "type": "string" },
                                "partition": { "type": "string" }
                            },
                            "required": ["table"]
                        }
                    }
                },
                "required": ["groupId", "datasetId"]
            }),
            outputs: json!({
                "type": "null",
                "description": "Refresh queued asynchronously (HTTP 202 Accepted); poll powerbi.list_refresh_history."
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_push_tables",
            method: "GET",
            path: "/groups/{groupId}/datasets/{datasetId}/tables",
            summary: "List tables and schemas on a Power BI push dataset.",
            tags: &["powerbi", "datasets", "tables", "push"],
            scopes: &["Dataset.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop()
                },
                "required": ["groupId", "datasetId"]
            }),
            outputs: odata_list_output(json!({
                "name": { "type": "string" },
                "columns": { "type": "array", "items": { "type": "object" } },
                "measures": { "type": "array", "items": { "type": "object" } },
                "rows": { "type": "array", "items": { "type": "object" } },
                "isHidden": { "type": "boolean" }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "post_table_rows",
            method: "POST",
            path: "/groups/{groupId}/datasets/{datasetId}/tables/{tableName}/rows",
            summary: "Append rows into a Power BI push dataset table.",
            tags: &["powerbi", "datasets", "tables", "rows", "push"],
            scopes: &["Dataset.ReadWrite.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop(),
                    "tableName": {
                        "type": "string",
                        "description": "Target push dataset table name."
                    },
                    "rows": {
                        "type": "array",
                        "description": "Row objects matching the push dataset table schema.",
                        "items": { "type": "object" }
                    }
                },
                "required": ["groupId", "datasetId", "tableName", "rows"]
            }),
            outputs: json!({
                "type": "null",
                "description": "Rows appended (HTTP 200 OK)."
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "delete_table_rows",
            method: "DELETE",
            path: "/groups/{groupId}/datasets/{datasetId}/tables/{tableName}/rows",
            summary: "Clear all rows from a Power BI push dataset table.",
            tags: &["powerbi", "datasets", "tables", "rows", "push", "delete"],
            scopes: &["Dataset.ReadWrite.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "datasetId": dataset_id_prop(),
                    "tableName": {
                        "type": "string",
                        "description": "Target push dataset table name."
                    }
                },
                "required": ["groupId", "datasetId", "tableName"]
            }),
            outputs: json!({
                "type": "null",
                "description": "Rows cleared (HTTP 200 OK)."
            }),
            answer: AnswerKind::Json,
        },
        // --- Reports, Pages, Dashboards & File Export (9 tools: 8 reads, 1 write) ---
        ToolDef {
            name: "list_my_reports",
            method: "GET",
            path: "/reports",
            summary: "List Power BI reports in My Workspace.",
            tags: &["powerbi", "reports"],
            scopes: &["Report.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {},
                "required": []
            }),
            outputs: odata_list_output(report_item_props()),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_workspace_reports",
            method: "GET",
            path: "/groups/{groupId}/reports",
            summary: "List Power BI reports in a workspace.",
            tags: &["powerbi", "reports", "workspaces"],
            scopes: &["Report.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop()
                },
                "required": ["groupId"]
            }),
            outputs: odata_list_output(report_item_props()),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "get_report",
            method: "GET",
            path: "/groups/{groupId}/reports/{reportId}",
            summary: "Get metadata, datasetId, and webUrl for a Power BI report.",
            tags: &["powerbi", "reports"],
            scopes: &["Report.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "reportId": report_id_prop()
                },
                "required": ["groupId", "reportId"]
            }),
            outputs: json!({
                "type": "object",
                "properties": report_item_props()
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_report_pages",
            method: "GET",
            path: "/groups/{groupId}/reports/{reportId}/pages",
            summary: "List pages/tabs (name, displayName, order) inside a Power BI report.",
            tags: &["powerbi", "reports", "pages", "tabs"],
            scopes: &["Report.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "reportId": report_id_prop()
                },
                "required": ["groupId", "reportId"]
            }),
            outputs: odata_list_output(json!({
                "name": { "type": "string" },
                "displayName": { "type": "string" },
                "order": { "type": "integer" }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "start_report_export",
            method: "POST",
            path: "/groups/{groupId}/reports/{reportId}/ExportTo",
            summary: "Start an asynchronous export of a Power BI report to PDF, PowerPoint (.pptx), or PNG and return exportId.",
            tags: &["powerbi", "reports", "export", "pdf", "pptx", "png"],
            scopes: &["Report.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "reportId": report_id_prop(),
                    "format": {
                        "type": "string",
                        "enum": ["PDF", "PPTX", "PNG"],
                        "description": "Target export file format (PDF, PPTX, or PNG)."
                    },
                    "powerBIReportConfiguration": {
                        "type": "object",
                        "description": "Optional page list, bookmark, reportLevelFilters, or RLS identities for the exported report.",
                        "properties": {
                            "pages": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "pageName": { "type": "string" },
                                        "visualName": { "type": "string" }
                                    },
                                    "required": ["pageName"]
                                }
                            },
                            "defaultBookmark": { "type": "object" },
                            "reportLevelFilters": { "type": "array", "items": { "type": "object" } },
                            "identities": { "type": "array", "items": { "type": "object" } },
                            "settings": { "type": "object" }
                        }
                    }
                },
                "required": ["groupId", "reportId", "format"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Export job ID (exportId) passed to get_report_export_status and download_exported_report." },
                    "createdDateTime": { "type": "string", "format": "date-time" },
                    "lastActionDateTime": { "type": "string", "format": "date-time" },
                    "reportId": { "type": "string" },
                    "reportName": { "type": "string" },
                    "status": { "type": "string" },
                    "percentComplete": { "type": "integer" },
                    "expirationTime": { "type": "string", "format": "date-time" }
                }
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "get_report_export_status",
            method: "GET",
            path: "/groups/{groupId}/reports/{reportId}/exports/{exportId}",
            summary: "Poll status (Running, Succeeded, Failed) and percentComplete of a Power BI report export job.",
            tags: &["powerbi", "reports", "export", "status"],
            scopes: &["Report.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "reportId": report_id_prop(),
                    "exportId": {
                        "type": "string",
                        "description": "Export job ID returned by powerbi.start_report_export."
                    }
                },
                "required": ["groupId", "reportId", "exportId"]
            }),
            outputs: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "status": { "type": "string" },
                    "percentComplete": { "type": "integer" },
                    "resourceLocation": { "type": "string", "format": "uri" },
                    "resourceFileExtension": { "type": "string" },
                    "expirationTime": { "type": "string", "format": "date-time" }
                }
            }),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "download_exported_report",
            method: "GET",
            path: "/groups/{groupId}/reports/{reportId}/exports/{exportId}/file",
            summary: "Download the finished PDF, PPTX, or PNG file from a succeeded Power BI report export (--out to save to a path).",
            tags: &["powerbi", "reports", "export", "download", "pdf", "pptx", "png"],
            scopes: &["Report.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "reportId": report_id_prop(),
                    "exportId": {
                        "type": "string",
                        "description": "Export job ID whose status has reached Succeeded."
                    }
                },
                "required": ["groupId", "reportId", "exportId"]
            }),
            outputs: json!({}),
            answer: AnswerKind::BinaryFile,
        },
        ToolDef {
            name: "list_workspace_dashboards",
            method: "GET",
            path: "/groups/{groupId}/dashboards",
            summary: "List Power BI dashboards in a workspace.",
            tags: &["powerbi", "dashboards", "workspaces"],
            scopes: &["Dashboard.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop()
                },
                "required": ["groupId"]
            }),
            outputs: odata_list_output(json!({
                "id": { "type": "string", "format": "uuid" },
                "displayName": { "type": "string" },
                "isReadOnly": { "type": "boolean" },
                "webUrl": { "type": "string", "format": "uri" },
                "embedUrl": { "type": "string", "format": "uri" }
            })),
            answer: AnswerKind::Json,
        },
        ToolDef {
            name: "list_dashboard_tiles",
            method: "GET",
            path: "/groups/{groupId}/dashboards/{dashboardId}/tiles",
            summary: "List visual tiles and source report/dataset links on a Power BI dashboard.",
            tags: &["powerbi", "dashboards", "tiles"],
            scopes: &["Dashboard.Read.All"],
            inputs: json!({
                "type": "object",
                "properties": {
                    "groupId": group_id_prop(),
                    "dashboardId": dashboard_id_prop()
                },
                "required": ["groupId", "dashboardId"]
            }),
            outputs: odata_list_output(json!({
                "id": { "type": "string", "format": "uuid" },
                "title": { "type": "string" },
                "subTitle": { "type": "string" },
                "reportId": { "type": "string" },
                "datasetId": { "type": "string" },
                "embedUrl": { "type": "string", "format": "uri" },
                "rowSpan": { "type": "integer" },
                "colSpan": { "type": "integer" }
            })),
            answer: AnswerKind::Json,
        },
    ]
}

fn build_tool(def: &ToolDef, auth_header: &str) -> (Value, bool, bool) {
    let is_read = is_read_tool(def.method, def.name);
    let is_write = !is_read;
    let is_untested = is_write && !TESTED_WRITES.contains(&def.name);

    let mut description = String::new();
    if is_untested {
        description.push_str(UNTESTED_PREFIX);
    }
    description.push_str(def.summary);
    if def.method == "DELETE" {
        description.push_str(DELETE_NOTE);
    }

    let mut tags: Vec<Value> = def.tags.iter().map(|t| json!(t)).collect();
    if is_untested && !tags.iter().any(|t| t.as_str() == Some("untested")) {
        tags.push(json!("untested"));
    }

    let outputs = match def.answer {
        AnswerKind::Json => def.outputs.clone(),
        AnswerKind::BinaryFile => json!({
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
    };

    let mut template = Map::new();
    template.insert("call_template_type".into(), json!("http"));
    template.insert("http_method".into(), json!(def.method));
    template.insert(
        "url".into(),
        json!(format!("{POWERBI_BASE_URL}{}", def.path)),
    );
    template.insert(
        "headers".into(),
        json!({
            "Authorization": auth_header
        }),
    );
    if def.answer == AnswerKind::BinaryFile {
        template.insert("response_type".into(), json!("file"));
    }

    let tool = json!({
        "name": def.name,
        "description": description,
        "tags": tags,
        "inputs": def.inputs,
        "outputs": outputs,
        "tool_call_template": Value::Object(template)
    });

    (tool, is_write, is_untested)
}

pub fn generate(read_only: bool) -> Generated {
    let auth_header = format!("Bearer ${{{POWERBI_TOKEN_VAR}}}");
    let defs = tool_definitions();

    let mut tools = Vec::new();
    let mut reads = 0usize;
    let mut writes = 0usize;
    let mut untested_writes = 0usize;
    let mut omitted_writes = 0usize;
    let mut scopes = BTreeSet::new();

    for def in &defs {
        let is_read = is_read_tool(def.method, def.name);
        if read_only && !is_read {
            omitted_writes += 1;
            continue;
        }
        for &s in def.scopes {
            scopes.insert(s.to_string());
        }
        let (tool, is_w, is_untested) = build_tool(def, &auth_header);
        if is_w {
            writes += 1;
            if is_untested {
                untested_writes += 1;
            }
        } else {
            reads += 1;
        }
        tools.push(tool);
    }

    let mode_suffix = if read_only { " (read-only)" } else { "" };
    let manual = json!({
        "utcp_version": "1.0.0",
        "manual_version": env!("CARGO_PKG_VERSION"),
        "description": format!("{HINT}{mode_suffix}."),
        "tools": tools
    });

    let delegated_scopes: Vec<String> = scopes
        .iter()
        .map(|s| format!("{SCOPE_RESOURCE_PREFIX}/{s}"))
        .collect();

    let report = json!({
        "generator_version": env!("CARGO_PKG_VERSION"),
        "manual": MANUAL_NAME,
        "hint": HINT,
        "base_url": POWERBI_BASE_URL,
        "token_var": POWERBI_TOKEN_VAR,
        "oauth_default_scope": DEFAULT_OAUTH_SCOPE,
        "read_only": read_only,
        "total_tools": reads + writes,
        "reads": reads,
        "post_reads": POST_READS,
        "writes": writes,
        "untested_writes": untested_writes,
        "omitted_writes_in_read_only": omitted_writes,
        "required_scopes": scopes.iter().collect::<Vec<_>>(),
        "delegated_scope_uris": delegated_scopes,
    });

    let scope_bullets = scopes
        .iter()
        .map(|s| format!("- `{s}` (`{SCOPE_RESOURCE_PREFIX}/{s}`)"))
        .collect::<Vec<_>>()
        .join("\n");

    let scopes_md = format!(
        "# Delegated Scopes (`powerbi-manuals`)\n\n\
         Base URL: `{POWERBI_BASE_URL}`\n\n\
         Token placeholder: `${{{POWERBI_TOKEN_VAR}}}`\n\n\
         Default OAuth 2.0 resource scope (`oauth.toml`):\n\
         - `{DEFAULT_OAUTH_SCOPE}`\n\n\
         Granular Power BI delegated scopes for emitted tools{}:\n{}\n",
        mode_suffix, scope_bullets
    );

    Generated {
        manual,
        report,
        scopes_markdown: scopes_md,
    }
}
