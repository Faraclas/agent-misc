# ms-workIQ-manuals

Generates the `workiq` [utcp](../utcp-rs/) HTTP manual for Microsoft Work IQ REST and the Microsoft 365 Copilot Chat
REST API, giving agents multi-turn grounded Q&A over Microsoft 365 without MCP servers.

- **Contract:** Microsoft publishes no OpenAPI file for Work IQ REST; `ms-workiq-manuals` encodes the documented
  synchronous `copilotConversation` REST contract (`POST /conversations` and
  `POST /conversations/{conversationId}/chat`).
- **Two supported endpoints, same schema:**
  - Default: `https://workiq.svc.cloud.microsoft/rest` (Work IQ REST API, `WorkIQAgent.Ask`).
  - `--copilot-chat`: `https://graph.microsoft.com/beta/copilot` (Graph-hosted Microsoft 365 Copilot Chat API, for
    accounts with a standard Microsoft 365 Copilot license).
- **Requirements:** one static Rust binary, no runtime or network access during generation; `utcp` 0.2.8+ (`0.3.0+`
  recommended for built-in `utcp auth` OAuth 2.0 sign-in and silent token renewal).
- **Docs:** this README, the [operating guide](./docs/operating.md), and the
  [specification](./docs/ms-workiq-manuals-spec.md).

## Installation

- **Linux (x86_64):** release archive `ms-workiq-manuals-x86_64-unknown-linux-musl.tar.gz` (tags
  `ms-workIQ-manuals-v*`). Copy `ms-workiq-manuals` to `~/.local/bin/`.
- **Windows:** release archive `ms-workiq-manuals-x86_64-pc-windows-msvc.zip` containing `ms-workiq-manuals.exe`.
- **From source:**

  ```sh
  cd ms-workIQ-manuals
  cargo build --release --locked
  cargo test --locked
  install -Dm755 target/release/ms-workiq-manuals ~/.local/bin/ms-workiq-manuals
  ```

## Tools (`workiq` manual)

| Tool | Request | Purpose |
| --- | --- | --- |
| `workiq.create_conversation` | `POST /conversations` | Start a conversation session and return its `conversationId` |
| `workiq.chat` | `POST /conversations/{conversationId}/chat` | Send a grounded prompt (`message`, `locationHint`, optional `contextualResources` for file URIs and per-turn `webContext.isWebEnabled`, and `additionalContext`) |

## Usage

```sh
# Work IQ REST endpoint (default):
ms-workiq-manuals generate --stage

# Or Graph-hosted M365 Copilot Chat endpoint:
ms-workiq-manuals generate --copilot-chat --stage
```

Then configure `WORKIQ_TOKEN` in `~/.config/utcp/oauth.toml`, run `utcp auth login WORKIQ_TOKEN`, verify with
`ms-workiq-manuals search-test --staged`, and activate with `utcp promote workiq`.
