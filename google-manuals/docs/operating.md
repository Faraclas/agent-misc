# google-manuals: operating guide

For people running `google-manuals`: the sign-in, approvals, using the tools, upgrades and troubleshooting. How the
manuals are built is in the [specification](./google-manuals-spec.md).

## First setup

1. `google-manuals generate --stage` asks Google's nine servers for their tools through utcp, writes the manuals,
   `report.json`, `oauth.toml.snippet` and `approvals.toml.snippet` to `~/.local/share/google-manuals` (Windows
   `%LOCALAPPDATA%\google-manuals\manuals`), and stages the manuals in utcp.
2. Make an OAuth client (README, [The sign-in](../README.md#the-sign-in)) and give utcp the profile (next section).
3. `utcp auth login GOOGLE_WORKSPACE_TOKEN`, then try the staged manuals: `utcp diff 'google_*'`,
   `utcp call --staged google_people.get_user_profile`, `google-manuals search-test --staged`.
4. Promote them: `utcp promote 'google_*'`. The pattern leaves manuals that others staged alone.

## The sign-in

The profile goes into utcp's `oauth.toml` (`~/.config/utcp/oauth.toml`, Windows
`%APPDATA%\utcp\config\oauth.toml`). `generate` writes it with the scopes of the manuals it wrote:

```toml
[profiles.GOOGLE_WORKSPACE_TOKEN]
issuer = "https://accounts.google.com"
client_id = "<your client id>.apps.googleusercontent.com"
client_secret = "${GOOGLE_WORKSPACE_CLIENT_SECRET}"
redirect_uri = "http://127.0.0.1"
scopes = [ ... ]   # from oauth.toml.snippet
```

- **The client secret:** Google wants it even from a desktop client. Store it as `GOOGLE_WORKSPACE_CLIENT_SECRET`
  in utcp's `.env` file or where its secrets command reads secrets, or write `client_secret = "ask"` to type it at
  each `auth login`. utcp keeps it, encrypted with the tokens, for renewals.
- **Sign in:** `utcp auth login GOOGLE_WORKSPACE_TOKEN` opens Google's sign-in in your browser. Google's device-code
  sign-in is only for its "TVs and Limited Input devices" clients, so with a Desktop client sign in on a machine
  with a browser. Google shows the scopes; allow them all, or the tools that need the missing ones answer
  "insufficient authentication scopes".
- **Renewal:** utcp renews the access token (one hour) with the refresh token by itself. `utcp auth status` shows the
  expiry and the granted scopes, never a token.
- **Other scopes need a new sign-in.** When `oauth.toml`'s scopes change (a newer google-manuals, `--products`,
  `--read-only`, `--workspace`), utcp stops using the old sign-in until `utcp auth login`.
