# ms-graph-manuals

Generates twelve [utcp](../utcp-rs/) HTTP manuals for Microsoft Graph REST API v1.0 across Microsoft 365 productivity
workloads, so agents call OneDrive, SharePoint, Excel, OneNote, Outlook, Teams, meeting transcripts, presence, Planner,
To Do, and directory tools through `utcp` (`search` -> `schema` -> `call`) without MCP servers.

- **Source:** Microsoft's OpenAPI 3 description,
  [`microsoftgraph/msgraph-metadata`](https://github.com/microsoftgraph/msgraph-metadata) (MIT), file
  `openapi/v1.0/openapi.yaml` at the commit pinned in [`pins.json`](./pins.json). Downloaded on first run (~45 MB),
  verified against its pinned SHA-256, cached locally, and sliced to the transitively referenced paths and schemas in
  under a second. Nothing from Microsoft is stored in this repository.
- **Output:** twelve manuals (`msgraph_*`, 220 tools total; `--read-only` omits write tools), `scopes.md` (delegated
  Graph permissions per manual), and `report.json` (tool inventory, overlays, and excluded surfaces). Manuals contain
  no tenant, user, or client identifiers: one generated set works for any organization.
- **Requirements:** one static binary, no runtime; `utcp` 0.2.8 or newer (`utcp` 0.3.0+ recommended for built-in OAuth
  2.0 sign-in and automatic token refresh via `utcp auth`).
- **Docs:** this README, the [operating guide](./docs/operating.md) (`oauth.toml` setup, per-manual token overrides,
  Word/PowerPoint edit loop, upgrades) and the [specification](./docs/ms-graph-manuals-spec.md).

## Installation

- **Linux (x86_64):** release archive `ms-graph-manuals-x86_64-unknown-linux-musl.tar.gz` (tags
  `ms-graph-manuals-v*`), a static binary for any x86_64 Linux distribution. Copy `ms-graph-manuals` to
  `~/.local/bin/`.
- **Windows:** release archive `ms-graph-manuals-x86_64-pc-windows-msvc.zip` containing `ms-graph-manuals.exe`.
- **From source:**

  ```sh
  cd ms-graph-manuals
  cargo build --release --locked
  cargo test --locked
  install -Dm755 target/release/ms-graph-manuals ~/.local/bin/ms-graph-manuals
  ```

## The manuals

| Manual | Tools | Workload coverage | Hint for `--hint` |
| --- | ---: | --- | --- |
| `msgraph_files` | 22 | OneDrive & SharePoint drives, folders, path lookup, sharing URLs, binary download, Word/PowerPoint/Excel -> PDF export, no-overwrite upload (`409`), `If-Match` conditional replace (`412`) | OneDrive and SharePoint files, folders, drives, sites |
| `msgraph_search` | 1 | Unified Microsoft Search (`POST /search/query`) KQL across files (Word, PowerPoint, Excel, PDF full-text), SharePoint, Outlook mail, and calendar events | Search OneDrive, SharePoint, Outlook mail, Teams, events |
| `msgraph_sites` | 21 | SharePoint sites, hostname/path resolution, Microsoft Lists, columns, list items, and modern pages | SharePoint sites, Microsoft Lists, columns, pages |
| `msgraph_excel` | 24 | Excel `.xlsx` workbooks: sessions (`workbook-session-id`), worksheets, tables, rows, cell ranges, formulas | Excel workbooks: sheets, tables, rows, cell ranges |
| `msgraph_onenote` | 22 | Personal, SharePoint site, and M365 Group OneNote notebooks, section groups, sections, pages, and HTML content | OneNote notebooks, section groups, sections, pages |
| `msgraph_mail` | 26 | Outlook messages, folders, attachments (metadata and raw binary download), drafts, reply/forward, send, move | Outlook email: messages, inbox, folders, attachments, send |
| `msgraph_calendar` | 18 | Outlook calendars, `calendarView` date-range expansion, events, RSVP actions, free/busy schedules | Outlook calendars, calendar views, events, schedules |
| `msgraph_teams` | 25 | Joined Teams, team members, channels, channel `filesFolder`, messages/replies/edits, 1:1 & group chats | Microsoft Teams: teams, channels, messages, chats |
| `msgraph_meetings` | 10 | Teams online meetings, speaker-attributed WebVTT (`text/vtt`) transcripts, MP4 recordings, attendance reports | Teams online meetings, VTT speaker transcripts, recordings |
| `msgraph_presence` | 3 | Live Microsoft Teams user presence, availability, activity, and bulk status lookup (`Presence.Read.All`) | Microsoft Teams live user presence, availability, status |
| `msgraph_tasks` | 33 | Microsoft Planner (plans, buckets, tasks, checklists with `If-Match` ETag guards) and Microsoft To Do | Microsoft Planner plans and tasks, Microsoft To Do |
| `msgraph_users` | 15 | Signed-in profile (`/me`), colleague lookup, manager/direct reports, M365 groups, organization info | Microsoft 365 users, profile, groups, organization |

**Finding the tools:** tools for your own notebooks, drives and mail have plain names (`msgraph_onenote.list_pages`;
a site's or a group's copy says so: `list_site_pages`). Where Graph's wording misses what people ask for ("read my
email", "what is on my calendar today", "who am I"), a tool's description adds a plain sentence in those words
(`PEOPLE_WORDS` in `src/config.rs`), and each hint names its products with their capitals, which `utcp search`
(0.4.2+) uses to rank the tools of a product a query names first. In 0.1.2 the 14 OneNote tools named `*_my_*` lost
the `my` (`list_my_pages` is now `list_pages`): run `generate --stage` again, then `utcp diff` and promote.

**Word (`.docx`) and PowerPoint (`.pptx`) workflows:** Microsoft Graph provides no server-side paragraph or slide REST
model. Agents edit Word and PowerPoint documents through `msgraph_files`: read current `eTag` (`get_item`), download
bytes (`download_item --out`), edit locally, and push back with `replace_item_content` (`If-Match` prevents silent
overwrites) or `upload_new_item` (`conflictBehavior=fail`), or convert to PDF via `export_item_pdf`.

## Usage

```sh
ms-graph-manuals generate --stage
```

Writes the manuals, `scopes.md`, and `report.json` to `~/.local/share/ms-graph-manuals` (Windows:
`%LOCALAPPDATA%\ms-graph-manuals\manuals`) and stages all twelve manuals in `utcp`:

1. Configure `MSGRAPH_TOKEN` in `~/.config/utcp/oauth.toml` and sign in with `utcp auth login MSGRAPH_TOKEN` (see the
   [operating guide](./docs/operating.md)).
2. Review and test staged manuals: `utcp diff 'msgraph_*'` and `ms-graph-manuals search-test --staged`.
3. Activate them for all agents: `utcp promote 'msgraph_*'`.

## What is left out

| Surface | Reason |
| --- | --- |
| `/deviceManagement`, `/deviceAppManagement`, `/devices` | Intune device fleet administration (outside M365 productivity scope) |
| `/security`, `/compliance`, `/informationProtection`, `/auditLogs` | Defender, Purview compliance, and tenant security administration |
| `/identityGovernance`, `/policies`, `/roleManagement`, `/applications`, `/servicePrincipals` | Entra ID tenant, policy, and app administration |
| `/admin`, `/print`, `/reports`, `/Education`, `/financials` | Tenant admin, Universal Print, vertical, and reporting APIs |
| Redundant OData navigation cross-products and `workbook/functions/*` | Duplicate nested paths and 300+ individual worksheet formula RPC endpoints |
| `DELETE /drives/{id}`, `DELETE /users/{id}`, `DELETE /groups/{id}`, `DELETE /teams/{id}` | Destructive container and account deletions excluded for agent safety |
