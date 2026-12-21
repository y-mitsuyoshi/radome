# Radome

Fast, local-first, security-hardened cross-platform API client (Windows / macOS / Linux) built with **Rust + Tauri v2 + React + CodeMirror 6**, with privacy-preserving **BYOK AI** support.

- **App Identifier**: `dev.radome.app` / **CLI**: `radome`
- **Status** (2026-12-21 snapshot): Milestones 1–6 plus the feature-expansion pass implemented across all 12 Rust workspace crates (including shared `radome-app-core`, headless browser bridge `radome-server`, and multi-protocol `radome-sandbox`), the Tauri v2 desktop backend (40 IPC commands: 28 core commands + 12 environment / team-vault / bundle commands), the React/TypeScript/CodeMirror 6 desktop UI, Docker Compose hands-on stack, and 3-OS CI + supply-chain checks. This is a status snapshot, not a claim of final verification results; honest implemented/partial/report-only status is tracked in `docs/PARITY_AUDIT.md` and `docs/PRD.md`.
- **Verification snapshot** (M5 re-verification, 2026-12-21; reported by the verification run — this documentation pass did not execute tests): `cargo test --locked --workspace` = **259 passed / 0 failed / 1 ignored**; `pnpm -C apps/desktop check` = **15 test files / 184 tests passed** (incl. `theme.test.ts` 7 tests) plus tsc/build clean; UI review **21/21 steps, 36 screenshots (dark + light), 0 console errors/warnings**; `python3 scripts/commercial_audit.py --check` = 117 passed / 0 failed / 0 advisory; static checks 60 passes; 100 MiB stress PASS; `cargo build --locked --release --workspace` exit 0 (~35 s; `radome` binary 7.4 MiB). Command logs remain authoritative.

## Documentation

- Product Requirements (PRD): `docs/PRD.md`
- Requirements, IDs & acceptance criteria: `docs/REQUIREMENTS.md`
- Technical Architecture & Design: `docs/ARCHITECTURE.md`
- Team Sharing Guide (Git workspace, encrypted vault, bundles): `docs/TEAM_SHARING.md`
- Feature Parity Audit (implemented / partial / planned / report-only): `docs/PARITY_AUDIT.md`
- Legal Compliance: `docs/LEGAL_COMPLIANCE.md`
- Commercial Readiness Checklist: `docs/COMMERCIAL_READINESS.md`
- Dependency Policy: `docs/DEPENDENCY_POLICY.md`
- Security Policy: `SECURITY.md` / Privacy Notice: `PRIVACY.md`
- Project Guardrails: `.agent/rules/guardrails.md`
- Initial Specification Prompt: `docs/ANTIGRAVITY_PROMPT.md`

## Feature Highlights

- **Request bodies** configured in the UI and sent by the Rust desktop backend with correct `Content-Type` / `Content-Length` handling (user-supplied headers win; no duplicate headers):
  - `application/x-www-form-urlencoded` (typed form fields, encoded in Rust),
  - `multipart/form-data` (multiple text parts plus file/image parts selected via file picker or drag & drop; base64 or path fallback; filename sanitization and MIME detection),
  - binary file body (file picker bytes or path fallback, MIME detection from extension),
  - raw XML (`application/xml; charset=utf-8`), JSON (`application/json`), and raw text (no automatic Content-Type).
