# Radome

Fast, local-first, security-hardened cross-platform API client (Windows / macOS / Linux) built with **Rust + Tauri v2 + React + CodeMirror 6**, with privacy-preserving **BYOK AI** support.

- **App Identifier**: `dev.radome.app` / **CLI**: `radome`
- **Status**: Milestones 1–6 implemented across all 12 Rust workspace crates (including shared `radome-app-core`, headless browser bridge `radome-server` with startup workspace registry/restore and HTTP IPC workspace switching, and multi-protocol `radome-sandbox`), the Tauri v2 desktop backend (69 IPC commands, including multi-workspace switcher/recent registry, workspace manager/templates and workspace export), the React/TypeScript/CodeMirror 6 desktop UI (en/ja i18n, migration wizard, Collection Runner, dark/light theme, multi-workspace sidebar, raised UI/editor typography), Docker Compose hands-on stack with persistent workspace/config volumes, and 3-OS CI + supply-chain checks. V3 adds a workspace manager with templates, folder settings, global variables, saved response examples, JSON tree viewer, network console, data-driven collection runner, workspace exports (Insomnia v4/Postman v2.1/OpenAPI 3.1/HAR 1.2) and OpenAPI bidirectional sync; see `docs/WORKSPACES.md` for workspace details and `docs/PARITY_AUDIT.md` for the authoritative parity status.

## Documentation

- Product Requirements (PRD): `docs/PRD.md`
- Requirements, IDs & acceptance criteria: `docs/REQUIREMENTS.md`
- Technical Architecture & Design: `docs/ARCHITECTURE.md`
- Project Guardrails: `.agent/rules/guardrails.md`
- Initial Specification Prompt: `docs/ANTIGRAVITY_PROMPT.md`
- Documentation & Compliance: [LEGAL.md](LEGAL.md), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), [PRIVACY.md](PRIVACY.md), [SECURITY.md](SECURITY.md), [docs/LEGAL_COMPLIANCE.md](docs/LEGAL_COMPLIANCE.md), [docs/COMMERCIAL_READINESS.md](docs/COMMERCIAL_READINESS.md), [docs/DEPENDENCY_POLICY.md](docs/DEPENDENCY_POLICY.md), [docs/TEAM_SHARING.md](docs/TEAM_SHARING.md), [docs/WORKSPACES.md](docs/WORKSPACES.md), [docs/PARITY_AUDIT.md](docs/PARITY_AUDIT.md)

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
│   ├── radome-compat/          # Insomnia v4/v5, Postman v2.1 + Env, Bruno (.bru), OpenAPI 3.x, HAR 1.2 import + Insomnia v4/Postman v2.1/OpenAPI 3.1/HAR 1.2 exporters, cURL, and shell-safe secret-masked snippets (cURL/Rust/Go/TS/Python/Swift/Kotlin)
│   ├── radome-ai/              # Workspace AI policy (disabled/local_only/cloud_allowed), 4-stage SecretScrubber, compile-time ScrubbedPromptRequest, Schema-Only mode, redirect-blocking HttpAiProvider (OpenAI/OpenRouter/Anthropic/Gemini/Ollama/OpenAI-compatible)
│   ├── radome-app-core/        # Shared Tauri-free IPC core (`AppCoreState`, full command suite, encrypted vault, team bundles, workspace/collaboration ops, global variables, export/OpenAPI sync, migration wizard, cookie jar, data-driven collection runner, payload spill/URI helpers)
│   ├── radome-server/          # Headless Axum web-bridge server serving unmodified `apps/desktop/dist` (incl. brand icons) with runtime-only `window.__TAURI_INTERNALS__` shim, CSRF/token guards, and startup workspace registry + last-active restore
│   ├── radome-sandbox/         # Local multi-protocol sandbox target (HTTP/GraphQL/SSE/gRPC/WebSocket, 11 image formats, multipart/binary/XML/form, Basic/Bearer/Digest auth, Cookies)
│   └── radome-cli/             # Headless `radome` CLI (`init`, `send`, `run` + JUnit/JSON + QuickJS/assertions, `vault`, `bundle`, `migrate`, `import`, `snippet`, `lint`, `mock`)
├── docker/demo-workspace/      # Pre-seeded Git-tracked demo workspace (.radome/team-policy.yaml, base/sandbox/production envs, collections, Insomnia/Postman samples, OpenAPI 3.1 spec, echo.proto)
├── Dockerfile                  # Multi-stage Node 22 + Rust + non-root Debian runtime image (creates /home/radome/.config/radome for the workspace registry)
├── docker-compose.yml          # One-command stack: Radome UI (`1420`) + OpenAPI Mock (`4010`) + Multi-protocol Sandbox (`4020-4022`), with named volumes radome-workspace (`/workspace`) and radome-config (`/home/radome/.config/radome`)
├── apps/desktop/               # Tauri v2 + Vite + React 19 + TypeScript + CodeMirror 6 + Tailwind v4
│   ├── src/                    # Full M1–M6 IDE shell, pooled CM6, bounded-LRU virtualized viewer, Workspace Manager, Folder Settings, JSON Tree viewer, Network Console, multi-protocol consoles, Tools & BYOK AI scrubber preview drawers
│   └── src-tauri/              # radome-desktop crate (69 IPC commands, radome-payload:// line-range & ?raw=1 protocol, vault-wired SecretScrubber)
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

