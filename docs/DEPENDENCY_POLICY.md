# Radome Dependency Policy

Last updated: 2026-12-21

This document defines how Radome selects, pins, audits, and updates third-party
dependencies (Rust crates and npm packages). It also records the
commercial-readiness dependency audit performed for this release.

## 1. Selection criteria

New or replacement dependencies should satisfy all of the following:

- **Necessary**: the capability is required and not reasonably provided by the
  standard library, existing dependencies, or a small in-repo implementation.
  Avoid adding heavyweight frameworks or duplicate functionality.
- **Actively maintained**: recent releases/commits, responsive issue tracker,
  multiple maintainers where practical, and no history of abandoned critical
  security fixes.
- **Permissive license**: must satisfy §2 (fully permissive, or an approved
  weak-copyleft exception). Unlicensed or ambiguous-license packages are
  rejected.
- **MSRV / toolchain compatible**: works with Rust 1.89 (edition 2024) and
  Node.js 22 / pnpm 9 for the desktop frontend.
- **Minimal features**: enable only required Cargo features and avoid
  duplicate/unneeded transitive trees (for example `reqwest` uses
  `default-features = false` with an explicit feature list).
- **Platform-appropriate**: must build on Windows, macOS, and Linux CI targets
  (or be clearly target-gated).
- **Security posture**: no known unpatched advisories; prefers memory-safe
  Rust where practical; avoids dependencies with opaque native code unless
  widely used and audited (e.g., `ring`, bundled SQLite via `rusqlite`).
- **Deterministic and offline-friendly builds**: lockfile-compatible and
  available from crates.io / npm registry only.

The user-facing goal is "libraries that are in good shape": a lean, pinned,
permissively licensed graph with no known advisories and no unused direct
dependencies.

## 2. License policy

### 2.1 Allowed licenses

`MIT`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `BSD-2-Clause`,
`BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Unicode-DFS-2016`, `Zlib`, `MPL-2.0`,
`BSL-1.0`, `CC0-1.0`, `Unlicense`, `0BSD`, `CDLA-Permissive-2.0`, `OpenSSL`.

These match the `allow` list in `deny.toml` and the policy set in
`scripts/commercial_audit.py`.

### 2.2 Weak-copyleft exception: MPL-2.0

`MPL-2.0` is allowed only for dependencies used **unmodified**. MPL-2.0 is
file-level copyleft: if an MPL-2.0-covered file is modified and distributed,
that file must be made available under MPL-2.0. Radome does not patch its
dependencies. MPL-2.0 crates currently appear only in the Tauri desktop lock
(for example `cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext`,
`selectors`) and are used unmodified.

### 2.3 Prohibited licenses

`GPL-2.0-only` / `GPL-2.0-or-later`, `GPL-3.0-only` / `GPL-3.0-or-later`,
`AGPL-3.0-only` / `AGPL-3.0-or-later`, `LGPL-2.1-only` /
`LGPL-2.1-or-later`, `LGPL-3.0-only` / `LGPL-3.0-or-later`, `SSPL-1.0`,
`EUPL-1.2`, `BUSL-1.1`, `Elastic-2.0`, `CC-BY-SA-4.0`, `CC-BY-NC-4.0`, and
other copyleft/non-commercial/ambiguous licenses are prohibited. Unlicensed
or unknown-license packages are also rejected.

