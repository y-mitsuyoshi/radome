# Product Requirements Document (PRD): Radome

| 項目 | 内容 |
| --- | --- |
| ドキュメント名 | Radome Product Requirements Document (PRD) |
| 対象リポジトリ | `radome`（App Identifier: `dev.radome.app`） |
| バージョン | 1.1（Milestone 1〜6 + feature expansion スナップショット反映） |
| 最終更新 | 2026-12-21 |
| 関連ドキュメント | `docs/REQUIREMENTS.md`（要件 ID・受け入れ基準・M1 トレーサビリティ）、`docs/ARCHITECTURE.md`（技術設計）、`docs/TEAM_SHARING.md`（チーム共有・Vault・バンドル）、`docs/PARITY_AUDIT.md`（機能監査）、`docs/LEGAL_COMPLIANCE.md`・`docs/COMMERCIAL_READINESS.md`・`docs/DEPENDENCY_POLICY.md`（法務・商用・依存）、`SECURITY.md`・`PRIVACY.md`、`.agent/rules/guardrails.md`（不変条件）、`docs/ANTIGRAVITY_PROMPT.md`（実装エージェント向け初期プロンプト）、`README.md` |

> **本書の位置づけ**: 本書は Radome の**全製品ビジョンと機能要件**を定義する。実装は Milestone 1〜6 の段階的ロードマップで進み、現在のリポジトリは **Milestone 1〜6 の実装に加え、2026-12-21 の feature expansion（ボディ型・画像・環境／テンプレート解決・チーム Vault／バンドル共有・商用／法務整備）を反映したスナップショット**にある。実際に実装済みの範囲は「5. 実装ステータス」に明記し、未実装・report-only の要件を実装済みとみなさない。要件 ID・優先度・受け入れ基準（AC）は `docs/REQUIREMENTS.md` を正とする。
>
> **第三者商標・非提携の免責**: Radome は独立したプロジェクトであり、Kong Inc.（Insomnia）、Postman, Inc.、Bruno、OpenAI、Anthropic、Google、Ollama その他いかなる第三者の関係会社・提携先・後援者でもない。第三者の名称・商標・ロゴは各権利者に帰属し、本書での名指しは事実的な識別および互換性・相互運用性の説明のみを目的とする。本書は法的助言ではなく、正式な商標調査・法務確認は外部ステップである（`docs/LEGAL_COMPLIANCE.md` 参照）。

---

## 1. プロダクトビジョンと設計原則

**Radome**（リポジトリ名: `radome` / App ID: `dev.radome.app`）は、マルチプロトコル検証、環境変数・リクエストチェーン、認証自動化、OpenAPI 設計・モック、スクリプトテスト、CLI 実行など、プロフェッショナル向け API クライアントの主要ワークフローを備えることを目指す、Rust + Tauri v2 ベースのクロスプラットフォーム（Windows / macOS / Linux）デスクトップ API クライアントである（特定製品の代替・提携・後援を示すものではない）。ネイティブ WebView と Rust コアのストリーミング設計により、巨大レスポンスでの UI フリーズ抑制、ローカルファースト、最小権限を志向する。さらに、開発者のプライバシーと機密情報を保護するローカル・クラウド両対応の **BYOK（Bring Your Own Key）AI 支援機能** を標準統合する。

1. **完全ローカルファースト・ゼロテレメトリ**: アカウント登録不要でオフライン完結。開発元サーバーへの利用統計送信・勝手な外部通信を行わない。
2. **ネイティブ級の省資源・高スループット**: 巨大ペイロードや数千件のコレクションでも UI スレッドをブロックしないストリーミング設計を採る。
3. **多層防御（Defense-in-Depth）セキュリティ**: API クライアントを「機密情報・本番認証情報を扱う金庫」と定義し、OS キーチェーン連携、共有用エンベロープ暗号化、サンドボックス実行、AI 送信前自動マスキングを徹底する。
4. **3大デスクトップ OS での同等体験**: Windows・macOS・Linux それぞれの OS ネイティブ証明書ストア、キーチェーン、ウィンドウ統合、パッケージングに対応する。
5. **BYOK・プライバシー最優先の AI**: AI 利用はワークスペース単位のポリシーで制御し、外部送信前に必ずシークレット除去を通す。AI 機能を使わなくても全コア機能が完結する。

### 1.1 スコープと基本哲学

| 哲学 | 内容 | 設計への反映 |
| --- | --- | --- |
| Local-first / Zero telemetry | ワークスペースは Git 管理のプレーンファイル、履歴・検索はローカル SQLite。テレメトリ送信なし | `.radome/` + `environments/` + `collections/` の YAML、OS ローカルデータディレクトリ、外部通信はユーザーが実行したリクエストと明示承認した AI 送信のみ |
| Vault-grade security | 本番トークン・Cookie・秘密鍵を平文で保存・ログ出力しない | OS キーチェーン、Linux フォールバック金庫、チーム共有 Vault（XChaCha20-Poly1305）、`zeroize::Zeroizing`、リダイレクト時の認証ヘッダ除去、SecretScrubber |
| Native performance | Electron を使わず Tauri v2 + Rust コアで実現 | 256 KiB 超のレスポンスを一時ファイルへ退避し、行オフセットインデックスで可視範囲のみ転送 |
| 3-OS parity | Windows / macOS / Linux で同等機能・同等セキュリティ | OS ネイティブ証明書ストア・キーチェーン・パッケージングを抽象化 |
| Defense-in-Depth | 単一の防御に依存しない | CSP + Capability ACL + sandbox iframe + QuickJS sandbox + Rust 側ポリシー強制 + 型レベル強制（`ScrubbedPromptRequest`） |

### 1.2 非目標（Non-Goals）

- クラウド同期サービス・アカウント管理・利用統計の収集。
- 他社クラウドへユーザーの認証情報やリクエスト内容を無断送信すること。
- プラグインに OS シェルや無制限ファイルシステム権限を与えること。
- フロントエンド（WebView）から外部 AI API へ直接 HTTP 通信すること（禁止事項）。

---

## 2. ターゲットユーザーと主要シナリオ

### 2.1 ターゲットユーザー

