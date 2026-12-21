# Parity Audit: Radome Feature Inventory

| 項目 | 内容 |
| --- | --- |
| ドキュメント名 | Radome Parity Audit（機能監査・ギャップ一覧） |
| バージョン | 1.0（2026-12-21・feature expansion 時点のスナップショット） |
| 関連ドキュメント | `docs/PRD.md`、`docs/ARCHITECTURE.md`、`docs/TEAM_SHARING.md`、`docs/LEGAL_COMPLIANCE.md`、`docs/COMMERCIAL_READINESS.md`、`README.md` |

> **本書の位置づけ**: 一般的なプロフェッショナル向け API クライアント（Insomnia／Postman 等）が備えるワークフローを参考に、Radome の機能を **Implemented / Partial / Planned / Report-only** の 4 段階で棚卸ししたものである。特定製品の代替・提携・後援を示唆するものではなく、機能比較・互換性の事実的記述に限る。ステータスは 2026-12-21 時点のコードと設計契約に基づく静的監査のスナップショットであり、テスト・ビルドの合否は検証担当の記録を正とする。
>
> **ステータス定義**:
> - **Implemented**: ソース上に実装があり、主要経路（UI または CLI／コマンド）から利用できる。
> - **Partial**: 主要部分はあるが、一部の経路・UI・オプションが未配線または制限付き。
> - **Planned**: 設計・ライブラリ・DTO はあるが、主要経路が未実装。
> - **Report-only**: 意図的に対象外・外部ステップ・未配線のため、既知の制限として記録（必要なら送信時に明示エラー）。
>
> Radome は独立したプロジェクトであり、Kong Inc.（Insomnia）、Postman, Inc.、Bruno、OpenAI、Anthropic、Google、Ollama その他いかなる第三者の関係会社・提携先・後援者でもない。第三者の名称・商標・ロゴは各権利者に帰属する（`README.md` Trademarks & Non-Affiliation、`NOTICE`、`docs/LEGAL_COMPLIANCE.md` 参照）。
>
> **スナップショット注記（M5 再検証、2026-12-21）**: F2 RequestPane、F3 ResponsePane/Env/Vault/Team UI、`radome-sandbox` の `/image`・`/image.svg`、C1 の `THIRD_PARTY_LICENSES.md`・`scripts/commercial_audit.py` に加え、M5 修正（`radome-server` の loopback 既定バインド・Host allowlist、AWS SigV4 + multipart の明示拒否、Vault/bundle ハードニング、`src/lib/theme.ts` によるダーク／ライトテーマとヘッダートグル）を最終コードで確認済み。検証 run の報告値（検証担当のログを正とする）: Rust `cargo test --locked --workspace` 259 passed / 0 failed / 1 ignored、フロントエンド `pnpm check` 15 ファイル / 184 テスト、UI レビュー 21/21 steps・36 スクリーンショット（dark + light）・console error/warning 0、`commercial_audit.py --check` 117 passed / 0 failed / 0 advisory、100 MiB stress PASS、`cargo build --locked --release --workspace` exit 0（約 35 秒、`radome` 7.4 MiB）。

---

## 1. 総括