> **Workspace persistence**: the `radome` service mounts named volumes `radome-workspace:/workspace` and `radome-config:/home/radome/.config/radome`, so workspaces under `/workspace` and the workspace registry (`/home/radome/.config/radome/workspaces.json`) survive `docker compose up -d --build` and container recreation. Fresh named volumes are seeded from the image (demo workspace + `/home/radome/.config/radome` owned by `radome`). To reset persisted data deliberately, run `docker compose down -v` — **warning: this deletes saved workspaces and config**.

> **Windows / WSL2 Note**: If Docker Desktop WSL integration is disabled in your distro, run `docker` and `docker compose` commands from **Windows PowerShell** inside the repository directory (for example `\\wsl.localhost\Ubuntu-24.04\home\<user>\projects\radome`), rather than inside `wsl`.

### Exposed Services (Host Loopback Only)

| Service | Host URL | Internal Docker URL | Purpose |
| --- | --- | --- | --- |
| `radome` | `http://127.0.0.1:1420` | `http://radome:1420` | Production React/CM6 UI + real Rust IPC bridge (`/__radome_ipc/*`, `/__radome_payload/*`, `/healthz`) |
| `mock` | `http://127.0.0.1:4010` | `http://mock:4010` | `radome mock` serving `/workspace/specs/openapi.yaml` (`/v1/health`, `/v1/users`, `/v1/orders`) |
| `sandbox` (HTTP/GQL/SSE) | `http://127.0.0.1:4020` | `http://sandbox:4020` | `/echo`, `/redirect-strip`, `/large` (>320 KiB spill), `/html`, `/image/{ext}` (11 formats), `/upload` (multipart), `/binary` (up to 16 MiB), `/xml`, `/form`, `/auth/{basic,bearer,digest}`, `/cookies/{set,echo}`, `/status/{code}`, `/graphql`, `/sse`, `/healthz` |
| `sandbox` (gRPC) | `http://127.0.0.1:4021` | `http://sandbox:4021` | Tonic gRPC `radome.sandbox.v1.EchoService/Echo` matching `/workspace/protos/echo.proto` |
| `sandbox` (WebSocket) | `ws://127.0.0.1:4022` | `ws://sandbox:4022` | `tokio-tungstenite` text & binary echo server |

### Hands-On Demo Walkthrough

