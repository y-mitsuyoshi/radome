# Radome

Fast, local-first, security-hardened cross-platform API client (Windows / macOS / Linux) built with **Rust + Tauri v2 + React + CodeMirror 6**, with privacy-preserving **BYOK AI** support.

- **App Identifier**: `dev.radome.app` / **CLI**: `radome`
- **Status**: Milestones 1–6 implemented across all 12 Rust workspace crates (including shared `radome-app-core`, headless browser bridge `radome-server`, and multi-protocol `radome-sandbox`), the Tauri v2 desktop backend (28 IPC commands), the React/TypeScript/CodeMirror 6 desktop UI, Docker Compose hands-on stack, and 3-OS CI + supply-chain checks.

## Documentation

- Product Requirements (PRD): `docs/PRD.md`
- Requirements, IDs & acceptance criteria: `docs/REQUIREMENTS.md`
- Technical Architecture & Design: `docs/ARCHITECTURE.md`
- Project Guardrails: `.agent/rules/guardrails.md`
- Initial Specification Prompt: `docs/ANTIGRAVITY_PROMPT.md`

## Repository Layout

```text
radome/
├── crates/                     # Cargo workspace members (12 crates)
│   ├── radome-core/            # .radome/ YAML (atomic LF/POSIX), 5-layer env stack, templates/DAG chaining, SQLite WAL+FTS5, RFC 6265 CookieJar, recursive collection loader
│   ├── radome-crypto/          # OS keyring, mutex-hardened Argon2id + XChaCha20-Poly1305 vault, Zeroize types & HMAC/SHA-256 helpers
│   ├── radome-protocols/       # Streaming HTTP/1.1+2 engine, cross-origin redirect header stripping (incl. 307/308 Content-Length), per-host TLS/mTLS & proxy/NO_PROXY, 256 KiB spill + O(1) seek, GraphQL, gRPC (protox + prost-reflect + tonic), WebSocket, SSE, trust-gated MCP (Streamable HTTP & stdio)
│   ├── radome-auth/            # Bearer/Basic, API Key, Digest (RFC 7616 SHA-256), Hawk, OAuth2 (PKCE/refresh/client-credentials/device/127.0.0.1 loopback), AWS SigV4, GCP JWT, HostTlsConfig
│   ├── radome-script/          # rquickjs (QuickJS-NG) sandbox (32 MiB mem / 256 KiB stack / 3s timeout / no host OS access), radome.*/pm.*/insomnia.* shims, declarative assertions, JSON Schema validator, structural JSON diff
│   ├── radome-mock/            # OpenAPI 3.0/3.1 linter, OpenAPI route generator, embedded axum mock server (path params, latency, bounded capture)
│   ├── radome-compat/          # cURL, Insomnia v4/v5, Postman v2.1, Bruno (.bru), OpenAPI 3, HAR 1.2 importers & shell-safe secret-masked code snippets (cURL/Rust/Go/TS/Python)
│   ├── radome-ai/              # Workspace AI policy (disabled/local_only/cloud_allowed), 4-stage SecretScrubber, compile-time ScrubbedPromptRequest, Schema-Only mode, redirect-blocking HttpAiProvider (OpenAI/OpenRouter/Anthropic/Gemini/Ollama/OpenAI-compatible)
│   ├── radome-app-core/        # Shared Tauri-free IPC core (`AppCoreState`, all 28 command handlers, payload spill/URI helpers) used by both `radome-desktop` and `radome-server`
│   ├── radome-server/          # Headless Axum web-bridge server serving unmodified `apps/desktop/dist` with runtime-only `window.__TAURI_INTERNALS__` shim & CSRF/token guards
│   ├── radome-sandbox/         # Local multi-protocol sandbox target (HTTP/GraphQL/SSE/gRPC/WebSocket) for zero-dependency hands-on testing
│   └── radome-cli/             # Headless `radome` CLI (`init`, `send`, `run` + JUnit/JSON + QuickJS/assertions, `import`, `snippet`, `lint`, `mock`)
├── docker/demo-workspace/      # Pre-seeded Git-tracked demo workspace (collections, environments, OpenAPI 3.1 spec, echo.proto)
├── Dockerfile                  # Multi-stage Node 22 + Rust + non-root Debian runtime image
├── docker-compose.yml          # One-command stack: Radome UI (`1420`) + OpenAPI Mock (`4010`) + Multi-protocol Sandbox (`4020-4022`)
├── apps/desktop/               # Tauri v2 + Vite + React 19 + TypeScript + CodeMirror 6 + Tailwind v4
│   ├── src/                    # Full M1–M6 IDE shell, pooled CM6, bounded-LRU virtualized viewer, multi-protocol consoles, Tools & BYOK AI scrubber preview drawers
│   └── src-tauri/              # radome-desktop crate (28 IPC commands, radome-payload:// line-range & ?raw=1 protocol, vault-wired SecretScrubber)
├── docs/                       # PRD, REQUIREMENTS, ARCHITECTURE, ANTIGRAVITY_PROMPT
├── .agent/rules/guardrails.md  # Security/performance invariants
├── .github/workflows/ci.yml    # 3-OS CI (5 SHA-pinned jobs)
├── deny.toml                   # cargo-deny policy
└── Cargo.toml / clippy.toml    # Workspace + lint configuration
```

