# google-manuals: specification

How the manuals are built from Google's servers, and the decisions behind them. Users start with the
[README](../README.md) and the [operating guide](./operating.md). Design note and measurements: the utcp agent's
notes (`design-google-manuals.md`, `google-workspace-research.md`, 2026-12-03 to 2026-12-06).

## Servers

- The nine generally available Google Workspace MCP servers (`config::PRODUCTS`), each at `/mcp/v1`:
  `https://<product>mcp.googleapis.com/mcp/v1`, and `https://people.googleapis.com/mcp/v1` for People.
  `/mcp/v1self` (for clients without approvals) has 13 fewer tools and filters results; utcp 0.4.0 answers Google's
  approval questions, so the manuals use `/mcp/v1`.
- Left out: Classroom and Universal Search (Developer Preview: program membership). Google Sites has no server.
- Protocol: eight servers speak MCP 2026-07-28 and older versions; People only the older ones. utcp finds this at
  import (`server/discover`) and saves it in each tool's provider as `protocol` (`2026-07-28` or `legacy`).

## Generating

1. **Import:** for each chosen server, `utcp --direct import-mcp google_<product> --url <server> -o <scratch>` (utcp
   0.4.0+; checked with `utcp --version`). No sign-in: Google answers `tools/list` without one. utcp writes its
   manual format: each tool's `inputs` (with `$defs` inlined), `outputs`, `annotations`, `provider` and
   `tool_call_template`. The scratch file is deleted after reading.
2. **Post-process** (`generate::manual`, offline):
   - `Authorization: Bearer ${GOOGLE_WORKSPACE_TOKEN}` in each tool's `provider.headers` and
     `tool_call_template.headers`. It is added here, not passed to `import-mcp -H`, because utcp resolves `-H`
     placeholders for the import itself, and a profile that isn't signed in would fail it.
   - Description: `config::SUMMARIES` (a first sentence in the words people search with, where Google's lacks them),
     then Google's text (trailing whitespace trimmed), then the mark `(untested)` in front for tools not in
     `config::TESTED`, then `config::NOTES` after a blank line and "Note (google-manuals, from live tests):".
   - Tags: `mcp`, `google`, the product, and `untested` for untested tools.
   - `--read-only`: tools without `annotations.readOnlyHint: true` are left out (listed in the report).
   - `info` says which server and google-manuals version; `_meta` (utcp's hash and fetch time) is dropped, so utcp
     computes its own when the manual is staged.
   - **Large Drive uploads (targeted REST tools):** Google's Drive MCP server only accepts inline `textContent` or
     `base64Content` in a single JSON-RPC call and has no resumable/streaming upload tool, so large binary files
     (above ~20 MiB; utcp's daemon IPC frame limit is 32 MiB) cannot be uploaded through MCP. For `google_drive`
     (when not `--read-only`), `generate` therefore adds two targeted Drive REST v3 streaming tools (`body_type: "file"`
     with optional `Content-Type` header): `upload_file_content` (`POST /upload/drive/v3/files?uploadType=media`) and
     `upload_file_revision_media` (`PATCH /upload/drive/v3/files/{fileId}?uploadType=media`, preserving the file id).
     They reuse `${GOOGLE_WORKSPACE_TOKEN}` with the `drive` scope and stream directly from disk via utcp's file
     transfer path (for files over `max_upload_mb`, pass `--max-upload-override` or raise `max_upload_mb` in
     `settings.toml`).
3. **Report** (`report.json`): per manual its server, protocol, hint, tool count, untested tools, tools left out by
   `--read-only`, and tools new or gone since the review (`google-tools.json`); the options; the profile's scopes.
4. **Snippets:** `oauth.toml.snippet` (`generate::oauth_snippet`) and `approvals.toml.snippet`. google-manuals never
   edits utcp's configuration.
5. **Stage** (`--stage`): `utcp stage google_<product> <file> --hint <hint>` per manual.

Google changes its tool lists without versions, so there is nothing to pin. `generate` always uses what Google lists
now; a tool added since the review is generated as `(untested)` and reported (`new_since_review`), never left out.

## Scopes

- Each tool's protected-resource metadata (`/.well-known/oauth-protected-resource/<tool>`, open) lists the scopes
  that let it run; any one is enough. `google-tools.json` keeps them per tool, as short names
  (`gmail.readonly`; Gmail's full-access `https://mail.google.com/` as is).
- `config::PRODUCTS` gives each product's sign-in scopes (`scopes`) and read-only ones (`read_scopes`), chosen as the
  smallest sets that cover every tool, matching Google's setup guide and the live tests: Gmail `readonly`,
  `compose`, `modify`, `settings.basic` (`create_filter`); Drive `drive` and `drive.readonly` (`drive` is needed so
  `upload_file_revision`, `update_file`, `share_file`, `trash_file` and comment tools can modify existing files not
  created by this OAuth client—`drive.file` refuses browser-uploaded files; `drive.readonly` is kept because
  `list_shared_drives` and `get_shared_drive_metadata` list only it); Docs, Sheets, Slides their own full scope; Calendar `calendarlist.readonly`,
  `events.freebusy`, `events`; Chat Google's six; Tasks `tasks`; People `contacts.readonly`, `userinfo.profile`.
  `--workspace` adds `directory.readonly`.
- A test checks offline that every tool in `google-tools.json` is covered (read tools by the read-only set too);
  `check` checks it against Google's live metadata.

## Tested and untested

`config::TESTED` lists the tools that worked live (2026-12-05 to 07), on a personal Google account, on test items the
test run created (Elias's OK for each write), cleaned up afterwards. Approval questions were answered in utcp's
agent mode (`ALLOW_ONCE`) and once through the desktop dialog. Chat ran in a separate utcp setup with only the Chat
scopes, in a space made for the test. Untested: `chat.send_message` (refused on a personal account: "cannot send
messages in external spaces"), `people.search_directory_people` and `drive.get_shared_drive_metadata` (Workspace
accounts only). Tests that needed a second account (an invitation for `respond_to_event`, another owner's file for
`request_access`) used one, with its owner's OK.

## `check`

For each server: `tools/list` (paged by `nextCursor`), then each tool's metadata; compared with `google-tools.json`:
`new`, `missing`, `changed` (read/write flag or scopes), and `scopes` (the profile, or the read-only profile for a
read tool, can't run it). Exit 1 on any difference or unreadable server. `--write <file>` saves what Google lists now
in the same format (for a server that could not be read, the reviewed entry is kept).

## Why a generator around `import-mcp`

utcp's `import-mcp` already turns an MCP server into a manual. Without google-manuals each user would run it nine
times with the right URLs, find out the sign-in, the scopes and the approval setup, and learn what the live tests
found. The generator adds that, versioned and tested, and keeps up with Google through `check`. It reuses utcp's MCP
client instead of a second one: the protocol probe, `$ref` inlining and annotations stay in one place.

## Search

`tests/search-checks.txt` holds the queries agents type. 39 of 39 in the top 3 against the real manuals on
2026-12-06 (33 first). Misses were fixed with `config::SUMMARIES` in plain words ("meeting", "invitation", "who has
access", "cells", "contact"), never with odd wording to pass.
