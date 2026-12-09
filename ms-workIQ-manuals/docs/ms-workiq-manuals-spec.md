# `ms-workiq-manuals` Specification

## 1. Contract Scope (`src/generate.rs`)

- **Manual name:** `workiq` (`hint`: `Work IQ and M365 Copilot Q&A, retrieval, and AI recaps`, 54 chars).
- **Token placeholder:** `${WORKIQ_TOKEN}` in `Authorization: Bearer ${WORKIQ_TOKEN}`.
- **Modes and endpoints:**
  1. **`EndpointTarget::CopilotChatGraph` (`--copilot-chat`, 5 tools on `https://graph.microsoft.com`):**
     - `retrieve_context`: `POST /v1.0/copilot/retrieval` (live-verified; semantic passage retrieval across
       `sharePoint`, `oneDriveBusiness`, and `externalItem` with optional KQL `filterExpression`, `resourceMetadata`,
       `maximumNumberOfResults` `1..25`, and `dataSourceConfiguration`).
     - `list_meeting_ai_insights`: `GET /v1.0/copilot/users/{userId}/onlineMeetings/{onlineMeetingId}/aiInsights`
       (live-verified; lists `callAiInsight` summary records; requires Entra user GUID rather than `me`).
     - `get_meeting_ai_insight`:
       `GET /v1.0/copilot/users/{userId}/onlineMeetings/{onlineMeetingId}/aiInsights/{aiInsightId}` (live-verified;
       returns structured `meetingNotes`, `actionItems`, and `viewpoint`).
     - `create_conversation`: `POST /beta/copilot/conversations` (`(untested)` until a custom Entra app registration
       holds all seven delegated Graph scopes including `People.Read.All` and `ExternalItem.Read.All`).
     - `chat`: `POST /beta/copilot/conversations/{conversationId}/chat` (`(untested)`; synchronous multi-turn prompt
       taking `message`, `locationHint`, optional `contextualResources`, and `additionalContext`).
  2. **`EndpointTarget::WorkIqRest` (default, 2 tools on `https://workiq.svc.cloud.microsoft`):**
     - `create_conversation` (`POST /rest/conversations`, `(untested)`) and `chat`
       (`POST /rest/conversations/{conversationId}/chat`, `(untested)`).
- **Deferred:** `POST {chat_base}/conversations/{conversationId}/chatOverStream` (`text/event-stream` SSE) is recorded
  under `deferred` in `report.json` in favor of synchronous `chat`, which returns complete JSON for `utcp --fields`.
