# Technical Architecture & Design: Radome

| 項目 | 内容 |
| --- | --- |
| ドキュメント名 | Radome Technical Architecture & Design |
| バージョン | 1.1（Milestone 1 時点の記述 + 2026-12-21 feature expansion 追補 §14） |
| 最終更新 | 2026-12-21 |
| 関連ドキュメント | `docs/PRD.md`（製品要件）、`docs/REQUIREMENTS.md`（要件 ID・AC・M1 トレーサビリティ）、`docs/TEAM_SHARING.md`（チーム共有・Vault・バンドル）、`docs/PARITY_AUDIT.md`（機能監査）、`docs/LEGAL_COMPLIANCE.md`・`docs/COMMERCIAL_READINESS.md`・`docs/DEPENDENCY_POLICY.md`（法務・商用・依存）、`SECURITY.md`・`PRIVACY.md`、`.agent/rules/guardrails.md`（不変条件）、`docs/ANTIGRAVITY_PROMPT.md`（実装エージェント向け初期プロンプト）、`README.md` |

> **実装状況の扱い**: 本書は M1 時点のリポジトリの実装と、M2 以降の計画を明確に区別して記述する。「現行」はリポジトリに存在するコード、「計画（M2+）」は未実装の設計である。テストの合否は記載しない（検証担当の記録を正とする）。**M1 以降の実装（Milestone 2〜6 および 2026-12-21 の feature expansion）は §14 に追補としてまとめる**。M1 時点の記述で現在と異なる箇所（クレート数 9 → 12、IPC コマンド 28 → 40、`.radome/settings.yaml` 追加、フロントエンドテスト件数等）は §14 の記載を優先する。
>
> **第三者商標・非提携の免責**: Radome は独立したプロジェクトであり、Kong Inc.（Insomnia）、Postman, Inc.、Bruno、OpenAI、Anthropic、Google、Ollama その他いかなる第三者の関係会社・提携先・後援者でもない。第三者の名称・商標・ロゴは各権利者に帰属し、本書での名指しは事実的な識別および互換性・相互運用性の説明のみを目的とする（`docs/LEGAL_COMPLIANCE.md` 参照）。

---

## 1. 統一識別子・命名マッピング

| 項目 | 確定値 | 用途・備考 |
| --- | --- | --- |
| リポジトリ名 | `radome` | GitHub リポジトリ・Cargo Workspace 名 |
| アプリ表示名 | `Radome` | ウィンドウタイトル・インストーラ表示名 |
| App Identifier | `dev.radome.app` | macOS Bundle ID / Windows MSIX / Linux AppID |
| デスクトップパッケージ名 | `radome-desktop` | `apps/desktop/package.json`（`private: true`）・`src-tauri/Cargo.toml` のパッケージ名（lib 名 `radome_desktop_lib`） |
| CLI バイナリ名 | `radome` | `radome init`, `radome send`, `radome run`, `radome import`, `radome snippet`, `radome lint`, `radome mock`, `radome export-bundle`, `radome import-bundle` |
| クレート命名 | `radome-core`, `radome-crypto`, `radome-protocols`, `radome-auth`, `radome-script`, `radome-mock`, `radome-compat`, `radome-ai`, `radome-app-core`, `radome-server`, `radome-sandbox`, `radome-cli` | 役割ごとに責務・依存境界を分離（workspace メンバーは **12 クレート**。M1 時点は 9、M2〜M6 で `radome-app-core` / `radome-server` / `radome-sandbox` を追加） |
| Tauri クレート | `apps/desktop/src-tauri`（`radome-desktop`） | workspace から `exclude`（理由は §3.1）。独自の lints と CI ジョブ `tauri-check` を持つ。IPC コマンドは 40（§14） |
| ワークスペース設定 DIR | `.radome/` | Git 管理下の `workspace.yaml`、`settings.yaml`（`active_env`）、任意で `secrets.vault.enc` を格納 |
| ローカルデータ DIR | OS 標準パス配下の `radome` | Windows: `%LOCALAPPDATA%\radome` / macOS: `~/Library/Application Support/dev.radome.app` / Linux: `~/.local/share/radome` |
| OS キーチェーンサービス名 | `dev.radome.app` | Credential Manager / Keychain / Secret Service の名前空間。アカウント名は `<scope>:<key>` |
| 一時スピル DIR | Tauri: アプリキャッシュ DIR / CLI: OS 一時 DIR | Tauri は `app_cache_dir()` 配下の専用ディレクトリ（OS 標準のキャッシュ領域。正確なパスは Tauri に従う）、CLI は `<temp>/radome-cli-spill` |
| カスタム URI プロトコル | `radome-payload://` | 256 KiB 超レスポンスのレンジ読み出し専用（Windows WebView2 互換: `http://radome-payload.localhost`） |
| ディープリンクスキーム | `radome://` | OAuth 2.0 コールバック（`radome://oauth/callback`）等 |
| 環境変数プレフィックス | `RADOME_` | CI 実行時のヘッドレス設定（`RADOME_VAULT_PASSPHRASE` 等、M2 以降で利用） |
| dev 用 mock IPC フラグ | `VITE_RADOME_MOCK` | dev ビルドかつ Tauri ランタイム外でのみ mock 有効。`0`/`false`/`no`/`off`（大文字小文字不問）で無効化。Tauri 実行時は常に実バックエンド（§11） |
| スキーマバージョン | `schema_version: 1` / Vault `version: 1` | Git 管理 YAML と Vault ファイル形式の版数 |

---

## 2. 技術スタック選定

### 2.1 Rust ワークスペース（現行 M1 / 計画 M2+）

| レイヤー | M1 現行（`Cargo.toml` に存在） | 計画（M2+ で追加） | 選定理由 |
| --- | --- | --- | --- |
| 言語・ビルド | Rust edition 2024 / `rust-version = "1.89"`（workspace と `apps/desktop/src-tauri` manifest の双方とも 1.89。`rusqlite 0.41.1` が 1.89.0、`time 0.3.55` が 1.88.0 を要求）、resolver 2、version `0.1.0`、license `Apache-2.0 OR MIT`、release profile（`lto = "thin"`, `codegen-units = 1`, `opt-level = 3`, `strip = "symbols"`, `panic = "abort"`） | — | 2024 edition と MSRV 1.89+ を前提にした安全性・性能 |
| Lint 方針 | `[workspace.lints.rust]`: `unsafe_code = "deny"`, `missing_debug_implementations = "warn"`, `rust_2018_idioms`。`[workspace.lints.clippy]`: `all`/`pedantic` warn、`unwrap_used`/`expect_used`/`panic`/`todo`/`unimplemented`/`dbg_macro`/`print_stdout`/`print_stderr` deny。`clippy.toml` でテスト内の unwrap/expect/panic/dbg を許可 | 維持 | panic しにくい本番コードの強制 |
| 非同期・エラー・直列化 | `tokio`（full）、`futures-util`、`thiserror` 2、`serde`、`serde_json`、`serde_yaml_ng` 0.10、`url` 2、`ulid` 1、`time` 0.3（features: `serde`, `macros`）、`base64` 0.22 | — | 型付きエラー、ULID による ID、決定的 YAML。`chrono` は RUSTSEC-2026-0543（unmaintained）対応で削除し、`time::OffsetDateTime` を `radome-core`（Cookie 期限）と `radome-auth`（SigV4 タイムスタンプ）で使用 |
| 暗号・キーチェーン | `zeroize`、`chacha20poly1305` 0.10、`argon2` 0.5、`hkdf` 0.12、`hmac` 0.12、`sha2` 0.10、`rand` 0.8、`keyring` 3（`apple-native`, `windows-native`, `sync-secret-service`）、`aho-corasick` 1 | — | OS ネイティブ資格情報保管、XChaCha20-Poly1305、Argon2id、O(N) スクラブ |
| HTTP / TLS | `reqwest` 0.12（`default-features = false`; `rustls-tls-native-roots`, `http2`, `stream`, `gzip`, `brotli`, `zstd`, `multipart`, `socks`, `json`）、`rustls` 0.23（`ring`, `std`, `tls12`） | `rustls-platform-verifier`（OS 証明書ストア統合）、`hyper`、`tokio-tungstenite`、`eventsource-stream`、`cookie_store`、HTTP/3（QUIC）クレート | メモリ安全な TLS、ストリーミング、OS 標準ルート証明書 |
| gRPC / Protobuf | — | `tonic`, `prost`, `prost-reflect`, `protox` | `protox` により外部 `protoc` 不要 |
| ローカル DB | `rusqlite` 0.41（`bundled`, `modern_sqlite`。Cargo.lock 解決: `rusqlite 0.41.1` / `libsqlite3-sys 0.39.1`、同梱 SQLite >= 3.54 で RUSTSEC-2026-0459 を解消） | `notify`（ファイル監視） | FTS5 + WAL を OS 依存なしで同梱 |
| モック・CLI | `axum` 0.8、`clap` 4（derive）、`tempfile` 3（dev-dependency、テスト用一時ディレクトリ） | — | 内蔵モックサーバー、単一バイナリ CLI |
| スクリプト | —（`radome-script` は現行の定数・アサーション・Diff のみ） | `rquickjs`（QuickJS-NG） | メモリ上限・CPU タイムアウト付きサンドボックス |

> 補足: 上記は M1 時点の構成記録である。M2〜M6 で gRPC（`tonic` / `prost` / `prost-reflect` / `protox`）、WebSocket（`tokio-tungstenite`）、SSE（`eventsource-stream`）、スクリプト（`rquickjs`）等が追加され、現行の `[workspace.dependencies]` は §14.1 を参照。`Cargo.toml` に `hkdf` は存在しない。`deny.toml` は `advisories.ignore = []` のまま（`bans.wildcards` は `"warn"`）で、依存更新（`rusqlite 0.41.1` / `libsqlite3-sys 0.39.1`、`chrono` → `time 0.3.55`）により RUSTSEC-2026-0459 / RUSTSEC-2026-0543 を解消した。依存の最終状態・ライセンス監査・削除/保持の判断は `docs/DEPENDENCY_POLICY.md` と `THIRD_PARTY_LICENSES.md` を正とする。

### 2.2 フロントエンド（`apps/desktop`）

| 項目 | 現行 |
| --- | --- |
| フレームワーク | TypeScript 5.7 + React 19 + Vite 6 + Tailwind CSS v4（`@tailwindcss/vite`） |
| 状態管理・仮想化・エディタ | Zustand 5、`@tanstack/react-virtual` 3.11、CodeMirror 6（`@codemirror/{state,view,commands,language,lang-json}`） |
| Tauri 連携 | `@tauri-apps/api` 2.2（`invoke`）、`@tauri-apps/cli` 2.2 |
| テスト | Vitest 3 + jsdom 25（DOM コンポーネントテスト用 devDependency。`pnpm test` = `vitest run`）。M1 時点は 5 ファイル 49 件（`payloadRange.test.ts` 12, `tauri.test.ts` 15, `mockIpc.test.ts` 8, `useRadomeStore.test.ts` 8, `VirtualizedResponseViewer.test.tsx` 6）。M2〜M6・feature expansion で `responseUtils` / `prodBundle` / `RadomeDesktop` / `mediaTypes` / `environmentUtils` / `useWorkspaceStore` / `RequestPane` / `ResponsePane` / `EnvironmentVaultDrawer` 等のテストが追加。M5 再検証スナップショット（2026-12-21、検証ログ参照）: 15 ファイル / 184 件（`theme.test.ts` 7 件を含む） |
| スクリプト | `dev`（vite, port 1420 / strictPort）、`build`（vite build）、`typecheck`（`tsc --noEmit`）、`test`（vitest run）、`check`（`typecheck && test && build`）、`tauri` |
| 環境変数型 | `src/vite-env.d.ts` に `ImportMetaEnv.VITE_RADOME_MOCK?: string` を定義 |
| Lint | 専用 ESLint スクリプトは未設定（`check` は typecheck + test + build。ドキュメント・guardrails もこの実態に合わせる） |
| 型設定 | `strict: true`、`noUnusedLocals`、`noUnusedParameters`、`noFallthroughCasesInSwitch`、`moduleResolution: "bundler"`、`jsx: "react-jsx"` |

### 2.3 Tauri バックエンド（`apps/desktop/src-tauri`）

| 項目 | 現行 |
| --- | --- |
| クレート | `radome-desktop`（edition 2024 / rust-version 1.89 / license `Apache-2.0 OR MIT`。authors/description/repository/homepage 等のメタデータは C1 が整備し、最終状態は `apps/desktop/src-tauri/Cargo.toml` と `docs/COMMERCIAL_READINESS.md` を参照）。`[lib] name = "radome_desktop_lib"`, `crate-type = ["staticlib", "cdylib", "rlib"]`。独自の `apps/desktop/src-tauri/Cargo.lock` を保持 |
| 依存 | `tauri` 2、`tauri-plugin-dialog` 2、`tauri-plugin-clipboard-manager` 2、`tauri-build` 2（build）、`radome-app-core` / `radome-ai` / `radome-core` / `radome-crypto` / `radome-protocols`（path 依存）等。未使用依存の整理結果は `docs/DEPENDENCY_POLICY.md` を参照（M1 時点は `serde`、`serde_json`、`thiserror` 2、`tokio`（full）、`ulid` 1、`url` 2 を含んでいた） |
| Lints | workspace を継承せず独自設定: `[lints.rust] unsafe_code = "deny"`、`[lints.clippy] all = "warn"`、`unwrap_used` / `expect_used` / `panic` / `todo` / `unimplemented` / `dbg_macro` / `print_stdout` / `print_stderr` = `"deny"` |
| プラグイン | dialog（open/save）、clipboard-manager（read/write text）のみ。shell プラグイン・fs プラグインは不使用 |

