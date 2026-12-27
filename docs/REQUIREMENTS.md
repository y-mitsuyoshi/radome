# Requirements & Acceptance Criteria: Radome（Milestone 1 基準）

> **Later implementation note (2026-12):** this file is the M1 snapshot and is kept for history; current implemented state (V3: Workspace Manager/templates, folder settings, global variables, saved examples, network console, JSON tree viewer, HEX raw slice, data-driven desktop runner, workspace exports, OpenAPI bidirectional sync) is documented in README.md and docs/PARITY_AUDIT.md.

| 項目 | 内容 |
| --- | --- |
| ドキュメント名 | Radome Requirements & Acceptance Criteria |
| バージョン | 1.0（Milestone 1 完了ターゲット時点） |
| 最終更新 | 2026-12-21 |
| 関連ドキュメント | `docs/PRD.md`（製品要件）、`docs/ARCHITECTURE.md`（技術設計）、`.agent/rules/guardrails.md`（不変条件）、`docs/ANTIGRAVITY_PROMPT.md`（実装エージェント向けプロンプト） |

> **本書の位置づけ**: 全製品（Milestone 1〜6）の要件を ID 付きで定義し、Milestone 1（M1）の受け入れ基準 AC-1〜AC-12、実装トレーサビリティ、セキュリティ不変条件チェックリスト、M1 スコープ外を明示する。
> **事実と推測の分離**: 本書の検証結果は 2026-12-20〜21 時点の**検証スナップショット**（実装・検証担当のログに基づく点時刻の記録）として扱う。最終回帰・敵対的レビュー再確認・独立 Victory/Success 監査は未実施であり、最終合否は検証担当・監査担当のコマンド出力と終了コードで確定する。最新の修正ウェーブ後の full-workspace テストは検証担当の最終回帰で再実行・確認予定。

---

## 1. 要件 ID 体系・優先度・ステータス

### 1.1 ID 体系

`REQ-<AREA>-<NNN>` 形式とする。

| AREA | 対象 |
| --- | --- |
| `CRYPTO` | `radome-crypto`（キーチェーン、暗号 Vault、Zeroize） |
| `CORE` | `radome-core`（ワークスペース、YAML、環境変数、SQLite、チェーン、Cookie） |
| `PROTO` | `radome-protocols`（HTTP ストリーミング、リダイレクト、退避、マルチプロトコル補助） |
| `AUTH` | `radome-auth`（認証ヘルパー、OAuth2、署名、TLS 設定） |
| `RESP` | レスポンス解析・診断（ウォーターフォール、ビューア、Diff） |
| `DESIGN` | OpenAPI エディタ／リンター／モックサーバー |
| `SCRIPT` | スクリプトサンドボックス、宣言的アサーション、Diff |
| `COMPAT` | インポータ、コードスニペット、Git 協調 |
| `AI` | BYOK AI ポリシー、SecretScrubber、Schema-Only、ワークフロー |
| `DESKTOP` | Tauri バックエンド、IPC、CSP/Capability、アイコン |
| `UI` | デスクトップフロントエンド（エディタ、ビューア、dev mock IPC） |
| `CLI` | `radome` CLI・Collection Runner |
| `CI` | CI/CD、lint、セキュリティ監査、lockfile |
| `DOCS` | 仕様書・README・ガードレール |
| `SEC` | セキュリティ不変条件（横断） |
| `PROC` | 検証・レビュー・監査プロセス |

### 1.2 優先度

- **Must**: 該当マイルストーンの完了に必須。
- **Should**: 品質・使い勝手のため強く推奨（未達時は理由を記録）。
- **Could**: 余力があれば実施。

### 1.3 ステータス定義

| ステータス | 意味 |
| --- | --- |
| `実装済み（検証済み・スナップショット）` | 実装と検証ログが確認でき、2026-12-20〜21 時点のローカル検証スナップショットで確認済み（最終回帰・独立監査は別途） |
| `実装済み（Tauri コンパイルは CI 対象）` | 実装・ソース上の単体テストは存在するが、ローカルに GTK/WebKitGTK 開発依存がないためコンパイル・テスト実行は CI `tauri-check` に委ねる |
| `一部実装（検証済み・スナップショット）` | 一部のみ実装済みで、残りは将来マイルストーン |
| `計画（M2+）` | 将来マイルストーンで実装予定（未実装） |
| `未確認` | 実装・検証のいずれかが確認できていない |

> ステータスは 2026-12-21 時点のスナップショットである。実装担当・検証担当の作業により更新されうるため、最終状態は `BOARD.md` と検証ログを参照する。

---

## 2. Milestone 1 受け入れ基準（AC-1〜AC-12）

以下は確定タスクプロンプト（`CONFIRMED_PROMPT.md`）の受け入れ基準を逐語で再掲し、各 AC に検証コマンドと証跡種別を対応付けたものである。

### AC-1
> Docs exist and are mutually consistent: `docs/PRD.md` (full product requirements incl. FR-PROTO..AI, SLOs, AI privacy), `docs/ARCHITECTURE.md` (stack, workspace, YAML/SQLite schema, streaming IPC, crypto/AI, cross-platform matrix, milestones with implemented-vs-planned honesty), `docs/REQUIREMENTS.md` (IDs + acceptance criteria + M1 mapping), `docs/ANTIGRAVITY_PROMPT.md`, `README.md`, `.agent/rules/guardrails.md`.

- **検証方法**: 対象ファイルの存在確認と相互参照のレビュー（静的）。
- **コマンド例**:
  - `test -f docs/PRD.md && test -f docs/ARCHITECTURE.md && test -f docs/REQUIREMENTS.md && test -f docs/ANTIGRAVITY_PROMPT.md && test -f README.md && test -f .agent/rules/guardrails.md`
- **証跡種別**: ファイル一覧、レビュー記録（`reviewer` / 監査）。

### AC-2
> `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass.

- **検証コマンド**:
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  ```
- **証跡種別**: コマンド実行ログ（終了コード 0）。

### AC-3
> `cargo test --workspace` passes; test count increases with meaningful new tests for M1 behaviors; no weakened/skipped existing tests (100 MiB stress remains explicit `--ignored`).

- **検証コマンド**: `cargo test --workspace`
- **証跡種別**: テスト実行ログ（終了コード 0、テスト件数、既存テスト非削除・非 skip の確認）。100 MiB ストレステストに `#[ignore]` が維持されていることの静的確認。

### AC-4
> 100 MiB stress test executed & passes if resources allow; otherwise documented honestly with reason.

- **検証コマンド**:
  ```bash
  cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture
  ```
- **証跡種別**: 実行ログ（終了コード 0）。実行不能時は理由・代替証跡（CI 実行結果等）を明記。

### AC-5
> `pnpm -C apps/desktop check` (typecheck + vitest + build) passes; frontend tests cover store send flow, payload paging/viewer behavior, dev mock IPC, and tauri wrapper.

- **検証コマンド**:
  ```bash
  pnpm -C apps/desktop check
  ```
  （内部で `pnpm typecheck` → `pnpm test` → `pnpm build` を順次実行）
- **証跡種別**: 実行ログ（終了コード 0）およびテストファイル一覧。

### AC-6
> Dev-only mock IPC works when running Vite in a browser without Tauri (`import.meta.env.DEV`), while production build still uses Tauri `invoke` only; verified by tests/build inspection.

- **検証方法**: vitest（mock IPC のゲート条件・応答）、`pnpm -C apps/desktop build` 後の生成物検査（本番ビルドにモック経路が含まれない／`invoke` のみ）、静的コードレビュー。
- **証跡種別**: テストログ、ビルドログ、`dist/` の grep 等による確認記録。

### AC-7
> `apps/desktop/src-tauri/icons/{32x32.png,128x128.png,128x128@2x.png,icon.icns,icon.ico}` exist and match `tauri.conf.json`; `tauri.conf.json` and `capabilities/default.json` remain strict (CSP, freezePrototype, minimal permissions).

- **検証方法**: アイコンファイル存在確認、`tauri.conf.json` の `bundle.icon` との一致、JSON 構文検証、CSP・`freezePrototype`・Capability 内容の静的レビュー。
- **コマンド例**:
  ```bash
  python3 -c "import json; c=json.load(open('apps/desktop/src-tauri/tauri.conf.json')); print(c['bundle']['icon'])"
  python3 -c "import json; d=json.load(open('apps/desktop/src-tauri/capabilities/default.json')); print(d['permissions'])"
  ls -l apps/desktop/src-tauri/icons
  ```
- **証跡種別**: ファイル一覧、JSON 検証出力、レビュー記録。

### AC-8
> Tauri crate code hardened (bounded `read_payload_lines` count, no panic-prone paths on user input, safe spill handling); local compile if system libs available, otherwise documented as unverified locally with CI coverage.

- **検証方法**: Tauri クレートの静的レビューと単体・境界テスト（該当する場合）、`cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml`（システムライブラリが利用可能な場合）。ローカル不可の場合は未検証と明記し、CI の Tauri 3-OS ジョブでカバー。
- **証跡種別**: コンパイルログまたは未検証理由の記録、CI 実行結果。

### AC-9
> `.github/workflows/ci.yml` remains valid YAML and includes 3-OS Rust lint/test, frontend check, cargo-deny, Tauri 3-OS check, security audit; `deny.toml` valid and `cargo deny check` passes locally if tool available (else config validated + documented).

- **検証方法**: YAML/TOML 構文検証、ジョブ定義レビュー、`cargo deny check`（ツールが利用可能な場合）。
- **コマンド例**:
  ```bash
  python3 -c "import yaml; d=yaml.safe_load(open('.github/workflows/ci.yml')); print(list(d['jobs'].keys()))"
  cargo deny check
  ```
- **証跡種別**: 構文検証出力、ジョブ一覧、`cargo deny check` ログまたは未実施理由。

### AC-10
> UI reviewed in a real browser with screenshots saved under run `screenshots/` and `UI_REVIEW.md` written; no console errors/unhandled rejections on main flows.

- **検証方法**: dev 専用 mock IPC を有効にした Vite 開発サーバーをブラウザで操作し、`UI_REVIEW.md` とスクリーンショットを実行ディレクトリ配下に保存。コンソールエラー・未処理 reject の有無を記録。
- **証跡種別**: `UI_REVIEW.md`、`screenshots/` 配下の画像、コンソールログ記録。

### AC-11
> Adversarial review (reviewer/challenger/security-reviewer) findings resolved or explicitly documented; independent Victory Auditor writes `VICTORY_AUDIT.md` with `VICTORY CONFIRMED`; Success Auditor writes `SUCCESS_AUDIT.md` with `SUCCESS CONFIRMED`.

- **検証方法**: レビュー報告書、`VICTORY_AUDIT.md`、`SUCCESS_AUDIT.md` の内容確認。監査担当には実装チームの推論・自己評価を渡さず、依頼原文・AC・差分・検証コマンドのみで独立再実行させる。
- **証跡種別**: 各レビュー／監査ドキュメント（判定文言を含む）。