`deny.toml` enforces this with an explicit permissive `[licenses] allow`
list (the allowlist above). cargo-deny 0.22.3 removed the `[licenses] deny`
and `[licenses] unlicensed` configuration keys (PR #611): every license that
is not explicitly listed in `allow` is denied by default, and unlicensed
crates fail the check unless a `clarify` entry is provided. This is
equivalent to (and stricter than) an explicit deny list plus
`unlicensed = "deny"`. The prohibited families listed above are therefore
omitted from `allow` and documented in `deny.toml` comments and this
document. Because the allowlist is explicit, any new license identifier fails
until it is reviewed and added deliberately. Both the root workspace and the
Tauri crate are checked in CI and locally.

### 2.4 SPDX expression evaluation

- `A OR B`: permitted if **any** alternative is an allowed license (the
  distributor chooses). `A AND B`: both must be allowed. `A WITH E`: requires
  an allowed license/exception pair (currently `Apache-2.0 WITH
  LLVM-exception`). Legacy slash dual-license expressions (`MIT/Apache-2.0`,
  `Apache-2.0 / MIT`) are treated as `OR`.
- **Reviewed exception — `r-efi`**: `r-efi` declares
  `MIT OR Apache-2.0 OR LGPL-2.1-or-later` in both lockfiles. Radome elects
  the **MIT or Apache-2.0** alternative and does not use the
  LGPL-2.1-or-later alternative; the crate is used as an unmodified
  target-support dependency of the Rust ecosystem (`getrandom`/`rustix`).
  `scripts/commercial_audit.py` records this exact `(name, expression)` pair as
  a reviewed exception so that the strict "no prohibited license token in an
  expression" rule still rejects every other case (for example
  `MIT OR GPL-3.0-only`). This exception is reviewed during dependency audits
  and documented in `docs/LEGAL_COMPLIANCE.md`.
- The audit script independently recomputes the full inventory and rejects any
  prohibited token, unknown/unlicensed package, or unreviewed exception.

### 2.5 License inventory and notices

`THIRD_PARTY_LICENSES.md` is a **generated** file (do not hand-edit) produced
by `python3 scripts/commercial_audit.py --generate` from:

- `cargo metadata --locked --format-version 1` for the root workspace
  (`Cargo.lock`) and for `apps/desktop/src-tauri/Cargo.toml`
  (`apps/desktop/src-tauri/Cargo.lock`);
- `pnpm -C apps/desktop licenses list --prod --json` (production dependencies
  resolved from `apps/desktop/pnpm-lock.yaml`; devDependencies are excluded),
  with a `pnpm list` + local `package.json` fallback.

It contains package/version/license/repository tables per ecosystem,
per-license counts, extracted license texts/notices from the local package
sources, and the public test-vector attribution section. `--check` verifies
the file is up to date and fails on drift.

## 3. Lockfile pinning and reproducible installs

- Three lockfiles are committed and must stay in sync with their manifests:
  - `Cargo.lock` (root workspace: 12 crates)
  - `apps/desktop/src-tauri/Cargo.lock` (Tauri desktop crate; excluded from
    the root workspace)
  - `apps/desktop/pnpm-lock.yaml` (frontend production + dev dependencies)
- All CI and release commands use `--locked` (Cargo) and
  `--frozen-lockfile` (pnpm). Direct changes to lockfiles are not made by
  hand; they are regenerated by Cargo/pnpm after a manifest change.
- Version requirements in manifests are caret/semver ranges, but the
  resolutions are pinned in lockfiles. `cargo update` / `pnpm update` are
  explicit, reviewed operations.
- `cargo deny` `[sources]` denies unknown registries and git sources
  (`unknown-registry = "deny"`, `unknown-git = "deny"`); dependencies come
  from crates.io and the npm registry (verified by pnpm lockfile integrity
  hashes).

## 4. Advisory monitoring and update cadence

- **Rust advisories**: `deny.toml` sets `[advisories] yanked = "deny"` and
  `ignore = []` (no ignored advisories). `cargo deny` runs on root and Tauri in
  CI (`cargo-deny` job). A RustSec `audit-check` job runs in CI.
- **npm advisories**: `pnpm -C apps/desktop audit --prod --json` is run during
  dependency audits and recorded in the C1 audit log/handoff; network access
  is required, so an offline failure is recorded honestly rather than treated
  as a pass.
- **Cadence**:
  - Critical/High security advisories: triage and patch as soon as a fixed
    version is available; keep `--locked` gates green.
  - Routine review: at least monthly (or before any release): run
    `cargo deny check` (root + Tauri), `cargo outdated`-style review where
    available, `pnpm audit --prod`, and `python3 scripts/commercial_audit.py
    --check`.
  - Major-version upgrades are avoided by default and only adopted with a
    dedicated compatibility review and gate run.
