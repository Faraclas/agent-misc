# `azure-manuals` Specification

## 1. Manuals and Hints (`src/generate.rs`)

- **Base URL:** `https://management.azure.com`
- **Token placeholder:** `${AZURE_TOKEN}` in `Authorization: Bearer ${AZURE_TOKEN}`
  (`https://management.azure.com/.default`).
- **Manuals emitted:**
  1. `azure_core` (`azure_core.utcp.json`, 17 tools / 16 read-only) — hint:
     `Azure subscriptions, resource groups, VMs, vaults, cost` (55 chars).
  2. `azure_ai` (`azure_ai.utcp.json`, 13 tools / 10 read-only) — hint:
     `Azure AI Foundry and OpenAI accounts, models, deployments` (57 chars).
- **Sidecar artifacts:** `scopes.md` (delegated OAuth scope and RBAC summary) and `report.json` (tool inventory,
  read-only counts, and `excluded_by_design` rationale).

## 2. HTTP & Body Serialization Contract

- Every ARM endpoint pins an explicit `api-version` directly in `tool_call_template.url`:
  - `Microsoft.CognitiveServices`: `2024-10-01`
  - Subscriptions & locations: `2022-12-01`
  - Resource groups & generic resources: `2024-03-01`
  - `Microsoft.KeyVault/vaults`: `2023-07-01`
  - `Microsoft.Storage/storageAccounts`: `2023-05-01`
  - `Microsoft.Compute/virtualMachines`: `2024-07-01`
  - `Microsoft.Insights` (`metricDefinitions`, `metrics`): `2024-02-01`
  - `Microsoft.CostManagement/query`: `2023-11-01`
- Because fixed `api-version` values live in `url` rather than `inputs.properties`, none of the `POST`/`PUT` tools mix
  dynamic query parameters with a JSON body. Path placeholders (`{subscriptionId}`, `{resourceGroupName}`, etc.) are
  consumed into the URL by `utcp`, and the remaining top-level input fields serialize directly as the JSON request body.
  If a future `POST`/`PUT`/`PATCH` tool requires dynamic query parameters alongside a JSON body, set
  `"body_field": "body"` on `tool_call_template` and nest the payload schema under `inputs.properties.body`.

## 3. Safety & Read-Only Semantics

- **Write tools (omitted by `--read-only`):** `azure_core.create_or_update_resource_group`,
  `azure_ai.create_or_update_ai_account`, `azure_ai.create_or_update_deployment`, and `azure_ai.delete_deployment`.
  Each carries `(untested)` in `description` and `"untested"` in `tags` until added to `TESTED_WRITES`.
- **Read-only POST:** `azure_core.query_subscription_cost` (`POST .../providers/Microsoft.CostManagement/query`) has
  `is_write = false`, so `--read-only` retains it alongside all 25 `GET` tools.
- **Exclusions (`excluded_by_design`):** all `listKeys` endpoints, Key Vault secret-value endpoints, RBAC
  role-assignment mutations, and resource-group/account/vault/storage/VM `DELETE` endpoints are permanently excluded.
  Only `azure_ai.delete_deployment` is allowed, with `DELETE_NOTE` appended to its description.
