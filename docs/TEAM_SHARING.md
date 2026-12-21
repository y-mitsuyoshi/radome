# Team Sharing Guide: Radome

| 項目 | 内容 |
| --- | --- |
| ドキュメント名 | Radome Team Sharing Guide |
| バージョン | 1.0（2026-12-21・feature expansion 時点） |
| 関連ドキュメント | `README.md`（セットアップ・検証コマンド）、`docs/ARCHITECTURE.md`（設計）、`docs/PRD.md`（要件）、`docs/PARITY_AUDIT.md`（機能監査）、`docs/LEGAL_COMPLIANCE.md`・`docs/COMMERCIAL_READINESS.md`（法務・商用）、`SECURITY.md`・`PRIVACY.md` |

> **本書の位置づけ**: チーム／会社で Radome のワークスペース設定・環境・コレクション・暗号化シークレットを共有するための実務ガイドである。Radome は同期サーバー・アカウントバックエンドを持たず、共有は **Git 管理のプレーンファイル（秘密情報を含めない）** と **パスフレーズ由来の暗号化 Vault**、および **チームバンドルの export/import** で行う。本書は法的助言ではなく、セキュリティ運用の最終判断は各組織の規程・法務・セキュリティ担当に従うこと。
>
> Radome は独立したプロジェクトであり、Kong Inc.（Insomnia）、Postman, Inc.、Bruno、OpenAI、Anthropic、Google、Ollama その他いかなる第三者の関係会社・提携先・後援者でもない。詳細は `README.md` の Trademarks & Non-Affiliation および `docs/LEGAL_COMPLIANCE.md` を参照。

---

## 1. 共有ワークスペースの構成（Git フレンドリー）

ワークスペースは 1 リクエスト = 1 YAML ファイルの構造で、標準の Git クライアントで差分レビュー・PR 運用できる。Git 管理 YAML は UTF-8・LF・POSIX 相対パス・決定的キー順で書き出される。

```text
team-api-workspace/
├── .radome/
│   ├── workspace.yaml           # schema_version, id, name, ai_policy
│   ├── settings.yaml            # schema_version, active_env（共有するかはチーム判断）
│   └── secrets.vault.enc        # [任意] 暗号化チーム Vault（暗号文のみ。passphrase は絶対に置かない）
├── environments/
│   ├── base.yaml                # 全環境共通の変数
│   ├── dev.yaml                 # 開発／サンドボックス環境
│   ├── staging.yaml             # ステージング環境
│   └── prod.yaml                # 本番環境（平文シークレット禁止。{{ secret.* }} 参照のみ）
├── specs/
│   └── openapi.yaml
└── collections/
    └── sandbox/
        ├── _folder.yaml
        └── 01_echo_post.req.yaml
```

- `.radome/workspace.yaml`: `schema_version`, `id`（`ws_<ULID>`）, `name`, `ai_policy`（`disabled` | `local_only` | `cloud_allowed`、既定 `disabled`）。
- `.radome/settings.yaml`: アクティブ環境を保持する。形式は `schema_version: 1` と `active_env: dev`（既定値は `dev`）。無い／不正な場合は `dev` として読み込まれる。
- `environments/*.yaml`: `EnvironmentFile`（`schema_version`, `name`, `variables` の `BTreeMap<String, String>`）。読込対象は `environments/` 直下の `*.yaml` / `*.yml` のみで、ファイル名 stem が環境名になる（環境名は `^[A-Za-z0-9_-]{1,32}$` のみ許可）。symlink は無視、1 ファイル 1 MiB 上限。
- `collections/`・`specs/`: リクエスト定義と OpenAPI 仕様。チームバンドルの対象にもなる（§4 の拡張子制限を参照）。
- **Git に絶対にコミットしないもの**: 平文のシークレット、トークン、パスワード、Vault のパスフレーズ、`.env` 的な実値ファイル。環境ファイルには `{{ secret.NAME }}` 参照（または非秘密の設定値）のみを書く。
- `.radome/secrets.vault.enc` は暗号文（ソルト・KDF パラメータ・nonce・暗号文のみ）なので、チーム方針に応じてコミットしてよい。ただし「コミットする＝Vault ファイルを配布する」という意味であり、パスフレーズは別経路で共有する。履歴に古い暗号文が残る点は §6 を参照。