1. **Launch & Splash Screen**: Open **http://127.0.0.1:1420** in your browser. Radome displays the unified brand splash screen and loads `/workspace` (or the last active workspace restored from the persisted registry) with `.radome/team-policy.yaml`, `base`/`sandbox`/`production` environments, ready-to-click collections, and a pre-seeded vault secret (`DEMO_API_KEY`).
2. **HTTP Echo, Multi-Request Tabs & Assertions**: Click **Sandbox Live Targets -> Echo POST (JSON)** and press **Send** (`Ctrl/Cmd+Enter`). Open additional requests in tabs, switch between them, edit and save (`Ctrl/Cmd+S`), or paste any `curl ...` command directly into the URL bar to auto-import.
3. **256 KiB Spill & Virtualized Range IPC**: Click **Large 320 KiB Spill Test** (`GET http://sandbox:4020/large`) and send. Verify the badge shows `Spilled (Range IPC)` and scroll smoothly through 3,200 lines fetched on demand via binary `read_payload_lines`.
4. **Image Previews (11 Formats) & SVG/HTML Sandbox Isolation**:
   - Open **Image Previews & Sandbox**:
     - `01_png_preview` (`GET http://sandbox:4020/image/png`) and `02_webp_preview` (`GET http://sandbox:4020/image/webp`) render directly in the **Image** tab (with zoom, dimensions, format/size badges, and Download). You can also test `jpg`, `jpeg`, `gif`, `avif`, `bmp`, and `ico` via `/image/{ext}`.
     - `03_svg_sandbox` (`GET http://sandbox:4020/image/svg`) and **HTML Sandbox Preview Test** (`GET http://sandbox:4020/html`) render strictly inside `<iframe sandbox="">` — verify inline `<script>` tags are blocked (`Script: BLOCKED (safe)`).
     - Test non-browser-native formats (`GET http://sandbox:4020/image/tiff` and `GET http://sandbox:4020/image/heic`) to see the metadata + Download fallback card.
5. **Native App Uploads & Body Formats (`form`, `multipart`, `binary`, `xml`)**:
   - Open **Body Formats & Native Uploads**:
     - `01_form_urlencoded` (`POST http://sandbox:4020/form`): sends `application/x-www-form-urlencoded` and echoes parsed fields.
     - `02_xml_soap` (`POST http://sandbox:4020/xml`): sends a SOAP XML envelope, echoes well-formed `application/xml`, and lets you test XML pretty-printing and **XPath** filtering (e.g. `/response/status`).
     - `03_native_binary_upload` (`POST http://sandbox:4020/binary`): demonstrates native iOS/mobile headers (`User-Agent`, `X-Device-Id`, `X-App-Version`, `X-Platform`). Switch to the **Binary** body tab to attach any local image/file (up to 16 MiB) and inspect returned `sha256` and magic-byte `detected_format`.
     - Switch to `POST http://sandbox:4020/upload` with **Multipart** body mode to mix text fields and real file uploads (`png`/`jpg`/`webp`/etc.) and verify per-part `filename`, `content_type`, `size_bytes`, `sha256`, and `preview_text`.
6. **Auth Schemes & Cookie Jar Round-Trip**:
   - Open **Auth Verification (Basic / Bearer / Digest)**:
     - `01_basic_auth` (`GET http://sandbox:4020/auth/basic`): verifies `demo:secret` (`Basic ZGVtbzpzZWNyZXQ=`).
     - `02_bearer_secret` (`GET http://sandbox:4020/auth/bearer`): expands `{{ secret.DEMO_API_KEY }}` from the Vault and returns only a masked token prefix.
     - `03_digest_auth` (`GET http://sandbox:4020/auth/digest`): select **Auth -> Digest** (`demo` / `secret`) and Send to complete the RFC 7616 SHA-256 `401` challenge -> authenticated `200` flow.
   - Open **Cookie Jar Round-Trip**: send `01_set_cookie` (`GET http://sandbox:4020/cookies/set`), inspect the **Cookies** tab (`radome_sid=demo_session_42`), then send `02_echo_cookie` (`GET http://sandbox:4020/cookies/echo`) to verify automatic Cookie Jar attachment.
   - Click **Redirect Auth Strip Test (302)** (`GET http://sandbox:4020/redirect-strip`) to verify cross-origin redirects (`sandbox` -> `sandbox-alt`) strip `Authorization` and `Cookie`.
