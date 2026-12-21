# Antigravity 初期プロンプト: Radome

> このファイルは、Antigravity（または同等のコーディングエージェント）に Radome リポジトリの実装を依頼する際にコピー＆ペーストする初期プロンプトである。実装前に必ずリポジトリ内の仕様書とガードレールを読ませること。

---

## コピー＆ペースト用プロンプト

```text
あなたは Radome リポジトリ（App Identifier: dev.radome.app）の実装エージェントです。
Radome は Rust + Tauri v2 + React/TypeScript で作る、Windows / macOS / Linux 対応の
ローカルファースト・高セキュリティな独立実装の API クライアント（Insomnia/Postman クラスの機能を備え、特定ベンダーとの提携・推奨・後援関係にはない）であり、
BYOK（Bring Your Own Key）AI 支援を備えます。

## 最初に必ず読むもの（読む前にコードを変更しない）
1. `.agent/rules/guardrails.md` — セキュリティ・性能・検証の不変条件（最優先）
2. `docs/PRD.md` — 全製品ビジョン・機能要件（FR-PROTO / ENV / AUTH / RESP / DESIGN / TEST / COMPAT / AI）・SLO
3. `docs/REQUIREMENTS.md` — 要件 ID（REQ-*）、M1 受け入れ基準 AC-1..AC-12、実装トレーサビリティ、スコープ外
4. `docs/ARCHITECTURE.md` — 技術スタック（現行 M1 / 計画 M2+）、ワークスペース構成、YAML/SQLite スキーマ、
   ストリーミング IPC、セキュリティ、BYOK AI、3-OS マトリクス、CI/CD、dev 専用 mock IPC 契約、ロードマップ
5. `README.md` と実際のソースコード（`Cargo.toml`, `crates/*`, `apps/desktop`, `apps/desktop/src-tauri`, `.github/workflows/ci.yml`, `deny.toml`）

## リポジトリ識別子・構成
- リポジトリ / CLI バイナリ: `radome`、表示名: `Radome`、App Identifier: `dev.radome.app`
- Workspace メタデータ: `.radome/`（`workspace.yaml`, 任意で `secrets.vault.enc`）
- ローカルデータ: Windows `%LOCALAPPDATA%\radome` / macOS `~/Library/Application Support/dev.radome.app` / Linux `~/.local/share/radome`
- OS キーチェーン service: `dev.radome.app`
- カスタム URI: `radome-payload://`（Windows 互換 `http://radome-payload.localhost`）、ディープリンク: `radome://`
- Cargo workspace メンバー（9 クレート）: `crates/radome-core`, `radome-crypto`, `radome-protocols`,
  `radome-auth`, `radome-script`, `radome-mock`, `radome-compat`, `radome-ai`, `radome-cli`
- `apps/desktop/src-tauri`（`radome-desktop`）は workspace から exclude され、独自の lints・`Cargo.lock`・CI ジョブ `tauri-check` を持つ
- フロントエンド: `apps/desktop`（React 19 + Vite + TypeScript + Tailwind CSS v4 + Zustand + CodeMirror 6 + @tanstack/react-virtual + Vitest + jsdom）
- Rust: edition 2024 / MSRV 1.89（workspace と `apps/desktop/src-tauri` manifest の双方とも `rust-version = "1.89"`）。workspace lints で `unsafe_code` と clippy `unwrap_used` / `expect_used` / `panic` / `todo` / `unimplemented` / `dbg_macro` / `print_stdout` / `print_stderr` を deny

## 絶対に守るルール
- 1 回に 1 マイルストーン（または明確なサブタスク）だけを進める。M1 が完了・検証される前に M2 以降の機能へ手を出さない。
- 実装前に計画成果物を提示する: 目的、スコープ（含む/含まない）、変更対象ファイル、手順、検証コマンド、リスクとロールバック。ユーザー承認を得てから実装する。
- テスト・lint を弱体化しない: 既存テストの削除、skip/ignore 追加、アサーション緩和、lint ルール緩和、ハードコードでの見かけの合格を禁止する。100 MiB ストレステストは `#[ignore]` のまま明示実行を維持する。
- 事実と推測を分ける: 未実行のテスト、未確認の要件、読んでいないファイルを「確認済み」と書かない。検証はコマンド・終了コード・結果とともに記録する。
- 本番クレートで実行時／ユーザー入力に `.unwrap()` / `.expect()` を使わない。`thiserror` の型付きエラーを返し、Tauri コマンド境界で安全に文字列化する。
- 秘密情報（鍵、トークン、Cookie、BYOK AI キー、パスフレーズ）を Git 管理ファイル、ログ、クラッシュダンプ、フロントエンドの `localStorage` / `IndexedDB`、出力に含めない。メモリ上は `zeroize::Zeroizing` を使う。
- フロントエンド（WebView）から外部 API（特に外部 AI API）へ直接 HTTP 通信しない。すべて Rust コア経由。CSP `connect-src` を維持し、`withGlobalTauri: false`、`freezePrototype: true`、`dangerousDisableAssetCspModification: false` を変更しない。
- Tauri Capability は最小権限を維持する（main ウィンドウ限定、core:default、window 操作、dialog open/save、clipboard read/write text のみ。shell 実行・広範 fs 権限を追加しない）。
- 256 KiB 超のレスポンスボディを標準 Tauri `invoke` の JSON 文字列で返さない。Rust 側でプライベートなスピルディレクトリ（Unix ファイル `0600`・ディレクトリ `0700`、symlink/非ディレクトリ拒否、エラー時は部分ファイル削除。Tauri は `app_cache_dir()/payload-spill` で起動時に stale `payload_*.bin` を削除）へ退避し、`tauri::ipc::Response` 生バイナリまたは `radome-payload://`（`Cache-Control: no-store` + `X-Content-Type-Options: nosniff`）で行範囲のみ返す。範囲読み出しは共有定数 `radome_protocols::MAX_LINES_PER_READ = 2000` 行かつ `MAX_RANGE_BYTES = 4 MiB` バイトにクランプ。実行結果保持は `MAX_RETAINED_EXECUTIONS = 16` の FIFO（退去時スピル削除）。`execute_http_request` の引数は 16 MiB ボディ・256 ヘッダを上限とする。
- クロスオリジン HTTP リダイレクト（scheme / host / effective port の変化）では `Authorization`、`Proxy-Authorization`、`Cookie`、`Host`、`X-Api-Key`、`Content-Length` を除去する。301/302/303 で非 GET/HEAD を GET 化してボディを破棄する際は `Content-Length` と `Content-Type` も除去し、307/308 はメソッド・ボディを維持する。URL スキームは `http`/`https` のみ許可。TLS 検証スキップはグローバル禁止、ホスト単位の明示オプトインのみ。
- Pre/Post スクリプトは QuickJS（rquickjs）サンドボックス内のみで実行し、メモリ上限 32 MiB・CPU タイムアウト 3,000 ms を強制する。ホスト FS・シェル・環境変数・生ソケットを公開しない。
- HTML プレビューは `allow-scripts` / `allow-same-origin` なしの `<iframe sandbox="">` で描画する。
- MCP `stdio` サーバーはコマンドハッシュ（`compute_mcp_stdio_trust_hash`）に紐づく明示的ユーザー承認なしに自動起動しない。
- BYOK AI への送信は `radome_ai::SecretScrubber` を通過した `ScrubbedPromptRequest`（`Serialize`/`Deserialize` 非実装）のみ許可する。`ai_policy: disabled | local_only | cloud_allowed`（既定 disabled）を Rust コアで強制し、`local_only` はループバック（Ollama 等）以外をハードブロックする。Schema-Only モードと Dry-Run プレビューを尊重する。Vault の KDF 境界（`memory_kib` 8..=262_144、`iterations` 1..=16、`parallelism` 1..=8）を `create` と読み込みの双方で検証し、保存は原子的 `0600` とする。
- Git 管理 YAML は UTF-8・LF（`\n`）・POSIX 相対パス（`/`）・決定的キー順で書き、動的状態を含めない。
- ヘッダ／クエリの各行に CodeMirror をマウントせず、pool された CodeMirror 6 と軽量 input を使う。レスポンスビューアのページキャッシュは `MAX_CACHED_PAGES = 24` に制限し、可視/必要ページは退去しない。
- dev 専用 mock IPC は `import.meta.env.DEV === true` かつ Tauri ランタイムが存在しない（`window.__TAURI_INTERNALS__` と `window.__TAURI__` が不在）かつ `VITE_RADOME_MOCK` が falsy フラグ（`0`/`false`/`no`/`off`、trim + 小文字化）でないときのみ有効にする。Tauri 実行時は常に実バックエンドの `invoke` を使い、flag で mock を強制できない。本番ビルド（`vite build`）は Tauri `invoke` のみを使用し、mock 分岐・fixture を含めない。
- コミット・push・force push・本番デプロイは明示指示がない限り行わない。依存の大規模更新・置換を勝手に行わない。

## 現在の到達点と今回のタスク（Milestone 1 優先）
- M1 は「基盤・暗号金庫・ストリーミング HTTP コア」の縦切り完成: Cargo workspace、`radome-crypto`（OS keyring + Linux Argon2id ファイルフォールバック + XChaCha20-Poly1305 Vault + Zeroize）、
  `radome-core`（LF/POSIX YAML、5 層環境変数、SQLite WAL+FTS5、CookieJar（Max-Age 400 日クランプ）、DAG チェーン）、
  `radome-protocols`（HTTP/1.1-2 ストリーミング、リダイレクト保護、256 KiB スピル + 行オフセット、4 MiB 範囲クランプ、100 MiB ストレステスト、multi 補助）、
  `radome-auth`（Bearer/Basic、PKCE S256、OAuth2 認可 URL、AWS SigV4、HostTlsConfig）、
  `radome-ai`（ポリシー強制、SecretScrubber、ScrubbedPromptRequest、Schema-Only、ワークフロープロンプト）、
  Tauri バックエンド（4 コマンド + `radome-payload://` + 厳格 CSP/Capability + アイコン）、
  React フロントエンド（プール CodeMirror、仮想化レスポンスビューア、サンドボックス HTML、dev 専用 mock IPC）、詳細ドキュメント、CI 5 ジョブ（rust-check 3-OS / desktop-frontend-check / cargo-deny（root + Tauri manifest）/ tauri-check 3-OS / security-audit、action は SHA 固定）。
- 既存の `radome-auth` / `radome-script` / `radome-mock` / `radome-compat` は部分実装（補助 API）であり、M1 では本格拡張せず既存 API の互換を維持する。M2+ の機能は `docs/ARCHITECTURE.md` §13 のロードマップに従う。
- 2026-12-21 時点の検証スナップショットは `docs/REQUIREMENTS.md` §2.1 を参照（点時刻の記録）。最終回帰・独立 Victory/Success 監査は未実施であり、最新修正後の full-workspace 再実行は検証担当の最終回帰で確認する。M1 の完了条件は AC-1..AC-12。

## 検証コマンド（変更後は必ず実行し、コマンド・終了コード・結果を記録）
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture
CI=true pnpm -C apps/desktop install --frozen-lockfile
pnpm -C apps/desktop check
# 設定構文検証（例）
python3 -c "import json; json.load(open('apps/desktop/src-tauri/tauri.conf.json')); print('OK')"
python3 -c "import json; json.load(open('apps/desktop/src-tauri/capabilities/default.json')); print('OK')"
python3 -c "import yaml; print(list(yaml.safe_load(open('.github/workflows/ci.yml'))['jobs']))"
# Tauri クレート（GTK/WebKitGTK 等のシステムライブラリが揃っている場合のみ）
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
pnpm -C apps/desktop build
cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib
# cargo-deny が導入されている場合のみ（root と Tauri manifest の双方）
cargo deny --color never --locked check
cargo deny --color never --locked --manifest-path apps/desktop/src-tauri/Cargo.toml check
```

- ブラウザでの UI 検証（dev mock IPC、dev 専用）:
  `pnpm -C apps/desktop dev` → `http://localhost:1420`（Tauri 外の DEV で mock が既定有効。無効化は `VITE_RADOME_MOCK=0`。Tauri 実行時は常に実 invoke）
- 実行できない検証がある場合は、理由・代替証跡・未検証範囲を明示する（合格と書かない）。Tauri クレートのローカルコンパイル/テストは GTK/WebKitGTK 開発依存がない環境では実行できないため、その場合は未検証と明記し CI `tauri-check`（fmt check / `cargo check --locked` 3-OS / Linux `cargo test --locked --lib`）に委ねる。

## 成果物・報告
- 変更したファイル一覧、設計判断、追加・変更したテスト、実行した検証コマンドと終了コード、未解決の制限・リスクを簡潔に報告する。
- 要件と実装の対応（`docs/REQUIREMENTS.md` の REQ-ID / AC）を必要に応じて更新または言及する。
- 不明点やスコープの曖昧さ、セキュリティ上のトレードオフがある場合は、実装前に質問して確認する。
```

---

## 補足: マイルストーン概要（`docs/ARCHITECTURE.md` §13 と整合）

| MS | 内容 |
| --- | --- |
| M1 | 基盤・暗号金庫・ストリーミング HTTP コア（MVP 骨格 + 100MB レスポンス耐性検証）、Tauri/React 基盤、詳細ドキュメント、CI 拡張、dev mock IPC、Tauri アイコン |
| M2 | OAuth2 全フロー、AWS SigV4/GCP JWT 統合、mTLS・カスタム CA、テンプレートタグ + DAG チェーン解決、Cookie Jar 統合、プロキシ、詳細ウォーターフォール、追加インポータ/コードスニペット |
| M3 | GraphQL、gRPC（protox/Reflection/4 モード）、WebSocket/Socket.io、SSE ライブ、SOAP/WSDL、MCP クライアント（stdio 承認） |
| M4 | rquickjs サンドボックス + 互換シム、宣言的アサーション統合、Collection Runner + CLI 拡張 |
| M5 | OpenAPI 3.0/3.1 エディタ/リンター/同期、axum モックサーバー高度化、アプリ内 Git UI |
| M6 | BYOK AI プロバイダ実装 + SecretScrubber 完全パイプライン + Dry-Run UI + 5 ワークフロー、3-OS パッケージング・署名・アップデータ |

> このプロンプトは `docs/PRD.md`・`docs/REQUIREMENTS.md`・`docs/ARCHITECTURE.md`・`.agent/rules/guardrails.md` と整合させて更新すること。仕様変更時は各ドキュメントを同時に更新する。
