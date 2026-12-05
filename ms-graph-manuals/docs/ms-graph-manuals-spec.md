# `ms-graph-manuals` Specification

How `ms-graph-manuals` turns Microsoft's Graph v1.0 OpenAPI YAML into twelve compact, high-signal `utcp` manuals.

## 1. Source Pinning and Subset Slicing (`src/source.rs`, `src/openapi.rs`)

- **Pinned upstream:** `microsoftgraph/msgraph-metadata` (`openapi/v1.0/openapi.yaml`), pinned by full 40-char commit
  SHA and SHA-256 in `pins.json` (`include_str!("../pins.json")`).
- **Why subset slicing:** `openapi/v1.0/openapi.yaml` is ~44.9 MB (11,683 paths, 18,094 operations, 5,367 schemas).
  `openapi::index_yaml` scans line indentation in a single byte pass to index top-level `paths:` blocks (2-space
  indent, unquoting YAML single-quoted keys) and `components/{schemas,parameters,responses,requestBodies}:` blocks
  (4-space indent). `openapi::parse_subset` deserializes only the selected canonical paths with `serde_norway` and
  iteratively resolves `#/components/...` `$ref` strings until closure, completing full generation in under a second.

## 2. Schema Normalization and Overlays (`src/config.rs`, `src/generate.rs`)

Microsoft's OpenAPI description is generated for Kiota SDK codegen and requires four normalizations for agent tool use:

1. **OData inheritance & cyclic references:** Entity schemas inherit from `microsoft.graph.entity` / `baseItem` via
   `allOf` and contain recursive navigation properties (`driveItem.children -> driveItem`, `user.manager -> user`).
   `generate.rs` flattens `allOf`, bounds recursion depth (`INPUT_DEPTH = 2`, `OUTPUT_DEPTH = 2`) with an ancestor
   cycle set, strips `@odata.type` from `required`, omits `Read-only.` fields from write request bodies, omits OData
   navigation relationships (except SharePoint `fields`), and leaves untyped dynamic schemas (`microsoft.graph.Json`)
   untyped (`any`) so 2D Excel cell/formula arrays validate cleanly.
2. **Comma-separated OData query options:** `$select`, `$expand`, and `$orderby` are typed `string` rather than
   `array` so agents pass `"$select": "id,name,eTag"` directly; pageable `GET` collections automatically include
   `$skiptoken` for `@odata.nextLink` continuation.
3. **Documented v1.0 overlays:** Routes documented in Microsoft Graph REST v1.0 that `msgraph-metadata` omits or
   narrows—drive colon-path lookup (`root:/{item-path}`), no-overwrite upload
   (`items/{parent-id}:/{filename}:/content?@microsoft.graph.conflictBehavior=fail`), Office-to-PDF conversion
   (`content?format=pdf`), site path lookup (`/sites/{hostname}:/{site-path}`), `/sites/root`, `PATCH` on Excel
   `range(address='{address}')`, `DELETE` on Excel `rows/$/itemAt(index={index})`, `PATCH` on OneNote
   `pages/{id}/content`, WebVTT meeting transcript download (`transcripts/{id}/content?$format=text/vtt`), and raw
   `$value` mail attachment download—are declared as `ToolSource::Overlay` entries referencing the pinned OpenAPI
   entity schemas.
4. **Optimistic concurrency & session headers:** `replace_item_content` and Planner `PATCH`/`DELETE` operations require
   `If-Match` in `header_fields` and `inputs.required`; Excel operations expose optional `workbook-session-id` in
   `header_fields`; Outlook read/calendar operations expose optional `Prefer`; directory searches expose optional
   `ConsistencyLevel`.
