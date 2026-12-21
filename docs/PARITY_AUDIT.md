# Feature Parity Audit

Honest audit of capabilities on the `integration/m7-green` release line for
teams evaluating migration from other API clients. Status values:
**Implemented**, **Partial**, **Planned**, **Report-only** (not a feature).
Third-party product names are used only to describe factual import-format and
protocol interoperability (Radome is not affiliated with those vendors).

## 1. Request Authoring & Protocols

| Capability | Status | Evidence / Notes |
| --- | --- | --- |
| HTTP core (methods, headers, query/path params, redirects with cross-origin auth/cookie stripping, gzip/brotli/zstd, proxy/NO_PROXY, per-host TLS/mTLS/custom CA, host-scoped skip-verify) | Implemented | `radome-protocols`; `HostTlsConfig`; TLS section in `RequestPane.tsx` |
| Body modes: JSON, XML (incl. SOAP content-type helpers), raw, form-urlencoded | Implemented | `build_request_body` in `apps/desktop/.../radome-app-core/src/lib.rs`; defaults to correct Content-Type |
| Multipart: text fields + file parts (`filePath` or base64), drag/drop, thumbnails, MIME/magic-byte detection | Implemented | `MultipartPart`; `media.rs`; `RequestPane.tsx`; total body cap 16 MiB (`MAX_REQUEST_BODY_BYTES`) |
| Binary upload (base64 or local file path, magic-byte/extension MIME, ≤ 16 MiB) | Implemented | `HttpBody::Binary`; `build_request_body` |
| Response viewers: pretty/raw/hex/HTML, JSONPath/XPath filter, search, virtualized range viewer, 256 KiB spill + range IPC, structural diff, waterfall/timing, headers | Implemented | `ResponsePane.tsx`, `VirtualizedResponseViewer.tsx`; 64 MiB raw-serve cap |
| Image response preview: raster formats (png/jpeg/webp/gif/avif/bmp/ico), zoom/dimensions/download; SVG only inside `<iframe sandbox="">` with `Content-Security-Policy: default-src 'none'; sandbox`; TIFF/HEIC metadata + download fallback | Implemented | `responseUtils.ts`, `ResponsePane.tsx`, `media.rs`; active HTML/JS raw types downgraded to `application/octet-stream` |
| Auth: None, Bearer, Basic, API Key (header/query/cookie), Digest (RFC 7616 SHA-256/SHA-256-sess, same-origin 401 retry), Hawk (SHA-256; SHA-1 explicitly rejected), AWS SigV4 | Implemented | `radome-auth`; `apply_auth_config`/digest retry in `radome-app-core` |
| OAuth 2.0: client credentials, refresh token, authorization code + PKCE S256 exchange, PKCE authorize URL generation | Implemented | `oauth2_fetch_token` IPC; `radome-auth/oauth2.rs` |
| OAuth 2.0 device grant | Partial | Helper exists in `radome-auth` (`request_device_code`/`poll_device_token`) but app-core `oauth2_fetch_token` only handles client_credentials/refresh/authorization_code/PKCE URL |
| GCP service account JWT | Partial | Claims builder + HS256 signing via `gcpSigningSecret` and bearer header injection wired; RS256 private-key PEM signing not wired to IPC (`assemble_signed_jwt` helper exists for externally produced signatures) |
| Environment layers (base/env/folder/runtime), templates (`{{ env.* }}`, `{{ secret.* }}`), `$secret:` refs, DAG request chaining + cycle detection | Implemented | `radome-core/template.rs`, `chain.rs`; environment drawer |
| Cookie Jar (RFC 6265 capture/send/edit/clear) | Implemented | `radome-core/cookies.rs`; cookie tab + auto-send toggle |
| Pre/post QuickJS scripts (`radome.*`, `pm.*`, `insomnia.*` shims; 32 MiB memory, 256 KiB stack, 3,000 ms timeout, no host globals) | Implemented | `radome-script`; auto-run in desktop send flow; `runQuickJsScript` IPC |
| Declarative assertions (status/header/JSONPath/regex/JSON Schema) + JSON structural diff | Implemented | `radome-script`; Tests tab |
| Persisting assertions/scripts/chain rules via desktop Save | Partial | `SaveWorkspaceRequestSpecDto`/`save_workspace_request` write only RequestSpec fields (`name`, `protocol`, `method`, `url`, `headers`, `body`, `tags`, `sort_order`); `pre_script`, `post_script`/`script`, `assertions`, chain rules are honored by CLI/CollectionRunner when present in YAML (import/migrate writes scripts) but are not round-tripped by the desktop Save action |
| GraphQL (HTTP query/mutation + schema introspection) | Implemented | `execute_graphql_request`, `introspect_graphql_schema`; console |
| GraphQL subscriptions (WebSocket/SSE) | Planned | Schema summary lists subscriptions, but no subscription execution path is implemented |
| gRPC (local `.proto` compile with protox, method invocation via tonic) | Partial | Backend executes unary calls; UI stream-mode selector sends `streamMode` but app-core runs `invoke_grpc_unary` only; server reflection requires a local `.proto` path (live reflection returns guidance error) |
| WebSocket console (text/binary echo-style send + bounded receive 500 ms) | Implemented | `ws_connect`/`ws_send`; single-frame receive window per send |
| SSE console (bounded capture: up to 64 events / 10 s) + LLM chunk combiner | Partial | `sse_connect` returns a bounded snapshot, not an unbounded live stream |
| MCP: Streamable HTTP client + trust-gated `stdio` (SHA-256 approval before spawning) | Partial | `McpHttpClient` and `McpStdio` trust store implemented; UI exposes Streamable HTTP, SSE, and stdio, but legacy MCP SSE transport is not implemented separately (non-stdio uses the Streamable HTTP client) |
| OpenAPI 3.0/3.1 linter, route generator, embedded axum mock server | Implemented | `radome-mock`; Tools drawer + `radome lint`/`radome mock` |