---

## 2. 環境とアクティブ環境の解決

### 2.1 環境レイヤー

- デスクトップの送信時解決は `environments/base.yaml`（存在時）を土台に、選択中環境 `environments/<env>.yaml`（存在時）を重ねる。
- 使用する環境名は `ExecuteHttpArgs.environment`（UI 送信時はアクティブ環境を付与）→ `.radome/settings.yaml` の `active_env` → 既定 `"dev"` の順で決まる。
- デスクトップでは選択中環境のファイルが無くても `base.yaml` のみで送信を続行する（CLI の厳格エラーは従来どおり維持）。
- コアの 5 層優先順位（`Global < Workspace Base < Sub-Environment < Folder Override < Runtime Ephemeral`、後勝ち）のうち、現行デスクトップの送信解決が埋めるのは Workspace Base と Sub-Environment の 2 層である（`folder_override` / `runtime_ephemeral` / `global` は未使用）。CLI は `base.yaml` + `<env>.yaml` を読み込む。

### 2.2 テンプレート解決

- 対象: URL、各ヘッダの name/value、認証設定の各文字列フィールド（token / username / password / api_key_name / api_key_value / AWS 各種）、ボディテキスト（json / xml / raw / form legacy）、`form_fields` の name/value、multipart の text パート name/value（ファイルバイト列は対象外）。
- 記法: `{{ env.NAME }}` と `{{ secret.NAME }}`。解決は **single-pass**（env 値の中の `{{ secret.* }}` は再展開されない）。
- 未解決の env / secret や未対応式は **送信を中断する明示エラー** になる。エラーメッセージに解決済みシークレット値は含まれない。空文字の env / secret は有効値として扱われる（未定義とは区別）。
- シークレット lookup の優先順位: (1) ローカル Vault（インメモリ／OS キーチェーン連携） → (2) アンロック済みチーム Vault → (3) OS キーチェーン。

### 2.3 環境管理コマンド（デスクトップ IPC）

| コマンド | 引数（JS invoke → Rust） | 戻り値 | 概要 |
| --- | --- | --- | --- |
| `load_workspace_environments` | なし | `WorkspaceEnvironmentsDto` | `activeEnv` と `environments: EnvironmentDto[]` を読み込む。ワークスペース未オープン時は `{ activeEnv: "dev", environments: [] }` |
| `save_workspace_environment` | `{ name, variables }` | `EnvironmentDto` | `environments/<name>.yaml` を LF で原子的書込 |
| `set_active_environment` | `{ name }` | `WorkspaceEnvironmentsDto` | `.radome/settings.yaml` の `active_env` を保存し最新一覧を返す |

- `EnvironmentDto`: `{ name, fileName, variables }`。`WorkspaceEnvironmentsDto`: `{ activeEnv, environments }`。
- 検証: 環境名は `^[A-Za-z0-9_-]{1,32}$`。変数キーは trim 後非空・128 文字以内・CR/LF/NUL 禁止、変数は最大 512 件、合計 256 KiB 以内。値は空文字可。
- ワークスペース未オープン時の `save_workspace_environment` / `set_active_environment` はエラー `"no workspace is open"` を返す。

### 2.4 base / dev / staging / prod の運用例

```yaml
# environments/base.yaml
schema_version: 1
name: base
variables:
  API_VERSION: v1
  DEFAULT_TIMEOUT_MS: "15000"
```

```yaml
# environments/dev.yaml
schema_version: 1
name: dev
variables:
  BASE_URL: http://127.0.0.1:4020
  API_KEY: "{{ secret.DEV_API_KEY }}"
```

```yaml
# environments/prod.yaml（平文シークレット禁止）
schema_version: 1
name: prod
variables:
  BASE_URL: https://api.example.invalid
  API_KEY: "{{ secret.PROD_API_KEY }}"
```