---

## 3. リポジトリ・Cargo Workspace 構成

### 3.1 ワークスペース方針

- ルート `Cargo.toml` の workspace メンバーは `crates/*` の **12 クレート**（M1 時点は 9。`radome-app-core`、`radome-server`、`radome-sandbox` を追加）。
- `apps/desktop/src-tauri` は `exclude = ["apps/desktop/src-tauri"]` で **workspace から除外**する。理由: ヘッドレス環境（WSL / CI の Ubuntu ランナー等）で GTK / WebKitGTK のシステムライブラリなしにコアクレートの `fmt` / `clippy` / `test` を実行できるようにするため。Tauri クレートは独自の `[lints]` と `Cargo.lock` を持ち、CI の `tauri-check` ジョブ（3-OS、Linux は apt で開発依存を導入）で `cargo fmt --manifest-path ... -- --check`、`cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml`、Linux のみ `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib` を実行して検証する。
- `Cargo.lock`（ルート）、`apps/desktop/pnpm-lock.yaml`、`apps/desktop/src-tauri/Cargo.lock` はリポジトリに保持する（`.gitignore` で無視しない）。
- ルート直下の未参照 `src/`（`src/main.rs`）は本マイルストーンで削除済み。

### 3.2 ディレクトリ構成（M1 完了時点の想定最終形）

```text
radome/
├── .agent/
│   └── rules/
│       └── guardrails.md          # エージェント常駐ガードレール（不変条件）
├── .gitattributes                 # * text=auto eol=lf
├── .github/
│   └── workflows/
│       └── ci.yml                 # CI: rust-check(3OS) / frontend / cargo-deny / tauri-check(3OS) / security-audit
├── .gitignore                     # target, node_modules/, dist/, .vite/, gen/, *.log, .agents/teamwork/ 等
├── Cargo.toml                     # workspace root（members 9, exclude Tauri, workspace lints/deps）
├── Cargo.lock
├── clippy.toml                    # テスト内 unwrap/expect/panic/dbg 許可
├── deny.toml                      # cargo-deny 設定（advisories/bans/licenses/sources）
├── docs/
│   ├── PRD.md                     # プロダクト要件定義書
│   ├── REQUIREMENTS.md            # 要件 ID・AC-1..12・M1 トレーサビリティ
│   ├── ARCHITECTURE.md            # 本設計書
│   ├── TEAM_SHARING.md            # チーム共有・暗号化 Vault・バンドル手順
│   ├── PARITY_AUDIT.md            # 機能監査（Implemented/Partial/Planned/Report-only）
│   ├── LEGAL_COMPLIANCE.md        # 商標・著作権・非提携・外部法務ステップ
│   ├── COMMERCIAL_READINESS.md    # 商用配布チェックリスト
│   ├── DEPENDENCY_POLICY.md       # 依存選定・供給網方針
│   └── ANTIGRAVITY_PROMPT.md      # 実装エージェント向け初期プロンプト
├── README.md
├── LICENSE-MIT / LICENSE-APACHE / NOTICE / THIRD_PARTY_LICENSES.md / SECURITY.md / PRIVACY.md
├── scripts/commercial_audit.py    # license / metadata / 法務整合監査（--generate / --check）
├── crates/
│   ├── radome-core/               # ワークスペースモデル、LF YAML、環境変数、SQLite(WAL/FTS5)、CookieJar、DAG チェーン、team_bundle（M2+ 追加）
│   ├── radome-crypto/             # OS Keyring、Linux フォールバック金庫、XChaCha20-Poly1305 Vault、Zeroize 型
│   ├── radome-protocols/          # HTTP ストリーミングエンジン、リダイレクト保護、256KiB スピル、multi（GraphQL/SSE/gRPC/WS/MCP）
│   ├── radome-auth/               # Bearer/Basic、PKCE S256、OAuth2 認可 URL、AWS SigV4、HostTlsConfig モデル（M2+ で拡張）
│   ├── radome-script/             # 宣言的アサーション、JSON 構造 Diff、QuickJS サンドボックス（rquickjs。M4 追加）
│   ├── radome-mock/               # OpenAPI リンター、axum ローカルモックサーバー
│   ├── radome-compat/             # cURL/Insomnia/Postman v2.1/Bruno/HAR/OpenAPI 3 インポータ、コードスニペット（マスク付き）
│   ├── radome-ai/                 # WorkspaceAiPolicy 強制、SecretScrubber、ScrubbedPromptRequest、Schema-Only、ワークフロープロンプト、プロバイダ送信（M6）
│   ├── radome-app-core/           # 共有 Tauri 非依存 IPC コア（40 コマンド、env/テンプレート、body 構築、チーム Vault、bundle、MIME 表）
│   ├── radome-server/             # ヘッドレス Axum Web ブリッジ（32 MiB IPC 上限、__TAURI_INTERNALS__ シム）
│   ├── radome-sandbox/            # ローカル多プロトコルサンドボックス（/image・/image.svg フィクスチャ含む）
│   └── radome-cli/                # ヘッドレス CLI バイナリ `radome`（init/send/run/import/snippet/lint/mock/export-bundle/import-bundle）
└── apps/
    └── desktop/                   # Tauri v2 + Vite + React + TypeScript + CodeMirror 6 + Tailwind v4
        ├── package.json
        ├── pnpm-lock.yaml
        ├── vite.config.ts         # port 1420, strictPort
        ├── tsconfig.json
        ├── index.html
        ├── src/
        │   ├── main.tsx
        │   ├── App.tsx
        │   ├── index.css
        │   ├── components/
        │   │   ├── CodeMirrorPool.tsx
        │   │   └── VirtualizedResponseViewer.tsx
        │   ├── store/
        │   │   └── useRadomeStore.ts
        │   └── lib/
        │       ├── tauri.ts
        │       ├── payloadRange.ts
        │       └── payloadRange.test.ts
        └── src-tauri/
            ├── Cargo.toml
            ├── Cargo.lock
            ├── build.rs
            ├── tauri.conf.json
            ├── capabilities/
            │   └── default.json
            ├── icons/             # M1 必須成果物 5 種: 32x32.png, 128x128.png, 128x128@2x.png, icon.icns, icon.ico（+ radome-icon.svg、プラットフォーム用アイコン、計 20 エントリ）
            └── src/
                ├── main.rs
                └── lib.rs
```

### 3.3 クレート責務と M1 実装範囲

| クレート | M1 現行の責務・主要シンボル | 計画（M2+） |
| --- | --- | --- |
| `radome-core` | `WorkspaceConfig`/`WorkspaceAiPolicy`、`RequestSpec`/`HttpSpec`/`HeaderItem`/`EnvironmentFile`、`EnvironmentStack`、`normalize_posix_rel_path`、`to_yaml_lf`/`write_yaml_lf`/`read_yaml`、`init_workspace_dir`、`default_local_data_dir`、`LocalIndexDb`（`chars().count()<3` LIKE + `ESCAPE '\'`、tie-break）、`CookieJar`（Max-Age 400 日 + `checked_add`）、`ChainGraph`、`extract_json_path` | `{{ secret.* }}` / `{{ chain(...) }}` 解決、テンプレート関数、Cookie Jar の HTTP 統合、ファイル監視 |
| `radome-crypto` | `SecretString`/`SecretBytes`、`SecretBackend`、`OsKeyringBackend`、`EncryptedVault`、`FileVaultBackend`、`KdfParams::{PRODUCTION, FAST_TEST}`、`validate_kdf_params`（8〜262,144 KiB / 1〜16 / 1〜8） | OS キーチェーン実機統合の UI 連携、パスフレーズ自動フォールバック |
| `radome-protocols` | `HttpEngine`、`HttpRequestInput`、`HttpExecutionResult`、`PayloadStorage`、`TimingBreakdown`、`same_origin`、`strip_sensitive_redirect_headers`（6 ヘッダ）、`ensure_http_scheme`、`MAX_LINES_PER_READ`、`MAX_RANGE_BYTES`、`multi`（GraphQL ペイロード、SSE パーサ、gRPC メソッドパス、MCP 信頼ハッシュ/ストア、JSON-RPC） | GraphQL/gRPC/WS/Socket.io/SSE ライブ/MCP 実ランタイム、詳細タイムライン（DNS/TCP/TLS）、プロキシ、mTLS/カスタム CA、HTTP/3 |
| `radome-auth` | `AuthScheme`、`ApiKeyLocation`、`bearer_header_value`、`basic_header_value`（中間 `Zeroizing`）、`PkcePair`/`generate_pkce_s256`/`build_oauth2_authorize_url`、`sign_aws_sigv4`（`time::OffsetDateTime`）、`HostTlsConfig` | OAuth2 全フロー・ループバック/ディープリンク捕捉・リフレッシュ、Digest/Hawk/OAuth1a、GCP JWT、mTLS 適用 |
| `radome-ai` | `ProviderKind`、`AiWorkflowKind`、`ScrubbedPromptRequest`（非 Serialize/Deserialize）、`SecretScrubber`（変種・PEM・境界ヘッダ・拡張ヒューリスティック）、`build_workflow_prompt`、`to_schema_only_json` | `AiProvider` 実装と `stream_completion`、高エントロピー検出、Dry-Run UI、Schema-Only 既定化 |
| `radome-script` | `SandboxLimits` 定数、宣言的アサーション（7 ルール）、`diff_json` | rquickjs 実行、`radome.*`/`insomnia.*`/`pm.*` シム、JSON Schema 検証 |
| `radome-mock` | `lint_openapi`（基本ルール）、`spawn_mock_server`（axum、静的ルート・`MockRoute.headers` 適用・遅延・キャプチャ） | Schema/Examples 由来の動的応答、強制エラー UI、OpenAPI エディタ連携 |
| `radome-compat` | `import_curl`（値付きフラグ消費）、`import_insomnia_v4`、`import_postman_v21`、`import_openapi3`、`generate_snippet`（curl/rust/go/ts/python、機密ヘッダマスク、cURL `'` エスケープ） | Insomnia v5、Bruno、HAR、Swagger 2.0、Ruby/HTTPie、OpenAPI 同期 |
| `radome-cli` | `init` / `send` / `run`（`*.req.yaml`、JUnit XML）/ `import` / `snippet` / `lint`、per-PID スピル + 終了時クリーンアップ、`tests/cli_smoke.rs` | 並列実行、CSV/JSON データ駆動、JSON/HTML レポート、アサーション統合 |
| `radome-desktop` | M1 時点: Tauri コマンド 4 種、`radome-payload://`（`parse_payload_uri`・no-store/nosniff）、`AppState`（`HttpEngine` + `ExecutionStore` FIFO 16 + スピル削除/起動時 stale cleanup）、引数上限 16 MiB/256 headers、プラグイン 2 種。**現行は 40 コマンド**（§14.2） | ワークスペース/履歴/認証/モック/AI コマンド（実装済み）、アップデータ、3-OS バンドル |

> 注: `radome-script` / `radome-mock` / `radome-compat` は M1 でも上記の補助 API と単体テストを持つが、本マイルストーンの確認済みスコープでは本格拡張を行わない。

---

## 4. データ永続化と Git フレンドリー DSL 設計

ワークスペースディレクトリ（Git 管理対象）と、アプリローカルデータディレクトリ（Git 管理外）を明確に分離する。Git 管理 YAML は UTF-8・LF（`\n`）・POSIX 相対パス（`/`）・決定的キー順で書き出し、動的状態（最終実行結果など）を混入させない。`.gitattributes` の `* text=auto eol=lf` でも LF を強制する。

### 4.1 Git 管理対象のワークスペース構造例

```text
my-api-workspace/
├── .radome/
│   ├── workspace.yaml           # schema_version, id, name, ai_policy (disabled | local_only | cloud_allowed)
│   ├── settings.yaml            # [feature expansion] schema_version, active_env（既定 dev）
│   └── secrets.vault.enc        # [任意] チーム共有用の暗号化シークレット Vault (XChaCha20-Poly1305)
├── environments/
│   ├── base.yaml
│   ├── staging.yaml
│   └── production.yaml          # 平文シークレット禁止。"$secret:prod_api_key" のように参照キーのみ記述
├── specs/
│   └── openapi.yaml
└── collections/
    └── users/
        ├── _folder.yaml         # フォルダ共通認証・ヘッダ継承設定
        ├── 01_login.req.yaml
        └── 02_get_profile.req.yaml
```

`init_workspace_dir` は `.radome/workspace.yaml`、`environments/base.yaml`、および空ディレクトリ `collections/`・`specs/` を生成する。

#### `workspace.yaml`（`WorkspaceConfig`）

```yaml
schema_version: 1
id: ws_01JQ8Z6K5Y5V9Q2M3N4P5R6S7T
name: Demo Workspace
ai_policy: disabled
```

