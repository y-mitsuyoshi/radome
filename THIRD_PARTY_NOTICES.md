# Third-Party Notices & Commercial Licensing Compliance

## 1. Radome License & Commercial Use Policy

Radome is dual-licensed under your choice of either:

- **Apache License, Version 2.0** ([LICENSE-APACHE](./LICENSE-APACHE))
- **MIT License** ([LICENSE-MIT](./LICENSE-MIT))

Matching `Cargo.toml` (`license = "Apache-2.0 OR MIT"`), **commercial, proprietary, internal enterprise, SaaS, and redistributed binary use of Radome is 100% permitted**. You may build proprietary products on top of Radome or distribute Radome commercially without copyleft source-disclosure requirements on your own code, provided you retain the copyright and attribution notices in this file and in `LICENSE-MIT` / `LICENSE-APACHE`.

---

## 2. Executive Commercial-Use Compliance Summary

A full license audit was performed across all Rust workspace crates, Tauri v2 desktop dependencies, frontend npm runtime and development packages, Docker runtime packages, and OS WebView bindings.

| Layer / Artifact | Audited Packages | Commercial-Safe? | Strong Copyleft (GPL/AGPL/SSPL/BUSL/NC) | Weak Copyleft / Special Notes |
| --- | ---: | :---: | :---: | --- |
| **Root Rust Workspace** (`radome-core`, `radome-cli`, `radome-server`, `radome-sandbox`, etc.) | 318 third-party crates | **Yes (100% Permissive)** | **0** | **0** `MPL-2.0`. `r-efi` elected under `MIT`/`Apache-2.0`; `zstd-sys` elected under `BSD-3-Clause`. |
| **Tauri v2 Desktop Rust Crate** (`apps/desktop/src-tauri`) | 616 third-party crates (630 unique union with workspace) | **Yes** | **0** | **5** `MPL-2.0` unmodified transitive crates (scoped in `deny.toml` exceptions); **2** Windows-only `BSL-1.0` (Boost Software License 1.0, permissive — **not** Business Source License `BUSL-1.1`). |
| **Frontend Runtime npm Bundle** (`apps/desktop` production deps) | 23 packages | **Yes (100% Permissive)** | **0** | **0** `MPL-2.0`. 22 `MIT` + 1 `Apache-2.0 OR MIT` (`@tauri-apps/api`). |
| **Frontend Dev / Build / Test npm Tooling** (not shipped in runtime bundle) | 175 dev-only packages | **Yes** | **0** | **3** `MPL-2.0` (`lightningcss*`, build-time CSS bundler) + **1** `CC-BY-4.0` (`caniuse-lite`, build-time browser data, commercial-safe attribution-only). |
| **Docker Runtime Image** (`Dockerfile` / `debian:bookworm-slim`) | 4 installed OS packages | **Yes** | **0 linked** | `libdbus-1-3` elected under **AFL-2.1** (dual `AFL-2.1 OR GPL-2.0-or-later`); `curl` (MIT-like); `ca-certificates` (runtime data); `git` (standalone CLI for demo workspace seeding only, never linked). |
| **Desktop OS WebViews** (Linux / Windows / macOS) | OS-provided runtimes | **Yes** | **0 static** | Dynamically linked system WebViews (`WebKitGTK 4.1` LGPL-2.1+ on Linux, `WebView2` on Windows, `WKWebView` on macOS). |

### Key Compliance Notes

1. **Pure-Rust TLS (No OpenSSL)**: Radome uses `rustls` + `ring` (`Apache-2.0 AND ISC`) for TLS. `openssl-sys` and `native-tls` are explicitly banned in `deny.toml`. Only `openssl-probe` (`MIT OR Apache-2.0`) is included to locate OS CA trust paths.
2. **Embedded SQLite & QuickJS**:
   - `rusqlite` / `libsqlite3-sys@0.39.1` (`MIT`) bundles SQLite, whose upstream C source code is dedicated to the **Public Domain** (SQLite Blessing).
   - `rquickjs` / `rquickjs-sys@0.15.0` (`MIT`) bundles QuickJS, which is licensed under the **MIT License**.
