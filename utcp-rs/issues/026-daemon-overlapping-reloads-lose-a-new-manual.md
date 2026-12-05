# Issue 026: Overlapping Daemon Reloads Can Lose a Just-Registered Manual

- **Upstream Crate:** none (the daemon is `utcp-rs`'s own code)
- **Files:** `crates/utcp-core/src/ipc.rs` (`DaemonServerState::reload`, `notify_daemon_reload`)
- **Local Status:** Fixed in `utcp-rs` 0.4.0
- **Upstream Issue / PR:** Not applicable

## Problem

Right after `utcp register` returned, a `utcp list <name>` or `utcp call` served by the daemon could still miss the new
manual. With 0.2.9, a stress run (parallel register + `list` cycles against one daemon, 2026-12-05) missed it in 5 of
680 `list` calls. The 0.3.0 OAuth integration test hit the same lag and was changed to read with
`--direct` (commit `21b9d24`).

## Root Cause

Two things start a daemon reload: the `notify` file watcher on the config folder, and the CLI's own `Reload` request
sent after `register` has written everything. `reload()` reads the config and manuals off the async threads, then
swaps the result into the catalog. Nothing kept two reloads apart, so a reload the watcher started while `register` was
still writing could finish after the CLI's reload and replace the complete catalog with its older, incomplete one.

`notify_daemon_reload` also ignored the daemon's answer, so a reload that failed (a broken manual, an unreachable
socket) left the daemon on the previous manuals without a word.

## Local Fix in `utcp-rs`

1. **One reload at a time:** `DaemonServerState` has a `reload_lock` (`tokio::sync::Mutex`), held for the whole of
   `reload()`. A reload that starts after the last write has finished is now always the last to swap its catalog in.
2. **The CLI reports a failed reload:** `notify_daemon_reload` prints a line on stderr when the daemon answers with an
   error or the request could not be sent, naming `utcp daemon restart` as the way out. No running daemon is still
   fine and silent (the next start loads the files).

With the lock, the same stress run missed 0 of 680.

## Tests

- `crates/utcp-cli/tests/integration_dual_mode.rs`: `a_registered_manual_is_in_the_daemon_at_once` (three threads,
  eight register + `list` cycles each, against one daemon; every `list` must show the new manual).
- `tests/load/hammer.py` (on demand) passes unchanged.