- `id` は `ws_<ULID>`、`ai_policy` の既定値は `disabled`（`#[serde(default)]`）。

#### `*.req.yaml`（`RequestSpec` / `HttpSpec`）

フィールド順は Rust 構造体の宣言順（`schema_version`, `id`, `name`, `protocol`, `sort_order`, `tags`, `http`）で決定的に出力される。`serde_yaml_ng` により LF へ正規化し、末尾に改行を 1 つ付与する。

```yaml
schema_version: 1
id: req_01JQ8Z7A8B9C0D1E2F3G4H5J6K
name: Login
protocol: http
sort_order: 0
tags:
  - auth
http:
  method: POST
  url: "{{ env.API_URL }}/v1/login"
  headers:
    - name: Content-Type
      value: application/json
      enabled: true
  body: '{"email":"alice@example.invalid","password":"{{ secret.ADMIN_PASSWORD }}"}'
```

- `protocol`: `http | graphql | grpc | websocket | sse | mcp`（M1 で実行可能なのは `http`）。
- `http.body` は `Option<String>` で、`None` の場合は出力されない（`skip_serializing_if`）。`sort_order` 既定値 `0`、`tags` 既定値 `[]`、`headers[].enabled` 既定値 `true`。
- `auth` / `assertions` などの拡張フィールドは計画（M2/M4）。

#### `environments/*.yaml`（`EnvironmentFile`）

```yaml
schema_version: 1
name: base
variables:
  API_URL: "https://api.example.test"
  ADMIN_PASSWORD: "$secret:admin_password"
```

- `variables` は `BTreeMap<String, String>`（キー順が決定的）。
- **シークレット参照規約**: Git 管理ファイルへ平文シークレットを書かず、環境ファイルでは `$secret:<key>`、リクエスト／テンプレートでは `{{ secret.<NAME> }}` を参照する。実値は OS キーチェーン、Linux フォールバック金庫、または `.radome/secrets.vault.enc` に保持する。M1 で解決できるテンプレートは `{{ env.KEY }}` のみだったが、feature expansion でデスクトップ送信の `{{ env.* }}` / `{{ secret.* }}` single-pass 解決と `.radome/settings.yaml` の `active_env` 管理を追加した（§14.3、詳細は `docs/TEAM_SHARING.md`）。
- **変数優先順位**（`EnvironmentStack::resolve_all`、後勝ち）: Global < Workspace Base < Sub-Environment < Folder Override < Runtime Ephemeral。

#### チーム共有 Vault ファイル形式（`.radome/secrets.vault.enc`）

`EncryptedVault::to_json` が出力するバージョン 1 形式（`serde_json::to_string_pretty` + 末尾 LF、`BTreeMap` によりキー順決定的）:

```json
{
  "version": 1,
  "kdf": { "memory_kib": 65536, "iterations": 3, "parallelism": 4 },
  "salt_b64": "<16 bytes base64>",
  "wrapped_dek_nonce_b64": "<24 bytes base64>",
  "wrapped_dek_b64": "<32 bytes ciphertext+tag base64>",
  "entries": {
    "prod_api_key": {
      "nonce_b64": "<24 bytes base64>",
      "ciphertext_b64": "<ciphertext+tag base64>"
    }
  }
}
```

- ファイルパーミッションは Unix で `0600`（`write_private_file`）。Windows の ACL 制限は計画（M1 後のハードニング目標）。

### 4.2 ローカル SQLite スキーマ（Git 管理外・高速インデックス＆履歴キャッシュ）

`LocalIndexDb::init_schema` が作成するスキーマ（`crates/radome-core/src/lib.rs`）:

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;

CREATE VIRTUAL TABLE IF NOT EXISTS request_search_fts USING fts5(
    request_id UNINDEXED,
    workspace_id UNINDEXED,
    name,
    url_or_endpoint,
    method_or_protocol,
    tags,
    tokenize = 'trigram'
);

CREATE TABLE IF NOT EXISTS execution_history (
    execution_id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    request_id TEXT NOT NULL,
    protocol TEXT NOT NULL,
    executed_at_ms INTEGER NOT NULL,
    status_code INTEGER,
    duration_total_ms REAL NOT NULL,
    timing_breakdown_json TEXT NOT NULL,
    headers_json TEXT NOT NULL,
    body_size_bytes INTEGER NOT NULL,
    body_inline BLOB,
    body_blob_path TEXT,
    body_sha256 TEXT
);

CREATE INDEX IF NOT EXISTS idx_history_req_time
    ON execution_history (workspace_id, request_id, executed_at_ms DESC);
```

- `search_requests` は `chars().count() < 3`（Unicode 文字数。日本語 2 文字クエリも対象）のクエリを `LIKE`、3 文字以上を FTS5 `MATCH`（フレーズクエリ）で検索する。短クエリの `LIKE` パターンに含まれるワイルドカード（`%` / `_` / エスケープ文字）を `ESCAPE '\'` 付きでエスケープし、意図しない全件一致を防ぐ（実装済み・テスト `search_like_short_query_escapes_wildcards`, `search_like_short_multibyte_query_matches`）。`recent_execution_ids` の並び順は `executed_at_ms DESC, execution_id DESC` で決定的。Cookie Jar の `Max-Age` は正値を 400 日（`MAX_AGE_CAP_SECS`）にクランプし `checked_add` を使用（`i64::MAX` でも panic しない）、`Max-Age <= 0` は該当 Cookie を削除する。
- `body_inline` は 64 KiB 以下のインライン保存用、それ以上は `body_blob_path` + `body_sha256` で一時／キャッシュファイルを参照する設計。Tauri 側の `MAX_INLINE_PREVIEW_BYTES = 64 * 1024` と整合する。
- `LocalIndexDb` はクレートとして実装済みだが、Tauri バックエンド／UI への配線は M2 以降の計画。

### 4.3 ローカルデータディレクトリと一時ファイル

| 用途 | パス |
| --- | --- |
| Windows ローカルデータ | `%LOCALAPPDATA%\radome` |
| macOS ローカルデータ | `~/Library/Application Support/dev.radome.app` |
| Linux ローカルデータ | `~/.local/share/radome`（設定は `~/.config/radome`） |
| Tauri スピル | Tauri `app.path().app_cache_dir()` 配下の `payload-spill/payload_<ULID>.bin`（`.setup()` で初期化し失敗を伝播。`app_cache_dir()` 取得失敗時のみ temp 配下 `radome-desktop-<pid>` にフォールバック） |
| CLI スピル | OS 一時ディレクトリ配下 `radome-cli-spill-<pid>/payload_<ULID>.bin`（実行ごとにプロセス ID で分離し、終了時にスピルファイルとディレクトリを削除） |

- スピルファイルは `create_new` で作成し Unix `0600`。スピルディレクトリはプライベート必須（シンボリックリンク・非ディレクトリを拒否、Unix で `0700`、新規作成時は `0700`）で、ストリーム／書込みエラー時は部分ファイルを削除する。Tauri は保持上限を超えて退去した実行結果のスピルファイルを best-effort で削除し、起動時に前回残存の `payload_*.bin` をクリーンアップする（`cleanup_stale_spill_files`）。CLI は終了時に自プロセスのスピルディレクトリを削除する。Windows の ACL 制限は計画（既知の制限を §12 に記載）。

---

## 5. 巨大レスポンスのストリーミング＆IPC 設計

UI スレッドを 16ms フレーム予算内に保つため、レスポンス本体は「Rust 内で完結して退避 → メタデータのみ JSON IPC → 可視行範囲のみ raw バイナリ転送」の 3 段構成とする。

### 5.1 フロー

1. **ストリーミング受信と閾値スピル**: `reqwest::Response::bytes_stream()` でチャンクを受信しながら SHA-256 とバイト数、タイムラインを計測。累計が `SPILL_THRESHOLD_BYTES = 256 * 1024` を超えた時点で `create_private_spill_file` により一時ファイルへ切替え（`create_new`、Unix でファイル `0600`・プライベートなディレクトリ `0700`、symlink/非ディレクトリ拒否）、受信済みインラインバッファを書き出して以降は全チャンクをファイルへ追記する。ストリーム／書込みエラー時は部分スピルファイルを削除する。同時に改行位置から行オフセット配列（行番号 → バイトオフセット）を構築する（末尾が改行で終わる場合の空行オフセットは除外）。接続タイムアウトは 10 秒（ボディはストリーミングのため全体タイムアウトなし）。
2. **メタデータ先行通知**: 受信完了後、Tauri コマンド `execute_http_request` は `ExecutionSummaryDto`（数 KB）のみを JSON IPC で返す。本体は `AppState.executions`（`RwLock<ExecutionStore>`、FIFO キャッシュ）に保持する。`execution_id` は `exec_<ULID>`。保持件数は `MAX_RETAINED_EXECUTIONS = 16` を上限とし、超過時は最も古い実行結果を破棄して、退去した実行が `SpilledFile` ならスピルファイルを best-effort で削除する。Tauri 起動時（`.setup()`）に前回残存の `payload_*.bin` を削除する。
3. **可視行レンジ取得**: フロントエンドは生バイナリ IPC または `radome-payload://` URI で可視行の範囲のみ取得する。JSON 二重エンコードを排除する。
4. **Rust 側オフロード検索・フィルタ（計画 M2+）**: JSONPath 抽出、正規表現検索、整形は Rust ワーカーでチャンク走査し、一致オフセットと抜粋のみ返す。

### 5.2 実装マッピング（現行 → 計画）

| 役割 | 実装（ファイル / シンボル） | 状態 |
| --- | --- | --- |
| 退避閾値 | `crates/radome-protocols/src/lib.rs`: `SPILL_THRESHOLD_BYTES = 256 * 1024` | 現行 |
| ストリーミング HTTP | `HttpEngine::{new, with_threshold, execute}`、`PayloadStorage::{Inline, SpilledFile}`、`HttpExecutionResult`、`TimingBreakdown`（`ttfb_ms`, `download_ms`, `total_ms`, `redirects_followed`） | 現行 |
| 行範囲読み出し | `HttpExecutionResult::read_line_range(start_line, count)`（inline は行オフセット再計算、spilled は `File::open` + `seek` + `read_exact`）。`count` を `MAX_LINES_PER_READ = 2000`、返却バイト数を `MAX_RANGE_BYTES = 4 MiB` にクランプ（巨大 1 行は 4 MiB で切り詰め）。破損オフセット表は `ProtocolError::InvalidPayloadState` を返して panic しない | 実装済み（テスト `read_line_range_bounds_and_caps`, `spilled_line_range_invalid_offsets_returns_error_not_panic` 等） |
| 一時ファイル | `create_private_spill_file`（`create_new`、`payload_<ULID>.bin`、Unix ファイル `0600`、プライベートなディレクトリ `0700`・symlink/非ディレクトリ拒否、エラー時は部分ファイル削除） | 実装済み（テスト `spill_file_is_private` 等）。Tauri の退避先は `app_cache_dir()/payload-spill`（起動時 stale `payload_*.bin` 削除）。Windows ACL は計画 |
| 実行コマンド | `apps/desktop/src-tauri/src/lib.rs`: `execute_http_request`（引数上限 `MAX_REQUEST_BODY_BYTES = 16 MiB` / `MAX_REQUEST_HEADERS = 256` を検証）、`ExecutionSummaryDto`、`MAX_INLINE_PREVIEW_BYTES = 64 * 1024` | 実装済み（Tauri 単体テスト `execute_args_validation_enforces_caps`、ローカルコンパイル未実施・CI `tauri-check` 対象） |
| 実行結果の保持 | `AppState.executions`（`ExecutionStore`、`RwLock`）。上限 `MAX_RETAINED_EXECUTIONS = 16` の FIFO 退去＋退去済みスピルファイル削除 | 実装済み（テスト `store_evicts_oldest_and_returns_evicted`, `evicted_spilled_file_is_removed`） |
| 生バイナリ行取得コマンド | `read_payload_lines` → `Ok(tauri::ipc::Response::new(bytes))`。`count` は `radome_protocols::MAX_LINES_PER_READ`（共有定数 = 2000）にクランプし、`read_line_range` が `MAX_RANGE_BYTES = 4 MiB` を二重適用 | 実装済み（Tauri 単体テスト。ローカルコンパイル未実施・CI `tauri-check` 対象） |
| URI スキーム | `register_uri_scheme_protocol("radome-payload", ...)` / `handle_payload_protocol` / 純粋関数 `parse_payload_uri`（`radome-payload://localhost/<id>` と `http://radome-payload.localhost/<id>` のみ許可、単一セグメント・`[A-Za-z0-9_]` 最大 64 文字の `execution_id`、クエリ `start`（既定 0）/`count`（既定 100、上限 2000）、不正は 400、不明 ID は 404、内部エラーは 500、`text/plain; charset=utf-8`、`Cache-Control: no-store`、`X-Content-Type-Options: nosniff`） | 実装済み（Tauri 単体テスト `payload_uri_*` 5 件） |
| フロントエンド IPC ラッパー | `apps/desktop/src/lib/tauri.ts`: `executeHttpRequest`、`fetchPayloadLines`、`decodePayloadText`（`ArrayBuffer` / `ArrayBufferView`（`byteOffset`/`byteLength` 尊重）/ `number[]` を UTF-8 デコード、それ以外は `TypeError`）、`isTauriRuntime`（`__TAURI_INTERNALS__` または `__TAURI__`）、`shouldUseMockIpc`、`apps/desktop/src/lib/mockIpc.ts` | 実装済み（`tauri.test.ts` 15 件 + `mockIpc.test.ts` 8 件） |
| ページ計算 | `apps/desktop/src/lib/payloadRange.ts`: `PAYLOAD_PAGE_SIZE = 200`、`MAX_CACHED_PAGES = 24`、`computeRequiredPages(firstLine, lastLine, totalLines, pageSize)`、`selectPagesToRetain(cachedPages, requiredPages, maxPages)`、`splitPayloadLines` | 実装済み（`payloadRange.test.ts` 12 件） |
| 仮想化ビューア | `apps/desktop/src/components/VirtualizedResponseViewer.tsx`: `@tanstack/react-virtual`（`estimateSize: 20`、`overscan: 25`）、ページキャッシュ（ready/error 状態、`MAX_CACHED_PAGES = 24` で可視/必要ページを保護）、in-flight キー `${execId}:${pageIndex}`、実行切替時の stale 応答破棄、取得失敗時の `role="alert"` + Retry | 実装済み（`VirtualizedResponseViewer.test.tsx` 6 件） |

