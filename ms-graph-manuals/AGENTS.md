# Agent Instructions (`ms-graph-manuals`)

Paths below are relative to this `ms-graph-manuals/` folder unless they start with `.github/` (repository root).

## What this project is

A standalone Rust generator that turns Microsoft's pinned OpenAPI v1.0 description (`microsoftgraph/msgraph-metadata`,
`openapi/v1.0/openapi.yaml`) plus reviewed REST overlays into twelve [utcp](../utcp-rs/) HTTP manuals (`msgraph_*`),
`scopes.md`, and `report.json`.

- `src/config.rs`: the twelve manuals, the reviewed operation catalog across Microsoft 365 workloads, binary/ETag/HTML
  overlays, and excluded surface groups.
- `src/openapi.rs`: fast single-pass YAML path and `$ref`-closure slicer so the ~45 MB OpenAPI file generates in under
  a second without loading thousands of unused Intune/Defender definitions.
- `src/generate.rs`: OpenAPI parameter, request-body, and response-outline shaping into UTCP manuals (no network).
- `src/source.rs`: pinned source (`pins.json`, embedded at compile time), SHA-256 verification, cache, and `pins`.
- `src/cli.rs`, `src/utcp.rs`, `src/search_test.rs`, `src/tests.rs`: CLI commands, `utcp` staging, `search-test`, and
  offline test suite.

## Rules

1. **Never vendor Microsoft's OpenAPI YAML or commit generated manuals.** `openapi.yaml` is downloaded on demand and
   checked against `pins.json`. Small hand-authored YAML fixtures in `tests/fixtures/` are fine.
2. **Never commit secrets or tenant identifiers.** Manuals emit `${MSGRAPH_TOKEN}` placeholders only; client IDs,
   tenant IDs, and tokens stay in the user's local `utcp` configuration (`oauth.toml` / keyring).
3. **Keep write safety intact.** File uploads without overwrite (`upload_new_item`) use
   `@microsoft.graph.conflictBehavior=fail`; in-place replacements (`replace_item_content`) and Planner mutations
   require `If-Match` so stale writes fail server-side with `412 Precondition Failed`. Writes not yet exercised against
   disposable live fixtures start with `(untested)` and carry the `untested` tag; `DELETE` tools include `DELETE_NOTE`.
4. **Tool names are stable interfaces.** Rename tools only intentionally and update `tests/search-checks.txt` and docs
   together.
5. **HTTP behaves like utcp's.** `src/http.rs` uses `ureq` with `platform-verifier` (system CA store) and the rustls
   crypto provider set explicitly (aws-lc-rs, post-quantum key exchange preferred), like the other generators and
   utcp; keep them in step.

## Testing & Lockstep Updates

- Run `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --locked` (set
  `UTCP_BIN` and `REQUIRE_UTCP=1` to run the `utcp` staging and `--dry-run` checks).
- After changing `src/config.rs` or `src/generate.rs`, run `ms-graph-manuals generate --stage` and
  `ms-graph-manuals search-test --staged`.
- Keep `README.md`, `docs/operating.md`, `docs/ms-graph-manuals-spec.md`, `.github/workflows/ms-graph-manuals.yml`, and
  the root `README.md` synchronized in the same commit. Bump `version` in `Cargo.toml` before any new release.
