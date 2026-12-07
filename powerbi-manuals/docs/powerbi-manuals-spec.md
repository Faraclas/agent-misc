# `powerbi-manuals` Specification

## 1. Contract Scope (`src/generate.rs`)

- **Manual name:** `powerbi` (`hint`: `Power BI workspaces, datasets, DAX queries, reports`, 51 chars, `<= 60`).
- **Base URL:** `https://api.powerbi.com/v1.0/myorg`.
- **Authentication:** `Authorization: Bearer ${POWERBI_TOKEN}` (OAuth 2.0 resource scope
  `https://analysis.windows.net/powerbi/api/.default`).
- **Tool inventory:** 26 tools across three functional groups:
  1. **Workspaces & Capacities (4 tools: 3 reads, 1 write):** `list_workspaces`, `create_workspace`,
     `list_workspace_users`, `list_capacities`.
  2. **Datasets / Semantic Models & Live DAX Queries (13 tools: 9 reads, 4 writes):** `list_my_datasets`,
     `list_workspace_datasets`, `get_dataset`, `execute_dax_query` (read-only `POST`), `execute_my_dax_query` (read-only
     `POST`), `list_dataset_datasources`, `list_dataset_parameters`, `update_dataset_parameters`,
     `list_refresh_history`, `refresh_dataset`, `list_push_tables`, `post_table_rows`, `delete_table_rows`.
  3. **Reports, Pages, Dashboards & File Export (9 tools: 8 reads, 1 write):** `list_my_reports`,
     `list_workspace_reports`, `get_report`, `list_report_pages`, `start_report_export`, `get_report_export_status`,
     `download_exported_report` (binary file download), `list_workspace_dashboards`, `list_dashboard_tiles`.

## 2. Safety & UTCP Conventions

- **Read-only mode (`--read-only`):** emits all `GET` tools plus `POST_READS` (`execute_dax_query`,
  `execute_my_dax_query`) for `21` total tools, omitting all `6` write mutations.
- **Untested write markers:** writes not present in `TESTED_WRITES` prefix `description` with `(untested) ` and append
  `"untested"` to `tags`.
- **Destructive `DELETE` warning:** `delete_table_rows` appends
  `" Delete only what the user asked for or what you created."` to `description`.
- **Binary file output:** `download_exported_report` sets `tool_call_template.response_type = "file"` and declares the
  standard `utcp` file reference schema (`type`, `path`, `mime_type`, `bytes`, `filename`).

## 3. CLI & Artifacts (`src/cli.rs`)

- `powerbi-manuals generate [--out <dir>] [--stage] [--read-only] [--utcp <path>]` writes `powerbi.utcp.json`,
  `scopes.md`, and `report.json` atomically via PID-suffixed temp files.
- `powerbi-manuals search-test [--staged] [--utcp <path>] [--top <N>] [--cases <path>]` verifies natural-language query
  recall in `utcp search` against `tests/search-checks.txt`.