### AC-12
> No secrets/tokens/AI keys in logs, Git-tracked files, or frontend localStorage/IndexedDB; guardrails invariants respected; no commits made.

- **検証方法**: 作業ツリーの grep 検査（秘密情報パターン）、フロントエンドコードの `localStorage`/`IndexedDB` 使用有無確認、`git log` によりコミットが追加されていないことの確認、Guardrails チェックリストのレビュー。
- **証跡種別**: 検査コマンド出力、`git log` 出力、静的レビュー記録。

### 2.1 検証スナップショット（2026-12-20〜21 時点・最終回帰前）

以下は点時刻のローカル検証記録の要約である。**最終回帰・独立監査の結果ではない**。最新の修正ウェーブ（protocols/crypto、core/compat/mock、ai、Tauri/CI、frontend）後の full-workspace 実行は検証担当の最終回帰で再確認する。

| 検証 | 結果（スナップショット） | 根拠 |
| --- | --- | --- |
| `cargo fmt --all -- --check` / `cargo clippy --workspace --all-targets -- -D warnings` / `cargo test --workspace` | 先行スナップショットで exit 0・75 passed / 0 failed / 1 ignored（`#[ignore]` の 100 MiB stress）。最新修正後の全体再実行は最終回帰待ち | `agents/fixer_M4_deps/handoff.md`, `logs/04_test_workspace.log` |
| 修正ウェーブ後のクレート別（点時刻） | `radome-protocols` 22 passed + 1 ignored、`radome-crypto` 14、`radome-core` 21、`radome-compat` 4、`radome-mock` 3、`radome-ai` 20 + doctest 1（`compile_fail`）、`radome-auth` 6、`radome-cli` 1 + `cli_smoke` 4、`radome-script` 2 | `agents/fixer_M4_protocols_crypto/logs/03_test.log`（14/22）、`agents/fixer_M4_core_compat_mock/handoff.md`（21/4/3）、`agents/fixer_M4_ai/handoff.md`（20+1）、`agents/implementer_M2_rust_ai/handoff.md` |
| 100 MiB ストレス（`--ignored --nocapture`） | PASS: `total_bytes=113,288,890`（約 108.04 MiB）、`total_lines=1,100,000`、`seek_ms=0.018`、`elapsed_ms=2489.5` | `agents/verifier_M2_stress/handoff.md`, `agents/implementer_M2_rust/logs/16_stress_after_fixture_fix.txt` |
| フロントエンド `pnpm -C apps/desktop check` | exit 0（Node 22.23.4 + pnpm 9.15.4、tsc + vitest 5 ファイル 49 テスト + vite build）。frozen lockfile install は先行スナップショットで exit 0 | `agents/implementer_M2_frontend/handoff.md` §7（`adversarial-fixes-check.log`）、`agents/verifier_M2_frontend_config/handoff.md` |
| 本番 bundle 検査 | `dist/assets` に `radome-mock-fixture` / `createMockIpc` / `VITE_RADOME_MOCK` なし、`execute_http_request` あり | `agents/implementer_M2_frontend/handoff.md` §7.2 |
| 設定・アイコン・ドキュメント | JSON/YAML/TOML 妥当、CI 5 ジョブ、icons 必須 5 種（計 20 エントリ）の存在・寸法・magic、docs 6 ファイル LF（CR=0）、ルート `src/` 削除済み | `agents/verifier_M2_frontend_config/handoff.md`, `agents/fixer_M4_tauri_ci/logs/07_static_validation.log` |
| `cargo deny`（0.22.3） | ルート workspace: exit 0（`advisories ok, bans ok, licenses ok, sources ok`、error 0、警告 duplicate 20 / license-not-encountered 5 / wildcard 6）。Tauri manifest（`--all-features`）: exit 0（同左、警告 duplicate 42 / license 3 / wildcard 3）。`ignore = []` のまま | `agents/fixer_M4_tauri_ci/logs/09_deny_root_final_summary.log`, `10_deny_tauri_final_summary.log`, `agents/fixer_M4_deps/handoff.md` |
| UI レビュー（Vite DEV + ブラウザ mock IPC、Playwright / msedge） | AC-10 PASS: console error 0、pageerror / unhandled rejection 0、外部通信 0、storage 空、`sandbox=""`、contrast AA、focus-visible ring、stale response クリア、mobile Send 表示。`UI_REVIEW.md` + `screenshots/` 15 PNG。Tauri 実シェルは未実行 | `UI_REVIEW.md`, `agents/ui-reviewer_M3/handoff.md` |
| Tauri クレートのコンパイル・テスト | **ローカル未実施**（`pkg-config` / GTK / WebKitGTK 開発依存なし）。CI `tauri-check`（fmt check、`cargo check --locked` 3-OS、Linux のみ `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib`）がカバー | `agents/verifier_M2_stress/handoff.md`, `.github/workflows/ci.yml` |
| 最終回帰・敵対的レビュー再確認・Victory/Success 監査 | **未実施（後続フェーズ）** | `BOARD.md` / 実行ディレクトリ |

---

## 3. 要件一覧

### 3.1 暗号・シークレット管理（REQ-CRYPTO）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-CRYPTO-001 | 鍵・シークレット・トークンは `zeroize::Zeroizing` 型（`SecretString` / `SecretBytes`）で保持し、drop 時にゼロクリアする | Must | M1 | 型エイリアスと Vault 内部の DEK/KEK が `Zeroizing` でラップされている | コードレビュー + `cargo test --workspace` |
| REQ-CRYPTO-002 | 個人シークレットは OS ネイティブ資格情報ストア（service 名 `dev.radome.app`）に保存する | Must | M1 | `OsKeyringBackend` が Windows Credential Manager / macOS Keychain / Linux Secret Service を利用する（`keyring` の native features） | ビルド確認、実機は手動検証（環境依存） |
| REQ-CRYPTO-003 | Linux で Secret Service 不在時は Argon2id ベースのローカル暗号化ファイル金庫へフォールバックする。本番 KDF は 64MiB / 3 iterations / parallelism 4 | Must | M1 | `KdfParams::PRODUCTION` が 65536 KiB / 3 / 4。`FileVaultBackend` が CRUD を提供 | 単体テスト `file_vault_backend_crud`、定数レビュー |
| REQ-CRYPTO-004 | チーム共有 Vault `.radome/secrets.vault.enc` は 256-bit DEK + XChaCha20-Poly1305（192-bit ランダム nonce、キー名 AAD）、DEK は Argon2id KEK でラップ（AAD `radome:vault:v1:dek`）、バージョン付き JSON、LF、Unix `0600`。M1 ハードニング実装済み: 原子的保存（同一ディレクトリ一時ファイル `0600` + rename）と `KdfParams` 境界検証（`memory_kib` 8〜262,144（256 MiB）、`iterations` 1〜16、`parallelism` 1〜8）を `EncryptedVault::create` と `from_json` の双方で実施。`get` の UTF-8 変換は未ゼロ化の一時コピーを避ける | Must | M1 | 誤パスフレーズで復号失敗、キー差し替えで AAD 検証失敗、平文が JSON に現れない、保存ファイルが LF、範囲外 KDF パラメータを `create` / `from_json` で拒否 | 単体テスト `vault_roundtrip_and_wrong_passphrase_fails`, `vault_aad_prevents_key_swapping`, `vault_rejects_out_of_range_kdf_params`, `vault_file_is_lf_private_and_atomic`（crypto 14 件） |

### 3.2 ワークスペース・環境・検索・チェーン（REQ-CORE）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-CORE-001 | `.radome/workspace.yaml`（`schema_version`, `id` = `ws_<ULID>`, `name`, `ai_policy`）を生成・直列化し、UTF-8 / LF / 決定的順序を保証する | Must | M1 | 初期化で `.radome/workspace.yaml` と `environments/base.yaml` 等が生成され、CR を含まない | 単体テスト `workspace_yaml_uses_lf_and_roundtrips` |
| REQ-CORE-002 | 環境変数は Global → Workspace Base → Sub-Environment → Folder Override → Runtime Ephemeral の優先順位で解決し、`{{ env.KEY }}` を展開する。未解決は `CoreError::UnresolvedVariable` | Must | M1 | 上位レイヤが下位を上書き。`secret.*` 等の非 env 式はそのまま保持される | 単体テスト `environment_stack_precedence_and_template_rendering` |
| REQ-CORE-003 | ローカル SQLite（Git 管理外）は WAL / `synchronous=NORMAL` / `foreign_keys=ON`、FTS5 `request_search_fts`（trigram）と `execution_history` テーブル・インデックス `(workspace_id, request_id, executed_at_ms DESC)` を持つ。短クエリは `chars().count() < 3`（Unicode 文字数。日本語 2 文字クエリも LIKE 対象）で判定し `LIKE ... ESCAPE '\'` によりワイルドカードをエスケープ。`recent_execution_ids` は `executed_at_ms DESC, execution_id DESC` で決定的に並べる | Must | M1 | スキーマが `docs/ARCHITECTURE.md` と一致し、検索・履歴記録・最近履歴取得が動作。`%` / `_` を含むクエリが全件一致せず、2 文字の日本語クエリが一致する | 単体テスト `sqlite_fts5_search_and_history`, `search_like_short_query_escapes_wildcards`, `search_like_short_multibyte_query_matches`, `recent_execution_ids_ordering_and_limit`（core 21 件） |
| REQ-CORE-004 | 相対パスは POSIX `/` 区切りへ正規化し、絶対パスは拒否する | Must | M1 | Windows 区切りを含む相対パスでも `/` になる | 単体テスト `normalize_posix_rel_path_cases` |
| REQ-CORE-005 | リクエスト YAML は 1 リクエスト = 1 ファイル（`*.req.yaml`）で、`schema_version`, `id` (`req_<ULID>`), `name`, `protocol`, `sort_order`, `tags`, `http` を持つ。動的状態を含めない | Must | M1 | `RequestSpec::new_http` と YAML round-trip が一致し、CRLF 入力も LF に正規化される | 単体テスト `workspace_yaml_uses_lf_and_roundtrips`, `yaml_lf_normalizes_crlf_and_roundtrips` |
| REQ-CORE-006 | リクエストチェーンは DAG のトポロジカル実行順を返し、循環を `CoreError::CyclicChainDependency` で検出する。JSONPath サブセット抽出（`$.a.b[0].c`）を提供する | Must | M1 | 依存順序が決定的、循環検出、配列インデックス抽出が可能 | 単体テスト `dag_resolves_order_and_detects_cycles`, `json_path_extracts_nested_fields_and_array_indices` |
| REQ-CORE-007 | Cookie Jar は RFC 6265 の domain / path / Secure / expiry スコープを扱い、`Set-Cookie` 取込と `Cookie` ヘッダ生成・クリアを提供する。`Max-Age` は正値を RFC 6265 の 400 日上限にクランプし `checked_add` で算出（`i64::MAX` 等でも panic しない）。`Max-Age <= 0` は該当 Cookie を削除 | Should | M1（モデル）/ M2（統合） | Secure Cookie は HTTPS のみ送信、パス不一致で送信しない。巨大 Max-Age でも panic せず 400 日にクランプ、0/負値で削除 | 単体テスト `cookie_jar_respects_domain_path_and_secure`, `cookie_jar_max_age_overflow_is_clamped_without_panic`, `cookie_jar_max_age_zero_and_negative_remove_cookie`, `cookie_jar_max_age_normal_sets_expiry`。HTTP エンジン／UI 統合は M2 |

