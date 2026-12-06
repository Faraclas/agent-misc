# azure-manuals

Generates the `azure_core` and `azure_ai` [utcp](../utcp-rs/) HTTP manuals for Azure Resource Manager, Azure AI
Foundry, and Azure OpenAI, giving agents structured cloud inspection, model deployment management, telemetry, and cost
queries without MCP servers.

- **Contract:** 30 curated ARM HTTP tools across two manuals (`azure_core` with 17 tools and `azure_ai` with 13 tools;
  26 tools total with `--read-only`), authenticated with `Bearer ${AZURE_TOKEN}`
  (`https://management.azure.com/.default`).
- **Requirements:** one static Rust binary, zero network access during generation; `utcp` 0.2.8+ (`0.3.0+` recommended
  for `utcp auth` OAuth 2.0 sign-in and silent token renewal).
- **Docs:** this README, the [operating guide](./docs/operating.md), and the
  [specification](./docs/azure-manuals-spec.md).

## Installation

- **Linux (x86_64):** release archive `azure-manuals-x86_64-unknown-linux-musl.tar.gz` (tags `azure-manuals-v*`). Copy
  `azure-manuals` to `~/.local/bin/`.
- **Windows:** release archive `azure-manuals-x86_64-pc-windows-msvc.zip` containing `azure-manuals.exe`.
- **From source:**

  ```sh
  cd azure-manuals
  cargo build --release --locked
  cargo test --locked
  install -Dm755 target/release/azure-manuals ~/.local/bin/azure-manuals
  ```

## Manuals and Tools

### `azure_ai` (13 tools, `api-version=2024-10-01`)

| Tool | Request | Purpose |
| --- | --- | --- |
| `azure_ai.list_ai_accounts` | `GET /subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/accounts` | List Azure AI Foundry, OpenAI, and Cognitive Services accounts across a subscription |
| `azure_ai.list_rg_ai_accounts` | `GET /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.CognitiveServices/accounts` | List Azure AI Foundry and OpenAI accounts in a resource group |
| `azure_ai.get_ai_account` | `GET .../providers/Microsoft.CognitiveServices/accounts/{accountName}` | Get endpoint URL, kind (`AIServices`/`OpenAI`), SKU, location, and properties |
| `azure_ai.create_or_update_ai_account` | `PUT .../providers/Microsoft.CognitiveServices/accounts/{accountName}` | Create or update an Azure AI Foundry or Azure OpenAI account |
| `azure_ai.list_location_models` | `GET /subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/locations/{location}/models` | List foundation models available to deploy in an Azure region |
| `azure_ai.list_model_capacities` | `GET /subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/modelCapacities` | Check available TPM/PTU deployment capacity across regions for a model |
| `azure_ai.list_location_usages` | `GET /subscriptions/{subscriptionId}/providers/Microsoft.CognitiveServices/locations/{location}/usages` | Get current regional TPM quota usage versus limits |
| `azure_ai.list_deployments` | `GET .../accounts/{accountName}/deployments` | List provisioned model deployments on an account |
| `azure_ai.get_deployment` | `GET .../accounts/{accountName}/deployments/{deploymentName}` | Get details of a model deployment |
| `azure_ai.create_or_update_deployment` | `PUT .../accounts/{accountName}/deployments/{deploymentName}` | Provision a model deployment or update TPM capacity/version |
| `azure_ai.delete_deployment` | `DELETE .../accounts/{accountName}/deployments/{deploymentName}` | Delete an individual model deployment and release TPM quota |
| `azure_ai.list_account_models` | `GET .../accounts/{accountName}/models` | List models eligible for deployment on a specific account |
| `azure_ai.list_rai_policies` | `GET .../accounts/{accountName}/raiPolicies` | List Responsible AI content-filtering policies on an account |

### `azure_core` (17 tools)

