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
    FOLDER_META_FILENAME, FolderAuthConfig, FolderInheritance, FolderSpec, LoadedWorkspaceRequest,
    load_workspace_requests, resolve_folder_inheritance,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl WorkspaceConfig {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: format!("ws_{}", Ulid::new()),
            name: name.into(),
            ai_policy: WorkspaceAiPolicy::Disabled,
            description: None,
        }
    }
}

/// Starter template used when initializing a new Radome workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceTemplate {
    #[default]
    Empty,
    Rest,
    Graphql,
    Sandbox,
}

impl WorkspaceTemplate {
    /// Parses a template name (`empty`, `rest`, `graphql`, `sandbox`).
    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "empty" => Ok(Self::Empty),
            "rest" => Ok(Self::Rest),
            "graphql" => Ok(Self::Graphql),
            "sandbox" => Ok(Self::Sandbox),
            other => Err(CoreError::InvalidPath(format!(
                "unsupported workspace template `{other}` (expected empty, rest, graphql, or sandbox)"
            ))),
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

/// Key-value query parameter entry persisted in a request definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryParamItem {
    pub name: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Key-value URL-encoded form field persisted in a request definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormFieldItem {
    pub name: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Persisted multipart field metadata (never stores raw large base64 payloads).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MultipartFieldSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Returns `true` when `value` is a pure template expression (e.g. `{{ secret.API_KEY }}`,
/// `Bearer {{ secret.TOKEN }}`, `{{ env.USER }}:{{ secret.PASS }}`), a `$secret:<KEY>`
/// reference, or (only for explicit `*_ref` fields) an uppercase vault key identifier.
///
/// Rejects mixed plaintext + template values such as `"sk_live_REAL_{{ env.X }}"` or
/// `"{{ }}raw_secret"` so plaintext credentials can never slip into Git-tracked YAML.
pub fn is_safe_persisted_secret_ref(value: &str, allow_vault_key_name: bool) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(secret_key) = trimmed.strip_prefix("$secret:") {
        let key = secret_key.trim();
        return !key.is_empty()
            && key.len() <= 128
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    }
    if is_pure_template_secret_ref(trimmed) {
        return true;
    }
    allow_vault_key_name
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

fn is_pure_template_secret_ref(input: &str) -> bool {
    let mut rest = input.trim();
    // Allow an optional well-known auth scheme prefix followed by whitespace before templates.
    for prefix in ["bearer ", "basic ", "token ", "apikey ", "digest ", "hawk "] {
        if rest.len() > prefix.len()
            && rest
                .get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        {
            rest = rest[prefix.len()..].trim_start();
            break;
        }
    }
    let mut saw_placeholder = false;
    while !rest.is_empty() {
        if let Some(after_open) = rest.strip_prefix("{{") {
            let Some(close_idx) = after_open.find("}}") else {
                return false;
            };
            let expr = after_open[..close_idx].trim();
            if expr.is_empty() || expr.contains("{{") {
                return false;
            }
            saw_placeholder = true;
            rest = &after_open[close_idx + 2..];
        } else {
            // Only whitespace or `:` (e.g. `{{ env.USER }}:{{ secret.PASS }}`) allowed between placeholders.
            let Some(ch) = rest.chars().next() else {
                break;
            };
            if ch.is_whitespace() || ch == ':' {
                rest = &rest[ch.len_utf8()..];
            } else {
                return false;
            }
        }
    }
    saw_placeholder
}

fn sanitize_secret_opt(opt: Option<&str>, allow_vault_key_name: bool) -> Option<String> {
    opt.map(str::trim)
        .filter(|val| is_safe_persisted_secret_ref(val, allow_vault_key_name))
        .map(ToOwned::to_owned)
}

/// Request-level authentication configuration persisted in `.req.yaml`.
///
/// Secret-bearing fields are sanitized on save so plaintext credentials are never
/// written to Git-tracked YAML while `{{ secret.* }}` and `{{ env.* }}` references
/// are preserved verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RequestAuthSpec {
    #[serde(rename = "type", default)]
    pub auth_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hawk_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hawk_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hawk_algorithm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hawk_ext: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hawk_include_payload_hash: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_grant_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_auth_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_redirect_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_access_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_access_key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_secret_key_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_session_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aws_service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gcp_service_account_email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gcp_audience: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gcp_scopes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gcp_private_key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gcp_signing_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gcp_private_key_ref: Option<String>,
}

impl RequestAuthSpec {
    /// Returns a copy safe for persisting to Git-tracked `.req.yaml` files:
    /// all secret fields drop raw plaintext values while preserving `{{ secret.* }}` /
    /// `{{ env.* }}` / `$secret:*` references.
    #[must_use]
    pub fn sanitized_for_persistence(&self) -> Self {
        Self {
            auth_type: self.auth_type.trim().to_ascii_lowercase(),
            token: sanitize_secret_opt(self.token.as_deref(), false),
            username: self.username.clone(),
            password: sanitize_secret_opt(self.password.as_deref(), false),
            realm: self.realm.clone(),
            hawk_id: self.hawk_id.clone(),
            hawk_key: sanitize_secret_opt(self.hawk_key.as_deref(), false),
            hawk_algorithm: self.hawk_algorithm.clone(),
            hawk_ext: self.hawk_ext.clone(),
            hawk_include_payload_hash: self.hawk_include_payload_hash,
            api_key_name: self.api_key_name.clone(),
            api_key_value: sanitize_secret_opt(self.api_key_value.as_deref(), false),
            api_key_in: self.api_key_in.clone(),
            oauth_grant_type: self.oauth_grant_type.clone(),
            oauth_auth_url: self.oauth_auth_url.clone(),
            oauth_token_url: self.oauth_token_url.clone(),
            oauth_client_id: self.oauth_client_id.clone(),
            oauth_client_secret: sanitize_secret_opt(self.oauth_client_secret.as_deref(), false),
            oauth_scope: self.oauth_scope.clone(),
            oauth_redirect_uri: self.oauth_redirect_uri.clone(),
            oauth_refresh_token: sanitize_secret_opt(self.oauth_refresh_token.as_deref(), false),
            oauth_access_token: sanitize_secret_opt(self.oauth_access_token.as_deref(), false),
            aws_access_key_id: self.aws_access_key_id.clone(),
            aws_secret_key_ref: sanitize_secret_opt(self.aws_secret_key_ref.as_deref(), true),
            aws_session_token: sanitize_secret_opt(self.aws_session_token.as_deref(), false),
            aws_region: self.aws_region.clone(),
            aws_service: self.aws_service.clone(),
            gcp_service_account_email: self.gcp_service_account_email.clone(),
            gcp_audience: self.gcp_audience.clone(),
            gcp_scopes: self.gcp_scopes.clone(),
            gcp_private_key_id: self.gcp_private_key_id.clone(),
            gcp_signing_secret: sanitize_secret_opt(self.gcp_signing_secret.as_deref(), false),
            gcp_private_key_ref: sanitize_secret_opt(self.gcp_private_key_ref.as_deref(), true),
        }
    }
}

fn deserialize_scalar_to_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match val {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(s)) => s,
        Some(other) => other.to_string(),
    })
}

