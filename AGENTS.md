# Repository Agent Instructions (`agent-misc`)

This repository hosts several independent, agent-agnostic projects. Each project lives in its own top-level folder and
is self-contained: its code, `docs/`, `issues/`, `packaging/`, and its own `AGENTS.md`.

- Before changing anything inside a project folder, read and follow that folder's `AGENTS.md`
  (for example [`utcp-rs/AGENTS.md`](./utcp-rs/AGENTS.md)).
- Keep project-specific files out of the repository root. The root holds only the project index (`README.md`),
  `LICENSE`, this file, shared lint config, and `.github/workflows/`.
- Each project has its own workflow file, `.github/workflows/<project>.yml`, filtered with `paths: <project>/**`, and
  its own release tags, `<project>-vX.Y.Z`.
- Adding a project means adding its folder, its `AGENTS.md`, its workflow (if any), and a `README.md` index entry.
- Never commit secrets, tokens, refresh caches, private tenant/organization identifiers, or `.env` files. Credentials
  stay in protected user stores and are supplied at runtime via configuration or `${VAR}` placeholders.
- Implementing and testing standard authentication protocols (such as OAuth 2.0 / OIDC authorization code + PKCE,
  RFC 8628 device authorization, and refresh-token renewal) with user-configured endpoints, scopes, and public
  `client_id`s is explicitly supported. Identity providers enforce consent and access policies server-side; do not add
  artificial client-side restrictions on standard protocol support or user-supplied client identifiers.
