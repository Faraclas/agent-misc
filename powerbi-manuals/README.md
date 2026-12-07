# powerbi-manuals

Generates the `powerbi` [utcp](../utcp-rs/) HTTP manual for the Microsoft Power BI REST API (`v1.0/myorg`), giving
agents direct access to workspaces, semantic models (datasets), live synchronous DAX queries, dataset refreshes, push
tables, reports, dashboards, and PDF/PPTX/PNG exports without MCP servers.

- **Contract:** encodes 27 curated Power BI REST API v1.0 endpoints (`21` reads including `execute_dax_query` and
  `execute_my_dax_query`, plus `6` writes) against `https://api.powerbi.com/v1.0/myorg`.
- **Read-only mode (`--read-only`):** emits the `21` read-only tools (`19` `GET` endpoints plus the two read-only
  `POST` DAX query endpoints) and omits all `6` write mutations.
- **Requirements:** one static Rust binary, no runtime or network access during generation; `utcp` 0.2.8+ (`0.3.0+`
  recommended for built-in `utcp auth` OAuth 2.0 sign-in and silent token renewal).
- **Docs:** this README, the [operating guide](./docs/operating.md), and the
  [specification](./docs/powerbi-manuals-spec.md).

## Installation

- **Linux (x86_64):** release archive `powerbi-manuals-x86_64-unknown-linux-musl.tar.gz` (tags `powerbi-manuals-v*`).
  Copy `powerbi-manuals` to `~/.local/bin/`.
- **Windows:** release archive `powerbi-manuals-x86_64-pc-windows-msvc.zip` containing `powerbi-manuals.exe`.
- **From source:**

  ```sh
  cd powerbi-manuals
  cargo build --release --locked
  cargo test --locked
  install -Dm755 target/release/powerbi-manuals ~/.local/bin/powerbi-manuals
  ```

## Tools (`powerbi` manual — 26 tools: 20 reads, 6 writes)

### Workspaces & Capacities (4 tools: 3 reads, 1 write)

| Tool | Request | Mode | Purpose |
| --- | --- | --- | --- |
| `powerbi.list_workspaces` | `GET /groups` | Read | List Power BI workspaces (`$filter`, `$top`, `$skip`) |
| `powerbi.create_workspace` | `POST /groups?workspaceV2=True` | Write | Create a new Power BI v2 workspace |
| `powerbi.list_workspace_users` | `GET /groups/{groupId}/users` | Read | List users, groups, and service principals in a workspace |
| `powerbi.list_capacities` | `GET /capacities` | Read | List Power BI Premium and Fabric capacities |

### Datasets / Semantic Models & Live DAX Queries (13 tools: 9 reads, 4 writes)

| Tool | Request | Mode | Purpose |
| --- | --- | --- | --- |
| `powerbi.list_my_datasets` | `GET /datasets` | Read | List datasets in personal My Workspace |
| `powerbi.list_workspace_datasets` | `GET /groups/{groupId}/datasets` | Read | List datasets (semantic models) in a workspace |
| `powerbi.get_dataset` | `GET /groups/{groupId}/datasets/{datasetId}` | Read | Get dataset metadata, `configuredBy`, `isRefreshable`, and storage mode |
| `powerbi.execute_dax_query` | `POST /groups/{groupId}/datasets/{datasetId}/executeQueries` | Read (`POST`) | Execute a live DAX query (`EVALUATE ...`) against a workspace semantic model |
| `powerbi.execute_my_dax_query` | `POST /datasets/{datasetId}/executeQueries` | Read (`POST`) | Execute a live DAX query (`EVALUATE ...`) in My Workspace |
| `powerbi.list_dataset_datasources` | `GET /groups/{groupId}/datasets/{datasetId}/datasources` | Read | List upstream data sources connected to a dataset |
| `powerbi.list_dataset_parameters` | `GET /groups/{groupId}/datasets/{datasetId}/parameters` | Read | List Power Query (`M`) parameters on a dataset |
| `powerbi.update_dataset_parameters` | `POST /groups/{groupId}/datasets/{datasetId}/Default.UpdateParameters` | Write | Update Power Query parameter values on a dataset |
| `powerbi.list_refresh_history` | `GET /groups/{groupId}/datasets/{datasetId}/refreshes` | Read | List recent refresh runs, status, timestamps, and error details |
| `powerbi.refresh_dataset` | `POST /groups/{groupId}/datasets/{datasetId}/refreshes` | Write | Trigger an on-demand dataset refresh |
| `powerbi.list_push_tables` | `GET /groups/{groupId}/datasets/{datasetId}/tables` | Read | List tables and schemas on a push dataset |
| `powerbi.post_table_rows` | `POST /groups/{groupId}/datasets/{datasetId}/tables/{tableName}/rows` | Write | Append rows into a push dataset table |
| `powerbi.delete_table_rows` | `DELETE /groups/{groupId}/datasets/{datasetId}/tables/{tableName}/rows` | Write | Clear all rows from a push dataset table |

### Reports, Pages, Dashboards & File Export (9 tools: 8 reads, 1 write)

| Tool | Request | Mode | Purpose |
| --- | --- | --- | --- |
| `powerbi.list_my_reports` | `GET /reports` | Read | List Power BI reports in My Workspace |
| `powerbi.list_workspace_reports` | `GET /groups/{groupId}/reports` | Read | List Power BI reports in a workspace |
| `powerbi.get_report` | `GET /groups/{groupId}/reports/{reportId}` | Read | Get report metadata, `datasetId`, and `webUrl` |
| `powerbi.list_report_pages` | `GET /groups/{groupId}/reports/{reportId}/pages` | Read | List pages/tabs (`name`, `displayName`, `order`) in a report |
| `powerbi.start_report_export` | `POST /groups/{groupId}/reports/{reportId}/ExportTo` | Write | Start async export of a report to `PDF`, `PPTX`, or `PNG` |
| `powerbi.get_report_export_status` | `GET /groups/{groupId}/reports/{reportId}/exports/{exportId}` | Read | Poll status and `percentComplete` of an export job |
| `powerbi.download_exported_report` | `GET /groups/{groupId}/reports/{reportId}/exports/{exportId}/file` | Read | Download the exported PDF, PPTX, or PNG file (`--out`) |
| `powerbi.list_workspace_dashboards` | `GET /groups/{groupId}/dashboards` | Read | List Power BI dashboards in a workspace |
| `powerbi.list_dashboard_tiles` | `GET /groups/{groupId}/dashboards/{dashboardId}/tiles` | Read | List visual tiles and report/dataset links on a dashboard |

## Usage

```sh
# Full manual (26 tools: 20 reads + 6 writes):
powerbi-manuals generate --stage

# Or read-only manual (20 tools, including live DAX queries):
powerbi-manuals generate --read-only --stage
```

Then configure `POWERBI_TOKEN` in `~/.config/utcp/oauth.toml`, run `utcp auth login POWERBI_TOKEN`, verify with
`powerbi-manuals search-test --staged`, and activate with `utcp promote powerbi`.
