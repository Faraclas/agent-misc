# ms-workIQ-manuals

Generates the `workiq` [utcp](../utcp-rs/) HTTP manual for Microsoft Work IQ REST and Microsoft 365 Copilot on
Microsoft Graph, giving agents grounded semantic retrieval, AI meeting recaps, and multi-turn Copilot Q&A without MCP
servers.

- **Two supported targets:**
  - `--copilot-chat` (Microsoft 365 Copilot on Graph, 5 tools): live-verified `v1.0/copilot` semantic passage retrieval
    (`retrieve_context`) and transcribed meeting recaps (`list_meeting_ai_insights`, `get_meeting_ai_insight`), plus
    `beta/copilot` multi-turn grounded Q&A (`create_conversation`, `chat`), using a standard Microsoft 365 Copilot seat.
  - Default (Work IQ REST API, 2 tools): `https://workiq.svc.cloud.microsoft/rest` (`create_conversation`, `chat`,
    delegated scope `WorkIQAgent.Ask`).
- **Requirements:** one static Rust binary, no runtime or network access during generation; `utcp` 0.2.8+ (`0.4.1+`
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

| Tool | Mode | Request | Status | Purpose |
| --- | --- | --- | --- | --- |
| `workiq.retrieve_context` | `--copilot-chat` | `POST /v1.0/copilot/retrieval` | Live-verified | Semantic passage retrieval (`extracts`, `relevanceScore`, `sensitivityLabel`) across SharePoint, OneDrive, or Copilot Connectors |
| `workiq.list_meeting_ai_insights` | `--copilot-chat` | `GET /v1.0/copilot/users/{userId}/onlineMeetings/{onlineMeetingId}/aiInsights` | Live-verified | List Copilot `callAiInsight` summary records for a transcribed Teams meeting |
| `workiq.get_meeting_ai_insight` | `--copilot-chat` | `GET /v1.0/copilot/users/{userId}/onlineMeetings/{onlineMeetingId}/aiInsights/{aiInsightId}` | Live-verified | Get structured Copilot `meetingNotes`, `actionItems`, and mention events |
| `workiq.create_conversation` | both | `POST .../conversations` | `(untested)` | Start a multi-turn Copilot / Work IQ conversation session and return `conversationId` |
| `workiq.chat` | both | `POST .../conversations/{conversationId}/chat` | `(untested)` | Send a synchronous grounded prompt with per-turn `webContext.isWebEnabled` and file-URI controls |

## Usage

```sh
# Microsoft 365 Copilot on Microsoft Graph (5 tools, recommended with an M365 Copilot license):
ms-workiq-manuals generate --copilot-chat --stage

# Or standalone Work IQ REST endpoint (2 tools):
ms-workiq-manuals generate --stage
```

Then configure `WORKIQ_TOKEN` in `~/.config/utcp/oauth.toml`, run `utcp auth login WORKIQ_TOKEN`, verify with
`ms-workiq-manuals search-test --staged`, and activate with `utcp promote workiq`.