### 5.3 IPC ペイロード契約

`ExecutionSummaryDto`（`#[serde(rename_all = "camelCase")]`）:

| JSON フィールド | 型 | 内容 |
| --- | --- | --- |
| `executionId` | `string` | `exec_<ULID>` |
| `status` | `number` | HTTP ステータスコード |
| `finalUrl` | `string` | リダイレクト追従後の最終 URL |
| `headers` | `[string, string][]` | レスポンスヘッダ |
| `totalBytes` | `number` | 総バイト数 |
| `totalLines` | `number` | 総行数（空ボディは 0） |
| `sha256Hex` | `string` | ボディの SHA-256（16 進小文字） |
| `timing` | `{ ttfb_ms, download_ms, total_ms, redirects_followed }` | 計測値 |
| `isSpilled` | `boolean` | 256 KiB 超で一時ファイル退避されたか |
| `previewText` | `string \| null` | `Inline` かつ 64 KiB 以下のみ UTF-8 ロスシー変換文字列、それ以外は `null` |

- `execute_http_request` の引数 `ExecuteHttpArgs`（camelCase 互換のため `#[serde(rename_all = "camelCase")]`）: `method`, `url`, `headers: [string, string][]`, `body: string | null`。`max_redirects` は `DEFAULT_MAX_REDIRECTS = 10`。
- `read_payload_lines` の引数: `executionId`, `startLine`, `count`。戻り値は `tauri::ipc::Response`（生バイト列、UTF-8 テキスト）。
- `radome-payload://` は Windows WebView2 互換のため `http://radome-payload.localhost/<executionId>?start=<n>&count=<n>` 形式でも到達可能（CSP の `img-src` / `media-src` / `connect-src` に `radome-payload:` と `http://radome-payload.localhost` を許可）。
- `preview_ai_scrub` の戻り値 `ScrubPreviewDto`（camelCase）: `model`, `scrubbedPrompt`, `redactionCount`。
- **上限・境界（M1 ハードニング、実装済み）**:
  - `MAX_LINES_PER_READ = 2000`（`radome_protocols::MAX_LINES_PER_READ` を Tauri も共有）: Tauri コマンド `read_payload_lines` と `radome-payload://` URI ハンドラの双方で `count` を 2000 にクランプし、`read_line_range` でも防御的に再クランプする（`count == 0` は空応答）。
  - `MAX_RANGE_BYTES = 4 * 1024 * 1024`（4 MiB）: `read_line_range` の返却バイト数をクランプ（inline / spilled 双方。巨大 1 行は 4 MiB で切り詰め）。
  - `MAX_RETAINED_EXECUTIONS = 16`: `AppState.executions` に保持する実行結果の上限。FIFO で最も古い実行結果を退去し、退去した `SpilledFile` のファイルを best-effort で削除する。Tauri 起動時（`.setup()`）に前回残存の `payload_*.bin` を削除する。
  - `MAX_REQUEST_BODY_BYTES = 16 MiB` / `MAX_REQUEST_HEADERS = 256`: `execute_http_request` の引数検証。超過は文字列エラーで拒否する。
  - `radome-payload://` 応答（エラー応答含む）には `Cache-Control: no-store` と `X-Content-Type-Options: nosniff` を付与する。URI は `parse_payload_uri` で検証し、不正 URI（許可外 origin、ポート指定、複数セグメント、不正文字の `execution_id`、数値でない `start`/`count`）は 400、不明な `execution_id` は 404、内部エラーは 500 を返す。
  - `read_line_range` は範囲外・0 件要求で安全に空を返し、破損オフセット表は `ProtocolError::InvalidPayloadState` を返す。

---

## 6. セキュリティ設計

### 6.1 メモリゼロクリアとシークレット型

- `radome-crypto`: `SecretString = Zeroizing<String>`、`SecretBytes = Zeroizing<Vec<u8>>`。
- `EncryptedVault` の DEK（`Zeroizing<[u8; 32]>`）、`derive_kek` の KEK、`decrypt_raw` の平文、`FileVaultBackend` のパスフレーズ、`radome-auth` の PKCE verifier／AWS 署名鍵などは `Zeroizing` で保持し drop 時にゼロクリアする。
- `Debug` 実装は秘密値を出力しない（例: `EncryptedVault` は `entry_count` のみ、`AwsSigV4Credentials` は `has_session_token` のみ）。

### 6.2 個人シークレットと Linux フォールバック

- **OS キーチェーン**: `OsKeyringBackend`（`KEYRING_SERVICE_NAME = "dev.radome.app"`、アカウント名 `<scope>:<key>`）。Windows Credential Manager / macOS Keychain / Linux Secret Service（`keyring` の `apple-native`, `windows-native`, `sync-secret-service`）。
- **Linux フォールバック**: Secret Service 不在環境（WSL / 最小構成 WM 等）では `FileVaultBackend`（ローカル暗号化ファイル + マスターパスフレーズ）を使用。KDF は Argon2id v0x13、`KdfParams::PRODUCTION` = `memory_kib: 65536`（64 MiB）、`iterations: 3`、`parallelism: 4`、出力 32 バイト、salt 16 バイト。テスト専用に高速な `KdfParams::FAST_TEST`（`cfg(test)`）を持つ。
- マスターパスフレーズの環境変数供給（例: `RADOME_VAULT_PASSPHRASE`）は計画（M2）。

### 6.3 チーム共有 Vault（`.radome/secrets.vault.enc`）

- 乱数 256-bit DEK（`OsRng`）を生成し、各エントリを **XChaCha20-Poly1305** で暗号化（24 バイト = 192-bit ランダム nonce、AAD = キー名バイト列）。AAD によりエントリのキー差し替えを検知する。
- DEK はパスフレーズ由来の Argon2id KEK でラップ（AAD = `radome:vault:v1:dek`、nonce 24 バイト）。
- ファイル形式は `version: 1` の JSON（§4.1）。バージョン不一致は `InvalidFormat`。`BTreeMap` によりエントリ順は決定的、`to_json` は pretty JSON + 末尾 LF。`save` は親ディレクトリ作成後、Unix で `0600` を設定する。
- 復号失敗・改ざん・誤パスフレーズは `CryptoError::Decryption` / `InvalidFormat` として返し、panic しない。
- **アプリ配線（feature expansion）**: `radome-app-core` の `AppCoreState` が `team_vault: RwLock<Option<EncryptedVault>>` を持ち、`<workspace>/.radome/secrets.vault.enc` をデスクトップの 7 コマンド（status/create/unlock/lock/list/set_secret/delete_secret）および Team Vault UI から操作する。パスフレーズは `Zeroizing<String>` で扱い、ログ・エラー・`Debug` に含めない。送信時の `secret` lookup はローカル Vault → アンロック済みチーム Vault → OS キーチェーンの順。CLI はパスフレーズ操作を行わない（§14.5）。
- **M1 ハードニング（実装済み）**:
  - `EncryptedVault::save` は同一ディレクトリの一時ファイル（`.<name>.tmp-<suffix>`、Unix `0600`）へ書き出してから rename で置換する原子的保存とし、失敗時は一時ファイルを削除、Unix では `0600` を維持する（テスト `vault_file_is_lf_private_and_atomic`）。
  - `KdfParams` を以下の範囲で検証し（`validate_kdf_params`）、範囲外は `InvalidFormat` で拒否する。`EncryptedVault::create` と `from_json` の双方で検証する（テスト `vault_rejects_out_of_range_kdf_params`）: `memory_kib` = 8〜262,144（256 MiB）、`iterations` = 1〜16、`parallelism` = 1〜8。`KdfParams::PRODUCTION` は 64 MiB / 3 / 4 のまま。
  - `EncryptedVault::get` の UTF-8 変換は未ゼロ化の一時コピーを避け、復号平文バッファから直接変換する。

### 6.4 リダイレクト・ヘッダ保護（`radome-protocols`）

- `HttpEngine` は `redirect::Policy::none()` で自動追従を無効化し、手動ループで処理する。
- リダイレクト（301/302/303/307/308）ごとに `same_origin(a, b)` を判定。`scheme`・`host_str`・`port_or_known_default` のいずれかが変われば `strip_sensitive_redirect_headers` で `Authorization`・`Proxy-Authorization`・`Cookie`・`Host`・`X-Api-Key`・`Content-Length` の 6 ヘッダを除去する。
- 301/302/303 でメソッドが GET/HEAD 以外なら GET に変更しボディを破棄し、あわせて `Content-Length` と `Content-Type` を除去する（RFC 9110）。307/308 はメソッド・ボディを維持する。
- `max_redirects`（既定 10）超過は `ProtocolError::TooManyRedirects`、`Location` 欠落は `MissingRedirectLocation`。相対 `Location` は `Url::join` で解決する。
- **M1 ハードニング（実装済み）**: URL スキームは `http` / `https` のみ許可し（初期 URL・リダイレクト先の双方を検証）、それ以外は `ProtocolError::UnsupportedScheme` を返す。接続タイムアウトは 10 秒。テスト: `cross_origin_redirect_strips_host_and_body_headers`, `strip_sensitive_redirect_headers_targets_only`, `relative_and_same_origin_redirect_keeps_auth`, `non_http_initial_url_rejected`, `redirect_to_non_http_scheme_rejected` 等。

### 6.5 TLS / 証明書（現行と計画）

- 現行: `reqwest` の `rustls-tls-native-roots`（OS ネイティブルートストア）と `rustls` 0.23（`ring`, `std`, `tls12`）。`radome-auth::HostTlsConfig` はホストパターン、クライアント証明書 PEM パス、カスタム CA PEM パス、`danger_skip_verify_for_host` を持つモデルのみ。
- 計画（M2）: `rustls-platform-verifier` による OS 証明書ストア統合の明示化、ホスト／環境単位の mTLS（PEM / PKCS#12）とカスタムルート CA の `HttpEngine` への適用、クライアント証明書の秘密鍵は Zeroizing 保持。TLS 検証スキップはグローバル設定を禁止し、ホスト単位の明示オプトイン＋UI の永続警告バッジに限定する。

### 6.6 Tauri セキュリティベースライン（`tauri.conf.json` / `capabilities/default.json`）

- `withGlobalTauri: false`、`freezePrototype: true`、`dangerousDisableAssetCspModification: false`。
- CSP:
  ```text
  default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:;
  img-src 'self' data: blob: radome-payload: http://radome-payload.localhost;
  media-src 'self' blob: radome-payload: http://radome-payload.localhost;
  connect-src 'self' ipc: http://ipc.localhost https://ipc.localhost radome-payload: http://radome-payload.localhost;
  frame-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'none';
  ```
  （`connect-src` に外部 AI ホストを含めないことで WebView からの外部送信を遮断）
- Capability `default`（main ウィンドウのみ）: `core:default`、`core:window:allow-set-title` / `allow-maximize` / `allow-unmaximize` / `allow-minimize` / `allow-close`、`dialog:allow-open` / `allow-save`、`clipboard-manager:allow-write-text` / `allow-read-text`。shell 実行・広範な fs 権限は付与しない。
- ウィンドウ: label `main`、title `Radome`、1280x820、最小 900x600、resizable。
- バンドル: `bundle.icon` に `icons/32x32.png`, `icons/128x128.png`, `icons/128x128@2x.png`, `icons/icon.icns`, `icons/icon.ico` を指定（**これら 5 ファイルは M1 の必須成果物**）。Windows `webviewInstallMode = downloadBootstrapper`、macOS `minimumSystemVersion = 13.0` + `hardenedRuntime = true`、Linux AppImage `bundleMediaFramework = false`。

### 6.7 HTML プレビューと CSP

- `App.tsx` の `Sandboxed HTML` タブは `<iframe sandbox="" title="Secure HTML Preview" srcDoc={response.previewText ?? ...}>` で描画する。`allow-scripts` / `allow-same-origin` を付与せず、`srcDoc` 内のスクリプト実行・同一オリジン参照を禁止する。CSP の `frame-src 'self' blob:` により外部フレーム読み込みも制限される。
- 64 KiB を超える／スピルされたレスポンスは `previewText` が `null` のため HTML プレビュー対象外（案内メッセージ表示）。