- **バックエンド／API 開発者**: REST / GraphQL / gRPC / WebSocket / SSE / SOAP を日常的に検証し、環境切替と認証設定を頻繁に行う。
- **フロントエンド／モバイル開発者**: OpenAPI 定義からリクエストを生成し、モックレスポンスで画面開発を進める。
- **QA／SDET**: 宣言的アサーションと Collection Runner / CLI で CI に API 回帰テストを組み込む。
- **SRE／セキュリティ担当**: 本番資格情報を安全に扱い、TLS/mTLS/プロキシ設定と監査可能なローカル保存を求める。
- **チームリード**: Git でワークスペースをレビューし、共有シークレットを暗号化 Vault で管理する。

### 2.2 主要シナリオ

1. **新規 API の探索**: 認証付きリクエストを送信し、巨大 JSON レスポンスを仮想スクロールで閲覧、ウォーターフォールで遅延を診断する。
2. **環境切替**: `local` / `dev` / `stg` / `prod` の変数を切替え、`{{ env.API_URL }}` と `{{ secret.API_KEY }}` を解決して送信する。
3. **認証フロー**: OAuth 2.0 Authorization Code + PKCE をループバックまたは `radome://oauth/callback` で完了し、トークン期限を監視して自動更新する。
4. **チェーン実行**: ログイン応答のトークンを JSONPath で抽出し、後続リクエストへ引き継ぐ（DAG・循環検出）。
5. **テスト自動化**: レスポンスに対して宣言的アサーションを定義し、CLI で JUnit XML を出力する。
6. **AI 支援**: ワークスペースポリシー `local_only` の下でローカル Ollama にのみ送信し、`cloud_allowed` の場合も SecretScrubber と Schema-Only モードで機密を除去してから外部 API を利用する。
7. **チーム共有**: `.radome/secrets.vault.enc` と Git 管理 YAML でワークスペースを共有し、1 リクエスト = 1 ファイルの差分レビューを行う。

---

## 3. 非機能要件・目標 SLO

一般的な開発用 PC（SSD 搭載）における**設計目標値**を以下の通り定める。これらは測定済みの実績値ではなく、実装が満たすべき目標である。実測結果は検証担当がコマンド出力とともに別途記録する。

| 指標 | 設計目標値（目安） | 実現アプローチ |
| --- | --- | --- |
| コールドスタート時間 | 500ms 未満（操作可能状態まで） | Rust バイナリ起動 ＋ ワークスペース YAML の遅延読み込み ＋ SQLite インデックス即時参照 |
| アイドル時メモリ使用量 | 80MB〜130MB 前後（WebView 込み） | Electron 非採用（Tauri v2）、CodeMirror 6 のインスタンスプール化、不要バッファの即時解放 |
| 巨大レスポンス耐性 | 100MB 超の JSON/ログでも UI フリーズなし（16ms フレーム維持） | 256KiB 超のボディは Rust 側で一時ファイルへストリーミング退避し、表示行範囲のみバイナリ転送（JSON 二重エンコード禁止） |
| 大量コレクション検索 | 10,000 リクエスト規模で検索応答 30ms 未満 | SQLite FTS5（trigram トークナイザ）によるインクリメンタル検索 |
| スクリプト暴走耐性 | 無限ループ・メモリ膨張時も 3 秒以内に安全中断 | QuickJS ランタイムへのメモリ上限（デフォルト 32MB）および CPU 実行タイムアウト（デフォルト 3,000ms）強制 |

### 3.1 セキュリティ要件

- **SEC-1**: 鍵・シークレット・トークン・AI API キーはメモリ上で `zeroize::Zeroizing` に包み、drop 時にゼロクリアする。
- **SEC-2**: 平文シークレットを Git 管理ファイル（`.radome/`・`environments/`・`collections/`）に保存しない。環境ファイルは `$secret:key` 参照またはテンプレート参照のみ許可する。
- **SEC-3**: シークレット・OAuth トークン・Cookie・AI キーをログ、クラッシュダンプ、フロントエンドの `localStorage` / `IndexedDB` に書き込まない。
- **SEC-4**: クロスオリジン HTTP リダイレクト（scheme / host / effective port の変化）では `Authorization`・`Proxy-Authorization`・`Cookie` を必ず除去する。最大リダイレクト回数を制限する（デフォルト 10）。
- **SEC-5**: TLS 検証スキップはグローバル禁止。ホスト／環境単位の明示的オプトイン（`danger_skip_verify_for_host` 等）に限り、UI に永続的な警告バッジを表示する。
- **SEC-6**: Tauri 設定は `withGlobalTauri: false`、厳格 CSP、`freezePrototype: true`、`dangerousDisableAssetCspModification: false` を維持する。Capability は最小権限（shell 実行・広範 fs 権限なし）。
- **SEC-7**: HTML レスポンスプレビューは `allow-scripts` / `allow-same-origin` を含まない `<iframe sandbox="">` で描画する。
- **SEC-8**: BYOK AI への外部送信プロンプトは Rust コアの `SecretScrubber` を通過した `ScrubbedPromptRequest` のみ許可する。フロントエンドからの外部 AI HTTP を禁止し、CSP `connect-src` でブロックする。
- **SEC-9**: MCP `stdio` サーバーはコマンドハッシュに紐づく明示的ユーザー承認なしに自動起動しない。
- **SEC-10**: 実行時／ユーザー入力に対する `.unwrap()` / `.expect()` を本番クレートで禁止し、`thiserror` による型付きエラーで処理する（`Cargo.toml` の workspace lints で `deny`、テストは `clippy.toml` で許可）。

### 3.2 プライバシー要件

- アカウント不要、利用統計・クラッシュレポートの自動送信なし。
- BYOK AI は `.radome/workspace.yaml` の `ai_policy: disabled | local_only | cloud_allowed` に従う。`local_only` はループバックエンドポイント（例: `http://127.0.0.1:11434` の Ollama）のみ許可し、外部クラウドは Rust コアでハードブロックする。
- 多段 `SecretScrubber` を外部送信前に実行する（既知シークレットの平文／URL エンコード／Base64 変種、機密ヘッダ、PEM 秘密鍵、JWT、主要クラウド API キーパターン、高エントロピー文字列）。
- Schema-Only モード（値ではなく推論された型構造のみ送信）を提供し、クラウド AI の推奨既定とする。
- 外部クラウド送信前の Dry-Run プロンプトプレビュー（マスク済みペイロード差分の確認と承認）を提供する。

### 3.3 信頼性・データ整合性要件