- **Several Google accounts:** one utcp setup holds one sign-in per profile name, and the manuals read
  `GOOGLE_WORKSPACE_TOKEN`. For a second account, use a separate utcp setup (`UTCP_CONFIG_DIR` and friends, see
  utcp's operating guide).
- **No API key fallback:** Google's Workspace servers accept only OAuth (or a Workspace service account), so
  `utcp auth use GOOGLE_WORKSPACE_TOKEN key` has nothing to switch to.

## Approvals

Google asks before some calls: sending, replying or forwarding mail, trashing or spam, deleting events, sharing or
trashing files, editing a document, and reading data another account owns (mail from others, events other people
created). utcp answers as `approvals.toml` says (utcp's operating guide, "Approvals"):

- `"google_*" = "ask"` (the default without the file): a desktop dialog shows Google's question and you click.
- `"google_*" = "agent"`: the calling agent answers (`ALLOW_ONCE` or `DENY_ONCE` only); `utcp call` exits with 3 and
  prints the question, and the agent calls again with `--approve <choice>`. For agents you trust with the account.
- Rules can name one tool (`"google_gmail.send_message" = "ask"`) and win over the pattern.

Google's lasting choices ("always allow for this tool", "always allow for this owner") last 90 days and can't be
revoked by you before then.

## Using the tools

- **Calendar lists refuse more than they show.** `list_events` and `list_calendars` refuse the whole request
  ("restricted by DLP or grounding policies") when it would include an event another account created (an
  invitation, even on your own calendar) or a calendar someone shared or you subscribed to. They never ask for
  approval, and an "always allow" grant doesn't help. Narrow the time range, page with `pageSize: 1`, or use
  `search_events` and `get_event` (which asks). Use the calendar id `primary` for your own calendar: the first one
  `list_calendars` returns may be a holidays calendar.
- **Gmail reads ask.** `search_threads`, `get_thread` and `get_message` ask before they return mail from others.
- **Ids:** `create_label` returns the label's id as `labelId`. Comment ids for `add_comment_reply` and
  `resolve_comment_thread` come from `drive.read_file_content` with `includeComments`; no tool creates a comment.
- **No tool deletes a Gmail filter or label**, or a comment: do that in Gmail or Drive.
- **Large Drive uploads:** `google_drive.create_file` and `upload_file_revision` take inline `textContent` or
  `base64Content` in a single MCP JSON-RPC call (~24 MiB binary cap in daemon mode). For large binary files (such as
  videos), use `google_drive.upload_file_content` (new file) or `google_drive.upload_file_revision_media` (update an
  existing file in place, preserving its file id) with `{"body": {"file": "<path>"}}`—these stream directly from disk
  via Drive REST `uploadType=media` (pass `"Content-Type"` to preserve the MIME type). For files larger than 100 MB,
  pass `--max-upload-override` on `utcp call` or raise `max_upload_mb` in `settings.toml`.
  `upload_file_revision` also refuses Google Native files (Docs, Sheets, Slides).
- **Errors:** a tool that reports an error makes `utcp call` exit with 1 and print Google's message, with Google's
  reason in parentheses when it gives one (`utcp` 0.4.0 and later).

## Chat

`google_chat` finds conversations (`search_conversations`), reads and searches messages, lists members, marks
conversations read or unread, and reads or changes notification settings: these eight worked on a personal Google
account (2026-12-07). `send_message` did not: Google answered "This tool cannot send messages in external spaces",
even in a space with only that account in it, so on a personal account Chat is read-only in practice. Google
Workspace accounts are expected to send within their organization (untested).

Setup, once, in the Cloud project of your OAuth client:

1. Enable the **Google Chat API** and the **Chat MCP API** (personal-mode setup may have done it).
2. Configure the Chat app: Google Chat API > **Manage** > **Configuration**. Personal accounts see "Users with
   personal Google accounts can only create apps for personal use", which is fine. Leave "Build this Chat app as a
   Workspace add-on" as it is (clearing it can't be undone). App name `Chat MCP`, avatar URL
   `https://developers.google.com/chat/images/quickstart-app-avatar.png`, description `Chat MCP server`, turn
   **Enable Interactive features** off (the endpoint fields then disappear), and save.
3. The profile needs the six Chat scopes (`oauth.toml.snippet` has them); sign in again after adding them.

## Upgrades

After upgrading google-manuals, or when `google-manuals check` (maintainers) reports changes:

1. `google-manuals generate --stage`, then `utcp diff 'google_*'` to see what changes for agents.
2. If `report.json`'s `scopes` differ from your profile's, copy them from `oauth.toml.snippet` and
   `utcp auth login GOOGLE_WORKSPACE_TOKEN` again.
3. `google-manuals search-test --staged`, then `utcp promote 'google_*'`. `utcp rollback <manual>` brings back the
   previous version.

Google changes its tool lists without version numbers. `generate` always takes what Google lists: a tool added since
google-manuals was reviewed is included, marked `(untested)`, and named in the output and in `report.json`
(`new_since_review`).

## Troubleshooting

| Message | Meaning | Fix |
| --- | --- | --- |
| `google-manuals: ... is utcp 0.3.0; utcp 0.4.0 or newer is needed` | `generate` needs utcp's MCP 2026-07-28 client. | Upgrade utcp, or point `--utcp` at a newer one. |
| `OAuth profile GOOGLE_WORKSPACE_TOKEN: not signed in` | No sign-in yet, or it was logged out. | `utcp auth login GOOGLE_WORKSPACE_TOKEN`. |
| `oauth.toml changed this profile's server, client or scopes since its sign-in` | The profile changed. | Sign in again. |
| `invalid token` from every call | The OAuth client lacks "Use this client for an AI-powered agent". | Select it on the client (Google Auth Platform > Clients), or make a new client with it. |
| `client_secret is missing` at sign-in | The profile has no `client_secret`, or its variable is unset. | Store `GOOGLE_WORKSPACE_CLIENT_SECRET`, or use `client_secret = "ask"`. |
| `insufficient authentication scopes` | The sign-in lacks the tool's scope (Google's consent screen allows unticking some). | Sign in again and allow all; `create_filter` needs `gmail.settings.basic`. |
| `restricted by DLP or grounding policies` (Calendar) | The range or page includes items another account owns. | See [Using the tools](#using-the-tools). |
| `The caller does not have permission to upload a revision to the file` | The token has `drive.file` instead of `drive`, so it cannot modify existing files not created by this OAuth client. | Replace `drive.file` with `https://www.googleapis.com/auth/drive` in `oauth.toml` and run `utcp auth login GOOGLE_WORKSPACE_TOKEN`. |
| `The caller does not have permission` / HTTP 403 | The product's API or MCP service is not enabled in the client's project. | Enable both (Google's setup guide lists them). |
| `utcp call` exits with 3 | An approval question went to the agent (`"agent"` rule). | Answer with `--approve ALLOW_ONCE` or `DENY_ONCE`. |
