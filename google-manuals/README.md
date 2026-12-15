# google-manuals

Generates [utcp](../utcp-rs/) manuals for Google Workspace's MCP servers (Gmail, Drive, Docs, Sheets, Slides,
Calendar, Chat, Tasks, People), so agents use your Google account through utcp (`search` -> `schema` -> `call`)
instead of loading nine MCP servers' tool lists into every conversation.

- **Source:** Google's servers themselves. `generate` runs `utcp import-mcp` on each server's `/mcp/v1` endpoint
  (Google answers the tool list without a sign-in), then adds what google-manuals knows: the sign-in header, notes
  from live tests, `(untested)` marks, search wording. Nothing from Google is stored in this repository except the
  names, read/write flags and OAuth scopes of the tools it was reviewed against ([`google-tools.json`](./google-tools.json)).
- **Output:** nine manuals, 95 tools (93 from Google's MCP servers + 2 targeted Drive REST streaming upload tools), a `report.json`, and two snippets to copy into utcp:
  `oauth.toml.snippet` (the sign-in profile `GOOGLE_WORKSPACE_TOKEN` with the scopes the manuals need) and
  `approvals.toml.snippet` (who answers Google's approval questions). The manuals name no account.
- **Requirements:** one static binary, no runtime; **utcp 0.4.0 or newer** (it speaks MCP 2026-07-28, answers
  Google's approval questions, signs in with OAuth and shows the nested inputs of tools such as `create_filter`;
  `generate` refuses older ones); a Google account and a Google Cloud project of your own (free; see
  [The sign-in](#the-sign-in)).
- **Docs:** this README (installation, first setup, the manuals), the [operating guide](./docs/operating.md) (the
  sign-in, approvals, upgrades, troubleshooting) and the [specification](./docs/google-manuals-spec.md) (how the
  manuals are built, and why).

## Installation

- **Linux (x86_64):** the project's GitHub Releases (tags `google-manuals-v*`) have
  `google-manuals-x86_64-unknown-linux-musl.tar.gz`, a static binary that runs on any distribution, provided as-is.
  Copy `google-manuals` to `~/.local/bin/`.
- **Windows:** the release zip `google-manuals-x86_64-pc-windows-msvc.zip` holds `google-manuals.exe`. Put it in a
  folder on your `PATH`, for example next to `utcp.exe` in `%LOCALAPPDATA%\Programs\utcp`.
- **From source:**

  ```sh
  cd google-manuals
  cargo build --release
  cargo test
  install -Dm755 target/release/google-manuals ~/.local/bin/google-manuals
  ```

## The manuals

| Manual | Tools | Server | Hint for `--hint` |
| --- | --- | --- | --- |
| `google_gmail` | 30 | `gmailmcp.googleapis.com` | Gmail: mail, threads, drafts, labels, filters |
| `google_drive` | 20 | `drivemcp.googleapis.com` (+ 2 REST streaming upload tools) | Google Drive: files, search, sharing, comments |
| `google_docs` | 2 | `docsmcp.googleapis.com` | Google Docs: read and edit documents |
| `google_sheets` | 9 | `sheetsmcp.googleapis.com` | Google Sheets: spreadsheets, values, formulas |
| `google_slides` | 4 | `slidesmcp.googleapis.com` | Google Slides: read and edit presentations |
| `google_calendar` | 9 | `calendarmcp.googleapis.com` | Google Calendar: events, calendars, free time |
| `google_chat` | 9 | `chatmcp.googleapis.com` | Google Chat: spaces, messages, direct messages |
| `google_tasks` | 9 | `tasksmcp.googleapis.com` | Google Tasks: task lists and tasks |
| `google_people` | 3 | `people.googleapis.com` | Google contacts and your profile |

Tool names, inputs and descriptions are Google's (plus 2 targeted Drive REST streaming upload tools for large files
that cannot fit in inline base64 MCP calls). 90 of the 95 tools worked in a live test on a personal Google
account (2026-12-05 to 07); the other five start their description with `(untested)` and carry the tag `untested`:
`google_chat.send_message` (Google refuses it on a personal account: "cannot send messages in external spaces"),
`google_people.search_directory_people` and `google_drive.get_shared_drive_metadata` (Google Workspace accounts
only), and `google_drive.upload_file_content` / `google_drive.upload_file_revision_media` (pending live test). Where the live tests found something the
descriptions don't say (Calendar list reads that refuse, where a new label's id is), the description ends with a
`Note (google-manuals, from live tests)`.

Google Sites has no MCP server, so there is no Sites manual. Classroom and Universal Search are in Google's
Developer Preview program and left out.

## Usage

`google-manuals help` shows the same steps. Once per user (needs utcp 0.4.0 or newer):

| Step | Run | What you should see |
| --- | --- | --- |
| 1. Write and stage the manuals | `google-manuals generate --stage` | The nine manuals with their tool counts, `Staged the 9 manuals in utcp.`, and the next steps. Agents do not see staged manuals yet. |
| 2. Make an OAuth client | [The sign-in](#the-sign-in), once per Google account | A client id and a client secret. |
| 3. Give utcp the profile | Copy `oauth.toml.snippet` (printed by step 1) into utcp's `oauth.toml`, set `client_id`, and store the secret as `GOOGLE_WORKSPACE_CLIENT_SECRET` (utcp's `.env` or secrets command) | Nothing yet. |
| 4. Sign in | `utcp auth login GOOGLE_WORKSPACE_TOKEN` | Your browser opens Google's sign-in; then `Signed in GOOGLE_WORKSPACE_TOKEN ... renewed automatically.` |
| 5. Approvals | Optional: copy `approvals.toml.snippet` into utcp's `approvals.toml` ([operating guide](./docs/operating.md#approvals)) | Nothing yet. Without it, Google's questions open a desktop dialog. |
| 6. Review and try | `utcp diff 'google_*'`, `utcp call --staged google_people.get_user_profile` | Each manual as `new manual, N tools`; your profile name. |
| 7. Make them active | `utcp promote 'google_*'` | Agents now find them, and their skills list them. |

Step 1 writes the manuals to `~/.local/share/google-manuals` (`%LOCALAPPDATA%\google-manuals\manuals` on Windows;
`--out` picks another) and stages each one in utcp under its name and hint. Without `--stage` it only writes the
files. Options:

- `--products gmail,calendar,...`: only these servers (the profile then asks only for their scopes).
- `--read-only`: leaves out every tool Google doesn't mark read-only, and the profile asks for read-only scopes.
- `--workspace`: adds the `directory.readonly` scope, for `google_people.search_directory_people` on a Google
  Workspace account.

**After upgrading google-manuals**, run step 1 again, then `utcp diff 'google_*'`,
`google-manuals search-test --staged` (below) and step 7. If the profile's scopes changed (the report and the
snippet say), copy them into `oauth.toml` and sign in again: utcp ignores a sign-in made for other scopes.

### Checking that agents find the tools

```sh
google-manuals search-test --staged [--cases <file>] [--top N]
```

Runs, through your utcp, the searches an agent would type and checks that a right tool comes back in the top N
(default 3). The cases are built in (source: [`tests/search-checks.txt`](./tests/search-checks.txt)); 39 of 39 were
in the top 3 on 2026-12-06. Same format and exit status as `github-manuals search-test`.

## The sign-in

The manuals send `Authorization: Bearer ${GOOGLE_WORKSPACE_TOKEN}`, and utcp fills it from its OAuth sign-in
(`utcp auth`), renewing the token by itself. Google's servers take **only OAuth** (or a Workspace service account):
there is no API key to fall back to, and an API key is never even looked at (measured 2026-12-06). The servers are
free on Google's Standard Tier, up to 5,000 requests per day per project per product.

Google has no shared client for this: each user makes one in their own Google Cloud project, which is free.

1. In the Google Cloud console, open **Personal mode onboarding** from Google's
   [MCP setup guide](https://developers.google.com/workspace/guides/configure-mcp-servers) ("Quick setup for personal
   use"), and choose **Desktop app** as the application type. It creates a project (or uses one), enables the APIs and
   MCP services, and makes a client that works only for your account, without app verification.
2. Keep **Use this client for an AI-powered agent** selected. Without it, every call answers `invalid token`.
3. Copy the client id into the profile, and store the client secret as `GOOGLE_WORKSPACE_CLIENT_SECRET` where utcp
   reads secrets (or write `client_secret = "ask"` to type it at each sign-in). Google wants the secret even from a
   desktop client.
4. For Chat, Google also wants a Chat app configured in that project (operating guide, "Chat").

Google Workspace accounts can do the same with an "Internal" app instead of personal mode; the administrator may
need to allow it.

## Rules that come with Google's servers

- **Agents must use these servers.** From 2027-02-01, Google's Workspace AI Tools Addendum lets AI agents reach
  Workspace data only through Google's MCP servers or its CLI, not the REST APIs. These manuals use the MCP servers.
- **Screen for prompt injection.** Google asks that prompts and responses be screened for injected instructions
  (its Model Armor, "or your own solution if you document it"). utcp's part: Google's own approval questions reach
  you (or the agent, if you choose) before it sends mail, deletes, or reads data other people own; every call is in
  `utcp log`. The rest is your agent's and your own review of what it does. Don't point agents with these manuals
  at mail or documents from unknown senders unattended.
- **Retention:** the Addendum limits keeping Google data (no more than 30 days for some of it). utcp keeps no tool
  answers: its activity log (`utcp log`) has each call's tool, status and timing, and for a failed call the error
  text. Images and audio a server returns are kept for 60 minutes by default. Files you save with `--out` and what
  your agent keeps are yours to manage.

## Maintainers

- `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked` (offline; set
  `UTCP_BIN` to a utcp 0.4.0+ binary to include the load test).
- `google-manuals check` compares Google's servers with [`google-tools.json`](./google-tools.json): new, missing
  and changed tools, and tools the profile's scopes can't run. `check --write google-tools.json` takes what Google
  lists now; review the diff, rebuild.
- After changing what is generated: `generate --stage`, `utcp diff 'google_*'`, then `search-test --staged`.
- Contributor rules: [`AGENTS.md`](./AGENTS.md).

## License

MIT (see [`LICENSE`](../LICENSE)). The generated manuals copy tool descriptions and input schemas from Google's
servers; see [`NOTICE`](./NOTICE).