### 6.8 MCP `stdio` 信頼承認

- `radome-protocols::multi`: `compute_mcp_stdio_trust_hash(command, args)` が `command` と `args` を NUL 区切りで連結した SHA-256（16 進小文字）を計算する。`McpTrustStore` は承認済みハッシュ集合を持ち、`is_approved(command, args)` はコマンドまたは引数が 1 つでも変われば `false` を返す。
- `stdio` サーバー（ローカル子プロセスを起動）は、このハッシュに紐づく明示的ユーザー承認なしにワークスペースを開いた際の自動起動を行わない。実行ランタイムと承認 UI は計画（M3）。

### 6.9 Tauri IPC 入力境界と エラー処理

- Tauri コマンド（M1 時点の `execute_http_request` / `read_payload_lines` / `init_radome_workspace` / `preview_ai_scrub` に加え、現行は全 40 コマンド。§14.2）は `Result<T, String>` を返し、ユーザー入力による panic を行わない（Tauri クレートは `unwrap_used`/`expect_used`/`panic`/`todo`/`unimplemented`/`dbg_macro`/`print_stdout`/`print_stderr` を deny）。`radome-server` の IPC ボディ上限は **32 MiB**（`MAX_IPC_BODY_BYTES = 32 * 1024 * 1024`。16 MiB の base64 ファイルボディ + JSON オーバーヘッドに対応）。
- `execute_http_request` は `headers.len() <= 256` と `body.len() <= 16 MiB` を検証し、超過を文字列エラーで拒否する（`validate_execute_args`）。スピル先は `.setup()` で `app_cache_dir()/payload-spill` を初期化し、初期化失敗はセットアップエラーとして伝播する（`app_cache_dir()` 取得失敗時のみ temp 配下 `radome-desktop-<pid>` へフォールバック）。起動時に `cleanup_stale_spill_files` で前回残存の `payload_*.bin` を削除する。
- `radome-payload://` ハンドラは純粋関数 `parse_payload_uri` で検証し、不正 URI に 400、不明な `execution_id` 等に 404、内部エラーに 500 を返す。数値パース失敗は 400（既定値フォールバックはしない）。`count` は共有定数 `radome_protocols::MAX_LINES_PER_READ = 2000` に制限する。全応答（エラー含む）に `Cache-Control: no-store` と `X-Content-Type-Options: nosniff` を付与する。
- `read_payload_lines` は `count` を共有 `MAX_LINES_PER_READ = 2000` にクランプし、`read_line_range` が `start_line` と返却バイト数（`MAX_RANGE_BYTES = 4 MiB`）を安全にクランプする。
- `AppState.executions` は `MAX_RETAINED_EXECUTIONS = 16` 件を上限として古い実行結果を退去し、退去した `SpilledFile` を削除する。
- `AppState` のロック取得失敗（poisoned lock）は文字列エラーとして返す。
- Tauri クレートには上記境界・退去・URI パーサ・引数検証の純粋単体テストがあるが、ローカル環境に GTK/WebKitGTK 開発依存と `pkg-config` がないためローカルコンパイルは未実施。CI の `tauri-check`（3-OS）がコンパイルをカバーする。

---

## 7. BYOK AI 設計（`radome-ai`）

### 7.1 現行実装（M1）

- **型**:
  - `WorkspaceAiPolicy`（`radome-core`）: `Disabled`（既定）| `LocalOnly` | `CloudAllowed`。
  - `ProviderKind`: `OpenAi` | `Anthropic` | `Gemini` | `Ollama` | `OpenAiCompatible`。
  - `AiWorkflowKind`: `GenerateRequest` | `GenerateTestsAndSchema` | `DiagnoseError` | `GenerateMockAndFuzz` | `SynthesizeOpenApi`。
  - `ScrubbedPromptRequest`: フィールド非公開（`model`, `prompt`, `redaction_count`）。`SecretScrubber::scrub` の成功時にのみ構築され、`model()` / `prompt()` / `redaction_count()` と `to_provider_body(ProviderKind)` を提供する。`Serialize` / `Deserialize` は実装せず、信頼できない JSON からの直接構築を禁止する（`compile_fail` doctest で担保）。
  - `to_provider_body`: OpenAI / OpenAI 互換は `{model, messages:[{role:"user", content}]}`、Anthropic は `{model, max_tokens: 2048, messages:[...]}`、Gemini は `{contents:[{parts:[{text}]}]}`、Ollama は `{model, stream:false, messages:[...]}`。
- **ポリシー強制**（`SecretScrubber::scrub(policy, endpoint, model, raw_prompt)`）:
  - `Disabled` → `AiError::PolicyDisabled`。
  - `LocalOnly` かつ endpoint ホストがループバック以外 → `AiError::CloudBlockedByPolicy`。ループバック判定: ドメイン `localhost`（大文字小文字不問）、IPv4 の `is_loopback()`（127.0.0.0/8）、IPv6 の `is_loopback()`（`::1`）。
  - `CloudAllowed` / ループバック `LocalOnly` は続行。
- **多段スクラブ（現行の実装順、M1 ハードニング済み）**:
  1. 既知シークレット（`SecretScrubber::new(Vec<(String, SecretString)>)`、4 文字以上）: Aho-Corasick で平文・標準 Base64（パディングあり/なし）・URL-safe Base64（パディングあり/なし）・percent-encoded 変種を `[REDACTED:<name>]` に置換（重複・重なりは最長一致優先）。
  2. PEM 秘密鍵ブロック: ラベルに `PRIVATE KEY` を含むブロック（RSA/EC/OPENSSH/ENCRYPTED/PRIVATE KEY、PGP `PRIVATE KEY BLOCK` を含む）→ `[REDACTED:PEM_PRIVATE_KEY]`。END ラベルは同名一致を要求し、終端が欠けた切り詰めブロックは末尾まで秘匿する。公開鍵ブロックは保持。
  3. 境界ベースの機密ヘッダ（`authorization`, `proxy-authorization`, `cookie`, `set-cookie`, `x-api-key`。コロン前の空白・大文字小文字・CRLF を許容）→ `[REDACTED:HEADER]`。curl `-H "..."`、YAML flow `{Authorization: ...}`、箇条書き、JSON 文字列値（`"headers":"Authorization: ..."`）、JSON の Cookie 配列（`{"Cookie":["..."]}`）をカバー。通常語・`authorization_url`・`x-api-keys` 等は保持。
  4. ヒューリスティックトークン: 3 パート JWT および 5 パート JWE（`eyJ...`、24 文字以上）→ `[REDACTED:JWT]`、`sk-` / `ghp_` / `github_pat_` / `xoxb-` / `AIza...` / `AKIA` → `[REDACTED:TOKEN]`（トークン境界を考慮し、短すぎる文字列・4 パート `eyJ...` 等は対象外）。
  - 置換回数は `redaction_count` に加算される。テストは `radome-ai` 20 件 + doctest 1 件（`known_secret_variants_redacted`, `known_secret_nopad_and_urlsafe_padded_variants_redacted`, `pem_pgp_private_key_redacted_and_adjacent_public_keys_preserved`, `pem_truncated_pgp_private_key_redacted_to_end`, `sensitive_headers_redacted_in_embedded_contexts`, `sensitive_header_boundary_precision_preserved`, `json_cookie_array_values_redacted`, `token_heuristics_extended_formats`, `loopback_policy_matrix`, `disabled_policy_always_rejected` 等）。
  - **残存制限（意図的に文書化）**: 4 文字未満の既知シークレットは対象外、JSON エスケープされたキー（例: `Authoriz\u0061tion`）は非デコード、折り返し継続行は先頭行のみ、機密ヘッダキー下の JSON オブジェクト値は非対応（文字列・配列のみ）、ヒューリスティック対象は上記形式に限定。
- **Schema-Only**: `to_schema_only_json(serde_json::Value)` が値ではなく型スケルトンを返す（`null`/`boolean`/`integer`/`number`/`string`、配列は `{type:"array", length, item}`、オブジェクトはキーごとに再帰）。
- **ワークフロープロンプト**: `build_workflow_prompt(workflow, context)` が 5 ワークフローの指示文 + `---` + コンテキストを返す。
- **Tauri 連携**: `preview_ai_scrub(policy, endpoint, model, raw_prompt)` が `SecretScrubber::default()`（既知シークレットなし）でスクラブし、`ScrubPreviewDto { model, scrubbedPrompt, redactionCount }` を返す。既知シークレットをキーチェーン／Vault からロードして渡す配線は計画（M6）。
- **送信禁止**: フロントエンド（WebView）から外部 AI API への直接 HTTP は禁止。CSP `connect-src` に外部 AI ホストを含めない。M1 時点では AI プロバイダへの実送信コード自体が存在しない。

### 7.2 計画（M6 中心、一部 M2）

- `AiProvider` トレイト（例: `async fn stream_completion(&self, req: ScrubbedPromptRequest) -> ...`）を Rust コアに実装し、`ScrubbedPromptRequest` のみを受け取ることでコンパイル時にスクラブ通過を強制する。
- プロバイダ: OpenAI、Anthropic、Google Gemini、OpenRouter、Azure OpenAI、OpenAI 互換エンドポイント、Ollama（既定 `http://127.0.0.1:11434`、API キー不要）、LM Studio、vLLM。すべて Rust コア（reqwest）経由で送信し、フロントエンドは Tauri IPC のみを使う。
- `SecretScrubber` 拡張（M6 残り）: 高エントロピー文字列検出、クラウド API キー形式の網羅、残存制限（上記 7.1）の改善（既知シークレットの URL-safe Base64 / percent 変種、PEM/ヘッダ境界、拡張ヒューリスティックは M1 で実装済み）。
- Schema-Only モードをクラウド AI の推奨既定とし、Dry-Run プロンプトプレビュー（マスク済みペイロードの差分表示と送信前承認）を UI に追加する。
- ワークスペースポリシーは `.radome/workspace.yaml` で Git 管理し、UI から変更可能にする。

---

## 8. クロスプラットフォームマトリクス

| 領域 | Windows 10/11 (x64 / ARM64) | macOS 13+ (Universal) | Linux (x64 / ARM64, X11 & Wayland) |
| --- | --- | --- | --- |
| WebView | WebView2（Evergreen Bootstrapper: `downloadBootstrapper`） | WKWebView | WebKitGTK 4.1 |
| 資格情報 | Credential Manager | Keychain | Secret Service（libsecret）+ Argon2id ファイルフォールバック |
| TLS ルート証明書 | CryptoAPI（`rustls-native-certs` / 計画: `rustls-platform-verifier`） | Security.framework | `/etc/ssl/certs` システムストア |
| パス・改行 | UNC プレフィックス正規化、保存時 LF 強制、`/` 相対パス、スピル／Vault の ACL 制限（計画） | APFS の大文字小文字非区別による ID 衝突回避、LF | XDG Base Directory（`~/.config/radome`, `~/.local/share/radome`）、Unix `0600` パーミッション |
| レンダリング／OS 統合 | High-DPI スケーリング、カスタムタイトルバーのドラッグ領域 | ネイティブメニューバー、Cmd ショートカット、Hardened Runtime + Notarization（M6） | Wayland の WebKitGTK GPU 合成フォールバック環境変数（計画） |
| パッケージング | `.msi` / NSIS `.exe` / `.msix`（M6） | Universal `.dmg` / `.app`（M6） | `.deb` / `.rpm` / `.AppImage` / Flatpak（M6） |
| 更新 | `tauri-plugin-updater`（Ed25519 署名検証必須、M6） | 同左 | AppImage は updater、deb/rpm/Flatpak はパッケージマネージャに委譲し通知（M6） |
| CI 検証 | `rust-check`（workspace）+ `tauri-check`（Tauri crate） | 同左 | 同左（`tauri-check` は apt で WebKitGTK/GTK 開発依存を導入） |

> CI の `tauri-check` は `cargo check` のみで、署名・バンドル・インストーラ生成は行わない（M1 スコープ外）。

---

## 9. パッケージング・アップデータ

- **現行設定**（`apps/desktop/src-tauri/tauri.conf.json`）: `bundle.active: true`、`targets: "all"`、アイコン 5 種（`icons/32x32.png`, `icons/128x128.png`, `icons/128x128@2x.png`, `icons/icon.icns`, `icons/icon.ico`）、Windows `webviewInstallMode: {"type": "downloadBootstrapper"}`、macOS `minimumSystemVersion: "13.0"` + `hardenedRuntime: true`、Linux `appimage.bundleMediaFramework: false`。
- **M1 成果物（配置・検証済み 2026-12-20）**: 必須 5 アイコンファイル（`32x32.png` 32×32、`128x128.png` 128×128、`128x128@2x.png` 256×256、`icon.icns`、`icon.ico`）を `apps/desktop/src-tauri/icons/` に配置し、`tauri.conf.json` の `bundle.icon` と一致する。あわせて SVG ソース（`radome-icon.svg`）と Tauri が生成するプラットフォーム用アイコン（`icon.png`, `64x64.png`, `Square*Logo.png`, `StoreLogo.png`, `android/`, `ios/` 等、計 20 エントリ）が同ディレクトリに存在する。`verifier_M2_frontend_config` が存在・寸法・PNG/ICO/ICNS magic を検証済み（AC-7 PASS）。
- **計画（M6）**: 3-OS の署名・公証（macOS Hardened Runtime + Notarization、Windows コード署名）、インストーラ生成（MSI/NSIS/MSIX、Universal DMG、deb/rpm/AppImage/Flatpak）、`tauri-plugin-updater` による更新（Ed25519 署名検証必須; Linux は AppImage のみ updater 、他はパッケージマネージャへ委譲）。M1 では署名・リリース・本番デプロイを行わない。

