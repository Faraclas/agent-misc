//! Hand-authored contract generator for Microsoft Work IQ REST and Microsoft 365 Copilot Graph APIs.
//!
//! Microsoft publishes no OpenAPI description for `workiq.svc.cloud.microsoft/rest`.
//! - Default mode (`EndpointTarget::WorkIqRest`) emits `create_conversation` and `chat` against
//!   `https://workiq.svc.cloud.microsoft/rest` (`api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask`).
//! - Graph mode (`EndpointTarget::CopilotChatGraph`, `--copilot-chat`) emits the three live-verified
//!   Microsoft Graph v1.0 M365 Copilot tools (`retrieve_context`, `list_meeting_ai_insights`,
//!   `get_meeting_ai_insight`) alongside `create_conversation` and `chat` on
//!   `https://graph.microsoft.com/beta/copilot`.

use serde_json::{json, Value};

pub const MANUAL_NAME: &str = "workiq";
pub const HINT: &str = "Work IQ and M365 Copilot Q&A, retrieval, and AI recaps";
pub const WORKIQ_BASE_URL: &str = "https://workiq.svc.cloud.microsoft/rest";
pub const COPILOT_V1_BASE_URL: &str = "https://graph.microsoft.com/v1.0/copilot";
pub const COPILOT_CHAT_BASE_URL: &str = "https://graph.microsoft.com/beta/copilot";
pub const WORKIQ_TOKEN_VAR: &str = "WORKIQ_TOKEN";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointTarget {
    /// Default: `https://workiq.svc.cloud.microsoft/rest` (`api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask`).
    WorkIqRest,
    /// Graph-hosted M365 Copilot APIs (`v1.0/copilot` retrieval & AI insights + `beta/copilot` chat).
    CopilotChatGraph,
}

impl EndpointTarget {
    pub fn chat_base_url(self) -> &'static str {
        match self {
            EndpointTarget::WorkIqRest => WORKIQ_BASE_URL,
            EndpointTarget::CopilotChatGraph => COPILOT_CHAT_BASE_URL,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EndpointTarget::WorkIqRest => "Work IQ REST API",
            EndpointTarget::CopilotChatGraph => {
                "Microsoft 365 Copilot APIs (Graph v1.0 retrieval/insights + beta chat)"
            }
        }
    }

    /// Delegated scopes needed for the v1.0 retrieval and meeting AI insights tools (`--copilot-chat` only).
    pub fn v1_scopes(self) -> &'static [&'static str] {
        match self {
            EndpointTarget::WorkIqRest => &[],
            EndpointTarget::CopilotChatGraph => &[
                "Files.Read.All",
                "Sites.Read.All",
                "OnlineMeetingAiInsight.Read.All",
            ],
        }
    }

    /// Delegated scopes needed for `create_conversation` and `chat`.
    pub fn chat_scopes(self) -> &'static [&'static str] {
        match self {
            EndpointTarget::WorkIqRest => &["api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask"],
            EndpointTarget::CopilotChatGraph => &[
                "Sites.Read.All",
                "Mail.Read",
                "People.Read.All",
                "OnlineMeetingTranscript.Read.All",
                "Chat.Read",
                "ChannelMessage.Read.All",
                "ExternalItem.Read.All",
            ],
        }
    }
}

pub struct Generated {
    pub manual: Value,
    pub report: Value,
    pub scopes_markdown: String,
}