- **Images**: upload MIME detection for 12 image extensions (`png`, `jpg`/`jpeg`, `gif`, `webp`, `svg`, `bmp`, `ico`, `avif`, `tiff`/`tif`, `apng`) plus common document types; safe response image preview with dimensions/size display and `onError` fallback. `image/svg+xml` responses are intentionally **not** rendered inline (served as `application/octet-stream` and explained in the UI to prevent WebView XSS); TIFF preview depends on WebView support.
- **Auth**: Basic, Bearer, API Key (header / query / cookie), and AWS SigV4 applied on desktop sends with template resolution and secret-safe redaction. AWS SigV4 combined with multipart bodies is explicitly rejected (`AWS SigV4 signing is not supported with multipart/form-data bodies`); unknown `apiKeyIn` values are rejected. Digest, GCP JWT, and interactive OAuth2 browser flows are not wired for desktop sends and return explicit errors (see `docs/PARITY_AUDIT.md`).
- **Environments & templates**: desktop sends resolve `{{ env.* }}` and `{{ secret.* }}` (single-pass) across URL, headers, body, auth, form fields, and multipart text parts; environments load from `environments/base.yaml` + active environment, active env persists in `.radome/settings.yaml`, and env files can be saved from the UI. CLI carries existing `base.yaml` + `<env>.yaml` resolution.
- **Encrypted team vault & bundles**: passphrase-encrypted `.radome/secrets.vault.enc` (Argon2id 64 MiB / 3 iterations / 4 lanes, XChaCha20-Poly1305, random DEK wrapped by a passphrase-derived KEK) with create/unlock/lock/list/set/delete commands and UI; Git-friendly team bundles via `radome export-bundle` / `radome import-bundle` and desktop `export_team_bundle` / `import_team_bundle` (no sync server; no plaintext secrets in Git). See `docs/TEAM_SHARING.md`.
- **UI/UX**: request body tabs for all six body modes, file/image pickers & drag-and-drop, auth hints, environment save/active switching, Team Vault / Team Share tabs, improved response image preview, clearer loading/error/empty states and accessibility labels. **Dark + light themes**: the initial theme follows the OS `prefers-color-scheme`; the header toggle button (`data-testid="theme-toggle"`, ☀/☾, `aria-label` "Switch to light/dark theme") switches themes for the current session only (not persisted — no browser storage by design). Native controls follow `color-scheme`; light-theme contrast was verified AA (13/13 samples, min 5.48:1) in the UI review. Zero-byte file selection for multipart/binary is not yet sent (known limitation).
- **IPC surface**: 40 Tauri/server IPC commands (28 existing + 12 for environments, team vault, and team bundles). Server bridge body limit raised to 32 MiB so maximum-size base64 file bodies fit alongside JSON IPC overhead.

## Repository Layout

```text
radome/
├── crates/                     # Cargo workspace members (12 crates)
│   ├── radome-core/            # .radome/ YAML (atomic LF/POSIX), 5-layer env stack, templates/DAG chaining, team bundle (`team_bundle.rs`), SQLite WAL+FTS5, RFC 6265 CookieJar, recursive collection loader
│   ├── radome-crypto/          # OS keyring, mutex-hardened Argon2id + XChaCha20-Poly1305 vault, Zeroize types & HMAC/SHA-256 helpers, base64/vault-validation helpers
│   ├── radome-protocols/       # Streaming HTTP/1.1+2 engine, cross-origin redirect header stripping (incl. 307/308 Content-Length), per-host TLS/mTLS & proxy/NO_PROXY, 256 KiB spill + O(1) seek, GraphQL, gRPC (protox + prost-reflect + tonic), WebSocket, SSE, trust-gated MCP (Streamable HTTP & stdio)
│   ├── radome-auth/            # Bearer/Basic, API Key, Digest (RFC 7616 SHA-256), Hawk, OAuth2 (PKCE/refresh/client-credentials/device/127.0.0.1 loopback), AWS SigV4, GCP JWT, HostTlsConfig
│   ├── radome-script/          # rquickjs (QuickJS-NG) sandbox (32 MiB mem / 256 KiB stack / 3s timeout / no host OS access), radome.*/pm.*/insomnia.* shims, declarative assertions, JSON Schema validator, structural JSON diff
│   ├── radome-mock/            # OpenAPI 3.0/3.1 linter, OpenAPI route generator, embedded axum mock server (path params, latency, bounded capture)
│   ├── radome-compat/          # cURL, Insomnia v4/v5, Postman v2.1, Bruno (.bru), OpenAPI 3, HAR 1.2 importers & shell-safe secret-masked code snippets (cURL/Rust/Go/TS/Python)
│   ├── radome-ai/              # Workspace AI policy (disabled/local_only/cloud_allowed), 4-stage SecretScrubber, compile-time ScrubbedPromptRequest, Schema-Only mode, redirect-blocking HttpAiProvider (OpenAI/OpenRouter/Anthropic/Gemini/Ollama/OpenAI-compatible)
│   ├── radome-app-core/        # Shared Tauri-free IPC core (`AppCoreState`, all 40 command handlers, env/template resolution, form/multipart/binary body building, team vault, bundle commands, MIME table, payload spill/URI helpers) used by both `radome-desktop` and `radome-server`
│   ├── radome-server/          # Headless Axum web-bridge server serving unmodified `apps/desktop/dist` with runtime-only `window.__TAURI_INTERNALS__` shim, 40-command IPC bridge (32 MiB body limit) & CSRF/token guards
│   ├── radome-sandbox/         # Local multi-protocol sandbox target (HTTP/GraphQL/SSE/gRPC/WebSocket) for zero-dependency hands-on testing, incl. `/image` and `/image.svg` fixtures
│   └── radome-cli/             # Headless `radome` CLI (`init`, `send`, `run` + JUnit/JSON + QuickJS/assertions, `import`, `snippet`, `lint`, `mock`, `export-bundle`, `import-bundle`)
├── docker/demo-workspace/      # Pre-seeded Git-tracked demo workspace (settings.yaml with active_env dev, dev.yaml/base.yaml/docker.yaml environments, collections, OpenAPI 3.1 spec, echo.proto)
├── Dockerfile                  # Multi-stage Node 22 + Rust + non-root Debian runtime image
├── docker-compose.yml          # One-command stack: Radome UI (`1420`) + OpenAPI Mock (`4010`) + Multi-protocol Sandbox (`4020-4022`)
├── apps/desktop/               # Tauri v2 + Vite + React 19 + TypeScript + CodeMirror 6 + Tailwind v4
│   ├── src/                    # IDE shell, pooled CM6, bounded-LRU virtualized viewer, multi-protocol consoles, file/image body editors, Env/Vault/Team Share drawers, Tools & BYOK AI drawers
│   └── src-tauri/              # radome-desktop crate (40 IPC commands, radome-payload:// line-range & ?raw=1 protocol, vault-wired SecretScrubber)
├── docs/                       # PRD, REQUIREMENTS, ARCHITECTURE, TEAM_SHARING, PARITY_AUDIT, LEGAL_COMPLIANCE, COMMERCIAL_READINESS, DEPENDENCY_POLICY, ANTIGRAVITY_PROMPT
├── scripts/commercial_audit.py # License / metadata / legal-consistency audit & THIRD_PARTY_LICENSES.md generator (Python 3 stdlib)
├── LICENSE-MIT / LICENSE-APACHE / NOTICE / THIRD_PARTY_LICENSES.md
├── SECURITY.md / PRIVACY.md
├── .agent/rules/guardrails.md  # Security/performance invariants
├── .github/workflows/ci.yml    # 3-OS CI (5 SHA-pinned jobs)
├── deny.toml                   # cargo-deny policy
└── Cargo.toml / clippy.toml    # Workspace + lint configuration
```

