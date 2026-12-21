# Radome Legal & Compliance Guide

Last updated: 2026-12-21

> **Not legal advice.** This document is an engineering compliance record that
> explains how the Radome project handles licenses, copyright, and trademarks,
> and what the project does and does not verify. It is not a substitute for
> advice from qualified legal counsel in your jurisdiction. Formal trademark
> clearance and legal review are external steps that remain outstanding (see
> the checklist at the end of this file).

## 1. Project license and copyright

- **License**: `Apache-2.0 OR MIT` (dual-licensed; SPDX expression used
  consistently in `Cargo.toml`, crate manifests, `apps/desktop/package.json`,
  and `apps/desktop/src-tauri/Cargo.toml`).
- **Copyright**: `Copyright (c) 2026 y-mitsuyoshi`.
- **License texts**:
  - `LICENSE-MIT` — MIT License with the copyright line above.
  - `LICENSE-APACHE` — Apache License, Version 2.0, with the copyright line
    above in the appendix.
  - `NOTICE` — copyright, dual-license statement, third-party trademark
    disclaimer, public test-vector attribution, and warranty disclaimer.
- **Contributions**: inbound = outbound. Unless a contributor explicitly
  states otherwise, contributions intentionally submitted for inclusion in
  this project are licensed under `Apache-2.0 OR MIT`. A formal Contributor
  License Agreement (CLA) or Developer Certificate of Origin (DCO) process is
  not yet established; this is listed as an external/governance step below.
- **Copyright holder identity**: the repository author/remote identity is
  `y-mitsuyoshi` (`https://github.com/y-mitsuyoshi/radome`). Final
  confirmation of the legal person/entity that should hold copyright (for
  example an individual vs. a company) is an external legal step.

## 2. Third-party trademarks and nominative use

Radome is an independent project. Product names, marks, and logos of third
parties are the property of their respective owners. Radome refers to
third-party names **only** for factual identification and
compatibility/interoperability descriptions (nominative use), never to suggest
affiliation, endorsement, sponsorship, or partnership.

Canonical disclaimer (also in `NOTICE`):

> Radome is an independent project and is not affiliated with, endorsed by,
> sponsored by, or otherwise associated with Kong Inc. (Insomnia), Postman,
> Inc., Bruno (usebruno), OpenAI, Anthropic, Google, Ollama, or any other
> third party. All third-party names, marks, and logos are the property of
> their respective owners and are used only for factual identification and
> compatibility/interoperability purposes. Use of these names does not imply
> endorsement, partnership, or sponsorship.

Short form used in the UI (`data-testid="third-party-trademark-disclaimer"`):

> Third-party names are trademarks of their respective owners. Radome is not
> affiliated with or endorsed by them.

Japanese reference translation (for README/PRD):

> Radome は独立したプロジェクトであり、Kong Inc.（Insomnia）、Postman,
> Inc.、Bruno、OpenAI、Anthropic、Google、Ollama その他いかなる第三者の
> 関係会社・提携先・後援者でもありません。第三者の名称・商標・ロゴは各権利者に
> 帰属し、事実的な識別および互換性・相互運用性の説明のみを目的として使用して
> います。

### Referenced third-party names