7. **Encrypted Vault, Production Guard & Team/Company Sharing**:
   - Switch the active environment to **production** (`environments/production.yaml`, referencing `$secret:PROD_API_TOKEN`) to trigger the rose-red **PRODUCTION ENVIRONMENT** warning banner and mutating-request confirmation modal enforced by `.radome/team-policy.yaml`.
   - Open **Vault & Env -> Encrypted Vault** to initialize/unlock `.radome/secrets.vault.enc` (Argon2id + XChaCha20-Poly1305), store/reveal secrets, rotate the passphrase, or lock the vault.
   - Open **Vault & Env -> Team & Company Sharing** to edit `.radome/team-policy.yaml` and export/import a **Team Bundle** (with zero plaintext secrets; optional encrypted `.radome/secrets.vault.enc` inclusion).
8. **1-Click Insomnia & Postman Migration Wizard**:
   - Click **Migrate** in the header or sidebar and drop any sample file from `docker/demo-workspace/samples/`:
     - `sample_insomnia_v4.json` (folders, Bearer/Basic auth, `{{ _.base_url }}` templates, environments with secret tokens, scripts)
     - `sample_postman_v21.json` (nested folders, `{{baseUrl}}` / `{{$guid}}`, auth, form-urlencoded & JSON bodies, `pm.test(...)`)
     - `sample_postman_env.json` (environment variables with `type: "secret"` auto-detected for Vault storage)
   - Review the dry-run preview (detected secrets are masked and converted to `{{ secret.* }}`) and click **Migrate into Workspace**.
9. **Multi-Protocol Consoles, Collection Runner & AI Scrubber**:
   - **GraphQL**: `http://sandbox:4020/graphql` -> **Introspect** -> `query { hello items { id name tag } }`.
   - **gRPC**: `http://sandbox:4021`, Proto `/workspace/protos/echo.proto`, Service `radome.sandbox.v1.EchoService`, Method `Echo`, Payload `{"message":"hello","count":21,"tags":["docker"]}`.
   - **WebSocket**: `ws://sandbox:4022/ws` text/binary echo; **SSE**: `http://sandbox:4020/sse` 5-event LLM delta stream.
   - **AI Scrubber**: open **AI**, paste a revealed secret, and run **Step 1: Dry-Run Scrub Preview** to verify `SecretScrubber` redacts it before any send (host Ollama is reachable at `host.docker.internal:11434`).
   - **Tools**: generate secret-masked snippets (cURL, Rust, Go, TypeScript, Python, **Swift `URLSession`**, **Kotlin `OkHttp`**), lint OpenAPI specs, run collections, and inspect Git status on `/workspace`.
10. **Multi-Workspace Switching (Browser/Docker)**: Open the sidebar **Workspaces ▾** switcher. `radome-server` configures the workspace registry at startup (`/home/radome/.config/radome/workspaces.json` in the Docker image) and restores the last active workspace; the switcher lists all saved workspaces just like the Tauri app. Choose **New workspace…** (the form starts empty and submit stays disabled until a non-blank path is entered), enter a path under `/workspace` such as `./my-workspace` (or `/workspace/my-workspace`), and click **Initialize**. Previous workspaces remain selectable in the list; **×** only forgets a non-active entry from the list (files stay on disk), and the active entry cannot be removed. Initializing a path that already contains `.radome/workspace.yaml` is rejected with an "already exists … open it instead" error; a blank name defaults to `Radome Workspace`. **Browse…** is a native Tauri dialog and is a no-op in the browser — type the path manually. Create workspaces under `/workspace` so they live on the persisted `radome-workspace` volume. See `docs/WORKSPACES.md` for full details.
11. **Workspace Manager, Templates & Global Variables**: Open **Workspaces ▾ → Manage workspace…** to launch the **Workspace Manager** modal. The **Active Workspace** tab edits the active workspace name, description, and AI policy (`update_workspace_config`) and exports the active workspace inline as Insomnia v4 / Postman v2.1 / OpenAPI 3.1 / HAR 1.2; **Create New** initializes a workspace from the `empty` / `rest` / `graphql` / `sandbox` starter template (`init_workspace_with_template`); **Open Existing** opens an existing path; **Saved** lists, opens, and removes non-active registry entries. Global variables are edited in **Vault & Env → Global** and persisted to `global-env.yaml` next to the workspace registry (`RADOME_GLOBAL_ENV_PATH` overrides the path; `/home/radome/.config/radome/global-env.yaml` in Docker), with precedence `Global < base < sub-env < folder < runtime`. See `docs/WORKSPACES.md` for details.