- Git 管理 YAML は常に UTF-8・LF（`\n`）・POSIX 相対パス（`/`）・決定的キー順で書き出す。動的状態（最終実行結果など）を Git ファイルへ混入させない（`.gitattributes` でも `* text=auto eol=lf` を強制）。
- ローカル SQLite は WAL モード・`synchronous = NORMAL`・`foreign_keys = ON` で運用し、FTS5 と実行履歴を保持する。
- 大容量レスポンスは 256 KiB 超でアプリ専用一時ディレクトリへ退避し、ファイルパーミッション `0600`（Unix）を設定する。一時ファイルのパスは workspace 外に置く。
- Vault はバージョン付き JSON 形式で、DEK ラップと各エントリに AAD をバインドし、改ざん・キー差し替えを検知する。
- エラーは型付きで返し、Tauri コマンド境界でユーザー向けメッセージへ変換する（機密情報を含めない）。

### 3.4 アクセシビリティ要件

- 主要操作はキーボードのみで到達可能（コマンドパレット `Cmd/Ctrl+K`、フォーム送信 `Enter` 等）。
- フォームコントロールには適切なラベル（`aria-label`、`<label>`）を付与し、フォーカスリングを維持する。
- 色だけに依存せずステータスを表示する（例: テキスト付きの `Spilled (Range IPC)` バッジ）。
- ダーク／ライトの 2 テーマを提供する。初期テーマは OS の `prefers-color-scheme` に追従し、ヘッダーのトグルボタン（`data-testid="theme-toggle"`）でセッション中に切替できる（テーマ選択は永続化しない）。ライトテーマは AA コントラストを満たし、ネイティブコントロールも `color-scheme` で追従する。OS のスケーリング（High-DPI）に追従する。

### 3.5 クロスプラットフォーム要件

- Windows 10/11（x64 / ARM64）、macOS 13+（Universal）、Linux（x64 / ARM64、X11 ・Wayland）でビルド・動作すること。
- OS ネイティブの証明書ストア・キーチェーン・ウィンドウ統合・パッケージングを利用すること。
- パス区切り・改行コード・大文字小文字を意識したファイル名衝突（APFS 等）を回避すること。

---

## 4. 機能要件一覧（業界標準ワークフロー対応・互換性と拡張）

各要件の ID・優先度・マイルストーン・受け入れ基準は `docs/REQUIREMENTS.md` に定義する。本章は製品要件としての仕様を記述する。他製品名（Insomnia、Postman、Bruno 等）への言及は、インポート形式やワークフローの事実的な互換性・相互運用性の説明に限定し、提携・後援・代替であることを示すものではない（非提携免責は本書冒頭および `README.md` Trademarks & Non-Affiliation、`docs/LEGAL_COMPLIANCE.md` を参照）。機能ごとの実装済み／一部／計画／report-only の監査は `docs/PARITY_AUDIT.md` を正とする。

### A. マルチプロトコル通信エンジン（FR-PROTO）

- **HTTP/REST**: HTTP/1.1、HTTP/2、HTTP/3（QUIC オプトイン）対応。標準メソッド＋カスタムメソッド、Query/Path パラメータ双方向同期、`application/json`、`application/xml`、`multipart/form-data`（大容量ファイルストリーミング送信対応）、`application/x-www-form-urlencoded`、バイナリ送信、圧縮（gzip / brotli / zstd）自動展開。
- **GraphQL**: Introspection によるスキーマ自動・手動取得、SDL ビューア、CodeMirror 6 上でのクエリ・変数オートコンプリートと型エラー検証、GraphQL Subscriptions（WebSocket / SSE 経由）。
- **gRPC**: 外部 `protoc` インストール不要の純 Rust 製 `.proto` パーサ内蔵＋gRPC Server Reflection（v1 / v1alpha）対応。Unary / Server Streaming / Client Streaming / Bidirectional Streaming の全 4 モード、メタデータ編集、ステータスコード・トレーラー検査。
- **WebSocket & Socket.io**: 接続維持中の双方向メッセージ送信、JSON/バイナリ（Hex）フレーム表示、メッセージテンプレート保存、Ping/Pong・切断理由ログ、タイムライン検索。
- **SSE（Server-Sent Events）**: イベントストリームのリアルタイムテーブル表示（id, event, data, 到着時刻）、LLM ストリーミング API 等のチャンク結合プレビュー機能。
- **SOAP / XML**: WSDL インポート補助、XML 整形、XPath クエリ抽出。
- **MCP（Model Context Protocol）クライアント**: Streamable HTTP / SSE および `stdio` トランスポートに対応。MCP サーバーが公開する Tools / Resources / Prompts の一覧取得、スキーマ確認、対話的な Tool 実行デバッグ（`stdio` はコマンドハッシュに紐づく明示的ユーザー承認を必須化）。

### B. ワークスペース・環境変数・テンプレート・チェーン（FR-ENV）

- **階層管理**: Workspace → Collection → Folder（多段ネスト） → Request。ドラッグ＆ドロップ並び替え、複製、タグ付け、コマンドパレット（Cmd/Ctrl + K）による高速ジャンプ。
- **多層環境変数**: Global → Workspace Base → Sub-Environment（local / dev / stg / prod 等） → Folder Override → Runtime Ephemeral の優先順位で解決。変数ホバー時に「どの階層で定義された現在値か」を即座にプレビュー表示（シークレットはマスク表示＋クリック時のみ一時表示）。
- **動的テンプレートタグ**: `{{ env.API_URL }}`、`{{ secret.API_KEY }}` に加え、組み込み関数（`uuidv4()`, `uuidv7()`, `now('iso8601')`, `timestamp()`, `random_int()`, `base64_encode()`, `hmac_sha256()`, `faker.email()` 等）を展開。
- **リクエストチェーン（Request Chaining）**: 先行リクエストのレスポンスヘッダ・Cookie・ボディ（JSONPath / XPath / 正規表現）を参照するタグ（例：`{{ chain('auth_login', '$.access_token', policy='when_expired', ttl=3600) }}`）。依存グラフ（DAG）を構築し、循環参照を事前検知してエラー表示する。
- **Cookie Jar**: RFC 6265 準拠のドメイン・パススコープ付き Cookie 自動管理、手動編集・クリア、リクエスト単位での Cookie 自動送信オフ設定。

### C. 認証・証明書・プロキシ（FR-AUTH）

