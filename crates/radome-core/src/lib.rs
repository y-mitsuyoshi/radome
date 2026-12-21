//! Core domain models, Git-friendly LF-normalized YAML persistence,
//! multi-layer environment resolution, and SQLite WAL + FTS5 local index.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use ulid::Ulid;

pub mod chain;
pub mod cookies;
pub mod template;
pub mod workspace;

pub use radome_crypto::{EncryptedVault, KdfParams, SecretString};
pub use template::{
    TemplateContext, TemplatePreview, extract_chain_dependencies,
    extract_request_chain_dependencies,
};
pub use workspace::{
    FOLDER_META_FILENAME, FolderAuthConfig, FolderSpec, LoadedWorkspaceRequest,
    load_workspace_requests,
};

/// Directory name inside a Git-tracked workspace storing Radome metadata.
pub const WORKSPACE_META_DIR: &str = ".radome";

/// Filename for workspace team sharing policy inside `.radome/`.
pub const TEAM_POLICY_FILENAME: &str = "team-policy.yaml";

/// Filename for the envelope-encrypted workspace vault inside `.radome/`.
pub const VAULT_FILENAME: &str = "secrets.vault.enc";

/// Current schema version for Radome YAML files.
pub const SCHEMA_VERSION: u32 = 1;

/// Errors produced by `radome-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("invalid workspace path: {0}")]
    InvalidPath(String),
    #[error("path traversal rejected: {0}")]
    PathTraversal(String),
    #[error("unresolved template variable: {0}")]
    UnresolvedVariable(String),
    #[error("unresolved template secret: {0}")]
    UnresolvedSecret(String),
    #[error("template evaluation error: {0}")]
    TemplateError(String),
    #[error("cyclic dependency detected in request chain graph")]
    CyclicChainDependency,
}

/// Workspace-level AI policy enforced by the Rust core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceAiPolicy {
    #[default]
    Disabled,
    LocalOnly,
    CloudAllowed,
}

/// Workspace configuration stored at `.radome/workspace.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub ai_policy: WorkspaceAiPolicy,
}

impl WorkspaceConfig {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: format!("ws_{}", Ulid::new()),
            name: name.into(),
            ai_policy: WorkspaceAiPolicy::Disabled,
        }
    }
}

/// Supported request protocol kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtocolKind {
    #[default]
    Http,
    Graphql,
    Grpc,
    Websocket,
    Sse,
    Mcp,
}

/// Key-value header entry in a request definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderItem {
    pub name: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

const fn default_true() -> bool {
    true
}

const fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_prod_env_names() -> Vec<String> {
    vec!["production".to_owned(), "prod".to_owned()]
}

/// Team/Company workspace sharing policy stored at `.radome/team-policy.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamPolicy {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub team_name: String,
    #[serde(default)]
    pub organization: String,
    #[serde(default)]
    pub ai_policy: WorkspaceAiPolicy,
    #[serde(default = "default_true")]
    pub require_prod_confirmation: bool,
    #[serde(default = "default_prod_env_names")]
    pub production_env_names: Vec<String>,
    #[serde(default)]
    pub default_headers: Vec<HeaderItem>,
    #[serde(default)]
    pub shared_notes: String,
}

impl Default for TeamPolicy {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            team_name: String::new(),
            organization: String::new(),
            ai_policy: WorkspaceAiPolicy::Disabled,
            require_prod_confirmation: true,
            production_env_names: default_prod_env_names(),
            default_headers: Vec::new(),
            shared_notes: String::new(),
        }
    }
}

/// HTTP-specific request configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpSpec {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<HeaderItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// Git-tracked request definition stored as `*.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestSpec {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub protocol: ProtocolKind,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<HttpSpec>,
}

impl RequestSpec {
    pub fn new_http(
        name: impl Into<String>,
        method: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: format!("req_{}", Ulid::new()),
            name: name.into(),
            protocol: ProtocolKind::Http,
            sort_order: 0,
            tags: Vec::new(),
            http: Some(HttpSpec {
                method: method.into(),
                url: url.into(),
                headers: Vec::new(),
                body: None,
            }),
        }
    }
}

/// Environment variable file stored under `environments/*.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentFile {
    pub schema_version: u32,
    pub name: String,
    #[serde(default)]
    pub is_production: bool,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
}

impl EnvironmentFile {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            name: name.into(),
            is_production: false,
            variables: BTreeMap::new(),
        }
    }
}