```yaml
# .radome/settings.yaml
schema_version: 1
active_env: dev
```

- リクエストでは `{{ env.BASE_URL }}/v1/users` のように参照し、環境ファイルやリクエストに実トークンを書かない。
- 環境切替は UI の環境セレクタ／Env ドロワーから行い、`set_active_environment` で `.radome/settings.yaml` に永続化される。`settings.yaml` をチームで共有するか個人ごとに `.gitignore` するかは運用で決める（無い場合は既定 `dev`）。

---

## 3. 暗号化チーム Vault（`.radome/secrets.vault.enc`）

### 3.1 暗号方式とファイル形式

- **KDF**: Argon2id（`KdfParams::PRODUCTION`: `memory_kib: 65536` = 64 MiB、`iterations: 3`、`parallelism: 4`、salt 16 バイト、出力 32 バイトの KEK）。
- **暗号**: 各エントリを **XChaCha20-Poly1305** で暗号化（24 バイト = 192-bit ランダム nonce、AAD = キー名バイト列）。キー差し替えを検知する。
- **DEK/KEK**: 乱数 256-bit DEK を生成し、各エントリは DEK で暗号化。DEK 自体はパスフレーズ由来の KEK でラップする（AAD = `radome:vault:v1:dek`、nonce 24 バイト）。
- **ファイル**: `<workspace>/.radome/secrets.vault.enc`。`version: 1` の JSON（LF、決定的キー順）。保存は同一ディレクトリの一時ファイル + rename の原子的書込で、Unix では `0600`。Vault ファイルは 4 MiB 上限。Vault 操作では `.radome` が symlink または非ディレクトリの場合を拒否する。
- KDF パラメータは `memory_kib` 8〜262,144（256 MiB）、`iterations` 1〜16、`parallelism` 1〜8 の範囲を `create` と読込の双方で検証する。範囲外は拒否される。
- 誤パスフレーズ・改ざん・破損は `Decryption` / `InvalidFormat` としてエラーになり、panic しない。

### 3.2 パスフレーズの扱い（最重要）

- **パスフレーズは絶対に Git・チャット・ログ・チケットに書かない。** チームのパスワードマネージャー等の安全な別経路で共有する。
- パスフレーズは Rust 側で `Zeroizing<String>` として扱われ、ログ・エラー・`Debug` 出力に含まれない。
- Vault はアンロック中のみメモリ上に展開され、アプリ終了や `team_vault_lock` でロックされる。ロック中／未アンロックでの一覧・保存・削除はエラー `"team vault is locked"`。
- ワークスペース未オープン時は `"no workspace is open"`。
- **M5 ハードニング**: unlock は Vault の KDF パラメータが `KdfParams::PRODUCTION`（64 MiB / 3 iterations / 4 lanes）以下であることを検証し、超過時は明示エラーで拒否する。set/delete はクローンした Vault を保存してからメモリ状態へコミットする（保存失敗時にメモリ上の内容を変更しない）。解錠状態はアプリのセッション中のみ保持され、終了またはロックで失われる。

### 3.3 デスクトップ Vault コマンド（IPC 12 コマンドのうち 7 つ）

| コマンド | 引数 | 戻り値 | 概要 |
| --- | --- | --- | --- |
| `team_vault_status` | なし | `TeamVaultStatusDto` | `{ exists, unlocked, path, secretNames }` |
| `team_vault_create` | `{ passphrase }` | `TeamVaultStatusDto` | 新規 Vault を作成。既存ファイルがある場合はエラー |
| `team_vault_unlock` | `{ passphrase }` | `TeamVaultStatusDto` | 復号してアンロック。失敗時は `"invalid passphrase or corrupted vault"` |
| `team_vault_lock` | なし | `TeamVaultStatusDto` | メモリ上の解錠状態を破棄 |
| `team_vault_list` | なし | `VaultSecretEntryDto[]` | マスク済みプレビュー付きで一覧（復号して生成、`updatedAt` は `""`） |
| `team_vault_set_secret` | `{ name, value }` | `VaultSecretEntryDto` | 保存して Vault ファイルへ書き出す |
| `team_vault_delete_secret` | `{ name }` | `void` | 削除して Vault ファイルへ書き出す |