fn build_v1_copilot_tools(auth_header: &str) -> Vec<Value> {
    let retrieve_context = json!({
        "name": "retrieve_context",
        "description": "Retrieve grounded Microsoft 365 Copilot semantic passages and extracts for RAG synthesis from SharePoint, OneDrive for Business, or Copilot Connectors. Returns ranked text extracts with relevanceScore, webUrl, sensitivityLabel, and optional resourceMetadata (such as title and author).",
        "tags": ["workiq", "copilot", "m365", "retrieval", "rag", "passages"],
        "inputs": {
            "type": "object",
            "properties": {
                "queryString": {
                    "type": "string",
                    "description": "Natural-language question or topic to retrieve relevant grounded passages for (up to 1,500 characters)."
                },
                "dataSource": {
                    "type": "string",
                    "enum": ["sharePoint", "oneDriveBusiness", "externalItem"],
                    "description": "M365 Copilot semantic index to query: 'sharePoint', 'oneDriveBusiness' (requires Files.Read.All and Sites.Read.All), or 'externalItem' (requires ExternalItem.Read.All)."
                },
                "filterExpression": {
                    "type": "string",
                    "description": "Optional KQL filter scoping the retrieval corpus (for example 'path:\"https://contoso.sharepoint.com/sites/Eng/*\"' or 'Author:\"Jane Doe\"')."
                },
                "resourceMetadata": {
                    "type": "array",
                    "description": "Optional metadata property names to include per hit (for example [\"title\", \"author\"]).",
                    "items": { "type": "string" }
                },
                "maximumNumberOfResults": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 25,
                    "description": "Maximum number of retrievalHits to return (1..25; server default 25)."
                },
                "dataSourceConfiguration": {
                    "type": "object",
                    "description": "Optional connector filter when dataSource is 'externalItem': {\"externalItem\": {\"connections\": [{\"connectionId\": \"...\"}]}}."
                }
            },
            "required": ["queryString", "dataSource"]
        },
        "outputs": {
            "type": "object",
            "properties": {
                "retrievalHits": {
                    "type": "array",
                    "description": "Grounded items matching queryString, each carrying extracts, webUrl, resourceType, resourceMetadata, and sensitivityLabel.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "webUrl": { "type": "string", "format": "uri" },
                            "resourceType": { "type": "string" },
                            "resourceMetadata": { "type": "object" },
                            "sensitivityLabel": { "type": "object" },
                            "extracts": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "text": { "type": "string" },
                                        "relevanceScore": { "type": "number" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
        "tool_call_template": {
            "call_template_type": "http",
            "http_method": "POST",
            "url": format!("{COPILOT_V1_BASE_URL}/retrieval"),
            "headers": {
                "Authorization": auth_header
            }
        }
    });

    let list_meeting_ai_insights = json!({
        "name": "list_meeting_ai_insights",
        "description": "List Microsoft 365 Copilot AI insight recap records (callAiInsight IDs and timestamps) generated for a transcribed online meeting. Pass an insight id to workiq.get_meeting_ai_insight for structured meeting notes and action items.",
        "tags": ["workiq", "copilot", "m365", "ai-insights", "recap"],
        "inputs": {
            "type": "object",
            "properties": {
                "userId": {
                    "type": "string",
                    "description": "Entra user object GUID (for example id from msgraph_users.get_me); 'me' is rejected with 400 Bad Request on /copilot/users/{userId} routes."
                },
                "onlineMeetingId": {
                    "type": "string",
                    "description": "Teams onlineMeeting ID (from msgraph_meetings.list_my_online_meetings_by_join_url or get_my_online_meeting)."
                }
            },
            "required": ["userId", "onlineMeetingId"]
        },
        "outputs": {
            "type": "object",
            "properties": {
                "value": {
                    "type": "array",
                    "description": "Available callAiInsight summary records for the meeting.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": { "type": "string" },
                            "callId": { "type": "string" },
                            "contentCorrelationId": { "type": "string" },
                            "createdDateTime": { "type": "string", "format": "date-time" },
                            "endDateTime": { "type": "string", "format": "date-time" }
                        }
                    }
                }
            }
        },
        "tool_call_template": {
            "call_template_type": "http",
            "http_method": "GET",
            "url": format!("{COPILOT_V1_BASE_URL}/users/{{userId}}/onlineMeetings/{{onlineMeetingId}}/aiInsights"),
            "headers": {
                "Authorization": auth_header
            }
        }
    });

    let get_meeting_ai_insight = json!({
        "name": "get_meeting_ai_insight",
        "description": "Get a Microsoft 365 Copilot AI meeting recap (callAiInsight), including structured meetingNotes (title, text, subpoints), actionItems (ownerDisplayName, title, text), and viewpoint mention events.",
        "tags": ["workiq", "copilot", "m365", "ai-insights", "recap", "action-items"],
        "inputs": {
            "type": "object",
            "properties": {
                "userId": {
                    "type": "string",
                    "description": "Entra user object GUID (for example id from msgraph_users.get_me); 'me' is rejected with 400 Bad Request on /copilot/users/{userId} routes."
                },
                "onlineMeetingId": {
                    "type": "string",
                    "description": "Teams onlineMeeting ID."
                },
                "aiInsightId": {
                    "type": "string",
                    "description": "callAiInsight ID returned by workiq.list_meeting_ai_insights."
                }
            },
            "required": ["userId", "onlineMeetingId", "aiInsightId"]
        },
        "outputs": {
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "callId": { "type": "string" },
                "contentCorrelationId": { "type": "string" },
                "createdDateTime": { "type": "string", "format": "date-time" },
                "endDateTime": { "type": "string", "format": "date-time" },
                "meetingNotes": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string" },
                            "text": { "type": "string" },
                            "subpoints": { "type": "array", "items": { "type": "object" } }
                        }
                    }
                },
                "actionItems": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string" },
                            "text": { "type": "string" },
                            "ownerDisplayName": { "type": "string" }
                        }
                    }
                },
                "viewpoint": { "type": "object" }
            }
        },
        "tool_call_template": {
            "call_template_type": "http",
            "http_method": "GET",
            "url": format!("{COPILOT_V1_BASE_URL}/users/{{userId}}/onlineMeetings/{{onlineMeetingId}}/aiInsights/{{aiInsightId}}"),
            "headers": {
                "Authorization": auth_header
            }
        }
    });

    vec![
        retrieve_context,
        list_meeting_ai_insights,
        get_meeting_ai_insight,
    ]
}