### 3.3 通信エンジン（REQ-PROTO）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-PROTO-001 | HTTP エンジンは reqwest + rustls native roots で HTTP/1.1・HTTP/2、gzip / brotli / zstd 展開、カスタムメソッド、ヘッダ・ボディ送信をサポートする。URL スキームは `http`/`https` のみ許可（`UnsupportedScheme`）、接続タイムアウト 10 秒（全体タイムアウトなし）、ストリーム／書込みエラー時は部分スピルファイルを削除 | Must | M1 | `HttpEngine::execute` が `HttpExecutionResult`（status, final_url, headers, total_bytes, total_lines, sha256_hex, timing, payload）を返す | protocols 22 テスト + 1 ignored stress（`large_payload_spills_to_disk_and_reads_line_range`, `non_http_initial_url_rejected` 等） |
| REQ-PROTO-002 | リダイレクトは手動ループで処理し、`(scheme, host, effective port)` 変化時に `Authorization` / `Proxy-Authorization` / `Cookie` / `Host` / `X-Api-Key` / `Content-Length` を除去する。最大ホップ超過と Location 欠落は型付きエラー。301/302/303 の非 GET/HEAD は GET 化しボディを破棄し `Content-Length` / `Content-Type` を除去。307/308 はメソッド・ボディを維持。リダイレクト先も `http`/`https` のみ許可 | Must | M1 | クロスオリジンで上記 6 ヘッダが送信されず、同一オリジンでは保持される。301..303 の GET 化でボディ関連ヘッダが残らない | 単体/結合テスト `cross_origin_redirect_strips_auth_and_cookie`, `cross_origin_redirect_strips_host_and_body_headers`, `strip_sensitive_redirect_headers_targets_only`, `relative_and_same_origin_redirect_keeps_auth`, `redirect_to_non_http_scheme_rejected`, `same_origin_matrix`, `max_redirects_zero_and_chain_exceeded` |
| REQ-PROTO-003 | 累計 256 KiB 超のボディはアプリ専用のプライベートなスピルディレクトリへ退避する（`create_new`、Unix ファイル `0600`・ディレクトリ `0700`。シンボリックリンクや非ディレクトリ、既存の非 `0700` ディレクトリは拒否）。改行オフセットインデックスを構築し、`read_line_range(start, count)` が境界安全に O(1) シークで行範囲を返す。1 回の応答は `MAX_LINES_PER_READ = 2000` 行かつ `MAX_RANGE_BYTES = 4 MiB` バイトにクランプ（巨大 1 行は 4 MiB で切り詰め）。破損オフセット表は `InvalidPayloadState` | Must | M1 | 退避後も行数・内容が一致し、範囲外・0 件要求で安全に空を返す。4 MiB 超の単一行・2000 行超要求がクランプされる | 結合テスト + 単体テスト `read_line_range_bounds_and_caps`, `spill_file_is_private`, `spilled_line_range_invalid_offsets_returns_error_not_panic`, `spilled_line_range_across_small_chunks`, `inline_line_range_matches_lines_with_and_without_trailing_newline` |
| REQ-PROTO-004 | 100 MiB 超（約 108 MiB / 1,100,000 行）の NDJSON レスポンスを退避し、末尾 5 行のシークが 50ms 未満で取得できる | Must | M1 | `#[ignore]` ストレステストが成功（サイズ・spill・シーク断言は未変更） | `cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture`。スナップショット PASS: `total_bytes=113,288,890`, `total_lines=1,100,000`, `seek_ms=0.018` |
| REQ-PROTO-005 | マルチプロトコル補助 API: GraphQL ペイロード生成、SSE パーサ、gRPC メソッドパス検証、MCP stdio 信頼ハッシュ（コマンド+引数の SHA-256）と承認ストア、JSON-RPC エンベロープ | Must（補助）/ Should（本実装は M3） | M1 / M3 | 未承認または引数改変コマンドは `is_approved == false` | 単体テスト `sse_parser_handles_multi_line_events`, `mcp_stdio_trust_gate_blocks_unapproved_or_modified_args`, `grpc_path_and_graphql_payload_helpers` |
| REQ-PROTO-006 | 本格的な GraphQL（Introspection/SDL/購読）、gRPC（protox/Reflection/4 モード）、WebSocket/Socket.io、SSE ライブ接続、SOAP/WSDL、MCP クライアント実行 | Must | M3 | 各プロトコルの操作が UI/CLI から実行可能 | 計画（M3） |

### 3.4 認証・TLS・プロキシ（REQ-AUTH）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-AUTH-001 | Bearer / Basic ヘッダ値生成、PKCE S256 生成と認可 URL 構築、AWS SigV4 署名、ホスト単位 TLS 設定モデル（mTLS・カスタム CA・`danger_skip_verify_for_host`）を提供する | Must | M1（基盤） | Basic/Bearer エンコード、PKCE チャレンジ一致、SigV4 の決定論的署名 | 単体テスト `basic_and_bearer_headers_encode_correctly`, `pkce_s256_and_authorize_url`, `aws_sigv4_produces_deterministic_signature` |
| REQ-AUTH-002 | OAuth 2.0 全フロー（Authorization Code + PKCE、Client Credentials、Device Authorization、Implicit、Password）、ループバック／`radome://oauth/callback` 捕捉、トークン期限監視・自動更新 | Must | M2 | フロー完了後にトークンが保存され期限前に更新される | 計画（M2） |
| REQ-AUTH-003 | Digest / API Key（Header/Query/Cookie）/ OAuth 1.0a / Hawk / NTLM（任意）、Google Cloud JWT/OIDC、mTLS（PEM/PKCS#12）・OS ネイティブ証明書ストア・プロキシ設定 | Must | M2 | 各スキームが HTTP エンジンへ適用される | 計画（M2） |
| REQ-AUTH-004 | TLS 検証スキップはホスト単位オプトインのみ許可し、グローバル設定を禁止、UI に永続警告バッジを表示 | Must | M2 | グローバル設定経路が存在しない | 設計レビュー + テスト |

### 3.5 レスポンス解析・診断（REQ-RESP）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-RESP-001 | ウォーターフォールで TTFB・ダウンロード・合計・リダイレクト回数を表示し、M2 で DNS/TCP/TLS ハンドシェイク・証明書チェーン・圧縮前後サイズを追加する | Must | M1（基本計測）/ M2（詳細） | `TimingBreakdown` の値が UI に表示される | 単体テスト・UI レビュー |
| REQ-RESP-002 | JSON/XML/YAML/HTML/CSS/JS ビューア（仮想スクロール・折りたたみ・検索）、JSONPath/XPath フィルタ、画像/PDF/音声/Hex ビューア | Should | M1（行仮想化）/ M2+（各ビューア） | 100MB 超でも可視行のみ取得 | UI レビュー・テスト |
| REQ-RESP-003 | HTML プレビューは `<iframe sandbox="">`（`allow-scripts` / `allow-same-origin` なし）で描画する | Must | M1 | `App.tsx` の iframe が `sandbox=""` と `srcDoc` を使用 | 静的レビュー + UI レビュー |
| REQ-RESP-004 | 実行履歴と構造 Diff（ステータス・ヘッダ・正規化 JSON ボディ） | Should | M4/M5 | 過去実行と差分比較できる | 計画（M4/M5） |

### 3.6 API 設計・OpenAPI・モックサーバー（REQ-DESIGN）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-DESIGN-001 | OpenAPI 3.0/3.1 基本リンター（バージョン、`info.title`、leading slash、`operationId` 重複、`responses` 警告） | Should | M1（補助 API）/ M5（本格） | 重複 `operationId` を検出する | 単体テスト `openapi_linter_detects_duplicate_operation_ids` |
| REQ-DESIGN-002 | axum による内蔵ローカルモックサーバー（静的ルート、`MockRoute.headers` 適用（不正なヘッダ名・値はスキップ）、遅延注入、リクエストキャプチャ、404 フォールバック） | Should | M1（補助 API）/ M5（本格） | ルート応答・追加ヘッダ・キャプチャが動作し、不正ヘッダで panic しない | 単体/結合テスト `embedded_axum_mock_serves_routes_and_captures_requests`, `embedded_axum_mock_applies_route_headers`（mock 3 件）。V3: 保存済みレスポンス例のモック配信（`serve_examples_in_mock`）・OpenAPI Examples/Schema 由来ルート生成・Tools ドロワーのモック起動/停止を実装済み（README.md / docs/PARITY_AUDIT.md 参照） |
| REQ-DESIGN-003 | OpenAPI エディタ UI・ドキュメントプレビュー・コレクション生成/差分同期・Examples/Schema 由来動的応答・強制エラー UI | Should | M5 | UI から操作可能 | 一部実装済み（V3）: OpenAPI コレクション生成（`generate_collection_from_openapi`）・ワークスペースからの OpenAPI 逆生成（`generate_openapi_from_workspace`）・OpenAPI からのモックルート生成・保存済みレスポンス例のモック配信（`serve_examples_in_mock`）は Tools ドロワー「OpenAPI & Mock」タブから操作可能。ドキュメントプレビュー・強制エラー UI は未確認/計画（README.md / docs/PARITY_AUDIT.md 参照） |

### 3.7 スクリプト・アサーション・Diff（REQ-SCRIPT）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-SCRIPT-001 | 宣言的アサーション（StatusEq, DurationLtMs, HeaderExists, HeaderEq, BodyContains, JsonPathEq, JsonPathNotEmpty）を Rust ネイティブで評価する | Must | M4（現行 API は M1 に存在） | 期待どおり `passed` とメッセージを返す | 単体テスト `declarative_assertions_evaluate_correctly` |
| REQ-SCRIPT-002 | JSON 構造 Diff（Added / Removed / Changed、決定的なキー順） | Should | M4（現行 API は M1 に存在） | 追加・削除・変更を検出 | 単体テスト `json_structural_diff_reports_added_removed_and_changed` |
| REQ-SCRIPT-003 | QuickJS サンドボックス（rquickjs）: メモリ上限デフォルト 32MiB、CPU タイムアウト 3,000ms、ホスト FS/シェル/env/ソケット非公開、`radome.*` と `insomnia.*`/`pm.*` シム | Must | M4（制限定数は M1 に存在） | 無限ループ・メモリ膨張が制限内に停止 | 計画（M4）。定数は `DEFAULT_SCRIPT_MEMORY_LIMIT_BYTES` / `DEFAULT_SCRIPT_TIMEOUT_MS` |
| REQ-SCRIPT-004 | JSON Schema 検証アサーション | Should | M4 | スキーマ不一致を検出 | 計画（M4） |