/// Multi-layer environment hierarchy (later layers override earlier ones).
#[derive(Debug, Clone, Default)]
pub struct EnvironmentStack {
    pub global: BTreeMap<String, String>,
    pub workspace_base: BTreeMap<String, String>,
    pub sub_environment: BTreeMap<String, String>,
    pub folder_override: BTreeMap<String, String>,
    pub runtime_ephemeral: BTreeMap<String, String>,
}

impl EnvironmentStack {
    /// Resolves effective key-value map according to precedence:
    /// Global < Workspace Base < Sub-Environment < Folder Override < Runtime Ephemeral.
    pub fn resolve_all(&self) -> BTreeMap<String, String> {
        let mut merged = BTreeMap::new();
        for layer in [
            &self.global,
            &self.workspace_base,
            &self.sub_environment,
            &self.folder_override,
            &self.runtime_ephemeral,
        ] {
            for (k, v) in layer {
                merged.insert(k.clone(), v.clone());
            }
        }
        merged
    }

    /// Expands `{{ env.KEY }}` placeholders in `input`.
    pub fn render_template(&self, input: &str) -> Result<String, CoreError> {
        let resolved = self.resolve_all();
        let mut output = String::with_capacity(input.len());
        let mut rest = input;

        while let Some(start) = rest.find("{{") {
            output.push_str(&rest[..start]);
            let after_open = &rest[start + 2..];
            let Some(end) = after_open.find("}}") else {
                output.push_str(&rest[start..]);
                return Ok(output);
            };
            let expr = after_open[..end].trim();
            if let Some(key) = expr.strip_prefix("env.") {
                let key = key.trim();
                let value = resolved
                    .get(key)
                    .ok_or_else(|| CoreError::UnresolvedVariable(key.to_owned()))?;
                output.push_str(value);
            } else {
                // Keep non-env expressions intact for downstream resolvers (e.g. secret/chain).
                output.push_str("{{");
                output.push_str(&after_open[..end]);
                output.push_str("}}");
            }
            rest = &after_open[end + 2..];
        }
        output.push_str(rest);
        Ok(output)
    }
}

/// Normalizes a relative path to deterministic POSIX `/` separators across OSes.
///
/// Rejects absolute paths (`InvalidPath`), parent-directory traversal (`..`), and
/// Windows drive/UNC prefixes (`PathTraversal`) on every operating system.
pub fn normalize_posix_rel_path(path: &Path) -> Result<String, CoreError> {
    if path.is_absolute() {
        return Err(CoreError::InvalidPath(
            "expected relative path, got absolute path".to_owned(),
        ));
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::ParentDir => {
                return Err(CoreError::PathTraversal(
                    path.to_string_lossy().into_owned(),
                ));
            }
            Component::RootDir => {
                return Err(CoreError::InvalidPath(
                    "expected relative path, got root directory".to_owned(),
                ));
            }
            Component::CurDir => {}
            Component::Normal(os_seg) => {
                let raw = os_seg.to_string_lossy();
                if has_windows_prefix_syntax(&raw) {
                    return Err(CoreError::PathTraversal(
                        path.to_string_lossy().into_owned(),
                    ));
                }
                if raw.starts_with('\\') {
                    return Err(CoreError::InvalidPath(
                        "expected relative path, got root-relative backslash path".to_owned(),
                    ));
                }
                // Also inspect backslash-delimited segments so Windows traversal
                // strings like `..\\secret` are rejected even on Unix hosts.
                for sub in raw.split('\\') {
                    if sub == ".." {
                        return Err(CoreError::PathTraversal(
                            path.to_string_lossy().into_owned(),
                        ));
                    }
                    if sub.is_empty() || sub == "." {
                        continue;
                    }
                    parts.push(sub.to_owned());
                }
            }
        }
    }
    Ok(parts.join("/"))
}

/// Validates and joins a workspace-relative path against `workspace_root`, rejecting
/// absolute paths, parent traversals (`..`), and empty paths.
pub fn resolve_workspace_rel_path(workspace_root: &Path, rel: &str) -> Result<PathBuf, CoreError> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidPath(
            "relative path must not be empty".to_owned(),
        ));
    }
    let normalized = normalize_posix_rel_path(Path::new(trimmed))?;
    if normalized.is_empty() {
        return Err(CoreError::InvalidPath(
            "relative path resolves to workspace root".to_owned(),
        ));
    }
    let mut joined = workspace_root.to_path_buf();
    for segment in normalized.split('/') {
        joined.push(segment);
    }
    Ok(joined)
}

