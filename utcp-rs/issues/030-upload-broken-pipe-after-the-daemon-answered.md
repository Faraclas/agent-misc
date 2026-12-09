# Issue 030: A Daemon Call Can Fail With "Broken pipe" After Its Upload Was Already Sent

- **Upstream Crate:** none (utcp-rs's own IPC file transfer, `crates/utcp-core/src/ipc_files.rs`)
- **Local Status:** Fixed in `utcp-rs` 0.4.2
- **Upstream Issue / PR:** Not applicable

## Problem

A `utcp call` through the daemon that uploads a file (`body_type: "file"`) can fail with `Error: Broken pipe (os
error 32)` although the upload went through and the daemon answered. Seen once on a GitHub Actions Linux runner
(2026-12-09, run `48215727503`, `files_are_uploaded_and_downloaded_by_the_calling_process`); it never failed in 35
local runs. It can happen on any busy machine.

The caller sends the file's bytes in data frames and then an empty data frame that ends the upload. The daemon tells
the HTTP request the upload's length, so the request completes as soon as the last byte arrives, without waiting for
the end frame. The daemon then writes its answer and, in `serve_call`, aborted its reader and closed the connection at
once. A caller that had not yet written the end frame got a broken pipe on that write and gave up, with the answer
already waiting in its socket.

## Local Fix in `utcp-rs`

Both ends, so a fixed caller with an old daemon and an old caller with a fixed daemon are each safe:

- **Caller** (`ClientFiles::send_file`): a broken pipe or reset while sending upload bytes means the daemon is done
  with the upload; the caller stops sending and reads on. The answer is there; if it is not, reading fails with the
  usual error that the daemon closed the connection.
- **Daemon** (`serve_call`): after writing the answer it waits up to 2 seconds for the caller to hang up, still
  draining what it sends, before closing (as `Shutdown` already waited for its caller). A normal caller hangs up as
  soon as it has read the answer.

## Tests

- `crates/utcp-core/src/ipc_files.rs`: `an_answer_sent_before_the_upload_ends_is_still_read` (a scripted connection
  that breaks the pipe before the end-of-upload frame: the answer is read; without an answer the call still fails).
  It fails without the caller fix.
- `files_are_uploaded_and_downloaded_by_the_calling_process` passed 20 of 20 runs after the fix;
  `tests/load/hammer.py --seconds 20 --agents 4`: 68,263 calls, no failures.
