# Independent search cases

Searches written by models that never saw a tool name, for judging changes to utcp's search ranking. Unlike
`../search-checks.txt` (written by us, partly against the ranking of the time), these were not tuned to any ranker.
They cover both families, Azure DevOps and GitHub, so run them with both registered.

| File | What |
| :--- | :--- |
| `dev.txt` | 147 cases from Claude Sonnet 5.5, GPT-6 Luna, Gemini 4 Neon and Gemini 4 Hydrogen: tune on these |
| `test.txt` | 109 cases from Claude Opus 5.5, GPT-6.1 Sol and Gemini 4 Argon: held out, look at a final candidate only |
| `viper.txt` | 187 cases from Viper's five-seat swarm (another harness): held out, as `test.txt` |
| `no-answer.txt` | 67 queries no tool answers, for the note on words no tool has |
| `tasks.jsonl` | The writers' tasks and queries; a case's `# <writer>:<task>:<query>` id points into it |

How they were made (2026-12-01):

- **Writers** got a plain description of Azure DevOps and GitHub and wrote tasks an engineer would hand an agent,
  with the search queries the agent would type before knowing any operation's name. The Copilot CLI writers ran with
  `--available-tools none`, no custom instructions and no skills, in an empty folder; Viper's seats ran independently
  without lookups.
- **Labels** list every tool that answers the query. They came from models that could read only a catalog file (each
  tool's name and first sentence), not search or rank: GPT-6 Luna and Gemini 4 Hydrogen (union of both) for
  `dev.txt` and `test.txt`, GPT-6 Luna for `viper.txt`.
- The tools are those of azdo-manuals 7.1.6 and github-manuals 0.1.5. When tools are renamed or replaced, relabel the
  affected cases from `tasks.jsonl` rather than editing them toward what search returns.

Run (the format is that of `search-checks.txt`):

```sh
azdo-manuals search-test --cases tests/search-eval/dev.txt --top 5
```

utcp 0.2.8 found the right tool first / in the top 3 / in the top 5 for: dev 55.8 / 74.1 / 78.2%, test 60.6 / 81.7 /
86.2%, viper 49.7 / 71.7 / 74.9%. With rare-word weighting and argument names (utcp 0.2.9): dev 62.6 / 82.3 / 85.0%,
test 68.8 / 83.5 / 89.9%, viper 59.9 / 78.1 / 85.0%. The two held-out sets were looked at twice during that work.