- **認証ヘルパー**: Bearer Token、Basic、Digest、API Key（Header / Query / Cookie）、OAuth 1.0a、Hawk、NTLM（オプション）。
- **OAuth 2.0 完全対応**: Authorization Code（PKCE 対応）、Client Credentials、Device Authorization、Implicit、Password。エフェメラルなローカルループバックサーバー（127.0.0.1 ランダムポート）またはカスタム URI スキーム（`radome://oauth/callback`）による認可コード自動捕捉、有効期限監視と Refresh Token による自動更新。
- **クラウド署名認証**: AWS Signature v4（Service / Region / Session Token 対応）、Google Cloud Service Account（JSON キーからの JWT/OIDC トークン生成）。
- **mTLS・証明書管理**: ホストまたは環境単位でのクライアント証明書（PEM / PKCS#12）設定、カスタムルート CA 証明書登録。OS ネイティブの信頼済み証明書ストアを標準参照し、社内プロキシ環境でも追加設定なしで動作する設計とする。TLS 検証スキップはグローバル設定を禁止し、ホスト・環境単位の明示的オプトイン（警告バッジ常時表示）に限定する。
- **プロキシ**: OS システムプロキシ自動検出、HTTP / HTTPS / SOCKS5 個別プロキシ設定、`NO_PROXY` パターン解決。

### D. レスポンス解析・診断（FR-RESP）

- **ネットワーク・ウォーターフォール**: DNS 解決、TCP 接続、TLS ハンドシェイク（TLS バージョン・暗号スイート・サーバー証明書チェーン詳細）、リクエスト送信、TTFB、ダウンロード時間、圧縮前後サイズをミリ秒単位で可視化。
- **マルチビューア**:
  - JSON / XML / YAML / HTML / CSS / JS（仮想スクロール＋折りたたみ＋検索）
  - JSONPath（RFC 9535）および XPath によるリアルタイム抽出フィルタ
  - HTML セキュアプレビュー（スクリプト・外部通信を遮断したサンドボックス iframe）
  - 画像（PNG/JPEG/WebP/SVG）・PDF・音声・バイナリ Hex ダンプビューア
- **履歴と構造 Diff**: 過去実行履歴（SQLite＋一時ブロブ管理）とのステータス・ヘッダ・正規化 JSON ボディのサイドバイサイド差分比較。

### E. API 設計・OpenAPI・ローカルモックサーバー（FR-DESIGN）

- **OpenAPI 3.0 / 3.1 エディタ＆リンター**: リアルタイム構文検証・Lint ルール実行、ドキュメントプレビュー、OpenAPI 定義からのリクエストコレクション自動生成・差分同期。
- **内蔵ローカルモックサーバー**: Rust（axum）製の軽量モックサーバーをワンクリック起動。保存済みレスポンス例（Examples）や OpenAPI スキーマから動的レスポンスを返却し、遅延（Latency）注入、エラーステータス強制、受信リクエストのリアルタイムインスペクションを提供する。

### F. スクリプト・テスト・ランナー・CLI（FR-TEST）

- **宣言的アサーション**: スクリプトを書かずに UI テーブルで「ステータスコード一致」「レスポンス時間上限」「ヘッダ存在」「JSONPath 値比較」「JSON Schema 検証」を定義し、Rust ネイティブで高速判定。
- **Pre/Post スクリプト**: QuickJS サンドボックス上で動作する JavaScript/TypeScript 実行環境。ネイティブ `radome.*` API に加え、`insomnia.*` / `pm.*` 互換シム層を提供。メモリ上限（デフォルト 32MB）・CPU タイムアウト（デフォルト 3,000ms）を強制し、ホストのファイルシステム・シェル・環境変数・生ソケットを公開しない。
- **Collection Runner & CLI（`radome`）**: フォルダ・コレクション単位の連続・並列実行、CSV/JSON データ駆動テスト、JUnit XML / JSON / HTML レポート出力。単一バイナリとして CI/CD でヘッドレス実行可能。

### G. インポート・エクスポート・コード生成・Git 連携（FR-COMPAT）

- **インポート**: Insomnia（v4 / v5 JSON・YAML）、Postman（Collection v2.1 + Environment）、Bruno（`.bru`）、OpenAPI 3.0/3.1、Swagger 2.0、HAR 1.2、cURL コマンド。
- **コードスニペット生成**: cURL、Rust（reqwest）、Go（net/http）、TypeScript（fetch）、Python（httpx / requests）、Ruby（net/http）、HTTPie（デフォルトでシークレットをマスクし、実値を出力する明示オプションを提供）。
- **Git ネイティブ協調**: 1 リクエスト＝1 YAML ファイル構造により標準 Git クライアントでクリーンな PR レビューが可能。アプリ内にもブランチ表示、変更ファイル一覧、簡易 Diff 確認 UI を内蔵。

### H. BYOK AI アシスタント＆プライバシー保護（FR-AI）

- **対応プロバイダ（BYOK & ローカル LLM 両対応）**:
  - クラウド API: OpenAI、Anthropic（Claude）、Google Gemini、OpenRouter、Azure OpenAI、任意の OpenAI 互換エンドポイント
  - ローカル推論基盤: Ollama（デフォルト `http://127.0.0.1:11434`、API キー不要）、LM Studio、vLLM
- **主要 AI ワークフロー**:
  1. ドキュメント・コードからのリクエスト生成
  2. レスポンスからのテスト＆JSON Schema 自動生成
  3. 通信エラー・認証デバッグ診断（401/403/422/500、OAuth トークン交換失敗、TLS エラー、gRPC 失敗。マスク済みコンテキスト＋タイムラインを利用）
  4. モックデータ＆セキュリティファジング生成
  5. OpenAPI 仕様の逆生成・更新
- **AI セキュリティ・プライバシー制御（必須要件）**:
  - **ワークスペース AI ポリシー**: `.radome/workspace.yaml` で `ai_policy: disabled | local_only | cloud_allowed` を指定可能（既定 `disabled`）。`local_only` 指定時はループバックアドレス上の Ollama 等へのみ送信を許可し、外部クラウド API への送信を Rust コア層でハードブロックする。設定はワークスペースと一緒に Git 管理可能。
  - **多段シークレットスクラバー（`SecretScrubber`）**: 外部送信前に ①既知シークレット実値（平文・URL エンコード・Base64 変種）の完全一致置換、②機密ヘッダ自動マスク（`Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key` 等）、③JWT（`eyJ...`）・PEM 秘密鍵・主要クラウド API キー形式（`sk-`, `AKIA`, `ghp_` 等）・高エントロピー文字列の検出マスクを実行。
  - **Schema-Only モード**: 実データ値を一切送らず、キー名と推論された型構造のみを AI へ渡すモード（クラウド AI の推奨既定）。
  - **送信前プロンプトプレビュー（Dry-Run 確認）**: 外部クラウドへ送信される直前のマスク済みペイロードを差分確認してから承認できるオプション。
  - **型レベル強制**: `AiProvider::stream_completion` は `SecretScrubber` 通過後のみ生成可能な `ScrubbedPromptRequest` を受け取る。フロントエンド WebView からの直接外部 AI HTTP は禁止し、CSP `connect-src` で制限する。