| 領域 | ステータス | 要約 |
| --- | --- | --- |
| リクエストボディ（JSON / XML / raw text） | Implemented | デスクトップ送信で Content-Type を自動付与（ユーザー指定ヘッダ優先）、XML はプレーンエディタ＋ラベル／ヒント |
| リクエストボディ（form-urlencoded） | Implemented | 型付き `formFields` を Rust 側で `application/x-www-form-urlencoded` にエンコード |
| リクエストボディ（multipart / ファイル・画像） | Implemented | 複数テキスト＋ファイルパート、ファイルピッカー／ドラッグ＆ドロップ、base64 またはパス、MIME 推定、ファイル名サニタイズ。0 バイトファイル選択は未送信（Planned） |
| リクエストボディ（binary ファイル） | Implemented | ファイルピッカー（bytes）＋パス fallback、拡張子→MIME 推定。0 バイトファイル選択は未送信（Planned） |
| 画像アップロード（拡張子・MIME） | Implemented | 12 拡張子の共通 MIME 表（Rust/TS 一致） |
| 画像レスポンスプレビュー | Partial | 主要ラスター形式＋APNG/TIFF 許可、SVG は安全上インライン非表示、TIFF は WebView 依存 |
| 認証（Basic / Bearer / API Key / AWS SigV4） | Implemented | デスクトップ送信で適用。テンプレート解決済みの値を使用。AWS SigV4 + multipart は明示エラーで拒否 |
| 認証（OAuth2 / Digest / GCP JWT） | Report-only | OAuth2 はアクセストークン指定時のみ Bearer 適用。ブラウザ PKCE フロー、Digest、GCP JWT は送信時エラー＋UI 注記 |
| 環境・変数・テンプレート | Implemented | デスクトップ送信で `{{ env.* }}` / `{{ secret.* }}` を single-pass 解決、環境ファイル読込・保存・アクティブ環境永続化 |
| Cookie Jar | Partial | コアに RFC 6265 サブセット実装＋UI タブはあるが、デスクトップ送信への自動連携は未配線 |
| スクリプト・アサーション | Partial | QuickJS 実行・宣言的アサーション・CLI の post_script は実装。デスクトップ送信時の pre/post 自動実行は未配線（手動 Test Run） |
| Collection Runner / CLI | Partial | CLI `run`（順次実行・アサーション・QuickJS・JUnit/JSON）は実装。デスクトップの Collection Runner UI は未実装 |
| インポータ | Implemented | cURL / Insomnia / Postman v2.1 / Bruno / HAR 1.2 / OpenAPI 3 |
| エクスポータ | Report-only | Postman／Insomnia 等への書き出しは未実装（計画・report-only） |
| コード生成（スニペット） | Implemented | cURL / Rust / Go / TypeScript / Python、シークレットは既定マスク |
| GraphQL / gRPC / WebSocket / SSE / MCP | Implemented | 専用コンソール＋バックエンドコマンド |
| OpenAPI / モックサーバー | Partial | Lint・インポート・ルート生成・静的モック・遅延・キャプチャは実装。動的応答／UI の一部オプションは制限 |
| Git / チーム共有 | Implemented | Git 管理 YAML、Git Status、暗号化チーム Vault、バンドル export/import（CLI＋デスクトップ） |
| AI（BYOK） | Implemented | ポリシー強制・SecretScrubber・Dry-Run・プロバイダ送信・5 ワークフロー |
| UI/UX | Implemented | ボディタブ／ファイル UI／認証／Env・Vault・Team タブ／画像プレビュー改善／アクセシビリティ／ダーク＋ライトテーマ（OS 追従・ヘッダートグル） |
| 商用・配布（署名・公証） | Report-only | 外部ステップ（`docs/COMMERCIAL_READINESS.md`） |

---

## 2. 詳細監査表

### 2.1 HTTP リクエストボディ

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| JSON ボディ | Implemented | `bodyMode: "json"`。テキストをテンプレート解決し、ユーザーが `Content-Type` を指定していない場合のみ `application/json` を付与 | 空ボディ時はボディなし |
| XML ボディ | Implemented | `bodyMode: "xml"`。`application/xml; charset=utf-8` を自動付与（ユーザー指定優先） | XML 専用シンタックスハイライトは未導入（プレーンエディタ＋ラベル／ヒント）。XML 整形・XPath 抽出は Planned |
| raw / text ボディ | Implemented | `bodyMode: "raw"`。テンプレート解決して raw bytes 送信 | Content-Type の自動付与なし（必要ならヘッダ指定） |
| `application/x-www-form-urlencoded` | Implemented | `formFields` を Rust 側 `url::form_urlencoded::Serializer` で `a=b&c=d` にエンコードし `application/x-www-form-urlencoded` を付与。UI は form 行エディタ | 旧クライアント互換: `form_fields` なし・`body` ありの場合は body をそのまま同 CT で送信 |
| `multipart/form-data`（テキストパート） | Implemented | `multipartParts`（`kind: "text"`）を複数送信。旧 `multipartFields` は互換維持 | 旧 `@/path` テキスト記法は廃止し、明示的な File 行へ移行 |
| multipart ファイル／画像パート | Implemented | `kind: "file"`。HTML file input／ドラッグ＆ドロップから base64（任意の `data:` prefix 除去）またはファイルパス fallback。`fileName`／`contentType`／`sizeBytes` を保持 | パート名は空・CR/LF/NUL 禁止（≤256）。ファイル名は basename 化・制御文字除去・空なら `file`・255 byte 超切詰め。CT は指定検証→拡張子推定→`application/octet-stream`。0 バイトファイル選択は未送信（Planned） |
| binary ファイルボディ | Implemented | `binaryDataBase64` / `binaryFileName` / `binaryContentType`（bytes 優先）または旧 `binaryFilePath`。拡張子から MIME 推定し `Content-Type` を送信 | `binaryFilePath` は regular file 検査・16 MiB 上限を維持。bytes 合計も 16 MiB 上限。0 バイトファイル選択は未送信（Planned） |
| サイズ上限・事前検証 | Implemented | 合計 16 MiB 上限を UI 送信前と Rust 側の両方で検証（base64 長・パート数 ≤128・ヘッダ ≤256） | server ブリッジの IPC 上限は 32 MiB に拡張（16 MiB base64 対応） |
| Content-Type / Content-Length 重複防止 | Implemented | ユーザー指定 CT を優先。multipart は boundary 付き CT を reqwest が設定。body ありの場合 `Content-Length` は hop header 除去で再計算 | Raw の Content-Type は保持 |
| GET / HEAD のボディ | Implemented | GET/HEAD ではボディ系フィールドを送信しない | — |

