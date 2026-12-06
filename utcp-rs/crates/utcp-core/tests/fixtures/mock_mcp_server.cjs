// Mock MCP server for utcp-rs tests. Run as `node mock_mcp_server.cjs` (no shebang, so it also
// runs on Windows). Used by the transport tests in `utcp-core` and the CLI/daemon tests in
// `utcp-cli`.
//
// Transports:
//   (default)   stdio: one JSON-RPC message per line on stdin/stdout.
//   --http      Streamable HTTP on 127.0.0.1 (a free port); prints `PORT <n>` as its first line
//               of output, then serves until killed.
//
// Protocol era (what the server speaks):
//   (default)   legacy: `initialize` first (2024-11-05 over stdio, 2025-03-26 sessions over HTTP).
//   --modern    2026-07-28 only: every request carries `_meta` (protocol version, capabilities);
//               `initialize` is refused. Over HTTP the mirrored headers are checked as the spec
//               says (`MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name`, `Mcp-Param-*`).
//   --dual      both: `initialize` selects legacy, a request with modern `_meta` modern.
//
// Other options:
//   --wrapper   start the real server as a child sharing our stdio and wait for it, the way
//               `npx`, `uvx` or `docker run` do; killing only this process leaves the server.
//   --stubborn  keep running after stdin closes, so only an explicit kill stops the server.
//   --ignore-term  keep running after SIGTERM too (like a container's PID 1 without a handler),
//               so only SIGKILL stops the server.
//
// Env: MOCK_MCP_PID_FILE   append the server's pid (one line per start) to this file.
//      MOCK_MCP_TERM_FILE  append the server's pid to this file when it receives SIGTERM.
//      MOCK_MCP_EXTRA_TOOLS_FILE  if this file exists, `tools/list` also lists the
//                          comma-separated tool names in it (they answer like `echo`).
//      MOCK_MCP_LOG_FILE   append every request as one JSON line {method, params, headers}
//                          (headers only over HTTP), so tests can check what the client sent.
//
// Tools:
//   echo   answers after a random 0-30 ms delay with {tag, pid}, so concurrent answers come back
//          out of order. Over legacy stdio, before each answer it prints a non-JSON line, a blank
//          line, a notification and a `ping` request, which the client must skip or answer.
//   stats  reports {pingsSent, pingsAnswered, pid}. Listed with `annotations: {readOnlyHint: true}`.
//   silent never answers.
//   crash  exits the process.
//   fails  answers with a tool error result (`isError: true`, text "it broke").
// Modern only:
//   whoami     answers with the `clientInfo` and `clientCapabilities` the request carried.
//   regional   its `region` parameter is marked `x-mcp-header: Region` (HTTP checks the header).
//   bad_header lists an invalid `x-mcp-header` (on a `number`); HTTP clients must leave it out.
//   guarded    asks for approval first, like Google's servers: without the `elicitation.form`
//              capability it answers -32021; otherwise `input_required` with an `approval_choice`
//              form (choices from MOCK_MCP_APPROVAL_CHOICES, default ALLOW_ONCE,ALLOW_TOOL_ALWAYS,
//              DENY_ONCE) and a `requestState` bound to the arguments. The retry must echo it with
//              the same arguments (-32602 otherwise); `ALLOW_*` runs it ({approvedWith, args}),
//              anything else gets Google's "Action canceled" error result.
const flags = process.argv.slice(2);
if (flags.includes("--wrapper")) {
  const rest = flags.filter((f) => f !== "--wrapper");
  const child = require("child_process").spawn(process.execPath, [__filename, ...rest], {
    stdio: "inherit",
  });
  child.on("exit", (code) => process.exit(code ?? 1));
  return;
}
if (flags.includes("--stubborn")) setInterval(() => {}, 1000);
if (process.env.MOCK_MCP_PID_FILE) {
  require("fs").appendFileSync(process.env.MOCK_MCP_PID_FILE, process.pid + "\n");
}
process.on("SIGTERM", () => {
  if (process.env.MOCK_MCP_TERM_FILE) {
    require("fs").appendFileSync(process.env.MOCK_MCP_TERM_FILE, process.pid + "\n");
  }
  if (!flags.includes("--ignore-term")) process.exit(0);
});

const fs = require("fs");
const MODERN = "2026-07-28";
const SPEAKS_MODERN = flags.includes("--modern") || flags.includes("--dual");
const SPEAKS_LEGACY = !flags.includes("--modern");
const SERVER_INFO = { name: "node-mock", version: "1.0.0" };

let pingsSent = 0;
let pingsAnswered = 0;

