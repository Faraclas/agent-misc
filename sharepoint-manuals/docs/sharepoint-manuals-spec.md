# `sharepoint-manuals` Specification

## 1. Contract Scope (`src/generate.rs`)

- **Manual name:** `sharepoint` (`hint`: `SharePoint pages, webparts, search, groups, recycle bin`, 55 chars `<= 60`).
- **Host binding:** `--host <hostname>` validates a clean DNS hostname (ASCII alphanumeric, `-`, `.`, at least one `.`,
  non-numeric TLD, no scheme, port, `/`, `:`, `@`, or whitespace) and emits per-host outputs under
  `~/.local/share/sharepoint-manuals/<host>` on Linux or `%LOCALAPPDATA%\sharepoint-manuals\manuals\<host>` on Windows.
- **Token placeholder:** `${SHAREPOINT_TOKEN}` in `Authorization: Bearer ${SHAREPOINT_TOKEN}` (OAuth 2.0 scope
  `https://<host>/.default` backed by `AllSites.Read`, `AllSites.Write`, `AllSites.Manage`, `AllSites.FullControl`).
- **OData JSON headers:**
  - `GET`: `"Accept": "application/json;odata=nometadata"`
  - `POST`: `"Accept": "application/json;odata=nometadata"` and `"Content-Type": "application/json;odata=nometadata"`
  - `DELETE`: `"Accept": "application/json;odata=nometadata"`, `"Content-Type": "application/json;odata=nometadata"`,
    and `"If-Match": "*"`
- **Write & delete safety markers:**
  - Write tools (`POST`/`DELETE`) not listed in `TESTED_WRITES` receive `"(untested) "` at the start of `description`
    and `"untested"` in `tags`.
  - `DELETE` tools append `" Delete only what the user asked for or what you created."` to `description`.
  - `--read-only` omits all 8 write tools and emits only the 16 `GET` tools.

## 2. Emitted Tools (24 Total: 16 Reads, 8 Writes)

| # | Tool | Method | Endpoint Template |
| --- | --- | --- | --- |
| 1 | `get_web` | `GET` | `https://<host>/{collection}/{site}/_api/web` |
| 2 | `get_site_collection` | `GET` | `https://<host>/{collection}/{site}/_api/site` |
| 3 | `get_current_user` | `GET` | `https://<host>/{collection}/{site}/_api/web/currentuser` |
| 4 | `list_subwebs` | `GET` | `https://<host>/{collection}/{site}/_api/web/webinfos` |
| 5 | `list_site_pages` | `GET` | `https://<host>/{collection}/{site}/_api/sitepages/pages` |
| 6 | `get_site_page` | `GET` | `https://<host>/{collection}/{site}/_api/sitepages/pages({page_id})` |
| 7 | `create_site_page` | `POST` | `https://<host>/{collection}/{site}/_api/sitepages/pages` |
| 8 | `checkout_site_page` | `POST` | `https://<host>/{collection}/{site}/_api/sitepages/pages({page_id})/checkoutpage` |
| 9 | `save_site_page_draft` | `POST` | `https://<host>/{collection}/{site}/_api/sitepages/pages({page_id})/savepageasdraft` |
| 10 | `publish_site_page` | `POST` | `https://<host>/{collection}/{site}/_api/sitepages/pages({page_id})/publish` |
| 11 | `delete_site_page` | `POST` | `https://<host>/{collection}/{site}/_api/web/lists/getbytitle('Site Pages')/items({page_id})/recycle` |
| 12 | `list_page_comments` | `GET` | `https://<host>/{collection}/{site}/_api/web/lists/getbytitle('Site Pages')/items({page_id})/comments` |
| 13 | `post_page_comment` | `POST` | `https://<host>/{collection}/{site}/_api/web/lists/getbytitle('Site Pages')/items({page_id})/comments` |
| 14 | `search_site_and_tenant` | `GET` | `https://<host>/_api/search/query` |
| 15 | `search_suggestions` | `GET` | `https://<host>/_api/search/suggest` |
| 16 | `list_site_groups` | `GET` | `https://<host>/{collection}/{site}/_api/web/sitegroups` |
| 17 | `list_site_group_users` | `GET` | `https://<host>/{collection}/{site}/_api/web/sitegroups/getbyid({group_id})/users` |
| 18 | `list_role_definitions` | `GET` | `https://<host>/{collection}/{site}/_api/web/roledefinitions` |
| 19 | `list_role_assignments` | `GET` | `https://<host>/{collection}/{site}/_api/web/roleassignments` |
| 20 | `ensure_site_user` | `POST` | `https://<host>/{collection}/{site}/_api/web/ensureuser` |
| 21 | `list_recycle_bin` | `GET` | `https://<host>/{collection}/{site}/_api/web/recyclebin` |
| 22 | `restore_recycle_bin_item` | `POST` | `https://<host>/{collection}/{site}/_api/web/recyclebin('{item_id}')/restore` |
| 23 | `list_quick_launch_nav` | `GET` | `https://<host>/{collection}/{site}/_api/web/navigation/quicklaunch` |
| 24 | `list_top_navigation` | `GET` | `https://<host>/{collection}/{site}/_api/web/navigation/topnavigationbar` |