---

## 10. CI/CD 設計

CI 定義は本マイルストーンで拡張済みであり、`.github/workflows/ci.yml` に以下の 5 ジョブが存在する（実行結果は検証担当・GitHub Actions の記録を正とする。GitHub Actions 上での実行は未確認）。全 action は commit SHA 固定（バージョンコメント付き）、top-level 権限は `permissions: contents: read`。

| ジョブ | ランナー | 内容 |
| --- | --- | --- |
| `rust-check` | `ubuntu-latest` / `macos-latest` / `windows-latest` マトリクス（`fail-fast: false`） | checkout、`dtolnay/rust-toolchain`（stable、`rustfmt`/`clippy`）、`Swatinem/rust-cache`、Linux のみ apt で `pkg-config` + `libdbus-1-dev` を導入、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` |
| `desktop-frontend-check` | `ubuntu-latest` | checkout、`pnpm/action-setup`（version 9）、`actions/setup-node`（node 22、pnpm cache、`cache-dependency-path: apps/desktop/pnpm-lock.yaml`）、`pnpm -C apps/desktop install`、`pnpm -C apps/desktop check` |
| `cargo-deny` | `ubuntu-latest` | checkout、`EmbarkStudios/cargo-deny-action` を 2 ステップ実行（`command: check`, `rust-version: "1.89"`）: ①ルート workspace、②`manifest-path: apps/desktop/src-tauri/Cargo.toml` |
| `tauri-check` | `ubuntu-latest` / `macos-latest` / `windows-latest` マトリクス（`fail-fast: false`） | checkout、pnpm 9 + node 22（cache: `apps/desktop/pnpm-lock.yaml`）、Rust stable（`rustfmt`）、`Swatinem/rust-cache`（`workspaces: apps/desktop/src-tauri -> target`）、`cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check`、Linux のみ apt で `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, `libgtk-3-dev`, `libxdo-dev`, `libssl-dev`, `build-essential`, `curl`, `wget`, `file` を導入、`pnpm -C apps/desktop install`、`pnpm -C apps/desktop build`、`cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml`、Linux のみ `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib` |
| `security-audit` | `ubuntu-latest` | checkout、`rustsec/audit-check`（SHA 固定、`token: ${{ secrets.GITHUB_TOKEN }}`）。ジョブ権限 `contents: read`, `checks: write`, `issues: write` |

- **`deny.toml`**（リポジトリルート、root と Tauri manifest の両方に適用）:
  - `[advisories]`: `yanked = "deny"`、`ignore = []`。
  - `[licenses]`: `confidence-threshold = 0.9`、許可ライセンス: MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Unicode-DFS-2016, Zlib, MPL-2.0, BSL-1.0, CC0-1.0, Unlicense, 0BSD, CDLA-Permissive-2.0, OpenSSL。
  - `[bans]`: `multiple-versions = "warn"`、`wildcards = "warn"`。
  - `[sources]`: `unknown-registry = "deny"`、`unknown-git = "deny"`。
  - **検証スナップショット（2026-12-20〜21）**: `cargo-deny 0.22.3` で root workspace が exit 0（`advisories ok, bans ok, licenses ok, sources ok`、error 0、非致命警告: duplicate 20 / license-not-encountered 5 / wildcard 6）、Tauri manifest（`--manifest-path apps/desktop/src-tauri/Cargo.toml --all-features`）も exit 0（同左、error 0、duplicate 42 / license 3 / wildcard 3）。RUSTSEC-2026-0459（`libsqlite3-sys 0.30.1`）と RUSTSEC-2026-0543（`chrono 0.4.46`）は依存更新（`rusqlite 0.41.1` → `libsqlite3-sys 0.39.1`、`chrono` 削除 → `time 0.3.55`）で解消し、`ignore = []` のまま。GitHub Actions 上での実行は最終回帰・監査待ち。
- **lockfile と `.gitignore`**: `Cargo.lock`、`apps/desktop/pnpm-lock.yaml`、`apps/desktop/src-tauri/Cargo.lock` はリポジトリに保持する。`.gitignore` は Cargo 生成物（`target`, `debug`, `*.pdb` 等）に加え、`node_modules/`, `dist/`, `.vite/`, `*.tsbuildinfo`, `apps/desktop/src-tauri/gen/`, `.DS_Store`, `*.log`, `.agents/teamwork/` を除外する（`.agent/` は除外しない）。アイコンや lockfile は無視しない。
- **ローカル検証コマンド**（CI と同じ）:
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture
  CI=true pnpm -C apps/desktop install --frozen-lockfile
  pnpm -C apps/desktop check
  cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
  # システムライブラリが揃っている場合のみ（事前に pnpm -C apps/desktop build）
  cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
  cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib
  # cargo-deny 導入環境のみ
  cargo deny --color never --locked check
  cargo deny --color never --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check
  ```

---

## 11. dev 専用 mock IPC 設計契約

ブラウザ（Tauri なし）で Vite 開発サーバーを開いて UI を Playwright 等で検証・スクリーンショット取得するため、**開発ビルド限定**の mock IPC を許可する。

### 11.1 ゲート条件（実装済み）

mock 実装を使用してよいのは、次の条件がすべて真のときのみ（`apps/desktop/src/lib/tauri.ts` の `shouldUseMockIpc` / `isTauriRuntime`）:

```text
import.meta.env.DEV === true
  AND Tauri ランタイムが存在しない
      （window.__TAURI_INTERNALS__ === undefined かつ window.__TAURI__ === undefined）
  AND import.meta.env.VITE_RADOME_MOCK が falsy フラグでない
      （trim + 小文字化して "0" / "false" / "no" / "off" なら mock 無効）
```

- Tauri デスクトップ実行時（`window.__TAURI_INTERNALS__` または `window.__TAURI__` が存在）は **常に実バックエンドの `invoke`** を使う。`VITE_RADOME_MOCK=1` を指定しても Tauri ランタイム内で mock を強制することはできない。
- Tauri 外の dev ブラウザ実行では mock が既定で有効。無効化したい場合は `VITE_RADOME_MOCK=0`（または `false` / `no` / `off`、大文字小文字不問）。
- 本番ビルド（`pnpm -C apps/desktop build`、`import.meta.env.DEV === false`）では mock 分岐を一切使用せず、`@tauri-apps/api/core` の `invoke` のみを呼ぶ。`import.meta.env.DEV` の静的置換とトップレベル副作用のない `mockIpc.ts` により production bundle から mock コードは除去される（検証済み: `dist/assets` に `radome-mock-fixture` / `createMockIpc` / `VITE_RADOME_MOCK` なし、`execute_http_request` あり）。
- フロントエンドから外部 HTTP リクエストを行わない（mock はインメモリの固定応答のみ。`fetch` による外部通信・`localStorage`/`IndexedDB` への書き込みなし）。

### 11.2 ブラウザ検証手順

```bash
pnpm -C apps/desktop install
pnpm -C apps/desktop dev
# ブラウザで http://localhost:1420 を開く（vite.config.ts: port 1420, strictPort）
# Tauri 外の DEV では mock が既定で有効。無効化: VITE_RADOME_MOCK=0 pnpm -C apps/desktop dev
```

### 11.3 mock が提供する契約（`apps/desktop/src/lib/mockIpc.ts`）

- `executeHttpRequest(args)` は `ExecutionSummary` 互換の固定サマリーを返す。`executionId` は `mock-exec-<n>` で呼び出しごとに一意。
  - 既定: inline 200 JSON（`content-type: application/json`、`x-radome-mock: radome-mock-fixture`）。
  - URL に `mock-404` を含む: inline 404 JSON。
  - URL に `mock-large` を含む: spilled サマリー（5,000 行の NDJSON、`isSpilled: true`、`previewText: null`、`content-type: application/x-ndjson`）。行ページング検証用。
  - URL に `mock-error` を含む / `mock://error` で始まる: ネットワーク失敗を模擬する reject。
  - `sha256Hex` は 64 桁 16 進の決定的 mock ダイジェスト（実 SHA-256 ではない）。リクエストヘッダ値は応答へエコーしない。
- `fetchPayloadLines(executionId, startLine, count)` は mock 側の行データから該当範囲を返し、`count` は 2000 にクランプ、`start` は負値を 0 にクランプ、未知 ID は reject する。
- **実装状況（2026-12-20〜21 の M1 時点スナップショット）**: 当時 5 ファイル 49 件のフロントエンドテストが pass、本番 bundle はクリーン（`radome-mock-fixture` 不在・`execute_http_request` あり）、実ブラウザ UI レビューで mock 経路を検証済み。M2〜M6・feature expansion で mock IPC にも環境・チーム Vault・バンドル等のコマンドが追加され、本番 bundle の禁止語スキャン（`prodBundle.test.ts`）で mock 混入を防ぐ。最新のテスト件数・検証結果は検証担当のログを参照。

---

## 12. 既知の制限・リスク

| 項目 | 内容 | 対応方針 |
| --- | --- | --- |
| M1 検証スナップショット | 2026-12-20〜21 時点の点時刻記録: 先行 full-workspace 実行で `fmt`/`clippy`/`test` exit 0（75 passed / 1 ignored）、最新修正ウェーブ後のクレート別: protocols 22（+1 ignored stress）・crypto 14・core 21・compat 4・mock 3・ai 20（+doctest 1）・auth 6・cli 1+smoke 4・script 2、100 MiB stress PASS（113,288,890 B, 0.018 ms seek）、frontend 49 tests PASS、cargo-deny root/Tauri とも exit 0、UI review PASS。**最新修正後の full-workspace 再実行は最終回帰待ち** | 最終回帰・敵対的レビュー再確認・独立 Victory/Success 監査は後続フェーズ |
| Windows ACL | スピルファイル・Vault の `0600` は Unix のみ。Windows の ACL 制限は未実装 | M1 後のハードニング（`CreateFileW` の DACL 等）で対応 |
| スピルファイルのクリーンアップ | 退去時のスピル削除、エラー時の部分スピル削除、Tauri 起動時の stale `payload_*.bin` 削除、CLI 終了時の per-PID ディレクトリ削除は実装済み。異常終了で残った CLI 側スピル等の回収は限定的 | 必要に応じて CLI 側の起動時クリーンアップを追加 |
| 計測の粒度 | 現行は TTFB / ダウンロード / 合計 / リダイレクト回数のみ。DNS / TCP / TLS / 圧縮前後サイズは未取得 | M2 で詳細タイムラインを実装 |
| SQLite インデックスの配線 | `LocalIndexDb` はクレートとして実装済みだが Tauri/UI から未使用 | M2 でワークスペース読込・履歴保存へ統合 |
| プロキシ | reqwest の `socks` フィーチャは有効だが、システムプロキシ検出・プロファイルは未実装 | M2 |
| OAuth2 / mTLS / TLS 検証スキップ | モデル・ヘルパーのみ。`HttpEngine` への適用なし | M2 |
| マルチプロトコル実ランタイム | GraphQL/gRPC/WS/SSE/MCP は補助関数・信頼ストアのみ | M3 |
| スクリプト実行 | rquickjs は未導入。制限定数と宣言的アサーション・JSON Diff のみ | M4 |
| テスト・検証の実行環境 | Tauri クレートのローカルコンパイル／テストは GTK/WebKitGTK 開発依存と `pkg-config` 不在のため未実施（境界・退去・URI パーサ・stale cleanup 等の単体テストはソース上に存在）。macOS/Windows の実機動作は未確認 | CI `tauri-check`（fmt check / `cargo check --locked` 3-OS / Linux `cargo test --locked --lib`）でカバー、実機検証は M6 |
| ローカルデータ保護 | Linux Secret Service 不在時のフォールバックはパスフレーズ入力経路が未配線 | M2（`RADOME_VAULT_PASSPHRASE` 等） |
| Tauri 実シェル | UI レビューは Vite DEV + ブラウザ mock IPC で実施し、Tauri WebView 上の実 `invoke` 往復・CSP 動作は未実行 | CI `tauri-check` と将来の実機検証で補完 |
| dev mock IPC | 実装済み・本番 bundle クリーン確認済み。Tauri 実行時は常に実 invoke（flag で mock 強制不可） | §11 のゲート条件を維持 |
| AI スクラバー残存制限 | 4 文字未満の既知シークレット、JSON エスケープキー、折り返し継続行、機密ヘッダキー下の JSON オブジェクト値、ヒューリスティック対象外形式 | M6 で順次改善（§7.1 に明記） |

---

## 13. 段階的実装マイルストーン