### 3.8 互換・インポート・コード生成（REQ-COMPAT）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-COMPAT-001 | cURL / Insomnia v4 / Postman v2.1 / OpenAPI 3 のインポートで `RequestSpec` を生成する。cURL インポートは値付きフラグ（`-u/--user`, `--max-time` 等、`--flag value` と `--flag=value` の双方）の引数を消費し URL と誤認しない | Must | M1（現行 API） / M2（拡充） | 代表入力から正しいメソッド・URL・ヘッダ・ボディを抽出 | 単体テスト `curl_import_and_masked_snippet_generation`, `curl_import_skips_value_taking_flags`, `openapi3_import_extracts_operations`（compat 4 件） |
| REQ-COMPAT-002 | コードスニペット生成（cURL, Rust reqwest, Go net/http, TypeScript fetch, Python httpx）。機密ヘッダはデフォルトで `<REDACTED:...>` にマスクし、明示時のみ実値出力。cURL スニペットは URL・ヘッダ・ボディ中の `'` を `'\''` にエスケープ | Must | M1（現行 API） / M2（拡充） | マスク時に秘密値が含まれない。シングルクォートを含む入力がシェルクォートとして正しくエスケープされる | 単体テスト `curl_import_and_masked_snippet_generation`, `curl_snippet_escapes_single_quotes_in_url_and_headers` |
| REQ-COMPAT-003 | Insomnia v5 / Bruno / HAR 1.2 / Swagger 2.0 インポート、Ruby / HTTPie スニペット、OpenAPI 同期 | Should | M2 | 各形式を取込可能 | 計画（M2） |
| REQ-COMPAT-004 | Git ネイティブ協調（1 リクエスト = 1 YAML、アプリ内ブランチ表示・変更一覧・簡易 Diff） | Should | M5 | 標準 Git でレビュー可能なファイル構造 | 計画（M5） |

### 3.9 BYOK AI・プライバシー（REQ-AI）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-AI-001 | ワークスペース AI ポリシー `disabled | local_only | cloud_allowed`（既定 `disabled`）を Rust コアで強制する。`disabled` は拒否、`local_only` は非ループバックを拒否する | Must | M1 | 非ループバック宛て `local_only` が `CloudBlockedByPolicy` で失敗する | 単体テスト `local_only_blocks_cloud_and_scrubs_multi_stage` |
| REQ-AI-002 | `SecretScrubber` は送信前に段階的マスクを行う: ①既知シークレットの平文・標準/URL-safe Base64（パディングあり・なし双方）・percent-encoded 変種（`[REDACTED:<name>]`）、②ラベルに `PRIVATE KEY` を含む PEM ブロック（PGP `PRIVATE KEY BLOCK` 含む。切り詰めは末尾まで秘匿、公開鍵は保持）、③境界ベースの機密ヘッダ（`Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`。curl `-H`・YAML flow・コロン前空白・箇条書き・JSON 文字列値・Cookie 配列をカバー）、④ヒューリスティック（3 パート JWT / 5 パート JWE、`sk-`, `ghp_`, `github_pat_`, `xoxb-`, `AIza...`, `AKIA`、トークン境界考慮）。残存制限: 4 文字未満の既知シークレットは対象外、JSON エスケープされたキーは非デコード、折り返し継続行は非対応、機密ヘッダキー下の JSON オブジェクト値は非対応、ヒューリスティック対象形式は限定 | Must | M1 | 各パターンがプロンプトから除去され `redaction_count` が増える。誤検出しやすい通常語・短トークン・公開鍵は保持される | 単体テスト 20 件 + `compile_fail` doctest 1 件（`local_only_blocks_cloud_and_scrubs_multi_stage`, `known_secret_variants_redacted`, `known_secret_nopad_and_urlsafe_padded_variants_redacted`, `pem_pgp_private_key_redacted_and_adjacent_public_keys_preserved`, `sensitive_headers_redacted_in_embedded_contexts`, `sensitive_header_boundary_precision_preserved`, `json_cookie_array_values_redacted`, `token_heuristics_extended_formats` 等） |
| REQ-AI-003 | `ScrubbedPromptRequest` は `SecretScrubber::scrub` の成功時のみ生成され、プロバイダ別 JSON ボディ整形（OpenAI/OpenAI 互換、Anthropic、Gemini、Ollama）を提供する。`Serialize` / `Deserialize` は実装せず、信頼できない JSON からの直接構築を禁止（`compile_fail` doctest） | Must | M1 | 型のフィールドは非公開で、外部から直接構築・デシリアライズできない | コードレビュー + `compile_fail` doctest（`radome-ai` 20 テスト + 1 doctest） |
| REQ-AI-004 | Schema-Only モード: JSON 値を型スケルトン（`string`, `integer`, `number`, `boolean`, `null`, array `{type, length, item}`）へ変換し実値を除去する | Must | M1 | PII 値が出力に含まれない | 単体テスト `schema_only_strips_pii_values` |
| REQ-AI-005 | 5 つの AI ワークフロー（リクエスト生成、テスト+スキーマ生成、エラー診断、モック+ファジング、OpenAPI 逆生成）のプロンプトビルダーを提供する | Must | M1（ビルダーのみ） / M6（UI 統合） | `build_workflow_prompt` が各指示文を返す | コードレビュー（専用テストは未追加） |
| REQ-AI-006 | `SecretScrubber` の完全化: 高エントロピー文字列検出、API キー形式の網羅、Dry-Run プレビュー UI、残存制限（REQ-AI-002 記載）の改善。既知シークレットの URL-safe Base64 / percent 変種は M1 で実装済み | Must | M2/M6 | 残存制限に該当するケースが追加でカバーされる | 計画（M6） |
| REQ-AI-007 | BYOK プロバイダ実装（OpenAI, Anthropic, Gemini, OpenRouter, Azure OpenAI, OpenAI 互換, Ollama, LM Studio, vLLM）とストリーミング。`AiProvider::stream_completion` は `ScrubbedPromptRequest` のみ受け取る | Must | M6 | ポリシー・スクラバー通過後のみ送信可能 | 計画（M6） |
| REQ-AI-008 | フロントエンド（WebView）からの外部 AI API 直接 HTTP を禁止し、CSP `connect-src` でブロックする | Must | M1 | CSP に外部 AI ホストが含まれない。フロントエンドに外部 HTTP コードがない | 設定・コードレビュー（AC-12 関連） |

### 3.10 Tauri デスクトップバックエンド（REQ-DESKTOP）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-DESKTOP-001 | Tauri コマンド `execute_http_request` は HTTP 実行後に `ExecutionSummaryDto`（`execution_id`, `status`, `final_url`, `headers`, `total_bytes`, `total_lines`, `sha256_hex`, `timing`, `is_spilled`, `preview_text`）を返し、実行結果は `AppState`（`ExecutionStore`）に保持する。保持件数は `MAX_RETAINED_EXECUTIONS = 16` の FIFO で、超過時は最古の実行結果を退去し、退去したスピルファイルを削除する。引数は `MAX_REQUEST_BODY_BYTES = 16 MiB`・`MAX_REQUEST_HEADERS = 256` を検証。64 KiB 以下の inline ボディのみプレビュー文字列を返す | Must | M1 | 大容量ボディは `preview_text = null`、JSON へ本体を載せない。保持件数が 16 を超えない。16 MiB 超ボディ・256 超ヘッダはエラー | ソース上の単体テスト `store_evicts_oldest_and_returns_evicted`, `evicted_spilled_file_is_removed`, `execute_args_validation_enforces_caps`（Tauri ローカルコンパイルは未実施・CI 対象） |
| REQ-DESKTOP-002 | `read_payload_lines` は `tauri::ipc::Response` の生バイナリで行範囲を返し、`radome_protocols::MAX_LINES_PER_READ = 2000`（共有定数）で `count` をクランプする（`radome-protocols` 側でも `MAX_RANGE_BYTES = 4 MiB` バイトクランプを二重適用）。`radome-payload://` URI ハンドラは純粋関数 `parse_payload_uri` で検証し `start` / `count` を受け、応答（エラー含む）に `Cache-Control: no-store` と `X-Content-Type-Options: nosniff` を付与する。スピル先は `app_cache_dir()/payload-spill`（`.setup()` で初期化、失敗を伝播）で、起動時に前回残存の `payload_*.bin` をクリーンアップする | Must | M1 | 上限超過要求が 2000 行/4 MiB に切り詰められる。body > 256KiB を JSON 文字列で返さない。不正 URI は 400、不明 ID は 404、内部エラーは 500 | ソース上の単体テスト `payload_uri_parses_and_clamps`, `payload_uri_defaults`, `payload_uri_rejects_bad_id_and_query`, `payload_uri_error_status_mapping`, `cleanup_removes_only_stale_payload_spill_files`（Tauri ローカルコンパイルは未実施・CI 対象） |
| REQ-DESKTOP-003 | `init_radome_workspace` と `preview_ai_scrub` コマンドを提供し、エラーは文字列へ変換して返す（panic しない） | Must | M1 | 入力エラーが `Err(String)` になる | コードレビュー・Tauri チェック |
| REQ-DESKTOP-004 | `tauri.conf.json` は `withGlobalTauri: false`、厳格 CSP（`default-src 'self'; script-src 'self'; ...; connect-src 'self' ipc: http://ipc.localhost https://ipc.localhost radome-payload: http://radome-payload.localhost; frame-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'none'`）、`freezePrototype: true`、`dangerousDisableAssetCspModification: false` を維持する | Must | M1 | 設定ファイルが一致 | JSON 検証 + レビュー |
| REQ-DESKTOP-005 | `capabilities/default.json` は main ウィンドウ限定で `core:default`、window set-title/maximize/unmaximize/minimize/close、dialog open/save、clipboard read/write のみ許可する。shell 実行・広範 fs 権限を含まない | Must | M1 | 権限一覧が一致 | JSON 検証 + レビュー |
| REQ-DESKTOP-006 | バンドルアイコン `icons/{32x32.png,128x128.png,128x128@2x.png,icon.icns,icon.ico}` が存在し `bundle.icon` と一致する | Must | M1 | 5 ファイルが存在 | ファイル存在確認（AC-7） |
| REQ-DESKTOP-007 | Tauri クレートはユーザー入力で panic しうる経路を持たず、`unsafe_code` / `unwrap_used` / `expect_used` / `panic` / `todo` / `unimplemented` / `dbg_macro` / `print_stdout` / `print_stderr` を拒否する lints を持つ。manifest は `rust-version = "1.89"`、独自の `apps/desktop/src-tauri/Cargo.lock` を保持 | Must | M1 | `Cargo.toml` の lints とコードレビューで確認。`cargo fmt --manifest-path ... -- --check` は exit 0（スナップショット） | 静的レビュー + CI `tauri-check`（fmt check / `cargo check --locked` / Linux `cargo test --locked --lib`）。ローカルコンパイルは未実施 |
| REQ-DESKTOP-008 | パッケージング・署名・ macOS Hardened Runtime / Notarization・Windows webviewInstallMode `downloadBootstrapper`・Linux AppImage 設定を整備し、アップデータは Ed25519 署名検証を必須化する | Should | M6 | 3-OS 向けバンドル設定が存在 | 計画（M6） |