---

## 5. 実装ステータス（Milestone 1〜6 + feature expansion スナップショット）

本章は**あるべき論ではなく、実際のリポジトリの状態**を示す。§5.1〜§5.3 は Milestone 1 時点の記録（履歴）であり、その後の Milestone 2〜6 実装と 2026-12-21 の feature expansion による更新は §5.4 に要約する。M1 の追加変更（ハードニング、テスト追加、dev 専用 mock IPC、Tauri アイコン、CI 拡張）は実装済みであり、2026-12-20〜21 時点のローカル検証スナップショット（点時刻）を §5.2 に示す。最終回帰・独立 Victory/Success 監査は後続フェーズであり、最終合否は検証担当・監査担当の記録を正とする。

### 5.1 Milestone 1 で実装済み／実装対象の範囲

| 領域 | リポジトリの実装状況（M1） |
| --- | --- |
| `radome-crypto` | `SecretBytes`/`SecretString`（`zeroize::Zeroizing`）、`SecretBackend`、`OsKeyringBackend`（service `dev.radome.app`）、`EncryptedVault`（Argon2id `KdfParams::PRODUCTION` = 64MiB/3/4、XChaCha20-Poly1305、192-bit ランダム nonce、キー名 AAD、DEK wrap AAD `radome:vault:v1:dek`、バージョン付き JSON、LF、Unix `0600`）、`FileVaultBackend`、単体テスト 14 件。M1 ハードニング実装済み: 原子的保存（同一ディレクトリ一時ファイル `0600` + rename）、`KdfParams` 境界検証（`memory_kib` 8〜262,144（256 MiB）、`iterations` 1〜16、`parallelism` 1〜8）を `create` と `from_json` の双方で実施、`get` の UTF-8 変換は未ゼロ化の一時コピーを回避 |
| `radome-core` | `WorkspaceConfig`/`WorkspaceAiPolicy`、`RequestSpec`/`HttpSpec`/`EnvironmentFile`、`EnvironmentStack`（5 層優先順位・`{{ env.KEY }}` 展開）、`normalize_posix_rel_path`、LF 強制 YAML 入出力、`init_workspace_dir`、`LocalIndexDb`（WAL + FTS5 + `execution_history`。`rusqlite 0.41.1` / `libsqlite3-sys 0.39.1`、同梱 SQLite >= 3.54）、`CookieJar`（domain/path/Secure/expiry の RFC 6265 サブセット。`time::OffsetDateTime` 使用。`Max-Age` は正値を 400 日にクランプし `checked_add`、`<= 0` は削除）、`ChainGraph`（DAG トポロジカル順序・循環検出）、`extract_json_path`、単体テスト 21 件。短クエリ判定は `chars().count() < 3`（日本語 2 文字も対象）で `LIKE ... ESCAPE '\'`、`recent_execution_ids` は `execution_id DESC` タイブレーク |
| `radome-protocols` | `HttpEngine`（reqwest + rustls native roots、HTTP/1.1・HTTP/2、gzip/brotli/zstd、接続タイムアウト 10 秒）、手動リダイレクトループ（同一オリジン判定、クロスオリジンで `Authorization`/`Proxy-Authorization`/`Cookie`/`Host`/`X-Api-Key`/`Content-Length` の 6 ヘッダ除去、301/302/303 の GET 化＋`Content-Length`/`Content-Type` 除去、307/308 はメソッド・ボディ維持、`http`/`https` 以外を `UnsupportedScheme` で拒否）、256 KiB 超の一時ファイル退避（`create_new`、Unix ファイル `0600`、プライベートな dir `0700`・symlink/非ディレクトリ拒否、エラー時は部分スピル削除）と改行オフセットインデックス、`TimingBreakdown`、`HttpExecutionResult::read_line_range`（`MAX_LINES_PER_READ = 2000` 行・`MAX_RANGE_BYTES = 4 MiB` バイトにクランプ、破損オフセットは `InvalidPayloadState`）、`PayloadStorage::{Inline, SpilledFile}`、`multi` モジュール（GraphQL ペイロード生成、SSE パーサ、gRPC メソッドパス検証、MCP stdio 信頼ハッシュ/ストア、JSON-RPC エンベロープ）、単体テスト 22 件 + `--ignored` の 100 MiB ストレステスト 1 件 |
| `radome-ai` | `WorkspaceAiPolicy` 強制（Disabled 拒否、LocalOnly の非ループバック拒否。ループバックは `localhost` / IPv4・IPv6 の `is_loopback()`）、`SecretScrubber`（①既知シークレットの平文・標準/URL-safe Base64（パディングあり/なし双方）・percent-encoded 変種、②ラベルに `PRIVATE KEY` を含む PEM（PGP `PRIVATE KEY BLOCK` 含む・切り詰めは末尾まで秘匿・公開鍵保持）、③境界ベースの機密ヘッダ（curl `-H`・YAML flow・コロン前空白・箇条書き・JSON 文字列値・Cookie 配列）、④JWT/JWE・`sk-`/`ghp_`/`github_pat_`/`xoxb-`/`AIza...`/`AKIA` ヒューリスティック（境界考慮））、`to_schema_only_json`、`ScrubbedPromptRequest`（`Serialize`/`Deserialize` 非実装 + `compile_fail` doctest、`to_provider_body`）、`build_workflow_prompt`（5 ワークフロー）、単体テスト 20 件 + doctest 1 件。残存制限は `docs/ARCHITECTURE.md` §7.1 に明記 |
| `radome-auth` | Bearer / Basic ヘッダ値生成（Basic は中間文字列も `Zeroizing`）、PKCE S256 生成・チャレンジ計算、OAuth 2.0 Authorization Code 認可 URL 生成、AWS SigV4 署名（`time::OffsetDateTime`）、`HostTlsConfig` モデル（ホスト単位 TLS 設定・`danger_skip_verify_for_host`）、単体テスト 6 件。`HttpEngine`/UI への配線は M2 以降 |
| `radome-script` | 宣言的アサーション評価（`StatusEq`, `DurationLtMs`, `HeaderExists`, `HeaderEq`, `BodyContains`, `JsonPathEq`, `JsonPathNotEmpty`）、JSON 構造 Diff、QuickJS サンドボックス制限定数（32 MiB / 3,000 ms）、単体テスト 2 件。rquickjs 実行や `radome.*`/`insomnia.*`/`pm.*` シムは M4 |
| `radome-mock` | OpenAPI 3.0/3.1 基本リンター（バージョン・`info.title`・leading slash・`operationId` 重複・`responses` 警告）、axum モックサーバー（静的ルート応答・`MockRoute.headers` 適用（不正ヘッダはスキップ）・遅延注入・受信リクエストキャプチャ）、単体テスト 3 件。Examples/Schema 由来の動的応答・強制エラー UI は M5 |
| `radome-compat` | cURL / Insomnia v4 / Postman v2.1 / OpenAPI 3 インポータ（cURL は値付きフラグの引数を消費）、コードスニペット生成（cURL, Rust reqwest, Go net/http, TypeScript fetch, Python httpx）と機密ヘッダのデフォルトマスク、cURL の `'` エスケープ、単体テスト 4 件 |
| `radome-cli` | 単一バイナリ `radome`: `init` / `send` / `run`（`*.req.yaml` 実行 + JUnit XML 出力）/ `import` / `snippet` / `lint`。プロセス ID 単位のスピルディレクトリと終了時クリーンアップ、`tests/cli_smoke.rs` 4 件 + 単体テスト 1 件 |
| Tauri バックエンド | `execute_http_request`（`ExecutionSummaryDto` 返却、64 KiB 以下の inline のみプレビュー、引数上限 `MAX_REQUEST_BODY_BYTES = 16 MiB` / `MAX_REQUEST_HEADERS = 256`）、`read_payload_lines`（`tauri::ipc::Response` 生バイナリ、共有 `radome_protocols::MAX_LINES_PER_READ = 2000` クランプ）、`init_radome_workspace`、`preview_ai_scrub`、`radome-payload://` ハンドラ（`parse_payload_uri` 検証、400/404/500、`Cache-Control: no-store` + `X-Content-Type-Options: nosniff`）、実行結果保持 `MAX_RETAINED_EXECUTIONS = 16` の FIFO 退去＋スピルファイル削除、スピル先 `app_cache_dir()/payload-spill`（`.setup()` で初期化、起動時に stale `payload_*.bin` を削除）、dialog / clipboard-manager プラグイン、厳格 CSP・最小 Capability・`freezePrototype: true`、純粋単体テスト群。アイコン必須 5 種 + `radome-icon.svg` + プラットフォーム用アイコン（計 20 エントリ）を `icons/` に配置済み（検証済み） |
| フロントエンド | React 19 + Vite + Tailwind CSS v4 + Zustand + Vitest 3 + jsdom 25、単一プールの CodeMirror 6（ヘッダ行は軽量 input）、`@tanstack/react-virtual` による仮想化ビューア（200 行ページ、`MAX_CACHED_PAGES = 24` で可視ページ保護、raw IPC 取得、stale 応答破棄・エラー表示 + Retry）、ヘッダ／サンドボックス HTML タブ、ヘッダ ID は単調カウンタで一意生成。**dev 専用 mock IPC 実装済み**（`import.meta.env.DEV && Tauri ランタイム外 && VITE_RADOME_MOCK が falsy フラグでない` 場合のみ有効。Tauri 実行時は常に実 invoke、本番ビルドは invoke のみで mock コードなし）。テスト 5 ファイル 49 件。UI レビュー Low 修正（favicon、aria-label、コントラスト、フォーカスリング、エラー時 stale レスポンスクリア、狭幅ヘッダ）済み |
| CI / セキュリティ | `.github/workflows/ci.yml` の 5 ジョブ（全 action は SHA 固定、top-level `permissions: contents: read`、`security-audit` は `checks`/`issues: write`）: 3-OS Rust `fmt`/`clippy`/`test`（`rust-check`、Linux で `pkg-config` + `libdbus-1-dev`）、`pnpm -C apps/desktop check`（`desktop-frontend-check`、pnpm cache は `apps/desktop/pnpm-lock.yaml`）、`deny.toml` による `cargo deny check` 2 ステップ（root workspace と `--manifest-path apps/desktop/src-tauri/Cargo.toml`）、Tauri 3-OS（`fmt --check`・frontend build・`cargo check --locked`、Linux のみ `cargo test --locked --lib`）、rustsec `audit-check`（`security-audit`）。`deny.toml` は `wildcards = "warn"`、`ignore = []` のまま。`Cargo.lock`・`apps/desktop/pnpm-lock.yaml`・`apps/desktop/src-tauri/Cargo.lock` を保持し、`.gitignore` は `.agents/teamwork/` を除外（`.agent/` は非除外）。依存更新で RUSTSEC-2026-0459 / RUSTSEC-2026-0543 を解消（`cargo-deny 0.22.3` が root / Tauri 両 manifest で exit 0、エラー 0・警告のみ） |