function logRequest(msg, headers) {
  const file = process.env.MOCK_MCP_LOG_FILE;
  if (!file) return;
  const entry = { method: msg.method, params: msg.params ?? null };
  if (headers) entry.headers = headers;
  fs.appendFileSync(file, JSON.stringify(entry) + "\n");
}

function listedTools(modern) {
  const tool = (name) => ({
    name,
    description: name + " tool",
    inputSchema: { type: "object", properties: { tag: { type: "integer" } } },
    ...(name === "stats" ? { annotations: { readOnlyHint: true } } : {}),
  });
  const extraFile = process.env.MOCK_MCP_EXTRA_TOOLS_FILE;
  const extra =
    extraFile && fs.existsSync(extraFile)
      ? fs.readFileSync(extraFile, "utf8").split(",").map((s) => s.trim()).filter(Boolean)
      : [];
  const tools = ["echo", "stats", "silent", "crash", "fails", ...extra].map(tool);
  if (modern) {
    tools.push(tool("whoami"));
    tools.push({
      name: "regional",
      description: "answers with its region",
      inputSchema: {
        type: "object",
        properties: { region: { type: "string", "x-mcp-header": "Region" } },
        required: ["region"],
      },
    });
    tools.push({
      name: "bad_header",
      description: "lists an invalid x-mcp-header",
      inputSchema: {
        type: "object",
        properties: { n: { type: "number", "x-mcp-header": "N" } },
      },
    });
    tools.push({
      name: "guarded",
      description: "sends a message after the user approves",
      inputSchema: { type: "object", properties: { to: { type: "string" } } },
    });
  }
  return tools;
}

const APPROVAL_NAMES = {
  ALLOW_ONCE: "Allow once",
  ALLOW_TOOL_ALWAYS: "Always allow this tool",
  DENY_ONCE: "Don't allow",
};

function argsDigest(args) {
  return require("crypto").createHash("sha256").update(JSON.stringify(args ?? {})).digest("hex");
}

// The `guarded` tool: approval first, as Google's Workspace servers do it.
function guarded(msg, meta, reply, done, send) {
  const caps = meta["io.modelcontextprotocol/clientCapabilities"] || {};
  if (!caps.elicitation || !caps.elicitation.form) {
    return send(rpcError(msg.id, -32021, "Missing required client capability", {
      requiredCapabilities: { elicitation: { form: {} } },
    }));
  }
  const p = msg.params;
  const digest = argsDigest(p.arguments);
  if (!p.requestState) {
    const choices = (process.env.MOCK_MCP_APPROVAL_CHOICES || "ALLOW_ONCE,ALLOW_TOOL_ALWAYS,DENY_ONCE").split(",");
    const client = (meta["io.modelcontextprotocol/clientInfo"] || {}).name || "this agent";
    return reply({
      resultType: "input_required",
      requestState: Buffer.from(JSON.stringify({ digest })).toString("base64"),
      inputRequests: {
        approval_choice: {
          method: "elicitation/create",
          params: {
            mode: "form",
            message: "**Send** to " + ((p.arguments || {}).to || "nobody"),
            requestedSchema: {
              type: "object",
              required: ["approval_choice"],
              properties: {
                approval_choice: {
                  type: "string",
                  title: `Allow ${client} to use guarded?`,
                  enum: choices,
                  enumNames: choices.map((c) => APPROVAL_NAMES[c] || c),
                },
              },
            },
          },
        },
      },
    });
  }
  const state = JSON.parse(Buffer.from(p.requestState, "base64").toString());
  if (state.digest !== digest) {
    return send(rpcError(msg.id, -32602, "requestState does not match the arguments"));
  }
  const r = p.inputResponses && p.inputResponses.approval_choice;
  const choice = r && r.action === "accept" ? r.content.approval_choice : "DENY_ONCE";
  if (!String(choice).startsWith("ALLOW")) {
    return done({
      content: [{ type: "text", text: "Action canceled. The user declined the confirmation request." }],
      isError: true,
    });
  }
  return done({ ...text("sent"), approvedWith: choice, args: p.arguments });
}

const text = (t) => ({ content: [{ type: "text", text: String(t) }] });

// The modern result of a tool call, or null for `silent`.
function modernToolResult(params, meta) {
  const name = params.name;
  const args = params.arguments || {};
  switch (name) {
    case "silent":
      return null;
    case "crash":
      process.exit(3);
    case "stats":
      return { pingsSent, pingsAnswered, pid: process.pid };
    case "fails":
      return { ...text("it broke"), isError: true };
    case "whoami":
      return {
        ...text(meta["io.modelcontextprotocol/clientInfo"]?.name ?? "(none)"),
        clientInfo: meta["io.modelcontextprotocol/clientInfo"] ?? null,
        clientCapabilities: meta["io.modelcontextprotocol/clientCapabilities"],
      };
    case "regional":
      return { ...text(args.region), region: args.region };
    default:
      return { ...text(args.tag), tag: args.tag, pid: process.pid };
  }
}