### 3.11 デスクトップフロントエンド（REQ-UI）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-UI-001 | リクエストエディタ UI: メソッド選択、URL 入力（Enter 送信）、ヘッダの軽量 input 行（CodeMirror を行ごとにマウントしない）、ボディ用に pool された CodeMirror 6、送信中/エラー表示、レスポンスタブ（Body/Headers/Sandboxed HTML）。UI レビュー修正: inline favicon、aria-label（URL・ヘッダ・CodeMirror body）、コントラスト（zinc-400）、focus-visible ring、狭幅レイアウト（`min-w-0`/`shrink-0`） | Must | M1 | UI が動作し、ヘッダ行に CodeMirror が存在しない。console error 0・非名付きコントロール 0・AA 合格 | 実ブラウザ UI レビュー（`UI_REVIEW.md`, AC-10 PASS）+ コンポーネントテスト |
| REQ-UI-002 | Zustand ストアの送信フロー: URL 必須、有効ヘッダのみ抽出、GET/HEAD はボディ送信なし、成功時 `response` 更新、失敗時 `error` 設定＋前回レスポンスをクリア、`isSending` 管理（送信中の再送を無視）、ヘッダ ID は単調カウンタで一意生成 | Must | M1 | 送信フローが期待どおり。エラー時に stale レスポンスが残らない。同一 ms の add/remove でも ID が衝突しない | 単体テスト `useRadomeStore.test.ts` 8 件 + UI レビュー |
| REQ-UI-003 | 仮想化レスポンスビューア: `@tanstack/react-virtual` で可視行のみ描画、200 行固定ページ（`PAYLOAD_PAGE_SIZE = 200`）、spilled 時は `fetchPayloadLines` で必要ページを取得、実行切替時にページキャッシュをクリア（stale 応答破棄）、取得失敗時は `role="alert"` + Retry、inline 時は `previewText` を表示。ページキャッシュは `MAX_CACHED_PAGES = 24` に制限し、可視/必要ページは退去しない（`selectPagesToRetain`） | Must | M1 | ページ計算・境界クランプ・末尾改行処理が正しい。実行切替・取得失敗で状態が壊れない。可視ページを追い出して再取得ループにならない | 単体テスト `payloadRange.test.ts` 12 件 + `VirtualizedResponseViewer.test.tsx` 6 件 |
| REQ-UI-004 | dev 専用 mock IPC: `import.meta.env.DEV === true` かつ Tauri ランタイムが存在しない（`window.__TAURI_INTERNALS__` と `window.__TAURI__` が不在）かつ `VITE_RADOME_MOCK` が falsy フラグ（`0`/`false`/`no`/`off`、trim + 小文字化）でないときのみ mock を使用する。Tauri 実行時は常に実バックエンドの `invoke`（`VITE_RADOME_MOCK=1` でも mock を強制不可）。本番ビルドは Tauri `invoke` のみで mock コードを含まない | Must | M1 | ブラウザで Vite 起動時に UI 操作可能（mock fixture: 既定 inline 200、`mock-404`、`mock-large`（5,000 行 spilled）、`mock-error`）。本番 bundle に mock marker なし・`execute_http_request` あり | `tauri.test.ts` 15 件 + `mockIpc.test.ts` 8 件 + `pnpm build` 生成物検査（`radome-mock-fixture` 不在）+ UI レビュー（AC-6 / AC-10 PASS） |
| REQ-UI-005 | レスポンスのバイナリ IPC を安全に UTF-8 デコードする（`ArrayBuffer`、`ArrayBufferView` は `byteOffset`/`byteLength` 尊重、`number[]` も受理。それ以外は `TypeError`） | Must | M1 | 各表現が正しくデコードされ、不正入力は `TypeError` | 単体テスト `tauri.test.ts`（`decodePayloadText` ケース） |
| REQ-UI-006 | アクセシビリティ: フォーム要素にラベル、キーボード操作可能、色のみに依存しないステータス表示 | Should | M1 | UI レビューで確認 | UI レビュー |
| REQ-UI-007 | コードエディタ／仮想ビューアの高度化（JSON/XML/YAML 折りたたみ、検索、JSONPath/XPath、画像/PDF/音声/Hex） | Should | M2+ | 各ビューアが動作 | 計画（M2+） |

### 3.12 CLI・Collection Runner（REQ-CLI）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-CLI-001 | `radome init [path] --name <name>` はワークスペースを初期化する（`.radome/workspace.yaml`, `environments/base.yaml`, `collections/`, `specs/`、LF） | Must | M1 | 生成ファイルが LF で内容が正しい | `tests/cli_smoke.rs` `init_creates_workspace_files_with_lf` |
| REQ-CLI-002 | `radome send <url> [-X method] [-H "K: V"] [--preview-lines N]` はストリーミング HTTP 実行結果（ステータス・計測・サイズ・行数・storage）と先頭行を表示する。スピルはプロセス ID 単位のディレクトリ（`radome-cli-spill-<pid>`）を使い終了時に削除する | Must | M1 | 実行結果が表示され、不正ヘッダはネットワーク前にエラー。スピル残留なし | `tests/cli_smoke.rs` `send_rejects_malformed_header_without_network` + 単体テスト `spill_dir_is_scoped_to_process_id` |
| REQ-CLI-003 | `radome run <collection_dir> [--junit <path>]` は `*.req.yaml` をソート順に実行し、HTTP status < 400 を PASS、それ以外・エラーを FAIL として集計し、JUnit XML を出力する | Must | M1 | 集計と JUnit XML が正しい | CLI スモーク・コードレビュー（専用 run テストは未追加） |
| REQ-CLI-004 | `radome import <curl|insomnia|postman|openapi> <input> [-o out_dir]` と `radome snippet <curl|rust|go|ts|python> <file> [--include-secrets]` と `radome lint <spec>` を提供する | Should | M1 | 各サブコマンドが動作する。lint は不正仕様で exit 1、正当仕様で成功 | `tests/cli_smoke.rs` `lint_invalid_openapi_exits_failure`, `lint_valid_openapi_succeeds` + CLI スモーク（cli 単体 1 + smoke 4） |
| REQ-CLI-005 | Collection Runner の並列実行、CSV/JSON データ駆動、JSON/HTML レポート、認証・アサーション統合 | Must | M4 | データ駆動テストと各レポートが動作 | 一部実装済み（V3）: デスクトップ Collection Runner で反復回数・遅延・CSV/JSON 行によるデータ駆動実行と JUnit XML + JSON レポートを実装済み。CLI `radome run` のデータ駆動フラグと並列実行・HTML レポートは未実装/計画（README.md / docs/PARITY_AUDIT.md 参照） |

### 3.13 CI・セキュリティ監査（REQ-CI）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-CI-001 | `rust-check` ジョブ: Ubuntu / macOS / Windows の 3-OS マトリクスで `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` を実行する。Linux のみ `pkg-config` と `libdbus-1-dev` を apt で導入。CI 全体は top-level `permissions: contents: read`、全 action は commit SHA 固定（バージョンコメント付き） | Must | M1 | YAML に 3-OS マトリクス・3 コマンド・Linux 依存ステップ・SHA 固定が存在 | YAML 検証 + 静的検証ログ（`07_static_validation.log`） |
| REQ-CI-002 | `desktop-frontend-check` ジョブ: pnpm 9 + Node 22 で `pnpm -C apps/desktop install` と `pnpm -C apps/desktop check` を実行する（キャッシュキーは `apps/desktop/pnpm-lock.yaml`） | Must | M1 | ジョブ定義が一致 | YAML 検証 + レビュー |
| REQ-CI-003 | `security-audit` ジョブ: `rustsec/audit-check@v2`（SHA 固定）により脆弱性監査を実行する。ジョブ権限は `contents: read` / `checks: write` / `issues: write` | Must | M1 | ジョブが維持され権限が最小限 | YAML 検証 + レビュー |
| REQ-CI-004 | `cargo-deny` ジョブ: ルート workspace と Tauri manifest（`manifest-path: apps/desktop/src-tauri/Cargo.toml`）の 2 ステップで `cargo deny check` を実行する（`rust-version: "1.89"`）。`deny.toml` は `advisories.yanked=deny`, `ignore=[]`, `licenses` allowlist, `bans.multiple-versions=warn`, `bans.wildcards=warn`, `sources` deny | Must | M1 | ジョブ 2 ステップと `deny.toml` が存在。cargo-deny 0.22.3 で両 manifest が exit 0（0 errors、no ignores） | YAML/TOML 検証、`09_deny_root_final_summary.log`, `10_deny_tauri_final_summary.log` |
| REQ-CI-005 | `tauri-check` ジョブ: 3-OS マトリクスで `cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check`、frontend ビルド、`cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` を実行。Linux では WebKitGTK/GTK 等の開発依存を apt で導入し `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib` も実行（署名・バンドルは行わない） | Must | M1 | ジョブ定義が一致 | YAML 検証（`07_static_validation.log`）+ レビュー。GitHub Actions 実行は最終監査待ち |
| REQ-CI-006 | lockfile（`Cargo.lock`、`apps/desktop/pnpm-lock.yaml`、`apps/desktop/src-tauri/Cargo.lock`）をリポジトリに保持し、`.gitignore` は Cargo/frontend/Tauri 生成物とログに加え `.agents/teamwork/` を除外する（`.agent/` は除外しない） | Must | M1 | lockfile が存在し無視されていない。`.agent/` 配下は追跡可能 | ファイル確認・`.gitignore` 検証ログ（`12_gitignore_check.log`） |