## 2. Workflow, Migration, Tooling & Sharing

| Capability | Status | Evidence / Notes |
| --- | --- | --- |
| Collection Runner (desktop drawer + app-core `run_collection`: sequential `.req.yaml`, env selection, stop-on-error, assertions, pre/post scripts, report) | Implemented | `CollectionRunnerDrawer.tsx`; `workspace_ops.rs` |
| CLI runner (`radome run`: text/JSON/JUnit, assertions, QuickJS, env stack) and headless CLI (`init`, `send`, `import`, `snippet`, `lint`, `mock`, `vault`, `bundle`, `migrate`) | Implemented | `crates/radome-cli/src/main.rs`; CLI `send` is a lightweight HTTP path (full auth/protocol config lives in request files/desktop) |
| Importers: cURL, Insomnia v4/v5, Postman v2.1 collection, Postman Environment, Bruno `.bru`, OpenAPI 3.x, HAR 1.2 | Implemented | `radome-compat` importers + `radome migrate`; subsets of each format are mapped (folders/headers/query/auth/body/scripts where present); Postman Environment is handled via Migration Wizard |
| Migration Wizard (dry-run preview, masked detected secrets, optional vault storage, environments, scripts, target folder) | Implemented | `MigrationWizardModal.tsx`, `radome-app-core/src/migration.rs` |
| Exporters | Partial | Team Bundle JSON (`export_team_bundle`) exports zero-plaintext workspace/team data; no Insomnia/Postman/Bruno/OpenAPI/HAR collection export |
| Code snippets (cURL, Rust reqwest, Go net/http, TypeScript fetch, Python httpx, Swift URLSession, Kotlin OkHttp) with secret masking; shell-safe escaping | Implemented | `radome-compat` `generate_snippet`; Tools drawer + `radome snippet` |
| Git integration | Partial | `git_workspace_status` reports branch/status and bounded diff preview via `git` CLI; no commit/push/branch management UI |
| Multi-workspace switcher / recent workspaces | Implemented | Sidebar switcher (`data-testid="workspace-switcher-toggle"` / `workspace-switcher-panel`) with Active/Missing badges, one-click switch, remove non-active entry, Open path… / New workspace… forms (empty initial inputs, submit disabled until a non-blank path, init-mode hint, en/ja i18n; Browse… uses the native Tauri dialog plugin and is a no-op in a plain browser), stacked switcher action buttons and raised UI/editor font sizes; local registry JSON (`crates/radome-app-core/src/workspace_registry.rs`, max 20 recent entries, lexical path normalization on record creation and comparisons with legacy entries listed as stored, paths+names only, no secrets); Tauri startup and `radome-server` startup configure the registry and auto-restore the last active workspace (server falls back to opening/initializing `RADOME_DEMO_WORKSPACE` as "Radome Docker Demo"); init rejects paths that already contain `.radome/workspace.yaml`, rejects empty paths, defaults blank names to "Radome Workspace"; `list_workspaces` / `remove_workspace_entry` / `init_radome_workspace` / `open_radome_workspace` work over the server HTTP IPC bridge so the browser/Docker switcher lists all saved workspaces; Docker named volumes `radome-workspace` (`/workspace`) and `radome-config` (`/home/radome/.config/radome`) persist workspaces and the registry across rebuilds; see `docs/WORKSPACES.md`. No cloud sync or team workspace registry (Planned/Report-only) |
| Team vault + policy + bundle sharing | Implemented | See `docs/TEAM_SHARING.md`; vault 4 MiB/KDF caps/symlink guards + policy clamp in this release |
| BYOK AI assistant (policy disabled/local_only/cloud_allowed, loopback enforcement, SecretScrubber, 5 workflows, 2-step dry-run + approval, schema-only mode) | Implemented | `radome-ai`, `AiAssistantDrawer.tsx`; no built-in telemetry |
| Security hardening | Implemented | Script sandbox, raw payload content-type allowlist, CSP/freezePrototype, payload path guards, loopback/Host allowlist + bridge token on `radome-server` |