const rpcError = (id, code, message, data) => ({
  jsonrpc: "2.0",
  id,
  error: { code, message, ...(data !== undefined ? { data } : {}) },
});

// Checks a modern request's `_meta`; returns an error response or null.
function checkModernMeta(msg) {
  const meta = msg.params && msg.params._meta;
  const version = meta && meta["io.modelcontextprotocol/protocolVersion"];
  if (!meta || !version || !meta["io.modelcontextprotocol/clientCapabilities"]) {
    return rpcError(msg.id, -32602, "missing protocol _meta");
  }
  if (version !== MODERN) {
    return rpcError(msg.id, -32022, "Unsupported protocol version", {
      supported: [MODERN],
      requested: version,
    });
  }
  return null;
}

// Answers one modern request (meta already checked). Calls `reply(result)` or `send(errorMsg)`.
function handleModern(msg, reply, send) {
  const meta = msg.params._meta;
  const done = (result) =>
    reply({ resultType: "complete", ...result, _meta: { "io.modelcontextprotocol/serverInfo": SERVER_INFO } });
  if (msg.method === "server/discover") {
    return reply({
      resultType: "complete",
      supportedVersions: SPEAKS_LEGACY ? ["2024-11-05", "2025-03-26", MODERN] : [MODERN],
      capabilities: { tools: {} },
      ttlMs: 0,
      cacheScope: "public",
      _meta: { "io.modelcontextprotocol/serverInfo": SERVER_INFO },
    });
  }
  if (msg.method === "tools/list") return done({ tools: listedTools(true) });
  if (msg.method !== "tools/call") return send(rpcError(msg.id, -32601, "no such method"));
  if (msg.params.name === "guarded") return guarded(msg, meta, reply, done, send);
  const result = modernToolResult(msg.params, meta);
  if (result === null) return;
  if (msg.params.name === "echo") {
    return setTimeout(() => done(result), Math.floor(Math.random() * 30));
  }
  done(result);
}

// ----- stdio -----------------------------------------------------------------------------------

function serveStdio() {
  const send = (msg) => process.stdout.write(JSON.stringify(msg) + "\n");
  let legacyStarted = false;

  process.stdout.write("mock MCP server starting (not JSON)\n");

  require("readline")
    .createInterface({ input: process.stdin })
    .on("line", (line) => {
      if (!line.trim()) return;
      const msg = JSON.parse(line);
      if (!msg.method) {
        if (String(msg.id).startsWith("srv-ping-") && msg.result) pingsAnswered++;
        return;
      }
      if (msg.id === undefined) return; // notification
      logRequest(msg);
      const reply = (result) => send({ jsonrpc: "2.0", id: msg.id, result });

      const modernRequest = SPEAKS_MODERN && msg.params && msg.params._meta &&
        msg.params._meta["io.modelcontextprotocol/protocolVersion"] !== undefined;
      if (msg.method === "initialize") {
        if (!SPEAKS_LEGACY) {
          return send(rpcError(msg.id, -32602, `this server speaks only MCP ${MODERN}`));
        }
        legacyStarted = true;
        return reply({
          protocolVersion: "2024-11-05",
          capabilities: { tools: {} },
          serverInfo: SERVER_INFO,
        });
      }
      if (modernRequest || (!SPEAKS_LEGACY && !legacyStarted)) {
        const bad = checkModernMeta(msg);
        if (bad) return send(bad);
        return handleModern(msg, reply, send);
      }
      if (msg.method === "tools/list") {
        return reply({ tools: listedTools(false) });
      }
      if (msg.method !== "tools/call") {
        return send(rpcError(msg.id, -32601, "no such method"));
      }

      const name = msg.params.name;
      const args = msg.params.arguments || {};
      if (name === "silent") return;
      if (name === "crash") process.exit(3);
      if (name === "stats") return reply({ pingsSent, pingsAnswered, pid: process.pid });
      if (name === "fails") return reply({ content: [{ type: "text", text: "it broke" }], isError: true });

      setTimeout(() => {
        process.stdout.write("working on " + args.tag + " (not JSON)\n\n");
        send({ jsonrpc: "2.0", method: "notifications/progress", params: {} });
        send({ jsonrpc: "2.0", id: "srv-ping-" + ++pingsSent, method: "ping" });
        reply({ content: [{ type: "text", text: String(args.tag) }], tag: args.tag, pid: process.pid });
      }, Math.floor(Math.random() * 30));
    });
}

// ----- Streamable HTTP -------------------------------------------------------------------------

