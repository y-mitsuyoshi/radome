# Legal & Compliance Reference

> Informational engineering summary, not legal advice. See `LEGAL.md` for the
> top-level notice and consult qualified counsel before commercial launch.

## 1. Project License (Dual MIT / Apache-2.0)

Radome is dual-licensed, at your option, under:

- **MIT License** — `LICENSE-MIT`
- **Apache License, Version 2.0** — `LICENSE-APACHE`

SPDX identifier: `Apache-2.0 OR MIT`. Copyright notices across the project
(`LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`, `apps/desktop/src-tauri/Cargo.toml`,
`apps/desktop/src-tauri/tauri.conf.json`, root `Cargo.toml`) identify
`Copyright (c) 2026 y-mitsuyoshi`. Commercial, proprietary, internal-enterprise,
and redistributed-binary use is permitted under either license provided
copyright and license notices are preserved. Contributions are accepted under
the same dual-license terms (inbound = outbound, see `NOTICE`).

## 2. Third-Party License Inventory & Automated Gates

- **Inventory / attributions**: `THIRD_PARTY_NOTICES.md` covers the root Rust
  workspace, the Tauri desktop crate, frontend runtime and dev npm packages,
  Docker runtime packages, and OS WebView bindings, including weak-copyleft
  (`MPL-2.0`) and attribution-only (`CC-BY-4.0`) notes.
- **Rust gate**: `deny.toml` + `cargo-deny` run in CI
  (`.github/workflows/ci.yml` job `cargo-deny`) against both the root workspace
  and `apps/desktop/src-tauri/Cargo.toml`. Permissive allowlist with narrowly
  scoped `MPL-2.0` exceptions; prohibited families include GPL, AGPL, LGPL,
  SSPL, BUSL, CC-BY-NC, and UNLICENSED; `openssl-sys`/`native-tls` and
  deprecated crates are banned; crates.io is the only allowed registry.
- **npm gate**: `scripts/check-licenses.mjs` runs in CI job
  `desktop-frontend-check` after `pnpm -C apps/desktop install --frozen-lockfile`.
  It parses `apps/desktop/pnpm-lock.yaml`, scans `apps/desktop/node_modules`,
  enforces a commercial-safe SPDX allowlist, rejects strong copyleft /
  source-available / non-commercial / missing licenses, and reports
  `MPL-2.0` (weak copyleft) and dev-only `CC-BY-4.0` notices. The script prints
  an audit summary only; it does not generate or overwrite notices.

Detailed policy and change process: `docs/DEPENDENCY_POLICY.md`.

## 3. Trademarks, Non-Affiliation & Branding

- Radome is an independent project, not affiliated with, sponsored by, or
  endorsed by Kong Inc. (Insomnia), Postman, Inc., Bruno (usebruno), OpenAI,
  Anthropic, Google, AWS, Microsoft, Apple, Ollama, or any other third party.
- Third-party product names (for example Insomnia, Postman, Bruno, cURL,
  OpenAPI, GraphQL, gRPC, WebSocket, SSE, MCP, and cloud/AI provider names)
  appear only for factual identification of file formats, protocols,
  interoperability, and user-configured endpoints. See `NOTICE` and `LEGAL.md`.
- Radome ships its own icons (`apps/desktop/src-tauri/icons/radome-icon.svg`
  and generated PNG/ICO/ICNS derivatives) and uses OS system font stacks only
  (`font-src 'self' data:` in the Tauri CSP). No third-party logos, brand
  icons, trade dress, or bundled/web-fetched third-party font files are used.
- Trademark clearance for the `Radome` name and `dev.radome.app` bundle
  identifier is an external pre-launch step (see Section 6).

## 4. Copyright Provenance & Public Test Vectors

- Application source in `crates/**`, `apps/desktop/src/**`,
  `apps/desktop/src-tauri/src/**`, and demo fixtures under
  `docker/demo-workspace/**` is original work authored for Radome.
