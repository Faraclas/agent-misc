# Operating `ms-graph-manuals`

How to authenticate, stage, promote, upgrade, and troubleshoot the `msgraph_*` manuals with `utcp`.

## 1. Authentication (`MSGRAPH_TOKEN`)

Microsoft Graph uses delegated Microsoft Entra OAuth 2.0 tokens rather than static personal access tokens. All twelve
manuals read `${MSGRAPH_TOKEN}` by default.

With `utcp` 0.3.0 or newer, configure a public-client OAuth profile in `~/.config/utcp/oauth.toml` (Windows:
`%APPDATA%\utcp\config\oauth.toml`):

```toml
# ~/.config/utcp/oauth.toml
[profiles.MSGRAPH_TOKEN]
issuer = "https://login.microsoftonline.com/<your-tenant-id>/v2.0"
client_id = "<your-approved-public-client-id>"
scopes = ["https://graph.microsoft.com/.default", "offline_access"]
# flow = "device-code"   # uncomment on headless hosts or containers; default is "browser"
```

Sign in once:

```sh
utcp auth login MSGRAPH_TOKEN
utcp doctor
```

`utcp` encrypts the token cache (`<state_dir>/oauth/MSGRAPH_TOKEN.enc`) with a 32-byte key stored in your OS keyring
(freedesktop Secret Service on Linux, Credential Manager on Windows, or `store = "key-file"` with a `0600` key file in
headless containers) and refreshes expiring access tokens automatically in the background.

### Per-manual token override (when consent spans multiple clients)

If your primary client covers most of Microsoft Graph but a second approved public client holds consent for a specific
workload (for example OneNote `Notes.ReadWrite.All`), `utcp`'s built-in per-manual variable lookup lets you add a
manual-specific profile without regenerating the manuals:

```toml
[profiles.MSGRAPH_ONENOTE_MSGRAPH_TOKEN]
issuer = "https://login.microsoftonline.com/<your-tenant-id>/v2.0"
client_id = "<onenote-approved-public-client-id>"
scopes = ["https://graph.microsoft.com/.default", "offline_access"]
```

Then run `utcp auth login MSGRAPH_ONENOTE_MSGRAPH_TOKEN`. `msgraph_onenote` uses that profile automatically while the
other eleven manuals continue using `MSGRAPH_TOKEN` (similarly, `MSGRAPH_MEETINGS_MSGRAPH_TOKEN` overrides
`msgraph_meetings` and `MSGRAPH_PRESENCE_MSGRAPH_TOKEN` overrides `msgraph_presence`).

### Note on Entra scope enforcement

On Microsoft Entra ID, an access token issued for a `(client_id, resource)` pair carries every delegated scope already
consented on that client for Microsoft Graph—requesting a narrower scope during refresh does not strip broader
pre-consented scopes from the JWT `scp` claim. To restrict agents strictly to read operations, pass `--read-only` when
generating (`ms-graph-manuals generate --read-only --stage`) or use a separate `client_id` consented only for read
scopes.

## 2. Staging, Testing, and Promoting

```sh
ms-graph-manuals generate --stage
utcp diff 'msgraph_*'
ms-graph-manuals search-test --staged
utcp call --staged msgraph_users.get_me '{"$select": "id,displayName,mail"}'
utcp promote 'msgraph_*'
```

To disable or omit an individual manual (for example if you do not want mail tools active), discard or disable just
that manual (`utcp disable msgraph_mail`).

## 3. Safe File Transfers and Document Editing

- **Downloads (`msgraph_files.download_item`, `export_item_pdf`, `msgraph_mail.download_message_attachment`):** pass
  `--out <local-path>` to `utcp call`. Graph responds with `302 Found` to a short-lived pre-authenticated storage URL;
  `utcp` automatically strips the `Authorization` header on the cross-host redirect and streams the bytes to disk.
- **Creating a new file (`msgraph_files.upload_new_item`):** sends `@microsoft.graph.conflictBehavior=fail`, so an
  existing file of the same name is never overwritten (`409 Conflict`). Pass `"body": {"file": "<local-path>"}`.
- **Editing an existing Word, Excel, or PowerPoint file (`msgraph_files.replace_item_content`):**
  1. Call `msgraph_files.get_item` and record `eTag`.
  2. Download with `msgraph_files.download_item --out ./working.docx` and edit locally.
  3. Upload with `msgraph_files.replace_item_content`, passing `"If-Match": "<eTag>"` and
     `"body": {"file": "./working.docx"}`. If someone modified the file in the meantime, Graph rejects the write with
     `412 Precondition Failed` instead of clobbering their changes.

## 4. Upgrading

After installing a newer `ms-graph-manuals` release:

```sh
ms-graph-manuals generate --stage
utcp diff 'msgraph_*'
utcp promote 'msgraph_*'
```