### 2.2 画像・メディア

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| 画像アップロード MIME 判定 | Implemented | 12 拡張子（png, jpg/jpeg, gif, webp, svg, bmp, ico, avif, tiff/tif, apng）＋文書系（json, xml, txt, csv, pdf, zip, yaml/yml）、未知は `application/octet-stream`。大文字小文字無視・先頭 `.` 許容。Rust/TS 同一表 | SVG はアップロード（`image/svg+xml`）対応だが、応答のインライン表示は安全上ブロック |
| 画像レスポンスプレビュー | Partial | 安全 allowlist（svg を除くラスター画像）で `<img>` 表示。寸法・総バイト数・Content-Type を表示、`onError` フォールバック、SVG は説明メッセージ | `safe_raw_content_type` は `image/tiff`・`image/apng` を許可追加、`image/svg+xml` は `application/octet-stream` 維持（XSS 防止） |
| TIFF 表示 | Report-only | allowlist には追加済み | WebView が TIFF を描画できない場合があり、`onError` で未対応メッセージ＋Hex 誘導 |
| SVG インライン表示 | Report-only | 応答は `octet-stream` 扱い、UI は「安全上の理由でインライン表示しません（XSS 対策）」と表示 | 意図的なブロック。Hex/Body ビューで確認可能 |
| server ブリッジでの画像 URL | Implemented | ランタイムマーカー `window.__RADOME_SERVER_BRIDGE__` を検出し `/__radome_payload/<id>?raw=1` を生成 | mock IPC（Vite dev）では画像実描画はコンポーネントテスト／Docker で確認 |
| HTML セキュアプレビュー | Implemented | `<iframe sandbox="">`（`allow-scripts` / `allow-same-origin` なし） | 64 KiB 超／スピル時は対象外 |
| その他メディア（PDF/音声/動画） | Partial | `safe_raw_content_type` は pdf / audio / video を許可 | 専用ビューアは限定的（raw/Hex 中心） |