`apps/desktop/src-tauri` is excluded from the root Cargo workspace so headless/WSL CI can build and test core crates without GTK/WebKitGTK; it has its own `Cargo.lock`, lints, and CI coverage in `tauri-check`.

## Prerequisites

- **Rust**: 1.89+ (edition 2024; both the workspace and `apps/desktop/src-tauri` manifest use `rust-version = "1.89"`; CI uses stable) with `rustfmt` and `clippy`
- **Node.js / pnpm**: Node.js 22, pnpm 9
- **Python 3**: 3.12+ recommended; `scripts/commercial_audit.py` uses the standard library only; PyYAML is optional (for ad-hoc config syntax checks)
- **Tauri crate check/test only**: Linux needs `pkg-config`, `libdbus-1-dev`, WebKitGTK 4.1 / GTK3 dev packages (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, `libayatana-appindicator3-dev`, `patchelf`, `libxdo-dev`, `libssl-dev`, etc. — see `ci.yml`); macOS needs Xcode command line tools; Windows needs WebView2 + MSVC build tools
- **Optional tools**: `cargo-deny` (for supply-chain checks); `cargo` and `pnpm` available to `scripts/commercial_audit.py` (`--cargo` / `--pnpm` can point at explicit binaries)

## Verification Commands

```bash
# Rust workspace (fmt / clippy / tests / release build)
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace

# 100 MiB streaming spill & O(1) line-range seek stress test (ignored by default)
cargo test --locked -p radome-protocols --test large_payload_stress -- --ignored --nocapture

# Desktop frontend (tsc --noEmit + vitest run + vite build) and production build
pnpm -C apps/desktop install --frozen-lockfile
pnpm -C apps/desktop check
pnpm -C apps/desktop build

# Tauri crate (requires Tauri system libs; CI tauri-check covers 3-OS fmt/check/clippy/test)
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# Dependency policy (advisories / bans / licenses / sources) for both manifests
cargo deny --color never --locked check
cargo deny --color never --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check

# Commercial / license / legal consistency audit (AC-11/12/13 gate; regenerate with --generate)
python3 scripts/commercial_audit.py --check
cargo metadata --locked --format-version 1 --manifest-path Cargo.toml > /dev/null
cargo metadata --locked --format-version 1 --manifest-path apps/desktop/src-tauri/Cargo.toml > /dev/null
pnpm -C apps/desktop licenses list --prod
pnpm -C apps/desktop audit --prod --json   # requires network; record result honestly if offline

# CLI smoke test (after release build)
./target/release/radome --help
./target/release/radome export-bundle --help
./target/release/radome import-bundle --help
```

