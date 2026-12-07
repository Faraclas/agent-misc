# Operating `azure-manuals`

How to configure Microsoft Entra ID authentication for Azure Resource Manager, stage `azure_core` and `azure_ai`, and
inspect or manage Azure AI Foundry / Azure OpenAI deployments safely through `utcp`.

## 1. Choosing Full vs. Read-Only Mode

1. **Full manuals (`azure-manuals generate --stage`, default — 30 tools):**
   - Includes all 26 read/query tools plus 4 targeted mutations: `azure_core.create_or_update_resource_group`,
     `azure_ai.create_or_update_ai_account`, `azure_ai.create_or_update_deployment`, and `azure_ai.delete_deployment`.
2. **Read-only manuals (`azure-manuals generate --read-only --stage` — 26 tools):**
   - Omits all `PUT` and `DELETE` tools while preserving every `GET` tool and the read-only Cost Management query
     `azure_core.query_subscription_cost` (`POST`).

## 2. Authentication (`AZURE_TOKEN`)

With `utcp` 0.3.0 or newer, add `AZURE_TOKEN` to `~/.config/utcp/oauth.toml` (Windows:
`%APPDATA%\utcp\config\oauth.toml`):

```toml
[profiles.AZURE_TOKEN]
issuer = "https://login.microsoftonline.com/<your-tenant-id>/v2.0"
client_id = "<your-approved-public-client-id>"
scopes = ["https://management.azure.com/.default", "offline_access"]
```

Sign in once and verify credential readiness:

```sh
utcp auth login AZURE_TOKEN
utcp doctor
```

Azure RBAC governs what the signed-in identity can access: `Reader` and `Cost Management Reader` cover read-only
inspection, metrics, and cost queries; `Cognitive Services Contributor` (or `Contributor`) on a target resource group is
required to create AI accounts or model deployments.

## 3. Common Workflows

1. Discover accessible subscriptions and check regional TPM capacity for `gpt-4o`:

   ```sh
   utcp call azure_core.list_subscriptions '{}'
   utcp call azure_ai.list_model_capacities '{
     "subscriptionId": "<your-subscription-id>",
     "modelFormat": "OpenAI",
     "modelName": "gpt-4o"
   }'
   ```

2. Provision a `GlobalStandard` deployment on an Azure AI Foundry or Azure OpenAI account:

   ```sh
   utcp call azure_ai.create_or_update_deployment --args-stdin <<'EOF'
   {
     "subscriptionId": "<your-subscription-id>",
     "resourceGroupName": "rg-ai-sandbox",
     "accountName": "aoai-sandbox",
     "deploymentName": "gpt-4o",
     "sku": {"name": "GlobalStandard", "capacity": 50},
     "properties": {
       "model": {"format": "OpenAI", "name": "gpt-4o", "version": "2024-11-20"}
     }
   }
   EOF
   ```

3. Query token metrics or month-to-date subscription spend:

   ```sh
   utcp call azure_core.query_resource_metrics '{
     "subscriptionId": "<your-subscription-id>",
     "resourceGroupName": "rg-ai-sandbox",
     "providerNamespace": "Microsoft.CognitiveServices",
     "resourceType": "accounts",
     "resourceName": "aoai-sandbox",
     "metricnames": "ProcessedPromptTokens,GeneratedCompletionTokens",
     "timespan": "PT24H",
     "interval": "PT1H",
     "aggregation": "Total"
   }'

   utcp call azure_core.query_subscription_cost '{
     "subscriptionId": "<your-subscription-id>",
     "type": "ActualCost",
     "timeframe": "MonthToDate",
     "dataset": {
       "granularity": "None",
       "aggregation": {"totalCost": {"name": "Cost", "function": "Sum"}},
       "grouping": [{"type": "Dimension", "name": "ServiceName"}]
     }
   }'
   ```
