# Issue 028: MCP Answers Print Their Data Twice (`content` Repeats `structuredContent`)

- **Upstream Crate:** `rs-utcp` `v0.3.2`
- **Upstream Files:** `src/transports/mcp/mod.rs` (`call_tool`)
- **Local Status:** Fixed in `utcp-rs/crates/utcp-core/src/transports/mcp/mod.rs` (`finish_call`, `structured_only`)
  (`utcp-rs` 0.4.0)
- **Upstream Issue / PR:** Not filed yet

## Problem

Since MCP 2025-06-18 a tool may answer with `structuredContent` (JSON that its `outputSchema` describes). The spec
asks such servers to also send the same JSON as text in a `content` block, for clients that predate it. utcp printed
the whole result, so the data came twice: once as an object and once as an escaped JSON string. Found 2026-12-07 with
Google's Workspace servers, which answer every call this way: `google_tasks.list_task_lists` printed 1,844 bytes for
703 bytes of data (about 2.6 times the tokens).

It also broke answer shaping. `--fields` and `--where` look for the answer's list, and the only top-level list was
`content`: `--fields conversations.conversationType` on `google_chat.search_conversations` matched nothing ("keys
here: text, type"), and reaching the data needed a `structuredContent.` prefix the docs never mentioned. The tool's
`outputs` (from `outputSchema`) describe `structuredContent`, not the envelope, so `utcp schema`'s answer notes
pointed at fields the printed answer didn't have at that level.

## Local Fix in `utcp-rs`

`finish_call` (every `tools/call` result, both protocol eras, after the `isError` check) returns the
`structuredContent` value alone when the rest of the result only repeats it:

- the result has no keys besides `content` and `structuredContent` (after utcp removes `resultType: "complete"` and
  its own `_meta` entries), and
- `content` is missing, empty, or exactly one `{"type": "text", "text": ...}` block whose text parses as JSON equal to
  `structuredContent` (formatting and key order don't matter).

Anything else is printed whole as before: other or additional text, images and audio (utcp saves them to the media
folder), annotations on the block, `_meta` a server added, results without `structuredContent`.

## Tests

- `crates/utcp-core/src/transports/mcp/mod.rs`: `a_result_that_only_repeats_its_structured_content_prints_it_once`
  (Google's shape through `finish_call`, pretty-printed and reordered text, missing and empty `content`, and seven
  results that stay whole).
- Live (2026-12-07): `google_tasks.list_task_lists` 1,844 -> 703 bytes, and `--fields taskLists.title` keeps the
  seven lists' titles.

## After Upgrading

Answers of servers that send `structuredContent` change shape: the data is printed at the top level, without the
`content` / `structuredContent` envelope. Scripts that read `.structuredContent.x` should read `.x`.