Notes:
- `THIRD_PARTY_LICENSES.md` is generated from real lockfile/metadata data by `python3 scripts/commercial_audit.py --generate`; verify with `--check` instead of hand-editing it.
- Tauri native installers are not built locally when GTK/WebKitGTK dev libraries are absent; CI `tauri-check` covers the crate and release packaging is an external/release-CI step (`docs/COMMERCIAL_READINESS.md`).

## Docker Quickstart & Hands-On Testing Guide

Spin up the full Radome web UI backed by the **real Rust IPC core** (`radome-server` -> `radome-app-core`), an **OpenAPI 3.1 mock server** (`radome mock`), and a **local multi-protocol sandbox** (`radome-sandbox` for HTTP, GraphQL, SSE, gRPC, and WebSocket) with zero external internet dependencies:

```bash
docker compose up -d --build
```

> **Windows / WSL2 Note**: If Docker Desktop WSL integration is disabled in your distro, run `docker` and `docker compose` commands from **Windows PowerShell** inside the repository directory (for example `\\wsl.localhost\Ubuntu-24.04\home\<user>\projects\radome`), rather than inside `wsl`.

### Exposed Services (Host Loopback Only)

| Service | Host URL | Internal Docker URL | Purpose |
| --- | --- | --- | --- |
| `radome` | `http://127.0.0.1:1420` | `http://radome:1420` | Production React/CM6 UI + real Rust IPC bridge (`/__radome_ipc/*`, `/__radome_payload/*`, `/healthz`) |
| `mock` | `http://127.0.0.1:4010` | `http://mock:4010` | `radome mock` serving `/workspace/specs/openapi.yaml` (`/v1/health`, `/v1/users`, `/v1/orders`) |
| `sandbox` (HTTP/GQL/SSE) | `http://127.0.0.1:4020` | `http://sandbox:4020` | `/echo`, `/redirect-strip`, `/large` (>320 KiB spill), `/html`, `/image` (PNG), `/image.svg` (SVG security fixture), `/status/{code}`, `/graphql`, `/sse`, `/healthz` |
| `sandbox` (gRPC) | `http://127.0.0.1:4021` | `http://sandbox:4021` | Tonic gRPC `radome.sandbox.v1.EchoService/Echo` matching `/workspace/protos/echo.proto` |
| `sandbox` (WebSocket) | `http://127.0.0.1:4022` | `http://sandbox:4022` | `tokio-tungstenite` text & binary echo server |

The `radome-server` bridge binds to loopback by default (`127.0.0.1:1420`, overridable via `RADOME_BIND`); Docker Compose sets `RADOME_BIND=0.0.0.0:1420` inside the container and publishes only `127.0.0.1:1420:1420` on the host. Every route enforces a loopback `Host` allowlist (`localhost`, `127.0.0.1`, `[::1]`); IPC routes additionally require the per-boot bridge token, same-origin `Sec-Fetch-Site`, and an `Origin` host matching `Host` when present.

The demo workspace at `/workspace` includes `.radome/settings.yaml` with `active_env: dev` and `environments/dev.yaml` with Docker-network hostnames (`http://sandbox:4020`, etc., matching `docker.yaml`), so templated demo requests such as `{{ env.BASE_URL }}/image` resolve inside Compose. `environments/base.yaml` keeps host-loopback URLs (`http://127.0.0.1:4020`) for native runs.

### Hands-On Demo Walkthrough