### 3.14 ドキュメント（REQ-DOCS）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-DOCS-001 | `docs/PRD.md`: ビジョン、対象ユーザー、SLO、FR-PROTO〜FR-AI、実装ステータス、DoD を記載 | Must | M1 | 本ファイルが存在し内容が AC-1 を満たす | レビュー |
| REQ-DOCS-002 | `docs/ARCHITECTURE.md`: 識別子、技術スタック（現行/計画）、ワークスペース構成、永続化、ストリーミング IPC、セキュリティ、AI、クロスプラットフォーム、CI/CD、dev mock IPC 契約、ロードマップ | Must | M1 | AC-1 を満たす | レビュー |
| REQ-DOCS-003 | `docs/REQUIREMENTS.md`: ID 体系、AC-1〜AC-12、M1 トレーサビリティ、セキュリティ不変条件、スコープ外 | Must | M1 | 本書 | レビュー |
| REQ-DOCS-004 | `docs/ANTIGRAVITY_PROMPT.md`: Antigravity 向けのコピー＆ペースト初期プロンプト（radome 識別子、厳格ルール、検証コマンド、M1 優先・M2〜M6） | Must | M1 | 実用的で docs と整合 | レビュー |
| REQ-DOCS-005 | `README.md`: 概要、ドキュメントリンク、リポジトリ構成、前提、検証コマンド、dev mock IPC プレビュー、CI 概要 | Must | M1 | コマンドが実在のスクリプトと一致 | レビュー |
| REQ-DOCS-006 | `.agent/rules/guardrails.md`: 全不変条件を維持し、完了チェックリストを実コマンドへ整合し、dev mock ゲート・テスト弱体化禁止・未検証結果の非主張・秘密情報非保存を追加 | Must | M1 | 35〜50 行程度で簡潔、内容が実態と一致 | レビュー |

### 3.15 検証・レビュー・監査プロセス（REQ-PROC）

| ID | 要件 | 優先度 | MS | 受け入れ基準 | 検証方法 |
| --- | --- | --- | --- | --- | --- |
| REQ-PROC-001 | UI レビューを実ブラウザで実施し、`screenshots/` と `UI_REVIEW.md` を残す | Must | M1 | 主要フローでコンソールエラー・未処理 reject がない | AC-10 |
| REQ-PROC-002 | 敵対的レビュー（reviewer / challenger / security-reviewer）を実施し、指摘を解消または明示記録する | Must | M1 | レビュー報告が存在 | AC-11 |
| REQ-PROC-003 | 独立した Victory Auditor と Success Auditor が監査し、`VICTORY CONFIRMED` / `SUCCESS CONFIRMED` を記録する | Must | M1 | 両監査ドキュメントが存在 | AC-11 |

---

## 4. M1 実装トレーサビリティ表

> 「テスト/証跡」欄は 2026-12-20〜21 時点の検証スナップショット（点時刻）を示す。最終回帰・独立監査の合否は検証担当・監査担当の記録を正とする。Tauri クレートはローカルに GTK/WebKitGTK 開発依存がないためコンパイル・テスト実行を CI `tauri-check` に委ねる。