### 2.3 認証・TLS・プロキシ

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| Basic 認証 | Implemented | UI 入力 → `Authorization: Basic ...`。テンプレート解決後の値を使用 | 空ユーザー＋パスワード時はヘッダ付与なし |
| Bearer トークン | Implemented | UI 入力 → `Authorization: Bearer ...`。テンプレート解決対応 | 空トークン時はヘッダ付与なし |
| API Key（Header / Query / Cookie） | Implemented | `apiKeyIn: "header" \| "query" \| "cookie"` を正しくマップ（cookie 誤マップ修正）。未知の `apiKeyIn` は `"unsupported apiKeyIn location"` で拒否（M5） | — |
| AWS SigV4 | Partial | 署名鍵参照のテンプレート解決＋シークレット lookup。region/service/session token 対応。通常の text/form/binary は署名可 | **AWS SigV4 + multipart は未対応**（M5 で明示拒否: `"AWS SigV4 signing is not supported with multipart/form-data bodies"`。従来のサイレントな空署名を廃止） |
| OAuth2（PKCE） | Report-only | `oauth2_pkce` はアクセストークンが設定されている場合のみ Bearer として適用 | 対話的ブラウザ PKCE フロー／トークン更新は未配線。トークン未設定時は明示エラー `"oauth2_pkce requires an access token for desktop send (interactive PKCE flow is not wired yet)"`。認可 URL 生成・PKCE 生成のライブラリ関数は存在 |
| Digest 認証 | Report-only | UI に選択肢・ライブラリ（RFC 7616 SHA-256）は存在 | デスクトップ送信は明示エラー `"digest auth is not yet supported for desktop sends"`（silent no-op 廃止）。UI にも未配線注記 |
| GCP JWT 認証 | Report-only | UI に選択肢・ライブラリ（モデル）は存在 | デスクトップ送信は明示エラー `"gcp_jwt auth is not yet supported for desktop sends"`。UI にも未配線注記 |
| Hawk / OAuth 1.0a / NTLM | Planned | PRD／ライブラリ構想のみ | 現行のデスクトップ認証 DTO には含まれない |
| TLS / mTLS / カスタム CA / skip-verify | Partial | `TlsConfig`（CA・クライアント証明書・per-host skip）と UI フィールドあり | グローバル skip は禁止。per-host 明示オプトイン限定。適用範囲は既存エンジン実装に依存 |
| プロキシ | Partial | `ProxyConfig`（enabled / url / noProxy）と UI あり | `noProxy` の UI 詳細・システムプロキシ自動検出は限定的 |
| 認証情報の保護 | Implemented | `AuthConfigDto` は `Debug` redaction＋`Drop` で zeroize。エラーにシークレット値を含めない。既知シークレットと候補名が衝突してもマスクをスキップしない（M5 修正） | 既知 secret 値は履歴 `finalUrl` から `{{ secret.NAME }}` に置換 |

### 2.4 環境・変数・テンプレート

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| 環境ファイルの読込・保存 | Implemented | `environments/base.yaml` ＋ `environments/<env>.yaml`。`load_workspace_environments` / `save_workspace_environment` / `set_active_environment` | 環境名 `^[A-Za-z0-9_-]{1,32}$`、変数 ≤512 件・合計 ≤256 KiB、キー ≤128・CR/LF/NUL 禁止 |
| アクティブ環境 | Implemented | `.radome/settings.yaml` の `active_env`（既定 `dev`）へ永続化、UI セレクタと同期 | ワークスペース未オープン時は `{ activeEnv: "dev", environments: [] }` |
| `{{ env.* }}` 解決 | Implemented | デスクトップ送信の URL・ヘッダ・認証・ボディ・form/multipart text で解決 | single-pass（env 値内の `{{ secret.* }}` は再展開しない） |
| `{{ secret.* }}` 解決 | Implemented | lookup 順: ローカル Vault → アンロック済みチーム Vault → OS キーチェーン | 未解決は送信中断の明示エラー。エラーに秘密値は含めない。空文字は有効値 |
| 組み込みテンプレート関数（uuid / now / hmac 等） | Partial | コアにテンプレートエンジン（関数・single-pass）が存在 | デスクトップ送信の対応式は `env.*` / `secret.*` 中心。未対応式は明示エラー |
| リクエストチェーン（DAG） | Planned | コアに `ChainGraph`（循環検出・トポロジカル順）と UI タブ・抽出ルール型あり | `{{ chain(...) }}` の送信時自動解決は未配線 |
| Folder Override / Runtime Ephemeral / Global 層 | Planned | コアの 5 層 `EnvironmentStack` は存在 | デスクトップ送信で埋めるのは Workspace Base と Sub-Environment の 2 層。CLI は base+env |

### 2.5 Cookie・スクリプト・アサーション・ランナー

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| Cookie Jar ライブラリ | Partial | コアに RFC 6265 サブセット（domain/path/Secure/expiry、Max-Age 400 日クランプ） | デスクトップ送信への自動送信・保存の配線は未実施。UI の Cookies タブはローカル状態のみ |
| 宣言的アサーション | Implemented | ステータス・ヘッダ・JSONPath・レスポンス時間・本文含有等。CLI `run` とデスクトップ送信後に評価 | 結果表示はレスポンスペイン |
| Pre/Post スクリプト（QuickJS） | Partial | rquickjs サンドボックス（32 MiB / 256 KiB stack / 3 s timeout / ホスト OS 非公開）、`radome.*`/`pm.*`/`insomnia.*` シム、手動 Test Run、CLI の `post_script` 自動実行 | **デスクトップ送信時の pre/post 自動実行は未配線**（Scripts タブの Test Run で実行）。変異変数の送信前反映も限定的 |
| JSON Schema 検証 | Implemented | `radome-script` にスキーマ検証あり | — |
| 構造 JSON Diff | Implemented | コア／UI の Diff ビューア | — |
| Collection Runner（CLI） | Implemented | `radome run <dir> --env ...`。順次実行、アサーション、QuickJS post_script、JUnit XML／JSON 出力、失敗時終了コード | 並列実行・CSV/JSON データ駆動・HTML レポートは Planned |
| Collection Runner（UI） | Report-only | — | デスクトップ UI のコレクション一括実行画面は未実装（CLI を利用） |

