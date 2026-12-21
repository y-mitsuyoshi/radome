# Radome Privacy Notice

Last updated: 2026-12-21

Radome is a local-first, cross-platform API client. This document describes
what data Radome handles, where it is stored, and what leaves your machine.

## Summary

- **Local-first**: Radome runs entirely on your machine. No Radome account is
  required, and there is no Radome sync server.
- **Zero telemetry**: Radome does not include analytics, usage tracking, crash
  reporting, advertising, or background "phone home" features.
- **No automatic outbound requests**: Radome only contacts network endpoints
  that you configure and explicitly send requests to (API requests, and AI
  provider endpoints after explicit confirmation and secret scrubbing).

## Data Radome stores locally

All project data is stored in files you choose on your own machine:

| Data | Where it is stored | Notes |
| --- | --- | --- |
| Workspace configuration, collections, environments, specs | Workspace directory (`.radome/workspace.yaml`, `.radome/settings.yaml`, `environments/`, `collections/`, `specs/`) | Plain text YAML/JSON intended to be Git-friendly and shareable. **Never put plaintext secrets in these files.** |
| Team secrets vault | `<workspace>/.radome/secrets.vault.enc` | Encrypted with a passphrase-derived key (Argon2id + XChaCha20-Poly1305). Safe to commit/share as ciphertext; the passphrase is never stored in the file. On Unix the file is written with mode `0600`. |
| Local secrets | OS keyring/credential store when available, plus in-memory vault state | On systems without a keyring backend, local secrets are not persisted between runs. |
| Large response payloads / execution history | In memory and a per-user temporary cache directory (`payload-spill`) | Stale spill files are cleaned up at startup. |
| Preferences | In memory / workspace settings | Radome's desktop UI does not use browser `localStorage`, `sessionStorage`, or `IndexedDB` (enforced by a production-bundle guard test). |

Request and response data may contain sensitive information. Radome does not
send that data anywhere except to the endpoint you ask it to contact.

## Data that is NOT collected or transmitted by Radome

Radome does **not** collect, store remotely, or transmit:

- telemetry, analytics, or usage statistics;
- crash reports or diagnostics;
- account information (there are no Radome accounts);
- your workspace contents or secrets, unless you explicitly include them in a
  request that you send to an endpoint you configured.

The open-source repository does not ship analytics SDKs. The demo Docker stack
(`docker-compose.yml`, `radome-server`) is intended for local evaluation on
loopback interfaces. A demo seed secret (used only by the demo server for its
sample workspace) is not part of the production desktop startup path.

## User-initiated outbound communication

Radome performs network communication only when you initiate it:

1. **API requests**: When you press Send (or run a CLI command), Radome
   connects to the URL, proxy, or mock/sandbox server you configured, using the
   headers, body, certificate settings, and credentials you provided. That
   target server receives the request data and is governed by its own privacy
   policy.
2. **AI assistant (BYOK, bring your own key)**: If you use the AI features, you
   choose the provider and endpoint (for example a local Ollama endpoint, or a
   cloud provider endpoint that you configure with your own API key). Radome
   enforces the workspace `ai_policy`:
   - `local_only` (default-safe option) blocks non-loopback endpoints, so data
     stays on your machine;
   - `cloud_allowed` permits the endpoint you configured.
   A dry-run scrub preview is performed before sending: `SecretScrubber`
   redacts known secret values from the prompt, and sending requires explicit
   confirmation. Once you send data to a third-party AI provider, that
   provider's terms and privacy policy apply.
3. **OAuth 2.0 / OIDC helpers**: Token requests go to the issuer/endpoints you
   configure. The loopback callback listener binds only to `127.0.0.1` on an
   ephemeral port.
4. **Local bridge / demo server**: `radome-server` binds to loopback only and
   requires a per-boot bridge token for IPC requests. It is an optional
   evaluation/demo component, not a hosted service.

Radome performs no auto-update, crash upload, or background network activity
in the current release.

## Secrets handling

- Secret values are masked in the UI and redacted from `Debug` output and
  error messages.
- Known secrets are scrubbed from AI prompts before transmission.
- Secret values submitted in URLs are redacted before request history is
  stored or returned.
- Team-shared secrets are stored only inside the passphrase-encrypted vault
  file. Workspace files that are meant to be committed to Git should contain
  secret **references** (for example `{{ secret.NAME }}`), not values.
- You are responsible for protecting your device, workspace files, export
  bundles, and vault passphrase. Anyone with your passphrase and a copy of the
  vault file can decrypt the vault's contents.

## Third-party services

When you choose to communicate with a third-party API or AI provider through
Radome, that third party processes the data you send according to its own
terms and privacy policy. Radome is not affiliated with, endorsed by, or
sponsored by those third parties (see `NOTICE` and
`docs/LEGAL_COMPLIANCE.md`).

## Children's privacy

Radome is a developer tool and is not directed at children. It does not
knowingly collect personal information from anyone.

## Changes to this notice

Material changes to this notice will be made in this file in the repository
and noted in release notes. The repository history provides a full audit
trail of changes.

## Contact

- Privacy questions and non-sensitive reports: open an issue in the project
  repository (`https://github.com/y-mitsuyoshi/radome/issues`).
- Security vulnerabilities: report privately through GitHub Security Advisories
  as described in `SECURITY.md` (do not include secrets or personal data in
  public issues).

See also: `SECURITY.md`, `docs/LEGAL_COMPLIANCE.md`,
`docs/COMMERCIAL_READINESS.md`.