- ローカル Vault（既存の `*_vault_secret` コマンド／OS キーチェーン）とは別系統。送信時のシークレット lookup はローカル → アンロック済みチーム Vault → OS キーチェーンの順で解決する。
- **CLI は Vault の作成・アンロック・編集を行わない**（パスフレーズ操作はデスクトップ／API のみ）。CLI で共有シークレットを使う場合は、別途環境や CI のシークレット注入など組織の運用に従う。CLI の `export-bundle` / `import-bundle` は Vault ファイルの同梱・取込のみを扱う（§4）。

---

## 4. チームバンドルの export / import

### 4.1 バンドル形式（`radome-team-bundle` v1）

```json
{
  "format": "radome-team-bundle",
  "version": 1,
  "exported_at": "2026-12-21T00:00:00Z",
  "files": [
    { "path": ".radome/workspace.yaml", "content": "..." },
    { "path": "environments/dev.yaml", "content": "..." },
    { "path": "collections/sandbox/01_echo_post.req.yaml", "content": "..." }
  ],
  "vault": { "included": false }
}
```

- 上限: バンドル全体 16 MiB（書込は 15 MiB 上限・atomic temp+rename）、1 ファイル 4 MiB、最大 2048 ファイル。
- **許可パス（export 収集・import 検証で共通の allowlist）**: `.radome/workspace.yaml` と `.radome/settings.yaml` の完全一致、および `collections/`・`environments/`・`specs/` 配下。拡張子は `.yaml` / `.yml` / `.json` / `.proto` / `.md` / `.txt` のみ。
- `.radome/secrets.vault.enc` は `files` に含めず、`vault` フィールド（`included` と暗号文 `content`）でのみ扱う。
- パス検証: 相対 POSIX パスのみ許可し、絶対パス・`..`・Windows drive/UNC・backslash traversal・重複パスを拒否。import 先の既存 symlink コンポーネントも拒否する。`.tmp-*` や `.` で始まる隠し一時ファイルは export 対象外、symlink は無視される。M5 追加で、`:` を含むパス、Windows 予約デバイス名、大文字小文字を無視した重複パスおよびファイル／ディレクトリ prefix 衝突、`vault.included=false` なのに `vault.content` があるバンドルも拒否する。

### 4.2 意味論（`includeVault` / `overwriteVault`）

- **export**:
  - `includeVault: true` → `.radome/secrets.vault.enc` が存在し、Vault JSON として妥当であることが必須（無い／不正ならエラー）。暗号文を `vault.content` に埋め込む。
  - `includeVault: false` → Vault は含めない（`vault.included = false`）。
- **import**:
  - 全ファイルを検証してから **all-or-nothing** で原子的に書き込む。バンドルに無い既存ファイルは削除しない（overlay）。失敗時のロールバックは Vault ファイルを Unix `0600` で復元する。
  - **import は明示的な信頼操作**: バンドルに `.radome/workspace.yaml` が含まれる場合、その内容（`ai_policy` を含む）でワークスペース設定を置き換える（既存テストもこの再読込・更新を前提とする）。信頼できないバンドルを import しないこと。app-core は書き込み前に `.radome/workspace.yaml` を事前パースし、不正なバンドルはワークスペースを変更せずエラーにする。import 後、デスクトップは env／ツリー／ワークスペース状態を再読込する。
  - Vault は `vault.included && includeVault` のときのみ処理する。Vault JSON を検証し、既存の Vault ファイルがあり `overwriteVault: false` ならスキップ（`vaultSkippedExisting = true`）。それ以外は Unix `0600` で原子的に書き込み `vaultImported = true`。
  - import で Vault を上書きした場合、メモリ上のチーム Vault はロックされる（次の利用時に再アンロックが必要）。
  - パスフレーズの入力・検証は import では行わない（暗号文のまま配置される）。

### 4.3 CLI