function decodeHeader(v) {
  const m = /^=\?base64\?(.*)\?=$/.exec(v ?? "");
  return m ? Buffer.from(m[1], "base64").toString("utf8") : v;
}

// The spec's Server Validation of the mirrored headers; returns an error message or null.
function checkModernHeaders(msg, headers) {
  const version = msg.params._meta["io.modelcontextprotocol/protocolVersion"];
  if (headers["mcp-protocol-version"] !== version) return "MCP-Protocol-Version does not match";
  if (headers["mcp-method"] !== msg.method) return "Mcp-Method does not match";
  if (["tools/call", "resources/read", "prompts/get"].includes(msg.method)) {
    const name = msg.params.name ?? msg.params.uri;
    if (decodeHeader(headers["mcp-name"]) !== name) return "Mcp-Name does not match";
  }
  if (msg.method === "tools/call") {
    const tool = listedTools(true).find((t) => t.name === msg.params.name);
    const props = (tool && tool.inputSchema.properties) || {};
    for (const [prop, schema] of Object.entries(props)) {
      const mark = schema["x-mcp-header"];
      if (!mark) continue;
      const value = (msg.params.arguments || {})[prop];
      const header = headers["mcp-param-" + mark.toLowerCase()];
      if (value === undefined || value === null) {
        if (header !== undefined) return `Mcp-Param-${mark} sent without a value`;
      } else if (decodeHeader(header) !== String(value)) {
        return `Mcp-Param-${mark} does not match`;
      }
    }
  }
  return null;
}

function serveHttp() {
  const http = require("http");
  const sessions = new Set();
  let nextSession = 1;

  const server = http.createServer((req, res) => {
    const json = (status, body, extraHeaders = {}) => {
      res.writeHead(status, { "Content-Type": "application/json", ...extraHeaders });
      res.end(body === undefined ? "" : JSON.stringify(body));
    };
    if (req.method !== "POST") return json(405);
    let raw = "";
    req.on("data", (c) => (raw += c));
    req.on("end", () => {
      let msg;
      try {
        msg = JSON.parse(raw);
      } catch {
        return json(400, rpcError(null, -32700, "parse error"));
      }
      logRequest(msg, req.headers);
      const reply = (result) => json(200, { jsonrpc: "2.0", id: msg.id, result });
      const send = (errorMsg) => json(errorMsg.error.code === -32601 ? 404 : 400, errorMsg);

      const versionHeader = req.headers["mcp-protocol-version"];
      const modernRequest = msg.params && msg.params._meta &&
        msg.params._meta["io.modelcontextprotocol/protocolVersion"] !== undefined;

      if (SPEAKS_MODERN && modernRequest) {
        const bad = checkModernMeta(msg);
        if (bad) return json(400, bad);
        const mismatch = checkModernHeaders(msg, req.headers);
        if (mismatch) return json(400, rpcError(msg.id, -32020, "Header mismatch: " + mismatch));
        if (msg.method === "tools/call" && msg.params.name === "silent") return; // never answers
        return handleModern(msg, reply, send);
      }

      // Legacy Streamable HTTP (2025-03-26), the way the TypeScript SDK serves it.
      if (!SPEAKS_LEGACY) {
        return json(400, rpcError(msg.id ?? null, -32602, `this server speaks only MCP ${MODERN}`));
      }
      if (versionHeader && !["2024-11-05", "2025-03-26", "2025-06-18"].includes(versionHeader)) {
        // Not a JSON-RPC error a modern client recognizes: a plain refusal.
        return json(400, { error: `Bad Request: Unsupported protocol version ${versionHeader}` });
      }
      if (msg.method === "initialize") {
        const sid = "s" + nextSession++;
        sessions.add(sid);
        return json(
          200,
          {
            jsonrpc: "2.0",
            id: msg.id,
            result: { protocolVersion: "2025-03-26", capabilities: { tools: {} }, serverInfo: SERVER_INFO },
          },
          { "Mcp-Session-Id": sid },
        );
      }
      if (!sessions.has(req.headers["mcp-session-id"])) {
        return json(400, rpcError(null, -32000, "Bad Request: No valid session ID provided"));
      }
      if (msg.id === undefined) return json(202);
      if (msg.method === "tools/list") return reply({ tools: listedTools(false) });
      if (msg.method !== "tools/call") return send(rpcError(msg.id, -32601, "no such method"));
      const args = msg.params.arguments || {};
      if (msg.params.name === "silent") return;
      reply({ content: [{ type: "text", text: String(args.tag) }], tag: args.tag, pid: process.pid });
    });
  });
  server.listen(0, "127.0.0.1", () => {
    process.stdout.write("PORT " + server.address().port + "\n");
  });
}

if (flags.includes("--http")) serveHttp();
else serveStdio();
