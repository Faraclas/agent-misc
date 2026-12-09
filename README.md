# agent-misc

Agent infrastructure, cross-client tool runtimes, and companion utilities for AI coding assistants (Zed, VS Code,
Antigravity CLI `agy`, Hermes, and others). Each project is self-contained in its own folder, with its own docs, issue
log, packaging, CI workflow, and release tags (`<project>-vX.Y.Z`).

## Projects

### [`utcp-rs/`](./utcp-rs/)

A fast, cross-platform (Linux & Windows), direct **Universal Tool Calling Protocol (UTCP)** CLI (`utcp` /
`utcp.exe`), optional `--user` local IPC daemon (`utcp daemon`), and 6-tab companion Terminal UI (`utcp ui`) in Rust.

- **Small Context, in Any Agent:** Discovers and invokes REST APIs, WebSockets, GraphQL, SSE, local CLIs, OpenAPI
  specs, and wrapped MCP servers (`utcp import-mcp`) on demand (`search` -> `schema` -> `call`) in any agent that can
  run a command, whether or not its client defers MCP tools, and keeps answers small too: auto-compact JSON,
  `--fields` response projection and `--where` list filters, next-page arguments for paged lists, and large answers
  saved to files.
- **Dual-Mode Execution (Standalone Direct + Optional Local Daemon):** Runs standalone out of the box from a
  `bincode` index, or connects to a single per-user `utcp daemon` over a `0600` Unix socket / Windows Named Pipe for
  in-memory catalogs, warm `rustls` HTTP/2 connection pools, live `reload-env` sync (the daemon keeps only the env
  vars registered manuals use), and contention-free opt-in activity logging. A whole `utcp search` over 2,366 tools
  takes about 10 ms standalone and 6 to 7 ms through the daemon (Linux, measured 2026-12-08).
- **Secrets Stay Where You Keep Them:** manuals store `${VAR}` placeholders only; an optional secrets command prints
  the values from a shell file, `pass` or a keyring, so the daemon has them at login without copying them anywhere.
  For OAuth APIs (Microsoft Graph, Google, Azure DevOps), `utcp auth login` signs in once and calls get refreshed
  tokens, kept encrypted with a key in the OS keyring; `utcp auth use` switches to a stored key and back, and
  `utcp auth exec` hands a token to another program without showing it.
- **Both MCP Eras, With Approvals:** speaks MCP 2026-07-28 (stateless, per-request metadata) and the older versions,
  found per server at import, and answers a server's approval questions ("Allow utcp to use send_message?") the way
  `approvals.toml` says: a desktop dialog, a fixed rule, or the calling agent.
- **Staging:** `utcp stage` adds a manual without agents seeing it; `diff` (what changed in each tool),
  `search --staged` and `call --staged`, then `promote <name>` (or `discard`), and `rollback` to the version a promote
  replaced.
- **Checks Before Sending:** unset `${VAR}`s, missing or unknown arguments, wrong types and values outside a tool's list
  are refused before the call goes out, so a typo never comes back as a misleading 401 or 404.
- **Cross-Client Agent Skills (`utcp sync-ides`):** Renders platform-native skills across Zed, VS Code, Copilot CLI,
  Antigravity CLI (`agy`), Hermes, and workspace `.agents/skills/`: `utcp-tools` for calling tools (listing
  registered manuals, each with an optional few-word hint such as `context7 (library and framework docs)`) and
  `utcp-admin` with the operating guide, so agents can manage utcp themselves.
- **Interactive 6-Tab Companion TUI (`utcp ui`):** Built-in `ratatui` interface for inspecting manuals/credentials,
  searching schemas in microseconds, trying a tool from its schema (`t`: dry run or real call), importing OpenAPI/UTCP
  specs and MCP servers (`?` explains how), editing manual hints (`h`), syncing IDE skills, tailing live activity (with
  the error text of failed calls, secrets redacted), and monitoring the `--user` daemon and media spool.

