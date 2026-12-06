# Issue 027: `$defs` Are Dropped From Tool Schemas, Leaving `$ref`s That Point Nowhere

- **Upstream Crate:** `rs-utcp` `v0.3.2`
- **Upstream Files:** `src/tools/mod.rs` (`ToolInputOutputSchema`), `src/transports/mcp/mod.rs`
  (`register_tool_provider`)
- **Local Status:** Fixed in `utcp-rs/crates/utcp-core/src/tools/mod.rs` (`inline_local_refs`, `Tool`'s
  `inputs`/`outputs`), `.../transports/mcp/mod.rs` (`parse_tool`) and `.../catalog.rs` (`normalize_utcp_manual_json`)
  (`utcp-rs` 0.4.0)
- **Upstream Issue / PR:** Not filed yet

## Problem

`ToolInputOutputSchema` keeps a fixed set of keywords (`type`, `properties`, `required`, `description`, `title`,
`items`, `enum`, `minimum`, `maximum`, `format`). A top-level `$defs` (or draft-07 `definitions`) is not one of them, so
deserializing a tool's schema into it drops the definitions while the `$ref`s inside `properties` survive as plain JSON.
The saved manual then has references that point nowhere.

MCP servers built with Pydantic and similar libraries put every nested object in `$defs`. Found live on 2026-12-06 with
Google Workspace's MCP servers: 19 of 84 tools use `$defs`/`$ref`, 176 `$ref`s in all (most beside their own
`description`, some with `readOnly` or `deprecated`). Gmail's `create_filter` takes `criteria` and `action`, and
`utcp schema google_gmail.create_filter` showed each only as `{"$ref": "#/$defs/FilterCriteria", "description": ...}`:
an agent could not see `from`, `subject`, `addLabelIds` and the other fields it has to send, and `--path criteria`
found no fields.

A native `.utcp.json` manual with `$defs` kept them (registering stores `inputs` as raw JSON), but `utcp schema`'s
outline, `--path` and argument checks only follow `properties`, `items` and `oneOf`/`anyOf`/`allOf`, not `$ref`.

## Local Fix in `utcp-rs`

1. **`tools::inline_local_refs`** replaces each local `$ref` (`#/$defs/Name`, `#/definitions/Name`, any `#/` JSON
   pointer into the schema) with what it points to and drops the top-level `$defs` / `definitions`, as the OpenAPI
   converter already does for input schemas. JSON Schema 2020-12 lets a `$ref` have sibling keywords, so the
   `$ref`'s own `description`, `readOnly`, ... win over the target's. A reference met again inside its own expansion
   becomes the OpenAPI converter's "Recursive: the same schema as `Name` above, not expanded again." note; remote and
   unresolvable references are left as they are. Schemas without a `$ref` are returned untouched (no copy).
2. **MCP `tools/list`** (`parse_tool`, used by `import-mcp`, `refresh` and the daemon) inlines `inputSchema` and
   `outputSchema` before they become `ToolInputOutputSchema`.
3. **`Tool` deserialization** inlines `inputs` and `outputs` (`deserialize_with`), so tools read by the HTTP, text,
   CLI, WebSocket and other transports keep their nested objects too.
4. **Registering a native manual** (`normalize_utcp_manual_json`) inlines `inputs` and `outputs`.

The `x-mcp-header` check runs on the raw `inputSchema` before inlining, so a header mark inside `$defs` still makes the
tool invalid, as the MCP 2026-07-28 rules require.

## Tests

- `crates/utcp-core/src/tools/mod.rs`: `local_refs_are_inlined_with_their_siblings_winning` (`$defs`, `definitions`,
  nested references, `items`), `a_recursive_ref_stops_and_other_refs_stay` (recursion, remote and missing references,
  a field named `definitions`), `a_manual_tool_with_defs_keeps_its_nested_fields`.
- `crates/utcp-core/src/transports/mcp/mod.rs`: `parse_tool_inlines_defs_of_an_mcp_input_schema` (Google's
  `create_filter` shape).
- `crates/utcp-core/src/catalog.rs`: `converts_manual_inlining_local_refs`.

## Re-import After Upgrading

Manuals saved before this fix have the dangling `$ref`s. `utcp refresh <name>` (MCP imports and OpenAPI sources)
or registering the manual again saves them inlined. Tool names and calls do not change; the manual's `sha256` changes
for tools that used `$defs`.
