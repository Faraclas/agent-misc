# Agent Instructions (`powerbi-manuals`)

Paths below are relative to this `powerbi-manuals/` folder unless they start with `.github/` (repository root).

## What this project is

A standalone Rust generator that emits the `powerbi` [utcp](../utcp-rs/) HTTP manual (`powerbi.utcp.json`), `scopes.md`,
and `report.json` for the Microsoft Power BI REST API (`https://api.powerbi.com/v1.0/myorg`, delegated OAuth 2.0 scope
`https://analysis.windows.net/powerbi/api/.default`).

## Rules

1. **No MCP wrappers or arbitrary URLs.** Keep fixed HTTPS endpoints rooted at `https://api.powerbi.com/v1.0/myorg` and
   `Authorization: Bearer ${POWERBI_TOKEN}` header placeholders only.
2. **No secrets or tenant identifiers in source.** Client IDs, tenant IDs, and tokens belong only in the user's local
   `utcp` `oauth.toml` and protected credential store.
3. **Preserve read-only DAX semantics.** `execute_dax_query` and `execute_my_dax_query` are synchronous read-only
   `POST` endpoints (`POST_READS`): keep them enabled under `--read-only` and do not mark them `(untested)`.
4. **Keep `(untested)` markers and `DELETE` warnings honest.** Write mutations not listed in `TESTED_WRITES` must start
   their description with `(untested) ` and carry the `untested` tag. `DELETE` tools must end with
   `" Delete only what the user asked for or what you created."`.
5. **Lockstep updates:** run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, and
   `cargo test --locked`, and keep `README.md`, `docs/operating.md`, `docs/powerbi-manuals-spec.md`,
   `.github/workflows/powerbi-manuals.yml`, and the root `README.md` synchronized when changing tools or flags.