1. Open **http://127.0.0.1:1420** in your browser. The pre-seeded `/workspace` demo collections and a sample vault secret (`DEMO_API_KEY`) load automatically; the active environment is `dev`.
2. **HTTP Echo & Assertions**: Click **Sandbox Live Targets -> Echo POST (JSON)** and press **Send** (`Ctrl/Cmd+Enter`). Inspect status, JSON body, headers, and timing waterfall.
3. **256 KiB Spill & Virtualized Range IPC**: Click **Large 320 KiB Spill Test** (`GET http://sandbox:4020/large`) and send. Verify the badge shows `Spilled (Range IPC)` and scroll smoothly through 3,200 lines fetched on demand via binary `read_payload_lines`.
4. **Sandboxed HTML Preview**: Click **HTML Sandbox Preview Test** (`GET http://sandbox:4020/html`), switch response view to **HTML**, and verify `<iframe sandbox="">` blocks the inline `<script>` (`Script status: BLOCKED (safe)`).
5. **Cross-Origin Redirect Auth Stripping**: Click **Redirect Auth Strip Test (302)** (`GET http://sandbox:4020/redirect-strip`). `sandbox` redirects (`302`) to `http://sandbox-alt:4020/echo`; inspect the returned `headers` JSON to confirm `authorization` and `cookie` were stripped by `radome-protocols`.
6. **Multi-Protocol Consoles**:
   - **GraphQL**: Endpoint `http://sandbox:4020/graphql` -> click **Introspect**, then run `query { hello items { id name tag } }`.
   - **gRPC**: Endpoint `http://sandbox:4021`, Proto path `/workspace/protos/echo.proto`, Service `radome.sandbox.v1.EchoService`, Method `Echo`, Payload `{"message":"hello","count":21,"tags":["docker"]}`.
   - **WebSocket**: Connect to `ws://sandbox:4022/ws` and send text or binary frames.
   - **SSE**: Connect to `http://sandbox:4020/sse` to stream 5 events and test the LLM delta chunk combiner.
7. **Image Preview & Safe SVG**: Send **Sandbox Live Targets -> Image Preview (PNG)** (`GET {{ env.BASE_URL }}/image`), switch the response view to **Image**, and verify the preview plus natural dimensions and byte size. Send **SVG Security Preview** (`GET {{ env.BASE_URL }}/image.svg`) and confirm the UI explains that SVG responses are not rendered inline for XSS safety (use Hex/Body views instead).
8. **Body Types (form / multipart / XML / binary)**: Open the demo requests **Form URL-Encoded POST**, **Multipart Upload (text + file)**, **XML POST**, and **Binary Body (sandbox PNG path or picker)** under Sandbox Live Targets. In the **Body** tab, inspect typed form rows, Text/File multipart rows (use the file picker or drag & drop a local file/image), raw XML with Content-Type hint, and the binary file picker. The Rust backend sets `Content-Type`/`Content-Length` correctly (boundary-aware for multipart) unless you explicitly override the header.
9. **Vault, SecretScrubber, Team Sharing & Git Status**:
   - Open **Vault & Env** to view/reveal/add local secrets (`DEMO_API_KEY` is pre-seeded), save environments, and switch the active environment.
   - Open the **Team Vault** tab to create/unlock/lock the encrypted `.radome/secrets.vault.enc` and manage shared secrets; use **Team Share** to export/import a team bundle (see `docs/TEAM_SHARING.md`; the demo workspace is inside a Git repo, so treat manual edits accordingly).
   - Open **AI**, paste the revealed `DEMO_API_KEY` into the prompt, and run **Step 1: Dry-Run Scrub Preview** to verify `SecretScrubber` redacts it before any send. (Ollama on the host is reachable from the container via `host.docker.internal:11434`.)
   - Open **Tools** to test OpenAPI linting, collection import, masked code snippets, and live **Git Status** on `/workspace`.

### Running the Headless `radome` CLI Inside Docker

```bash
# Run the full demo collection (including Rust assertions + QuickJS post-response scripts)
docker compose exec radome radome run /workspace/collections --env dev

# Send a single templated request using environments/dev.yaml
docker compose exec radome radome send "{{ env.BASE_URL }}/echo" --env dev --workspace /workspace

# Lint the demo OpenAPI 3.1 specification
docker compose exec radome radome lint /workspace/specs/openapi.yaml

# Export / import a team bundle (vault passphrase operations are desktop-only)
docker compose exec radome radome export-bundle --workspace /workspace --out /tmp/team-bundle.json
docker compose exec radome radome import-bundle --workspace /workspace --input /tmp/team-bundle.json --include-vault
# Add --include-vault to export and --overwrite-vault to import to embed/replace .radome/secrets.vault.enc

# Stop and remove containers
docker compose down
```