/// Declarative response assertion persisted in `.req.yaml`.
///
/// Backward-compatible with both UI assertions (`target`/`expression`/`operator`/`expected`)
/// and legacy CLI assertions (`target: status_eq`, `expected: 200`, `path: "$.token"`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RequestAssertionSpec {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub target: String,
    #[serde(default, alias = "path")]
    pub expression: String,
    #[serde(default)]
    pub operator: String,
    #[serde(default, deserialize_with = "deserialize_scalar_to_string")]
    pub expected: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Response-chaining variable extraction rule persisted in `.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChainRuleSpec {
    #[serde(default)]
    pub id: String,
    pub variable_name: String,
    #[serde(default)]
    pub source_request_id: String,
    pub json_path: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Per-request execution settings persisted in `.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RequestSettingsSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_redirects: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_cookie_jar: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_skip_verify_host: Option<String>,
}

/// Saved response example persisted inside `.req.yaml` and usable as a mock route source.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SavedResponseExample {
    pub id: String,
    pub name: String,
    pub status: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

/// GraphQL protocol configuration persisted in `.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GraphqlSpec {
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub variables_json: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<HeaderItem>,
}

/// gRPC protocol configuration persisted in `.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GrpcSpec {
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub proto_path: String,
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub stream_mode: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub metadata: Vec<HeaderItem>,
    #[serde(default)]
    pub payload_json: String,
}

/// WebSocket protocol configuration persisted in `.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WebsocketSpec {
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<HeaderItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subprotocols: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_message: Option<String>,
}

