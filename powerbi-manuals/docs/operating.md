# Operating `powerbi-manuals`

How to configure Microsoft Entra ID OAuth 2.0 authentication, generate full or read-only manuals, run live DAX queries,
and export Power BI reports through `utcp`.

## 1. Generating Full vs. Read-Only Manuals

```sh
# All 26 tools (20 reads + 6 writes):
powerbi-manuals generate --stage

# Read-only mode (20 tools: 18 GET endpoints + 2 live DAX query POST endpoints):
powerbi-manuals generate --read-only --stage
```

Files are written to `~/.local/share/powerbi-manuals` on Linux (`XDG_DATA_HOME`) and
`%LOCALAPPDATA%\powerbi-manuals\manuals` on Windows (`powerbi.utcp.json`, `scopes.md`, and `report.json`).

## 2. Authentication (`POWERBI_TOKEN`)

With `utcp` 0.3.0 or newer, add `POWERBI_TOKEN` to `~/.config/utcp/oauth.toml` (Windows:
`%APPDATA%\utcp\config\oauth.toml`):

```toml
[profiles.POWERBI_TOKEN]
issuer = "https://login.microsoftonline.com/<your-tenant-id>/v2.0"
client_id = "<your-approved-public-client-id>"
scopes = ["https://analysis.windows.net/powerbi/api/.default", "offline_access"]
```

If your public client registration uses explicit granular scopes instead of `.default`, request the read scopes listed
in `scopes.md` (`Workspace.Read.All`, `Dataset.Read.All`, `Report.Read.All`, `Dashboard.Read.All`, `App.Read.All`,
`Capacity.Read.All`, prefixed with `https://analysis.windows.net/powerbi/api/`).

Sign in once and verify:

```sh
utcp auth login POWERBI_TOKEN
utcp doctor
powerbi-manuals search-test --staged
utcp promote powerbi
```

## 3. Common Workflows

### Discover Workspaces and Semantic Models

```sh
utcp call powerbi.list_workspaces '{"$top": 25}' --fields value.name,value.id
utcp call powerbi.list_workspace_datasets '{"groupId": "<workspace-guid>"}' --fields value.name,value.id
```

### Run a Live DAX Query (`EVALUATE`)

`execute_dax_query` evaluates a DAX table expression directly against the semantic model (requires Build permission on
the dataset and the tenant's **Dataset Execute Queries REST API** setting enabled; capped by Power BI at 100,000 rows or
1,000,000 values per query):

```sh
utcp call powerbi.execute_dax_query --args-stdin <<'EOF'
{
  "groupId": "<workspace-guid>",
  "datasetId": "<dataset-guid>",
  "queries": [
    {
      "query": "EVALUATE TOPN(25, SUMMARIZECOLUMNS('Date'[FiscalYear], \"Revenue\", [Total Revenue]))"
    }
  ],
  "serializerSettings": {
    "includeNulls": true
  }
}
EOF
```

Tip: inspect model metadata dynamically via DAX `INFO.VIEW.TABLES()`, `INFO.VIEW.COLUMNS()`, and `INFO.VIEW.MEASURES()`
inside `EVALUATE` when exploring unfamiliar semantic models.

### Export a Power BI Report to PDF or PowerPoint

`ExportTo` runs asynchronously on Power BI Premium, Embedded, PPU, or Fabric capacities:

```sh
# 1. Start export job -> returns id (exportId)
utcp call powerbi.start_report_export '{
  "groupId": "<workspace-guid>",
  "reportId": "<report-guid>",
  "format": "PDF"
}'

# 2. Poll until status == "Succeeded"
utcp call powerbi.get_report_export_status '{
  "groupId": "<workspace-guid>",
  "reportId": "<report-guid>",
  "exportId": "<export-id>"
}'

# 3. Download finished file to a local path
utcp call powerbi.download_exported_report '{
  "groupId": "<workspace-guid>",
  "reportId": "<report-guid>",
  "exportId": "<export-id>"
}' --out ./report.pdf
```