fn has_windows_prefix_syntax(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || segment.starts_with(r"\\")
}

/// Serializes any `Serialize` value to UTF-8 YAML with guaranteed LF (`\n`) line endings.
pub fn to_yaml_lf<T: Serialize>(value: &T) -> Result<String, CoreError> {
    let raw = serde_yaml_ng::to_string(value)?;
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    Ok(if normalized.ends_with('\n') {
        normalized
    } else {
        format!("{normalized}\n")
    })
}

/// Atomically writes a YAML file with deterministic LF line endings using a
/// same-directory temporary file and rename.
pub fn write_yaml_lf<T: Serialize>(path: &Path, value: &T) -> Result<(), CoreError> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| CoreError::InvalidPath("yaml target path has no file name".to_owned()))?;
    let content = to_yaml_lf(value)?;

    let tmp_path = parent.join(format!(".{file_name}.tmp-{}", Ulid::new()));
    let write_res = (|| -> Result<(), std::io::Error> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(CoreError::Io(err));
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(CoreError::Io(err));
    }
    Ok(())
}

/// Reads a YAML file into a typed model.
pub fn read_yaml<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, CoreError> {
    let content = fs::read_to_string(path)?;
    Ok(serde_yaml_ng::from_str(&content)?)
}

/// Initializes a new Git-friendly Radome workspace directory structure on disk.
pub fn init_workspace_dir(root: &Path, name: &str) -> Result<WorkspaceConfig, CoreError> {
    let meta_dir = root.join(WORKSPACE_META_DIR);
    fs::create_dir_all(&meta_dir)?;
    fs::create_dir_all(root.join("environments"))?;
    fs::create_dir_all(root.join("collections"))?;
    fs::create_dir_all(root.join("specs"))?;

    let config = WorkspaceConfig::new(name);
    write_yaml_lf(&meta_dir.join("workspace.yaml"), &config)?;

    let base_env = EnvironmentFile::new("base");
    write_yaml_lf(&root.join("environments").join("base.yaml"), &base_env)?;

    Ok(config)
}

/// Search hit returned by SQLite FTS5 incremental search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub request_id: String,
    pub workspace_id: String,
    pub name: String,
    pub url_or_endpoint: String,
    pub method_or_protocol: String,
}

/// Summary row recorded in local SQLite execution history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionHistoryRecord {
    pub execution_id: String,
    pub workspace_id: String,
    pub request_id: String,
    pub protocol: String,
    pub executed_at_ms: i64,
    pub status_code: Option<i64>,
    pub duration_total_ms: f64,
    pub timing_breakdown_json: String,
    pub headers_json: String,
    pub body_size_bytes: i64,
    pub body_inline: Option<Vec<u8>>,
    pub body_blob_path: Option<String>,
    pub body_sha256: Option<String>,
}

/// Local SQLite index (WAL mode + FTS5 search + execution history).
pub struct LocalIndexDb {
    conn: Connection,
}

impl std::fmt::Debug for LocalIndexDb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalIndexDb").finish_non_exhaustive()
    }
}

impl LocalIndexDb {
    /// Opens or creates a persistent SQLite index database at `path`.
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    /// Opens an in-memory SQLite index database (useful for tests).
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<(), CoreError> {
        self.conn.execute_batch(
            r"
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
            ",
        )?;
        Ok(())
    }