> ツールチェーン: workspace と `apps/desktop/src-tauri` manifest の双方とも `rust-version = "1.89"`（`rusqlite 0.41.1` が 1.89.0、`time 0.3.55` が 1.88.0 を要求）。`chrono` は削除され `time 0.3`（features: `serde`, `macros`）を使用する。

### 5.2 検証スナップショット（2026-12-20〜21 時点・最終回帰前）

以下は実装・検証担当が記録した**点時刻**のローカル検証結果の要約である。**最終回帰・独立 Victory/Success 監査の結果ではない**。最新の修正ウェーブ（protocols/crypto、core/compat/mock、ai、Tauri/CI、frontend）後の full-workspace 実行は検証担当の最終回帰で再確認する。

| 検証 | 結果（スナップショット） |
| --- | --- |
| 先行スナップショット `cargo fmt` / `clippy` / `test --workspace` | exit 0、75 passed / 0 failed / 1 ignored（100 MiB stress、明示 `#[ignore]`）。最新修正後の全体再実行は最終回帰待ち |
| 修正ウェーブ後のクレート別（点時刻） | `radome-protocols` 22 passed + 1 ignored、`radome-crypto` 14、`radome-core` 21、`radome-compat` 4、`radome-mock` 3、`radome-ai` 20 + doctest 1（`compile_fail`）、`radome-auth` 6、`radome-cli` 1 + `cli_smoke` 4、`radome-script` 2 |
| 100 MiB ストレス（`--ignored --nocapture`） | PASS: `total_bytes=113,288,890`（約 108.04 MiB）、`total_lines=1,100,000`、`seek_ms=0.018`、`elapsed_ms=2489.5` |
| `pnpm -C apps/desktop check` | exit 0（Node 22.23.4 + pnpm 9.15.4、tsc + vitest 5 ファイル 49 テスト + vite build）。frozen lockfile install も先行スナップショットで exit 0 |
| 本番 bundle 検査 | `dist/assets` に `radome-mock-fixture` / `createMockIpc` / `VITE_RADOME_MOCK` なし、`execute_http_request` あり |
| 設定・アイコン・ドキュメント | JSON/YAML/TOML 妥当、CI 5 ジョブ（SHA 固定・権限設定）、icons 必須 5 種（計 20 エントリ）の存在・寸法・magic、docs 6 ファイル LF（CR=0、最終同期後は再確認要）、ルート `src/` 削除済み |
| `cargo deny`（cargo-deny 0.22.3） | root workspace: exit 0（`advisories ok, bans ok, licenses ok, sources ok`、error 0、警告 duplicate 20 / license-not-encountered 5 / wildcard 6）。Tauri manifest（`--all-features`）: exit 0（同左、警告 duplicate 42 / license 3 / wildcard 3）。`ignore = []` のまま |
| UI レビュー（Vite DEV + ブラウザ mock IPC、Playwright / msedge） | AC-10 PASS: console error 0、pageerror / unhandled rejection 0、外部通信 0、storage 空、`sandbox=""`、contrast AA、focus-visible ring、stale response クリア、mobile 修正。`UI_REVIEW.md` + `screenshots/` 15 PNG。Tauri 実シェルは未実行（limitation） |
| Tauri クレートのローカルコンパイル／テスト | 未実施（`pkg-config` / GTK / WebKitGTK 開発依存なし）。CI `tauri-check`（fmt check、`cargo check --locked` 3-OS、Linux のみ `cargo test --locked --lib`）がカバー |