/// Server-Sent Events protocol configuration persisted in `.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SseSpec {
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<HeaderItem>,
}

/// Model Context Protocol (MCP) configuration persisted in `.req.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct McpSpec {
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub query_params: Vec<QueryParamItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form_fields: Vec<FormFieldItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multipart_fields: Vec<MultipartFieldSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_content_type: Option<String>,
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
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<RequestAuthSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<HttpSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assertions: Vec<RequestAssertionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_script: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_script: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chain_rules: Vec<ChainRuleSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<RequestSettingsSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<SavedResponseExample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphql: Option<GraphqlSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grpc: Option<GrpcSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub websocket: Option<WebsocketSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sse: Option<SseSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpSpec>,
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
            description: None,
            auth: None,
            http: Some(HttpSpec {
                method: method.into(),
                url: url.into(),
                headers: Vec::new(),
                body: None,
                body_mode: None,
                query_params: Vec::new(),
                form_fields: Vec::new(),
                multipart_fields: Vec::new(),
                binary_file_path: None,
                binary_file_name: None,
                binary_content_type: None,
            }),
            assertions: Vec::new(),
            pre_script: None,
            post_script: None,
            chain_rules: Vec::new(),
            settings: None,
            examples: Vec::new(),
            graphql: None,
            grpc: None,
            websocket: None,
            sse: None,
            mcp: None,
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
    let mut still_exists = true;
    for segment in normalized.split('/') {
        joined.push(segment);
        if !still_exists {
            continue;
        }
        match fs::symlink_metadata(&joined) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(CoreError::PathTraversal(format!(
                        "{normalized} (symlink component)"
                    )));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => still_exists = false,
            Err(err) => return Err(CoreError::Io(err)),
        }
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
    init_workspace_dir_with_template(root, name, WorkspaceTemplate::Empty)
}

