# Dependency & Supply-Chain Policy

Radome targets commercial-safe dependencies across two Cargo manifests
(root workspace and `apps/desktop/src-tauri`) and the desktop npm bundle.
Automated gates live in `deny.toml`, `scripts/check-licenses.mjs`, and
`.github/workflows/ci.yml`.

## 1. Selection Criteria

- Use permissively licensed crates/packages with active maintenance and
  clear upstream provenance; prefer pure-Rust implementations (e.g., `rustls`
  + `ring`, no OpenSSL linkage).
- Prefer crates already in the workspace (`[workspace.dependencies]` in
  `Cargo.toml`) and avoid duplicate major versions where practical.
- No prebuilt binaries or install scripts with network access; no unknown
  registries or git dependencies.
- New dependencies must justify size, license, maintenance, and security
  impact in review (especially anything pulled into the desktop runtime or
  npm production bundle).
- Weak copyleft is restricted to explicitly audited, unmodified transitive
  desktop dependencies with attribution; strong copyleft and source-available
  licenses are not accepted.

## 2. License Policy

### Rust (`deny.toml`)

- `[advisories]`: `yanked = "deny"`, `ignore = []` (no ignored advisories).
- `[licenses]`: `confidence-threshold = 0.9`; allowlist:
  `MIT`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `BSD-2-Clause`,
  `BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Zlib`, `BSL-1.0` (Boost Software
  License — not BUSL), `CC0-1.0`, `Unlicense`, `0BSD`.
- `[licenses] exceptions`: `MPL-2.0` allowed only for the audited Tauri
  transitive crates `cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext`,
  `selectors`. Any new `MPL-2.0` crate fails CI until explicitly reviewed and
  added to `deny.toml` and `THIRD_PARTY_NOTICES.md`.
- Prohibited families (not in allowlist, rejected by cargo-deny): GPL, AGPL,
  LGPL, SSPL, BUSL, CC-BY-NC, UNLICENSED, and any other unknown license.
- `[bans]`: duplicate versions and wildcard requirements warn; explicitly
  denied crates: `openssl-sys`, `native-tls`, `serde_yaml`, `failure`,
  `error-chain`.
- `[sources]`: only crates.io registry allowed; `unknown-registry = "deny"`,
  `unknown-git = "deny"`, `allow-git = []`.

### npm (`scripts/check-licenses.mjs`)

- Parses `apps/desktop/pnpm-lock.yaml` to separate runtime production
  dependencies from dev/build/test tooling, then scans installed packages in
  `apps/desktop/node_modules`.
- Permissive allowlist (prod and dev): `MIT`, `MIT-0`, `Apache-2.0`,
  `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `CC0-1.0`, `0BSD`,
  `Unlicense`, `Python-2.0`, `BlueOak-1.0.0`.
- Weak copyleft allowed with notice: `MPL-2.0` (reported as
  weak file-level copyleft for visibility; unmodified + attributed in
  `THIRD_PARTY_NOTICES.md`).
- Dev-only attribution data: `CC-BY-4.0` (e.g., `caniuse-lite`) is accepted
  only for devDependencies and reported separately; it is not shipped in the
  production bundle.
- Unconditionally rejected patterns: `A?GPL`, `LGPL`, `SSPL`, `BUSL`, `BSL`
  (Business Source License shorthand in npm), `CPAL`, `EUPL`, `OSL`,
  `CC-BY-NC`, `CC-BY-ND`, `CC-BY-SA`, `UNLICENSED`, `SEE LICENSE IN`, `WTFPL`,
  plus missing/unknown license metadata.
- The script exits non-zero on any violation, prints a summary, and **does not
  generate files**; update `THIRD_PARTY_NOTICES.md` manually when dependencies
  change.

### Docker & OS Components

- Docker runtime packages and OS WebView bindings are documented in
  `THIRD_PARTY_NOTICES.md` (`libdbus-1-3` elected under `AFL-2.1`, standalone
  `git` CLI only during image build, dynamically linked system WebViews).
- No third-party npm runtime package may be added without an audit entry;
  `Vue`/`Tailwind` build-only weak-copyleft tooling stays in devDependencies.

## 3. Lockfile Pinning & Reproducible Builds

- Committed lockfiles: `Cargo.lock` (workspace),
  `apps/desktop/src-tauri/Cargo.lock`, and `apps/desktop/pnpm-lock.yaml`.
- CI uses `cargo ... --locked` and
  `pnpm -C apps/desktop install --frozen-lockfile`.
- Local policy: do not run dependency updates without committing the matching
  lockfile and refreshing notices; never remove `--locked`/`--frozen-lockfile`
  in CI to bypass a resolution mismatch.

## 4. Advisories, Updates & Supply-Chain Controls

- **Rust advisories**: `cargo-deny` fails on vulnerabilities and yanked crate
  versions (CI job `cargo-deny`, both manifests); CI job `security-audit` runs
  SHA-pinned `rustsec/audit-check@v2`.
- **npm advisories**: run `pnpm -C apps/desktop audit` operationally; it is
  not currently wired into CI.
- **Automated update bot**: no `.github/dependabot.yml` exists yet; enabling
  Dependabot (Cargo, npm/pnpm, GitHub Actions) is a planned improvement.
- **GitHub Actions**: every action in `.github/workflows/ci.yml` is pinned to
  a commit SHA with a version comment; keep it that way.
- **AI/cloud providers**: BYOK only; policy set to `local_only`/`disabled` by
  default as documented in `PRIVACY.md`.

### Review Cadence

- Every dependency-touching pull request: license gate + command review +
  `THIRD_PARTY_NOTICES.md` diff when inventory changes.
- Scheduled (at least monthly and before each release): run all verification
  commands in `docs/COMMERCIAL_READINESS.md`, review RustSec/GitHub advisory
  feeds, and update dependencies with lockfile commits.
- On any high/critical advisory in a shipped component: patch and release
  promptly; if a vendored/bundled upstream is affected, follow its advisory.

## 5. New Dependency Checklist

1. Confirm license text/SPDX expression is on the allowlist (Rust `deny.toml`
   / npm script) or is an explicitly scoped `MPL-2.0` exception with counsel
   awareness.
2. Verify maintenance status, release provenance, feature flags (avoid default
   features pulling unnecessary code), and build-script behavior.
3. Add the manifest entry, update the lockfile, and run:
   ```bash
   cargo deny --locked check
   cargo deny --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check
   cargo test --locked --workspace
   pnpm -C apps/desktop install --frozen-lockfile
   node scripts/check-licenses.mjs
   pnpm -C apps/desktop check
   ```
4. Update `THIRD_PARTY_NOTICES.md` (versions, licenses, weak-copyleft/dev-only
   attribution notes) if the inventory changed.
5. Record any newly accepted `MPL-2.0`/`CC-BY-4.0` component and its scope in
   the PR and notices.