    /// Atomically indexes or replaces a request entry in the FTS5 table inside a SQLite transaction.
    pub fn index_request(&self, workspace_id: &str, req: &RequestSpec) -> Result<(), CoreError> {
        let (method_or_proto, endpoint) = req.http.as_ref().map_or_else(
            || (format!("{:?}", req.protocol).to_lowercase(), String::new()),
            |http| (http.method.clone(), http.url.clone()),
        );
        let tags = req.tags.join(" ");

        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM request_search_fts WHERE request_id = ?1 AND workspace_id = ?2",
            params![req.id, workspace_id],
        )?;
        tx.execute(
            "INSERT INTO request_search_fts (request_id, workspace_id, name, url_or_endpoint, method_or_protocol, tags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                req.id,
                workspace_id,
                req.name,
                endpoint,
                method_or_proto,
                tags
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Searches indexed requests using FTS5 trigram substring matching.
    pub fn search_requests(
        &self,
        workspace_id: &str,
        query: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, CoreError> {
        let trimmed = query.trim();
        let limit_i64 = i64::try_from(limit).unwrap_or(50);

        if trimmed.chars().count() < 3 {
            let escaped = trimmed
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = format!("%{escaped}%");
            let mut stmt = self.conn.prepare(
                "SELECT request_id, workspace_id, name, url_or_endpoint, method_or_protocol
                 FROM request_search_fts
                 WHERE workspace_id = ?1
                   AND (name LIKE ?2 ESCAPE '\\' OR url_or_endpoint LIKE ?2 ESCAPE '\\' OR method_or_protocol LIKE ?2 ESCAPE '\\' OR tags LIKE ?2 ESCAPE '\\')
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![workspace_id, pattern, limit_i64], map_search_hit)?;
            return rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from);
        }

        let escaped = format!("\"{}\"", trimmed.replace('"', "\"\""));
        let mut stmt = self.conn.prepare(
            "SELECT request_id, workspace_id, name, url_or_endpoint, method_or_protocol
             FROM request_search_fts
             WHERE workspace_id = ?1 AND request_search_fts MATCH ?2
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![workspace_id, escaped, limit_i64], map_search_hit)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Inserts an execution history record.
    pub fn record_execution(&self, rec: &ExecutionHistoryRecord) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO execution_history (
                execution_id, workspace_id, request_id, protocol, executed_at_ms,
                status_code, duration_total_ms, timing_breakdown_json, headers_json,
                body_size_bytes, body_inline, body_blob_path, body_sha256
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                rec.execution_id,
                rec.workspace_id,
                rec.request_id,
                rec.protocol,
                rec.executed_at_ms,
                rec.status_code,
                rec.duration_total_ms,
                rec.timing_breakdown_json,
                rec.headers_json,
                rec.body_size_bytes,
                rec.body_inline,
                rec.body_blob_path,
                rec.body_sha256
            ],
        )?;
        Ok(())
    }

    /// Lists recent execution IDs for a request in reverse chronological order.
    pub fn recent_execution_ids(
        &self,
        workspace_id: &str,
        request_id: &str,
        limit: usize,
    ) -> Result<Vec<String>, CoreError> {
        let limit_i64 = i64::try_from(limit).unwrap_or(20);
        let mut stmt = self.conn.prepare(
            "SELECT execution_id FROM execution_history
             WHERE workspace_id = ?1 AND request_id = ?2
             ORDER BY executed_at_ms DESC, execution_id DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![workspace_id, request_id, limit_i64], |r| r.get(0))?;
        rows.collect::<Result<Vec<String>, _>>()
            .map_err(CoreError::from)
    }
}

fn map_search_hit(row: &rusqlite::Row<'_>) -> rusqlite::Result<SearchHit> {
    Ok(SearchHit {
        request_id: row.get(0)?,
        workspace_id: row.get(1)?,
        name: row.get(2)?,
        url_or_endpoint: row.get(3)?,
        method_or_protocol: row.get(4)?,
    })
}