| 要件 ID | 実装ファイル・関数/シンボル | テスト / 証跡（スナップショット） | ステータス |
| --- | --- | --- | --- |
| REQ-CRYPTO-001 | `crates/radome-crypto/src/lib.rs`: `SecretString`, `SecretBytes`, `EncryptedVault.dek`, `derive_kek`, `decrypt_raw` | crypto 14 passed（`vault_roundtrip_and_wrong_passphrase_fails` 等） | 実装済み（検証済み・スナップショット） |
| REQ-CRYPTO-002 | `crates/radome-crypto/src/lib.rs`: `KEYRING_SERVICE_NAME`, `OsKeyringBackend::{get_secret,set_secret,delete_secret}` | ビルド確認。OS 実機検証は環境依存（未実施） | 実装済み（OS 実機検証は未実施） |
| REQ-CRYPTO-003 | `crates/radome-crypto/src/lib.rs`: `KdfParams::PRODUCTION`, `FileVaultBackend` | `file_vault_backend_crud`（`FAST_TEST` 使用）、`vault_roundtrip_and_wrong_passphrase_fails` | 実装済み（検証済み・スナップショット） |
| REQ-CRYPTO-004 | `crates/radome-crypto/src/lib.rs`: `EncryptedVault::{create,save,to_json,set,get,from_json}`, `validate_kdf_params`, `DEK_WRAP_AAD`, `write_private_file` | crypto 14 passed（`vault_rejects_out_of_range_kdf_params`, `vault_file_is_lf_private_and_atomic`, `vault_aad_prevents_key_swapping` 等） | 実装済み（検証済み・スナップショット） |
| REQ-CORE-001 | `crates/radome-core/src/lib.rs`: `WorkspaceConfig`, `to_yaml_lf`, `write_yaml_lf`, `init_workspace_dir` | core 21 passed（`workspace_yaml_uses_lf_and_roundtrips`, `yaml_lf_normalizes_crlf_and_roundtrips`） | 実装済み（検証済み・スナップショット） |
| REQ-CORE-002 | `crates/radome-core/src/lib.rs`: `EnvironmentStack::{resolve_all,render_template}` | `environment_stack_precedence_and_template_rendering`, `render_template_*` | 実装済み（検証済み・スナップショット） |
| REQ-CORE-003 | `crates/radome-core/src/lib.rs`: `LocalIndexDb::{init_schema,index_request,search_requests,record_execution,recent_execution_ids}`（`chars().count() < 3`, `LIKE ... ESCAPE '\'`, `execution_id DESC` tie-break） | core 21 passed（`sqlite_fts5_search_and_history`, `search_like_short_query_escapes_wildcards`, `search_like_short_multibyte_query_matches`, `recent_execution_ids_ordering_and_limit`） | 実装済み（検証済み・スナップショット） |
| REQ-CORE-004 | `crates/radome-core/src/lib.rs`: `normalize_posix_rel_path` | `normalize_posix_rel_path_cases` | 実装済み（検証済み・スナップショット） |
| REQ-CORE-005 | `crates/radome-core/src/lib.rs`: `RequestSpec`, `HttpSpec`, `HeaderItem` | `workspace_yaml_uses_lf_and_roundtrips`, `yaml_lf_normalizes_crlf_and_roundtrips` + レビュー | 実装済み（検証済み・スナップショット） |
| REQ-CORE-006 | `crates/radome-core/src/chain.rs`: `ChainGraph::execution_order`, `extract_json_path` | `dag_resolves_order_and_detects_cycles`, `dag_cycle_and_stable_order`, `json_path_extracts_nested_fields_and_array_indices`, `json_path_edge_cases` | 実装済み（検証済み・スナップショット） |
| REQ-CORE-007 | `crates/radome-core/src/cookies.rs`: `CookieJar::{store_set_cookie,cookie_header_for,clear}`, `MAX_AGE_CAP_SECS`（400 日）, `checked_add` | core 21 passed（`cookie_jar_respects_domain_path_and_secure`, `cookie_jar_max_age_overflow_is_clamped_without_panic`, `cookie_jar_max_age_zero_and_negative_remove_cookie`, `cookie_jar_max_age_normal_sets_expiry`） | 実装済み（検証済み・スナップショット）。HTTP 統合は計画（M2） |
| REQ-PROTO-001 | `crates/radome-protocols/src/lib.rs`: `HttpEngine::{new,with_threshold,execute}`, `HttpExecutionResult`, `ensure_http_scheme`, `CONNECT_TIMEOUT = 10s` | protocols 22 passed + 1 ignored（`large_payload_spills_to_disk_and_reads_line_range`, `non_http_initial_url_rejected` 等） | 実装済み（検証済み・スナップショット） |
| REQ-PROTO-002 | `crates/radome-protocols/src/lib.rs`: `same_origin`, `strip_sensitive_redirect_headers`（6 ヘッダ除去）, `HttpEngine::execute` のリダイレクトループ | protocols 22 passed（`cross_origin_redirect_strips_auth_and_cookie`, `cross_origin_redirect_strips_host_and_body_headers`, `strip_sensitive_redirect_headers_targets_only`, `relative_and_same_origin_redirect_keeps_auth`, `redirect_to_non_http_scheme_rejected`, `same_origin_matrix`, `max_redirects_zero_and_chain_exceeded`） | 実装済み（検証済み・スナップショット） |
| REQ-PROTO-003 | `crates/radome-protocols/src/lib.rs`: `SPILL_THRESHOLD_BYTES`, `MAX_LINES_PER_READ`, `MAX_RANGE_BYTES = 4 MiB`, `create_private_spill_file`（`create_new`/`0600`/dir `0700`/symlink 拒否）, `HttpExecutionResult::read_line_range`, `build_line_offsets`, 部分スピル削除, `InvalidPayloadState` | protocols 22 passed + 1 ignored（`read_line_range_bounds_and_caps`, `spill_file_is_private`, `spilled_line_range_invalid_offsets_returns_error_not_panic`, `spilled_line_range_across_small_chunks`, `inline_line_range_matches_lines_with_and_without_trailing_newline` 等） | 実装済み（検証済み・スナップショット） |
| REQ-PROTO-004 | `crates/radome-protocols/tests/large_payload_stress.rs`: `large_payload_100mb_spill_and_seek`（`#[ignore]`、1,100,000 行） | `cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture` → スナップショット PASS（`total_bytes=113,288,890`, `total_lines=1,100,000`, `seek_ms=0.018`, `elapsed_ms=2489.5`） | 実装済み（検証済み・スナップショット、最終回帰で再確認） |
| REQ-PROTO-005 | `crates/radome-protocols/src/multi.rs`: `build_graphql_payload`, `parse_sse_stream`, `is_valid_grpc_method_path`, `compute_mcp_stdio_trust_hash`, `McpTrustStore`, `build_mcp_jsonrpc_request` | `sse_parser_handles_multi_line_events`, `mcp_stdio_trust_gate_blocks_unapproved_or_modified_args`, `grpc_path_and_graphql_payload_helpers` | 実装済み（検証済み・スナップショット） |
| REQ-PROTO-006 | —（未実装） | — | 計画（M3） |
| REQ-AUTH-001 | `crates/radome-auth/src/lib.rs`: `bearer_header_value`, `basic_header_value`（中間 `Zeroizing`）, `generate_pkce_s256`, `build_oauth2_authorize_url`, `sign_aws_sigv4`（`time::OffsetDateTime`）, `HostTlsConfig` | auth 6 passed（`basic_and_bearer_headers_encode_correctly`, `pkce_s256_and_authorize_url`, `aws_sigv4_produces_deterministic_signature`, `sigv4_query_order_independent_and_session_token`, `pkce_verifier_charset_and_length`, `authorize_url_preserves_existing_query_and_encodes_scope`） | 実装済み（検証済み・スナップショット） |
| REQ-AUTH-002〜004 | —（一部モデル/ヘルパーのみ） | — | 計画（M2） |
| REQ-RESP-001 | `crates/radome-protocols/src/lib.rs`: `TimingBreakdown`、`apps/desktop/src/App.tsx` の計測表示 | UI レビュー（`UI_REVIEW.md` AC-10 PASS） | 実装済み（検証済み・スナップショット） |
| REQ-RESP-002 | `apps/desktop/src/components/VirtualizedResponseViewer.tsx`（行仮想化・ページキャッシュ上限 24 のみ） | `payloadRange.test.ts` 12 件 + `VirtualizedResponseViewer.test.tsx` 6 件 + UI レビュー | 一部実装（検証済み・スナップショット）、高度ビューアは計画（M2+） |
| REQ-RESP-003 | `apps/desktop/src/App.tsx`: `<iframe sandbox="" srcDoc={...}>` | UI レビュー（`sandbox=""` tokens 空を DOM 確認） | 実装済み（検証済み・スナップショット） |
| REQ-RESP-004 | —（`radome-script::diff_json` は JSON 構造 Diff の補助） | `json_structural_diff_reports_added_removed_and_changed` | 計画（M4/M5） |
| REQ-DESIGN-001 | `crates/radome-mock/src/lib.rs`: `lint_openapi` | mock 3 passed（`openapi_linter_detects_duplicate_operation_ids`） | 実装済み（検証済み・スナップショット） |
| REQ-DESIGN-002 | `crates/radome-mock/src/lib.rs`: `spawn_mock_server`, `RunningMockServer`, `MockRoute.headers` 適用 | mock 3 passed（`embedded_axum_mock_serves_routes_and_captures_requests`, `embedded_axum_mock_applies_route_headers`） | 実装済み（検証済み・スナップショット）。V3 の保存済みレスポンス例モック配信（`serve_examples_in_mock`）は追加実装済み |
| REQ-DESIGN-003 | V3: `crates/radome-app-core/src/export_ops.rs`（`generate_collection_from_openapi`, `generate_openapi_from_workspace`）、`crates/radome-mock/src/lib.rs`（OpenAPI Examples/Schema 由来ルート生成）、`crates/radome-app-core/src/workspace_ops.rs`（`serve_examples_in_mock`）、`ToolsDrawer.tsx`「OpenAPI & Mock」タブ | V3 実装（`export_ops` / `workspace_ops` / `radome-mock` テストで確認）。ドキュメントプレビュー・強制エラー UI は未確認 | 一部実装済み（V3・詳細は README.md / docs/PARITY_AUDIT.md） |
| REQ-SCRIPT-001 | `crates/radome-script/src/lib.rs`: `evaluate_assertions`, `AssertionRule` | script 2 passed（`declarative_assertions_evaluate_correctly`） | 実装済み（検証済み・スナップショット） |
| REQ-SCRIPT-002 | `crates/radome-script/src/lib.rs`: `diff_json` | script 2 passed（`json_structural_diff_reports_added_removed_and_changed`） | 実装済み（検証済み・スナップショット） |
| REQ-SCRIPT-003 | `crates/radome-script/src/lib.rs`: `DEFAULT_SCRIPT_MEMORY_LIMIT_BYTES`, `DEFAULT_SCRIPT_TIMEOUT_MS`, `SandboxLimits`（実行ランタイムは未実装） | 定数レビュー | 計画（M4）。定数のみ実装済み |
| REQ-COMPAT-001 | `crates/radome-compat/src/lib.rs`: `import_curl`（値付きフラグ消費）, `import_insomnia_v4`, `import_postman_v21`, `import_openapi3` | compat 4 passed（`curl_import_and_masked_snippet_generation`, `curl_import_skips_value_taking_flags`, `openapi3_import_extracts_operations` 等） | 実装済み（検証済み・スナップショット）、拡充は計画（M2） |
| REQ-COMPAT-002 | `crates/radome-compat/src/lib.rs`: `generate_snippet`（`mask_secrets`）, `render_curl`, `shell_single_quote_escape` | compat 4 passed（`curl_import_and_masked_snippet_generation`, `curl_snippet_escapes_single_quotes_in_url_and_headers`） | 実装済み（検証済み・スナップショット）、拡充は計画（M2） |
| REQ-COMPAT-003〜004 | —（未実装） | — | 計画（M2 / M5） |
| REQ-AI-001 | `crates/radome-ai/src/lib.rs`: `SecretScrubber::scrub`（`WorkspaceAiPolicy` 分岐、loopback 判定）, `radome-core` の `WorkspaceAiPolicy` | ai 20 passed + doctest 1（`local_only_blocks_cloud_and_scrubs_multi_stage`, `loopback_policy_matrix`, `disabled_policy_always_rejected`） | 実装済み（検証済み・スナップショット） |
| REQ-AI-002 | `crates/radome-ai/src/lib.rs`: `scrub_known_secrets`, `redact_pem_blocks`, `redact_sensitive_headers`, `redact_heuristic_tokens` 他 | ai 20 passed + doctest 1（`known_secret_variants_redacted`, `known_secret_nopad_and_urlsafe_padded_variants_redacted`, `pem_pgp_private_key_redacted_and_adjacent_public_keys_preserved`, `sensitive_headers_redacted_in_embedded_contexts`, `sensitive_header_boundary_precision_preserved`, `json_cookie_array_values_redacted`, `token_heuristics_extended_formats` 等） | 実装済み（検証済み・スナップショット） |
| REQ-AI-003 | `crates/radome-ai/src/lib.rs`: `ScrubbedPromptRequest`（Serialize/Deserialize 非実装 + `compile_fail` doctest）, `to_provider_body` | ai doctest 1 passed（compile_fail）+ 単体テスト | 実装済み（検証済み・スナップショット） |
| REQ-AI-004 | `crates/radome-ai/src/lib.rs`: `to_schema_only_json` | `schema_only_strips_pii_values`, `schema_only_nested_and_empty` | 実装済み（検証済み・スナップショット） |
| REQ-AI-005 | `crates/radome-ai/src/lib.rs`: `build_workflow_prompt`, `AiWorkflowKind` | コードレビュー（専用テストは未追加） | 実装済み（テスト追加は任意） |
| REQ-AI-006〜007 | 一部実装（既知シークレット変種・拡張ヒューリスティックは M1 実装済み） | — | 計画（M2 / M6） |
| REQ-AI-008 | `apps/desktop/src-tauri/tauri.conf.json` の CSP `connect-src`、フロントエンドに外部 HTTP なし | 設定検証（35/35 assertions、CSP に外部ホストなし）+ コードレビュー（AC-12） | 実装済み（検証済み・スナップショット） |
| REQ-DESKTOP-001 | `apps/desktop/src-tauri/src/lib.rs`: `execute_http_request`, `ExecutionSummaryDto`, `MAX_INLINE_PREVIEW_BYTES`, `MAX_RETAINED_EXECUTIONS = 16`, `ExecutionStore`, `validate_execute_args`（16 MiB / 256 headers） | ソース上単体テスト `store_evicts_oldest_and_returns_evicted`, `evicted_spilled_file_is_removed`, `execute_args_validation_enforces_caps` | 実装済み（Tauri コンパイルは CI 対象） |
| REQ-DESKTOP-002 | `apps/desktop/src-tauri/src/lib.rs`: `read_payload_lines`（共有 `radome_protocols::MAX_LINES_PER_READ`）, `handle_payload_protocol`, `parse_payload_uri`, `PAYLOAD_SECURITY_HEADERS`（no-store / nosniff）, `spill_dir_for`（`app_cache_dir()/payload-spill`）, `cleanup_stale_spill_files` | ソース上単体テスト `payload_uri_parses_and_clamps`, `payload_uri_defaults`, `payload_uri_rejects_bad_id_and_query`, `payload_uri_error_status_mapping`, `cleanup_removes_only_stale_payload_spill_files` | 実装済み（Tauri コンパイルは CI 対象） |
| REQ-DESKTOP-003 | `apps/desktop/src-tauri/src/lib.rs`: `init_radome_workspace`, `preview_ai_scrub` | コードレビュー | 実装済み（Tauri コンパイルは CI 対象） |
| REQ-DESKTOP-004 | `apps/desktop/src-tauri/tauri.conf.json` | 設定検証 35/35 assertions（CSP・`withGlobalTauri:false`・`freezePrototype:true`・`dangerousDisableAssetCspModification:false`） | 実装済み（検証済み・スナップショット） |
| REQ-DESKTOP-005 | `apps/desktop/src-tauri/capabilities/default.json` | 設定検証（main 限定・10 権限・shell/fs なし） | 実装済み（検証済み・スナップショット） |
| REQ-DESKTOP-006 | `apps/desktop/src-tauri/icons/*`（必須 5 種 + `radome-icon.svg` + プラットフォーム用アイコン、計 20 エントリ） | `verifier_M2_frontend_config` 検証: 存在・寸法（32×32, 128×128, 256×256）・PNG/ICO/ICNS magic 合格（AC-7） | 実装済み（検証済み・スナップショット） |
| REQ-DESKTOP-007 | `apps/desktop/src-tauri/Cargo.toml`（`rust-version = 1.89`、lints）, `Cargo.lock`, `src/lib.rs` | `cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check` exit 0、静的検証（`TAURI_CARGO_TOML_OK`）。コンパイル・テスト実行は CI `tauri-check` | 実装済み（Tauri コンパイルは CI 対象） |
| REQ-UI-001 | `apps/desktop/src/App.tsx`, `components/CodeMirrorPool.tsx`, `index.html`（favicon）他 | UI レビュー AC-10 PASS（console error 0、非名付きコントロール 0、AA 合格、focus ring、mobile 修正） | 実装済み（検証済み・スナップショット） |
| REQ-UI-002 | `apps/desktop/src/store/useRadomeStore.ts`（単調ヘッダ ID、送信中ガード、エラー時 `response: null`） | `useRadomeStore.test.ts` 8 passed | 実装済み（検証済み・スナップショット） |
| REQ-UI-003 | `apps/desktop/src/components/VirtualizedResponseViewer.tsx`, `lib/payloadRange.ts`（`MAX_CACHED_PAGES = 24`, `selectPagesToRetain`）, `lib/tauri.ts` | `payloadRange.test.ts` 12 passed + `VirtualizedResponseViewer.test.tsx` 6 passed + UI レビュー | 実装済み（検証済み・スナップショット） |
| REQ-UI-004 | `apps/desktop/src/lib/tauri.ts`（`isTauriRuntime`, `shouldUseMockIpc`）, `lib/mockIpc.ts`, `vite-env.d.ts` | `tauri.test.ts` 15 passed + `mockIpc.test.ts` 8 passed、frontend 合計 49 passed、本番 bundle に mock marker なし・`execute_http_request` あり、UI レビューで mock 経路確認（AC-6） | 実装済み（検証済み・スナップショット） |
| REQ-UI-005 | `apps/desktop/src/lib/tauri.ts`: `decodePayloadText` | `tauri.test.ts` 15 passed（ArrayBuffer / Uint8Array / subarray / DataView / number[] / UTF-8 多バイト / TypeError） | 実装済み（検証済み・スナップショット） |
| REQ-CLI-001〜004 | `crates/radome-cli/src/main.rs`: `Commands::{Init,Send,Run,Import,Snippet,Lint}`, `cli_spill_dir`, `cleanup_spilled_payload`; `tests/cli_smoke.rs` | cli 単体 1 passed + `cli_smoke` 4 passed（init LF / lint invalid / lint valid / malformed header） | 実装済み（検証済み・スナップショット） |
| REQ-CI-001〜003 | `.github/workflows/ci.yml`: `rust-check`（3-OS + Linux pkg-config/libdbus-1-dev）, `desktop-frontend-check`, `security-audit`（権限 `checks/issues: write`）。top-level `permissions: contents: read`、全 action SHA 固定 | 静的検証 `07_static_validation.log`（ALL_STATIC_ASSERTIONS_PASSED） | 実装済み（検証済み・スナップショット。GitHub Actions 実行は未確認） |
| REQ-CI-004 | `deny.toml`（`wildcards = "warn"`）+ `.github/workflows/ci.yml` の `cargo-deny` 2 ステップ（root / Tauri manifest、`rust-version: "1.89"`） | `09_deny_root_final_summary.log` exit 0、`10_deny_tauri_final_summary.log` exit 0（0 errors、no ignores、警告のみ） | 実装済み（検証済み・スナップショット。GitHub Actions 実行は未確認） |
| REQ-CI-005 | `.github/workflows/ci.yml` の `tauri-check`（fmt check、`cargo check --locked`、Linux のみ `cargo test --locked --lib`） | 静的検証 `07_static_validation.log`。コンパイル/テスト本体は CI 実行待ち | 実装済み（CI 実行は未確認） |
| REQ-CI-006 | `Cargo.lock`, `apps/desktop/pnpm-lock.yaml`, `apps/desktop/src-tauri/Cargo.lock`（575 packages）, `.gitignore`（`.agents/teamwork/` を追加、`.agent/` は非除外） | `06_lock_facts.log`, `12_gitignore_check.log` | 実装済み（検証済み・スナップショット） |
| REQ-DOCS-001〜006 | `docs/PRD.md`, `docs/ARCHITECTURE.md`, `docs/REQUIREMENTS.md`, `docs/ANTIGRAVITY_PROMPT.md`, `README.md`, `.agent/rules/guardrails.md` | 最終同期更新（2026-12-21）。先行スナップショットで 6 ファイル LF（CR=0）確認済み、最終同期後の再確認は要実施 | 更新済み（最終 LF 再検証待ち） |
| REQ-PROC-001 | 実行ディレクトリ `UI_REVIEW.md`, `screenshots/`（15 PNG） | AC-10 PASS（スナップショット） | 実装済み（検証済み・スナップショット） |
| REQ-PROC-002 | 敵対的レビュー（`reviewer_M4`, `challenger_M4`, `security-reviewer_M4`）と修正ウェーブ | 指摘に対する fixer 群の修正・クレート別テスト記録あり。再レビュー・最終確認は未実施 | 一部完了（再確認待ち） |
| REQ-PROC-003 | `VICTORY_AUDIT.md`, `SUCCESS_AUDIT.md` | 未作成 | 計画（後続フェーズ） |