## Team Sharing

Radome has no sync server or account backend. Team/company sharing is Git-first:

- Commit workspace config (`.radome/workspace.yaml`, `.radome/settings.yaml`, `environments/*.yaml`, `collections/`, `specs/`) — never plaintext secrets.
- Keep shared secrets in the passphrase-encrypted team vault `.radome/secrets.vault.enc` (Argon2id 64 MiB / 3 / 4 + XChaCha20-Poly1305, DEK wrapped by a passphrase-derived KEK). The passphrase is never committed, logged, or stored in Git.
- Export/import a `radome-team-bundle` JSON via CLI (`radome export-bundle` / `radome import-bundle`) or the desktop Team Share UI (`export_team_bundle` / `import_team_bundle`) with explicit `includeVault` / `overwriteVault` semantics.
- Switch environments (`base` / `dev` / `staging` / `prod`) in the UI; the active environment persists in `.radome/settings.yaml`.

Full workflow, security caveats, rotation limits, and CLI vs desktop notes: **`docs/TEAM_SHARING.md`**.

## Browser UI Verification (Dev-Only Mock IPC)

The UI can be exercised in a normal browser without the Tauri runtime via the **dev-only** mock IPC:

```bash
pnpm -C apps/desktop install --frozen-lockfile
pnpm -C apps/desktop dev
# Open http://localhost:1420 (vite.config.ts: port 1420, strictPort)
# Mock IPC is enabled by default in dev without a Tauri runtime.
# Disable it with: VITE_RADOME_MOCK=0 pnpm -C apps/desktop dev
```

- Mock IPC is enabled **only** when `import.meta.env.DEV === true` AND no Tauri runtime is present (`window.__TAURI_INTERNALS__` and `window.__TAURI__` absent) AND `VITE_RADOME_MOCK` is not a falsy flag (`0` / `false` / `no` / `off`, trimmed, case-insensitive).
- Inside a Tauri runtime the real backend `invoke` is **always** used; `VITE_RADOME_MOCK=1` cannot force mock mode there.
- Production builds (`pnpm -C apps/desktop build`) use Tauri `invoke` only and contain zero mock code or fixtures (verified by `src/lib/prodBundle.test.ts`).
- Note: Vite dev mock IPC cannot render `radome-payload://` image responses; real image preview rendering is covered by the Docker stack (server bridge) and component tests.

## CI Summary (`.github/workflows/ci.yml`)

All actions are pinned to commit SHAs with version comments. Top-level workflow permission is `contents: read` (`security-audit` adds `checks: write` and `issues: write`).