```bash
# エクスポート（Vault なし）
radome export-bundle --workspace /path/to/workspace --out team-bundle.json

# エクスポート（暗号化 Vault を同梱）
radome export-bundle --workspace /path/to/workspace --out team-bundle.json --include-vault

# インポート（既存 Vault は上書きしない）
radome import-bundle --workspace /path/to/workspace --input team-bundle.json --include-vault

# インポート（既存 Vault を上書き）
radome import-bundle --workspace /path/to/workspace --input team-bundle.json --include-vault --overwrite-vault
```

- 出力は要約を stdout に表示する（例: `Exported 12 files (vault: included) -> path (N bytes)`）。
- CLI はパスフレーズを扱わない。Vault を使うにはデスクトップでアンロックする。

### 4.4 デスクトップ IPC コマンド

| コマンド | 引数（JS invoke → Rust） | 戻り値 | 概要 |
| --- | --- | --- | --- |
| `export_team_bundle` | `{ args: { outputPath, includeVault } }` | `TeamBundleSummaryDto` | ワークスペースをバンドルファイルへ書き出す。`outputPath` が既存ディレクトリなら拒否 |
| `import_team_bundle` | `{ args: { inputPath, includeVault, overwriteVault } }` | `TeamBundleSummaryDto` | バンドルを読み込んで overlay 適用。`inputPath` は通常ファイルのみ |

- `TeamBundleSummaryDto`: `{ path, fileCount, includedVault, vaultImported, vaultSkippedExisting, bytes }`。
- ワークスペース未オープン時はエラー。
- UI では Env/Vault ドロワーの **Team Vault** / **Team Share** タブから作成・アンロック・ロック・シークレット追加・export/import を操作できる。

---

## 5. チームワークフロー（例）

1. **リポジトリ作成**: ワークスペースを Git リポジトリにする（`radome init` またはデスクトップで初期化）。`.radome/workspace.yaml`、`environments/base.yaml`、`environments/{dev,staging,prod}.yaml`、`collections/`、`specs/` をコミットする。
2. **秘密情報の分離**: 環境ファイル・リクエストには `{{ secret.NAME }}` 参照のみを書き、平文シークレットを入れない。`base/dev/staging/prod` の値は環境ごとに設定する。
3. **チーム Vault の作成**: 担当者がデスクトップの **Team Vault** で強いパスフレーズを設定して `team_vault_create` を実行し、`DEV_API_KEY` / `PROD_API_KEY` 等を登録する。`.radome/secrets.vault.enc` をコミットするかはチーム方針で決める（コミットする場合は暗号文のみ）。
4. **パスフレーズ共有**: パスワードマネージャー等の安全な経路でメンバーへ共有する。チャット・Issue・コミットメッセージには書かない。
5. **メンバーの参加**:
   - Git clone した場合: デスクトップでワークスペースを開き、**Team Vault** をアンロックし、Env ドロワーで環境を選択（`active_env` が保存される）。
   - バンドル配布の場合: `import-bundle`（CLI）または **Team Share** の import で取り込み、必要なら Vault をアンロックする。
6. **通常利用**: リクエストは `{{ env.BASE_URL }}` / `{{ secret.API_KEY }}` を参照して送信。環境切替は UI の環境セレクタから行い、`environments/<env>.yaml` と `.radome/settings.yaml` が更新される。
7. **変更レビュー**: 1 リクエスト = 1 YAML ファイルの差分を通常の PR レビューで確認する。Vault ファイルの差分は暗号文の変更（エントリ追加・削除・再暗号化）として現れる。
8. **持ち出し・共有**: 別チームや CI へ配る場合は `export-bundle` で必要最小限のファイルと（必要なら）暗号化 Vault だけをまとめる。

---

## 6. セキュリティ上の注意・ローテーション・制限