### Running the Headless `radome` CLI Inside Docker

```bash
# Run the full demo collection (including Rust assertions + QuickJS post-response scripts)
docker compose exec radome radome run /workspace/collections --env sandbox

# Send a single templated request using environments/sandbox.yaml
docker compose exec radome radome send "{{ env.BASE_URL }}/echo" --env sandbox --workspace /workspace

# Dry-run 1-click migration of a sample Postman v2.1 collection
docker compose exec radome radome migrate /workspace/samples/sample_postman_v21.json --workspace /workspace --dry-run

# Export a zero-plaintext team bundle from the demo workspace
docker compose exec radome radome bundle export --workspace /workspace --output /tmp/radome-team-bundle.json

# Lint the demo OpenAPI 3.1 specification
docker compose exec radome radome lint /workspace/specs/openapi.yaml

# Stop and remove containers (named volumes and saved workspaces/config are kept)
docker compose down

# Deliberately reset saved workspaces/config (deletes the named volumes)
# docker compose down -v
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
- UI typography was raised overall (~1–2 px): arbitrary 9/10/11 px → 11/12/13 px; Tailwind `text-xs`/`text-sm`/`text-base` → 13/15/17 px; CodeMirror editor 13 → 14 px. The workspace switcher action buttons stack vertically to fit the larger en/ja labels.

## CI Summary (`.github/workflows/ci.yml`)

All actions are pinned to commit SHAs with version comments. Top-level workflow permission is `contents: read` (`security-audit` adds `checks: write` and `issues: write`).

| Job | Runner | Purpose |
| --- | --- | --- |
| `rust-check` | Ubuntu / macOS / Windows | Installs `pkg-config` + `libdbus-1-dev` on Linux, then `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace` |
| `desktop-frontend-check` | Ubuntu | pnpm 9 + Node 22, `pnpm -C apps/desktop install --frozen-lockfile`, `pnpm -C apps/desktop check` |
| `cargo-deny` | Ubuntu | Two `cargo deny check` steps using root `deny.toml`: root workspace and `--manifest-path apps/desktop/src-tauri/Cargo.toml` (`rust-version: "1.89"`) |
| `tauri-check` | Ubuntu / macOS / Windows | `cargo fmt --check`; Linux installs `pkg-config`, `libdbus-1-dev`, WebKitGTK/GTK dev deps; builds frontend; `cargo check --locked`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` |
| `security-audit` | Ubuntu | `rustsec/audit-check@v2` (SHA-pinned) |

## License, Third-Party Notices & Trademark Disclaimer

- **Dual License**: Radome is dual-licensed under the **MIT License** ([LICENSE-MIT](LICENSE-MIT)) or the **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE)), at your option, permitting both open-source and commercial use.
- **Third-Party Notices**: Full attribution and commercial-license compliance inventory for Rust crates, Tauri dependencies, npm packages, and Docker runtime components are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
- **Legal, Privacy & Export Compliance**: See [LEGAL.md](LEGAL.md) for trademark notices, local-first privacy posture, cryptographic export-compliance notes, and authorized-use guidelines.
- **Trademark Disclaimer**: Radome is an independent project and is **not affiliated with, sponsored by, or endorsed by** Kong Inc. (Insomnia), Postman, Inc. (Postman), Bruno, OpenAI, Anthropic, Google, Amazon Web Services (AWS), Microsoft, Apple, Ollama, or any other third-party provider mentioned in this repository. All product names, logos, and trademarks are the property of their respective owners and are referenced strictly for nominative format-compatibility and interoperability descriptions.