`apps/desktop/src-tauri` is excluded from the root Cargo workspace so headless/WSL CI can build and test core crates without GTK/WebKitGTK; it has its own `Cargo.lock`, lints, and CI coverage in `tauri-check`.

## Prerequisites

- **Rust**: 1.89+ (edition 2024; both the workspace and `apps/desktop/src-tauri` manifest use `rust-version = "1.89"`; CI uses stable) with `rustfmt` and `clippy`
- **Node.js / pnpm**: Node.js 22, pnpm 9
- **Python 3** with PyYAML (optional, for config syntax checks)
- **Tauri crate check/test only**: Linux needs `pkg-config`, `libdbus-1-dev`, WebKitGTK 4.1 / GTK3 dev packages (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev`, `libayatana-appindicator3-dev`, `patchelf`, `libxdo-dev`, `libssl-dev`, etc. — see `ci.yml`); macOS needs Xcode command line tools; Windows needs WebView2 + MSVC build tools
- **Optional tools**: `cargo-deny` (for supply-chain checks)

## Verification Commands

```bash
# Rust workspace (fmt / clippy / tests / release build)
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace

# 100 MiB streaming spill & O(1) line-range seek stress test (ignored by default)
cargo test --locked -p radome-protocols --test large_payload_stress -- --ignored --nocapture

# Desktop frontend (tsc --noEmit + vitest run + vite build)
pnpm -C apps/desktop install --frozen-lockfile
pnpm -C apps/desktop check

# Tauri crate (requires Tauri system libs; CI tauri-check covers 3-OS fmt/check/clippy/test)
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
pnpm -C apps/desktop build   # required before cargo check (frontendDist ../dist)
cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# Dependency policy (advisories / bans / licenses / sources) for both manifests
cargo deny --color never --locked check
cargo deny --color never --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check

# CLI smoke test
./target/release/radome --help
```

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
| `sandbox` (HTTP/GQL/SSE) | `http://127.0.0.1:4020` | `http://sandbox:4020` | `/echo`, `/redirect-strip`, `/large` (>320 KiB spill), `/html`, `/status/{code}`, `/graphql`, `/sse`, `/healthz` |
| `sandbox` (gRPC) | `http://127.0.0.1:4021` | `http://sandbox:4021` | Tonic gRPC `radome.sandbox.v1.EchoService/Echo` matching `/workspace/protos/echo.proto` |
| `sandbox` (WebSocket) | `ws://127.0.0.1:4022` | `ws://sandbox:4022` | `tokio-tungstenite` text & binary echo server |

### Hands-On Demo Walkthrough

1. Open **http://127.0.0.1:1420** in your browser. The pre-seeded `/workspace` demo collections and a sample vault secret (`DEMO_API_KEY`) load automatically.
2. **HTTP Echo & Assertions**: Click **Sandbox Live Targets -> Echo POST (JSON)** and press **Send** (`Ctrl/Cmd+Enter`). Inspect status, JSON body, headers, and timing waterfall.
3. **256 KiB Spill & Virtualized Range IPC**: Click **Large 320 KiB Spill Test** (`GET http://sandbox:4020/large`) and send. Verify the badge shows `Spilled (Range IPC)` and scroll smoothly through 3,200 lines fetched on demand via binary `read_payload_lines`.
4. **Sandboxed HTML Preview**: Click **HTML Sandbox Preview Test** (`GET http://sandbox:4020/html`), switch response view to **HTML**, and verify `<iframe sandbox="">` blocks the inline `<script>` (`Script status: BLOCKED (safe)`).
5. **Cross-Origin Redirect Auth Stripping**: Click **Redirect Auth Strip Test (302)** (`GET http://sandbox:4020/redirect-strip`). `sandbox` redirects (`302`) to `http://sandbox-alt:4020/echo`; inspect the returned `headers` JSON to confirm `authorization` and `cookie` were stripped by `radome-protocols`.
6. **Multi-Protocol Consoles**:
   - **GraphQL**: Endpoint `http://sandbox:4020/graphql` -> click **Introspect**, then run `query { hello items { id name tag } }`.
   - **gRPC**: Endpoint `http://sandbox:4021`, Proto path `/workspace/protos/echo.proto`, Service `radome.sandbox.v1.EchoService`, Method `Echo`, Payload `{"message":"hello","count":21,"tags":["docker"]}`.
   - **WebSocket**: Connect to `ws://sandbox:4022/ws` and send text or binary frames.
   - **SSE**: Connect to `http://sandbox:4020/sse` to stream 5 events and test the LLM delta chunk combiner.
7. **Vault, SecretScrubber & Git Status**:
   - Open **Vault & Env** to view/reveal/add secrets (`DEMO_API_KEY` is pre-seeded).
   - Open **AI**, paste the revealed `DEMO_API_KEY` into the prompt, and run **Step 1: Dry-Run Scrub Preview** to verify `SecretScrubber` redacts it before any send. (Ollama on the host is reachable from the container via `host.docker.internal:11434`.)
   - Open **Tools** to test OpenAPI linting, collection import, and live **Git Status** on `/workspace`.

### Running the Headless `radome` CLI Inside Docker

```bash
# Run the full demo collection (including Rust assertions + QuickJS post-response scripts)
docker compose exec radome radome run /workspace/collections --env docker

# Send a single templated request using environments/docker.yaml
docker compose exec radome radome send "{{ env.BASE_URL }}/echo" --env docker --workspace /workspace

# Lint the demo OpenAPI 3.1 specification
docker compose exec radome radome lint /workspace/specs/openapi.yaml

# Stop and remove containers
docker compose down
```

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

## CI Summary (`.github/workflows/ci.yml`)

All actions are pinned to commit SHAs with version comments. Top-level workflow permission is `contents: read` (`security-audit` adds `checks: write` and `issues: write`).

| Job | Runner | Purpose |
| --- | --- | --- |
| `rust-check` | Ubuntu / macOS / Windows | Installs `pkg-config` + `libdbus-1-dev` on Linux, then `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace` |
| `desktop-frontend-check` | Ubuntu | pnpm 9 + Node 22, `pnpm -C apps/desktop install --frozen-lockfile`, `pnpm -C apps/desktop check` |
| `cargo-deny` | Ubuntu | Two `cargo deny check` steps using root `deny.toml`: root workspace and `--manifest-path apps/desktop/src-tauri/Cargo.toml` (`rust-version: "1.89"`) |
| `tauri-check` | Ubuntu / macOS / Windows | `cargo fmt --check`; Linux installs `pkg-config`, `libdbus-1-dev`, WebKitGTK/GTK dev deps; builds frontend; `cargo check --locked`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` |
| `security-audit` | Ubuntu | `rustsec/audit-check@v2` (SHA-pinned) |