---

## 5. セキュリティ不変条件チェックリスト（Guardrails 対応）

`.agent/rules/guardrails.md` の各不変条件と、要件・検証観点の対応を示す。

- [ ] **ランタイム入力で panic しない**: 本番クレートで `.unwrap()` / `.expect()` 禁止、`thiserror` の型付きエラー（`Cargo.toml` の `unwrap_used`/`expect_used`/`panic` deny、Tauri クレートも同様の lints）。→ REQ-CRYPTO-*, REQ-DESKTOP-007, SEC-10
- [ ] **大容量ボディを JSON 文字列で `invoke` しない**: 256 KiB 超は一時ファイル退避 + raw `tauri::ipc::Response` / `radome-payload://`。1 回の範囲読み出しは `MAX_LINES_PER_READ = 2000` 行・`MAX_RANGE_BYTES = 4 MiB` にクランプ。保持実行は `MAX_RETAINED_EXECUTIONS = 16` FIFO で退去・スピル削除。→ REQ-PROTO-003, REQ-DESKTOP-001/002
- [ ] **Zeroize**: 鍵・シークレット・トークン・AI キーは `zeroize::Zeroizing`。Vault の KDF 境界（`memory_kib` 8〜262,144 / `iterations` 1〜16 / `parallelism` 1〜8）を `create`・`from_json` で検証、保存は原子的 `0600`。→ REQ-CRYPTO-001/004
- [ ] **秘密情報の非永続化**: Git 管理ファイル・ログ・クラッシュダンプ・`localStorage`/`IndexedDB` に生の秘密情報を書かない。→ AC-12, SEC-2/3
- [ ] **QuickJS サンドボックス**: スクリプトは QuickJS 内のみ、32MB / 3,000ms 制限、ホスト FS/シェル/env/ソケット非公開。→ REQ-SCRIPT-003
- [ ] **リダイレクト保護**: クロスオリジンで `Authorization` / `Proxy-Authorization` / `Cookie` / `Host` / `X-Api-Key` / `Content-Length` を除去。301..303 の GET 化では `Content-Length` / `Content-Type` も除去。307/308 はメソッド・ボディ維持。`http`/`https` 以外のスキームを拒否。→ REQ-PROTO-002
- [ ] **AI 送信前スクラブ**: 送信は `radome_ai::SecretScrubber` 通過後の `ScrubbedPromptRequest` のみ（`Serialize`/`Deserialize` 非実装）。フロントエンドから外部 AI HTTP 禁止。残存制限（4 文字未満の既知シークレット、JSON エスケープキー、折り返し行、オブジェクト値、対象ヒューリスティック形式）を明示。→ REQ-AI-001〜003, REQ-AI-006, REQ-AI-008
- [ ] **HTML プレビュー**: `<iframe sandbox="">`（`allow-scripts` / `allow-same-origin` なし）。→ REQ-RESP-003
- [ ] **MCP stdio 信頼承認**: コマンドハッシュに紐づく明示承認なしに自動起動しない。→ REQ-PROTO-005
- [ ] **3-OS 互換**: Windows / macOS / Linux でビルド・動作。→ REQ-CI-001/005, PRD 3.5
- [ ] **Git ファイル規約**: UTF-8 / LF / POSIX 相対パス / 決定的キー順。→ REQ-CORE-001/004/005
- [ ] **UI パフォーマンス規律**: ヘッダ行等に CodeMirror を都度マウントせず pool 利用。→ REQ-UI-001
- [ ] **dev 専用 mock IPC ゲート**: `import.meta.env.DEV === true` かつ Tauri ランタイム不在（`__TAURI_INTERNALS__` / `__TAURI__` なし）かつ `VITE_RADOME_MOCK` が `0`/`false`/`no`/`off`（trim + 小文字化）でないときのみ mock を使用。Tauri 実行時は常に実 invoke（flag で mock 強制不可）。本番ビルドは Tauri `invoke` のみで mock コードを含まない。→ REQ-UI-004
- [ ] **テスト・lint の弱体化禁止**: テスト削除・skip・アサーション弱体化・lint 緩和をしない。→ AC-3
- [ ] **未検証結果を主張しない**: ドキュメント・報告に未実行テストの合格を書かない。→ 本書全体
- [ ] **秘密情報の非出力**: ログ・出力・コミットに秘密情報を含めない。→ AC-12

---

## 6. Milestone 1 スコープ外

確定タスクプロンプトに基づき、以下は M1 では実施しない。

- **M2+ 機能**: OAuth2 全フロー（ループバック/Refresh 等）、完全な AWS SigV4/GCP JWT のエンジン統合、mTLS 実行、DAG チェーンのテンプレート解決統合、Cookie Jar の HTTP 統合、GraphQL/gRPC/WebSocket/SSE ライブ/MCP ランタイム、rquickjs スクリプト実行、OpenAPI エディタ/動的モックサーバー UI、追加インポータ/コード生成、実 BYOK プロバイダ・ストリーミング。
- **スタブ／補助クレートの本格拡張**: `radome-script`, `radome-mock`, `radome-compat` の新機能開発（既存 API の互換維持のみ）。
- **署名・公証・リリース・本番デプロイ・push・force push・git commit**（ユーザー回答によりコミット禁止）。
- **大規模な依存更新・置換、lint/テストの弱体化、既存テストの削除・skip**。
- **フロントエンドから外部 AI API への直接 HTTP**（常時禁止）。

---

## 7. 検証コマンドリファレンス

| 目的 | コマンド | 備考 |
| --- | --- | --- |
| Rust フォーマット | `cargo fmt --all -- --check` | workspace 全体（MSRV 1.89） |
| Rust lint | `cargo clippy --workspace --all-targets -- -D warnings` | workspace 全体 |
| Rust テスト | `cargo test --workspace` | 通常テスト（最新修正後の全体は最終回帰で再実行） |
| 100 MiB ストレス | `cargo test -p radome-protocols --test large_payload_stress -- --ignored --nocapture` | 明示実行（`#[ignore]` 維持） |
| フロントエンド検証 | `CI=true pnpm -C apps/desktop install --frozen-lockfile` → `pnpm -C apps/desktop check` | `tsc --noEmit` → `vitest run`（5 ファイル） → `vite build`。Node 22 / pnpm 9 |
| dev 向け UI プレビュー | `pnpm -C apps/desktop dev`（→ `http://localhost:1420`） | Tauri 外の DEV で mock 既定有効。無効化は `VITE_RADOME_MOCK=0`。Tauri 内では常に実 invoke |
| Tauri フォーマット | `cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check` | Tauri クレート単独（workspace 外） |
| Tauri クレート確認 | `cargo check --locked --manifest-path apps/desktop/src-tauri/Cargo.toml` | システムライブラリが必要（CI `tauri-check` で 3-OS カバー）。事前に `pnpm -C apps/desktop build` |
| Tauri 単体テスト | `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --lib` | Linux + GTK/WebKitGTK 開発依存が必要（CI の Linux `tauri-check` で実行） |
| 依存ポリシー（root） | `cargo deny check` | `deny.toml`（`wildcards = "warn"`）を使用。cargo-deny 0.22.3 で exit 0（スナップショット） |
| 依存ポリシー（Tauri） | `cargo deny --manifest-path apps/desktop/src-tauri/Cargo.toml check` | ルート CI では 2 ステップ目として実行。cargo-deny 0.22.3 で exit 0（スナップショット。`--manifest-path` は `check` より前に置く） |
| 脆弱性監査 | `cargo audit` または CI の `rustsec/audit-check` | CI ジョブで自動実行 |
| 設定構文検証 | `python3 -c "import json; json.load(open('apps/desktop/src-tauri/tauri.conf.json'))"` 等 | `ci.yml` / `deny.toml` / `capabilities/default.json` も検証 |
| CLI スモーク | `cargo run -p radome-cli -- init /tmp/radome-demo --name "Demo"` / `cargo test -p radome-cli` | 初期化確認 + `cli_smoke` 4 件 |