### 5.3 M1 で未実装（M2 以降に計画）

- **M2**: OAuth 2.0 全フロー（ループバック／ディープリンク捕捉、Refresh 自動更新）、Google Cloud JWT、mTLS／カスタム CA／OS 証明書ストア統合、Digest/Hawk/OAuth 1.0a 等の追加ヘルパー、`SecretScrubber` の高エントロピー検出（URL-safe Base64 / percent 変種は M1 で実装済み）、テンプレート関数群、`{{ secret.* }}`/`{{ chain(...) }}` の本解決、完全な Cookie Jar 統合、プロキシ、ウォーターフォール詳細（DNS/TCP/TLS/cert chain）、JSONPath RFC 9535 / XPath、追加インポータ（Insomnia v5, Bruno, HAR, Swagger 2.0）と Ruby/HTTPie スニペット。
- **M3**: GraphQL Introspection/オートコンプリート/Subscriptions、gRPC（`.proto` パース・Reflection・4 ストリーミングモード）、WebSocket/Socket.io、SSE ライブ接続、SOAP/WSDL、MCP クライアント実ランタイム（Streamable HTTP/SSE/stdio + 信頼承認 UI）。
- **M4**: rquickjs サンドボックス実行と `radome.*` / `insomnia.*` / `pm.*` シム、JSON Schema 検証アサーション、Collection Runner の並列実行・CSV/JSON データ駆動・JSON/HTML レポート、アプリ内 Diff ビューア。
- **M5**: OpenAPI 3.0/3.1 エディタ・高度 Lint・ドキュメントプレビュー・コレクション同期、axum モックサーバーの動的応答・強制エラー・インスペクタ UI、アプリ内 Git UI（ブランチ表示・変更一覧・簡易 Diff）。
- **M6**: BYOK AI プロバイダ実装（OpenAI / Anthropic / Gemini / OpenRouter / Azure OpenAI / OpenAI 互換 / Ollama / LM Studio / vLLM）とストリーミング、SecretScrubber 完全パイプライン、Dry-Run プレビュー UI、5 ワークフロー UI 統合、3-OS パッケージング・署名・アップデータ・CI/CD 完成。

> 注: `radome-script` / `radome-mock` / `radome-compat` には M1 時点で上記の補助 API と単体テストが存在するが、M1 の確認済みスコープではこれらクレートの本格拡張は行わない（高々既存 API の互換維持）。M2〜M6 で段階的に拡張済み（§5.4）。

### 5.4 Milestone 2〜6 および feature expansion のスナップショット（2026-12-21）

§5.1〜§5.3 の M1 時点記述には、その後の実装で更新された項目がある（例: クレート数は **12**、IPC コマンドは **40**、フロントエンドテスト数・モジュール構成は増加、`radome-auth`/`radome-script`/`radome-mock`/`radome-compat` は M2〜M6 で拡張済み）。以下はコード上の実装状況の要約であり、テスト・ビルドの合否は検証担当・監査担当の記録を正とする（未実行の検証結果をここで主張しない）。