| マイルストーン | 内容 | 状態（M1 作成時点の記述。現行は §14 参照） |
| --- | --- | --- |
| **Milestone 1** | 基盤・暗号金庫・ストリーミング HTTP コア（MVP 骨格 + 100MB レスポンス耐性検証）。Cargo workspace、Tauri セキュア設定 + React/TS/Tailwind/CodeMirror pool、`radome-crypto`（OS keyring + Linux フォールバック + XChaCha20-Poly1305 Vault + Zeroize + tests）、`radome-core`（YAML LF/POSIX、多層環境、SQLite WAL+FTS5 履歴）、`radome-protocols`（HTTP/1.1-2 ストリーミング、クロスオリジンリダイレクトヘッダ除去、タイムライン計測、256 KiB スピル + raw IPC、`radome-payload://` + 仮想スクロールビューアを 100 MB ダミー JSON で検証）、`pnpm check`、全 fmt/clippy/test、詳細ドキュメント群、CI 拡張（cargo-deny + Tauri 3-OS check）、dev mock IPC、Tauri アイコン | 実装およびローカル検証スナップショット完了（2026-12-20〜21、点時刻記録）。最終回帰・敵対的レビュー再確認・独立 Victory/Success 監査は後続フェーズ |
| **Milestone 2** | OAuth2（PKCE/loopback/refresh）、AWS SigV4/GCP JWT のエンジン統合、mTLS・カスタム CA、テンプレートタグ + DAG チェーン解決 + 循環検出、Cookie Jar 統合、プロキシ、詳細ウォーターフォール、ビューア拡張、インポータ（Insomnia/Postman/Bruno/OpenAPI/HAR/Swagger/cURL）拡充 + コードスニペット（シークレットマスク） | 一部実装（§14・`docs/PARITY_AUDIT.md`。OAuth2 ブラウザフロー・CookieJar 送信配線等は report-only） |
| **Milestone 3** | GraphQL（Introspection/オートコンプリート/サブスクリプション）、gRPC（protox + Reflection + 全 4 モード）、WebSocket/Socket.io、SSE ライブ、SOAP/WSDL、MCP クライアント（Streamable HTTP/SSE/stdio + 承認） | 実装済み（Socket.io 固有・SOAP/WSDL は Planned。§14） |
| **Milestone 4** | rquickjs サンドボックス + `radome.*`/`insomnia.*`/`pm.*` シム、宣言的アサーション統合 + Diff ビューア、Collection Runner（並列・CSV/JSON データ駆動・JUnit/JSON/HTML）+ `radome` CLI 拡張 | 一部実装（QuickJS・アサーション・Diff・CLI 順次 runner は実装。並列/データ駆動/HTML・UI runner は Planned） |
| **Milestone 5** | OpenAPI 3.0/3.1 エディタ・高度 Lint・プレビュー・コレクション同期、axum モックサーバー高度化（動的応答・強制エラー・インスペクタ）、アプリ内 Git UI | 一部実装（Lint・インポート・モック・Git Status は実装。高度エディタ・動的応答は Planned） |
| **Milestone 6** | BYOK AI プロバイダ実装 + SecretScrubber 完全パイプライン + Schema-Only 既定化 + Dry-Run プレビュー UI + 5 ワークフロー、3-OS パッケージング・署名・公証・アップデータ | 一部実装（AI プロバイダ送信・Scrubber・Dry-Run・5 ワークフローは実装。署名・公証・アップデータは外部ステップ） |
| **Feature expansion（2026-12-21）** | 型付き form/multipart（ファイル・画像）/binary/XML・JSON CT、デスクトップ env/template 解決、暗号化チーム Vault、チームバンドル、画像プレビュー安全化、UI/UX 改善、商用／法務／依存整備 | 実装スナップショット（§14・`docs/PARITY_AUDIT.md`。検証結果は検証担当のログを正とする） |

---

## 14. Feature expansion（2026-12-21）の追補

M1 時点の記述（§1〜§13）を補完する、Milestone 2〜6 および 2026-12-21 feature expansion の実装詳細をまとめる。ステータスの正は `docs/PARITY_AUDIT.md`、チーム共有手順は `docs/TEAM_SHARING.md`、商用・法務は `docs/COMMERCIAL_READINESS.md`・`docs/LEGAL_COMPLIANCE.md` を参照。**テスト・ビルドの合否はここでは主張しない（検証担当のログを正とする）。** F2/F3 の UI 配線、`radome-sandbox` の `/image`・`/image.svg` フィクスチャ、C1 の `THIRD_PARTY_LICENSES.md`・`scripts/commercial_audit.py` の存在は最終コードで確認済み。**M5 再検証スナップショット（2026-12-21、検証 run の報告値）**: Rust `cargo test --locked --workspace` 259 passed / 0 failed / 1 ignored、フロントエンド `pnpm check` 15 テストファイル / 184 テスト、UI レビュー 21/21 steps・36 スクリーンショット（dark + light）・console error/warning 0、`commercial_audit.py --check` 117 passed / 0 failed / 0 advisory、静的チェック 60 passes、100 MiB stress PASS、`cargo build --locked --release --workspace` exit 0（約 35 秒、`radome` 7.4 MiB）。最終的な合否は検証担当のログを正とする。

### 14.1 ワークスペースと依存の現状

- Cargo workspace は **12 クレート**（§1・§3.1 の 9 クレートから `radome-app-core`、`radome-server`、`radome-sandbox` を追加）。workspace 外の Tauri クレート `radome-desktop` は独自 lockfile・lints を持つ。
- 現行 `[workspace.dependencies]` には HTTP/TLS（`reqwest`, `rustls`）、gRPC（`tonic`, `prost`, `prost-reflect`, `protox`）、WebSocket（`tokio-tungstenite`）、SSE（`eventsource-stream`）、スクリプト（`rquickjs`）、暗号（`zeroize`, `chacha20poly1305`, `argon2`, `hmac`, `sha2`, `rand`, `keyring`, `aho-corasick`）、DB/CLI/モック（`rusqlite`, `axum`, `clap`, `tempfile`）等が含まれる。`hkdf` は M1 時点の記述から削除済み。
- 依存の選定基準・ライセンス方針（permissive のみ + MPL-2.0 未改変例外、GPL/AGPL/SSPL 等の明示拒否）・未使用依存の整理結果・`cargo deny` 結果の記録は `docs/DEPENDENCY_POLICY.md` と `THIRD_PARTY_LICENSES.md` を正とする。

### 14.2 IPC コマンド（40 コマンド）

Tauri の `generate_handler![]` および `radome-server` の `ipc_handler` は既存 28 コマンドに以下の 12 コマンドを追加した **40 コマンド** を登録する。

| 追加コマンド | 引数（JS invoke → Rust） | 戻り値 | 概要 |
| --- | --- | --- | --- |
| `load_workspace_environments` | なし | `WorkspaceEnvironmentsDto` | 環境一覧と `activeEnv` を読込 |
| `save_workspace_environment` | `{ name, variables }` | `EnvironmentDto` | `environments/<name>.yaml` を保存 |
| `set_active_environment` | `{ name }` | `WorkspaceEnvironmentsDto` | `.radome/settings.yaml` の `active_env` を保存 |
| `team_vault_status` | なし | `TeamVaultStatusDto` | `{ exists, unlocked, path, secretNames }` |
| `team_vault_create` | `{ passphrase }` | `TeamVaultStatusDto` | 新規 Vault 作成（既存があればエラー） |
| `team_vault_unlock` | `{ passphrase }` | `TeamVaultStatusDto` | 復号・アンロック |
| `team_vault_lock` | なし | `TeamVaultStatusDto` | ロック |
| `team_vault_list` | なし | `VaultSecretEntryDto[]` | マスク済み一覧 |
| `team_vault_set_secret` | `{ name, value }` | `VaultSecretEntryDto` | 保存＋ファイル書込 |
| `team_vault_delete_secret` | `{ name }` | `void` | 削除＋ファイル書込 |
| `export_team_bundle` | `{ args: { outputPath, includeVault } }` | `TeamBundleSummaryDto` | バンドル書き出し |
| `import_team_bundle` | `{ args: { inputPath, includeVault, overwriteVault } }` | `TeamBundleSummaryDto` | バンドル取込（overlay） |

- `radome-server` の `MAX_IPC_BODY_BYTES` は **32 MiB**（16 MiB の base64 ファイルボディ + JSON オーバーヘッドに対応）。ブリッジは `window.__RADOME_SERVER_BRIDGE__ = true` を設定し、フロントエンドが `radome-payload://` の代わりに `/__radome_payload/<id>?raw=1` を生成できるようにする。
- フロントエンドの IPC ラッパー（`apps/desktop/src/lib/tauri.ts`）、型（`types.ts`）、dev 専用 mock IPC（`mockIpc.ts`）にも同じ 12 コマンドが追加され、本番 bundle への mock 混入は `prodBundle.test.ts` で防止される。
- **`radome-server` のバインドと Host/Origin 制約（M5 ハードニング）**: 既定バインドは **`127.0.0.1:1420`**（`RADOME_BIND` で上書き可能）。Docker Compose はコンテナ内で `RADOME_BIND=0.0.0.0:1420` を設定し、ホストには `127.0.0.1:1420:1420` のみを公開する。全ルート（静的/SPA フォールバック含む）に loopback `Host` allowlist（`localhost`, `127.0.0.1`, `[::1]`）を強制するミドルウェアを適用し、DNS リバインディングと非 loopback アクセスを遮断する。IPC はさらに per-boot ブリッジトークン（定数時間比較）、`Sec-Fetch-Site: same-origin`（存在時）、`Origin` ホストが存在時は `Host` と一致すること、allowlist 済み `Host` を要求する。server テストは 8 件、sandbox テストは 2 件（検証ログ参照）。

### 14.3 送信パイプライン: 環境解決と body 構築

**実行順（`AppCoreState::execute_http_request`）**:
1. 引数検証: ヘッダ ≤ `MAX_REQUEST_HEADERS`（256）、`body` ≤ 16 MiB、`form_fields` 合計 ≤ 16 MiB、`multipart_parts` 件数 ≤ 128・base64 長上限、`binary_data_base64` 長上限。
2. 環境 stack 読込: `workspace_base` ← `environments/base.yaml`（存在時）、`sub_environment` ← `environments/<env>.yaml`（存在時）。`env = args.environment || settings.active_env || "dev"`。desktop では選択 env ファイルが無くても base のみで続行。`folder_override` / `runtime_ephemeral` / `global` は CLI 互換のため空。
3. テンプレート解決（single-pass）: URL、各ヘッダ name/value、認証の全文字列フィールド、ボディテキスト、`form_fields` の name/value、`multipart_parts` の text name/value。secret lookup はローカル Vault → アンロック済みチーム Vault → OS キーチェーン。未解決 env/secret は明示エラーで送信中断（秘密値はエラーに含めない）。
4. body 構築（`build_request_body`）:
   - `form`: `form_fields` を `url::form_urlencoded::Serializer` でエンコードし `HttpBody::Text { content_type: Some("application/x-www-form-urlencoded") }`。旧クライアント互換（`form_fields` なし・`body` あり）は body をそのまま同 CT で送る。
   - `multipart`: `multipart_parts` 優先（旧 `multipart_fields` は text-only 互換）。file パートは `data_base64`（任意の `data:...;base64,` prefix・空白除去）優先→`file_path`。ファイル名はパス separator を `/` に正規化して basename 化・制御文字除去・空なら `file`・255 byte 超切詰め。パート名は空/CR/LF/NUL 拒否（≤256）。`content_type` は指定の `type/subtype` 形式検証、無ければ拡張子推定、無ければ `application/octet-stream`。
   - `binary`: `binary_data_base64`（+ `file_name`/`content_type`）優先、無ければ `binary_file_path`（regular file・16 MiB 上限維持）。拡張子から MIME 推定し `HttpBody::Binary { content_type: Some(mime) }`。
   - `json` / `xml`: `body` が `Some` のときのみ `HttpBody::Text` に `application/json` / `application/xml; charset=utf-8` を付与。`raw`/未指定は CT 自動付与なし。
   - 合計サイズ（name + filename + text bytes + 実データ bytes + 64×parts）≤ 16 MiB を最終検証。
5. 認証適用（`apply_auth_config`）: 解決済み値を使用。`api_key_in` は `header` / `query` / `cookie` を正しくマップ。`digest` / `gcp_jwt` は明示エラー、`oauth2_pkce` は `token` が無ければ明示エラー（silent no-op 廃止）。AWS SigV4 + multipart は明示エラー `"AWS SigV4 signing is not supported with multipart/form-data bodies"` で拒否する（通常の text/form/binary は署名可）。
6. 送信後: `final_url` に含まれる既知 secret 値（長さ ≥4）を `{{ secret.NAME }}` に置換して保存・返却。

**Content-Type / Content-Length の重複防止**:
- リクエストヘッダに `Content-Type` が無い場合のみ既定 CT を追加（ユーザー指定優先）。multipart は hop header から CT/CL を除去し reqwest が boundary 付き CT と正しい CL を設定。
- `prepare_hop_headers` は body が `Some` のとき常に `Content-Length` を除去して reqwest に再計算させる（Raw の CT は保持）。

