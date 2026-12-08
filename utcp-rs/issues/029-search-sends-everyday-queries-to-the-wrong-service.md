# Issue 029: Search Sends Everyday Queries to the Wrong Service Once Many Services Are Registered

- **Upstream Crate:** none (utcp-rs's own ranking, `crates/utcp-core/src/index.rs`)
- **Local Status:** Fixed in `utcp-rs` 0.4.2, with wording fixes in ms-graph-manuals 0.1.2, google-manuals 0.1.2 and
  github-manuals 0.1.7
- **Upstream Issue / PR:** Not applicable

## Problem

With 43 manuals registered on one machine (Azure DevOps, GitHub, Microsoft 365, Google Workspace, Azure, Power BI;
2,366 tools), 0.4.1 put the wrong service's tool first for everyday queries (2026-12-08):

| Query | 0.4.1 first result |
| --- | --- |
| read my email | `msgraph_onenote.get_my_page_content` |
| list my repos | `msgraph_onenote.list_my_pages` |
| my calendar today | `msgraph_calendar.create_calendar` |
| who am i | `azdo_work.get_engaged_users` |
| find emails from someone | `github_users.list_emails_for_authenticated_user` |
| find a file in onedrive | `github_repos.delete_file` |

Causes:

1. **Plurals.** `emails` never matched `email`, and `file` never matched `files` in a first sentence; only a query
   word that started a longer tool word counted, at 2 points.
2. **Naming a service counted for little.** A product named only in a manual's hint (`Outlook`, `OneDrive`) scored
   3 points, so "gmail list messages" ranked Outlook's `list_messages` first.
3. **Words written with capitals.** "OneDrive" split into `one` and `drive`, so the query `onedrive` (one word, as
   people type it) matched nothing.
4. **The words people use counted least.** The plain sentence that `operating.md` tells manual writers to add ("who
   am I, the current user, me") scored 1 point per word, below a single word of another tool's first sentence.
5. **Wording.** Rare words in tool names won any query that had them: OneNote's `list_my_*` names made "my" decide
   "read my email". Outlook's mail tools never said "email" in their first sentence or hint.

## Local Fix in `utcp-rs`

`crates/utcp-core/src/index.rs` (index format `UTCPIDX8`):

- `near_form` / `near_words`: a query word and a catalog word that differ only at the end, by one character (two when
  the shorter has 5 or more), match a little below the word itself (8 in the name, 5 in the first sentence, 2.5 in
  tags or hint), both ways, weighing as the word they matched. `repo` and `report` stay apart.
- `text_words`: descriptions, tags and hints keep a word with inner capitals whole as well (`onedrive`).
- `SearchWords::service` and the service step in `rank`: a manual's service words are the first word of its name and
  the capitalised words of its hint. A query word that some manual has as a service word, and that at least half the
  tools having the word belong to, names a service; each tool's score is multiplied by 0.5 plus 0.5 times the share
  of the named services it mentions, against the best tool.
- `SearchWords::rest` and `phrase_bonus`: a run of 2+ query words in the query's order after the first sentence adds
  2 points per weight; computed only for tools that could still reach the requested results.
- Sorted fields are scanned only up to where the word would sort (`has_sorted`, `scan_sorted`), which pays for most
  of the extra work.

Wording in the generators (released with this fix): ms-graph-manuals adds a sentence in the words people use to 14
tools (`PEOPLE_WORDS`), renames OneNote's 14 `*_my_*` tools (`list_my_pages` is `list_pages`), and names the products
in two hints; google-manuals adds first sentences for `create_file`, `search_files` and `search_threads`; github-manuals
says "my repos".

## Measurement

Independent queries written by models that never saw a tool name (method in `utcp-rs-spec.md`, "Prior Art: Searching
Many Services at Once"). First / top 3 / top 5, 0.4.1 to 0.4.2: new-family held-out set 62.4 / 85.5 / 87.2% to
76.1 / 93.2 / 94.9%; the Azure DevOps and GitHub sets within a point or two either way. Search through the daemon
5.8 to 6.8 ms per query (same build flags, 2,366 tools).

## Tests

`crates/utcp-core/src/index.rs`: `near_forms_match_both_ways_below_the_word_itself`,
`a_product_written_with_capitals_is_found_as_one_word`, `naming_a_service_ranks_its_tools_first`,
`a_word_many_services_share_names_none_of_them`, `words_people_use_count_in_their_order`,
`sorted_fields_stop_early_and_miss_nothing`; `search_matches_whole_words_not_substrings` still holds.