## 3. UX, i18n, Accessibility & Commercial Gates

| Capability | Status | Evidence / Notes |
| --- | --- | --- |
| Internationalization (English / Japanese) | Implemented | `apps/desktop/src/lib/i18n.ts` (en/ja), SettingsModal locale toggle, `lang` attribute sync |
| Dark / light theme | Implemented | Dark/light palettes with session-only state (no browser storage by design). OS `prefers-color-scheme` initial theme via `apps/desktop/src/lib/themePreference.ts` (`initialTheme()`, store default `theme: initialTheme()`, `applyThemeToDocument`), SettingsModal + Command Palette toggles, and header ☀/☾ toggle (`data-testid="theme-toggle"`); light palette overrides for hard-coded dark utilities in `apps/desktop/src/index.css` (`html.radome-light`, `color-scheme: light`). Dark/light palettes implemented; see UI review artifact (no `UI_REVIEW_M7.md` in repo at check). OS live `prefers-color-scheme` change listener is not implemented (initial choice only). `themePreference.test.ts` covers resolution/toggle helpers |
| Accessibility | Partial | `aria-label`/`aria-pressed`/`role="dialog"`/`role="alert"`, focus-visible rings, Escape-close dialogs, keyboard shortcuts (Ctrl/Cmd+K, S, Enter); no formal WCAG/axe audit in CI yet |
| Production guard (banner + confirmation modal + team policy enforcement) | Implemented | `ProductionConfirmModal.tsx`; `production_env_names` + `is_production` |
| License/advisory CI gates, 3-OS Rust/Tauri checks, legal/compliance docs, package metadata | Implemented | `.github/workflows/ci.yml` (5 jobs), `deny.toml`, `scripts/check-licenses.mjs`, `THIRD_PARTY_NOTICES.md`, `docs/LEGAL_COMPLIANCE.md` |
| Automated dependency updates (Dependabot) | Planned | No `.github/dependabot.yml` in repository yet |
| Release automation, code signing/notarization, SBOM, store distribution | Planned | See `docs/COMMERCIAL_READINESS.md` external items |

## 4. Known Limitations & Planned Items

- External-format collection export (Insomnia/Postman/Bruno/OpenAPI/HAR) is
  not implemented; only Team Bundle export exists.
- gRPC streaming modes, GraphQL subscriptions, OAuth 2.0 device grant on the
  desktop IPC path, GCP RS256 private-key signing in-app, legacy MCP SSE
  transport, and unbounded live SSE/WebSocket streaming are not wired.
- Desktop Save does not persist assertions, pre/post scripts, or chain rules
  into `*.req.yaml`; use CLI/imported request files or extend the save DTO in
  a future milestone.
- Live gRPC server reflection without a local `.proto` file is not supported.
- Automated update bot, signed release pipeline, SBOM generation, and formal
  accessibility audit remain external/planned items.