### 2.6 インポート・エクスポート・コード生成

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| cURL インポート | Implemented | `radome-compat::import_curl`、値付きフラグ消費 | 非対応フラグは警告 |
| Insomnia インポート | Implemented | v4 / v5（JSON/YAML）対応 | 環境・グローバルの完全移行は限定的（リクエスト中心） |
| Postman インポート | Implemented | Collection v2.1 | 環境ファイルの完全移行は限定的 |
| Bruno インポート | Implemented | `.bru` | — |
| HAR 1.2 インポート | Implemented | `import_har` | — |
| OpenAPI 3 インポート | Implemented | OpenAPI 3.0/3.1 からリクエスト生成 | Swagger 2.0 は Planned |
| **Postman / Insomnia エクスポート** | Report-only | — | **未実装**。エクスポートはチームバンドル（`radome-team-bundle`）のみ。他製品形式への書き出しは今後の課題 |
| チームバンドル export/import | Implemented | CLI `export-bundle` / `import-bundle`、デスクトップ `export_team_bundle` / `import_team_bundle` | 詳細・制限は `docs/TEAM_SHARING.md` |
| コードスニペット生成 | Implemented | cURL / Rust(reqwest) / Go(net/http) / TypeScript(fetch) / Python(httpx)。Tools ドロワー＋CLI `snippet`。シークレットは既定マスク | Ruby / HTTPie は Planned |
| OpenAPI 書き出し・同期 | Planned | — | 仕様の逆生成は AI ワークフロー側で補助 |

### 2.7 マルチプロトコル

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| GraphQL | Implemented | 専用コンソール、Introspection（スキーマ要約）、クエリ／変数送信 | サブスクリプションのライブ購読は限定的 |
| gRPC | Implemented | 専用コンソール、`.proto` パス指定、Reflection、Unary／ストリーミングモード、メタデータ、ステータス／トレーラー表示 | 実サーバーでの全モード検証は検証担当の記録を参照 |
| WebSocket | Implemented | 接続・テキスト／バイナリ送信・メッセージ履歴 | Socket.io 固有機能は Planned |
| SSE | Implemented | 接続・イベント一覧・LLM デルタ結合 | — |
| MCP | Implemented | HTTP / SSE / stdio トランスポート、`stdio` はコマンドハッシュ承認必須、ツール一覧・呼び出し | 承認はローカルストア |
| SOAP / WSDL | Planned | — | XML 送信は可能だが WSDL 取込・XPath UI は未実装 |

### 2.8 OpenAPI・モック・Git・チーム共有

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| OpenAPI Linter | Implemented | 3.0/3.1 基本ルール（バージョン・info.title・leading slash・operationId 重複・responses 等）。Tools ドロワー＋CLI `lint` | 高度なルールセット・ドキュメントプレビューは Planned |
| ローカルモックサーバー | Partial | axum 製。OpenAPI からルート生成、静的応答、ヘッダ適用、遅延注入、受信キャプチャ、起動／停止コマンド＋CLI `mock` | Examples/Schema 由来の動的応答、UI からのエラー率／ルート詳細編集は制限（DTO に `errorRate` はある） |
| Git 連携 | Implemented | 1 リクエスト = 1 YAML、`.radome/` 決定的 YAML、アプリ内 Git Status（ブランチ・ahead/behind・変更ファイル・diff preview） | アプリ内からの commit/push UI は未実装（Git CLI 利用） |
| チーム Vault | Implemented | `.radome/secrets.vault.enc`、Argon2id(64 MiB/3/4) + XChaCha20-Poly1305、DEK/KEK、7 コマンド、Team Vault タブ。M5: `.radome` symlink／非ディレクトリ拒否、Vault 4 MiB 上限、unlock は KDF ≤ `KdfParams::PRODUCTION` を検証、set/delete はクローン保存後にコミット | passphrase リセット／rekey 専用コマンドなし、解錠状態はセッション限定、Windows ACL 制限（`docs/TEAM_SHARING.md` §6） |
| バンドル共有 | Implemented | `radome-team-bundle` v1、allowlist・パス検証・サイズ上限・all-or-nothing import、`includeVault`/`overwriteVault`。M5: `:`・Windows 予約デバイス名・大文字小文字無視の重複/prefix 衝突・`included=false` かつ content ありを拒否、ロールバックは Vault を `0600` で復元、`workspace.yaml` を書き込み前に事前パース | import は `.radome/workspace.yaml`（`ai_policy` 含む）を置き換える**明示的な信頼操作**。import 後はデスクトップが env／ツリー／ワークスペース状態を再読込。同期サーバー・リアルタイムマージなし（Git で解決） |

