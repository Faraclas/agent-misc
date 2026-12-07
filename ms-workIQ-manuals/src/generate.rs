//! Hand-authored contract generator for Microsoft Work IQ REST and M365 Copilot Chat REST APIs.
//!
//! Microsoft publishes no OpenAPI description for `workiq.svc.cloud.microsoft/rest`. Both Work IQ REST
//! (`https://workiq.svc.cloud.microsoft/rest`) and the Graph-hosted Microsoft 365 Copilot Chat API
//! (`https://graph.microsoft.com/beta/copilot`) expose the identical `copilotConversation` synchronous
//! conversation contract (`POST /conversations` and `POST /conversations/{conversationId}/chat`).

use serde_json::{json, Value};

pub const MANUAL_NAME: &str = "workiq";
pub const HINT: &str = "Work IQ and M365 Copilot grounded chat and Q&A";
pub const WORKIQ_BASE_URL: &str = "https://workiq.svc.cloud.microsoft/rest";
pub const COPILOT_CHAT_BASE_URL: &str = "https://graph.microsoft.com/beta/copilot";
pub const WORKIQ_TOKEN_VAR: &str = "WORKIQ_TOKEN";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointTarget {
    /// Default: `https://workiq.svc.cloud.microsoft/rest` (`api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask`).
    WorkIqRest,
    /// Graph-hosted M365 Copilot Chat API: `https://graph.microsoft.com/beta/copilot` (standard M365 Copilot license).
    CopilotChatGraph,
}

impl EndpointTarget {
    pub fn base_url(self) -> &'static str {
        match self {
            EndpointTarget::WorkIqRest => WORKIQ_BASE_URL,
            EndpointTarget::CopilotChatGraph => COPILOT_CHAT_BASE_URL,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EndpointTarget::WorkIqRest => "Work IQ REST API",
            EndpointTarget::CopilotChatGraph => "Microsoft 365 Copilot Chat API (Graph beta)",
        }
    }

    pub fn scopes(self) -> &'static [&'static str] {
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

pub fn generate(target: EndpointTarget) -> Generated {
    let base = target.base_url();
    let auth_header = format!("Bearer ${{{WORKIQ_TOKEN_VAR}}}");

    let create_conversation = json!({
        "name": "create_conversation",
        "description": "(untested) Start a new multi-turn Work IQ / Microsoft 365 Copilot conversation session and return its conversationId for follow-up chat turns.",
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
            "url": format!("{base}/conversations"),
            "headers": {
                "Authorization": auth_header
            }
        }
    });

    let chat = json!({
        "name": "chat",
        "description": "(untested) Send a synchronous grounded prompt in an existing Work IQ / M365 Copilot conversation over enterprise Microsoft 365 data (SharePoint, OneDrive, Outlook, Teams). Pass contextualResources.webContext.isWebEnabled=false on each turn to restrict grounding strictly to enterprise sources, and contextualResources.files to ground on specific SharePoint/OneDrive URLs. Output is generated synthesis with citations, not an exhaustive record listing.",
        "tags": ["workiq", "copilot", "m365", "chat", "qa", "sharepoint", "onedrive", "untested"],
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
                            "description": "Natural-language question or instruction."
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
                    "description": "Optional per-turn grounding controls: SharePoint/OneDrive file URIs and/or single-turn web search toggle.",
                    "properties": {
                        "files": {
                            "type": "array",
                            "description": "OneDrive or SharePoint document URLs to ground on: [{\"uri\": \"https://...\"}].",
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
                            "description": "Per-turn public web grounding toggle (defaults to true on server; pass {\"isWebEnabled\": false} on every turn to disable web search).",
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
            "url": format!("{base}/conversations/{{conversationId}}/chat"),
            "headers": {
                "Authorization": auth_header
            }
        }
    });

    let manual = json!({
        "utcp_version": "1.0.0",
        "manual_version": env!("CARGO_PKG_VERSION"),
        "description": format!("{} ({}).", HINT, target.label()),
        "tools": [create_conversation, chat]
    });

    let report = json!({
        "generator_version": env!("CARGO_PKG_VERSION"),
        "manual": MANUAL_NAME,
        "target": target.label(),
        "base_url": base,
        "token_var": WORKIQ_TOKEN_VAR,
        "total_tools": 2,
        "required_scopes": target.scopes(),
        "deferred": [
            {
                "endpoint": format!("{base}/conversations/{{conversationId}}/chatOverStream"),
                "reason": "POST text/event-stream SSE streaming deferred in favor of synchronous chat"
            }
        ]
    });

    let scopes_md = format!(
        "# Delegated Scopes (`ms-workiq-manuals`)\n\n\
         Target: **{}** (`{}`)\n\n\
         Token placeholder: `${{{WORKIQ_TOKEN_VAR}}}`\n\n\
         Required delegated scopes:\n{}\n",
        target.label(),
        base,
        target
            .scopes()
            .iter()
            .map(|s| format!("- `{s}`"))
            .collect::<Vec<_>>()
            .join("\n")
    );

    Generated {
        manual,
        report,
        scopes_markdown: scopes_md,
    }
}
