# Agent Instructions (`ms-workIQ-manuals`)

Paths below are relative to this `ms-workIQ-manuals/` folder unless they start with `.github/` (repository root).

## What this project is

A standalone Rust generator that emits the `workiq` [utcp](../utcp-rs/) HTTP manual (`workiq.utcp.json`), `scopes.md`,
and `report.json` for Microsoft Work IQ REST and Microsoft 365 Copilot Graph APIs:

- Default target: **Work IQ REST API** (`https://workiq.svc.cloud.microsoft/rest`, 2 tools: `create_conversation` and
  `chat`, delegated scope `api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask`).
- Optional `--copilot-chat` target: **Microsoft 365 Copilot on Microsoft Graph** (5 tools: live-verified `v1.0/copilot`
  semantic `retrieve_context`, `list_meeting_ai_insights`, and `get_meeting_ai_insight`, plus `beta/copilot`
  `create_conversation` and `chat` under a standard M365 Copilot user license).

## Rules

1. **No MCP wrappers or arbitrary URLs.** Keep fixed HTTPS endpoints (`workiq.svc.cloud.microsoft/rest`,
   `graph.microsoft.com/v1.0/copilot`, or `graph.microsoft.com/beta/copilot`) and `${WORKIQ_TOKEN}` header placeholders
   only.
2. **No secrets or tenant identifiers in source.** Client IDs, tenant IDs, and tokens belong only in the user's local
   `utcp` `oauth.toml` and protected store.
3. **Keep `(untested)` markers honest.** Tools verified live (`retrieve_context`, `list_meeting_ai_insights`,
   `get_meeting_ai_insight`) carry no `(untested)` prefix; keep `(untested)` in descriptions and `untested` in tags on
   `create_conversation` and `chat` until exercised live with all required delegated scopes consented.
4. **Lockstep updates:** run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, and
   `cargo test --locked`, and keep `README.md`, `docs/operating.md`, `docs/ms-workiq-manuals-spec.md`,
   `.github/workflows/ms-workIQ-manuals.yml`, and the root `README.md` synchronized in the same commit.