**MIME 表（Rust/TS 共通・12 拡張子）**:
`png→image/png`, `jpg`/`jpeg→image/jpeg`, `gif→image/gif`, `webp→image/webp`, `svg→image/svg+xml`, `bmp→image/bmp`, `ico→image/x-icon`, `avif→image/avif`, `tiff`/`tif→image/tiff`, `apng→image/apng`（大文字小文字無視・先頭 `.` 許容）。文書系: `json→application/json`, `xml→application/xml`, `txt→text/plain`, `csv→text/csv`, `pdf→application/pdf`, `zip→application/zip`, `yaml`/`yml→application/yaml`。未知は `application/octet-stream`。Rust 公開関数: `image_mime_for_extension`, `mime_type_for_file_name`, `detect_upload_mime`。

### 14.4 環境管理契約

- **保存形式**: `environments/<name>.yaml` は既存 `EnvironmentFile`（`schema_version`, `name`, `variables`）を LF 原子的書込。環境名は `^[A-Za-z0-9_-]{1,32}$` のみ許可（`..`・separator・空を拒否）。読込は `environments/` 直下の `*.yaml` / `*.yml` のみ、symlink 無視、1 MiB 上限、stem=name。
- **アクティブ環境**: `.radome/settings.yaml` に `schema_version` と `active_env`（既定 `dev`）を保存。読込時に不正/欠損なら `dev`。
- **DTO**: `EnvironmentDto { name, fileName, variables }`、`WorkspaceEnvironmentsDto { activeEnv, environments }`。検証: 変数キーは trim 後非空・≤128・CR/LF/NUL 禁止、変数 ≤512 件、合計 ≤256 KiB、値は空可。
- **未オープン時**: `load_workspace_environments` は `{ activeEnv: "dev", environments: [] }` を返し、`save_workspace_environment` / `set_active_environment` は `"no workspace is open"` エラー。
- フロントエンドの `EnvironmentVaultDrawer` はバックエンド同期・保存・アクティブ切替・Team Vault・Team Share を提供し、`App.tsx` の環境セレクタはロード済み環境を表示する。

### 14.5 チーム Vault とチームバンドル

- **Vault 保存先**: `<workspace>/.radome/secrets.vault.enc`。`EncryptedVault::create(&SecretString, KdfParams::PRODUCTION)` / `open` / `save` を使用（§6.3 の暗号方式）。パスフレーズは `Zeroizing<String>`、ロック中/未アンロックの list/set/delete は `"team vault is locked"`、誤パスフレーズは `"invalid passphrase or corrupted vault"`。M5 ハードニング: Vault 操作では `.radome` の symlink / 非ディレクトリを拒否、Vault ファイルは 4 MiB 上限、unlock は KDF パラメータが `KdfParams::PRODUCTION`（64 MiB / 3 / 4）以下であることを検証し超過時は明示エラー、set/delete はクローンした Vault を保存してからコミット（保存失敗時にメモリ状態を変更しない）。
- **共有実装（`radome-core::team_bundle`）**: `TEAM_BUNDLE_FORMAT = "radome-team-bundle"`、`TEAM_BUNDLE_VERSION = 1`、`TEAM_VAULT_REL_PATH = ".radome/secrets.vault.enc"`、`MAX_BUNDLE_BYTES = 16 MiB`、`MAX_BUNDLE_FILE_BYTES = 4 MiB`、`MAX_BUNDLE_FILES = 2048`。
  - 型: `TeamBundle { format, version, exported_at, files: Vec<TeamBundleFile>, vault: TeamBundleVault }`、`TeamBundleImportReport { files_written, vault_imported, vault_skipped_existing, paths }`。
  - 関数: `build_team_bundle(root, include_vault)`、`validate_team_bundle`、`write_team_bundle_file`、`read_team_bundle_file`、`import_team_bundle(root, bundle, include_vault, overwrite_vault)`。
  - 許可パス: `.radome/workspace.yaml` と `.radome/settings.yaml` の完全一致、および `collections/`・`environments/`・`specs/` 配下で拡張子 `.yaml/.yml/.json/.proto/.md/.txt` のみ。`.radome/secrets.vault.enc` は `files` に含めず `vault` フィールドのみで扱う。
  - パス検証: `normalize_posix_rel_path` による相対 POSIX 化（絶対パス・`..`・Windows drive/UNC/backslash traversal 拒否）、重複パス拒否、件数・サイズ上限、import 先の既存 symlink コンポーネント拒否。M5 追加: `:` を含むパス、Windows 予約デバイス名、大文字小文字を無視した重複パス／ファイル・ディレクトリ prefix 衝突、`vault.included=false` なのに `vault.content` があるバンドルを拒否。
  - export: symlink 無視、隠し一時ファイル（`.tmp-*`・`.` 始まり）無視、非 UTF-8 はエラー。`include_vault=true` は Vault 必須＋`validate_vault_file_json` 検証後に埋め込み、無ければエラー。
  - import: 全件検証後に原子的書込（all-or-nothing、overlay で既存の未包含ファイルは削除しない）。Vault は `vault.included && include_vault` のときのみ処理し、既存ファイルあり & `!overwrite_vault` ならスキップ（`vault_skipped_existing`）、それ以外は Unix `0600` で原子的書込（`vault_imported`）。上書き時はメモリ上の `team_vault` をロック。`.radome/workspace.yaml` を含む場合は `ai_policy` を再読込。M5 追加: 失敗時のロールバックは Vault ファイルを `0600` で復元する。app-core の import は書き込み前に `.radome/workspace.yaml` を事前パースし、不正なバンドルはワークスペースを変更せずエラーにする。**import は仕様として `.radome/workspace.yaml`（`ai_policy` を含む）をバンドルの内容で置き換える**（明示的な信頼操作）。import 後、デスクトップは env／ツリー／ワークスペース状態を再読込する。
- **CLI**: `radome export-bundle --workspace <dir> --out <file> [--include-vault]`、`radome import-bundle --workspace <dir> --input <file> [--include-vault] [--overwrite-vault]`。Vault のパスフレーズ操作は CLI 対象外（デスクトップ/API のみ）。
- **app-core コマンド**: `export_team_bundle(ExportTeamBundleArgs { output_path, include_vault })` / `import_team_bundle(ImportTeamBundleArgs { input_path, include_vault, overwrite_vault })` → `TeamBundleSummaryDto { path, file_count, included_vault, vault_imported, vault_skipped_existing, bytes }`。ワークスペース未オープンはエラー、`output_path` が既存ディレクトリなら拒否、`input_path` は通常ファイルのみ。

### 14.6 画像プレビューと安全策

- `safe_raw_content_type` の allowlist に `image/tiff`・`image/apng` を追加。`image/svg+xml` は WebView 内 XSS 防止のため `application/octet-stream` を維持（既存の SVG ブロック断言を保持）。既存の `image/png`, `image/jpeg`, `image/gif`, `image/webp`, `image/avif`, `image/bmp`, `image/x-icon` は継続。
- `radome-sandbox` に `GET /image`（PNG 定数バイト、`Content-Type: image/png`）と `GET /image.svg`（`Content-Type: image/svg+xml`）を追加（Docker UI レビュー用）。
- フロントエンド（`responseUtils.ts` / `ResponsePane.tsx`）: `getResponseMimeType`（parameters 除去・trim・小文字）、`isServerBridgeRuntime`、`buildPayloadProtocolUrl(executionId, { isWindows?, raw?, serverBridge? })`（server bridge 時は `/__radome_payload/<id>?raw=1`）。画像プレビュー可否は `SAFE_IMAGE_PREVIEW_MIME_TYPES`（`image/svg+xml` を含まない）で判定し、`<img>` の `onLoad` で寸法、`onError` でフォールバック、総バイト数と Content-Type を表示。SVG 応答は安全メッセージを表示し、TIFF 等の WebView 非対応時は Hex へ誘導する。0 バイトのファイル選択は multipart／binary とも未送信（Planned、§14.9）。

### 14.7 認証の変更点（要約）

- Basic / Bearer / API Key（header・query・cookie）/ AWS SigV4 はテンプレート解決後に適用。空トークン・空 user/pass は従来どおりヘッダ付与なし（エラーにしない）。
- M5 修正: AWS SigV4 + multipart は明示エラー `"AWS SigV4 signing is not supported with multipart/form-data bodies"` で拒否する。未知の `apiKeyIn` は `"unsupported apiKeyIn location"` で拒否する。既知シークレットと候補名が衝突してもシークレットマスクをスキップしない。
- `oauth2_pkce`: `token` があれば Bearer 適用。無ければ明示エラー `"oauth2_pkce requires an access token for desktop send (interactive PKCE flow is not wired yet)"`。
- `digest` / `gcp_jwt`: 明示エラー `"digest auth is not yet supported for desktop sends"` / `"gcp_jwt auth is not yet supported for desktop sends"`。UI の Auth タブに未配線注記。
- 未知 type は `"unsupported auth type: <type>"` エラー。`none` / 空は何もしない。

### 14.8 商用・法務・依存品質（2026-12-21 追加）

- 法務・商用成果物: `LICENSE-MIT` / `LICENSE-APACHE`（`Copyright (c) 2026 y-mitsuyoshi`、`Apache-2.0 OR MIT`）、`NOTICE`、`THIRD_PARTY_LICENSES.md`（生成物）、`SECURITY.md`、`PRIVACY.md`、`docs/LEGAL_COMPLIANCE.md`、`docs/COMMERCIAL_READINESS.md`、`docs/DEPENDENCY_POLICY.md`、`scripts/commercial_audit.py`。
- `scripts/commercial_audit.py`: Python 3 stdlib のみ。`--generate` で実データ（`cargo metadata --locked` の root/Tauri、`pnpm -C apps/desktop licenses list --prod --json` 等）から `THIRD_PARTY_LICENSES.md` を決定的に生成し、`--check` で生成物一致・不許可ライセンス 0・必須ファイル・メタデータ整合・法務整合（免責文言・禁止表現・アセット検査）・デモ secret のデスクトップ配布物/起動経路への非混入を検証する。
- `deny.toml` は permissive のみの allowlist（MPL-2.0 は未改変利用の例外）に加え、GPL/AGPL/SSPL/LGPL/EUPL/BUSL 等の明示 deny と `unlicensed = "deny"` を設定する。root と Tauri manifest の両方に適用。
- 非提携・商標免責の正規文言は `NOTICE`・`docs/LEGAL_COMPLIANCE.md`・`README.md` に、UI には短縮版（`third-party-trademark-disclaimer`）を Tools / AI ドロワーに表示する。正式な商標調査・法務レビュー・コード署名・公証・リリース CI・SBOM・輸出管理確認は外部ステップとして `docs/COMMERCIAL_READINESS.md` に列挙する。
- 依存品質: 未使用依存の整理と lockfile 整合（`--locked` / `pnpm install --frozen-lockfile`）の結果、および `pnpm audit` のネットワーク可否は `docs/DEPENDENCY_POLICY.md` を正とする。

### 14.9 既知の制限・report-only（要約）

詳細は `docs/PARITY_AUDIT.md`。主なもの: Postman/Insomnia 形式へのエクスポート未実装、デスクトップ Collection Runner UI 未実装、OAuth2 ブラウザ PKCE フロー／Digest／GCP JWT 未配線（明示エラー）、AWS SigV4 + multipart は明示エラー、CookieJar のデスクトップ送信自動連携未配線、デスクトップ送信時の pre/post スクリプト自動実行未配線（Test Run / CLI で実行可）、multipart／binary の 0 バイトファイル選択は未送信（Planned）、SVG 応答のインライン非表示（意図的）、TIFF の WebView 非対応の可能性、Windows ACL 制限（Unix `0600` のみ）、Vault のパスフレーズ変更専用コマンドなし、テーマ選択はセッション限定（永続化・OS ライブ変更監視は Planned）、コード署名・公証・正式な法務／商標確認は外部ステップ。

### 14.10 UI テーマ（M5 追加）

- **対象**: `apps/desktop/src/lib/theme.ts` に `preferredTheme()` / `applyTheme(theme)` / `nextTheme(theme)`。ダーク／ライトの 2 テーマを持ち、初期テーマは OS の `prefers-color-scheme` に追従する（`main.tsx` で起動時に適用）。
- **CSS**: `apps/desktop/src/index.css` は `:root` の CSS 変数パレットを `html.light` で上書きし、Tailwind の組み合わせルール（`.bg-zinc-800.text-white` 等）と CodeMirror のライト用上書き（`.cm-editor` / `.cm-gutters`）を定義する。`color-scheme: dark` / `html.light { color-scheme: light; }` によりネイティブコントロールも追従する。
- **トグル**: `App.tsx` ヘッダーのボタン（`data-testid="theme-toggle"`、☀/☾、`aria-label` は `Switch to light theme` / `Switch to dark theme`）で切替。**選択はセッション限定で永続化しない**（ブラウザストレージへ書き込まない設計）。
- **テスト**: `apps/desktop/src/lib/theme.test.ts`（7 テスト）で `preferredTheme` / `applyTheme` / `nextTheme` / トグルを検証。
- **検証スナップショット（M5 再検証、検証ログ参照）**: UI レビュー 21/21 steps・36 スクリーンショット（dark + light）、console error/warning 0。ライトテーマのコントラストは AA 検証済み（13/13 サンプル、最小 5.48:1、`UI_REVIEW.md`）。
- **Planned**: テーマ選択の永続化と OS 設定変更のライブ監視リスナー。
