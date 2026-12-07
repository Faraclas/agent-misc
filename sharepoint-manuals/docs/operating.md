# Operating `sharepoint-manuals`

How to generate the `sharepoint` manual for your SharePoint Online tenant, configure `SHAREPOINT_TOKEN` OAuth 2.0
authentication in `utcp`, and author modern pages or run KQL searches safely.

## 1. Generating and Staging the Manual

Generate the manual for your SharePoint Online hostname (writes to `~/.local/share/sharepoint-manuals/<host>` on Linux
or `%LOCALAPPDATA%\sharepoint-manuals\manuals\<host>` on Windows):

```sh
# All 24 tools (16 reads + 8 writes):
sharepoint-manuals generate --host contoso.sharepoint.com --stage

# Or 16 read-only tools only:
sharepoint-manuals generate --host contoso.sharepoint.com --read-only --stage
```

Check `utcp` search ranking before promoting:

```sh
sharepoint-manuals search-test --staged
utcp diff sharepoint
utcp promote sharepoint
```

## 2. Authentication (`SHAREPOINT_TOKEN`)

SharePoint Online REST (`/_api/`) requires an audience-specific Entra ID access token for `https://<host>` rather than
a Microsoft Graph token (`https://graph.microsoft.com`). With `utcp` 0.3.0 or newer, add `SHAREPOINT_TOKEN` to
`~/.config/utcp/oauth.toml` (Windows: `%APPDATA%\utcp\config\oauth.toml`):

```toml
[profiles.SHAREPOINT_TOKEN]
issuer = "https://login.microsoftonline.com/<your-tenant-id>/v2.0"
client_id = "<your-approved-public-client-id>"
scopes = ["https://contoso.sharepoint.com/.default", "offline_access"]
```

Underlying delegated permissions on **Office 365 SharePoint Online** (`00000003-0000-0ff1-ce00-000000000000`):

- Read tools: `AllSites.Read`
- Page authoring, comments, and user resolution: `AllSites.Write` / `AllSites.Manage`
- Permission inspection and Recycle Bin restore: `AllSites.Manage` / `AllSites.FullControl`

Sign in once and verify:

```sh
utcp auth login SHAREPOINT_TOKEN
utcp doctor
```

## 3. Calling `sharepoint` Safely

### Site-Scoped Path Convention (`collection` and `site`)

Pass `collection` and `site` as the relative SharePoint site path without a leading or trailing slash, such as
`"sites/Engineering"` or `"teams/Platform"`:

```sh
utcp call sharepoint.get_web '{"collection": "sites", "site": "Engineering"}'
utcp call sharepoint.list_site_pages '{"collection": "sites", "site": "Engineering", "$top": 20}'
```

### SharePoint KQL Search (`search_site_and_tenant`)

SharePoint's Search REST API expects string parameters such as `querytext`, `selectproperties`, `refiners`,
`refinementfilters`, and `sortlist` wrapped in single quotes:

```sh
utcp call sharepoint.search_site_and_tenant --args-stdin <<'EOF'
{
  "querytext": "'architecture path:https://contoso.sharepoint.com/sites/Engineering'",
  "rowlimit": 10,
  "selectproperties": "'Title,Path,Author,LastModifiedTime'",
  "refiners": "'FileType,Author'"
}
EOF
```

### Modern Page Authoring Workflow

1. **Create or inspect:** call `sharepoint.create_site_page` (returns numeric `Id`) or `sharepoint.get_site_page` to
   read existing `CanvasContent1` HTML/webpart JSON.
2. **Check out (existing published pages):** call `sharepoint.checkout_site_page` with `collection`, `site`, and
   `page_id`.
3. **Save draft:** call `sharepoint.save_site_page_draft` with `Title` and updated `CanvasContent1`.
4. **Publish:** call `sharepoint.publish_site_page` when ready for site readers to see the draft.

For document uploads/downloads, DriveItems, and standard Microsoft Lists CRUD, prefer `msgraph_files` and
`msgraph_sites` from [`ms-graph-manuals`](../ms-graph-manuals/README.md).
