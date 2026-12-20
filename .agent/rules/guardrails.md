# Project Guardrails: radome (Cross-Platform API Client)

## 1. Rust & Tauri v2 Safety Rules
- Workspace MSRV is Rust 1.89 (edition 2024); the excluded `apps/desktop/src-tauri` manifest is also 1.89. Production crates (`crates/*`, `apps/desktop/src-tauri`) MUST NOT use `.unwrap()` or `.expect()` on runtime/user inputs. Return typed errors via `thiserror` and map cleanly at the Tauri command boundary.
- NEVER serialize HTTP/gRPC/WebSocket response bodies larger than 256 KiB as JSON strings over standard Tauri `invoke`. Spill above 256 KiB to app-private storage (Tauri `app_cache_dir()/payload-spill`, Unix file `0600`, private spill dir `0700` rejecting symlinks/non-dirs; delete partial files on error and stale `payload_*.bin` at Tauri startup) and stream via raw binary `tauri::ipc::Response` or `radome-payload://`. Cap range reads at `MAX_LINES_PER_READ = 2000` (shared `radome_protocols::MAX_LINES_PER_READ`) and `MAX_RANGE_BYTES = 4 MiB`; cap retained executions at `MAX_RETAINED_EXECUTIONS = 16` (FIFO + evicted spill cleanup); cap IPC requests at 16 MiB body / 256 headers.
- All cryptographic keys, decrypted secrets, OAuth tokens, and BYOK AI API keys held in memory MUST be wrapped in `zeroize::Zeroizing` and wiped on drop. Vault KDF params MUST stay within `memory_kib` 8..=262_144, `iterations` 1..=16, `parallelism` 1..=8 (validated on create and load; atomic `0600` save).
- NEVER write raw secrets, OAuth tokens, Cookie values, or BYOK AI keys into Git-tracked workspace files, logs, crash dumps, or frontend `localStorage` / `IndexedDB`.

## 2. Security & Sandboxing Invariants
- Pre/Post-request scripts MUST execute strictly inside the isolated QuickJS (`rquickjs`) sandbox with explicit memory limits (default 32 MiB) and CPU execution timeouts (default 3,000 ms). Host filesystem, shell, process env, and raw sockets MUST NOT be exposed to scripts.
- Cross-origin HTTP redirects MUST strip `Authorization`, `Proxy-Authorization`, `Cookie`, `Host`, `X-Api-Key`, and `Content-Length` when `(scheme, host, effective port)` changes. 301..303 non-GET/HEAD conversion to GET drops the body and removes `Content-Length`/`Content-Type`; 307/308 preserve method/body; non-http(s) schemes are rejected. TLS verification bypass is forbidden globally; only explicit per-host/per-environment opt-in with a persistent warning badge is allowed.
- Outbound BYOK AI prompts MUST pass through `radome_ai::SecretScrubber` before transmission (only `ScrubbedPromptRequest`, which is not Serialize/Deserialize, is sendable); workspace `ai_policy` (`disabled` / `local_only` / `cloud_allowed`) is enforced in the Rust core. Direct HTTP calls from the frontend WebView to external AI APIs are FORBIDDEN; all AI traffic routes through the Rust core.
- HTML response previews MUST render inside `<iframe sandbox="">` without `allow-scripts` or `allow-same-origin`.
- MCP `stdio` servers (which spawn local OS child processes) MUST NOT auto-start on workspace open without an explicit user trust approval keyed to the command hash.
- Preserve the Tauri security baseline: `withGlobalTauri: false`, strict CSP (`connect-src` restricted to self/IPC/`radome-payload`), `freezePrototype: true`, `dangerousDisableAssetCspModification: false`, and minimal capabilities (no shell execute, no broad fs permissions). Payload responses MUST set `Cache-Control: no-store` and `X-Content-Type-Options: nosniff`.

## 3. Cross-Platform & Performance Discipline
- Every feature MUST compile and function on Windows (x64/ARM64), macOS (Universal), and Linux (x64/ARM64, X11 & Wayland).
- Git-tracked YAML/DSL files MUST always be written with UTF-8 encoding, `\n` (LF) line endings (even on Windows), POSIX relative paths (`/`), and deterministic key ordering to prevent spurious Git diffs across OSes.
- Frontend UI MUST NOT mount heavy CodeMirror 6 instances for every single-line header/query row; reuse a pooled CodeMirror 6 editor for body/script panes and lightweight custom virtualized inputs for key-value tables. Viewer page cache stays bounded (`MAX_CACHED_PAGES = 24`, required/visible pages protected).

## 4. Dev-Only Mock IPC Gate
- Frontend mock IPC MAY be used ONLY when `import.meta.env.DEV === true` AND no Tauri runtime is present (`window.__TAURI_INTERNALS__` and `window.__TAURI__` absent) AND `VITE_RADOME_MOCK` is not a falsy flag (`0`/`false`/`no`/`off`, trimmed, case-insensitive). A Tauri runtime ALWAYS uses real `invoke` (the flag cannot force mock inside Tauri).
- Production builds (`pnpm -C apps/desktop build`) MUST use Tauri `invoke` only and MUST NOT include mock branches or fixtures. Mock code must never perform external HTTP or persist secrets.

## 5. Execution & Verification Protocol
- Work strictly one Milestone (or sub-task) at a time.
- NEVER weaken or delete tests: do not delete or skip existing tests/assertions, do not weaken lints, and do not fake passes with hard-coded results. The 100 MiB stress test stays `#[ignore]` and is run explicitly.
- Documentation and reports MUST NOT claim unverified results; record commands, exit codes, and limitations, and label point-in-time snapshots as such. Do not commit/push or deploy to production unless explicitly instructed.
- Before marking any milestone complete, run:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
  - `cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture` (if resources allow; otherwise document why)
  - `pnpm -C apps/desktop check` (typecheck + vitest + build; no ESLint)
  - `cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check`
  - `cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` (if Tauri system libs are available; otherwise rely on the CI `tauri-check` job)
  - `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib` (Linux with GTK/WebKitGTK dev deps; run in CI `tauri-check`)
  - `cargo deny --color never --locked check` and `cargo deny --color never --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check` (if cargo-deny is available)
