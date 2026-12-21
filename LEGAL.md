# Legal, Trademark, Copyright, Privacy & Compliance Notice

> **Informational Notice:** This document summarizes Radome's licensing, trademark, copyright, privacy, cryptographic export, and authorized-use compliance posture. It is provided for engineering and operational transparency and does not constitute formal legal advice. Organizations releasing commercial products or distributing binaries through public app stores should review these items with qualified legal counsel.

---

## 1. Software License & Commercial Use

Radome is dual-licensed under the **Apache License, Version 2.0** ([LICENSE-APACHE](./LICENSE-APACHE)) and the **MIT License** ([LICENSE-MIT](./LICENSE-MIT)), at your option.

- **Commercial and proprietary use is fully permitted** under either license, subject to preserving copyright and license notices.
- All third-party Rust crates (root workspace and Tauri v2 desktop), frontend npm packages, Docker runtime packages, and OS WebView bindings are audited and documented in [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md).
- Continuous commercial-license gates run in CI ([`.github/workflows/ci.yml`](./.github/workflows/ci.yml)) via `cargo-deny` ([`deny.toml`](./deny.toml)) and [`scripts/check-licenses.mjs`](./scripts/check-licenses.mjs), rejecting strong-copyleft, source-available, non-commercial, and unlicensed dependencies (`GPL`, `AGPL`, `LGPL`, `SSPL`, `BUSL`, `CC-BY-NC`, `UNLICENSED`).

---

## 2. Trademarks & Non-Affiliation Disclaimer

**Radome is an independent software project.** Radome is **not affiliated with, sponsored by, endorsed by, or officially connected to** any third-party company, product, or service referenced in the application, documentation, or compatibility importers.

All third-party product names, service names, company names, and trademarks mentioned in Radome are the property of their respective owners and are used strictly under **nominative fair use** to describe file-format interoperability, standard authentication protocols, and user-configured BYOK (Bring Your Own Key) API endpoints:

| Referenced Mark / Product | Trademark Owner | Nominative Fair-Use Context in Radome |
| --- | --- | --- |
| **Insomnia** | Kong Inc. | Import compatibility for Insomnia v4/v5 export files and scripting shim |
| **Postman** | Postman, Inc. | Import compatibility for Postman v2.1 collections, environments, and `pm.*` scripting shim |
| **Bruno** | Bruno Software, Inc. / usebruno | Import compatibility for Bruno `.bru` request files |
| **OpenAI** | OpenAI, L.L.C. | Optional user-configured BYOK AI endpoint preset (`api.openai.com`) |
| **Anthropic**, **Claude** | Anthropic, PBC | Optional user-configured BYOK AI endpoint preset (`api.anthropic.com`) |
| **Google**, **Gemini**, **Google Cloud** | Google LLC | Optional user-configured BYOK AI endpoint preset & OAuth/service-account auth |
| **AWS**, **Amazon** | Amazon Web Services, Inc. | Standard AWS Signature Version 4 (`AWS SigV4`) request-signing protocol |
| **Microsoft**, **Windows**, **Edge WebView2** | Microsoft Corporation | Supported desktop OS target and OS-provided WebView runtime |
| **Apple**, **macOS**, **WKWebView** | Apple Inc. | Supported desktop OS target and OS-provided WebView framework |
| **Ollama** | Ollama | Default local loopback (`127.0.0.1`) AI endpoint preset |
| **Tauri** | Tauri Programme within The Commons Conservancy | Desktop application runtime framework (`Apache-2.0 OR MIT`) |
| **OpenAPI**, **GraphQL**, **gRPC** | Linux Foundation / GraphQL Foundation / CNCF | Industry-standard API specifications and transport protocols |
| **Docker** | Docker, Inc. | Container build and local demo runtime definitions |

### Pre-Release Brand & Trademark Clearance Notice

- Radome does **not** include any third-party logos, brand marks, or trade dress.
- Before public commercial launch, trademark registration, or distribution on public marketplaces (Apple App Store, Microsoft Store, Flathub, Homebrew, etc.) under the brand name **`Radome`** or reverse-DNS bundle identifier **`dev.radome.app`**, the commercial publisher **must perform formal trademark clearance searches** in target jurisdictions — including **J-PlatPat** (Japan Patent Office), **USPTO** (United States), **EUIPO**, and the **WIPO Global Brand Database** — specifically covering **Nice Class 9** (downloadable computer software and developer tools) and **Nice Class 42** (software-as-a-service and software engineering services).

---

## 3. Copyright & Originality Verification

- **100% Original Source Code & Fixtures:** All Radome Rust crates (`crates/**`), Tauri integration (`apps/desktop/src-tauri/src/**`), React/TypeScript frontend (`apps/desktop/src/**`), and demo workspace fixtures (`docker/demo-workspace/**`) are original works authored for Radome. No third-party source files are copied without compatible licensing and attribution.
- **Original Iconography:** Radome's application icon (`apps/desktop/src-tauri/icons/radome-icon.svg` and generated PNG/ICO/ICNS derivatives in `apps/desktop/public/` and `apps/desktop/src-tauri/icons/`) is original geometric artwork created specifically for Radome.
- **Zero Proprietary or External Web Fonts:** The desktop and web UI uses standard operating-system font stacks (`ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`) and enforces `font-src 'self' data:` in Tauri's Content Security Policy. No third-party copyrighted font files or external CDN fonts are bundled or fetched.
- **Third-Party License Obligations:** All `Apache-2.0`, `MIT`, `BSD`, `ISC`, `Zlib`, `Unicode-3.0`, `BSL-1.0` (Boost), and unmodified weak-copyleft `MPL-2.0` attributions are maintained in [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md).