- Automation such as Dependabot/Renovate is recommended as an operational
  addition (see `docs/COMMERCIAL_READINESS.md`); until configured, updates are
  performed manually using the same gates.

## 5. Supply-chain controls

- GitHub Actions in `.github/workflows/ci.yml` are pinned to full commit SHAs
  (not floating tags), with minimal workflow permissions (`contents: read`).
- CI jobs enforce: format, clippy with `-D warnings`, workspace tests
  (`--locked`), frontend `--frozen-lockfile` + typecheck/build/tests,
  `cargo deny` for both manifests, Tauri crate check/clippy/test, and RustSec
  audit.
- Committed lockfiles + `--locked` builds prevent silent dependency drift.
- `scripts/commercial_audit.py --check` is the local/CI gate for license,
  metadata, legal-notice, and demo-secret-isolation consistency.
- No dependency is fetched from git URLs or unknown registries.
- Secrets are never required to build or test the project; CI uses no
  repository secrets except the default `GITHUB_TOKEN` for the audit-check
  job.

## 6. Audit record (2026-12-21)

### 6.1 Direct dependency cleanup

| Dependency | Action | Reason / verification |
| --- | --- | --- |
| `crates/radome-ai`: `tokio` | Moved from `[dependencies]` to `[dev-dependencies]` | No `tokio` references in `crates/radome-ai/src`; used only by `crates/radome-ai/tests/provider_integration.rs` (`#[tokio::test]`, `tokio::net::TcpListener`, `tokio::spawn`). Moving it keeps integration tests compiling while removing it from the library's normal dependency edge. |
| `crates/radome-sandbox`: `prost` | Removed direct dependency | `src/lib.rs` uses only `prost_reflect::DescriptorPool`; `prost` remains available transitively through `prost-reflect`/`tonic`. |
| `apps/desktop/src-tauri`: `serde`, `serde_json`, `tokio` | Removed direct dependencies | No references in `apps/desktop/src-tauri/src/lib.rs`, `build.rs`, or `capabilities/`. Verified by grep and `cargo metadata --locked`; Tauri crate compilation is verified in CI `tauri-check` (GTK/WebKit dev libraries are unavailable in the local WSL environment). Restore the minimal dependency if a future Tauri code change needs it. |
| `apps/desktop/package.json`: `@codemirror/language` | Removed from direct `dependencies` | No direct import in `apps/desktop/src`; it remains a transitive dependency of `@codemirror/lang-json` (`^6.0.0`) and stays in `pnpm-lock.yaml`. |
| Other direct dependencies | Retained | Each is referenced by source code or required by build/tests (audited via grep/metadata); root workspace dependencies are all used. |

No dependencies were added. No major-version upgrades were performed as part of
this audit.

### 6.2 Resolved graph summary (post-cleanup)

| Ecosystem | External packages | License outcome |
| --- | --- | --- |
| Rust workspace (`Cargo.lock`) | 318 | All allowed; 0 prohibited/unlicensed/unknown (r-efi reviewed OR-choice exception) |
| Tauri desktop (`apps/desktop/src-tauri/Cargo.lock`) | 616 | All allowed; 0 prohibited/unlicensed/unknown (includes MPL-2.0 weak-copyleft crates used unmodified, BSL-1.0, Unicode-3.0, Zlib, etc.) |
| npm production (`pnpm-lock.yaml`) | 23 | `MIT` (22) and `Apache-2.0 OR MIT` (1); 0 prohibited |

Notes:

