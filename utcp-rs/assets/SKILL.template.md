---
name: utcp-tools
description: >-
  Call tools from utcp manuals ({{REGISTERED_MANUALS_HINT}}). These tools are not in your own tool list or MCP
  servers; run them with the `{{BIN_NAME}}` CLI (`search`, `schema`, `call <manual.tool>`). Use this skill whenever
  a request names one of these manuals or needs one of these services, instead of `--help` probing or scratch files.
---

<!-- Written by utcp from its built-in template and your registered manuals; edits here are overwritten.
Change manuals and hints with `{{BIN_NAME}} register`, `promote`, `disable`, `enable` or `set-hint`, which update
this file. -->

# Calling Tools with `{{BIN_NAME}}`

Find a tool, read its inputs, call it: `search` -> `schema` -> `call`. `{{BIN_NAME}} <command> --help` explains
every option.

## 1. Find a Tool

```sh
{{BIN_NAME}} search "<what you need>" ["<what else>" ...]
{{BIN_NAME}} list [<manual>]
{{BIN_NAME}} schema <manual.tool>
```

`search` prints the best matches for each query, one line each, with the arguments a call needs in parentheses:
when you know their values, call it directly. When a task needs several tools, search for all of them at once,
each query in its own quotes. `list` prints the manuals, or one manual's tools; `schema` one tool's inputs and its
answer's fields (`outputs`).

Staged manuals are being tested, not active: use them (`--staged`) only when the user asks you to test one.

## 2. Call It

{{CALL_EXAMPLES}}

- **`--fields id,name,commit.message`** keeps only those keys; use it on lists, from the first call (`schema`
  shows the answer's fields). Paths go through lists.
- **`--where 'path=a|b'`** keeps the list items that match: `~=` contains, `>` and `<` compare numbers and dates
  (more in `call --help`).
- **Notes** (`note: ...` on stderr) explain what utcp did, such as why an answer is empty or which keys it doesn't
  have. When nothing matched, the note lists the values the field has: fix the value rather than conclude there
  are none. An answer with a note is still a success, so don't call again.
- **Pages:** a long list prints `{"result": ..., "next_page": {...}}`. For more, call again with your arguments
  plus those in `next_page`. Fetch more only when you need them, and say so when you stop early.
- **Files:** a file answer is `{"type": "file", "path": ...}` (`--out <path>` picks the place). To upload, pass
  `{"file": "<path>"}` where the schema takes the body.
- **Approvals:** some servers ask before acting; the user's settings decide who answers, often a dialog the user
  sees. Exit status 3 with `{"approval_required": ...}` means you answer: ask the user if unsure, then run the same
  call with `--approve <choice>`. After `Not approved: ...`, don't retry or work around it.

## 3. Several Calls at Once

`batch` runs them together. Each item has `tool` and `args`, and optionally `id`, `fields`, `where` and `out`; the
answer lists `{id, ok, result}` (`error` if failed), and the exit status is 2 when any item failed:

{{BATCH_EXAMPLE}}

## 4. When a Call Fails

- **"Nothing was sent":** the arguments don't fit the tool. Fix them from `schema`. A secret that isn't set is
  for the user to set.
- **"Not signed in":** ask the user to run the `auth login` command the error names.
- **The API said no:** the error has its status and answer. When rate-limited, wait as long as it says.
  `{{BIN_NAME}} log recent --failed` lists recent failures.
- **A size limit** (`max_upload_mb`, `max_download_mb`): tell the user; don't change it unless asked.
- **Adding manuals, hints or secrets, or a stuck daemon or MCP server:** use the utcp-admin skill.