| Job | Runner | Purpose |
| --- | --- | --- |
| `rust-check` | Ubuntu / macOS / Windows | Installs `pkg-config` + `libdbus-1-dev` on Linux, then `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace` |
| `desktop-frontend-check` | Ubuntu | pnpm 9 + Node 22, `pnpm -C apps/desktop install --frozen-lockfile`, `pnpm -C apps/desktop check` |
| `cargo-deny` | Ubuntu | Two `cargo deny check` steps using root `deny.toml`: root workspace and `--manifest-path apps/desktop/src-tauri/Cargo.toml` (`rust-version: "1.89"`) |
| `tauri-check` | Ubuntu / macOS / Windows | `cargo fmt --check`; Linux installs `pkg-config`, `libdbus-1-dev`, WebKitGTK/GTK dev deps; builds frontend; `cargo check --locked`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` |
| `security-audit` | Ubuntu | `rustsec/audit-check@v2` (SHA-pinned) |

Release packaging / installer builds and code signing are not part of the current CI workflow; see `docs/COMMERCIAL_READINESS.md`.

## License

Radome is dual-licensed under **Apache-2.0 OR MIT** (SPDX: `Apache-2.0 OR MIT`), matching the Cargo workspace, crate manifests, and `apps/desktop/package.json`:

- MIT License: [`LICENSE-MIT`](LICENSE-MIT)
- Apache License 2.0: [`LICENSE-APACHE`](LICENSE-APACHE)
- Copyright (c) 2026 y-mitsuyoshi

Third-party components and their licenses are listed in [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md) (generated from the Rust workspace lockfile, Tauri lockfile, and npm production dependencies; permissive licenses only, with an MPL-2.0 unmodified-use exception documented in `docs/DEPENDENCY_POLICY.md`). Attribution notices and publicly documented test vectors (RFC 4231, RFC 7636, AWS Signature Version 4 public example keys) are recorded in [`NOTICE`](NOTICE) and [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md).

You may choose either license at your option. Unless required by applicable law or agreed to in writing, software distributed under these licenses is provided on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.

## Trademarks & Non-Affiliation

Radome is an independent project and is not affiliated with, endorsed by, sponsored by, or otherwise associated with Kong Inc. (Insomnia), Postman, Inc., Bruno (usebruno), OpenAI, Anthropic, Google, Ollama, or any other third party. All third-party names, marks, and logos are the property of their respective owners and are used only for factual identification and compatibility/interoperability purposes. Use of these names does not imply endorsement, partnership, or sponsorship.

All third-party trademarks are the property of their respective owners. Radome is not affiliated with, endorsed by, or sponsored by Kong Inc./Insomnia, Postman, Bruno, OpenAI, Anthropic, Google, Ollama, or any other third party.

- Radome's own branding uses only the project name `Radome` and original SVG artwork; no third-party logos, brand images, or external web fonts are bundled.
- Third-party product names appear only as factual text labels for import compatibility (e.g., Postman Collection v2.1, Insomnia, Bruno, cURL, HAR, OpenAPI) and AI provider selection.
- Formal trademark clearance/search for the name "Radome" and for third-party nominative references, plus legal review, are external steps not claimed as completed here. See [`docs/LEGAL_COMPLIANCE.md`](docs/LEGAL_COMPLIANCE.md) and [`NOTICE`](NOTICE).

## Privacy & Security

- **Local-first, zero telemetry**: no account, no usage analytics, no crash reporting, no automatic external calls. External network traffic happens only when the user sends a request or explicitly approves a BYOK AI prompt (governed by `.radome/workspace.yaml` `ai_policy` and the Rust `SecretScrubber`). See [`PRIVACY.md`](PRIVACY.md).
- **Secrets**: plaintext secrets are never written to Git-managed files, frontend `localStorage`/`IndexedDB`, logs, or error messages. Use the OS keyring / local vault or the passphrase-encrypted team vault (`.radome/secrets.vault.enc`); see `docs/TEAM_SHARING.md`.
- **Defense in depth**: strict CSP, minimal Tauri capabilities, sandboxed HTML preview iframe, QuickJS sandbox, active-document Content-Type downgrade for raw payloads (HTML/SVG downgraded), path-traversal protections, and `--locked` builds with `cargo deny`.
- Vulnerability reporting, supported versions, and the security design overview: [`SECURITY.md`](SECURITY.md). Detailed legal/privacy notes: [`docs/LEGAL_COMPLIANCE.md`](docs/LEGAL_COMPLIANCE.md).

## Commercial Readiness

Commercial-use preparation is tracked honestly in [`docs/COMMERCIAL_READINESS.md`](docs/COMMERCIAL_READINESS.md):

- **In-repo artifacts**: dual license files with copyright notice, `NOTICE`, generated `THIRD_PARTY_LICENSES.md`, package/crate/Tauri metadata, `deny.toml` permissive-only policy with explicit denies, `SECURITY.md`, `PRIVACY.md`, `docs/LEGAL_COMPLIANCE.md`, `docs/DEPENDENCY_POLICY.md`, and the `scripts/commercial_audit.py --check` machine gate (license allowlist, metadata consistency, required legal notices, banned wording, asset/logo checks, demo-secret isolation).
- **Remaining external steps (not claimed complete)**: legal counsel review and contributor/licensing policy, formal trademark clearance, Windows Authenticode signing + timestamping, macOS Developer ID signing + notarization/stapling, Linux package signing / reproducible builds, release CI + installer packaging, signed updater key management, SBOM generation, export-control review, ongoing `pnpm audit`/advisory monitoring, and a published vulnerability-reporting channel.
- Dependency selection, versioning, and supply-chain policy: [`docs/DEPENDENCY_POLICY.md`](docs/DEPENDENCY_POLICY.md).

## Warranty Disclaimer

Radome is provided "AS IS", without warranty of any kind, express or implied, including but not limited to the warranties of merchantability, fitness for a particular purpose, title, and non-infringement, to the extent permitted by applicable law. See [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE) for the full license terms. Nothing in this repository or its documentation constitutes legal advice; consult qualified counsel for your jurisdiction and use case. Use Radome only against systems you are authorized to test.