- Tests intentionally use **publicly documented vectors and example values**
  for interoperability verification only (not real credentials, not copied
  source code). Verified examples in the current tree:
  - RFC 4231 Test Case 2 (HMAC-SHA-256) — `crates/radome-crypto/src/lib.rs`,
    `crates/radome-core/src/template.rs`.
  - RFC 7636 Appendix B PKCE S256 vector — `crates/radome-auth/src/lib.rs`.
  - RFC 7616 Section 3.9.1 Digest SHA-256 vector —
    `crates/radome-auth/src/schemes.rs`.
  - Hawk specification payload-hash and MAC vectors —
    `crates/radome-auth/src/schemes.rs`.
  - AWS Signature Version 4 public documentation example access key
    (`AKIAIOSFODNN7EXAMPLE`) — `crates/radome-auth/src/lib.rs`,
    `crates/radome-ai/src/lib.rs`.
- These attributions are also recorded in `NOTICE`.

## 5. Privacy, Local-First Architecture & Encryption

- **Local-first, zero telemetry**: no accounts, analytics, crash reporting,
  advertising SDKs, or background phone-home. Data stays in user-chosen
  workspace files, local temp spill directories, and the OS keyring where
  available. Desktop preferences are not stored in browser `localStorage`,
  `sessionStorage`, or `IndexedDB` (guarded by
  `apps/desktop/src/lib/prodBundle.test.ts`). See `PRIVACY.md`.
- **Outbound traffic** occurs only on explicit user action (API requests, AI
  prompts after a dry-run scrub preview and approval, OAuth 2.0 token
  requests). `radome-server` (optional browser bridge / demo) binds loopback
  by default, enforces a loopback `Host` allowlist, and requires a per-boot
  bridge token with same-origin checks.
- **Secrets**: `.radome/secrets.vault.enc` is encrypted with XChaCha20-Poly1305
  using an Argon2id-derived key (`KdfParams::PRODUCTION`: 64 MiB memory,
  3 iterations, parallelism 4). Workspace files meant for Git hold references
  (`{{ secret.NAME }}` / `$secret:NAME`), not plaintext secrets. See
  `SECURITY.md` and `docs/TEAM_SHARING.md`.
- **Transport**: pure-Rust TLS via `rustls` + `ring`; invalid-certificate
  bypass is host-scoped and opt-in.

### Cryptographic Export-Compliance Note

Radome uses standard, publicly available open-source cryptography for transport
security, request signing, and local secret protection. Distributors and store
publishers should complete their own export declarations as applicable —
including U.S. EAR ECCN 5D002 / License Exception TSU notification analysis,
Japan FEFTA open-source provisions, and Apple's `ITSAppUsesNonExemptEncryption`
questionnaire — and perform sanctions screening under their own legal entity.
See `LEGAL.md` Section 5.

## 6. External Legal & Release Steps (Before Commercial Launch)

These items are **not** fully resolved by repository contents alone:

1. **Trademark clearance**: search `Radome` and `dev.radome.app` in target
   jurisdictions (e.g., J-PlatPat, USPTO, EUIPO, WIPO Global Brand Database),
   including Nice Class 9 and Class 42.
2. **Legal counsel review**: confirm license notices, privacy notice, terms of
   service/EULA (if any), export classifications, and third-party attribution
   completeness for the planned distribution model.
3. **Code signing & notarization**: Apple Developer ID + notarization,
   Windows Authenticode certificate, and any Linux package/repository signing.
4. **Store & distribution compliance**: app-store privacy labels, age/content
   declarations, publisher entity details, and store-specific terms.
5. **SBOM & vulnerability monitoring cadence**: produce per-release SBOMs and
   enable automated dependency alerts (see `docs/COMMERCIAL_READINESS.md`).
6. **Privacy/customer documentation**: publish a support contact, retention
   policy for any enterprise deployment, and DPA templates if offered as a
   hosted or managed service.

## 7. Authorized Use & Warranty Disclaimer

- Radome is a developer API workbench. Use it only against systems you own or
  have explicit written authorization to test; see `LEGAL.md` Section 6.
- The software is provided **"AS IS"**, without warranties or conditions of
  any kind, express or implied, including merchantability, fitness for a
  particular purpose, and noninfringement, consistent with `LICENSE-MIT` and
  `LICENSE-APACHE`. `SECURITY.md` describes best-effort private reporting with
  no commercial SLA. `LEGAL.md` and this document are informational and do not
  create legal advice or a warranty.