| Name | Owner (as commonly known) | Where referenced in Radome | Basis for reference | Logos used? |
| --- | --- | --- | --- | --- |
| Insomnia | Kong Inc. | Import format support, compatibility notes in docs/UI | Factual import-format compatibility | No |
| Postman / Postman Collection v2.1 | Postman, Inc. | Import format support (`postman`), compatibility notes | Factual import-format compatibility | No |
| Bruno / `.bru` | usebruno (Bruno) | Import format support (`bruno`) | Factual import-format compatibility | No |
| cURL | Daniel Stenberg / curl project | cURL import and snippet generation | Factual format compatibility | No |
| OpenAPI | OpenAPI Initiative (Linux Foundation) | Lint and mock support for OpenAPI specs | Factual specification compatibility | No |
| HAR (HTTP Archive) | HTTP Archive / W3C-style community format | HAR 1.2 import | Factual format compatibility | No |
| GraphQL | GraphQL Foundation | GraphQL console support | Protocol/technology compatibility | No |
| gRPC / Protocol Buffers | gRPC authors / Google | gRPC console and protobuf support | Protocol/technology compatibility | No |
| WebSocket / SSE | IETF / WHATWG protocol names | Protocol console support | Protocol names | No |
| MCP (Model Context Protocol) | MCP project/community | MCP server configuration and tools | Protocol/technology compatibility | No |
| OpenAI, OpenAI-compatible, Azure OpenAI | OpenAI / Microsoft | User-configurable AI provider endpoints and labels | User-configurable BYOK endpoint; factual compatibility | No |
| OpenRouter | OpenRouter | Documented/possible OpenAI-compatible endpoint | User-configurable endpoint | No |
| Anthropic | Anthropic | User-configurable AI provider endpoint and labels | User-configurable BYOK endpoint | No |
| Google Gemini / Google Cloud | Google | User-configurable AI provider endpoint and GCP auth option labels | User-configurable BYOK endpoint / auth compatibility | No |
| Ollama / LM Studio / vLLM | Respective owners | Local AI provider examples and labels | User-configurable endpoint compatibility | No |
| AWS / AWS Signature Version 4 | Amazon.com, Inc. | AWS SigV4 auth option and public documentation examples in tests | Auth compatibility; documented public examples | No |
| Tauri, React, Tailwind CSS, CodeMirror | Respective owners | Technology stack attribution in docs | Factual technology attribution; licenses in `THIRD_PARTY_LICENSES.md` | No |

All third-party names appear as plain text labels only (for example in import
format selectors and AI provider selectors). Radome does not include
third-party logos, brand icons, external brand images, or external web fonts.

## 3. Naming, brand assets, and fonts

- **Product name**: `Radome` only (product name, window title, app identifier
  `dev.radome.app`).
- **Icon/logo**: self-authored SVG dome geometry at
  `apps/desktop/src-tauri/icons/radome-icon.svg`; the macOS/Windows/Linux
  raster icons are Tauri-generated from the same self-authored source; the
  HTML favicon is an inline SVG using the same dome motif (see
  `apps/desktop/index.html`).
- **Fonts**: system font stack only (`apps/desktop/src/index.css`); no bundled
  or remote web fonts.
- **No third-party logo files**: no brand-named image assets exist under
  `apps/desktop/src` or `apps/desktop/src-tauri/icons`.
- **Formal trademark clearance is external**: a formal trademark search and
  clearance for the "Radome" name (distinctiveness, registrability, and
  similarity in relevant classes/jurisdictions) and for any third-party marks
  referenced has **not** been performed by this repository and is not claimed.
  It must be completed by a qualified trademark attorney before commercial
  launch.

## 4. Copyright provenance

### 4.1 Original implementation

The source code in this repository is an original implementation written for
this project. It does not knowingly copy third-party source code. During the
commercial-readiness audit the implementation was scanned for common
third-party provenance markers:

- `Copyright (c)` / `SPDX-License-Identifier` / `Licensed under` notices in
  `crates/**` and `apps/desktop/src/**`: **none found** (excluding the
  project's own root license files and package metadata).
- External URLs in Rust sources are placeholders for tests/docs
  (`api.example`, `example.test`, provider API endpoints) or public
  specification references, not copied code.
- No vendored third-party source trees exist in the repository.

**Limitation**: static text scans are not a substitute for a full code
similarity/provenance review. A human/legal review of provenance remains an
external step and the automated checks do not guarantee the absence of copied
material.

### 4.2 Public test vectors and documented examples

The test suite uses the following public test vectors / documented example
values. They are attributed here, in `NOTICE`, and in the
"Test vectors and publicly documented examples" section of
`THIRD_PARTY_LICENSES.md`:

| Source | Content | Location in repository | Notes |
| --- | --- | --- | --- |
| RFC 4231 Test Case 2 | HMAC-SHA-256 with key `Jefe` and data `what do ya want for nothing?` | `crates/radome-crypto/src/lib.rs`, `crates/radome-core/src/template.rs` (tests) | IETF RFC; public test vector, IETF Trust documents |
| RFC 7636 Appendix B | PKCE S256 code verifier/challenge test vector | `crates/radome-auth/src/lib.rs` (tests) | IETF RFC; public test vector, IETF Trust documents |
| AWS Signature Version 4 public documentation example values | Example access key ID `AKIAIOSFODNN7EXAMPLE` and example secret access key `wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY` | `crates/radome-auth/src/lib.rs`, `crates/radome-ai/src/lib.rs` (tests) | Public AWS documentation examples; documented placeholders, not real credentials |

These values are functional test inputs/specification examples, not copied
implementation code. They are included for interoperability and correctness
testing only.

### 4.3 Third-party components

Dependency license inventory and license texts/notices are consolidated in
`THIRD_PARTY_LICENSES.md`, which is generated from the actual resolved
dependency metadata (see `scripts/commercial_audit.py`). Third-party component
licenses are not copied into source files; each component remains under its
own license.

## 5. License policy for dependencies

Radome's dependency license policy (enforced by `deny.toml` via `cargo deny`
and by `scripts/commercial_audit.py --check`) is:

**Allowed (permissive and weak-copyleft exceptions):**

`MIT`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `BSD-2-Clause`,
`BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Unicode-DFS-2016`, `Zlib`, `MPL-2.0`,
`BSL-1.0`, `CC0-1.0`, `Unlicense`, `0BSD`, `CDLA-Permissive-2.0`, `OpenSSL`.

- **MPL-2.0 exception**: MPL-2.0 is a file-level weak copyleft license. It is
  allowed only when the dependency is used unmodified; if an MPL-2.0-covered
  file is modified and distributed, the modified file must be made available
  under MPL-2.0. Radome does not modify its MPL-2.0 dependencies. The current
  Tauri lock resolves MPL-2.0 crates (for example `cssparser`,
  `cssparser-macros`, `dtoa-short`, `option-ext`, `selectors`), all used
  unmodified.
- **Prohibited**: GPL-2.0/GPL-3.0 (and `-only`/`-or-later` variants),
  AGPL-3.0, LGPL-2.1/LGPL-3.0, SSPL-1.0, EUPL-1.2, BUSL-1.1, Elastic-2.0,
  CC-BY-SA, CC-BY-NC and similar copyleft/non-commercial licenses. In
  `deny.toml`, these families are omitted from the explicit permissive
  `allow` list and documented in comments. cargo-deny 0.22 removed the
  `[licenses] deny` and `[licenses] unlicensed` keys (PR #611): every license
  not explicitly listed in `allow` is denied by default, and unlicensed
  crates fail unless clarified, which is equivalent to (and stricter than)
  an explicit deny list. The audit script independently rejects unlicensed,
  unknown, or prohibited license expressions.
- **Reviewed expression exception — `r-efi`**: `r-efi` (versions resolved in
  the lockfiles) declares `MIT OR Apache-2.0 OR LGPL-2.1-or-later`. A license
  expression with `OR` lets the distributor choose any offered alternative.
  Radome elects **MIT or Apache-2.0** and does not use the LGPL-2.1-or-later
  alternative. This exact name+expression pair is recorded as a reviewed
  exception in `scripts/commercial_audit.py` and `docs/DEPENDENCY_POLICY.md`;
  any other expression containing a prohibited token is rejected by the audit
  even when combined with `OR`. `cargo deny` accepts this expression because
  the MIT/Apache-2.0 alternative satisfies the allowlist.
- **SPDX expression evaluation** (audit script): `OR` passes if at least one
  alternative is allowed; `AND` passes only if all operands are allowed;
  `WITH` requires an allowed license/exception pair; legacy `/` dual-license
  shorthand is treated like `OR`.

## 6. Privacy and data protection

See `PRIVACY.md` for the full privacy notice. Key points:

- Local-first operation, no Radome accounts, zero telemetry, no analytics or
  crash reporting, and no background network calls.
- Data is stored only in local workspace files, the passphrase-encrypted team
  vault, the OS keyring where available, and temporary payload spill files.
- Desktop UI does not use browser `localStorage`, `sessionStorage`, or
  `IndexedDB`.
- AI features are BYOK (bring your own key) with an explicit policy
  (`local_only` blocks non-loopback endpoints) and `SecretScrubber` redaction
  before user-confirmed transmission.
- Outbound requests to third-party services are user-initiated; those
  services' own policies apply.

## 7. Cryptography and export control

Radome uses only standard, publicly reviewed cryptographic building blocks:

- Argon2id (passphrase KDF) and XChaCha20-Poly1305 AEAD for the encrypted team
  vault;
- HMAC-SHA-256 / SHA-256 for request signing and PKCE;
- TLS via rustls with `ring` and native root certificates;
- OS-native keyring storage where available.

No custom cryptographic algorithms are implemented. Export control and import
regulations for encryption software vary by jurisdiction and may require
classification, registration, or notification. **An export-control review by
qualified counsel is an external step that has not been performed and is not
claimed.**

## 8. Warranty disclaimer and limitation of liability

Radome is provided "AS IS", without warranty of any kind, express or implied,
including merchantability, fitness for a particular purpose, title, and
non-infringement, as set forth in `LICENSE-APACHE` and `LICENSE-MIT`. The
project is not liable for damages arising from use of the software. `NOTICE`
and the README warranty note are intended to be consistent with these license
disclaimers; if there is any conflict, the license texts control.

## 9. Lawful use

Radome is intended for authorized API testing, development, learning, and
interoperability work. It does not provide features whose purpose is to
facilitate unauthorized access to systems, and it contains no instructions or
content promoting illegal use. Users are responsible for ensuring they have
permission to test or contact the systems and accounts they target.

## 10. Automated compliance audit

`scripts/commercial_audit.py --check` performs the machine-verifiable checks:

- regenerates and compares `THIRD_PARTY_LICENSES.md` against actual metadata
  (Rust workspace, Tauri lock, npm production dependencies);
- rejects prohibited, unlicensed, or unknown licenses (with the single
  reviewed `r-efi` OR-choice exception documented above);
- verifies required legal files exist and contain the required copyright,
  license, trademark-disclaimer, test-vector-attribution, privacy, security,
  commercial-readiness, and dependency-policy content;
- verifies Cargo/package/Tauri metadata consistency and `deny.toml` policy
  contents (explicit permissive `allow` list equal to the documented policy,
  no prohibited license tokens in it, documented prohibited families, and
  `sources` deny settings; cargo-deny 0.22 has no `deny`/`unlicensed` keys —
  everything outside `allow` is denied by default);
- scans `README.md`, `docs/*.md`, and `apps/desktop/src/**` for prohibited
  absolute comparison phrases, checks non-affiliation disclaimers in README
  and UI components, verifies self-authored icon presence and absence of
  brand-named asset files, external web fonts/images, and third-party
  copyright notices in source;
- verifies the demo seed secret appears only in the demo server and not in
  the desktop startup path or frontend bundle.

**Limits**: the audit is a heuristic static checker. It cannot determine
code similarity, trademark registrability, legal validity of nominative use,
or compliance with local laws. Those require human/legal review (below).

## 11. External legal steps (not yet completed)

The following are honest, outstanding external steps. This repository does
not claim they are complete:

- [ ] Trademark search and clearance for the "Radome" name and logo (all
      relevant classes and jurisdictions), and review of nominative use of
      third-party marks.
- [ ] Freedom-to-operate / patent search and analysis.
- [ ] Counsel review of a commercial EULA / Terms of Service, privacy policy,
      and this compliance document for target jurisdictions.
- [ ] Export-control / encryption classification and notification review.
- [ ] Confirmation of the copyright-holding legal entity/name (individual vs.
      company) and contributor license policy (CLA/DCO).
- [ ] DMCA designated agent registration if operating a public service or
      accepting user content from US users.
- [ ] Accessibility compliance review against applicable regulations/standards
      (e.g., EAA, ADA, WCAG) for commercial distribution.
- [ ] Legal review of third-party license notices (`THIRD_PARTY_LICENSES.md`)
      and MPL-2.0 compliance for the final distributed artifacts.

See `docs/COMMERCIAL_READINESS.md` for the broader pre-release checklist.