Install: `dev-util/utcp` from [`adaptive-overlay`](https://github.com/Faraclas/adaptive-overlay) on Gentoo, or the
Linux and Windows archives on the Releases page (tags `utcp-rs-v*`); see the
[installation section](./utcp-rs/README.md#installation).

Docs: [operating guide](./utcp-rs/docs/operating.md), [specification](./utcp-rs/docs/utcp-rs-spec.md) (`v1.18`),
[issue log](./utcp-rs/issues/README.md) (upstream `rs-utcp` bugs and Windows fixes),
[contributor rules](./utcp-rs/AGENTS.md).

### [`azdo-manuals/`](./azdo-manuals/)

A generator that turns Microsoft's description of the Azure DevOps REST API (version 7.1) into nine utcp HTTP manuals
for one organization (repos and pull requests, work items and dashboards, pipelines, tests, wiki and search, projects
and users, administration, Artifacts, Analytics), so agents reach Azure DevOps through `utcp` instead of an MCP
server.

- **Verified sources:** the specs' GitHub repository is gone, so they are downloaded on demand from the Software
  Heritage archive; Microsoft's Go and Node client libraries come from GitHub. Both are checked against pinned git
  hashes. Nothing from Microsoft is stored in this repository.
- **More than the specs:** the published specs cover about a quarter of what the service serves. With the PAT,
  `generate` joins the client libraries to the organization's live route list and adds the endpoints the specs
  leave out (on one organization 379 more tools), plus an Analytics manual from its OData `$metadata`.
  `route-gaps` lists what is still missing.
- **The whole API, the PAT decides:** every area with a 7.1 description, all reads and writes (eleven writes tested
  live in a sandbox organization, the others marked untested), and only the 19 deletes of small things; `--read-only`
  drops the writes. `generate` prints what was left out and why, and the PAT permissions for every tool and for
  reads only.
- **Review before agents see them:** `generate --stage` puts the manuals in utcp's staging area; `utcp diff` shows
  what changes, `read-test` calls every read tool through utcp, `search-test` checks that agents' searches find the
  right tools, and `utcp promote 'azdo_*'` makes them active.
- **One static binary** (Rust), offline tests in CI, release archives for Linux and Windows. Versions follow the REST
  API: `7.1.x` for API 7.1.

Docs: [README](./azdo-manuals/README.md), [operating guide](./azdo-manuals/docs/operating.md),
[specification](./azdo-manuals/docs/azdo-manuals-spec.md), [contributor rules](./azdo-manuals/AGENTS.md).

### [`github-manuals/`](./github-manuals/)

A generator that turns GitHub's OpenAPI description of the REST API (version 2026-03-10) into seven utcp HTTP manuals
(repositories, issues and pull requests, Actions, security, Copilot, search, users), so agents reach GitHub through
`utcp` instead of an MCP server.

- **Verified source:** GitHub's description is downloaded on demand from a pinned commit of
  `github/rest-api-description` and checked against its SHA-256. Nothing from GitHub is stored in this repository.
- **Everything safe to offer, the token decides:** 608 tools with GitHub's own argument names and flat request
  bodies (117 of the 222 writes tested live on a throwaway repository, the others marked untested). Organization and
  enterprise administration and a reviewed list of dangerous operations (repository settings and deletion, access
  grants, webhooks, protection, security settings, secrets) are left out; `generate` prints what was left out and why,
  and the README lists each group.
- **Review before agents see them:** `generate --stage` puts the manuals in utcp's staging area;
  `utcp diff 'github_*'` shows what changes, `search-test` checks that agents' searches find the right tools, and
  `utcp promote 'github_*'` makes them active.
- **One static binary** (Rust), offline tests in CI, release archives for Linux and Windows.

Docs: [README](./github-manuals/README.md), [operating guide](./github-manuals/docs/operating.md),
[specification](./github-manuals/docs/github-manuals-spec.md), [contributor rules](./github-manuals/AGENTS.md).

### [`google-manuals/`](./google-manuals/)

A generator for utcp manuals of Google Workspace's MCP servers (Gmail, Drive, Docs, Sheets, Slides, Calendar, Chat,
Tasks, People): nine manuals, 93 tools, so agents use a Google account through `utcp` instead of nine MCP servers'
tool lists.

- **Built on Google's own servers:** `generate` reads each server through `utcp import-mcp` (no sign-in needed) and
  adds the sign-in header, notes from live tests, `(untested)` marks and search wording. 90 of the 93 tools worked
  live on a personal account; the other three can't work there (Workspace-only, or refused by Google).
- **Sign-in and approvals included:** it writes the `oauth.toml` profile with the scopes each tool needs (read from
  Google's metadata) and an `approvals.toml` for Google's approval questions. Google's servers take OAuth only.
- **Keeps up with Google:** `check` compares Google's tool lists and scopes with the reviewed list; `search-test`
  checks that agents' searches find the right tools (39 of 39 in the top 3).
- **One static binary** (Rust), offline tests in CI, release archives for Linux and Windows. Needs utcp 0.4.0.

Docs: [README](./google-manuals/README.md), [operating guide](./google-manuals/docs/operating.md),
[specification](./google-manuals/docs/google-manuals-spec.md), [contributor rules](./google-manuals/AGENTS.md).

### [`ms-graph-manuals/`](./ms-graph-manuals/)

A generator that turns Microsoft's OpenAPI description of Microsoft Graph REST API v1.0 into twelve utcp HTTP manuals
(`msgraph_files`, `msgraph_search`, `msgraph_sites`, `msgraph_excel`, `msgraph_onenote`, `msgraph_mail`,
`msgraph_calendar`, `msgraph_teams`, `msgraph_meetings`, `msgraph_presence`, `msgraph_tasks`, `msgraph_users`), so
agents reach Microsoft 365 through `utcp` instead of MCP servers.

- **Verified source, fast subset slicing:** downloads `microsoftgraph/msgraph-metadata` (`openapi/v1.0/openapi.yaml`,
  ~45 MB) at a pinned commit, checks its SHA-256, and slices only the referenced routes and component schemas in under
  a second. Nothing from Microsoft is stored in this repository.
- **Safe file transfers and optimistic concurrency:** 220 tools covering OneDrive, SharePoint, Microsoft Lists, Excel
  workbooks, OneNote HTML pages, Outlook mail and calendars, Teams channels and chats, meeting VTT transcripts and
  recordings, live presence, Planner, To Do, and unified KQL search; file uploads enforce
  `@microsoft.graph.conflictBehavior=fail` (`409`) or mandatory `If-Match` ETag guards (`412`), plus PDF export.
  `--read-only` omits write tools.
- **One static binary** (Rust), offline tests in CI, release archives for Linux and Windows; pairs natively with `utcp`
  0.3.0+ built-in OAuth 2.0 sign-in (`utcp auth`).

Docs: [README](./ms-graph-manuals/README.md), [operating guide](./ms-graph-manuals/docs/operating.md),
[specification](./ms-graph-manuals/docs/ms-graph-manuals-spec.md), [contributor rules](./ms-graph-manuals/AGENTS.md).

### [`ms-workIQ-manuals/`](./ms-workIQ-manuals/)

A generator that emits the `workiq` utcp HTTP manual for Microsoft 365 Copilot on Microsoft Graph (`--copilot-chat`, 5
tools: `v1.0/copilot` semantic `retrieve_context`, `list_meeting_ai_insights`, and `get_meeting_ai_insight`, plus
`beta/copilot` `create_conversation` and synchronous `chat`) or standalone Microsoft Work IQ REST
(`workiq.svc.cloud.microsoft/rest`, 2 tools), with per-turn enterprise/web grounding and file-URI context controls.

Docs: [README](./ms-workIQ-manuals/README.md), [operating guide](./ms-workIQ-manuals/docs/operating.md),
[specification](./ms-workIQ-manuals/docs/ms-workiq-manuals-spec.md),
[contributor rules](./ms-workIQ-manuals/AGENTS.md).

### [`azure-manuals/`](./azure-manuals/)

A generator that emits two utcp HTTP manuals (`azure_core` and `azure_ai`, 30 tools total) for Azure Resource Manager
and the Azure AI Foundry / Azure OpenAI control plane (`management.azure.com`): subscriptions, resource groups, model
catalog and regional TPM capacity checks, model deployment provisioning, Azure Monitor metrics, Cost Management spend
queries, and Key Vault / Storage / VM inspection without exposing static keys (`listKeys` excluded by design).

Docs: [README](./azure-manuals/README.md), [operating guide](./azure-manuals/docs/operating.md),
[specification](./azure-manuals/docs/azure-manuals-spec.md), [contributor rules](./azure-manuals/AGENTS.md).

### [`powerbi-manuals/`](./powerbi-manuals/)

A generator that emits the `powerbi` utcp HTTP manual (26 tools) for Power BI REST API v1.0 (`api.powerbi.com`):
workspaces, semantic models/datasets, live DAX queries (`execute_dax_query`), refresh history and on-demand triggers,
push tables, reports, dashboards, and asynchronous PDF/PPTX/PNG export (`--read-only` keeps DAX queries while omitting
mutations).

Docs: [README](./powerbi-manuals/README.md), [operating guide](./powerbi-manuals/docs/operating.md),
[specification](./powerbi-manuals/docs/powerbi-manuals-spec.md), [contributor rules](./powerbi-manuals/AGENTS.md).

### [`sharepoint-manuals/`](./sharepoint-manuals/)

A generator that emits the `sharepoint` utcp HTTP manual (24 tools) for SharePoint Online's native `/_api/` REST
endpoints covering capabilities Microsoft Graph v1.0 does not expose: modern `.aspx` site page authoring and full
`CanvasContent1` webpart payloads, page comments, SharePoint Search REST KQL with refiners, site permission groups and
role assignments, navigation links, and Recycle Bin inspection and item restore.

Docs: [README](./sharepoint-manuals/README.md), [operating guide](./sharepoint-manuals/docs/operating.md),
[specification](./sharepoint-manuals/docs/sharepoint-manuals-spec.md),
[contributor rules](./sharepoint-manuals/AGENTS.md).

## Contributing

See [`AGENTS.md`](./AGENTS.md) for the repository layout rules; each project's own `AGENTS.md` has its specific rules.

## License

This project is licensed under the [MIT License](./LICENSE). `utcp-rs/crates/utcp-core` is derived from
[rs-utcp](https://github.com/universal-tool-calling-protocol/rs-utcp) 0.3.2 (`MIT OR Apache-2.0`); see
[`utcp-rs/NOTICE`](./utcp-rs/NOTICE). `azdo-manuals` reads Microsoft's MIT-licensed API specs at run time; see
[`azdo-manuals/NOTICE`](./azdo-manuals/NOTICE). `github-manuals` reads GitHub's MIT-licensed API description at run
time; see [`github-manuals/NOTICE`](./github-manuals/NOTICE). `google-manuals` reads Google's MCP servers at run
time; see [`google-manuals/NOTICE`](./google-manuals/NOTICE). `ms-graph-manuals` reads Microsoft's MIT-licensed Graph
OpenAPI description at run time; see [`ms-graph-manuals/NOTICE`](./ms-graph-manuals/NOTICE),
[`ms-workIQ-manuals/NOTICE`](./ms-workIQ-manuals/NOTICE), [`azure-manuals/NOTICE`](./azure-manuals/NOTICE),
[`powerbi-manuals/NOTICE`](./powerbi-manuals/NOTICE), and
[`sharepoint-manuals/NOTICE`](./sharepoint-manuals/NOTICE).
