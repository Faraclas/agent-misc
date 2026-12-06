# sharepoint-manuals

Generates the `sharepoint` [utcp](../utcp-rs/) HTTP manual for SharePoint Online REST APIs (`/_api/`), covering modern
`.aspx` page authoring (`CanvasContent1` webparts, checkout, draft save, publish, comments), full KQL search with
refiners, site groups and role assignments, navigation, and Recycle Bin restore without MCP servers.

- **Complement to `ms-graph-manuals`:** Microsoft Graph v1.0 (`msgraph_sites`, `msgraph_files`) handles standard site,
  list, and document library CRUD, while SharePoint's native `/_api/` surface exposes modern page canvas authoring,
  full KQL search refiners, SharePoint permission groups, and Recycle Bin item restore.
- **Tenant-scoped endpoints:** `generate --host <hostname>` binds tool URLs to one validated DNS hostname (for example
  `contoso.sharepoint.com`) and writes `sharepoint.utcp.json`, `scopes.md`, and `report.json` under a per-host folder.
- **Requirements:** one static Rust binary, no runtime or network access during generation; `utcp` 0.2.8+ (`0.3.0+`
  recommended for built-in `utcp auth` OAuth 2.0 sign-in and silent token renewal).
- **Docs:** this README, the [operating guide](./docs/operating.md), and the
  [specification](./docs/sharepoint-manuals-spec.md).

## Installation

- **Linux (x86_64):** release archive `sharepoint-manuals-x86_64-unknown-linux-musl.tar.gz` (tags
  `sharepoint-manuals-v*`). Copy `sharepoint-manuals` to `~/.local/bin/`.
- **Windows:** release archive `sharepoint-manuals-x86_64-pc-windows-msvc.zip` containing `sharepoint-manuals.exe`.
- **From source:**

  ```sh
  cd sharepoint-manuals
  cargo build --release --locked
  cargo test --locked
  install -Dm755 target/release/sharepoint-manuals ~/.local/bin/sharepoint-manuals
  ```

## Tools (`sharepoint` manual, 24 tools)

| Category | Tools | Purpose |
| --- | --- | --- |
| Site & Web (4 reads) | `get_web`, `get_site_collection`, `get_current_user`, `list_subwebs` | Read SharePoint web, site collection, current user, and subsite metadata |
| Modern Site Pages & WebParts (3 reads, 6 writes) | `list_site_pages`, `get_site_page`, `create_site_page`, `checkout_site_page`, `save_site_page_draft`, `publish_site_page`, `delete_site_page`, `list_page_comments`, `post_page_comment` | Inspect and author modern `.aspx` pages (`CanvasContent1` HTML/webparts) and page comments |
| Native SharePoint Search (2 reads) | `search_site_and_tenant`, `search_suggestions` | Run KQL queries with managed properties, refiners, sorting, and query/people suggestions |
| Groups, Permissions & Users (4 reads, 1 write) | `list_site_groups`, `list_site_group_users`, `list_role_definitions`, `list_role_assignments`, `ensure_site_user` | Inspect SharePoint groups, members, permission levels, ACL bindings, and resolve Entra users |
| Recycle Bin & Navigation (3 reads, 1 write) | `list_recycle_bin`, `restore_recycle_bin_item`, `list_quick_launch_nav`, `list_top_navigation` | Inspect/restore deleted items in the first-stage Recycle Bin and read Quick Launch / top navigation |

## Usage

```sh
# Full manual (16 read tools + 8 write tools):
sharepoint-manuals generate --host contoso.sharepoint.com --stage

# Read-only manual (16 read tools, no write tools):
sharepoint-manuals generate --host contoso.sharepoint.com --read-only --stage
```

Then configure `SHAREPOINT_TOKEN` in `~/.config/utcp/oauth.toml` with scope
`https://contoso.sharepoint.com/.default`, run `utcp auth login SHAREPOINT_TOKEN`, verify with
`sharepoint-manuals search-test --staged`, and activate with `utcp promote sharepoint`.