| 領域 | 2026-12-21 スナップショット |
| --- | --- |
| ワークスペース / クレート | Cargo workspace は **12 クレート**（`radome-core`, `radome-crypto`, `radome-protocols`, `radome-auth`, `radome-script`, `radome-mock`, `radome-compat`, `radome-ai`, `radome-app-core`, `radome-server`, `radome-sandbox`, `radome-cli`）＋ workspace 外の Tauri クレート `radome-desktop`。`radome-app-core` が Tauri 非依存の共有 IPC コアを持つ |
| IPC / コマンド | Tauri および `radome-server` ブリッジは **40 コマンド**（既存 28 + 環境管理 3・チーム Vault 7・チームバンドル 2）。server ブリッジの IPC ボディ上限は 32 MiB |
| リクエストボディ | 型付き `formFields`（`application/x-www-form-urlencoded`）、`multipartParts`（テキスト＋ファイル／画像、base64 またはパス、ファイル名サニタイズ・MIME 推定）、バイナリ（bytes またはパス、MIME 推定）、JSON/XML/raw の Content-Type 自動付与（ユーザー指定優先）、Content-Length 再計算。サイズ上限 16 MiB（UI 事前検証＋Rust 検証） |
| 画像 | アップロード MIME 表 12 拡張子（Rust/TS 共通）。`safe_raw_content_type` に `image/tiff`・`image/apng` を追加し、`image/svg+xml` は XSS 防止のため `application/octet-stream` を維持。レスポンス画像プレビューは安全 allowlist・寸法／サイズ表示・エラー時フォールバック・SVG 非表示メッセージ・server ブリッジ用 URL 対応 |
| 認証 | Basic / Bearer / API Key（header・query・cookie）/ AWS SigV4 をテンプレート解決後に送信へ適用。Digest・GCP JWT・OAuth2 対話フローは未配線として明示エラー＋UI 注記（`docs/PARITY_AUDIT.md`） |
| 環境・変数・テンプレート | デスクトップ送信で `{{ env.* }}` / `{{ secret.* }}` を single-pass 解決（URL・ヘッダ・認証・ボディ・form・multipart text）。`environments/base.yaml` ＋ `<env>.yaml` の読込・保存、`.radome/settings.yaml` の `active_env` 永続化、Env 管理 UI。詳細は `docs/TEAM_SHARING.md` |
| チーム共有 | `.radome/secrets.vault.enc`（Argon2id 64 MiB/3/4、XChaCha20-Poly1305、DEK/KEK、暗号文のみ）の 7 コマンド＋Team Vault UI。`radome-team-bundle` v1 の export/import（CLI `export-bundle`/`import-bundle`、デスクトップ `export_team_bundle`/`import_team_bundle`、allowlist・パス検証・上限・all-or-nothing・vault 上書き規則）。同期サーバーなし |
| マルチプロトコル / ツール | GraphQL・gRPC・WebSocket・SSE・MCP の専用コンソールとバックエンド、cURL/Insomnia/Postman/Bruno/HAR/OpenAPI インポータ、マスク付きコードスニペット、OpenAPI リンター、axum モックサーバー、QuickJS スクリプト／アサーション、BYOK AI（ポリシー・SecretScrubber・Dry-Run・プロバイダ送信） |
| CLI | `init` / `send` / `run` / `import` / `snippet` / `lint` / `mock` に `export-bundle` / `import-bundle` を追加。Vault のパスフレーズ操作は CLI 対象外 |
| UI/UX | 6 ボディモード、ファイルピッカー／ドラッグ＆ドロップ、認証 UI の未配線注記、環境保存／アクティブ切替、Team Vault／Team Share タブ、画像プレビュー改善、ダーク／ライトテーマ（OS 追従・ヘッダートグル・セッション限定）、第三者商標の短縮免責表示（ロゴなし） |
| 商用・法務 | `Apache-2.0 OR MIT` の `LICENSE-MIT` / `LICENSE-APACHE`、`NOTICE`、`THIRD_PARTY_LICENSES.md`、`SECURITY.md`、`PRIVACY.md`、`docs/LEGAL_COMPLIANCE.md`、`docs/COMMERCIAL_READINESS.md`、`docs/DEPENDENCY_POLICY.md`、`scripts/commercial_audit.py`（`--check` で license・metadata・法務整合・demo secret 隔離を検証）。コード署名・公証・法務レビュー・商標クリアランス・リリース CI は外部ステップ |
| 機能監査 | 実装済み／一部／計画／report-only の詳細と既知の制限（Postman/Insomnia エクスポート未実装、Collection Runner UI 未実装、OAuth2 ブラウザフロー、Digest/GCP、CookieJar 送信配線、デスクトップ script 自動実行、SVG インライン非表示、TIFF WebView 制限等）は `docs/PARITY_AUDIT.md` |

---

## 6. 受け入れ基準と Definition of Done

### 6.1 Definition of Done（M1）

1. `docs/PRD.md`・`docs/ARCHITECTURE.md`・`docs/REQUIREMENTS.md`・`docs/ANTIGRAVITY_PROMPT.md`・`README.md`・`.agent/rules/guardrails.md` が相互に整合し、実装済みと計画を明確に区別している。
2. `docs/REQUIREMENTS.md` の AC-1〜AC-12 がすべて検証可能な形で記述され、検証担当がコマンド・終了コード・証跡を記録している。
3. Rust workspace の `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が合格し、100 MiB ストレステストが実行・記録されている（実行不能時は理由を明記）。
4. `pnpm -C apps/desktop check`（typecheck + vitest + build）が合格し、store 送信フロー・payload ページング/ビューア・dev mock IPC・Tauri ラッパーのテストが存在する。
5. Tauri アイコンが `tauri.conf.json` と一致し、CSP・Capability・`freezePrototype` が維持され、Tauri クレートのハードニングと CI 3-OS チェックが整備されている。
6. dev 専用 mock IPC が Vite（ブラウザ）での UI 検証を可能にし、本番ビルドは Tauri `invoke` のみを使用する。
7. CI が 3-OS Rust lint/test、frontend check、`cargo deny check`、Tauri 3-OS check、rustsec audit を含む。
8. UI レビュー（スクリーンショット・`UI_REVIEW.md`）、敵対的レビュー、独立した Victory / Success 監査が完了し、未解決指摘が明示的に記録されている。
9. シークレットがログ・Git 管理ファイル・フロントエンド `localStorage`/`IndexedDB` に含まれず、Guardrail の不変条件が守られている。コミット・push・本番デプロイは行わない。

### 6.2 受け入れ基準（AC）と要件 ID の対応

- AC-1〜AC-12 の定義・検証コマンド・証跡種別、および要件 ID（`REQ-*`）との対応表は `docs/REQUIREMENTS.md` を参照。
- 主要な対応関係:
  - AC-1 → `REQ-DOCS-001`〜`REQ-DOCS-006`
  - AC-2 / AC-3 / AC-4 → `REQ-CI-001`, `REQ-PROTO-004`, `REQ-CORE-*` / `REQ-CRYPTO-*` の各受け入れ基準
  - AC-5 / AC-6 → `REQ-UI-*`, `REQ-DESKTOP-*`
  - AC-7 / AC-8 → `REQ-DESKTOP-001`〜`REQ-DESKTOP-006`, `REQ-SEC-*`
  - AC-9 → `REQ-CI-001`〜`REQ-CI-005`
  - AC-10 / AC-11 → `REQ-PROC-001`〜`REQ-PROC-003`
  - AC-12 → `REQ-SEC-*` 全般