pub fn generate(target: EndpointTarget) -> Generated {
    let chat_base = target.chat_base_url();
    let auth_header = format!("Bearer ${{{WORKIQ_TOKEN_VAR}}}");

    let mut tools = match target {
        EndpointTarget::WorkIqRest => Vec::new(),
        EndpointTarget::CopilotChatGraph => build_v1_copilot_tools(&auth_header),
    };

    let create_conversation = json!({
        "name": "create_conversation",
        "description": "(untested) Start a multi-turn Work IQ or Microsoft 365 Copilot assistant conversation session and return its conversationId for workiq.chat.",
        "tags": ["workiq", "copilot", "m365", "conversation", "untested"],
        "inputs": {
            "type": "object",
            "properties": {},
            "required": []
        },
        "outputs": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Conversation ID passed as conversationId to workiq.chat." },
                "createdDateTime": { "type": "string", "format": "date-time" },
                "displayName": { "type": "string" },
                "status": { "type": "string" },
                "turnCount": { "type": "integer" }
            }
        },
        "tool_call_template": {
            "call_template_type": "http",
            "http_method": "POST",
            "url": format!("{chat_base}/conversations"),
            "headers": {
                "Authorization": auth_header
            }
        }
    });

    let chat = json!({
        "name": "chat",
        "description": "(untested) Ask Microsoft 365 Copilot or Work IQ a grounded prompt (such as summarize my week or synthesize across enterprise context) in an existing conversation. Pass contextualResources.webContext.isWebEnabled=false on every turn to disable public web grounding, and contextualResources.files to ground on specific document URIs. Output is generated synthesis with citations, not an exhaustive record listing.",
        "tags": ["workiq", "copilot", "m365", "assistant", "synthesis", "untested"],
        "inputs": {
            "type": "object",
            "properties": {
                "conversationId": {
                    "type": "string",
                    "description": "Conversation ID returned by workiq.create_conversation."
                },
                "message": {
                    "type": "object",
                    "description": "Prompt message to send: {\"text\": \"...\"}.",
                    "properties": {
                        "text": {
                            "type": "string",
                            "description": "Natural-language question or synthesis instruction for Copilot."
                        }
                    },
                    "required": ["text"]
                },
                "locationHint": {
                    "type": "object",
                    "description": "Required caller IANA time zone / location hint, e.g. {\"timeZone\": \"America/Chicago\"}.",
                    "properties": {
                        "timeZone": {
                            "type": "string",
                            "description": "IANA time zone identifier (e.g. 'America/Chicago', 'America/New_York', 'UTC')."
                        },
                        "countryOrRegion": {
                            "type": "string",
                            "description": "Optional ISO 3166-1 alpha-2 country/region code (e.g. 'US')."
                        }
                    },
                    "required": ["timeZone"]
                },
                "contextualResources": {
                    "type": "object",
                    "description": "Optional per-turn grounding controls: document URIs and/or single-turn web grounding toggle.",
                    "properties": {
                        "files": {
                            "type": "array",
                            "description": "Document URLs to ground on: [{\"uri\": \"https://...\"}].",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "uri": { "type": "string", "format": "uri" }
                                },
                                "required": ["uri"]
                            }
                        },
                        "webContext": {
                            "type": "object",
                            "description": "Per-turn public web grounding toggle (defaults to true on server; pass {\"isWebEnabled\": false} on every turn to disable web grounding).",
                            "properties": {
                                "isWebEnabled": { "type": "boolean" }
                            }
                        }
                    }
                },
                "additionalContext": {
                    "type": "array",
                    "description": "Optional inline text snippets provided as extra prompt grounding.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "text": { "type": "string" },
                            "description": { "type": "string" }
                        },
                        "required": ["text"]
                    }
                }
            },
            "required": ["conversationId", "message", "locationHint"]
        },
        "outputs": {
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "displayName": { "type": "string" },
                "state": { "type": "string" },
                "turnCount": { "type": "integer" },
                "messages": {
                    "type": "array",
                    "description": "Ordered user and assistant messages for the conversation; the last item holds the assistant's grounded Markdown response, attributions, and sensitivityLabel.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": { "type": "string" },
                            "text": { "type": "string" },
                            "createdDateTime": { "type": "string", "format": "date-time" },
                            "attributions": { "type": "array", "items": { "type": "object" } },
                            "sensitivityLabel": { "type": "object" }
                        }
                    }
                }
            }
        },
        "tool_call_template": {
            "call_template_type": "http",
            "http_method": "POST",
            "url": format!("{chat_base}/conversations/{{conversationId}}/chat"),
            "headers": {
                "Authorization": auth_header
            }
        }
    });

    tools.push(create_conversation);
    tools.push(chat);

    let total_tools = tools.len();
    let live_verified_tools = total_tools - 2;

    let manual = json!({
        "utcp_version": "1.0.0",
        "manual_version": env!("CARGO_PKG_VERSION"),
        "description": format!("{} ({}).", HINT, target.label()),
        "tools": tools
    });

    let report = json!({
        "generator_version": env!("CARGO_PKG_VERSION"),
        "manual": MANUAL_NAME,
        "target": target.label(),
        "v1_base_url": match target {
            EndpointTarget::WorkIqRest => Value::Null,
            EndpointTarget::CopilotChatGraph => Value::String(COPILOT_V1_BASE_URL.into()),
        },
        "chat_base_url": chat_base,
        "token_var": WORKIQ_TOKEN_VAR,
        "total_tools": total_tools,
        "live_verified_tools": live_verified_tools,
        "untested_tools": 2,
        "v1_scopes": target.v1_scopes(),
        "chat_required_scopes": target.chat_scopes(),
        "deferred": [
            {
                "endpoint": format!("{chat_base}/conversations/{{conversationId}}/chatOverStream"),
                "reason": "POST text/event-stream SSE streaming deferred in favor of synchronous chat"
            }
        ]
    });

    let scopes_md = match target {
        EndpointTarget::WorkIqRest => format!(
            "# Delegated Scopes (`ms-workiq-manuals`)\n\n\
             Target: **{}** (`{chat_base}`)\n\n\
             Token placeholder: `${{{WORKIQ_TOKEN_VAR}}}`\n\n\
             Required delegated scopes (`create_conversation`, `chat`):\n{}\n",
            target.label(),
            target
                .chat_scopes()
                .iter()
                .map(|s| format!("- `{s}`"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        EndpointTarget::CopilotChatGraph => format!(
            "# Delegated Scopes (`ms-workiq-manuals --copilot-chat`)\n\n\
             Target: **{}**\n\n\
             Token placeholder: `${{{WORKIQ_TOKEN_VAR}}}`\n\n\
             ## v1.0 Retrieval & Meeting AI Insights (`{COPILOT_V1_BASE_URL}`)\n\n\
             - `retrieve_context` (`sharePoint` / `oneDriveBusiness`): `Files.Read.All`, `Sites.Read.All` \
             (plus `ExternalItem.Read.All` only when `dataSource` is `externalItem`)\n\
             - `list_meeting_ai_insights`, `get_meeting_ai_insight`: `OnlineMeetingAiInsight.Read.All`\n\n\
             ## Beta Copilot Chat Conversations (`{chat_base}`)\n\n\
             `create_conversation` and `chat` require all seven delegated scopes simultaneously:\n{}\n",
            target.label(),
            target
                .chat_scopes()
                .iter()
                .map(|s| format!("- `{s}`"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    };

    Generated {
        manual,
        report,
        scopes_markdown: scopes_md,
    }
}