3. **Dual-Licensed Crates Where Permissive Terms Are Elected**:
   - `r-efi@5.3.0`, `r-efi@7.2.0` (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`): Radome elects **MIT** or **Apache-2.0**; `LGPL-2.1-or-later` does not apply.
   - `zstd-sys@2.2.0+zstd.1.6.0` (`BSD-3-Clause AND BSD-2-Clause`; upstream Facebook Zstandard is dual-licensed `BSD-3-Clause OR GPL-2.0-only`): Radome elects **BSD-3-Clause**.
4. **Boost Software License 1.0 (`BSL-1.0`) Clarification**:
   - `clipboard-win@5.5.0`, `error-code@3.4.0` (Windows-only Tauri clipboard support), and `ryu@1.0.23` (`Apache-2.0 OR BSL-1.0`) use **Boost Software License 1.0** (`BSL-1.0`), which is a strictly permissive OSI-approved license — **not** the source-available Business Source License (`BUSL-1.1`).
5. **Docker Runtime Packages (`Dockerfile`)**:
   - **`libdbus-1-3`**: Dual-licensed under the **Academic Free License 2.1 (`AFL-2.1`) OR `GPL-2.0-or-later`**. Radome elects **`AFL-2.1`** (permissive, commercial-safe) for dynamic linkage via `libdbus-sys` (`Apache-2.0/MIT`) used by `keyring` secret-service integration on Linux.
   - **`ca-certificates`**: Mozilla root certificate bundle (`MPL-2.0` data + Debian packaging) consumed solely as OS trust-store PEM files at runtime.
   - **`curl`**: Permissive `curl` (MIT/X-derivative) license; invoked only as an external process by Docker `HEALTHCHECK`.
   - **`git`**: `GPL-2.0-only`; invoked strictly as an external standalone CLI executable during image build to initialize `/workspace` demo history. Radome does **not** link against `libgit2` or `git`. Commercial deployments that do not need the seeded demo workspace may remove `git` from custom runtime images.
6. **OS WebViews (Tauri v2 Desktop)**:
   - **Linux (`WebKitGTK 4.1` / `GTK 3` / `libsoup3`)**: Dynamically linked at runtime to OS-provided shared libraries (`LGPL-2.1-or-later` / `BSD-2-Clause`). Rust bindings (`webkit2gtk`, `webkit2gtk-sys`, `gtk-sys`) are `MIT`. Dynamic linking against system LGPL libraries complies with LGPL-2.1 Section 6 without imposing copyleft terms on Radome or proprietary derivatives.
   - **Windows (`Microsoft Edge WebView2`)**: System/Microsoft-provided Evergreen runtime accessed over OS COM interfaces via `webview2-com` (`MIT`).
   - **macOS (`Apple WKWebView` / `AppKit`)**: System frameworks dynamically linked from macOS via `objc2-*` (`Zlib OR Apache-2.0 OR MIT`).

---

## 3. Weak File-Level Copyleft (`MPL-2.0`) & Attribution-Only Notices

The Mozilla Public License 2.0 (`MPL-2.0`) is a **weak file-level copyleft** license compatible with commercial and proprietary software. None of the upstream `MPL-2.0` components below are modified by Radome; their unmodified upstream source code is available at the listed repositories.

### 3.1 Rust Tauri Desktop Transitive Dependencies (`MPL-2.0`)

> Explicitly restricted in `deny.toml` via `[licenses] exceptions` so no new `MPL-2.0` crate can enter the root workspace or desktop crate without explicit audit.

| Crate | Version | License | Scope | Dependency Chain | Upstream Source |
| --- | --- | --- | --- | --- | --- |
| `cssparser` | `0.36.0` | `MPL-2.0` | Tauri desktop only | `tauri` / `tauri-build` -> `tauri-utils` -> `dom_query` -> `cssparser` | <https://github.com/servo/rust-cssparser> |
| `cssparser-macros` | `0.6.1` | `MPL-2.0` | Tauri desktop (proc-macro) | `tauri-utils` -> `dom_query` -> `cssparser` -> `cssparser-macros` | <https://github.com/servo/rust-cssparser> |
| `dtoa-short` | `0.3.5` | `MPL-2.0` | Tauri desktop only | `tauri-utils` -> `dom_query` -> `cssparser` -> `dtoa-short` | <https://github.com/servo/dtoa-short> |
| `option-ext` | `0.2.0` | `MPL-2.0` | Tauri desktop only | `tauri` / `wry` -> `dirs` -> `dirs-sys` -> `option-ext` | <https://github.com/soc/option-ext> |
| `selectors` | `0.36.1` | `MPL-2.0` | Tauri desktop only | `tauri` / `tauri-build` -> `tauri-utils` -> `dom_query` -> `selectors` | <https://github.com/servo/stylo> |

### 3.2 Frontend Build/Dev-Only Dependencies (`MPL-2.0` & `CC-BY-4.0`)

> These packages are **devDependencies only** and are **not** bundled into Radome's production frontend assets.

| Package | Version | License | Scope | Role | Upstream Source |
| --- | --- | --- | --- | --- | --- |
| `lightningcss` | `1.33.0` | `MPL-2.0` | Dev/build only | CSS parser/minifier used by Vite / Tailwind CSS v4 | <https://github.com/parcel-bundler/lightningcss> |
| `lightningcss-linux-x64-gnu` | `1.33.0` | `MPL-2.0` | Dev/build only | Native Linux glibc binary for `lightningcss` | <https://github.com/parcel-bundler/lightningcss> |
| `lightningcss-linux-x64-musl` | `1.33.0` | `MPL-2.0` | Dev/build only | Native Linux musl binary for `lightningcss` | <https://github.com/parcel-bundler/lightningcss> |
| `caniuse-lite` | `1.0.30001835` | `CC-BY-4.0` | Dev/build only | Browser-support dataset used by Browserslist / Babel (attribution-only, commercial use permitted) | <https://github.com/browserslist/caniuse-lite> |

---

## 4. Frontend Runtime Production npm Packages (`apps/desktop`)

All **23** direct and transitive runtime production packages bundled into the Radome web/desktop UI are strictly permissive (`MIT` or `Apache-2.0 OR MIT`):

| Package | Version | License | Upstream Repository |
| --- | --- | --- | --- |
| `@codemirror/commands` | `6.11.2` | `MIT` | <https://code.haverbeke.berlin/codemirror/commands> |
| `@codemirror/lang-json` | `6.0.2` | `MIT` | <https://github.com/codemirror/lang-json> |
| `@codemirror/language` | `6.13.1` | `MIT` | <https://code.haverbeke.berlin/codemirror/language> |
| `@codemirror/state` | `6.7.6` | `MIT` | <https://code.haverbeke.berlin/codemirror/state> |
| `@codemirror/streamparser` | `6.0.0` | `MIT` | <https://code.haverbeke.berlin/codemirror/streamparser> |
| `@codemirror/view` | `6.44.3` | `MIT` | <https://code.haverbeke.berlin/codemirror/view> |
| `@lezer/common` | `1.5.7` | `MIT` | <https://code.haverbeke.berlin/lezer/common> |
| `@lezer/highlight` | `1.2.5` | `MIT` | <https://code.haverbeke.berlin/lezer/highlight> |
| `@lezer/json` | `1.0.3` | `MIT` | <https://github.com/lezer-parser/json> |
| `@lezer/lr` | `1.4.14` | `MIT` | <https://code.haverbeke.berlin/lezer/lr> |
| `@marijn/find-cluster-break` | `1.0.4` | `MIT` | <https://code.haverbeke.berlin/marijn/find-cluster-break> |
| `@tanstack/react-virtual` | `3.15.4` | `MIT` | <https://github.com/TanStack/virtual> |
| `@tanstack/virtual-core` | `3.22.2` | `MIT` | <https://github.com/TanStack/virtual> |
| `@tauri-apps/api` | `2.13.0` | `Apache-2.0 OR MIT` | <https://github.com/tauri-apps/tauri> |
| `@types/react` | `19.3.4` | `MIT` | <https://github.com/DefinitelyTyped/DefinitelyTyped> |
| `crelt` | `1.0.7` | `MIT` | <https://code.haverbeke.berlin/marijn/crelt> |
| `csstype` | `3.2.4` | `MIT` | <https://github.com/frenic/csstype> |
| `react` | `19.3.1` | `MIT` | <https://github.com/react/react> |
| `react-dom` | `19.3.1` | `MIT` | <https://github.com/react/react> |
| `scheduler` | `0.28.0` | `MIT` | <https://github.com/react/react> |
| `style-mod` | `4.1.5` | `MIT` | <https://code.haverbeke.berlin/marijn/style-mod> |
| `w3c-keyname` | `2.2.8` | `MIT` | <https://github.com/marijnh/w3c-keyname> |
| `zustand` | `5.1.0` | `MIT` | <https://github.com/pmndrs/zustand> |

---

## 5. Direct Rust Dependencies (Workspace + Tauri)

| Crate | Version | License | Scope | Upstream Repository |
| --- | --- | --- | --- | --- |
| `aho-corasick` | `1.1.5` | `Unlicense OR MIT` | workspace, tauri | <https://github.com/BurntSushi/aho-corasick> |
| `argon2` | `0.5.3` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/RustCrypto/password-hashes/tree/master/argon2> |
| `axum` | `0.8.9` | `MIT` | workspace, tauri | <https://github.com/tokio-rs/axum> |
| `base64` | `0.21.7` | `MIT OR Apache-2.0` | tauri | <https://github.com/marshallpierce/rust-base64> |
| `base64` | `0.22.1` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/marshallpierce/rust-base64> |
| `base64` | `0.23.1` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/marshallpierce/rust-base64> |
| `chacha20poly1305` | `0.10.1` | `Apache-2.0 OR MIT` | workspace, tauri | <https://github.com/RustCrypto/AEADs/tree/master/chacha20poly1305> |
| `clap` | `4.6.10` | `MIT OR Apache-2.0` | workspace | <https://github.com/clap-rs/clap> |
| `eventsource-stream` | `0.2.3` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/jpopesculian/eventsource-stream> |
| `futures-util` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/rust-lang/futures-rs> |
| `hmac` | `0.12.1` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/RustCrypto/MACs> |
| `keyring` | `3.6.3` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/hwchen/keyring-rs.git> |
| `prost` | `0.14.6` | `Apache-2.0` | workspace, tauri | <https://github.com/tokio-rs/prost> |
| `prost-reflect` | `0.16.5` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/andrewhickman/prost-reflect> |
| `protox` | `0.10.0` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/andrewhickman/protox> |
| `rand` | `0.10.5` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/rust-random/rand> |
| `rand` | `0.8.8` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/rust-random/rand> |
| `rand` | `0.9.5` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/rust-random/rand> |
| `reqwest` | `0.12.28` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/seanmonstar/reqwest> |
| `reqwest` | `0.13.5` | `MIT OR Apache-2.0` | tauri | <https://github.com/seanmonstar/reqwest> |
| `rquickjs` | `0.15.0` | `MIT` | workspace, tauri | <https://github.com/DelSkayn/rquickjs.git> |
| `rusqlite` | `0.41.1` | `MIT` | workspace, tauri | <https://github.com/rusqlite/rusqlite> |
| `rustls` | `0.23.49` | `Apache-2.0 OR ISC OR MIT` | workspace, tauri | <https://github.com/rustls/rustls> |
| `serde` | `1.0.230` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/serde-rs/serde> |
| `serde_json` | `1.0.157` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/serde-rs/json> |
| `serde_yaml_ng` | `0.10.0` | `MIT` | workspace, tauri | <https://github.com/acatton/serde-yaml-ng> |
| `sha2` | `0.10.9` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/RustCrypto/hashes> |
| `tauri` | `2.11.6` | `Apache-2.0 OR MIT` | tauri | <https://github.com/tauri-apps/tauri> |
| `tauri-build` | `2.6.3` | `Apache-2.0 OR MIT` | tauri | <https://github.com/tauri-apps/tauri> |
| `tauri-plugin-clipboard-manager` | `2.3.3` | `Apache-2.0 OR MIT` | tauri | <https://github.com/tauri-apps/plugins-workspace> |
| `tauri-plugin-dialog` | `2.7.3` | `Apache-2.0 OR MIT` | tauri | <https://github.com/tauri-apps/plugins-workspace> |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` | workspace | <https://github.com/Stebalien/tempfile> |
| `thiserror` | `1.0.69` | `MIT OR Apache-2.0` | tauri | <https://github.com/dtolnay/thiserror> |
| `thiserror` | `2.0.21` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/dtolnay/thiserror> |
| `time` | `0.3.55` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/time-rs/time> |
| `tokio` | `1.54.2` | `MIT` | workspace, tauri | <https://github.com/tokio-rs/tokio> |
| `tokio-tungstenite` | `0.30.0` | `MIT` | workspace, tauri | <https://github.com/snapview/tokio-tungstenite> |
| `tonic` | `0.14.11` | `MIT` | workspace, tauri | <https://github.com/grpc/grpc-rust> |
| `ulid` | `1.2.1` | `MIT` | workspace, tauri | <https://github.com/dylanhart/ulid-rs> |
| `url` | `2.5.9` | `MIT OR Apache-2.0` | workspace, tauri | <https://github.com/servo/rust-url> |
| `zeroize` | `1.9.2` | `Apache-2.0 OR MIT` | workspace, tauri | <https://github.com/RustCrypto/utils> |

---

## 6. Categorized Rust Crates by Notable License Family

### 6.1 `Unicode-3.0` (19 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `icu_collections` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_locale_core` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_normalizer` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_normalizer_data` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_properties` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_properties_data` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_provider` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `litemap` | `0.8.3` | `Unicode-3.0` | workspace, tauri |
| `potential_utf` | `0.1.6` | `Unicode-3.0` | workspace, tauri |
| `tinystr` | `0.8.5` | `Unicode-3.0` | workspace, tauri |
| `unicode-ident` | `1.0.27` | `(MIT OR Apache-2.0) AND Unicode-3.0` | workspace, tauri |
| `writeable` | `0.6.4` | `Unicode-3.0` | workspace, tauri |
| `yoke` | `0.8.4` | `Unicode-3.0` | workspace, tauri |
| `yoke-derive` | `0.8.4` | `Unicode-3.0` | workspace, tauri |
| `zerofrom` | `0.1.8` | `Unicode-3.0` | workspace, tauri |
| `zerofrom-derive` | `0.1.8` | `Unicode-3.0` | workspace, tauri |
| `zerotrie` | `0.2.5` | `Unicode-3.0` | workspace, tauri |
| `zerovec` | `0.11.9` | `Unicode-3.0` | workspace, tauri |
| `zerovec-derive` | `0.11.7` | `Unicode-3.0` | workspace, tauri |

### 6.2 `BSD-2-Clause` / `BSD-3-Clause` (19 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `alloc-no-stdlib` | `2.0.4` | `BSD-3-Clause` | tauri |
| `alloc-no-stdlib` | `3.0.0` | `BSD-3-Clause` | workspace, tauri |
| `alloc-stdlib` | `0.2.4` | `BSD-3-Clause` | tauri |
| `alloc-stdlib` | `0.3.0` | `BSD-3-Clause` | workspace, tauri |
| `brotli` | `8.0.4` | `BSD-3-Clause AND MIT` | tauri |
| `brotli` | `9.1.6` | `BSD-3-Clause AND MIT` | workspace, tauri |
| `brotli-decompressor` | `5.0.3` | `BSD-3-Clause/MIT` | tauri |
| `brotli-decompressor` | `6.4.2` | `BSD-3-Clause/MIT` | workspace, tauri |
| `matchit` | `0.8.4` | `MIT AND BSD-3-Clause` | workspace, tauri |
| `moxcms` | `0.8.2` | `BSD-3-Clause OR Apache-2.0` | tauri |
| `num_enum` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | tauri |
| `num_enum_derive` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | tauri |
| `pxfm` | `0.2.2` | `BSD-3-Clause OR Apache-2.0` | tauri |
| `subtle` | `2.6.1` | `BSD-3-Clause` | workspace, tauri |
| `zerocopy` | `0.8.66` | `BSD-2-Clause OR Apache-2.0 OR MIT` | workspace, tauri |
| `zerocopy-derive` | `0.8.66` | `BSD-2-Clause OR Apache-2.0 OR MIT` | workspace, tauri |
| `zstd` | `0.14.5` | `BSD-3-Clause` | workspace, tauri |
| `zstd-safe` | `8.4.0` | `BSD-3-Clause` | workspace, tauri |
| `zstd-sys` | `2.2.0+zstd.1.6.0` | `BSD-3-Clause AND BSD-2-Clause` | workspace, tauri |

### 6.3 `ISC` (7 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `hyper-rustls` | `0.27.11` | `Apache-2.0 OR ISC OR MIT` | workspace, tauri |
| `libloading` | `0.7.4` | `ISC` | tauri |
| `ring` | `0.17.14` | `Apache-2.0 AND ISC` | workspace, tauri |
| `rustls` | `0.23.49` | `Apache-2.0 OR ISC OR MIT` | workspace, tauri |
| `rustls-native-certs` | `0.8.5` | `Apache-2.0 OR ISC OR MIT` | workspace, tauri |
| `rustls-webpki` | `0.103.17` | `ISC` | workspace, tauri |
| `untrusted` | `0.9.0` | `ISC` | workspace, tauri |

### 6.4 `Zlib` (26 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `bytemuck` | `1.25.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `dispatch2` | `0.3.1` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `foldhash` | `0.1.5` | `Zlib` | tauri |
| `foldhash` | `0.2.0` | `Zlib` | workspace, tauri |
| `lru-slab` | `0.1.3` | `MIT OR Apache-2.0 OR Zlib` | workspace, tauri |
| `miniz_oxide` | `0.8.9` | `MIT OR Zlib OR Apache-2.0` | tauri |
| `miniz_oxide` | `0.9.1` | `MIT OR Zlib OR Apache-2.0` | workspace, tauri |
| `objc2-app-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-cloud-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-data` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-foundation` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-graphics` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-image` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-location` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-text` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-exception-helper` | `0.1.1` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-io-surface` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-quartz-core` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-ui-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-user-notifications` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-web-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `raw-window-handle` | `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | tauri |
| `tinyvec` | `1.13.3` | `Zlib OR Apache-2.0 OR MIT` | workspace, tauri |
| `zlib-rs` | `0.6.10` | `Zlib` | workspace, tauri |
| `zune-core` | `0.5.5` | `MIT OR Apache-2.0 OR Zlib` | tauri |
| `zune-jpeg` | `0.5.17` | `MIT OR Apache-2.0 OR Zlib` | tauri |

### 6.5 `BSL-1.0` (Boost Software License 1.0 — Permissive) (3 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `clipboard-win` | `5.5.0` | `BSL-1.0` | tauri |
| `error-code` | `3.4.0` | `BSL-1.0` | tauri |
| `ryu` | `1.0.23` | `Apache-2.0 OR BSL-1.0` | workspace, tauri |

### 6.6 `Apache-2.0 WITH LLVM-exception` (6 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `linux-raw-sys` | `0.12.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `rustix` | `1.1.6` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `target-lexicon` | `0.12.16` | `Apache-2.0 WITH LLVM-exception` | tauri |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `wasip2` | `1.0.4+wasi-0.2.12` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `wit-bindgen` | `0.57.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |

### 6.7 `Apache-2.0`-Only Crates (8 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `gethostname` | `1.1.0` | `Apache-2.0` | tauri |
| `miette` | `7.6.0` | `Apache-2.0` | workspace, tauri |
| `miette-derive` | `7.6.0` | `Apache-2.0` | workspace, tauri |
| `prost` | `0.14.6` | `Apache-2.0` | workspace, tauri |
| `prost-derive` | `0.14.6` | `Apache-2.0` | workspace, tauri |
| `prost-types` | `0.14.6` | `Apache-2.0` | workspace, tauri |
| `sync_wrapper` | `1.0.3` | `Apache-2.0` | workspace, tauri |
| `tao` | `0.35.3` | `Apache-2.0` | tauri |

### 6.8 `Unlicense` / `CC0-1.0` / `0BSD` / `MIT-0` (19 crates)

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `adler2` | `2.0.1` | `0BSD OR MIT OR Apache-2.0` | workspace, tauri |
| `aho-corasick` | `1.1.5` | `Unlicense OR MIT` | workspace, tauri |
| `byteorder` | `1.5.1` | `Unlicense OR MIT` | workspace, tauri |
| `byteorder-lite` | `0.1.0` | `Unlicense OR MIT` | tauri |
| `dunce` | `1.0.5` | `CC0-1.0 OR MIT-0 OR Apache-2.0` | tauri |
| `jiff` | `0.2.46` | `Unlicense OR MIT` | tauri |
| `jiff` | `1.1.1` | `Unlicense OR MIT` | tauri |
| `jiff-core` | `0.1.8` | `Unlicense OR MIT` | tauri |
| `jiff-core` | `1.1.1` | `Unlicense OR MIT` | tauri |
| `jiff-static` | `0.2.46` | `Unlicense OR MIT` | tauri |
| `jiff-static` | `1.1.1` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb` | `0.1.10` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb` | `1.0.0` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb-platform` | `0.1.3` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb-platform` | `1.0.0` | `Unlicense OR MIT` | tauri |
| `memchr` | `2.8.4` | `Unlicense OR MIT` | workspace, tauri |
| `same-file` | `1.0.6` | `Unlicense/MIT` | tauri |
| `walkdir` | `2.5.1` | `Unlicense/MIT` | tauri |
| `winapi-util` | `0.1.11` | `Unlicense OR MIT` | tauri |

---

## 7. Complete Inventory of All Audited Third-Party Dependencies

<details>
<summary><strong>All 630 Third-Party Rust Crates (Root Workspace + Tauri Desktop)</strong></summary>

| Crate | Version | License | Scope |
| --- | --- | --- | --- |
| `adler2` | `2.0.1` | `0BSD OR MIT OR Apache-2.0` | workspace, tauri |
| `aead` | `0.5.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `aho-corasick` | `1.1.5` | `Unlicense OR MIT` | workspace, tauri |
| `alloc-no-stdlib` | `2.0.4` | `BSD-3-Clause` | tauri |
| `alloc-no-stdlib` | `3.0.0` | `BSD-3-Clause` | workspace, tauri |
| `alloc-stdlib` | `0.2.4` | `BSD-3-Clause` | tauri |
| `alloc-stdlib` | `0.3.0` | `BSD-3-Clause` | workspace, tauri |
| `allocator-api2` | `0.2.22` | `MIT OR Apache-2.0` | workspace, tauri |
| `android_system_properties` | `0.1.7` | `MIT OR Apache-2.0` | tauri |
| `anstream` | `1.0.1` | `MIT OR Apache-2.0` | workspace |
| `anstyle` | `1.0.15` | `MIT OR Apache-2.0` | workspace |
| `anstyle-parse` | `1.0.1` | `MIT OR Apache-2.0` | workspace |
| `anstyle-query` | `1.1.6` | `MIT OR Apache-2.0` | workspace |
| `anstyle-wincon` | `3.0.12` | `MIT OR Apache-2.0` | workspace |
| `anyhow` | `1.0.105` | `MIT OR Apache-2.0` | workspace, tauri |
| `arboard` | `3.7.0` | `MIT OR Apache-2.0` | tauri |
| `argon2` | `0.5.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `async-compression` | `0.4.54` | `MIT OR Apache-2.0` | workspace, tauri |
| `async-trait` | `0.1.92` | `MIT OR Apache-2.0` | workspace, tauri |
| `atk` | `0.18.2` | `MIT` | tauri |
| `atk-sys` | `0.18.2` | `MIT` | tauri |
| `atomic-waker` | `1.1.2` | `Apache-2.0 OR MIT` | workspace, tauri |
| `autocfg` | `1.5.2` | `Apache-2.0 OR MIT` | workspace, tauri |
| `axum` | `0.8.9` | `MIT` | workspace, tauri |
| `axum-core` | `0.5.6` | `MIT` | workspace, tauri |
| `base64` | `0.21.7` | `MIT OR Apache-2.0` | tauri |
| `base64` | `0.22.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `base64` | `0.23.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `base64ct` | `1.8.3` | `Apache-2.0 OR MIT` | workspace, tauri |
| `bit-set` | `0.8.0` | `Apache-2.0 OR MIT` | tauri |
| `bit-vec` | `0.8.0` | `Apache-2.0 OR MIT` | tauri |
| `bitflags` | `1.3.2` | `MIT/Apache-2.0` | tauri |
| `bitflags` | `2.13.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `blake2` | `0.10.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `block-buffer` | `0.10.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `block-buffer` | `0.12.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `block2` | `0.6.2` | `MIT` | tauri |
| `brotli` | `8.0.4` | `BSD-3-Clause AND MIT` | tauri |
| `brotli` | `9.1.6` | `BSD-3-Clause AND MIT` | workspace, tauri |
| `brotli-decompressor` | `5.0.3` | `BSD-3-Clause/MIT` | tauri |
| `brotli-decompressor` | `6.4.2` | `BSD-3-Clause/MIT` | workspace, tauri |
| `bs58` | `0.5.1` | `MIT/Apache-2.0` | tauri |
| `bumpalo` | `3.20.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `bytemuck` | `1.25.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `byteorder` | `1.5.1` | `Unlicense OR MIT` | workspace, tauri |
| `byteorder-lite` | `0.1.0` | `Unlicense OR MIT` | tauri |
| `bytes` | `1.12.2` | `MIT` | workspace, tauri |
| `cairo-rs` | `0.18.5` | `MIT` | tauri |
| `cairo-sys-rs` | `0.18.2` | `MIT` | tauri |
| `camino` | `1.2.6` | `MIT OR Apache-2.0` | tauri |
| `cargo_metadata` | `0.19.2` | `MIT` | tauri |
| `cargo_toml` | `0.22.3` | `Apache-2.0 OR MIT` | tauri |
| `cargo-platform` | `0.1.9` | `MIT OR Apache-2.0` | tauri |
| `cc` | `1.15.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `cesu8` | `1.1.0` | `Apache-2.0/MIT` | tauri |
| `cfb` | `0.7.3` | `MIT` | tauri |
| `cfg_aliases` | `0.2.2` | `MIT` | workspace, tauri |
| `cfg-expr` | `0.15.8` | `MIT OR Apache-2.0` | tauri |
| `cfg-if` | `1.0.5` | `MIT OR Apache-2.0` | workspace, tauri |
| `chacha20` | `0.10.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `chacha20` | `0.9.1` | `Apache-2.0 OR MIT` | workspace, tauri |
| `chacha20poly1305` | `0.10.1` | `Apache-2.0 OR MIT` | workspace, tauri |
| `chrono` | `0.4.46` | `MIT OR Apache-2.0` | tauri |
| `cipher` | `0.4.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `clap` | `4.6.10` | `MIT OR Apache-2.0` | workspace |
| `clap_builder` | `4.6.10` | `MIT OR Apache-2.0` | workspace |
| `clap_derive` | `4.6.9` | `MIT OR Apache-2.0` | workspace |
| `clap_lex` | `1.1.2` | `MIT OR Apache-2.0` | workspace |
| `clipboard-win` | `5.5.0` | `BSL-1.0` | tauri |
| `colorchoice` | `1.0.6` | `MIT OR Apache-2.0` | workspace |
| `combine` | `4.6.10` | `MIT` | tauri |
| `compression-codecs` | `0.4.49` | `MIT OR Apache-2.0` | workspace, tauri |
| `compression-core` | `0.4.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `const-oid` | `0.10.3` | `Apache-2.0 OR MIT` | workspace, tauri |
| `cookie` | `0.18.4` | `MIT OR Apache-2.0` | tauri |
| `core-foundation` | `0.10.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `core-foundation` | `0.9.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `core-foundation-sys` | `0.8.7` | `MIT OR Apache-2.0` | workspace, tauri |
| `core-graphics` | `0.25.0` | `MIT OR Apache-2.0` | tauri |
| `core-graphics-types` | `0.2.0` | `MIT OR Apache-2.0` | tauri |
| `cpufeatures` | `0.2.17` | `MIT OR Apache-2.0` | workspace, tauri |
| `cpufeatures` | `0.3.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `crc32fast` | `1.5.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `crossbeam-channel` | `0.5.17` | `MIT OR Apache-2.0` | tauri |
| `crossbeam-utils` | `0.8.23` | `MIT OR Apache-2.0` | tauri |
| `crunchy` | `0.2.4` | `MIT` | tauri |
| `crypto-common` | `0.1.7` | `MIT OR Apache-2.0` | workspace, tauri |
| `crypto-common` | `0.2.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `cssparser` | `0.36.0` | `MPL-2.0` | tauri |
| `cssparser-macros` | `0.6.1` | `MPL-2.0` | tauri |
| `ctor` | `0.8.0` | `Apache-2.0 OR MIT` | tauri |
| `ctor-proc-macro` | `0.0.7` | `Apache-2.0 OR MIT` | tauri |
| `darling` | `0.24.1` | `MIT` | tauri |
| `darling_core` | `0.24.1` | `MIT` | tauri |
| `darling_macro` | `0.24.1` | `MIT` | tauri |
| `data-encoding` | `2.11.1` | `MIT` | workspace, tauri |
| `dbus` | `0.9.12` | `Apache-2.0/MIT` | workspace, tauri |
| `dbus-secret-service` | `4.2.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `deranged` | `0.5.9` | `MIT OR Apache-2.0` | workspace, tauri |
| `derive_more` | `2.1.1` | `MIT` | tauri |
| `derive_more-impl` | `2.1.1` | `MIT` | tauri |
| `digest` | `0.10.7` | `MIT OR Apache-2.0` | workspace, tauri |
| `digest` | `0.11.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `dirs` | `6.0.0` | `MIT OR Apache-2.0` | tauri |
| `dirs-sys` | `0.5.0` | `MIT OR Apache-2.0` | tauri |
| `dispatch2` | `0.3.1` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `displaydoc` | `0.2.7` | `MIT OR Apache-2.0` | workspace, tauri |
| `dlopen2` | `0.8.2` | `MIT` | tauri |
| `dlopen2_derive` | `0.4.3` | `MIT` | tauri |
| `dom_query` | `0.27.0` | `MIT` | tauri |
| `downcast-rs` | `1.2.1` | `MIT/Apache-2.0` | tauri |
| `dpi` | `0.1.2` | `Apache-2.0 AND MIT` | tauri |
| `dtoa` | `1.0.11` | `MIT OR Apache-2.0` | tauri |
| `dtoa-short` | `0.3.5` | `MPL-2.0` | tauri |
| `dtor` | `0.3.0` | `Apache-2.0 OR MIT` | tauri |
| `dtor-proc-macro` | `0.0.6` | `Apache-2.0 OR MIT` | tauri |
| `dunce` | `1.0.5` | `CC0-1.0 OR MIT-0 OR Apache-2.0` | tauri |
| `dyn-clone` | `1.0.20` | `MIT OR Apache-2.0` | tauri |
| `either` | `1.19.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `embed_plist` | `1.2.2` | `MIT OR Apache-2.0` | tauri |
| `embed-resource` | `3.0.12` | `MIT` | tauri |
| `equivalent` | `1.0.3` | `Apache-2.0 OR MIT` | workspace, tauri |
| `erased-serde` | `0.4.12` | `MIT OR Apache-2.0` | tauri |
| `errno` | `0.3.15` | `MIT OR Apache-2.0` | workspace, tauri |
| `error-code` | `3.4.0` | `BSL-1.0` | tauri |
| `eventsource-stream` | `0.2.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `fallible-iterator` | `0.3.0` | `MIT/Apache-2.0` | workspace, tauri |
| `fallible-streaming-iterator` | `0.1.9` | `MIT/Apache-2.0` | workspace, tauri |
| `fastrand` | `2.5.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `fax` | `0.2.7` | `MIT` | tauri |
| `fdeflate` | `0.3.7` | `MIT OR Apache-2.0` | tauri |
| `field-offset` | `0.3.7` | `MIT OR Apache-2.0` | tauri |
| `find-msvc-tools` | `0.1.18` | `MIT OR Apache-2.0` | workspace, tauri |
| `fixedbitset` | `0.5.9` | `MIT OR Apache-2.0` | tauri |
| `flate2` | `1.1.11` | `MIT OR Apache-2.0` | workspace, tauri |
| `fnv` | `1.0.7` | `Apache-2.0 / MIT` | workspace, tauri |
| `foldhash` | `0.1.5` | `Zlib` | tauri |
| `foldhash` | `0.2.0` | `Zlib` | workspace, tauri |
| `foreign-types` | `0.5.0` | `MIT/Apache-2.0` | tauri |
| `foreign-types-macros` | `0.2.4` | `MIT/Apache-2.0` | tauri |
| `foreign-types-shared` | `0.3.1` | `MIT/Apache-2.0` | tauri |
| `form_urlencoded` | `1.2.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `futures-channel` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `futures-core` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `futures-executor` | `0.3.34` | `MIT OR Apache-2.0` | tauri |
| `futures-io` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `futures-macro` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `futures-sink` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `futures-task` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `futures-util` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `gdk` | `0.18.2` | `MIT` | tauri |
| `gdk-pixbuf` | `0.18.5` | `MIT` | tauri |
| `gdk-pixbuf-sys` | `0.18.0` | `MIT` | tauri |
| `gdk-sys` | `0.18.2` | `MIT` | tauri |
| `gdkwayland-sys` | `0.18.2` | `MIT` | tauri |
| `gdkx11` | `0.18.2` | `MIT` | tauri |
| `gdkx11-sys` | `0.18.2` | `MIT` | tauri |
| `generic-array` | `0.14.7` | `MIT` | workspace, tauri |
| `gethostname` | `1.1.0` | `Apache-2.0` | tauri |
| `getrandom` | `0.2.17` | `MIT OR Apache-2.0` | workspace, tauri |
| `getrandom` | `0.3.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `getrandom` | `0.4.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `gio` | `0.18.4` | `MIT` | tauri |
| `gio-sys` | `0.18.1` | `MIT` | tauri |
| `glib` | `0.18.5` | `MIT` | tauri |
| `glib-macros` | `0.18.5` | `MIT` | tauri |
| `glib-sys` | `0.18.1` | `MIT` | tauri |
| `glob` | `0.3.4` | `MIT OR Apache-2.0` | tauri |
| `gobject-sys` | `0.18.0` | `MIT` | tauri |
| `gtk` | `0.18.2` | `MIT` | tauri |
| `gtk-sys` | `0.18.2` | `MIT` | tauri |
| `gtk3-macros` | `0.18.2` | `MIT` | tauri |
| `h2` | `0.4.21` | `MIT` | workspace, tauri |
| `half` | `2.7.1` | `MIT OR Apache-2.0` | tauri |
| `hashbrown` | `0.12.3` | `MIT OR Apache-2.0` | tauri |
| `hashbrown` | `0.15.5` | `MIT OR Apache-2.0` | tauri |
| `hashbrown` | `0.17.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `hashlink` | `0.12.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `heck` | `0.4.1` | `MIT OR Apache-2.0` | tauri |
| `heck` | `0.5.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `hex` | `0.4.3` | `MIT OR Apache-2.0` | tauri |
| `hmac` | `0.12.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `html5ever` | `0.38.0` | `MIT OR Apache-2.0` | tauri |
| `http` | `1.6.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `http-body` | `1.1.0` | `MIT` | workspace, tauri |
| `http-body-util` | `0.1.5` | `MIT` | workspace, tauri |
| `httparse` | `1.10.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `httpdate` | `1.0.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `hybrid-array` | `0.4.16` | `MIT OR Apache-2.0` | workspace, tauri |
| `hyper` | `1.13.1` | `MIT` | workspace, tauri |
| `hyper-rustls` | `0.27.11` | `Apache-2.0 OR ISC OR MIT` | workspace, tauri |
| `hyper-timeout` | `0.5.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `hyper-util` | `0.1.22` | `MIT` | workspace, tauri |
| `iana-time-zone` | `0.1.65` | `MIT OR Apache-2.0` | tauri |
| `iana-time-zone-haiku` | `0.1.2` | `MIT OR Apache-2.0` | tauri |
| `ico` | `0.5.0` | `MIT` | tauri |
| `icu_collections` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_locale_core` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_normalizer` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_normalizer_data` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_properties` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_properties_data` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `icu_provider` | `2.4.0` | `Unicode-3.0` | workspace, tauri |
| `ident_case` | `1.0.1` | `MIT/Apache-2.0` | tauri |
| `idna` | `1.1.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `idna_adapter` | `1.2.2` | `Apache-2.0 OR MIT` | workspace, tauri |
| `image` | `0.25.10` | `MIT OR Apache-2.0` | tauri |
| `indexmap` | `1.9.3` | `Apache-2.0 OR MIT` | tauri |
| `indexmap` | `2.15.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `infer` | `0.19.0` | `MIT` | tauri |
| `inout` | `0.1.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `ipnet` | `2.12.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `is_terminal_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | workspace |
| `itertools` | `0.15.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `itoa` | `1.0.19` | `MIT OR Apache-2.0` | workspace, tauri |
| `javascriptcore-rs` | `1.1.2` | `MIT` | tauri |
| `javascriptcore-rs-sys` | `1.1.1` | `MIT` | tauri |
| `jiff` | `0.2.46` | `Unlicense OR MIT` | tauri |
| `jiff` | `1.1.1` | `Unlicense OR MIT` | tauri |
| `jiff-core` | `0.1.8` | `Unlicense OR MIT` | tauri |
| `jiff-core` | `1.1.1` | `Unlicense OR MIT` | tauri |
| `jiff-static` | `0.2.46` | `Unlicense OR MIT` | tauri |
| `jiff-static` | `1.1.1` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb` | `0.1.10` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb` | `1.0.0` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb-platform` | `0.1.3` | `Unlicense OR MIT` | tauri |
| `jiff-tzdb-platform` | `1.0.0` | `Unlicense OR MIT` | tauri |
| `jni` | `0.21.1` | `MIT/Apache-2.0` | tauri |
| `jni-sys` | `0.3.1` | `MIT OR Apache-2.0` | tauri |
| `jni-sys` | `0.4.1` | `MIT OR Apache-2.0` | tauri |
| `jni-sys-macros` | `0.4.1` | `MIT OR Apache-2.0` | tauri |
| `jobserver` | `0.1.36` | `MIT OR Apache-2.0` | workspace, tauri |
| `js-sys` | `0.3.107` | `MIT OR Apache-2.0` | workspace, tauri |
| `json-patch` | `3.0.1` | `MIT/Apache-2.0` | tauri |
| `jsonptr` | `0.6.3` | `MIT OR Apache-2.0` | tauri |
| `keyboard-types` | `0.7.0` | `MIT OR Apache-2.0` | tauri |
| `keyring` | `3.6.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `libappindicator` | `0.9.0` | `Apache-2.0 OR MIT` | tauri |
| `libappindicator-sys` | `0.9.0` | `Apache-2.0 OR MIT` | tauri |
| `libc` | `0.2.192` | `MIT OR Apache-2.0` | workspace, tauri |
| `libdbus-sys` | `0.2.7` | `Apache-2.0/MIT` | workspace, tauri |
| `libloading` | `0.7.4` | `ISC` | tauri |
| `libredox` | `0.1.25` | `MIT` | tauri |
| `libsqlite3-sys` | `0.39.1` | `MIT` | workspace, tauri |
| `linux-raw-sys` | `0.12.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `litemap` | `0.8.3` | `Unicode-3.0` | workspace, tauri |
| `lock_api` | `0.4.14` | `MIT OR Apache-2.0` | workspace, tauri |
| `log` | `0.4.35` | `MIT OR Apache-2.0` | workspace, tauri |
| `logos` | `0.16.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `logos-codegen` | `0.16.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `logos-derive` | `0.16.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `lru-slab` | `0.1.3` | `MIT OR Apache-2.0 OR Zlib` | workspace, tauri |
| `markup5ever` | `0.38.0` | `MIT OR Apache-2.0` | tauri |
| `matchit` | `0.8.4` | `MIT AND BSD-3-Clause` | workspace, tauri |
| `memchr` | `2.8.4` | `Unlicense OR MIT` | workspace, tauri |
| `memoffset` | `0.9.1` | `MIT` | tauri |
| `miette` | `7.6.0` | `Apache-2.0` | workspace, tauri |
| `miette-derive` | `7.6.0` | `Apache-2.0` | workspace, tauri |
| `mime` | `0.3.18` | `MIT OR Apache-2.0` | workspace, tauri |
| `mime_guess` | `2.0.5` | `MIT` | workspace, tauri |
| `minimal-lexical` | `0.2.1` | `MIT/Apache-2.0` | workspace, tauri |
| `miniz_oxide` | `0.8.9` | `MIT OR Zlib OR Apache-2.0` | tauri |
| `miniz_oxide` | `0.9.1` | `MIT OR Zlib OR Apache-2.0` | workspace, tauri |
| `mio` | `1.2.6` | `MIT` | workspace, tauri |
| `moxcms` | `0.8.2` | `BSD-3-Clause OR Apache-2.0` | tauri |
| `muda` | `0.19.3` | `Apache-2.0 OR MIT` | tauri |
| `ndk` | `0.9.0` | `MIT OR Apache-2.0` | tauri |
| `ndk-sys` | `0.6.0+11769913` | `MIT OR Apache-2.0` | tauri |
| `new_debug_unreachable` | `1.0.6` | `MIT` | tauri |
| `nom` | `7.1.3` | `MIT` | workspace, tauri |
| `nom` | `8.0.0` | `MIT` | tauri |
| `num_enum` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | tauri |
| `num_enum_derive` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | tauri |
| `num-conv` | `0.2.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `num-traits` | `0.2.19` | `MIT OR Apache-2.0` | workspace, tauri |
| `objc2` | `0.6.5` | `MIT` | tauri |
| `objc2-app-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-cloud-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-data` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-foundation` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-graphics` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-image` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-location` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-core-text` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-encode` | `4.1.0` | `MIT` | tauri |
| `objc2-exception-helper` | `0.1.1` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-foundation` | `0.3.2` | `MIT` | tauri |
| `objc2-io-surface` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-quartz-core` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-ui-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-user-notifications` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `objc2-web-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | tauri |
| `once_cell` | `1.21.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `once_cell_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | workspace |
| `opaque-debug` | `0.3.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `openssl-probe` | `0.2.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `option-ext` | `0.2.0` | `MPL-2.0` | tauri |
| `ordered-float` | `2.10.1` | `MIT` | workspace, tauri |
| `os_pipe` | `1.2.4` | `MIT` | tauri |
| `pango` | `0.18.3` | `MIT` | tauri |
| `pango-sys` | `0.18.0` | `MIT` | tauri |
| `parking_lot` | `0.12.5` | `MIT OR Apache-2.0` | workspace, tauri |
| `parking_lot_core` | `0.9.12` | `MIT OR Apache-2.0` | workspace, tauri |
| `password-hash` | `0.5.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `percent-encoding` | `2.3.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `petgraph` | `0.8.3` | `MIT OR Apache-2.0` | tauri |
| `phf` | `0.13.1` | `MIT` | tauri |
| `phf_codegen` | `0.13.1` | `MIT` | tauri |
| `phf_generator` | `0.13.1` | `MIT` | tauri |
| `phf_macros` | `0.13.1` | `MIT` | tauri |
| `phf_shared` | `0.13.1` | `MIT` | tauri |
| `pin-project` | `1.2.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `pin-project-internal` | `1.2.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `pin-project-lite` | `0.2.19` | `Apache-2.0 OR MIT` | workspace, tauri |
| `pkg-config` | `0.3.34` | `MIT OR Apache-2.0` | workspace, tauri |
| `plist` | `1.10.5` | `MIT` | tauri |
| `png` | `0.17.16` | `MIT OR Apache-2.0` | tauri |
| `png` | `0.18.1` | `MIT OR Apache-2.0` | tauri |
| `poly1305` | `0.8.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `portable-atomic` | `1.15.0` | `Apache-2.0 OR MIT` | tauri |
| `portable-atomic-util` | `0.2.8` | `Apache-2.0 OR MIT` | tauri |
| `potential_utf` | `0.1.6` | `Unicode-3.0` | workspace, tauri |
| `powerfmt` | `0.2.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `ppv-lite86` | `0.2.21` | `MIT OR Apache-2.0` | workspace, tauri |
| `precomputed-hash` | `0.1.1` | `MIT` | tauri |
| `proc-macro-crate` | `1.3.1` | `MIT OR Apache-2.0` | tauri |
| `proc-macro-crate` | `2.0.2` | `MIT OR Apache-2.0` | tauri |
| `proc-macro-crate` | `3.5.0` | `MIT OR Apache-2.0` | tauri |
| `proc-macro-error` | `1.0.4` | `MIT OR Apache-2.0` | tauri |
| `proc-macro-error-attr` | `1.0.4` | `MIT OR Apache-2.0` | tauri |
| `proc-macro2` | `1.0.107` | `MIT OR Apache-2.0` | workspace, tauri |
| `prost` | `0.14.6` | `Apache-2.0` | workspace, tauri |
| `prost-derive` | `0.14.6` | `Apache-2.0` | workspace, tauri |
| `prost-reflect` | `0.16.5` | `MIT OR Apache-2.0` | workspace, tauri |
| `prost-types` | `0.14.6` | `Apache-2.0` | workspace, tauri |
| `protox` | `0.10.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `protox-parse` | `0.10.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `pxfm` | `0.2.2` | `BSD-3-Clause OR Apache-2.0` | tauri |
| `quick-error` | `2.0.1` | `MIT/Apache-2.0` | tauri |
| `quick-xml` | `0.41.0` | `MIT` | tauri |
| `quick-xml` | `0.42.0` | `MIT` | tauri |
| `quinn` | `0.11.12` | `MIT OR Apache-2.0` | workspace, tauri |
| `quinn-proto` | `0.11.19` | `MIT OR Apache-2.0` | workspace, tauri |
| `quinn-udp` | `0.5.16` | `MIT OR Apache-2.0` | workspace, tauri |
| `quote` | `1.0.47` | `MIT OR Apache-2.0` | workspace, tauri |
| `r-efi` | `5.3.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | workspace, tauri |
| `r-efi` | `7.2.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | workspace, tauri |
| `rand` | `0.10.5` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand` | `0.8.8` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand` | `0.9.5` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand_chacha` | `0.3.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand_chacha` | `0.9.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand_core` | `0.10.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand_core` | `0.6.4` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand_core` | `0.9.5` | `MIT OR Apache-2.0` | workspace, tauri |
| `rand_pcg` | `0.10.3` | `MIT OR Apache-2.0` | workspace, tauri |
| `raw-window-handle` | `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | tauri |
| `redox_syscall` | `0.5.18` | `MIT` | workspace, tauri |
| `redox_users` | `0.5.3` | `MIT` | tauri |
| `ref-cast` | `1.0.27` | `MIT OR Apache-2.0` | tauri |
| `ref-cast-impl` | `1.0.27` | `MIT OR Apache-2.0` | tauri |
| `regex` | `1.13.2` | `MIT OR Apache-2.0` | tauri |
| `regex-automata` | `0.4.19` | `MIT OR Apache-2.0` | workspace, tauri |
| `regex-syntax` | `0.8.12` | `MIT OR Apache-2.0` | workspace, tauri |
| `relative-path` | `2.1.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `reqwest` | `0.12.28` | `MIT OR Apache-2.0` | workspace, tauri |
| `reqwest` | `0.13.5` | `MIT OR Apache-2.0` | tauri |
| `rfd` | `0.16.1` | `MIT` | tauri |
| `ring` | `0.17.14` | `Apache-2.0 AND ISC` | workspace, tauri |
| `rquickjs` | `0.15.0` | `MIT` | workspace, tauri |
| `rquickjs-core` | `0.15.0` | `MIT` | workspace, tauri |
| `rquickjs-sys` | `0.15.0` | `MIT` | workspace, tauri |
| `rsqlite-vfs` | `0.2.0` | `MIT` | workspace, tauri |
| `rusqlite` | `0.41.1` | `MIT` | workspace, tauri |
| `rustc_version` | `0.4.1` | `MIT OR Apache-2.0` | tauri |
| `rustc-hash` | `2.1.5` | `Apache-2.0 OR MIT` | workspace, tauri |
| `rustix` | `1.1.6` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `rustls` | `0.23.49` | `Apache-2.0 OR ISC OR MIT` | workspace, tauri |
| `rustls-native-certs` | `0.8.5` | `Apache-2.0 OR ISC OR MIT` | workspace, tauri |
| `rustls-pki-types` | `1.16.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `rustls-webpki` | `0.103.17` | `ISC` | workspace, tauri |
| `rustversion` | `1.0.23` | `MIT OR Apache-2.0` | workspace, tauri |
| `ryu` | `1.0.23` | `Apache-2.0 OR BSL-1.0` | workspace, tauri |
| `same-file` | `1.0.6` | `Unlicense/MIT` | tauri |
| `schannel` | `0.1.31` | `MIT` | workspace, tauri |
| `schemars` | `0.8.22` | `MIT` | tauri |
| `schemars` | `0.9.0` | `MIT` | tauri |
| `schemars` | `1.2.3` | `MIT` | tauri |
| `schemars_derive` | `0.8.22` | `MIT` | tauri |
| `scopeguard` | `1.2.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `security-framework` | `2.11.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `security-framework` | `3.7.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `security-framework-sys` | `2.17.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `selectors` | `0.36.1` | `MPL-2.0` | tauri |
| `semver` | `1.0.28` | `MIT OR Apache-2.0` | tauri |
| `serde` | `1.0.230` | `MIT OR Apache-2.0` | workspace, tauri |
| `serde_core` | `1.0.230` | `MIT OR Apache-2.0` | workspace, tauri |
| `serde_derive` | `1.0.230` | `MIT OR Apache-2.0` | workspace, tauri |
| `serde_derive_internals` | `0.29.1` | `MIT OR Apache-2.0` | tauri |
| `serde_json` | `1.0.157` | `MIT OR Apache-2.0` | workspace, tauri |
| `serde_path_to_error` | `0.1.20` | `MIT OR Apache-2.0` | workspace, tauri |
| `serde_repr` | `0.1.21` | `MIT OR Apache-2.0` | tauri |
| `serde_spanned` | `0.6.9` | `MIT OR Apache-2.0` | tauri |
| `serde_spanned` | `1.1.3` | `MIT OR Apache-2.0` | tauri |
| `serde_urlencoded` | `0.7.1` | `MIT/Apache-2.0` | workspace, tauri |
| `serde_with` | `3.25.0` | `MIT OR Apache-2.0` | tauri |
| `serde_with_macros` | `3.25.0` | `MIT OR Apache-2.0` | tauri |
| `serde_yaml_ng` | `0.10.0` | `MIT` | workspace, tauri |
| `serde-untagged` | `0.1.9` | `MIT OR Apache-2.0` | tauri |
| `serde-value` | `0.7.0` | `MIT` | workspace, tauri |
| `serialize-to-javascript` | `0.1.2` | `MIT OR Apache-2.0` | tauri |
| `serialize-to-javascript-impl` | `0.1.2` | `MIT OR Apache-2.0` | tauri |
| `servo_arc` | `0.4.3` | `MIT OR Apache-2.0` | tauri |
| `sha1` | `0.11.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `sha2` | `0.10.9` | `MIT OR Apache-2.0` | workspace, tauri |
| `shlex` | `2.0.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `signal-hook-registry` | `1.4.9` | `MIT OR Apache-2.0` | workspace, tauri |
| `simd-adler32` | `0.3.10` | `MIT` | workspace, tauri |
| `siphasher` | `1.0.5` | `MIT OR Apache-2.0` | tauri |
| `slab` | `0.4.12` | `MIT` | workspace, tauri |
| `smallvec` | `1.16.7` | `MIT OR Apache-2.0` | workspace, tauri |
| `socket2` | `0.6.7` | `MIT OR Apache-2.0` | workspace, tauri |
| `softbuffer` | `0.4.8` | `MIT OR Apache-2.0` | tauri |
| `soup3` | `0.5.0` | `MIT` | tauri |
| `soup3-sys` | `0.5.0` | `MIT` | tauri |
| `sqlite-wasm-rs` | `0.6.3` | `MIT` | workspace, tauri |
| `stable_deref_trait` | `1.2.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `string_cache` | `0.9.0` | `MIT OR Apache-2.0` | tauri |
| `string_cache_codegen` | `0.6.1` | `MIT OR Apache-2.0` | tauri |
| `strsim` | `0.11.1` | `MIT` | workspace, tauri |
| `subtle` | `2.6.1` | `BSD-3-Clause` | workspace, tauri |
| `swift-rs` | `1.0.9` | `MIT OR Apache-2.0` | tauri |
| `syn` | `1.0.109` | `MIT OR Apache-2.0` | tauri |
| `syn` | `2.0.119` | `MIT OR Apache-2.0` | workspace, tauri |
| `syn` | `3.0.10` | `MIT OR Apache-2.0` | workspace, tauri |
| `sync_wrapper` | `1.0.3` | `Apache-2.0` | workspace, tauri |
| `synstructure` | `0.14.0` | `MIT` | workspace, tauri |
| `system-deps` | `6.2.2` | `MIT OR Apache-2.0` | tauri |
| `tao` | `0.35.3` | `Apache-2.0` | tauri |
| `tao-macros` | `0.1.4` | `MIT OR Apache-2.0` | tauri |
| `target-lexicon` | `0.12.16` | `Apache-2.0 WITH LLVM-exception` | tauri |
| `tauri` | `2.11.6` | `Apache-2.0 OR MIT` | tauri |
| `tauri-build` | `2.6.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-codegen` | `2.6.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-macros` | `2.6.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-plugin` | `2.6.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-plugin-clipboard-manager` | `2.3.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-plugin-dialog` | `2.7.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-plugin-fs` | `2.5.2` | `Apache-2.0 OR MIT` | tauri |
| `tauri-runtime` | `2.11.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-runtime-wry` | `2.11.4` | `Apache-2.0 OR MIT` | tauri |
| `tauri-utils` | `2.9.3` | `Apache-2.0 OR MIT` | tauri |
| `tauri-winres` | `0.3.7` | `MIT` | tauri |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` | workspace |
| `tendril` | `0.5.1` | `MIT OR Apache-2.0` | tauri |
| `thiserror` | `1.0.69` | `MIT OR Apache-2.0` | tauri |
| `thiserror` | `2.0.21` | `MIT OR Apache-2.0` | workspace, tauri |
| `thiserror-impl` | `1.0.69` | `MIT OR Apache-2.0` | tauri |
| `thiserror-impl` | `2.0.21` | `MIT OR Apache-2.0` | workspace, tauri |
| `tiff` | `0.11.3` | `MIT` | tauri |
| `time` | `0.3.55` | `MIT OR Apache-2.0` | workspace, tauri |
| `time-core` | `0.1.9` | `MIT OR Apache-2.0` | workspace, tauri |
| `time-macros` | `0.2.32` | `MIT OR Apache-2.0` | workspace, tauri |
| `tinystr` | `0.8.5` | `Unicode-3.0` | workspace, tauri |
| `tinyvec` | `1.13.3` | `Zlib OR Apache-2.0 OR MIT` | workspace, tauri |
| `tokio` | `1.54.2` | `MIT` | workspace, tauri |
| `tokio-macros` | `2.7.2` | `MIT` | workspace, tauri |
| `tokio-rustls` | `0.26.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `tokio-stream` | `0.1.19` | `MIT` | workspace, tauri |
| `tokio-tungstenite` | `0.30.0` | `MIT` | workspace, tauri |
| `tokio-util` | `0.7.20` | `MIT` | workspace, tauri |
| `toml` | `0.8.2` | `MIT OR Apache-2.0` | tauri |
| `toml` | `0.9.12+spec-1.1.0` | `MIT OR Apache-2.0` | tauri |
| `toml` | `1.2.3+spec-1.1.0` | `MIT OR Apache-2.0` | tauri |
| `toml_datetime` | `0.6.3` | `MIT OR Apache-2.0` | tauri |
| `toml_datetime` | `0.7.5+spec-1.1.0` | `MIT OR Apache-2.0` | tauri |
| `toml_datetime` | `1.1.3+spec-1.1.0` | `MIT OR Apache-2.0` | tauri |
| `toml_edit` | `0.19.15` | `MIT OR Apache-2.0` | tauri |
| `toml_edit` | `0.20.2` | `MIT OR Apache-2.0` | tauri |
| `toml_edit` | `0.25.22+spec-1.1.0` | `MIT OR Apache-2.0` | tauri |
| `toml_parser` | `1.1.7+spec-1.1.0` | `MIT OR Apache-2.0` | tauri |
| `toml_writer` | `1.2.0+spec-1.1.0` | `MIT OR Apache-2.0` | tauri |
| `tonic` | `0.14.11` | `MIT` | workspace, tauri |
| `tower` | `0.5.3` | `MIT` | workspace, tauri |
| `tower-http` | `0.6.11` | `MIT` | workspace, tauri |
| `tower-layer` | `0.3.3` | `MIT` | workspace, tauri |
| `tower-service` | `0.3.3` | `MIT` | workspace, tauri |
| `tracing` | `0.1.45` | `MIT` | workspace, tauri |
| `tracing-attributes` | `0.1.32` | `MIT` | workspace, tauri |
| `tracing-core` | `0.1.37` | `MIT` | workspace, tauri |
| `tray-icon` | `0.24.2` | `MIT OR Apache-2.0` | tauri |
| `tree_magic_mini` | `3.2.2` | `MIT` | tauri |
| `try-lock` | `0.2.5` | `MIT` | workspace, tauri |
| `tungstenite` | `0.30.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `typeid` | `1.0.3` | `MIT OR Apache-2.0` | tauri |
| `typenum` | `1.20.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `ulid` | `1.2.1` | `MIT` | workspace, tauri |
| `unic-char-property` | `0.9.0` | `MIT/Apache-2.0` | tauri |
| `unic-char-range` | `0.9.0` | `MIT/Apache-2.0` | tauri |
| `unic-common` | `0.9.0` | `MIT/Apache-2.0` | tauri |
| `unic-ucd-ident` | `0.9.0` | `MIT/Apache-2.0` | tauri |
| `unic-ucd-version` | `0.9.0` | `MIT/Apache-2.0` | tauri |
| `unicase` | `2.10.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `unicode-ident` | `1.0.27` | `(MIT OR Apache-2.0) AND Unicode-3.0` | workspace, tauri |
| `unicode-segmentation` | `1.14.0` | `MIT OR Apache-2.0` | tauri |
| `unicode-width` | `0.1.14` | `MIT OR Apache-2.0` | workspace, tauri |
| `universal-hash` | `0.5.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `unsafe-libyaml` | `0.2.11` | `MIT` | workspace, tauri |
| `untrusted` | `0.9.0` | `ISC` | workspace, tauri |
| `url` | `2.5.9` | `MIT OR Apache-2.0` | workspace, tauri |
| `urlpattern` | `0.3.0` | `MIT` | tauri |
| `utf_types` | `1.0.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `utf8_iter` | `1.1.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `utf8parse` | `0.2.2` | `Apache-2.0 OR MIT` | workspace |
| `uuid` | `1.29.3` | `Apache-2.0 OR MIT` | tauri |
| `vcpkg` | `0.2.15` | `MIT/Apache-2.0` | workspace, tauri |
| `version_check` | `0.9.5` | `MIT/Apache-2.0` | workspace, tauri |
| `version-compare` | `0.2.2` | `MIT` | tauri |
| `vswhom` | `0.1.0` | `MIT` | tauri |
| `vswhom-sys` | `0.1.3` | `MIT` | tauri |
| `walkdir` | `2.5.1` | `Unlicense/MIT` | tauri |
| `want` | `0.3.2` | `MIT` | workspace, tauri |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `wasip2` | `1.0.4+wasi-0.2.12` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `wasm-bindgen` | `0.2.130` | `MIT OR Apache-2.0` | workspace, tauri |
| `wasm-bindgen-futures` | `0.4.80` | `MIT OR Apache-2.0` | workspace, tauri |
| `wasm-bindgen-macro` | `0.2.130` | `MIT OR Apache-2.0` | workspace, tauri |
| `wasm-bindgen-macro-support` | `0.2.130` | `MIT OR Apache-2.0` | workspace, tauri |
| `wasm-bindgen-shared` | `0.2.130` | `MIT OR Apache-2.0` | workspace, tauri |
| `wasm-streams` | `0.4.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `wasm-streams` | `0.5.0` | `MIT OR Apache-2.0` | tauri |
| `wayland-backend` | `0.3.17` | `MIT` | tauri |
| `wayland-client` | `0.31.15` | `MIT` | tauri |
| `wayland-protocols` | `0.32.13` | `MIT` | tauri |
| `wayland-protocols-wlr` | `0.3.12` | `MIT` | tauri |
| `wayland-scanner` | `0.31.11` | `MIT` | tauri |
| `wayland-sys` | `0.31.11` | `MIT` | tauri |
| `web_atoms` | `0.2.6` | `MIT OR Apache-2.0` | tauri |
| `web-sys` | `0.3.107` | `MIT OR Apache-2.0` | workspace, tauri |
| `web-time` | `1.1.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `webkit2gtk` | `2.0.2` | `MIT` | tauri |
| `webkit2gtk-sys` | `2.0.2` | `MIT` | tauri |
| `webview2-com` | `0.38.2` | `MIT` | tauri |
| `webview2-com-macros` | `0.8.1` | `MIT` | tauri |
| `webview2-com-sys` | `0.38.2` | `MIT` | tauri |
| `weezl` | `0.1.12` | `MIT OR Apache-2.0` | tauri |
| `winapi` | `0.3.9` | `MIT/Apache-2.0` | tauri |
| `winapi-i686-pc-windows-gnu` | `0.4.0` | `MIT/Apache-2.0` | tauri |
| `winapi-util` | `0.1.11` | `Unlicense OR MIT` | tauri |
| `winapi-x86_64-pc-windows-gnu` | `0.4.0` | `MIT/Apache-2.0` | tauri |
| `window-vibrancy` | `0.6.0` | `Apache-2.0 OR MIT` | tauri |
| `windows` | `0.61.3` | `MIT OR Apache-2.0` | tauri |
| `windows_aarch64_gnullvm` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows_aarch64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_aarch64_gnullvm` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_aarch64_msvc` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows_aarch64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_aarch64_msvc` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_i686_gnu` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows_i686_gnu` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_i686_gnu` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_i686_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_i686_gnullvm` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_i686_msvc` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows_i686_msvc` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_i686_msvc` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_x86_64_gnu` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows_x86_64_gnu` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_x86_64_gnu` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_x86_64_gnullvm` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows_x86_64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_x86_64_gnullvm` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_x86_64_msvc` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows_x86_64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows_x86_64_msvc` | `0.53.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-collections` | `0.2.0` | `MIT OR Apache-2.0` | tauri |
| `windows-core` | `0.61.2` | `MIT OR Apache-2.0` | tauri |
| `windows-core` | `0.62.2` | `MIT OR Apache-2.0` | tauri |
| `windows-future` | `0.2.1` | `MIT OR Apache-2.0` | tauri |
| `windows-implement` | `0.60.2` | `MIT OR Apache-2.0` | tauri |
| `windows-interface` | `0.59.3` | `MIT OR Apache-2.0` | tauri |
| `windows-link` | `0.1.3` | `MIT OR Apache-2.0` | tauri |
| `windows-link` | `0.101.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-link` | `0.2.1` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-numerics` | `0.2.0` | `MIT OR Apache-2.0` | tauri |
| `windows-result` | `0.3.4` | `MIT OR Apache-2.0` | tauri |
| `windows-result` | `0.4.1` | `MIT OR Apache-2.0` | tauri |
| `windows-strings` | `0.4.2` | `MIT OR Apache-2.0` | tauri |
| `windows-strings` | `0.5.1` | `MIT OR Apache-2.0` | tauri |
| `windows-sys` | `0.101.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-sys` | `0.45.0` | `MIT OR Apache-2.0` | tauri |
| `windows-sys` | `0.52.0` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-sys` | `0.59.0` | `MIT OR Apache-2.0` | tauri |
| `windows-sys` | `0.60.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-sys` | `0.61.2` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-targets` | `0.42.2` | `MIT OR Apache-2.0` | tauri |
| `windows-targets` | `0.52.6` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-targets` | `0.53.5` | `MIT OR Apache-2.0` | workspace, tauri |
| `windows-threading` | `0.1.0` | `MIT OR Apache-2.0` | tauri |
| `windows-version` | `0.1.7` | `MIT OR Apache-2.0` | tauri |
| `winnow` | `0.5.40` | `MIT` | tauri |
| `winnow` | `0.7.15` | `MIT` | tauri |
| `winnow` | `1.0.5` | `MIT` | tauri |
| `winreg` | `0.56.0` | `MIT` | tauri |
| `wit-bindgen` | `0.57.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | workspace, tauri |
| `wl-clipboard-rs` | `0.9.5` | `MIT OR Apache-2.0` | tauri |
| `writeable` | `0.6.4` | `Unicode-3.0` | workspace, tauri |
| `wry` | `0.55.1` | `Apache-2.0 OR MIT` | tauri |
| `x11` | `2.21.0` | `MIT` | tauri |
| `x11-dl` | `2.21.0` | `MIT` | tauri |
| `x11rb` | `0.13.2` | `MIT OR Apache-2.0` | tauri |
| `x11rb-protocol` | `0.13.2` | `MIT OR Apache-2.0` | tauri |
| `yoke` | `0.8.4` | `Unicode-3.0` | workspace, tauri |
| `yoke-derive` | `0.8.4` | `Unicode-3.0` | workspace, tauri |
| `zerocopy` | `0.8.66` | `BSD-2-Clause OR Apache-2.0 OR MIT` | workspace, tauri |
| `zerocopy-derive` | `0.8.66` | `BSD-2-Clause OR Apache-2.0 OR MIT` | workspace, tauri |
| `zerofrom` | `0.1.8` | `Unicode-3.0` | workspace, tauri |
| `zerofrom-derive` | `0.1.8` | `Unicode-3.0` | workspace, tauri |
| `zeroize` | `1.9.2` | `Apache-2.0 OR MIT` | workspace, tauri |
| `zeroize_derive` | `1.5.0` | `Apache-2.0 OR MIT` | workspace, tauri |
| `zerotrie` | `0.2.5` | `Unicode-3.0` | workspace, tauri |
| `zerovec` | `0.11.9` | `Unicode-3.0` | workspace, tauri |
| `zerovec-derive` | `0.11.7` | `Unicode-3.0` | workspace, tauri |
| `zlib-rs` | `0.6.10` | `Zlib` | workspace, tauri |
| `zmij` | `1.0.23` | `MIT` | workspace, tauri |
| `zstd` | `0.14.5` | `BSD-3-Clause` | workspace, tauri |
| `zstd-safe` | `8.4.0` | `BSD-3-Clause` | workspace, tauri |
| `zstd-sys` | `2.2.0+zstd.1.6.0` | `BSD-3-Clause AND BSD-2-Clause` | workspace, tauri |
| `zune-core` | `0.5.5` | `MIT OR Apache-2.0 OR Zlib` | tauri |
| `zune-jpeg` | `0.5.17` | `MIT OR Apache-2.0 OR Zlib` | tauri |

</details>

<details>
<summary><strong>All 175 Dev / Build / Test npm Packages (<code>apps/desktop</code>, Not Bundled at Runtime)</strong></summary>

| Package | Version | License |
| --- | --- | --- |
| `@asamuzakjp/css-color` | `3.2.0` | `MIT` |
| `@babel/code-frame` | `7.29.20` | `MIT` |
| `@babel/compat-data` | `7.29.17` | `MIT` |
| `@babel/core` | `7.29.21` | `MIT` |
| `@babel/generator` | `7.29.21` | `MIT` |
| `@babel/helper-compilation-targets` | `7.29.17` | `MIT` |
| `@babel/helper-globals` | `7.29.17` | `MIT` |
| `@babel/helper-module-imports` | `7.29.17` | `MIT` |
| `@babel/helper-module-transforms` | `7.29.20` | `MIT` |
| `@babel/helper-plugin-utils` | `7.29.17` | `MIT` |
| `@babel/helper-string-parser` | `7.29.20` | `MIT` |
| `@babel/helper-validator-identifier` | `7.29.20` | `MIT` |
| `@babel/helper-validator-option` | `7.29.17` | `MIT` |
| `@babel/helpers` | `7.29.20` | `MIT` |
| `@babel/parser` | `7.29.21` | `MIT` |
| `@babel/plugin-transform-react-jsx-self` | `7.29.7` | `MIT` |
| `@babel/plugin-transform-react-jsx-source` | `7.29.7` | `MIT` |
| `@babel/template` | `7.29.17` | `MIT` |
| `@babel/traverse` | `7.29.20` | `MIT` |
| `@babel/types` | `7.29.20` | `MIT` |
| `@csstools/color-helpers` | `5.1.0` | `MIT-0` |
| `@csstools/css-calc` | `2.1.4` | `MIT` |
| `@csstools/css-color-parser` | `3.1.0` | `MIT` |
| `@csstools/css-parser-algorithms` | `3.0.5` | `MIT` |
| `@csstools/css-tokenizer` | `3.0.4` | `MIT` |
| `@esbuild/linux-x64` | `0.25.12` | `MIT` |
| `@jridgewell/gen-mapping` | `0.3.13` | `MIT` |
| `@jridgewell/remapping` | `2.3.5` | `MIT` |
| `@jridgewell/resolve-uri` | `3.1.3` | `MIT` |
| `@jridgewell/sourcemap-codec` | `1.6.0` | `MIT` |
| `@jridgewell/trace-mapping` | `0.3.31` | `MIT` |
| `@rolldown/pluginutils` | `1.0.0-beta.27` | `MIT` |
| `@rollup/rollup-linux-x64-gnu` | `4.71.1` | `MIT` |
| `@rollup/rollup-linux-x64-musl` | `4.71.1` | `MIT` |
| `@tailwindcss/node` | `4.3.5` | `MIT` |
| `@tailwindcss/oxide` | `4.3.5` | `MIT` |
| `@tailwindcss/oxide-linux-x64-gnu` | `4.3.5` | `MIT` |
| `@tailwindcss/oxide-linux-x64-musl` | `4.3.5` | `MIT` |
| `@tailwindcss/oxide-wasm32-wasi` | `4.3.5` | `MIT` |
| `@tailwindcss/vite` | `4.3.5` | `MIT` |
| `@tauri-apps/cli` | `2.13.1` | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-x64-gnu` | `2.13.1` | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-x64-musl` | `2.13.1` | `Apache-2.0 OR MIT` |
| `@types/babel__core` | `7.20.5` | `MIT` |
| `@types/babel__generator` | `7.27.1` | `MIT` |
| `@types/babel__template` | `7.4.4` | `MIT` |
| `@types/babel__traverse` | `7.28.0` | `MIT` |
| `@types/chai` | `5.2.3` | `MIT` |
| `@types/deep-eql` | `4.0.2` | `MIT` |
| `@types/estree` | `1.0.11` | `MIT` |
| `@types/react-dom` | `19.3.0` | `MIT` |
| `@vitejs/plugin-react` | `4.7.0` | `MIT` |
| `@vitest/expect` | `3.2.7` | `MIT` |
| `@vitest/mocker` | `3.2.7` | `MIT` |
| `@vitest/pretty-format` | `3.2.7` | `MIT` |
| `@vitest/runner` | `3.2.7` | `MIT` |
| `@vitest/snapshot` | `3.2.7` | `MIT` |
| `@vitest/spy` | `3.2.7` | `MIT` |
| `@vitest/utils` | `3.2.7` | `MIT` |
| `agent-base` | `7.1.4` | `MIT` |
| `assertion-error` | `2.0.1` | `MIT` |
| `asynckit` | `0.4.0` | `MIT` |
| `baseline-browser-mapping` | `2.11.45` | `Apache-2.0` |
| `browserslist` | `4.29.6` | `MIT` |
| `cac` | `6.7.14` | `MIT` |
| `call-bind-apply-helpers` | `1.0.2` | `MIT` |
| `caniuse-lite` | `1.0.30001835` | `CC-BY-4.0` |
| `chai` | `5.3.3` | `MIT` |
| `check-error` | `2.1.3` | `MIT` |
| `combined-stream` | `1.0.8` | `MIT` |
| `convert-source-map` | `2.0.0` | `MIT` |
| `cssstyle` | `4.6.0` | `MIT` |
| `data-urls` | `5.0.0` | `MIT` |
| `debug` | `4.4.3` | `MIT` |
| `decimal.js` | `10.6.0` | `MIT` |
| `deep-eql` | `5.0.2` | `MIT` |
| `delayed-stream` | `1.0.0` | `MIT` |
| `detect-libc` | `2.1.2` | `Apache-2.0` |
| `dunder-proto` | `1.0.1` | `MIT` |
| `electron-to-chromium` | `1.5.513` | `ISC` |
| `enhanced-resolve` | `5.27.3` | `MIT` |
| `entities` | `6.0.1` | `BSD-2-Clause` |
| `es-define-property` | `1.0.1` | `MIT` |
| `es-errors` | `1.3.0` | `MIT` |
| `es-module-lexer` | `1.7.0` | `MIT` |
| `es-object-atoms` | `1.1.2` | `MIT` |
| `es-set-tostringtag` | `2.1.0` | `MIT` |
| `esbuild` | `0.25.12` | `MIT` |
| `escalade` | `3.2.0` | `MIT` |
| `estree-walker` | `3.0.3` | `MIT` |
| `expect-type` | `1.4.0` | `Apache-2.0` |
| `fdir` | `6.5.0` | `MIT` |
| `form-data` | `4.0.7` | `MIT` |
| `function-bind` | `1.1.2` | `MIT` |
| `gensync` | `1.0.0-beta.2` | `MIT` |
| `get-intrinsic` | `1.3.0` | `MIT` |
| `get-proto` | `1.0.1` | `MIT` |
| `gopd` | `1.2.0` | `MIT` |
| `graceful-fs` | `4.2.12` | `BlueOak-1.0.0` |
| `has-symbols` | `1.1.0` | `MIT` |
| `has-tostringtag` | `1.0.2` | `MIT` |
| `hasown` | `2.0.4` | `MIT` |
| `html-encoding-sniffer` | `4.0.0` | `MIT` |
| `http-proxy-agent` | `7.0.2` | `MIT` |
| `https-proxy-agent` | `7.0.6` | `MIT` |
| `iconv-lite` | `0.6.3` | `MIT` |
| `is-potential-custom-element-name` | `1.0.1` | `MIT` |
| `jiti` | `2.7.0` | `MIT` |
| `js-tokens` | `4.0.0` | `MIT` |
| `js-tokens` | `9.0.1` | `MIT` |
| `jsdom` | `25.0.1` | `MIT` |
| `jsesc` | `3.1.0` | `MIT` |
| `json5` | `2.2.3` | `MIT` |
| `lightningcss` | `1.33.0` | `MPL-2.0` |
| `lightningcss-linux-x64-gnu` | `1.33.0` | `MPL-2.0` |
| `lightningcss-linux-x64-musl` | `1.33.0` | `MPL-2.0` |
| `loupe` | `3.2.1` | `MIT` |
| `lru-cache` | `10.4.3` | `ISC` |
| `lru-cache` | `5.1.1` | `ISC` |
| `magic-string` | `0.30.21` | `MIT` |
| `magic-string` | `1.5.1` | `MIT` |
| `math-intrinsics` | `1.1.0` | `MIT` |
| `mime-db` | `1.52.0` | `MIT` |
| `mime-types` | `2.1.35` | `MIT` |
| `ms` | `2.1.3` | `MIT` |
| `nanoid` | `3.3.20` | `MIT` |
| `node-releases` | `2.0.70` | `MIT` |
| `nwsapi` | `2.2.28` | `MIT` |
| `parse5` | `7.3.0` | `MIT` |
| `pathe` | `2.0.3` | `MIT` |
| `pathval` | `2.0.1` | `MIT` |
| `picocolors` | `1.1.1` | `ISC` |
| `picomatch` | `4.0.7` | `MIT` |
| `postcss` | `8.5.35` | `MIT` |
| `punycode` | `2.3.1` | `MIT` |
| `react-refresh` | `0.17.0` | `MIT` |
| `rollup` | `4.71.1` | `MIT` |
| `rrweb-cssom` | `0.7.1` | `MIT` |
| `rrweb-cssom` | `0.8.0` | `MIT` |
| `safer-buffer` | `2.1.2` | `MIT` |
| `saxes` | `6.0.0` | `ISC` |
| `semver` | `6.3.2` | `ISC` |
| `siginfo` | `2.0.0` | `ISC` |
| `source-map-js` | `1.3.0` | `BSD-3-Clause` |
| `stackback` | `0.0.2` | `MIT` |
| `std-env` | `3.10.0` | `MIT` |
| `strip-literal` | `3.1.0` | `MIT` |
| `symbol-tree` | `3.2.4` | `MIT` |
| `tailwindcss` | `4.3.5` | `MIT` |
| `tapable` | `2.3.6` | `MIT` |
| `tinybench` | `2.9.0` | `MIT` |
| `tinyexec` | `0.3.2` | `MIT` |
| `tinyglobby` | `0.2.17` | `MIT` |
| `tinypool` | `1.1.1` | `MIT` |
| `tinyrainbow` | `2.0.0` | `MIT` |
| `tinyspy` | `4.0.6` | `MIT` |
| `tldts` | `6.1.86` | `MIT` |
| `tldts-core` | `6.1.86` | `MIT` |
| `tough-cookie` | `5.1.2` | `BSD-3-Clause` |
| `tr46` | `5.1.1` | `MIT` |
| `typescript` | `5.9.3` | `Apache-2.0` |
| `update-browserslist-db` | `1.4.0` | `MIT` |
| `vite` | `6.4.6` | `MIT` |
| `vite-node` | `3.2.4` | `MIT` |
| `vitest` | `3.2.7` | `MIT` |
| `w3c-xmlserializer` | `5.0.0` | `MIT` |
| `webidl-conversions` | `7.0.0` | `BSD-2-Clause` |
| `whatwg-encoding` | `3.1.1` | `MIT` |
| `whatwg-mimetype` | `4.0.0` | `MIT` |
| `whatwg-url` | `14.2.0` | `MIT` |
| `why-is-node-running` | `2.3.0` | `MIT` |
| `ws` | `8.23.4` | `MIT` |
| `xml-name-validator` | `5.0.0` | `Apache-2.0` |
| `xmlchars` | `2.2.0` | `MIT` |
| `yallist` | `3.1.1` | `ISC` |

</details>

---

## 8. Continuous Commercial-License Enforcement in CI

Commercial license compliance is enforced automatically on every push and pull request in [`.github/workflows/ci.yml`](./.github/workflows/ci.yml):

1. **Rust Workspace & Tauri Desktop (`cargo-deny` job)**:
   - `cargo deny --locked check` (root workspace)
   - `cargo deny --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check` (Tauri desktop)
   - Configured in [`deny.toml`](./deny.toml) with strict permissive allowlist, `MPL-2.0` restricted to the 5 audited Tauri exceptions, zero ignored advisories, `yanked = "deny"`, and explicit crate bans (`openssl-sys`, `native-tls`, `serde_yaml`, `failure`, `error-chain`).
2. **Frontend npm Packages (`desktop-frontend-check` job)**:
   - `node scripts/check-licenses.mjs` (zero-dependency Node 22 ESM gate in [`scripts/check-licenses.mjs`](./scripts/check-licenses.mjs))
   - Scans every installed package in `apps/desktop/node_modules`, separates runtime vs devDependencies via `apps/desktop/pnpm-lock.yaml`, and fails immediately on any `GPL`, `AGPL`, `LGPL`, `SSPL`, `BUSL`, `CC-BY-NC`, `CC-BY-SA`, `CC-BY-ND`, or `UNLICENSED` dependency.

