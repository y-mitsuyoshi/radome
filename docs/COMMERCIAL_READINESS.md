# Commercial Readiness Checklist

Status snapshot for the `integration/m7-green` release line. "Completed" means
the configuration/code is present in the repository; CI workflow definitions
exist but were not executed by this documentation change.

## 1. Engineering & Compliance Gates — Completed in Repository

| Area | Artifact / Command | Status |
| --- | --- | --- |
| Dual license | `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`; SPDX `Apache-2.0 OR MIT` | Present; copyright holder unified to `y-mitsuyoshi` |
| Project metadata | root `Cargo.toml` (`license`, `authors`, `description`, `repository`, `publish = false`), `apps/desktop/package.json` (description/license/author/repository/homepage), `apps/desktop/src-tauri/Cargo.toml` (authors/description/repository/publish=false/license) | Added / verified |
| Third-party inventory | `THIRD_PARTY_NOTICES.md` (Rust workspace, Tauri crate, npm prod/dev, Docker runtime, WebViews) | Present; refresh on dependency changes |
| Rust license/advisory gate | `deny.toml`; CI `cargo-deny` job runs `cargo deny check` for root workspace and `apps/desktop/src-tauri/Cargo.toml` | CI workflow defined |
| npm license gate | `scripts/check-licenses.mjs`; CI `desktop-frontend-check` job runs it after frozen-lockfile install | CI workflow defined |
| 3-OS Rust CI | `.github/workflows/ci.yml` job `rust-check` on Ubuntu/macOS/Windows: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace` | CI workflow defined |
| Frontend CI | job `desktop-frontend-check`: pnpm 9, Node 22, `pnpm -C apps/desktop check` (`tsc --noEmit`, `vite build`, `vitest run`) | CI workflow defined |
| 3-OS Tauri CI | job `tauri-check` on Ubuntu/macOS/Windows: fmt check, frontend build, `cargo check/clippy/test --locked` for `apps/desktop/src-tauri/Cargo.toml` | CI workflow defined |
| Security audit CI | job `security-audit` using SHA-pinned `rustsec/audit-check@v2` | CI workflow defined |
| Supply-chain pinning | All GitHub Actions pinned by commit SHA with version comments; lockfiles committed (`Cargo.lock`, `apps/desktop/src-tauri/Cargo.lock`, `apps/desktop/pnpm-lock.yaml`); builds use `--locked` / `--frozen-lockfile` | Present |
| Local-first privacy | `PRIVACY.md`, `SECURITY.md`; zero telemetry; no browser storage in desktop UI (guard test) | Present |
| Legal/compliance docs | `LEGAL.md`, `docs/LEGAL_COMPLIANCE.md`, `docs/DEPENDENCY_POLICY.md`, `docs/TEAM_SHARING.md`, `docs/PARITY_AUDIT.md`, `README.md` links | Present |
| Encryption hygiene | Argon2id + XChaCha20-Poly1305 vault, atomic writes (`0600` on Unix), zeroizing secrets, symlink/KDF/size hardening on team vault paths | Implemented in code/tests |
| Optional demo stack | `Dockerfile`, `docker-compose.yml` with all host ports bound to `127.0.0.1` | Present |

### Verification commands (run locally / in CI)

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace

pnpm -C apps/desktop install --frozen-lockfile
node scripts/check-licenses.mjs
pnpm -C apps/desktop check

pnpm -C apps/desktop build
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

cargo deny --color never --locked check
cargo deny --color never --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check
```

## 2. Release Packaging & Operations — Remaining (External or Planned)

| Item | Current State | Required Action |
| --- | --- | --- |
| macOS signing & notarization | `tauri.conf.json` has hardened runtime and bundle metadata, but no certificate/notarization in repo | Obtain Developer ID Application certificate; configure codesign + `notarytool`; store secrets in CI secret store |
| Windows signing | Unsigned Tauri MSI/NSIS output by default | Obtain Authenticode (preferably EV) certificate; sign binaries/installers |
| Linux packaging & signing | Tauri targets configured; AppImage media framework disabled | Choose release formats (deb/rpm/AppImage/Flatpak); sign packages/repo metadata as needed |
| Store distribution | No store listing assets or submission automation | Prepare App Store / Microsoft Store listings, privacy labels, screenshots, review notes |
| Trademark clearance | Notice in `LEGAL.md`; no clearance search performed | Perform J-PlatPat/USPTO/EUIPO/WIPO searches (Nice 9/42) before public commercial use |
| Legal counsel review | Informational docs only | Counsel review of licenses, notices, privacy, terms/EULA, export classification |
| Support & SLA | `SECURITY.md` is best-effort; no commercial support/SLA | Publish support channels, response targets, incident process, DPA templates if applicable |
| Release automation | No release workflow in `.github/workflows/` (only `ci.yml`) | Add versioning/tagging workflow, signed builds, changelog, artifact checksums |
| SBOM generation | No SBOM job/script in repo (`scripts/` contains only `check-licenses.mjs`) | Add CycloneDX/SPDX generation to release pipeline and archive per release |
| Dependency update bot | No `.github/dependabot.yml` configured | Enable Dependabot (Cargo, npm/pnpm, GitHub Actions) or equivalent scheduled update process |
| Branch protection / required checks | Repository setting, not in repo | Require CI jobs to pass before merge/release |
| pnpm advisory operations | Not wired into CI; CI uses RustSec audit-check + cargo-deny advisories | Run `pnpm -C apps/desktop audit` periodically or add a scheduled job |

## 3. Release Blocking Policy (Recommended)

Before tagging a public binary release:

1. All five CI jobs green and no unresolved high/critical advisories.
2. `THIRD_PARTY_NOTICES.md` refreshed for any dependency or lockfile diff.
3. Signed/notarized artifacts with checksums and an SBOM attached.
4. License/compliance review signed off for the release contents.
5. Privacy/security docs reviewed for any behavior changes (network calls,
   telemetry, file layout, vault format).
