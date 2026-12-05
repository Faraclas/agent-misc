# Agent Instructions (`ms-workIQ-manuals`)

Paths below are relative to this `ms-workIQ-manuals/` folder unless they start with `.github/` (repository root).

## What this project is

A standalone Rust generator that emits the `workiq` [utcp](../utcp-rs/) HTTP manual (`workiq.utcp.json`), `scopes.md`,
and `report.json` for Microsoft's synchronous `copilotConversation` REST contract:

- Default target: **Work IQ REST API** (`https://workiq.svc.cloud.microsoft/rest`, delegated scope
  `api://workiq.svc.cloud.microsoft/WorkIQAgent.Ask`).
- Optional `--copilot-chat` target: **Microsoft 365 Copilot Chat API** (`https://graph.microsoft.com/beta/copilot`,
  using a standard M365 Copilot user license and the seven documented Microsoft Graph delegated scopes).

## Rules

1. **No MCP wrappers or arbitrary URLs.** Keep fixed HTTPS endpoints (`workiq.svc.cloud.microsoft/rest` or
   `graph.microsoft.com/beta/copilot`) and `${WORKIQ_TOKEN}` header placeholders only.
2. **No secrets or tenant identifiers in source.** Client IDs, tenant IDs, and tokens belong only in the user's local
   `utcp` `oauth.toml` and protected store.
3. **Keep `(untested)` markers honest.** Until `create_conversation` and `chat` are exercised live against an
   entitled tenant account, keep `(untested)` in their descriptions and `untested` in their tags.
4. **Lockstep updates:** run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, and
   `cargo test --locked`, and keep `README.md`, `docs/operating.md`, `docs/ms-workiq-manuals-spec.md`,
   `.github/workflows/ms-workIQ-manuals.yml`, and the root `README.md` synchronized in the same commit.