### 2.9 AI（BYOK）

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| AI ポリシー | Implemented | `.radome/workspace.yaml` の `ai_policy: disabled \| local_only \| cloud_allowed` を Rust コアで強制 | 既定 `disabled`。`local_only` はループバックのみ |
| SecretScrubber | Implemented | 既知シークレットの平文／URL エンコード／Base64 変種、PEM 秘密鍵、機密ヘッダ、JWT/JWE、主要トークン形式をマスク | 4 文字未満の既知シークレット・JSON エスケープキー・折り返し継続行等の残存制限（`docs/ARCHITECTURE.md` §7.1） |
| Schema-Only モード | Implemented | 型構造のみを送信 | — |
| Dry-Run プレビュー | Implemented | スクラブ済みプロンプトと redaction 回数を表示 | — |
| プロバイダ送信 | Implemented | OpenAI / Anthropic / Gemini / Ollama / OpenAI 互換。Rust コア経由・リダイレクトブロック | フロントエンドからの直接外部 AI HTTP は禁止（CSP） |
| ワークフロー | Implemented | リクエスト生成・テスト/Schema 生成・エラー診断・モック/ファジング生成・OpenAPI 逆生成の 5 種 | 出力の自動適用は限定的 |

### 2.10 UI/UX・レスポンス表示

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| リクエストビルダー | Implemented | Params / Headers / Auth / Body / Cookies / Chain / Scripts タブ。ボディ 6 モード（json/xml/raw/form/multipart/binary） | XML シンタックスハイライトなし（プレーン＋ヒント） |
| ファイル選択・D&D | Implemented | multipart の Text/File 行切替、`<input type="file">`、ドラッグ＆ドロップ、バイナリファイルピッカー | `tauri.conf.json` で `dragDropEnabled: false`（WebView2 の HTML5 D&D 有効化） |
| 認証 UI | Partial | Basic / Bearer / API Key（header/query/cookie）/ OAuth2 / AWS SigV4 入力。未配線スキームは注記表示 | Digest / GCP / OAuth2 フローは注記＋送信時エラー |
| 環境・Vault・チーム UI | Implemented | Env ドロワー（環境保存・active 切替）、Team Vault（create/unlock/lock/list/set/delete）、Team Share（export/import）。App の動的環境セレクトと `header-active-env` 表示 | import 後は env／ツリー／ワークスペース状態を再読込（`ai_policy` を含む） |
| テーマ（ダーク／ライト） | Implemented | `src/lib/theme.ts`（`preferredTheme` / `applyTheme` / `nextTheme`）。初期テーマは OS `prefers-color-scheme` に追従、`html.light` の CSS 変数パレット＋組み合わせルール＋CodeMirror ライト上書き（`index.css`）、ヘッダーの `data-testid="theme-toggle"`（☀/☾、`aria-label` Switch to light/dark theme）、`color-scheme` 追従、`theme.test.ts` 7 テスト | 選択はセッション限定（永続化なし・ブラウザ storage 不使用）。ライトの AA コントラストは UI レビューで 13/13 サンプル・最小 5.48:1 を確認（`UI_REVIEW.md`）。永続化と OS 設定のライブ変更監視は Planned |
| レスポンスビューア | Implemented | JSON/ツリー、Raw、Hex、サンドボックス HTML、Image、ウォーターフォール、ヘッダー、テスト結果、Diff。仮想化・256 KiB スピル対応 | 画像プレビューの SVG/TIFF 制限は §2.2 |
| アクセシビリティ・状態表示 | Implemented | aria ラベル、フォーカスリング、ローディング／エラー／空状態、コントラスト配慮 | 実ブラウザ UI レビュー結果は run 記録を参照 |
| 第三者商標の表示 | Implemented | Tools／AI ドロワーに短縮の非提携免責を表示（ロゴ・外部画像なし） | 正式な商標クリアランスは外部ステップ（`docs/LEGAL_COMPLIANCE.md`） |

