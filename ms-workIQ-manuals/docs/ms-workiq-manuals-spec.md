# `ms-workiq-manuals` Specification

## 1. Contract Scope (`src/generate.rs`)

- **Manual name:** `workiq` (`hint`: `Work IQ and M365 Copilot grounded chat and Q&A`, 47 chars).
- **Token placeholder:** `${WORKIQ_TOKEN}` in `Authorization: Bearer ${WORKIQ_TOKEN}`.
- **Endpoints:**
  1. `create_conversation`: `POST {base}/conversations` (`{}` body -> `201 Created` `copilotConversation` with `id`).
  2. `chat`: `POST {base}/conversations/{conversationId}/chat` (synchronous multi-turn prompt taking `message`,
     `locationHint`, optional `contextualResources` (`files`, `webContext.isWebEnabled`), and `additionalContext`,
     returning `messages` with `attributions` and `sensitivityLabel`).
- **Deferred:** `POST {base}/conversations/{conversationId}/chatOverStream` (`text/event-stream` SSE) is recorded under
  `deferred` in `report.json` in favor of synchronous `chat`, which returns complete JSON for `utcp --fields`.
