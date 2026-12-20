# Radome

Fast, local-first, security-hardened cross-platform API client (Windows / macOS / Linux) built with **Rust + Tauri v2 + React + CodeMirror 6**, with privacy-preserving **BYOK AI** support.

- **App Identifier**: `dev.radome.app` / **CLI**: `radome`
- **Status**: Milestones 1–6 implemented across all 9 Rust workspace crates, the Tauri v2 desktop backend (28 IPC commands), the React/TypeScript/CodeMirror 6 desktop UI, and 3-OS CI + supply-chain checks.

## Documentation

- Product Requirements (PRD): `docs/PRD.md`
- Requirements, IDs & acceptance criteria: `docs/REQUIREMENTS.md`
- Technical Architecture & Design: `docs/ARCHITECTURE.md`
- Project Guardrails: `.agent/rules/guardrails.md`
- Initial Specification Prompt: `docs/ANTIGRAVITY_PROMPT.md`

## Repository Layout

```text
radome/
├── crates/                     # Cargo workspace members (9 crates)
│   ├── radome-core/            # .radome/ YAML (atomic LF/POSIX), 5-layer env stack, templates/DAG chaining, SQLite WAL+FTS5, RFC 6265 CookieJar, recursive collection loader
│   ├── radome-crypto/          # OS keyring, mutex-hardened Argon2id + XChaCha20-Poly1305 vault, Zeroize types & HMAC/SHA-256 helpers
│   ├── radome-protocols/       # Streaming HTTP/1.1+2 engine, cross-origin redirect header stripping (incl. 307/308 Content-Length), per-host TLS/mTLS & proxy/NO_PROXY, 256 KiB spill + O(1) seek, GraphQL, gRPC (protox + prost-reflect + tonic), WebSocket, SSE, trust-gated MCP (Streamable HTTP & stdio)
│   ├── radome-auth/            # Bearer/Basic, API Key, Digest (RFC 7616 SHA-256), Hawk, OAuth2 (PKCE/refresh/client-credentials/device/127.0.0.1 loopback), AWS SigV4, GCP JWT, HostTlsConfig
│   ├── radome-script/          # rquickjs (QuickJS-NG) sandbox (32 MiB mem / 256 KiB stack / 3s timeout / no host OS access), radome.*/pm.*/insomnia.* shims, declarative assertions, JSON Schema validator, structural JSON diff
│   ├── radome-mock/            # OpenAPI 3.0/3.1 linter, OpenAPI route generator, embedded axum mock server (path params, latency, bounded capture)
│   ├── radome-compat/          # cURL, Insomnia v4/v5, Postman v2.1, Bruno (.bru), OpenAPI 3, HAR 1.2 importers & shell-safe secret-masked code snippets (cURL/Rust/Go/TS/Python)
│   ├── radome-ai/              # Workspace AI policy (disabled/local_only/cloud_allowed), 4-stage SecretScrubber, compile-time ScrubbedPromptRequest, Schema-Only mode, redirect-blocking HttpAiProvider (OpenAI/OpenRouter/Anthropic/Gemini/Ollama/OpenAI-compatible)
│   └── radome-cli/             # Headless `radome` CLI (`init`, `send`, `run` + JUnit/JSON + QuickJS/assertions, `import`, `snippet`, `lint`, `mock`)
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