### 2.11 商用配布・法的整備

| 機能 | ステータス | 実装・確認内容 | 既知の制限・備考 |
| --- | --- | --- | --- |
| デュアルライセンス・通知 | Implemented（ドキュメント整備） | `Apache-2.0 OR MIT`、`LICENSE-MIT` / `LICENSE-APACHE`、`NOTICE`、`THIRD_PARTY_LICENSES.md`、`docs/LEGAL_COMPLIANCE.md` | 正式な法務レビュー・商標調査は外部ステップ |
| 依存ライセンス／供給網監査 | Implemented（手順・スクリプト整備） | `deny.toml`、`scripts/commercial_audit.py --check`、cargo-deny（root + Tauri）、lockfile 固定、`docs/DEPENDENCY_POLICY.md` | `pnpm audit` のネットワーク実行・継続監視は運用項目 |
| コード署名・公証 | Report-only | — | Windows Authenticode、macOS Developer ID 署名＋公証/stapling、Linux パッケージ署名、署名付き updater 鍵、SBOM、リリース CI は外部／別途対応（`docs/COMMERCIAL_READINESS.md`） |
| プライバシー・セキュリティ文書 | Implemented（ドキュメント整備） | `PRIVACY.md`、`SECURITY.md`、ゼロテレメトリ・ローカルファースト | 脆弱性報告窓口の運用開始はリポジトリ公開後の運用項目 |

---

## 3. 未実装・Report-only 項目の優先度メモ

| 項目 | 分類 | 理由・扱い |
| --- | --- | --- |
| Postman / Insomnia 形式へのエクスポート | Report-only（将来拡張） | インポート互換は実装済み。エクスポートはチームバンドルで代替可能 |
| デスクトップ Collection Runner UI | Report-only | CLI `radome run` で CI 実行可能。UI は今後の拡張 |
| OAuth2 ブラウザ PKCE フロー／トークン更新 | Report-only | アクセストークン指定の Bearer は利用可能。フロー配線は別タスク |
| Digest / GCP JWT のデスクトップ送信 | Report-only | ライブラリは存在。送信時は明示エラーとし silent no-op を回避 |
| Cookie Jar の送信自動連携 | Report-only | コア実装済み。UI タブはローカル状態のみ |
| デスクトップ送信時の pre/post スクリプト自動実行 | Report-only | Test Run と CLI `post_script` で実行可能 |
| SVG のインライン応答プレビュー | Report-only（意図的） | WebView 内 XSS 防止のため `application/octet-stream` 維持＋説明表示 |
| TIFF の WebView プレビュー | Report-only（環境依存） | allowlist 追加済みだが WebView 非対応時はエラー＋Hex 誘導 |
| multipart／binary の 0 バイトファイル選択 | Planned | 0 バイトファイルは現状送信されない。1 バイト以上のファイルで利用 |
| テーマ選択の永続化・OS 設定のライブ変更監視 | Planned | 現行は OS 設定で初期化＋セッショントグル（`theme-toggle`）のみ。永続化はブラウザ storage 不使用方針により未実装 |
| コード署名・公証・正式な法務／商標確認 | Report-only（外部ステップ） | `docs/COMMERCIAL_READINESS.md`・`docs/LEGAL_COMPLIANCE.md` に明記 |

---

## 4. 関連ドキュメント

- `README.md` — 機能概要、検証・商用監査コマンド
- `docs/TEAM_SHARING.md` — チーム共有・Vault・バンドル手順
- `docs/ARCHITECTURE.md` — 実装詳細（IPC・ボディ・環境・Vault・セキュリティ）
- `docs/PRD.md` — 製品要件と現行ステータス
- `docs/LEGAL_COMPLIANCE.md` / `docs/COMMERCIAL_READINESS.md` / `docs/DEPENDENCY_POLICY.md`
- `NOTICE` / `THIRD_PARTY_LICENSES.md` / `SECURITY.md` / `PRIVACY.md`
