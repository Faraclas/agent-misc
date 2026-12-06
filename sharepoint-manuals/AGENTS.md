# Agent Instructions (`sharepoint-manuals`)

Paths below are relative to this `sharepoint-manuals/` folder unless they start with `.github/` (repository root).

## What this project is

A standalone Rust generator that emits the `sharepoint` [utcp](../utcp-rs/) HTTP manual (`sharepoint.utcp.json`),
`scopes.md`, and `report.json` for SharePoint Online's `/_api/` REST contract (`https://<host>/.../_api/`):

- Covers 24 curated tools (16 read-only `GET` tools and 8 write `POST`/`DELETE` tools) across site/web metadata, modern
  `.aspx` page and `CanvasContent1` webpart authoring, page comments, SharePoint Search KQL with refiners, site groups
  and role assignments, Recycle Bin restore, and site navigation.
- Supports `--read-only` to omit all write tools when staging manuals for read-only agent sessions.

## Rules

1. **Clean DNS hostnames and fixed HTTPS templates only.** Validate `--host` strictly as a DNS hostname (no scheme,
   port, `/`, `:`, `@`, or whitespace) and authenticate exclusively via `Authorization: Bearer ${SHAREPOINT_TOKEN}`.
2. **No secrets or real corporate identifiers in source.** Never commit real corporate hostnames, tenant IDs, client
   IDs, or tokens; use `contoso.sharepoint.com` in examples and tests. Credentials belong only in the user's local
   `utcp` `oauth.toml` and protected store.
3. **Keep `(untested)` markers and delete safety notes honest.** Write tools not listed in `TESTED_WRITES` in
   `src/generate.rs` must keep `(untested) ` at the start of `description` and `"untested"` in `tags`. Only add a write
   tool to `TESTED_WRITES` after live verification against a sandbox SharePoint site. Every `DELETE` tool must retain
   `"If-Match": "*"` and the delete safety note in its description.
4. **Lockstep updates:** run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, and
   `cargo test --locked`, keep non-table, non-code-block Markdown lines `<= 120` characters, and keep `README.md`,
   `docs/operating.md`, `docs/sharepoint-manuals-spec.md`, `.github/workflows/sharepoint-manuals.yml`, and the root
   `README.md` synchronized when changing tools or flags.