- `r-efi` (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`) is the only expression
  containing a prohibited token family; it is handled by the reviewed
  exception in §2.4.
- `dunce` declares `CC0-1.0 OR MIT-0 OR Apache-2.0`; it passes via the allowed
  `CC0-1.0` / `Apache-2.0` alternatives (`MIT-0` is not on the allowlist and is
  not required).
- `radome-*` first-party workspace/path crates are excluded from the
  third-party inventory.

### 6.3 Gate results (measured 2026-12-21)

Recorded in the C1 handoff and raw logs under
`.agents/teamwork/20261221-093522-radome-feature-expansion/agents/impl_c1/logs/`:

- `cargo metadata --locked --format-version 1` (root and Tauri): exit 0.
  Lockfile deltas: `Cargo.lock` -1 line (`radome-sandbox`/`prost` edge);
  `apps/desktop/src-tauri/Cargo.lock` -4 lines (`radome-ai`/`tokio` edge and
  `radome-desktop`/`serde`/`serde_json`/`tokio` edges).
- `deny.toml` schema fact: cargo-deny 0.22.3 rejects the `[licenses] deny` and
  `[licenses] unlicensed` keys (`error[deprecated]: this key has been removed`,
  PR #611). `deny.toml` therefore relies solely on an explicit permissive
  `allow` list — everything outside it is denied by default, including
  unlicensed crates — with the prohibited families documented in comments and
  in §2.3.
- `cargo deny --color never --locked check` (root): exit 0
  (`advisories ok, bans ok, licenses ok, sources ok`; only non-fatal warnings:
  duplicate versions, wildcard path deps, unused allowlist entries).
- `cargo deny --color never --locked --all-features --manifest-path apps/desktop/src-tauri/Cargo.toml check`: exit 0
  (same non-fatal warning categories).
- `pnpm -C apps/desktop install --frozen-lockfile` (Node 22.23.4, pnpm
  9.15.4): exit 0 (`pnpm-lock.yaml` importer drops the direct
  `@codemirror/language` entry; it remains a transitive dependency of
  `@codemirror/lang-json`).
- `pnpm -C apps/desktop licenses list --prod`: exit 0, 23 packages
  (`MIT` 22, `Apache-2.0 OR MIT` 1).
- `pnpm -C apps/desktop audit --prod --json`: exit 0 (network available);
  0 vulnerabilities (info/low/moderate/high/critical all 0),
  `totalDependencies: 24`.
- `python3 scripts/commercial_audit.py --self-test`: exit 0 (license evaluator
  matrix, reviewed `r-efi` exception, wording scanner, broken-fixture checks).
- `python3 scripts/commercial_audit.py --generate`: exit 0; deterministic and
  idempotent (two consecutive runs produced identical SHA-256);
  `THIRD_PARTY_LICENSES.md` = 1,074,187 bytes / 21,261 lines.
- `python3 scripts/commercial_audit.py --check`: exit 0 — 117 passed,
  0 failed, 0 advisory (318 / 616 / 23 packages, 0 license violations;
  metadata, legal-content, wording, asset/font, copyright, test-vector, UI
  disclaimer, and demo-secret isolation checks all pass).
- `cargo fmt --all -- --check` and
  `cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check`:
  exit 0.
- Note: Cargo `homepage` was removed from the workspace/crate/Tauri manifests
  because it duplicated `repository` and triggered cargo's `redundant_homepage`
  manifest warning; `homepage` remains in `apps/desktop/package.json` for npm.

### 6.4 Other dependency notes

- `radome-protocols` enables only the required `reqwest` features
  (`rustls-tls-native-roots`, `http2`, `stream`, `gzip`, `brotli`, `zstd`,
  `multipart`, `socks`, `json`).
- TLS uses `rustls` with the `ring` provider; no OpenSSL native system library
  is required for Rust crates.
- `rusqlite` uses the `bundled` feature to avoid reliance on the system SQLite
  version.
- `keyring` uses OS-native backends (`apple-native`, `windows-native`,
  `sync-secret-service`) with Linux Secret Service requiring D-Bus at runtime;
  when unavailable, local secrets are not persisted.
- Deprecated/unmaintained crate notices, if they appear in `cargo deny` bans
  warnings (duplicate versions, wildcards), are retained as warnings and not
  hidden; none fail the gate.
