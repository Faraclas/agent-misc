# Operating `ms-workIQ-manuals`

How to configure authentication, choose between the Work IQ REST and M365 Copilot Chat endpoints, and run grounded
conversations safely through `utcp`.

## 1. Choosing the Endpoint

Microsoft exposes the same `copilotConversation` REST contract on two endpoints:

1. **Work IQ REST (`ms-workiq-manuals generate --stage`, default):**
   - URL: `https://workiq.svc.cloud.microsoft/rest`
   - Requires Work IQ tenant enablement, usage-based Copilot Credits assignment, and admin consent for
     `api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask`.
2. **M365 Copilot Chat on Graph (`ms-workiq-manuals generate --copilot-chat --stage`):**
   - URL: `https://graph.microsoft.com/beta/copilot`
   - Uses an assigned **Microsoft 365 Copilot** user license (no separate Azure usage-based billing plan) and seven
     delegated Microsoft Graph scopes: `Sites.Read.All`, `Mail.Read`, `People.Read.All`,
     `OnlineMeetingTranscript.Read.All`, `Chat.Read`, `ChannelMessage.Read.All`, and `ExternalItem.Read.All`.

## 2. Authentication (`WORKIQ_TOKEN`)

With `utcp` 0.3.0 or newer, add `WORKIQ_TOKEN` to `~/.config/utcp/oauth.toml` (Windows:
`%APPDATA%\utcp\config\oauth.toml`):

```toml
[profiles.WORKIQ_TOKEN]
issuer = "https://login.microsoftonline.com/<your-tenant-id>/v2.0"
client_id = "<your-approved-public-client-id>"
# For default Work IQ REST:
scopes = ["api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask", "offline_access"]
# Or for --copilot-chat on Graph:
# scopes = ["https://graph.microsoft.com/.default", "offline_access"]
```

Sign in once:

```sh
utcp auth login WORKIQ_TOKEN
utcp doctor
```

## 3. Calling `workiq` Safely

1. Create a conversation:

   ```sh
   utcp call workiq.create_conversation '{}'
   ```

2. Send a turn (note that public web grounding defaults to **enabled** on Microsoft's server; pass
   `"webContext": {"isWebEnabled": false}` on **every** turn when restricting grounding strictly to internal Microsoft
   365 data):

   ```sh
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

Treat `workiq.chat` answers as generated synthesis with source `attributions`, not as an exhaustive record query—for
deterministic file transfers, exact metadata, or KQL search, use
[`ms-graph-manuals`](../../ms-graph-manuals/README.md).
