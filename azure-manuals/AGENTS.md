# Agent Instructions (`azure-manuals`)

Paths below are relative to this `azure-manuals/` folder unless they start with `.github/` (repository root).

## What this project is

A standalone Rust generator that emits two [utcp](../utcp-rs/) HTTP manuals (`azure_core.utcp.json` and
`azure_ai.utcp.json`), `scopes.md`, and `report.json` for Azure Resource Manager (`https://management.azure.com`):

- `azure_core` (17 tools, 16 in `--read-only`): subscriptions, locations, resource groups, generic resources, Key Vault
  metadata, Storage account metadata, virtual machines, Azure Monitor metrics, and Cost Management queries.
- `azure_ai` (13 tools, 10 in `--read-only`): Azure AI Foundry / Azure OpenAI / Cognitive Services accounts, regional
  foundation model catalogs, TPM/PTU capacities, regional quota usages, model deployments, and RAI policies.

## Rules

1. **No MCP wrappers, secret retrieval, or arbitrary URLs.** Keep fixed `https://management.azure.com` endpoints with
   `Authorization: Bearer ${AZURE_TOKEN}` only. Never add `listKeys` endpoints (Cognitive Services keys, Storage keys,
   or Key Vault data-plane secrets) or RBAC role-assignment mutations.
2. **Destructive delete guardrail.** Never add subscription, resource-group, AI-account, Key Vault, Storage, or VM
   `DELETE` tools; only `azure_ai.delete_deployment` is permitted (with `DELETE_NOTE`).
3. **No secrets or real Azure identifiers in source.** Subscription IDs, tenant IDs, client IDs, and tokens belong only
   in the user's local `utcp` `oauth.toml` and protected credential store.
4. **Keep `(untested)` markers honest.** Mutating tools (`PUT`/`DELETE`) carry `(untested)` in `description` and
   `untested` in `tags` until verified live and recorded in `TESTED_WRITES`. Read-only tools (including
   `azure_core.query_subscription_cost`) stay available under `--read-only`.
5. **Lockstep updates:** run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, and
   `cargo test --locked`, and keep `README.md`, `docs/operating.md`, `docs/azure-manuals-spec.md`, and
   `.github/workflows/azure-manuals.yml` synchronized.