| Tool | Request | Purpose |
| --- | --- | --- |
| `azure_core.list_subscriptions` | `GET /subscriptions` | List Azure subscriptions accessible to the signed-in account |
| `azure_core.get_subscription` | `GET /subscriptions/{subscriptionId}` | Get metadata and state for an Azure subscription |
| `azure_core.list_locations` | `GET /subscriptions/{subscriptionId}/locations` | List Azure regions available to a subscription |
| `azure_core.list_resource_groups` | `GET /subscriptions/{subscriptionId}/resourcegroups` | List or tag-filter resource groups in a subscription |
| `azure_core.get_resource_group` | `GET /subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}` | Get metadata and tags for a resource group |
| `azure_core.create_or_update_resource_group` | `PUT /subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}` | Create or update tags on a resource group |
| `azure_core.list_resources` | `GET /subscriptions/{subscriptionId}/resources` | List or filter Azure resources across a subscription |
| `azure_core.list_rg_resources` | `GET /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/resources` | List Azure resources inside a resource group |
| `azure_core.list_key_vaults` | `GET /subscriptions/{subscriptionId}/providers/Microsoft.KeyVault/vaults` | List Key Vault metadata and `vaultUri` (never secret values) |
| `azure_core.get_key_vault` | `GET .../providers/Microsoft.KeyVault/vaults/{vaultName}` | Get SKU, RBAC/access-policy metadata, and `vaultUri` of a Key Vault |
| `azure_core.list_storage_accounts` | `GET /subscriptions/{subscriptionId}/providers/Microsoft.Storage/storageAccounts` | List Storage account metadata and endpoints (never keys) |
| `azure_core.get_storage_account` | `GET .../providers/Microsoft.Storage/storageAccounts/{accountName}` | Get properties and endpoints of a Storage account |
| `azure_core.list_virtual_machines` | `GET /subscriptions/{subscriptionId}/providers/Microsoft.Compute/virtualMachines` | List Azure virtual machines across a subscription |
| `azure_core.get_virtual_machine` | `GET .../providers/Microsoft.Compute/virtualMachines/{vmName}` | Get VM hardware, OS, network, and optional `instanceView` power state |
| `azure_core.list_metric_definitions` | `GET .../providers/Microsoft.Insights/metricDefinitions` | List available Azure Monitor metric names for any resource |
| `azure_core.query_resource_metrics` | `GET .../providers/Microsoft.Insights/metrics` | Query Azure Monitor time-series metrics (tokens, requests, latency, CPU) |
| `azure_core.query_subscription_cost` | `POST /subscriptions/{subscriptionId}/providers/Microsoft.CostManagement/query` | Query actual or amortized subscription spend (kept in `--read-only`) |

## What is left out

`azure-manuals` enforces a strict control-plane safety boundary (also recorded under `excluded_by_design` in
`report.json`):

- **No `listKeys` or secret-value endpoints:** Cognitive Services `listKeys`, Storage `listKeys`, and Key Vault
  data-plane secret reads (`*.vault.azure.net/secrets/*`) are never generated, preventing static API keys and
  connection strings from entering agent context or logs. Prefer Microsoft Entra ID bearer tokens for data-plane calls.
- **No destructive resource deletions:** subscription, resource-group, AI-account, Key Vault, Storage account, and VM
  `DELETE` operations are excluded. Only `azure_ai.delete_deployment` is emitted so agents can retire temporary model
  deployments and reclaim regional TPM quota when instructed.
- **No IAM/RBAC mutations:** `Microsoft.Authorization/roleAssignments` writes are omitted so agents cannot alter access
  control.

## Usage

```sh
# Full manuals (30 tools across azure_core and azure_ai):
azure-manuals generate --stage

# Or read-only mode (26 tools; omits PUT/DELETE while keeping query_subscription_cost):
azure-manuals generate --read-only --stage
```

Then configure `AZURE_TOKEN` in `~/.config/utcp/oauth.toml`, run `utcp auth login AZURE_TOKEN`, verify with
`azure-manuals search-test --staged`, and activate with `utcp promote 'azure_*'`.
