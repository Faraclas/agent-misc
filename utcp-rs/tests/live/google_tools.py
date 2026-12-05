#!/usr/bin/env python3
"""Tool audit for Google's Workspace MCP servers: are the tools Google lists now the ones we expect?

Run on demand (it needs the network; not part of `cargo test` or CI). From `utcp-rs/`:

    python3 tests/live/google_tools.py

For each server in `google_tools.expected.json` it asks Google for the tool list (`tools/list` over
MCP 2026-07-28; Google answers it without signing in, so no account data is read) and compares:

  new      a tool Google lists that is neither expected nor in `skipped` (with a reason): add it
           to the expected list once it is tested, or to `skipped` with why it is left out;
  missing  an expected tool Google no longer lists.

Exits 1 when anything is new or missing, so it can gate a release. Your registered manuals can
lag behind Google too: `utcp refresh --check 'google_*'` compares them with the servers.
"""
import json
import pathlib
import sys
import urllib.request

EXPECTED = pathlib.Path(__file__).with_name("google_tools.expected.json")
META = {
    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
    "io.modelcontextprotocol/clientInfo": {"name": "utcp tool audit", "version": "1"},
    "io.modelcontextprotocol/clientCapabilities": {},
}


def tools_list(url):
    names, cursor = [], None
    while True:
        params = {"_meta": META, **({"cursor": cursor} if cursor else {})}
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": params})
        req = urllib.request.Request(
            url,
            data=body.encode(),
            method="POST",
            headers={
                "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream",
                "MCP-Protocol-Version": "2026-07-28",
                "Mcp-Method": "tools/list",
            },
        )
        with urllib.request.urlopen(req, timeout=30) as r:
            result = json.loads(r.read())["result"]
        names += [t["name"] for t in result.get("tools", [])]
        cursor = result.get("nextCursor")
        if not cursor:
            return names


def main():
    spec = json.loads(EXPECTED.read_text())
    skipped = spec.get("skipped", {})
    failures = 0
    total = 0
    for name, server in spec["servers"].items():
        try:
            now = set(tools_list(server["url"]))
        except Exception as e:  # noqa: BLE001 - report and go on with the other servers
            print(f"{name}: could not list tools: {e}")
            failures += 1
            continue
        expected = set(server["tools"])
        left_out = {t for t in skipped.get(name, {})}
        new = sorted(now - expected - left_out)
        missing = sorted(expected - now)
        total += len(now)
        status = "ok" if not new and not missing else "CHANGED"
        print(f"{name}: {status} ({len(now)} tools, {len(left_out & now)} skipped on purpose)")
        for t in new:
            print(f"  new      {t}")
        for t in missing:
            print(f"  missing  {t}")
        failures += bool(new or missing)
    print(f"{total} tools listed; {'RESULT: PASS' if not failures else f'RESULT: {failures} server(s) changed'}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