- **パスフレーズ紛失 = 復旧不能**: Vault はパスフレーズから KEK を導出するため、忘れた場合のリカバリ手段はない。安全な場所でバックアップする。
- **共有パスフレーズの影響範囲**: Vault v1 は単一パスフレーズで全エントリを保護する。パスフレーズが漏えいすると Vault 内の全エントリが解読され得る。メンバー離脱時は Vault の再作成（新しいパスフレーズ）と全シークレットの再登録を行うこと。
- **ローテーション機能の制限**: 現行のデスクトップコマンドにはパスフレーズ変更（rekey）専用の操作はない。パスフレーズを変更する場合は、新しい Vault を別パスで作成してシークレットを登録し直すか、既存 Vault ファイルを削除して再作成する（旧暗号文は失われる）。個別シークレットのローテーションは `team_vault_set_secret` で値を上書きする。
- **Git 履歴**: `.radome/secrets.vault.enc` をコミットした場合、過去の暗号文は Git 履歴に残る。シークレットを削除・ローテーションしても、古い暗号文と当時のパスフレーズが揃うと復号され得る。漏えいが疑われる場合は対象シークレット自体を発行元で無効化・再発行する。
- **ローカル保護**: Vault ファイルは Unix で `0600`、原子的書込。Windows の ACL 制限は未実装で、ユーザープロファイルの既定 ACL に依存する。
- **メモリ保護**: アンロック中の Vault はプロセスメモリ上に存在する。共有端末では使い終わったら明示的にロックする。シークレット値は送信エラーや履歴 URL に露出しないよう redaction されるが、送信先・ログ・スクリーンショットの扱いは利用者責任で管理する。
- **バンドルの取り扱い**: バンドルはパスフレーズ無しで暗号文を含み得る。`includeVault` の有無にかかわらず、リポジトリ外の共有フォルダやチケットに安易に添付しない。**import は信頼操作**であり、バンドル内の `.radome/workspace.yaml`（`ai_policy` を含む）が現在のワークスペース設定を上書きする。出所が確認できるバンドルだけを取り込み、import 後は設定が更新されたことを確認する。
- **OS キーチェーンとの違い**: ローカル Vault / OS キーチェーンは端末ローカル、チーム Vault はワークスペースのファイルとして共有される。どちらも平文シークレットを Git 管理ファイルへ書かない原則は同じ。
- **同期サーバーなし**: リアルタイム同期・競合解決・アクセス監査・ユーザー単位の権限管理は存在しない。競合は Git で解決する。
- **CLI の制限**: CLI は Vault のパスフレーズ操作を行えない。Vault の管理・解錠はデスクトップ（または API を呼ぶ実装）で行う。

---

## 7. CLI とデスクトップの役割分担

| 操作 | CLI (`radome`) | デスクトップ / IPC |
| --- | --- | --- |
| ワークスペース初期化 | `radome init` | `init_radome_workspace` |
| 環境ファイルの読み込み・テンプレート解決 | `send` / `run` で `base.yaml` + `<env>.yaml` を読み込み | `load_workspace_environments` / `save_workspace_environment` / `set_active_environment` と送信時解決 |
| アクティブ環境の永続化（`.radome/settings.yaml`） | なし（`--env` 指定） | `set_active_environment` |
| チーム Vault の作成・アンロック・編集 | 非対応 | `team_vault_*` 7 コマンド |
| バンドル export / import | `export-bundle` / `import-bundle` | `export_team_bundle` / `import_team_bundle` |
| コレクション実行・アサーション | `radome run`（JUnit/JSON 出力、QuickJS） | UI から個別送信＋アサーション評価（Collection Runner UI は未実装。`docs/PARITY_AUDIT.md` 参照） |
| インポート・スニペット・Lint・モック | `import` / `snippet` / `lint` / `mock` | Tools ドロワー |

---

## 8. 関連ドキュメント

- `README.md` — 機能概要、検証・監査コマンド、License / Trademarks / Privacy / Commercial セクション
- `docs/ARCHITECTURE.md` — ワークスペース形式、Vault 暗号設計、IPC 契約、セキュリティ設計
- `docs/PRD.md` — 製品要件と実装ステータス
- `docs/PARITY_AUDIT.md` — 機能監査（実装済み／一部／計画／報告のみ）
- `docs/LEGAL_COMPLIANCE.md` / `docs/COMMERCIAL_READINESS.md` / `docs/DEPENDENCY_POLICY.md`
- `SECURITY.md` / `PRIVACY.md`