---

## 4. Privacy & Data Protection Posture (APPI / GDPR / CCPA)

### 4.1 Zero Telemetry & Local-First Storage

- Radome operates as a **local-first** API workbench with **zero built-in telemetry, analytics, behavioral tracking, third-party ad SDKs, crash-reporting phone-home, or mandatory cloud accounts**.
- Workspaces, request files, environment files, cookies, response payload spills, and encrypted secret vaults are stored locally on the user's device.
- This architecture is designed to minimize personal-data processing and support compliance with major data-protection frameworks including Japan's **Act on the Protection of Personal Information (APPI / 個人情報保護法)**, the EU/UK **General Data Protection Regulation (GDPR)**, and the California **Consumer Privacy Act / CPRA (CCPA)**.

### 4.2 BYOK AI Assistant & Cloud Opt-In Responsibility

- By default, Radome's workspace AI policy is set to **`local_only`**, which blocks non-loopback AI endpoints and restricts requests to local loopback providers (e.g., local Ollama on `127.0.0.1`), paired with automated secret redaction and Dry-Run inspection before transmission.
- If a user or workspace administrator explicitly switches the AI policy to **`cloud_allowed`** and supplies their own API key (**BYOK**) for an external provider (such as OpenAI, Anthropic, Google Gemini, or a custom remote endpoint):
  1. Requests are transmitted directly from the user's device to the configured provider — Radome operates no intermediary proxy or telemetry server.
  2. Data handling, retention, and sub-processing are governed solely by the user's agreement and Data Processing Addendum (DPA) with that provider.
  3. The user/organization is solely responsible for verifying that prompts, headers, request/response bodies, personal data, or confidential secrets are legally permitted to be sent to the chosen cloud provider under applicable privacy laws and internal security policies.

---

## 5. Cryptography & Export Control Compliance

Radome incorporates standard, publicly available open-source cryptographic implementations solely for transport security, authentication, and local secret protection:

| Purpose | Standard Algorithms / Libraries | License |
| --- | --- | --- |
| Transport Layer Security (HTTPS, HTTP/2, WSS, gRPC) | `rustls` + `ring` (TLS 1.2 / 1.3; pure Rust, no OpenSSL) | `Apache-2.0`, `ISC`, `MIT` |
| Local Encrypted Vault (data-at-rest) | `XChaCha20-Poly1305` (AEAD), `Argon2id` (KDF), `zeroize` | `Apache-2.0 OR MIT` |
| Request Signing & Integrity (`AWS SigV4`, `Hawk`, `OAuth 2.0 PKCE`) | `HMAC-SHA256`, `SHA-256` (`hmac`, `sha2`) | `Apache-2.0 OR MIT` |
| OS Credential Storage | Native OS Keychain / Credential Manager / Secret Service (`keyring`) | `Apache-2.0 OR MIT` |

### Export Control & App Store Distribution Awareness

- As publicly available open-source software using standard encryption algorithms, Radome's source code generally aligns with the **U.S. Export Administration Regulations (EAR) ECCN 5D002 / License Exception TSU (15 CFR § 740.13(e))** publicly available encryption source-code notification framework, as well as equivalent **Japan FEFTA (外国為替及び外国貿易法 / 外為法)** open-source / mass-market cryptography provisions.
- **Commercial Distributors & Store Publishers:** Before distributing compiled commercial binaries on the **Apple App Store** (macOS/iOS), **Microsoft Store**, or internationally, the publisher must complete applicable export-compliance declarations (such as Apple's `ITSAppUsesNonExemptEncryption` questionnaire, U.S. BIS self-classification / annual reporting if applicable, and sanctions screening) under their own legal entity.

---

## 6. Authorized Testing & Computer Security Laws

Radome is a developer API workbench capable of sending arbitrary HTTP, GraphQL, gRPC, WebSocket, SSE, and MCP requests, executing automated collection runs, and running scripted assertions.

- **Authorized Targets Only:** You may use Radome **only against systems, networks, APIs, and environments that you own or for which you have explicit, prior written authorization** to test.
- **Compliance with Computer Crime Statutes:** Unauthorized scanning, credential stuffing, automated load generation, fuzzing, or exploitation against third-party systems without permission is strictly prohibited and may violate criminal and civil laws, including:
  - **Japan:** Act on Prohibition of Unauthorized Computer Access (**不正アクセス行為の禁止等に関する法律 / 不正アクセス禁止法**) and Penal Code provisions on obstruction of business (**電子計算機損壊等業務妨害罪**).
  - **United States:** Computer Fraud and Abuse Act (**CFAA, 18 U.S.C. § 1030**).
  - **United Kingdom:** Computer Misuse Act 1990.
  - **European Union & Other Jurisdictions:** Equivalent national cybercrime and unauthorized-access statutes.
- Radome includes safeguards such as production-environment confirmation prompts and local demo sandboxes (`radome-sandbox` on `127.0.0.1`) to help prevent accidental requests against live production systems, but **the operator bears sole legal responsibility for all network traffic initiated using Radome**.