/// Computes the default local data directory path for Radome.
pub fn default_local_data_dir(base_dir: &Path) -> PathBuf {
    base_dir.join("radome")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_yaml_uses_lf_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = init_workspace_dir(dir.path(), "Demo Workspace").unwrap();
        assert_eq!(cfg.ai_policy, WorkspaceAiPolicy::Disabled);

        let yaml_path = dir.path().join(".radome").join("workspace.yaml");
        let raw = fs::read(&yaml_path).unwrap();
        assert!(!raw.contains(&b'\r'), "YAML must use LF line endings only");

        let loaded: WorkspaceConfig = read_yaml(&yaml_path).unwrap();
        assert_eq!(loaded, cfg);
    }

    #[test]
    fn environment_stack_precedence_and_template_rendering() {
        let mut stack = EnvironmentStack::default();
        stack
            .global
            .insert("BASE_URL".to_owned(), "https://global.example".to_owned());
        stack
            .workspace_base
            .insert("BASE_URL".to_owned(), "https://base.example".to_owned());
        stack
            .sub_environment
            .insert("BASE_URL".to_owned(), "https://staging.example".to_owned());
        stack
            .runtime_ephemeral
            .insert("USER_ID".to_owned(), "42".to_owned());

        let rendered = stack
            .render_template("{{ env.BASE_URL }}/users/{{ env.USER_ID }}?k={{ secret.API_KEY }}")
            .unwrap();
        assert_eq!(
            rendered,
            "https://staging.example/users/42?k={{ secret.API_KEY }}"
        );
    }

    #[test]
    fn sqlite_fts5_search_and_history() {
        let db = LocalIndexDb::open_in_memory().unwrap();
        let mut req = RequestSpec::new_http(
            "Get Current User Profile",
            "GET",
            "{{ env.BASE_URL }}/v1/users/me",
        );
        req.tags = vec!["users".to_owned(), "profile".to_owned()];

        db.index_request("ws_1", &req).unwrap();

        let hits = db.search_requests("ws_1", "Profile", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].request_id, req.id);

        let rec = ExecutionHistoryRecord {
            execution_id: format!("exec_{}", Ulid::new()),
            workspace_id: "ws_1".to_owned(),
            request_id: req.id.clone(),
            protocol: "http".to_owned(),
            executed_at_ms: 1_700_000_000_000,
            status_code: Some(200),
            duration_total_ms: 42.5,
            timing_breakdown_json: "{}".to_owned(),
            headers_json: "[]".to_owned(),
            body_size_bytes: 128,
            body_inline: Some(b"{}".to_vec()),
            body_blob_path: None,
            body_sha256: Some("abc".to_owned()),
        };
        db.record_execution(&rec).unwrap();

        let recent = db.recent_execution_ids("ws_1", &req.id, 5).unwrap();
        assert_eq!(recent, vec![rec.execution_id]);
    }

    #[test]
    fn search_like_short_query_escapes_wildcards() {
        let db = LocalIndexDb::open_in_memory().unwrap();
        let mut percent = RequestSpec::new_http("50% off", "GET", "https://example.test/pct");
        percent.id = "req_percent".to_owned();
        let mut plain =
            RequestSpec::new_http("ordinary endpoint", "POST", "https://example.test/plain");
        plain.id = "req_plain".to_owned();
        let mut underscore =
            RequestSpec::new_http("a_b request", "DELETE", "https://example.test/snake");
        underscore.id = "req_underscore".to_owned();

        db.index_request("ws_like", &percent).unwrap();
        db.index_request("ws_like", &plain).unwrap();
        db.index_request("ws_like", &underscore).unwrap();

        // "%" would act as a LIKE wildcard matching every row if not escaped.
        let hits = db.search_requests("ws_like", "%", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].request_id, "req_percent");

        // "_" would match any single character if not escaped.
        let hits = db.search_requests("ws_like", "_", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].request_id, "req_underscore");

        // Two-character query still takes the short-query LIKE branch.
        let hits = db.search_requests("ws_like", "0%", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].request_id, "req_percent");

        // A literal backslash must not corrupt the ESCAPE clause or match anything here.
        let hits = db.search_requests("ws_like", "\\", 10).unwrap();
        assert_eq!(hits, Vec::<SearchHit>::new());
    }

    #[test]
    fn search_like_short_multibyte_query_matches() {
        let db = LocalIndexDb::open_in_memory().unwrap();
        let mut req =
            RequestSpec::new_http("認証エンドポイント", "POST", "https://example.test/auth");
        req.id = "req_ja_auth".to_owned();
        db.index_request("ws_ja", &req).unwrap();

        // Two Japanese characters are 6 bytes but fewer than 3 characters, so the
        // query must take the LIKE branch instead of the FTS5 trigram MATCH path.
        let hits = db.search_requests("ws_ja", "認証", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].request_id, "req_ja_auth");

        // Three or more characters continue to use the FTS5 trigram path.
        let hits = db.search_requests("ws_ja", "認証エ", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].request_id, "req_ja_auth");
    }

    #[test]
    fn render_template_unresolved_variable_errors() {
        let mut stack = EnvironmentStack::default();
        stack
            .workspace_base
            .insert("BASE_URL".to_owned(), "https://base.example".to_owned());
        let err = stack
            .render_template("{{ env.BASE_URL }}/{{ env.MISSING }}")
            .unwrap_err();
        assert!(matches!(
            err,
            CoreError::UnresolvedVariable(ref key) if key == "MISSING"
        ));
    }

    #[test]
    fn render_template_preserves_non_env_and_unclosed_braces() {
        let mut stack = EnvironmentStack::default();
        stack
            .workspace_base
            .insert("API".to_owned(), "v1".to_owned());
        assert_eq!(
            stack
                .render_template(
                    "{{ secret.API_KEY }}|{{ chain('login', '$.token') }}|{{ env.API }}"
                )
                .unwrap(),
            "{{ secret.API_KEY }}|{{ chain('login', '$.token') }}|v1"
        );
        assert_eq!(
            stack.render_template("prefix {{ env.API").unwrap(),
            "prefix {{ env.API"
        );
        assert_eq!(
            stack.render_template("no placeholders").unwrap(),
            "no placeholders"
        );
    }

    #[test]
    fn render_template_no_recursive_reexpansion() {
        let mut stack = EnvironmentStack::default();
        stack
            .workspace_base
            .insert("A".to_owned(), "{{ env.B }}".to_owned());
        stack
            .workspace_base
            .insert("B".to_owned(), "should-not-appear".to_owned());
        let rendered = stack.render_template("x={{ env.A }}").unwrap();
        assert_eq!(rendered, "x={{ env.B }}");
        assert!(!rendered.contains("should-not-appear"));
    }

    #[test]
    fn render_template_repeated_and_adjacent_placeholders() {
        let mut stack = EnvironmentStack::default();
        stack
            .runtime_ephemeral
            .insert("HOST".to_owned(), "api.example".to_owned());
        stack
            .runtime_ephemeral
            .insert("PORT".to_owned(), "8443".to_owned());
        assert_eq!(
            stack
                .render_template("{{ env.HOST }}{{ env.PORT }}")
                .unwrap(),
            "api.example8443"
        );
        assert_eq!(
            stack
                .render_template("{{ env.HOST }}/a/{{ env.HOST }}/{{ env.PORT }}")
                .unwrap(),
            "api.example/a/api.example/8443"
        );
    }

    #[test]
    fn normalize_posix_rel_path_cases() {
        let joined = PathBuf::from("a").join("b").join("c.req.yaml");
        assert_eq!(normalize_posix_rel_path(&joined).unwrap(), "a/b/c.req.yaml");
        assert_eq!(normalize_posix_rel_path(Path::new("")).unwrap(), "");
        assert_eq!(
            normalize_posix_rel_path(Path::new("collections/users/01_login.req.yaml")).unwrap(),
            "collections/users/01_login.req.yaml"
        );
        assert!(matches!(
            normalize_posix_rel_path(Path::new("/etc/passwd")),
            Err(CoreError::InvalidPath(_))
        ));
        assert!(matches!(
            normalize_posix_rel_path(Path::new(r"\etc\passwd")),
            Err(CoreError::InvalidPath(_))
        ));
        assert_eq!(
            normalize_posix_rel_path(Path::new("./collections/./a.req.yaml")).unwrap(),
            "collections/a.req.yaml"
        );
    }

    #[test]
    fn normalize_posix_rel_path_rejects_traversal_and_windows_prefixes() {
        for bad in [
            "../secrets.yaml",
            "collections/../../etc/passwd",
            "..",
            r"..\secrets.yaml",
            r"collections\..\..\secret",
        ] {
            let err = normalize_posix_rel_path(Path::new(bad)).unwrap_err();
            assert!(
                matches!(err, CoreError::PathTraversal(_)),
                "expected PathTraversal for {bad:?}, got {err:?}"
            );
        }
        // Absolute paths and Windows drive/UNC prefixes are rejected with
        // PathTraversal on Unix-like platforms, while Windows parses them as
        // absolute/prefix paths and reports InvalidPath. Both must be errors.
        for bad in [
            r"C:\Windows\System32",
            "D:relative.yaml",
            r"\\server\share\file.yaml",
        ] {
            let err = normalize_posix_rel_path(Path::new(bad)).unwrap_err();
            assert!(
                matches!(err, CoreError::PathTraversal(_) | CoreError::InvalidPath(_)),
                "expected traversal/absolute-path rejection for {bad:?}, got {err:?}"
            );
        }
    }

    #[test]
    fn write_yaml_lf_is_atomic_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("atomic.req.yaml");
        let spec1 = RequestSpec::new_http("First", "GET", "https://example.test/1");
        write_yaml_lf(&path, &spec1).unwrap();
        let spec2 = RequestSpec::new_http("Second", "POST", "https://example.test/2");
        write_yaml_lf(&path, &spec2).unwrap();

        let loaded: RequestSpec = read_yaml(&path).unwrap();
        assert_eq!(loaded, spec2);

        let leftovers: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert_eq!(leftovers, Vec::<String>::new());
    }

    #[test]
    fn yaml_lf_normalizes_crlf_and_roundtrips() {
        let value = serde_json::json!({
            "body": "line1\r\nline2\rline3",
            "name": "CRLF payload",
        });
        let yaml = to_yaml_lf(&value).unwrap();
        assert!(!yaml.contains('\r'), "YAML output must not contain raw CR");
        assert!(yaml.ends_with('\n'));
        let parsed: serde_json::Value = serde_yaml_ng::from_str(&yaml).unwrap();
        assert_eq!(parsed, value);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crlf.req.yaml");
        let mut spec = RequestSpec::new_http("CRLF body", "POST", "https://example.test/upload");
        if let Some(http) = spec.http.as_mut() {
            http.body = Some("line1\r\nline2\rline3".to_owned());
        }
        write_yaml_lf(&path, &spec).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains('\r'));
        assert!(raw.ends_with('\n'));
        let loaded: RequestSpec = read_yaml(&path).unwrap();
        assert_eq!(loaded, spec);
    }

    #[test]
    fn sqlite_reindex_updates_and_workspace_isolation() {
        let db = LocalIndexDb::open_in_memory().unwrap();
        let mut req =
            RequestSpec::new_http("Old Searchable Name", "GET", "https://example.test/old");
        db.index_request("ws_a", &req).unwrap();
        db.index_request("ws_b", &req).unwrap();
        assert_eq!(
            db.search_requests("ws_a", "Searchable", 10).unwrap().len(),
            1
        );

        req.name = "Renamed Endpoint".to_owned();
        req.http.as_mut().unwrap().url = "https://example.test/new".to_owned();
        db.index_request("ws_a", &req).unwrap();
        assert_eq!(
            db.search_requests("ws_a", "Old Search", 10).unwrap(),
            Vec::<SearchHit>::new()
        );
        let hits = db.search_requests("ws_a", "Renamed", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].request_id, req.id);
        assert_eq!(hits[0].name, "Renamed Endpoint");

        assert_eq!(
            db.search_requests("ws_b", "Renamed", 10).unwrap(),
            Vec::<SearchHit>::new()
        );
        let hits_b = db.search_requests("ws_b", "Searchable", 10).unwrap();
        assert_eq!(hits_b.len(), 1);
        assert_eq!(hits_b[0].workspace_id, "ws_b");
        assert_eq!(
            db.search_requests("ws_c", "Renamed", 10).unwrap(),
            Vec::<SearchHit>::new()
        );
    }

    #[test]
    fn recent_execution_ids_ordering_and_limit() {
        let db = LocalIndexDb::open_in_memory().unwrap();
        let make_rec = |execution_id: &str, workspace: &str, request: &str, executed_at_ms: i64| {
            ExecutionHistoryRecord {
                execution_id: execution_id.to_owned(),
                workspace_id: workspace.to_owned(),
                request_id: request.to_owned(),
                protocol: "http".to_owned(),
                executed_at_ms,
                status_code: Some(200),
                duration_total_ms: 1.0,
                timing_breakdown_json: "{}".to_owned(),
                headers_json: "[]".to_owned(),
                body_size_bytes: 0,
                body_inline: None,
                body_blob_path: None,
                body_sha256: None,
            }
        };

        db.record_execution(&make_rec("exec_b", "ws1", "req1", 1_000))
            .unwrap();
        db.record_execution(&make_rec("exec_a", "ws1", "req1", 1_000))
            .unwrap();
        db.record_execution(&make_rec("exec_c", "ws1", "req1", 2_000))
            .unwrap();
        db.record_execution(&make_rec("exec_d", "ws1", "req1", 3_000))
            .unwrap();
        db.record_execution(&make_rec("exec_other_req", "ws1", "req2", 9_000))
            .unwrap();
        db.record_execution(&make_rec("exec_other_ws", "ws2", "req1", 9_500))
            .unwrap();

        let all = db.recent_execution_ids("ws1", "req1", 10).unwrap();
        assert_eq!(all, vec!["exec_d", "exec_c", "exec_b", "exec_a"]);
        let limited = db.recent_execution_ids("ws1", "req1", 2).unwrap();
        assert_eq!(limited, vec!["exec_d", "exec_c"]);
        assert_eq!(
            db.recent_execution_ids("ws1", "req1", 0).unwrap(),
            Vec::<String>::new()
        );
    }
}
