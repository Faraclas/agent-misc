# Agent Instructions (`google-manuals`)

Paths below are relative to this `google-manuals/` folder unless they start with `.github/` (repository root).

## What this project is

A generator, written in Rust, that turns Google Workspace's MCP servers into utcp manuals, plus a report and the
sign-in and approval snippets. A standalone crate with its own `Cargo.toml` and `Cargo.lock`, not part of the
`utcp-rs` workspace. It reads the servers through `utcp import-mcp` (utcp 0.4.0 or newer) and post-processes them.

- `src/config.rs`: the servers, hints, sign-in scopes, `TESTED`, `NOTES` and `SUMMARIES`. `src/generate.rs`: one
  import to one manual, the report and the snippets (no network). `src/tools.rs`: `google-tools.json`, the reviewed
  tool list (embedded). `src/check.rs`: the comparison with Google's live servers. `src/utcp.rs`: running utcp.
  `src/search_test.rs`: `search-test` (shared with github-manuals), cases in `tests/search-checks.txt`.
- `src/cli.rs`: commands. `src/tests.rs`: the offline tests, with `tests/fixtures/import/` (real `import-mcp`
  output, trimmed, texts replaced by hand-written ones) and `tests/fixtures/expected/`.
- `docs/operating.md` (for users: sign-in, approvals, using the tools, troubleshooting) and
  `docs/google-manuals-spec.md` (how it works inside, decisions).

## Rules

1. **Never commit Google's content.** Fixtures are trimmed and their texts hand-written; generated manuals are
   build output. `google-tools.json` holds only tool names, read/write flags and scope names.
2. **Coverage: every tool Google lists.** A tool Google adds is generated as `(untested)`, never left out silently.
   Leaving a tool out needs a rule with a true reason, reviewed with the user, and a README line.
3. **Tested means it worked live.** A tool moves into `config::TESTED` only after a call succeeded against a real
   account, on items the test created, with the user's OK for every write in their account. Never test on items
   the run didn't create; delete only what the run created.
4. **Changing what is generated** (`src/config.rs`, `src/generate.rs`): run the offline tests, rewrite the expected
   files with `UPDATE_EXPECTED=1 cargo test`, and review that diff. Then `generate --stage` into a throwaway utcp
   setup (or the user's, with their OK), `utcp diff 'google_*'`, `search-test --staged`. A search miss is fixed with
   the words people use (`config::SUMMARIES`) or reported to utcp-rs as a ranking bug, never with odd wording.
5. **Scopes:** every tool must be covered by its product's `scopes` (read tools also by `read_scopes`), checked by a
   test against `google-tools.json` and by `check` against Google. Ask for the smallest set; a broader scope needs a
   reason in the spec.
6. **HTTP behaves like utcp's** (`check`'s requests): `ureq` with `platform-verifier` and the rustls crypto provider
   set explicitly (aws-lc-rs, post-quantum key exchange preferred), like github-manuals, azdo-manuals and utcp.
7. **utcp limits are not worked around here.** When utcp can't do what a server needs, the fix is a utcp-rs change.
8. **MCP first; targeted REST only for MCP gaps.** Google's Workspace AI Tools Addendum requires agents to use
   the MCP servers (from 2027-02-01); do not add a general REST fallback. A targeted REST tool is allowed only
   when Google's MCP server cannot perform the operation (such as streaming large binary Drive uploads that
   cannot fit in inline base64 MCP calls), and the reason must be documented in the spec.
9. **Personal data:** live checks print counts and keys, never mail, file or calendar contents.

## Testing

- Offline (CI, `.github/workflows/google-manuals.yml`): `cargo fmt --check`,
  `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked`. Set `UTCP_BIN` to a utcp 0.4.0+
  binary to include the load test; CI uses the latest utcp-rs release and requires it once that is 0.4.0 or newer.
- `google-manuals check` needs the network, not a sign-in; run it before a release and when Google announces changes.
- On a machine without the source tree, copy the compiled test binary with `tests/fixtures/` and set
  `GOOGLE_MANUALS_TEST_FIXTURES` to that copy.

## Lockstep docs

Keep `README.md` (installation, manuals, sign-in, rules), `docs/operating.md`, `docs/google-manuals-spec.md`, this
file, and the repository root `README.md` index entry in step with the code in the same commit. Update the expected
files whenever the output changes. Keep `.github/workflows/google-manuals.yml` aligned with the files the release
archives ship (the binary, `README.md`, `docs/operating.md`, `NOTICE`, `LICENSE`).

## Versioning and releases

- `version` in `Cargo.toml` is the version of a google-manuals release and the only place it is set (the expected
  files contain it: rewrite them when it changes).
- Any change to what a release ships needs a new version; a change to tool names would need a minor version (tool
  names are Google's, so that only happens when Google renames them).
- **Releasing:** set the new `version`, build so `Cargo.lock` follows, commit and push to `main`. Then run the
  workflow on `main` with `release` ticked (`gh workflow run google-manuals.yml --ref main -f release=true`). CI
  creates the tag `google-manuals-vX.Y.Z` and the GitHub Release with Linux and Windows archives; never tag by hand.
  Gentoo packaging lives in `adaptive-overlay`.
