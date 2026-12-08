# Operating `ms-workIQ-manuals`

How to choose between the Microsoft 365 Copilot Graph target and standalone Work IQ REST, configure `WORKIQ_TOKEN`, and
call grounded retrieval, meeting AI insights, and conversation tools safely through `utcp`.

## 1. Choosing the Target

1. **Microsoft 365 Copilot on Graph (`ms-workiq-manuals generate --copilot-chat --stage`, recommended):**
   - Uses an assigned **Microsoft 365 Copilot** user license (no separate Azure usage-based billing plan) and emits five
     tools:
     - **v1.0 Retrieval & Meeting AI Insights (`https://graph.microsoft.com/v1.0/copilot`, live-verified):**
       - `retrieve_context` requires `Files.Read.All` and `Sites.Read.All` for `sharePoint` and `oneDriveBusiness` (plus
         `ExternalItem.Read.All` only if querying `externalItem`).
       - `list_meeting_ai_insights` and `get_meeting_ai_insight` require `OnlineMeetingAiInsight.Read.All`. Note that
         `/v1.0/copilot/users/{userId}/...` requires the user's Entra object GUID (`id` from `msgraph_users.get_me`),
         not `me` (`400 Bad Request`).
     - **Beta Copilot Chat Conversations (`https://graph.microsoft.com/beta/copilot`, marked `(untested)`):**
       - `create_conversation` and `chat` enforce all seven delegated Graph scopes upfront: `Sites.Read.All`,
         `Mail.Read`, `People.Read.All`, `OnlineMeetingTranscript.Read.All`, `Chat.Read`, `ChannelMessage.Read.All`, and
         `ExternalItem.Read.All`. First-party Microsoft client IDs are not preauthorized on Graph for this bundle
         (`AADSTS65002`), so these two endpoints require a custom Entra public-client app registration with tenant admin
         consent on all seven scopes.
2. **Standalone Work IQ REST (`ms-workiq-manuals generate --stage`, default):**
   - URL: `https://workiq.svc.cloud.microsoft/rest` (2 tools: `create_conversation` and `chat`).
   - Requires Work IQ tenant enablement, usage-based Copilot Credits assignment, and admin consent for
     `api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask`.

## 2. Authentication (`WORKIQ_TOKEN`)

Add `WORKIQ_TOKEN` to `~/.config/utcp/oauth.toml` (Windows: `%APPDATA%\utcp\config\oauth.toml`):

```toml
[profiles.WORKIQ_TOKEN]
issuer = "https://login.microsoftonline.com/<your-tenant-id>/v2.0"
client_id = "<your-approved-public-client-id>"
# For --copilot-chat on Microsoft Graph:
scopes = ["https://graph.microsoft.com/.default", "offline_access"]
# Or for standalone Work IQ REST:
# scopes = ["api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask", "offline_access"]
```

Sign in once:

```sh
utcp auth login WORKIQ_TOKEN
utcp doctor
```

## 3. Calling `workiq` Tools

### Semantic Passage Retrieval (`retrieve_context`)

```sh
utcp call workiq.retrieve_context --args-stdin <<'EOF'
{
  "queryString": "architecture review checklist",
  "dataSource": "sharePoint",
  "filterExpression": "path:"https://contoso.sharepoint.com/sites/Eng/*"",
  "resourceMetadata": ["title", "author"],
  "maximumNumberOfResults": 5
}
EOF
```

### Meeting AI Insights (`list_meeting_ai_insights`, `get_meeting_ai_insight`)

1. Look up your Entra user GUID (`msgraph_users.get_me`) and the meeting's `onlineMeeting` ID
   (`msgraph_meetings.list_my_online_meetings_by_join_url`).
2. List available insights and fetch the structured recap (`meetingNotes` and `actionItems`):

   ```sh
   utcp call workiq.list_meeting_ai_insights '{"userId":"<user-guid>","onlineMeetingId":"<meeting-id>"}'
   utcp call workiq.get_meeting_ai_insight '{"userId":"<user-guid>","onlineMeetingId":"<meeting-id>","aiInsightId":"<insight-id>"}'
   ```

### Grounded Multi-Turn Chat (`create_conversation`, `chat`)

When signed in with a client holding all seven Copilot Chat scopes (or `WorkIQAgent.Ask`):

```sh
utcp call workiq.create_conversation '{}'
utcp call workiq.chat --args-stdin <<'EOF'
{
  "conversationId": "<id-from-create_conversation>",
  "message": {"text": "Summarize the key risks in this specification."},
  "locationHint": {"timeZone": "America/Chicago"},
  "contextualResources": {
    "files": [{"uri": "https://contoso.sharepoint.com/sites/Eng/Shared%20Documents/Spec.docx"}],
    "webContext": {"isWebEnabled": false}
  }
}
EOF
```

Public web grounding defaults to **enabled** on Microsoft's server; pass `"webContext": {"isWebEnabled": false}` on
**every** turn when restricting grounding strictly to internal Microsoft 365 data. Treat `workiq.chat` answers as
generated synthesis with source `attributions`; for deterministic file transfers, exact metadata, or full-text KQL
search, use [`ms-graph-manuals`](../../ms-graph-manuals/README.md).