/// Initializes a new Git-friendly Radome workspace directory structure on disk,
/// optionally seeding starter requests and environments from `template`.
#[allow(clippy::too_many_lines)]
pub fn init_workspace_dir_with_template(
    root: &Path,
    name: &str,
    template: WorkspaceTemplate,
) -> Result<WorkspaceConfig, CoreError> {
    let meta_dir = root.join(WORKSPACE_META_DIR);
    fs::create_dir_all(&meta_dir)?;
    fs::create_dir_all(root.join("environments"))?;
    fs::create_dir_all(root.join("collections"))?;
    fs::create_dir_all(root.join("specs"))?;

    let config = WorkspaceConfig::new(name);
    write_yaml_lf(&meta_dir.join("workspace.yaml"), &config)?;

    let mut base_env = EnvironmentFile::new("base");
    match template {
        WorkspaceTemplate::Empty => {
            write_yaml_lf(&root.join("environments").join("base.yaml"), &base_env)?;
        }
        WorkspaceTemplate::Rest => {
            base_env
                .variables
                .insert("BASE_URL".to_owned(), "https://httpbin.org".to_owned());
            write_yaml_lf(&root.join("environments").join("base.yaml"), &base_env)?;

            let mut sandbox_env = EnvironmentFile::new("sandbox");
            sandbox_env
                .variables
                .insert("BASE_URL".to_owned(), "http://127.0.0.1:4010".to_owned());
            write_yaml_lf(
                &root.join("environments").join("sandbox.yaml"),
                &sandbox_env,
            )?;

            let mut prod_env = EnvironmentFile::new("production");
            prod_env.is_production = true;
            prod_env
                .variables
                .insert("BASE_URL".to_owned(), "https://api.example.com".to_owned());
            write_yaml_lf(
                &root.join("environments").join("production.yaml"),
                &prod_env,
            )?;

            let starter_dir = root.join("collections").join("starter");
            fs::create_dir_all(&starter_dir)?;
            let folder = FolderSpec {
                schema_version: SCHEMA_VERSION,
                name: "REST Starter".to_owned(),
                sort_order: 1,
                headers: vec![HeaderItem {
                    name: "Accept".to_owned(),
                    value: "application/json".to_owned(),
                    enabled: true,
                }],
                auth: None,
                variables: BTreeMap::from([("API_VERSION".to_owned(), "v1".to_owned())]),
            };
            write_yaml_lf(&starter_dir.join(FOLDER_META_FILENAME), &folder)?;

            let mut get_req =
                RequestSpec::new_http("Health Check", "GET", "{{ env.BASE_URL }}/get");
            get_req.sort_order = 1;
            get_req.description = Some("Starter GET request using workspace BASE_URL.".to_owned());
            get_req.assertions = vec![RequestAssertionSpec {
                id: format!("asrt_{}", Ulid::new()),
                target: "status".to_owned(),
                expression: String::new(),
                operator: "eq".to_owned(),
                expected: "200".to_owned(),
                enabled: true,
            }];
            write_yaml_lf(&starter_dir.join("01_health_check.req.yaml"), &get_req)?;

            let mut post_req =
                RequestSpec::new_http("Create Resource", "POST", "{{ env.BASE_URL }}/post");
            post_req.sort_order = 2;
            post_req.description = Some("Starter JSON POST request.".to_owned());
            if let Some(http) = post_req.http.as_mut() {
                http.body_mode = Some("json".to_owned());
                http.body = Some("{\n  \"hello\": \"radome\"\n}".to_owned());
            }
            write_yaml_lf(&starter_dir.join("02_create_resource.req.yaml"), &post_req)?;
        }
        WorkspaceTemplate::Graphql => {
            base_env.variables.insert(
                "GRAPHQL_ENDPOINT".to_owned(),
                "http://127.0.0.1:4010/graphql".to_owned(),
            );
            write_yaml_lf(&root.join("environments").join("base.yaml"), &base_env)?;

            let mut sandbox_env = EnvironmentFile::new("sandbox");
            sandbox_env.variables.insert(
                "GRAPHQL_ENDPOINT".to_owned(),
                "http://127.0.0.1:4010/graphql".to_owned(),
            );
            write_yaml_lf(
                &root.join("environments").join("sandbox.yaml"),
                &sandbox_env,
            )?;

            let mut prod_env = EnvironmentFile::new("production");
            prod_env.is_production = true;
            prod_env.variables.insert(
                "GRAPHQL_ENDPOINT".to_owned(),
                "https://api.example.com/graphql".to_owned(),
            );
            write_yaml_lf(
                &root.join("environments").join("production.yaml"),
                &prod_env,
            )?;

            let gql_dir = root.join("collections").join("graphql");
            fs::create_dir_all(&gql_dir)?;
            let folder = FolderSpec {
                schema_version: SCHEMA_VERSION,
                name: "GraphQL".to_owned(),
                sort_order: 1,
                headers: vec![HeaderItem {
                    name: "Content-Type".to_owned(),
                    value: "application/json".to_owned(),
                    enabled: true,
                }],
                auth: None,
                variables: BTreeMap::new(),
            };
            write_yaml_lf(&gql_dir.join(FOLDER_META_FILENAME), &folder)?;

            let mut gql_req =
                RequestSpec::new_http("Introspect Schema", "POST", "{{ env.GRAPHQL_ENDPOINT }}");
            gql_req.protocol = ProtocolKind::Graphql;
            gql_req.sort_order = 1;
            gql_req.description = Some("Starter GraphQL query.".to_owned());
            gql_req.graphql = Some(GraphqlSpec {
                endpoint: "{{ env.GRAPHQL_ENDPOINT }}".to_owned(),
                query: "query HealthQuery {\n  __typename\n}".to_owned(),
                variables_json: "{}".to_owned(),
                operation_name: Some("HealthQuery".to_owned()),
                headers: Vec::new(),
            });
            write_yaml_lf(&gql_dir.join("01_health_query.req.yaml"), &gql_req)?;
        }
        WorkspaceTemplate::Sandbox => {
            base_env
                .variables
                .insert("BASE_URL".to_owned(), "http://127.0.0.1:4010".to_owned());
            base_env
                .variables
                .insert("WS_URL".to_owned(), "ws://127.0.0.1:4010/ws".to_owned());
            write_yaml_lf(&root.join("environments").join("base.yaml"), &base_env)?;

            let mut sandbox_env = EnvironmentFile::new("sandbox");
            sandbox_env
                .variables
                .insert("BASE_URL".to_owned(), "http://127.0.0.1:4010".to_owned());
            write_yaml_lf(
                &root.join("environments").join("sandbox.yaml"),
                &sandbox_env,
            )?;

            let mut prod_env = EnvironmentFile::new("production");
            prod_env.is_production = true;
            prod_env
                .variables
                .insert("BASE_URL".to_owned(), "https://api.example.com".to_owned());
            write_yaml_lf(
                &root.join("environments").join("production.yaml"),
                &prod_env,
            )?;

            let sandbox_dir = root.join("collections").join("sandbox");
            fs::create_dir_all(&sandbox_dir)?;
            let folder = FolderSpec {
                schema_version: SCHEMA_VERSION,
                name: "Local Sandbox".to_owned(),
                sort_order: 1,
                headers: vec![HeaderItem {
                    name: "X-Radome-Workspace".to_owned(),
                    value: name.to_owned(),
                    enabled: true,
                }],
                auth: Some(FolderAuthConfig {
                    scheme: "bearer".to_owned(),
                    params: BTreeMap::from([(
                        "token".to_owned(),
                        "{{ secret.DEMO_API_KEY }}".to_owned(),
                    )]),
                }),
                variables: BTreeMap::from([("ENV_TIER".to_owned(), "sandbox".to_owned())]),
            };
            write_yaml_lf(&sandbox_dir.join(FOLDER_META_FILENAME), &folder)?;

            let mut echo_req =
                RequestSpec::new_http("Echo Request", "POST", "{{ env.BASE_URL }}/echo");
            echo_req.sort_order = 1;
            if let Some(http) = echo_req.http.as_mut() {
                http.body_mode = Some("json".to_owned());
                http.body = Some("{\n  \"tier\": \"{{ env.ENV_TIER }}\"\n}".to_owned());
            }
            write_yaml_lf(&sandbox_dir.join("01_echo.req.yaml"), &echo_req)?;

            let mut sse_req =
                RequestSpec::new_http("Event Stream", "GET", "{{ env.BASE_URL }}/sse");
            sse_req.protocol = ProtocolKind::Sse;
            sse_req.sort_order = 2;
            sse_req.sse = Some(SseSpec {
                url: "{{ env.BASE_URL }}/sse".to_owned(),
                headers: Vec::new(),
            });
            write_yaml_lf(&sandbox_dir.join("02_sse_stream.req.yaml"), &sse_req)?;

            let mut ws_req = RequestSpec::new_http("WebSocket Echo", "GET", "{{ env.WS_URL }}");
            ws_req.protocol = ProtocolKind::Websocket;
            ws_req.sort_order = 3;
            ws_req.websocket = Some(WebsocketSpec {
                url: "{{ env.WS_URL }}".to_owned(),
                headers: Vec::new(),
                subprotocols: Vec::new(),
                initial_message: Some("{\"ping\":true}".to_owned()),
            });
            write_yaml_lf(&sandbox_dir.join("03_ws_echo.req.yaml"), &ws_req)?;
        }
    }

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

    #[test]
    #[allow(clippy::too_many_lines)]
    fn v3_request_spec_full_roundtrip_and_auth_secret_sanitization() {
        let dir = tempfile::tempdir().unwrap();
        let mut req = RequestSpec::new_http("Full V3", "POST", "{{ env.BASE_URL }}/items");
        req.description = Some("Full V3 spec persistence test".to_owned());
        req.auth = Some(
            RequestAuthSpec {
                auth_type: "bearer".to_owned(),
                token: Some("{{ secret.API_TOKEN }}".to_owned()),
                password: Some("plaintext_password_must_drop".to_owned()),
                api_key_value: Some("raw_key_must_drop".to_owned()),
                aws_secret_key_ref: Some("AWS_SECRET_KEY".to_owned()),
                ..RequestAuthSpec::default()
            }
            .sanitized_for_persistence(),
        );
        if let Some(http) = req.http.as_mut() {
            http.body_mode = Some("json".to_owned());
            http.headers.push(HeaderItem {
                name: "X-Disabled".to_owned(),
                value: "off".to_owned(),
                enabled: false,
            });
            http.query_params.push(QueryParamItem {
                name: "limit".to_owned(),
                value: "10".to_owned(),
                enabled: true,
            });
            http.multipart_fields.push(MultipartFieldSpec {
                name: "avatar".to_owned(),
                kind: Some("file".to_owned()),
                file_path: Some("/tmp/a.png".to_owned()),
                file_name: Some("a.png".to_owned()),
                enabled: true,
                ..MultipartFieldSpec::default()
            });
        }
        req.assertions.push(RequestAssertionSpec {
            id: "a1".to_owned(),
            target: "status".to_owned(),
            expression: String::new(),
            operator: "eq".to_owned(),
            expected: "200".to_owned(),
            enabled: true,
        });
        req.pre_script = Some("console.log('pre');".to_owned());
        req.post_script = Some("console.log('post');".to_owned());
        req.chain_rules.push(ChainRuleSpec {
            id: "c1".to_owned(),
            variable_name: "TOKEN".to_owned(),
            source_request_id: req.id.clone(),
            json_path: "$.token".to_owned(),
            enabled: true,
        });
        req.settings = Some(RequestSettingsSpec {
            follow_redirects: Some(false),
            max_redirects: Some(3),
            timeout_ms: Some(5_000),
            use_cookie_jar: Some(true),
            tls_skip_verify_host: Some("localhost".to_owned()),
        });
        req.examples.push(SavedResponseExample {
            id: "ex_1".to_owned(),
            name: "200 OK".to_owned(),
            status: 200,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: r#"{"ok":true}"#.to_owned(),
            content_type: Some("application/json".to_owned()),
            created_at: "2026-12-21T00:00:00Z".to_owned(),
        });

        let path = dir.path().join("v3.req.yaml");
        write_yaml_lf(&path, &req).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("plaintext_password_must_drop"));
        assert!(!raw.contains("raw_key_must_drop"));
        assert!(raw.contains("{{ secret.API_TOKEN }}"));
        assert!(raw.contains("AWS_SECRET_KEY"));

        let loaded: RequestSpec = read_yaml(&path).unwrap();
        assert_eq!(loaded, req);

        // Minimal V1 YAML still deserializes cleanly with defaults.
        let v1_yaml = "schema_version: 1\nid: req_legacy\nname: Legacy\nprotocol: http\nhttp:\n  method: GET\n  url: https://example.test\n";
        let legacy: RequestSpec = serde_yaml_ng::from_str(v1_yaml).unwrap();
        assert_eq!(legacy.id, "req_legacy");
        assert_eq!(legacy.assertions, Vec::<RequestAssertionSpec>::new());
        assert_eq!(legacy.examples, Vec::<SavedResponseExample>::new());

        // Legacy CLI assertion format (`target: status_eq`, unquoted int `expected: 200`, `path: $.token`).
        let cli_yaml = "schema_version: 1\nid: req_cli\nname: CLI\nprotocol: http\nhttp:\n  method: GET\n  url: https://example.test\nassertions:\n  - target: status_eq\n    expected: 200\n  - target: json_path_not_empty\n    path: '$.token'\n";
        let cli_spec: RequestSpec = serde_yaml_ng::from_str(cli_yaml).unwrap();
        assert_eq!(cli_spec.assertions.len(), 2);
        assert_eq!(cli_spec.assertions[0].expected, "200");
        assert_eq!(cli_spec.assertions[1].expression, "$.token");

        // Mixed plaintext + template secret strings MUST be rejected!
        assert!(!is_safe_persisted_secret_ref(
            "sk_live_REAL_{{ env.X }}",
            false
        ));
        assert!(!is_safe_persisted_secret_ref("{{ }}raw_secret", false));
        assert!(!is_safe_persisted_secret_ref(
            "{{ env.X }}trailing_secret",
            false
        ));
        assert!(!is_safe_persisted_secret_ref("MY_RAW_HAWK_KEY", false));
        assert!(is_safe_persisted_secret_ref(
            "{{ secret.API_TOKEN }}",
            false
        ));
        assert!(is_safe_persisted_secret_ref(
            "Bearer {{ secret.API_TOKEN }}",
            false
        ));
        assert!(is_safe_persisted_secret_ref("$secret:API_TOKEN", false));
        assert!(is_safe_persisted_secret_ref("AWS_SECRET_KEY", true));
    }

    #[test]
    fn workspace_templates_seed_expected_environments_and_requests() {
        for (tpl, expected_min_reqs) in [
            (WorkspaceTemplate::Rest, 2usize),
            (WorkspaceTemplate::Graphql, 1usize),
            (WorkspaceTemplate::Sandbox, 3usize),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let cfg = init_workspace_dir_with_template(dir.path(), "Tpl WS", tpl).unwrap();
            assert_eq!(cfg.name, "Tpl WS");
            assert!(dir.path().join("environments/base.yaml").is_file());
            assert!(dir.path().join("environments/sandbox.yaml").is_file());
            assert!(dir.path().join("environments/production.yaml").is_file());
            let loaded = load_workspace_requests(dir.path()).unwrap();
            assert!(loaded.len() >= expected_min_reqs);
        }
    }

    #[test]
    fn multibyte_auth_values_do_not_panic_and_raw_values_are_dropped() {
        for token in [
            "ああ",
            "日本語",
            "Bearer 日本語",
            "Basic あいう",
            "hawk ああ",
            "bearer ああ",
        ] {
            let auth = RequestAuthSpec {
                auth_type: "bearer".to_owned(),
                token: Some(token.to_owned()),
                password: Some(token.to_owned()),
                api_key_value: Some(token.to_owned()),
                oauth_access_token: Some(token.to_owned()),
                ..RequestAuthSpec::default()
            }
            .sanitized_for_persistence();
            assert_eq!(auth.token, None, "raw multibyte token `{token}` must drop");
            assert_eq!(auth.password, None);
            assert_eq!(auth.api_key_value, None);
            assert_eq!(auth.oauth_access_token, None);
        }

        let safe = RequestAuthSpec {
            auth_type: "Bearer".to_owned(),
            token: Some("Bearer {{ secret.TOKEN }}".to_owned()),
            ..RequestAuthSpec::default()
        }
        .sanitized_for_persistence();
        assert_eq!(safe.auth_type, "bearer");
        assert_eq!(safe.token.as_deref(), Some("Bearer {{ secret.TOKEN }}"));

        // `FolderAuthConfig` shares the same template-secret check and must not panic either.
        let folder_auth = workspace::FolderAuthConfig {
            scheme: "Bearer".to_owned(),
            params: BTreeMap::from([
                ("token".to_owned(), "ああ".to_owned()),
                ("access_token".to_owned(), "日本語".to_owned()),
                (
                    "refresh_token".to_owned(),
                    "Bearer {{ secret.REFRESH }}".to_owned(),
                ),
            ]),
        }
        .sanitized_for_persistence();
        assert_eq!(folder_auth.scheme, "bearer");
        assert!(!folder_auth.params.contains_key("token"));
        assert!(!folder_auth.params.contains_key("access_token"));
        assert_eq!(
            folder_auth.params.get("refresh_token").map(String::as_str),
            Some("Bearer {{ secret.REFRESH }}")
        );
    }

    #[cfg(unix)]
    #[test]
    fn resolve_workspace_rel_path_rejects_symlink_components() {
        use std::os::unix::fs::symlink;

        let root_dir = tempfile::tempdir().unwrap();
        let outside_dir = tempfile::tempdir().unwrap();
        let root = root_dir.path();
        let outside = outside_dir.path();
        fs::create_dir_all(root.join("collections")).unwrap();
        fs::write(outside.join("target.txt"), "outside").unwrap();
        fs::write(root.join("collections").join("regular.req.yaml"), "ok").unwrap();

        // Symlinked directory component must be rejected.
        symlink(outside, root.join("collections").join("link")).unwrap();
        let err = resolve_workspace_rel_path(root, "collections/link/x.req.yaml").unwrap_err();
        assert!(
            matches!(err, CoreError::PathTraversal(ref msg) if msg.contains("symlink")),
            "expected symlink PathTraversal, got {err:?}"
        );

        // Symlinked file component must be rejected.
        symlink(
            outside.join("target.txt"),
            root.join("collections").join("leak.req.yaml"),
        )
        .unwrap();
        let err = resolve_workspace_rel_path(root, "collections/leak.req.yaml").unwrap_err();
        assert!(
            matches!(err, CoreError::PathTraversal(ref msg) if msg.contains("symlink")),
            "expected symlink PathTraversal, got {err:?}"
        );

        // Regular and not-yet-existing paths keep resolving to the lexical join.
        assert_eq!(
            resolve_workspace_rel_path(root, "collections/regular.req.yaml").unwrap(),
            root.join("collections").join("regular.req.yaml")
        );
        assert_eq!(
            resolve_workspace_rel_path(root, "collections/newdir/new.req.yaml").unwrap(),
            root.join("collections").join("newdir").join("new.req.yaml")
        );

        // A workspace root that is itself a symlink path chosen by the user remains valid.
        let root_link = outside_dir.path().join("root-link");
        symlink(root, &root_link).unwrap();
        assert_eq!(
            resolve_workspace_rel_path(&root_link, "collections/regular.req.yaml").unwrap(),
            root_link.join("collections").join("regular.req.yaml")
        );
    }
}
