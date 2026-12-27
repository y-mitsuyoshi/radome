//! Cookie Jar IPC, Workspace Environments & Global Variables CRUD, Full Collection &
//! Folder CRUD (move, rename, duplicate, delete, `_folder.yaml` meta), Saved Response
//! Examples + Mock Server bridge, Data-Driven Collection Runner, and Variable Inspection Preview.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use radome_auth::{DigestCredentials, build_digest_authorization, parse_digest_challenge};
use radome_core::chain::extract_json_path;
use radome_core::cookies::StoredCookie;
use radome_core::{
    ChainRuleSpec, EnvironmentFile, EnvironmentStack, FOLDER_META_FILENAME, FolderAuthConfig,
    FolderInheritance, FolderSpec, FormFieldItem, GraphqlSpec, GrpcSpec, HeaderItem, HttpSpec,
    McpSpec, MultipartFieldSpec, ProtocolKind, QueryParamItem, RequestAssertionSpec,
    RequestAuthSpec, RequestSettingsSpec, RequestSpec, SCHEMA_VERSION, SavedResponseExample,
    SseSpec, TemplateContext, WebsocketSpec, WorkspaceAiPolicy, load_workspace_requests,
    normalize_posix_rel_path, read_yaml, resolve_folder_inheritance, resolve_workspace_rel_path,
    write_yaml_lf,
};
use radome_crypto::SecretString;
use radome_protocols::{
    HttpBody, HttpExecutionOptions, HttpRequestInput, MultipartPart, PayloadStorage,
};
use radome_script::{
    AssertionRule, ResponseSnapshot, SandboxLimits, ScriptContext, ScriptRequestContext,
    ScriptResponseContext, evaluate_assertions, execute_script,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use ulid::Ulid;
use url::Url;
use zeroize::Zeroizing;

use crate::migration::slugify_segment;
use crate::{
    AppCoreState, AuthConfigDto, CollectionNodeDto, CollectionRequestItemDto,
    MAX_REQUEST_BODY_BYTES, MockRouteConfigDto, MockServerStateDto, TlsConfigDto,
    apply_auth_config, build_tls_configs, detect_mime_type, expand_auth_config,
    folder_auth_to_auth_config_dto, is_same_origin, now_rfc3339, remove_evicted_spill_file,
    set_or_replace_header,
};

const MAX_COLLECTION_ITERATIONS: usize = 100;
const MAX_COLLECTION_DELAY_MS: u64 = 5_000;
const MAX_RUNNER_SPILLED_READ_BYTES: usize = 4 * 1024 * 1024;
const MAX_SAVED_EXAMPLES_PER_REQUEST: usize = 50;
const MAX_SAVED_EXAMPLE_BODY_BYTES: usize = 1024 * 1024;

const fn default_true_bool() -> bool {
    true
}

// ============================================================================
// DTOs
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaderItemDto {
    pub name: String,
    pub value: String,
    #[serde(default = "default_true_bool")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderAuthConfigDto {
    #[serde(default, alias = "type")]
    pub scheme: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InheritedFolderInfoDto {
    pub folder_path: String,
    pub folder_chain: Vec<String>,
    pub headers: Vec<HeaderItemDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<FolderAuthConfigDto>,
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedMultipartFieldDto {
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
    #[serde(default = "default_true_bool")]
    pub enabled: bool,
}

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestAuthDto {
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

impl std::fmt::Debug for RequestAuthDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestAuthDto")
            .field("auth_type", &self.auth_type)
            .field("has_token", &self.token.is_some())
            .field("username", &self.username)
            .field("has_password", &self.password.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestAssertionDto {
    #[serde(default)]
    pub id: String,
    pub target: String,
    #[serde(default)]
    pub expression: String,
    pub operator: String,
    #[serde(default)]
    pub expected: String,
    #[serde(default = "default_true_bool")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainRuleDto {
    #[serde(default)]
    pub id: String,
    pub variable_name: String,
    #[serde(default)]
    pub source_request_id: String,
    pub json_path: String,
    #[serde(default = "default_true_bool")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestSettingsDto {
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

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedResponseExampleDto {
    pub id: String,
    pub name: String,
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveResponseExampleInputDto {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub status: u16,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub content_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphqlSpecDto {
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub variables_json: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_name: Option<String>,
    #[serde(default)]
    pub headers: Vec<HeaderItemDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrpcSpecDto {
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
    #[serde(default)]
    pub metadata: Vec<HeaderItemDto>,
    #[serde(default)]
    pub payload_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebsocketSpecDto {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Vec<HeaderItemDto>,
    #[serde(default)]
    pub subprotocols: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SseSpecDto {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub headers: Vec<HeaderItemDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSpecDto {
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedVariableInfoDto {
    pub key: String,
    pub masked_value: String,
    pub layer: String,
    pub is_secret: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPreviewDto {
    pub resolved_url: String,
    pub masked_url: String,
    pub resolved_headers: Vec<(String, String)>,
    pub unresolved_vars: Vec<String>,
    pub is_production: bool,
    pub variables: Vec<ResolvedVariableInfoDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieEntryDto {
    #[serde(default)]
    pub id: String,
    pub domain: String,
    #[serde(default = "default_cookie_path")]
    pub path: String,
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

fn default_cookie_path() -> String {
    "/".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentFileDto {
    pub name: String,
    #[serde(default)]
    pub is_production: bool,
    #[serde(default)]
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateWorkspaceConfigArgsDto {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub ai_policy: Option<WorkspaceAiPolicy>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveFolderMetaArgsDto {
    pub relative_path: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub headers: Option<Vec<HeaderItemDto>>,
    #[serde(default)]
    pub auth: Option<FolderAuthConfigDto>,
    #[serde(default)]
    pub variables: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveWorkspaceRequestSpecDto {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub header_items: Option<Vec<HeaderItemDto>>,
    #[serde(default)]
    pub query_params: Option<Vec<HeaderItemDto>>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub body_mode: Option<String>,
    #[serde(default)]
    pub form_fields: Option<Vec<HeaderItemDto>>,
    #[serde(default)]
    pub multipart_fields: Option<Vec<PersistedMultipartFieldDto>>,
    #[serde(default)]
    pub binary_file_path: Option<String>,
    #[serde(default)]
    pub binary_file_name: Option<String>,
    #[serde(default)]
    pub binary_content_type: Option<String>,
    #[serde(default)]
    pub auth: Option<RequestAuthDto>,
    #[serde(default)]
    pub assertions: Option<Vec<RequestAssertionDto>>,
    #[serde(default)]
    pub pre_script: Option<String>,
    #[serde(default)]
    pub post_script: Option<String>,
    #[serde(default)]
    pub chain_rules: Option<Vec<ChainRuleDto>>,
    #[serde(default)]
    pub settings: Option<RequestSettingsDto>,
    #[serde(default)]
    pub examples: Option<Vec<SavedResponseExampleDto>>,
    #[serde(default)]
    pub graphql: Option<GraphqlSpecDto>,
    #[serde(default)]
    pub grpc: Option<GrpcSpecDto>,
    #[serde(default)]
    pub websocket: Option<WebsocketSpecDto>,
    #[serde(default)]
    pub sse: Option<SseSpecDto>,
    #[serde(default)]
    pub mcp: Option<McpSpecDto>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub sort_order: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCollectionOptionsDto {
    #[serde(default)]
    pub folder_path: Option<String>,
    #[serde(default)]
    pub env_name: Option<String>,
    #[serde(default)]
    pub stop_on_error: bool,
    #[serde(default)]
    pub iterations: Option<usize>,
    #[serde(default)]
    pub delay_ms: Option<u64>,
    #[serde(default)]
    pub data_csv: Option<String>,
    #[serde(default)]
    pub data_json: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRunCaseDto {
    pub id: String,
    pub name: String,
    pub relative_path: String,
    pub method: String,
    pub url: String,
    pub iteration: usize,
    pub passed: bool,
    pub status: Option<u16>,
    pub duration_ms: f64,
    pub failures: Vec<String>,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRunReportDto {
    pub folder_path: String,
    pub env_name: Option<String>,
    pub iterations: usize,
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub total_duration_ms: f64,
    pub stopped_early: bool,
    pub cases: Vec<CollectionRunCaseDto>,
    pub warnings: Vec<String>,
    pub junit_xml: String,
    pub report_json: String,
}

// ============================================================================
// Conversions between core models and IPC DTOs
// ============================================================================

fn header_item_to_dto(item: HeaderItem) -> HeaderItemDto {
    HeaderItemDto {
        name: item.name,
        value: item.value,
        enabled: item.enabled,
    }
}

fn dto_to_header_item(dto: HeaderItemDto) -> HeaderItem {
    HeaderItem {
        name: dto.name,
        value: dto.value,
        enabled: dto.enabled,
    }
}

fn folder_auth_to_dto(fa: FolderAuthConfig) -> FolderAuthConfigDto {
    FolderAuthConfigDto {
        scheme: fa.scheme,
        params: fa.params,
    }
}

fn dto_to_folder_auth(dto: FolderAuthConfigDto) -> FolderAuthConfig {
    FolderAuthConfig {
        scheme: dto.scheme,
        params: dto.params,
    }
    .sanitized_for_persistence()
}

fn request_auth_to_dto(ra: RequestAuthSpec) -> RequestAuthDto {
    RequestAuthDto {
        auth_type: ra.auth_type,
        token: ra.token,
        username: ra.username,
        password: ra.password,
        realm: ra.realm,
        hawk_id: ra.hawk_id,
        hawk_key: ra.hawk_key,
        hawk_algorithm: ra.hawk_algorithm,
        hawk_ext: ra.hawk_ext,
        hawk_include_payload_hash: ra.hawk_include_payload_hash,
        api_key_name: ra.api_key_name,
        api_key_value: ra.api_key_value,
        api_key_in: ra.api_key_in,
        oauth_grant_type: ra.oauth_grant_type,
        oauth_auth_url: ra.oauth_auth_url,
        oauth_token_url: ra.oauth_token_url,
        oauth_client_id: ra.oauth_client_id,
        oauth_client_secret: ra.oauth_client_secret,
        oauth_scope: ra.oauth_scope,
        oauth_redirect_uri: ra.oauth_redirect_uri,
        oauth_refresh_token: ra.oauth_refresh_token,
        oauth_access_token: ra.oauth_access_token,
        aws_access_key_id: ra.aws_access_key_id,
        aws_secret_key_ref: ra.aws_secret_key_ref,
        aws_session_token: ra.aws_session_token,
        aws_region: ra.aws_region,
        aws_service: ra.aws_service,
        gcp_service_account_email: ra.gcp_service_account_email,
        gcp_audience: ra.gcp_audience,
        gcp_scopes: ra.gcp_scopes,
        gcp_private_key_id: ra.gcp_private_key_id,
        gcp_signing_secret: ra.gcp_signing_secret,
        gcp_private_key_ref: ra.gcp_private_key_ref,
    }
}

fn dto_to_request_auth_sanitized(dto: RequestAuthDto) -> RequestAuthSpec {
    RequestAuthSpec {
        auth_type: dto.auth_type,
        token: dto.token,
        username: dto.username,
        password: dto.password,
        realm: dto.realm,
        hawk_id: dto.hawk_id,
        hawk_key: dto.hawk_key,
        hawk_algorithm: dto.hawk_algorithm,
        hawk_ext: dto.hawk_ext,
        hawk_include_payload_hash: dto.hawk_include_payload_hash,
        api_key_name: dto.api_key_name,
        api_key_value: dto.api_key_value,
        api_key_in: dto.api_key_in,
        oauth_grant_type: dto.oauth_grant_type,
        oauth_auth_url: dto.oauth_auth_url,
        oauth_token_url: dto.oauth_token_url,
        oauth_client_id: dto.oauth_client_id,
        oauth_client_secret: dto.oauth_client_secret,
        oauth_scope: dto.oauth_scope,
        oauth_redirect_uri: dto.oauth_redirect_uri,
        oauth_refresh_token: dto.oauth_refresh_token,
        oauth_access_token: dto.oauth_access_token,
        aws_access_key_id: dto.aws_access_key_id,
        aws_secret_key_ref: dto.aws_secret_key_ref,
        aws_session_token: dto.aws_session_token,
        aws_region: dto.aws_region,
        aws_service: dto.aws_service,
        gcp_service_account_email: dto.gcp_service_account_email,
        gcp_audience: dto.gcp_audience,
        gcp_scopes: dto.gcp_scopes,
        gcp_private_key_id: dto.gcp_private_key_id,
        gcp_signing_secret: dto.gcp_signing_secret,
        gcp_private_key_ref: dto.gcp_private_key_ref,
    }
    .sanitized_for_persistence()
}

fn request_auth_spec_to_exec_dto(ra: &RequestAuthSpec) -> Option<AuthConfigDto> {
    let kind = ra.auth_type.trim().to_ascii_lowercase();
    if kind.is_empty() || kind == "none" || kind == "inherit" {
        return None;
    }
    Some(AuthConfigDto {
        auth_type: kind,
        token: ra.token.clone(),
        username: ra.username.clone(),
        password: ra.password.clone(),
        realm: ra.realm.clone(),
        api_key_name: ra.api_key_name.clone(),
        api_key_value: ra.api_key_value.clone(),
        api_key_in: ra.api_key_in.clone(),
        aws_access_key_id: ra.aws_access_key_id.clone(),
        aws_secret_key_ref: ra.aws_secret_key_ref.clone(),
        aws_session_token: ra.aws_session_token.clone(),
        aws_region: ra.aws_region.clone(),
        aws_service: ra.aws_service.clone(),
        hawk_id: ra.hawk_id.clone(),
        hawk_key: ra.hawk_key.clone(),
        hawk_algorithm: ra.hawk_algorithm.clone(),
        hawk_ext: ra.hawk_ext.clone(),
        hawk_include_payload_hash: ra.hawk_include_payload_hash,
        gcp_service_account_email: ra.gcp_service_account_email.clone(),
        gcp_audience: ra.gcp_audience.clone(),
        gcp_scopes: ra.gcp_scopes.clone(),
        gcp_private_key_id: ra.gcp_private_key_id.clone(),
        gcp_private_key_ref: ra.gcp_private_key_ref.clone(),
        gcp_signing_secret: ra.gcp_signing_secret.clone(),
        oauth_auth_url: ra.oauth_auth_url.clone(),
        oauth_token_url: ra.oauth_token_url.clone(),
        oauth_client_id: ra.oauth_client_id.clone(),
        oauth_client_secret: ra.oauth_client_secret.clone(),
        oauth_scope: ra.oauth_scope.clone(),
        oauth_access_token: ra.oauth_access_token.clone(),
        oauth_refresh_token: ra.oauth_refresh_token.clone(),
    })
}

fn protocol_kind_str(protocol: ProtocolKind) -> &'static str {
    match protocol {
        ProtocolKind::Http => "http",
        ProtocolKind::Graphql => "graphql",
        ProtocolKind::Grpc => "grpc",
        ProtocolKind::Websocket => "websocket",
        ProtocolKind::Sse => "sse",
        ProtocolKind::Mcp => "mcp",
    }
}

fn folder_inheritance_to_dto(fi: FolderInheritance) -> Option<InheritedFolderInfoDto> {
    if fi.headers.is_empty()
        && fi.auth.is_none()
        && fi.variables.is_empty()
        && fi.folder_chain.is_empty()
    {
        return None;
    }
    Some(InheritedFolderInfoDto {
        folder_path: fi.folder_path,
        folder_chain: fi.folder_chain,
        headers: fi.headers.into_iter().map(header_item_to_dto).collect(),
        auth: fi.auth.map(folder_auth_to_dto),
        variables: fi.variables,
    })
}

#[allow(clippy::too_many_lines)]
pub(crate) fn request_spec_to_dto_with_inheritance(
    spec: RequestSpec,
    relative_path: Option<String>,
    inherited: Option<FolderInheritance>,
) -> CollectionRequestItemDto {
    let (
        method,
        url,
        headers,
        header_items,
        query_params,
        body,
        body_mode,
        form_fields,
        multipart_fields,
        binary_file_path,
        binary_file_name,
        binary_content_type,
    ) = match spec.http {
        Some(http) => {
            let enabled_hdrs: Vec<(String, String)> = http
                .headers
                .iter()
                .filter(|h| h.enabled)
                .map(|h| (h.name.clone(), h.value.clone()))
                .collect();
            let all_hdrs: Vec<HeaderItemDto> =
                http.headers.into_iter().map(header_item_to_dto).collect();
            let qparams: Vec<HeaderItemDto> = http
                .query_params
                .into_iter()
                .map(|q| HeaderItemDto {
                    name: q.name,
                    value: q.value,
                    enabled: q.enabled,
                })
                .collect();
            let ffields: Vec<HeaderItemDto> = http
                .form_fields
                .into_iter()
                .map(|f| HeaderItemDto {
                    name: f.name,
                    value: f.value,
                    enabled: f.enabled,
                })
                .collect();
            let mfields: Vec<PersistedMultipartFieldDto> = http
                .multipart_fields
                .into_iter()
                .map(|m| PersistedMultipartFieldDto {
                    name: m.name,
                    value: m.value,
                    kind: m.kind,
                    file_path: m.file_path,
                    file_name: m.file_name,
                    content_type: m.content_type,
                    enabled: m.enabled,
                })
                .collect();
            (
                http.method,
                http.url,
                if enabled_hdrs.is_empty() {
                    None
                } else {
                    Some(enabled_hdrs)
                },
                all_hdrs,
                qparams,
                http.body,
                http.body_mode,
                ffields,
                mfields,
                http.binary_file_path,
                http.binary_file_name,
                http.binary_content_type,
            )
        }
        None => (
            "GET".to_owned(),
            String::new(),
            None,
            Vec::new(),
            Vec::new(),
            None,
            None,
            Vec::new(),
            Vec::new(),
            None,
            None,
            None,
        ),
    };

    CollectionRequestItemDto {
        id: spec.id,
        kind: "request".to_owned(),
        name: spec.name,
        protocol: protocol_kind_str(spec.protocol).to_owned(),
        method,
        url,
        tags: spec.tags,
        description: spec.description,
        headers,
        header_items,
        query_params,
        body,
        body_mode,
        form_fields,
        multipart_fields,
        binary_file_path,
        binary_file_name,
        binary_content_type,
        auth: spec.auth.map(request_auth_to_dto),
        assertions: spec
            .assertions
            .into_iter()
            .map(|a| RequestAssertionDto {
                id: a.id,
                target: a.target,
                expression: a.expression,
                operator: a.operator,
                expected: a.expected,
                enabled: a.enabled,
            })
            .collect(),
        pre_script: spec.pre_script,
        post_script: spec.post_script,
        chain_rules: spec
            .chain_rules
            .into_iter()
            .map(|c| ChainRuleDto {
                id: c.id,
                variable_name: c.variable_name,
                source_request_id: c.source_request_id,
                json_path: c.json_path,
                enabled: c.enabled,
            })
            .collect(),
        settings: spec.settings.map(|s| RequestSettingsDto {
            follow_redirects: s.follow_redirects,
            max_redirects: s.max_redirects,
            timeout_ms: s.timeout_ms,
            use_cookie_jar: s.use_cookie_jar,
            tls_skip_verify_host: s.tls_skip_verify_host,
        }),
        examples: spec
            .examples
            .into_iter()
            .map(|e| SavedResponseExampleDto {
                id: e.id,
                name: e.name,
                status: e.status,
                headers: e.headers,
                body: e.body,
                content_type: e.content_type,
                created_at: e.created_at,
            })
            .collect(),
        graphql: spec.graphql.map(|g| GraphqlSpecDto {
            endpoint: g.endpoint,
            query: g.query,
            variables_json: g.variables_json,
            operation_name: g.operation_name,
            headers: g.headers.into_iter().map(header_item_to_dto).collect(),
        }),
        grpc: spec.grpc.map(|g| GrpcSpecDto {
            endpoint: g.endpoint,
            proto_path: g.proto_path,
            service: g.service,
            method: g.method,
            stream_mode: g.stream_mode,
            metadata: g.metadata.into_iter().map(header_item_to_dto).collect(),
            payload_json: g.payload_json,
        }),
        websocket: spec.websocket.map(|w| WebsocketSpecDto {
            url: w.url,
            headers: w.headers.into_iter().map(header_item_to_dto).collect(),
            subprotocols: w.subprotocols,
            initial_message: w.initial_message,
        }),
        sse: spec.sse.map(|s| SseSpecDto {
            url: s.url,
            headers: s.headers.into_iter().map(header_item_to_dto).collect(),
        }),
        mcp: spec.mcp.map(|m| McpSpecDto {
            transport: m.transport,
            endpoint: m.endpoint,
            command: m.command,
            args: m.args,
        }),
        inherited_from_folder: inherited.and_then(folder_inheritance_to_dto),
        relative_path,
    }
}

/// Walks `<workspace_root>/collections/` to produce the complete collection tree with
/// exact folder `relativePath`, `_folder.yaml` metadata, full `.req.yaml` specs, and
/// `inheritedFromFolder` info on every request.
pub(crate) fn build_full_collection_tree(
    workspace_root: &Path,
) -> Result<Vec<CollectionNodeDto>, String> {
    let collections_dir = workspace_root.join("collections");
    if !collections_dir.exists() {
        return Ok(Vec::new());
    }
    if !collections_dir.is_dir() {
        return Err("collections path is not a directory".to_owned());
    }

    let root_inherited =
        resolve_folder_inheritance(workspace_root, "collections").unwrap_or_default();
    walk_tree_dir(workspace_root, &collections_dir, &root_inherited)
}

fn walk_tree_dir(
    workspace_root: &Path,
    dir: &Path,
    inherited: &FolderInheritance,
) -> Result<Vec<CollectionNodeDto>, String> {
    let mut req_entries: Vec<(i64, String, CollectionNodeDto)> = Vec::new();
    let mut dir_entries: Vec<(i64, String, PathBuf, Option<FolderSpec>)> = Vec::new();

    for entry in fs::read_dir(dir).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let ft = entry.file_type().map_err(|err| err.to_string())?;
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };

        if ft.is_dir() {
            let meta_path = path.join(FOLDER_META_FILENAME);
            let meta = if meta_path.is_file() {
                read_yaml::<FolderSpec>(&meta_path).ok()
            } else {
                None
            };
            let sort = meta.as_ref().map_or(0, |m| m.sort_order);
            dir_entries.push((sort, name.to_owned(), path, meta));
        } else if ft.is_file() && name.ends_with(".req.yaml") {
            let rel = path
                .strip_prefix(workspace_root)
                .map_err(|_| format!("invalid request path: {}", path.display()))?;
            let rel_posix = normalize_posix_rel_path(rel).map_err(|err| err.to_string())?;
            let Ok(spec) = read_yaml::<RequestSpec>(&path) else {
                continue;
            };
            let sort = spec.sort_order;
            let dto = request_spec_to_dto_with_inheritance(
                spec,
                Some(rel_posix.clone()),
                Some(inherited.clone()),
            );
            req_entries.push((sort, rel_posix, CollectionNodeDto::Request(Box::new(dto))));
        }
    }

    req_entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    dir_entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut nodes: Vec<CollectionNodeDto> =
        Vec::with_capacity(req_entries.len() + dir_entries.len());
    for (_, _, node) in req_entries {
        nodes.push(node);
    }

    for (_, dir_name, subdir, meta) in dir_entries {
        let rel = subdir
            .strip_prefix(workspace_root)
            .map_err(|_| format!("invalid folder path: {}", subdir.display()))?;
        let rel_posix = normalize_posix_rel_path(rel).map_err(|err| err.to_string())?;

        let display_name = meta
            .as_ref()
            .map(|m| m.name.trim())
            .filter(|n| !n.is_empty())
            .unwrap_or(&dir_name)
            .to_owned();

        let sub_inherited =
            resolve_folder_inheritance(workspace_root, &rel_posix).unwrap_or_default();
        let children = walk_tree_dir(workspace_root, &subdir, &sub_inherited)?;

        let (headers, auth, variables) = match meta {
            Some(spec) => (
                spec.headers.into_iter().map(header_item_to_dto).collect(),
                spec.auth.map(folder_auth_to_dto),
                spec.variables,
            ),
            None => (Vec::new(), None, BTreeMap::new()),
        };

        nodes.push(CollectionNodeDto::Folder {
            id: format!("folder_{}", rel_posix.replace('/', "_")),
            kind: "folder".to_owned(),
            name: display_name,
            relative_path: Some(rel_posix),
            headers,
            auth,
            variables,
            children,
        });
    }

    Ok(nodes)
}

fn load_single_folder_node(
    workspace_root: &Path,
    folder_rel: &str,
) -> Result<CollectionNodeDto, String> {
    let dir =
        resolve_workspace_rel_path(workspace_root, folder_rel).map_err(|err| err.to_string())?;
    let meta_path = dir.join(FOLDER_META_FILENAME);
    let meta = if meta_path.is_file() {
        read_yaml::<FolderSpec>(&meta_path).ok()
    } else {
        None
    };
    let dir_name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Folder")
        .to_owned();
    let display_name = meta
        .as_ref()
        .map(|m| m.name.trim())
        .filter(|n| !n.is_empty())
        .unwrap_or(&dir_name)
        .to_owned();
    let inherited =
        resolve_folder_inheritance(workspace_root, folder_rel).map_err(|err| err.to_string())?;
    let children = walk_tree_dir(workspace_root, &dir, &inherited)?;
    let (headers, auth, variables) = match meta {
        Some(spec) => (
            spec.headers.into_iter().map(header_item_to_dto).collect(),
            spec.auth.map(folder_auth_to_dto),
            spec.variables,
        ),
        None => (Vec::new(), None, BTreeMap::new()),
    };

    Ok(CollectionNodeDto::Folder {
        id: format!("folder_{}", folder_rel.replace('/', "_")),
        kind: "folder".to_owned(),
        name: display_name,
        relative_path: Some(folder_rel.to_owned()),
        headers,
        auth,
        variables,
        children,
    })
}

fn load_single_request_node(
    workspace_root: &Path,
    req_rel: &str,
) -> Result<CollectionNodeDto, String> {
    let path =
        resolve_workspace_rel_path(workspace_root, req_rel).map_err(|err| err.to_string())?;
    let spec: RequestSpec = read_yaml(&path).map_err(|err| err.to_string())?;
    let inherited = resolve_folder_inheritance(workspace_root, req_rel).ok();
    let dto = request_spec_to_dto_with_inheritance(spec, Some(req_rel.to_owned()), inherited);
    Ok(CollectionNodeDto::Request(Box::new(dto)))
}

fn cookie_id(domain: &str, path: &str, name: &str) -> String {
    format!("{domain}|{path}|{name}")
}

fn parse_iso8601_utc(input: &str) -> Option<OffsetDateTime> {
    let trimmed = input.trim().strip_suffix('Z').unwrap_or(input.trim());
    let (date_part, time_part) = trimmed.split_once('T')?;
    let mut d_iter = date_part.split('-');
    let year: i32 = d_iter.next()?.parse().ok()?;
    let month_num: u8 = d_iter.next()?.parse().ok()?;
    let day: u8 = d_iter.next()?.parse().ok()?;
    let month = time::Month::try_from(month_num).ok()?;
    let time_core = time_part.split('.').next().unwrap_or(time_part);
    let mut t_iter = time_core.split(':');
    let hour: u8 = t_iter.next()?.parse().ok()?;
    let min: u8 = t_iter.next()?.parse().ok()?;
    let sec: u8 = t_iter.next()?.parse().ok()?;
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    let time = time::Time::from_hms(hour, min, sec).ok()?;
    Some(time::PrimitiveDateTime::new(date, time).assume_utc())
}

fn stored_cookie_to_dto(c: &StoredCookie) -> CookieEntryDto {
    CookieEntryDto {
        id: cookie_id(&c.domain, &c.path, &c.name),
        domain: c.domain.clone(),
        path: c.path.clone(),
        name: c.name.clone(),
        value: c.value.as_str().to_owned(),
        http_only: c.http_only,
        secure: c.secure,
        expires_at: c.expires_at.and_then(|dt| dt.format(&Rfc3339).ok()),
    }
}

fn mask_sensitive_url_query(raw_url: &str) -> String {
    let (without_frag, frag) = match raw_url.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (raw_url, None),
    };
    let Some((base, query)) = without_frag.split_once('?') else {
        return raw_url.to_owned();
    };
    let masked_pairs: Vec<String> = query
        .split('&')
        .map(|pair| {
            if let Some((k, v)) = pair.split_once('=')
                && radome_compat::looks_like_secret_key(k)
                && !v.is_empty()
                && !v.contains("••••")
            {
                format!("{k}=••••")
            } else {
                pair.to_owned()
            }
        })
        .collect();
    let mut out = format!("{base}?{}", masked_pairs.join("&"));
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

// ============================================================================
// AppCoreState Methods
// ============================================================================

impl AppCoreState {
    // -----------------------------------------------------------------------
    // Global Variables (`<data_dir>/global-env.yaml`)
    // -----------------------------------------------------------------------

    pub fn set_global_env_path(&self, path: Option<PathBuf>) -> Result<(), String> {
        let mut guard = self
            .global_env_path
            .write()
            .map_err(|_| "failed to acquire global env path lock".to_owned())?;
        *guard = path;
        Ok(())
    }

    fn configured_global_env_path(&self) -> Option<PathBuf> {
        self.global_env_path
            .read()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn get_global_variables(&self) -> Result<BTreeMap<String, String>, String> {
        if let Some(path) = self.configured_global_env_path()
            && path.is_file()
            && let Ok(env_file) = read_yaml::<EnvironmentFile>(&path)
        {
            if let Ok(mut mem) = self.global_variables_mem.write() {
                *mem = env_file.variables.clone();
            }
            return Ok(env_file.variables);
        }
        let guard = self
            .global_variables_mem
            .read()
            .map_err(|_| "failed to acquire global variables read lock".to_owned())?;
        Ok(guard.clone())
    }

    pub fn save_global_variables(
        &self,
        variables: BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        if let Some(path) = self.configured_global_env_path() {
            let env_file = EnvironmentFile {
                schema_version: SCHEMA_VERSION,
                name: "global".to_owned(),
                is_production: false,
                variables: variables.clone(),
            };
            write_yaml_lf(&path, &env_file).map_err(|err| err.to_string())?;
        }
        let mut guard = self
            .global_variables_mem
            .write()
            .map_err(|_| "failed to acquire global variables write lock".to_owned())?;
        *guard = variables.clone();
        Ok(variables)
    }

    // -----------------------------------------------------------------------
    // Environment Stack & Variable Resolution Preview
    // -----------------------------------------------------------------------

    pub(crate) fn build_environment_stack(
        &self,
        env_name: Option<&str>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<(EnvironmentStack, bool), String> {
        self.build_environment_stack_for_folder(env_name, None, env_overrides)
    }

    pub(crate) fn build_environment_stack_for_folder(
        &self,
        env_name: Option<&str>,
        folder_vars: Option<&BTreeMap<String, String>>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<(EnvironmentStack, bool), String> {
        let mut stack = EnvironmentStack::default();
        let mut is_production = false;

        if let Ok(globals) = self.get_global_variables() {
            stack.global = globals;
        }

        let root_opt = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };

        let policy_prod_names: Vec<String> = self.get_team_policy().map_or_else(
            |_| vec!["production".to_owned(), "prod".to_owned()],
            |p| p.production_env_names,
        );

        if let Some(root) = root_opt {
            let envs_dir = root.join("environments");
            let base_path = envs_dir.join("base.yaml");
            if base_path.is_file()
                && let Ok(base_file) = read_yaml::<EnvironmentFile>(&base_path)
            {
                stack.workspace_base = base_file.variables;
            }
            if let Some(name) = env_name.map(str::trim).filter(|s| !s.is_empty()) {
                if policy_prod_names
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(name))
                {
                    is_production = true;
                }
                if !name.eq_ignore_ascii_case("base")
                    && let Ok(safe) = normalize_posix_rel_path(Path::new(name))
                    && !safe.contains('/')
                {
                    let candidate = envs_dir.join(format!("{safe}.yaml"));
                    if candidate.is_file()
                        && let Ok(sub_file) = read_yaml::<EnvironmentFile>(&candidate)
                    {
                        if sub_file.is_production {
                            is_production = true;
                        }
                        stack.sub_environment = sub_file.variables;
                    }
                }
            }
        } else if let Some(name) = env_name.map(str::trim).filter(|s| !s.is_empty())
            && policy_prod_names
                .iter()
                .any(|p| p.eq_ignore_ascii_case(name))
        {
            is_production = true;
        }

        if let Some(fvars) = folder_vars {
            for (k, v) in fvars {
                stack.folder_override.insert(k.clone(), v.clone());
            }
        }

        if let Some(overrides) = env_overrides {
            for (k, v) in overrides {
                stack.runtime_ephemeral.insert(k.clone(), v.clone());
            }
        }

        Ok((stack, is_production))
    }

    pub(crate) fn build_template_context(
        &self,
        env_name: Option<&str>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<(TemplateContext, bool), String> {
        self.build_template_context_for_folder(env_name, None, env_overrides)
    }

    pub(crate) fn build_template_context_for_folder(
        &self,
        env_name: Option<&str>,
        folder_vars: Option<&BTreeMap<String, String>>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<(TemplateContext, bool), String> {
        let (stack, is_production) =
            self.build_environment_stack_for_folder(env_name, folder_vars, env_overrides)?;
        let secrets: BTreeMap<String, SecretString> = self.known_secrets()?.into_iter().collect();
        let chains: BTreeMap<String, serde_json::Value> = {
            let guard = self
                .chain_responses
                .read()
                .map_err(|_| "failed to acquire chain store read lock".to_owned())?;
            guard.clone()
        };

        let mut ctx = TemplateContext::new().with_env(stack).with_secrets(secrets);
        for (req_id, json_val) in chains {
            ctx = ctx.with_chain_response(req_id, json_val);
        }
        Ok((ctx, is_production))
    }

    pub(crate) fn expand_template_str(
        &self,
        ctx: &TemplateContext,
        input: &str,
    ) -> Result<String, String> {
        if !input.contains("{{") {
            return Ok(input.to_owned());
        }
        let rendered = ctx
            .render_with_secret_lookup(input, |key| Ok(self.lookup_secret_opt(key)))
            .map_err(|err| err.to_string())?;
        Ok(rendered.as_str().to_owned())
    }

    pub(crate) fn expand_template_secret(
        &self,
        ctx: &TemplateContext,
        input: &str,
    ) -> Result<SecretString, String> {
        if !input.contains("{{") {
            return Ok(SecretString::new(input.to_owned()));
        }
        ctx.render_with_secret_lookup(input, |key| Ok(self.lookup_secret_opt(key)))
            .map_err(|err| err.to_string())
    }

    pub fn resolve_request_preview(
        &self,
        url: &str,
        headers: &[(String, String)],
        env_name: Option<&str>,
        env_overrides: Option<&BTreeMap<String, String>>,
    ) -> Result<ResolvedPreviewDto, String> {
        self.resolve_request_preview_with_folder(url, headers, env_name, env_overrides, None)
    }

    pub fn resolve_request_preview_with_folder(
        &self,
        url: &str,
        headers: &[(String, String)],
        env_name: Option<&str>,
        env_overrides: Option<&BTreeMap<String, String>>,
        folder_path: Option<&str>,
    ) -> Result<ResolvedPreviewDto, String> {
        let folder_vars = if let Some(rel) = folder_path.map(str::trim).filter(|s| !s.is_empty())
            && let Some(root) = self
                .workspace_root
                .read()
                .ok()
                .and_then(|guard| guard.clone())
        {
            resolve_folder_inheritance(&root, rel)
                .ok()
                .map(|fi| fi.variables)
        } else {
            None
        };

        let (stack, is_production) =
            self.build_environment_stack_for_folder(env_name, folder_vars.as_ref(), env_overrides)?;
        let secrets: BTreeMap<String, SecretString> = self.known_secrets()?.into_iter().collect();
        let variables = collect_resolved_variables(&stack, &secrets);

        let chains: BTreeMap<String, serde_json::Value> = {
            let guard = self
                .chain_responses
                .read()
                .map_err(|_| "failed to acquire chain store read lock".to_owned())?;
            guard.clone()
        };
        let mut ctx = TemplateContext::new().with_env(stack).with_secrets(secrets);
        for (req_id, json_val) in chains {
            ctx = ctx.with_chain_response(req_id, json_val);
        }

        let url_preview = ctx.render_preview_masked(url);
        let mut unresolved = url_preview.unresolved_vars;
        let mut resolved_headers = Vec::with_capacity(headers.len());

        for (k, v) in headers {
            let kp = ctx.render_preview_masked(k);
            let vp = ctx.render_preview_masked(v);
            for item in kp.unresolved_vars.into_iter().chain(vp.unresolved_vars) {
                if !unresolved.contains(&item) {
                    unresolved.push(item);
                }
            }
            let safe_val = if radome_compat::looks_like_secret_key(&kp.masked)
                && !vp.masked.is_empty()
                && !vp.masked.contains("••••")
            {
                "••••".to_owned()
            } else {
                vp.masked
            };
            resolved_headers.push((kp.masked, safe_val));
        }

        let masked_url = mask_sensitive_url_query(&url_preview.masked);

        Ok(ResolvedPreviewDto {
            resolved_url: url_preview.resolved,
            masked_url,
            resolved_headers,
            unresolved_vars: unresolved,
            is_production,
            variables,
        })
    }

    // -----------------------------------------------------------------------
    // Cookie Jar IPC
    // -----------------------------------------------------------------------

    pub fn list_cookies(&self) -> Result<Vec<CookieEntryDto>, String> {
        let guard = self
            .cookie_jar
            .read()
            .map_err(|_| "failed to acquire cookie jar read lock".to_owned())?;
        Ok(guard.cookies().iter().map(stored_cookie_to_dto).collect())
    }

    pub fn upsert_cookie(&self, mut cookie: CookieEntryDto) -> Result<CookieEntryDto, String> {
        let name = cookie.name.trim().to_owned();
        let domain = cookie
            .domain
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        if name.is_empty() || domain.is_empty() {
            return Err("cookie name and domain must not be empty".to_owned());
        }
        let path = if cookie.path.trim().starts_with('/') {
            cookie.path.trim().to_owned()
        } else {
            format!("/{}", cookie.path.trim())
        };
        let expires_at = cookie
            .expires_at
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| {
                radome_core::cookies::parse_http_date(s).or_else(|| parse_iso8601_utc(s))
            });

        let stored = StoredCookie {
            name: name.clone(),
            value: SecretString::new(cookie.value.clone()),
            domain: domain.clone(),
            host_only: true,
            path: path.clone(),
            secure: cookie.secure,
            http_only: cookie.http_only,
            expires_at,
        };
        {
            let mut guard = self
                .cookie_jar
                .write()
                .map_err(|_| "failed to acquire cookie jar write lock".to_owned())?;
            guard.upsert_cookie(stored);
        }
        cookie.id = cookie_id(&domain, &path, &name);
        cookie.domain = domain;
        cookie.path = path;
        cookie.name = name;
        Ok(cookie)
    }

    pub fn delete_cookie(&self, domain: &str, path: &str, name: &str) -> Result<(), String> {
        let mut guard = self
            .cookie_jar
            .write()
            .map_err(|_| "failed to acquire cookie jar write lock".to_owned())?;
        let _ = guard.remove_cookie(domain, path, name);
        Ok(())
    }

    pub fn clear_cookies(&self) -> Result<(), String> {
        let mut guard = self
            .cookie_jar
            .write()
            .map_err(|_| "failed to acquire cookie jar write lock".to_owned())?;
        guard.clear();
        Ok(())
    }

    pub(crate) fn apply_cookies_to_request(
        &self,
        url_str: &str,
        headers: &mut Vec<(String, String)>,
    ) {
        let Ok(parsed) = Url::parse(url_str) else {
            return;
        };
        let Some(host) = parsed.host_str() else {
            return;
        };
        let is_https = parsed.scheme().eq_ignore_ascii_case("https");
        let path = parsed.path();
        let Ok(guard) = self.cookie_jar.read() else {
            return;
        };
        let Some(cookie_val) =
            guard.cookie_header_for(is_https, host, path, OffsetDateTime::now_utc())
        else {
            return;
        };
        if let Some((_, existing)) = headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        {
            if existing.trim().is_empty() {
                cookie_val.as_str().clone_into(existing);
            } else {
                existing.push_str("; ");
                existing.push_str(cookie_val.as_str());
            }
        } else {
            headers.push(("Cookie".to_owned(), cookie_val.as_str().to_owned()));
        }
    }

    pub(crate) fn capture_response_cookies(
        &self,
        final_url: &str,
        response_headers: &[(String, String)],
    ) {
        let Ok(parsed) = Url::parse(final_url) else {
            return;
        };
        let Some(host) = parsed.host_str() else {
            return;
        };
        let path = parsed.path();
        let now = OffsetDateTime::now_utc();
        let Ok(mut guard) = self.cookie_jar.write() else {
            return;
        };
        for (k, v) in response_headers {
            if k.eq_ignore_ascii_case("set-cookie") {
                guard.store_set_cookie(host, path, v, now);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Environments CRUD
    // -----------------------------------------------------------------------

    pub fn list_environments(&self) -> Result<Vec<EnvironmentFileDto>, String> {
        let root_opt = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };
        let Some(root) = root_opt else {
            return Ok(Vec::new());
        };
        let envs_dir = root.join("environments");
        if !envs_dir.is_dir() {
            return Ok(Vec::new());
        }
        let policy_prod_names: Vec<String> = self.get_team_policy().map_or_else(
            |_| vec!["production".to_owned(), "prod".to_owned()],
            |p| p.production_env_names,
        );

        let mut envs = Vec::new();
        for entry in fs::read_dir(&envs_dir).map_err(|err| err.to_string())? {
            let entry = entry.map_err(|err| err.to_string())?;
            let path = entry.path();
            if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"))
            {
                continue;
            }
            if let Ok(file) = read_yaml::<EnvironmentFile>(&path) {
                let is_prod = file.is_production
                    || policy_prod_names
                        .iter()
                        .any(|p| p.eq_ignore_ascii_case(&file.name));
                envs.push(EnvironmentFileDto {
                    name: file.name,
                    is_production: is_prod,
                    variables: file.variables,
                });
            }
        }
        envs.sort_by(|a, b| {
            let a_base = a.name.eq_ignore_ascii_case("base");
            let b_base = b.name.eq_ignore_ascii_case("base");
            b_base.cmp(&a_base).then_with(|| a.name.cmp(&b.name))
        });
        Ok(envs)
    }

    pub fn save_environment(&self, env: EnvironmentFileDto) -> Result<EnvironmentFileDto, String> {
        let root = self.require_workspace_root()?;
        let clean_name = validate_env_name(&env.name)?;
        let file = EnvironmentFile {
            schema_version: SCHEMA_VERSION,
            name: clean_name.clone(),
            is_production: env.is_production,
            variables: env.variables.clone(),
        };
        let target = resolve_workspace_rel_path(&root, &format!("environments/{clean_name}.yaml"))
            .map_err(|err| err.to_string())?;
        write_yaml_lf(&target, &file).map_err(|err| err.to_string())?;
        Ok(EnvironmentFileDto {
            name: clean_name,
            is_production: env.is_production,
            variables: env.variables,
        })
    }

    pub fn delete_environment(&self, name: &str) -> Result<(), String> {
        let root = self.require_workspace_root()?;
        let clean_name = validate_env_name(name)?;
        if clean_name.eq_ignore_ascii_case("base") {
            return Err("cannot delete the `base` environment".to_owned());
        }
        let target = resolve_workspace_rel_path(&root, &format!("environments/{clean_name}.yaml"))
            .map_err(|err| err.to_string())?;
        if target.is_file() {
            fs::remove_file(&target).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Full Collection & Folder CRUD
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_lines)]
    pub fn save_workspace_request(
        &self,
        relative_path: &str,
        spec_dto: SaveWorkspaceRequestSpecDto,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let rel_posix = normalize_collection_rel_path(relative_path, Some(&spec_dto.name), true)?;
        let target =
            resolve_workspace_rel_path(&root, &rel_posix).map_err(|err| err.to_string())?;

        let existing_spec: Option<RequestSpec> = if target.is_file() {
            read_yaml::<RequestSpec>(&target).ok()
        } else {
            None
        };

        let protocol = match spec_dto
            .protocol
            .as_deref()
            .unwrap_or("http")
            .to_ascii_lowercase()
            .as_str()
        {
            "graphql" => ProtocolKind::Graphql,
            "grpc" => ProtocolKind::Grpc,
            "websocket" => ProtocolKind::Websocket,
            "sse" => ProtocolKind::Sse,
            "mcp" => ProtocolKind::Mcp,
            _ => ProtocolKind::Http,
        };

        let headers: Vec<HeaderItem> = match spec_dto.header_items {
            Some(items) => items.into_iter().map(dto_to_header_item).collect(),
            None => spec_dto
                .headers
                .into_iter()
                .map(|(name, value)| HeaderItem {
                    name,
                    value,
                    enabled: true,
                })
                .collect(),
        };

        let query_params: Vec<QueryParamItem> = spec_dto
            .query_params
            .unwrap_or_default()
            .into_iter()
            .map(|q| QueryParamItem {
                name: q.name,
                value: q.value,
                enabled: q.enabled,
            })
            .collect();

        let form_fields: Vec<FormFieldItem> = spec_dto
            .form_fields
            .unwrap_or_default()
            .into_iter()
            .map(|f| FormFieldItem {
                name: f.name,
                value: f.value,
                enabled: f.enabled,
            })
            .collect();

        let multipart_fields: Vec<MultipartFieldSpec> = spec_dto
            .multipart_fields
            .unwrap_or_default()
            .into_iter()
            .map(|m| MultipartFieldSpec {
                name: m.name,
                value: m.value,
                kind: m.kind,
                file_path: m.file_path,
                file_name: m.file_name,
                content_type: m.content_type,
                enabled: m.enabled,
            })
            .collect();

        let examples: Vec<SavedResponseExample> = match spec_dto.examples {
            Some(list) => list
                .into_iter()
                .take(MAX_SAVED_EXAMPLES_PER_REQUEST)
                .map(|e| SavedResponseExample {
                    id: if e.id.trim().is_empty() {
                        format!("ex_{}", Ulid::new())
                    } else {
                        e.id
                    },
                    name: e.name,
                    status: e.status,
                    headers: e.headers,
                    body: truncate_utf8_bytes(&e.body, MAX_SAVED_EXAMPLE_BODY_BYTES),
                    content_type: e.content_type,
                    created_at: if e.created_at.trim().is_empty() {
                        now_rfc3339()
                    } else {
                        e.created_at
                    },
                })
                .collect(),
            None => existing_spec
                .as_ref()
                .map(|s| s.examples.clone())
                .unwrap_or_default(),
        };

        let http_section = if protocol == ProtocolKind::Http {
            Some(HttpSpec {
                method: spec_dto
                    .method
                    .unwrap_or_else(|| "GET".to_owned())
                    .to_ascii_uppercase(),
                url: spec_dto.url.unwrap_or_default(),
                headers,
                body: spec_dto.body,
                body_mode: spec_dto.body_mode,
                query_params,
                form_fields,
                multipart_fields,
                binary_file_path: spec_dto.binary_file_path,
                binary_file_name: spec_dto.binary_file_name,
                binary_content_type: spec_dto.binary_content_type,
            })
        } else {
            None
        };

        let spec = RequestSpec {
            schema_version: SCHEMA_VERSION,
            id: spec_dto
                .id
                .filter(|s| !s.trim().is_empty())
                .or_else(|| existing_spec.as_ref().map(|s| s.id.clone()))
                .unwrap_or_else(|| format!("req_{}", Ulid::new())),
            name: if spec_dto.name.trim().is_empty() {
                "Untitled Request".to_owned()
            } else {
                spec_dto.name.trim().to_owned()
            },
            protocol,
            sort_order: spec_dto
                .sort_order
                .or_else(|| existing_spec.as_ref().map(|s| s.sort_order))
                .unwrap_or(0),
            tags: if spec_dto.tags.is_empty() {
                existing_spec
                    .as_ref()
                    .map(|s| s.tags.clone())
                    .unwrap_or_default()
            } else {
                spec_dto.tags.clone()
            },
            description: match spec_dto.description {
                Some(s) => {
                    let t = s.trim();
                    if t.is_empty() {
                        None
                    } else {
                        Some(t.to_owned())
                    }
                }
                None => existing_spec.as_ref().and_then(|s| s.description.clone()),
            },
            auth: spec_dto.auth.map(dto_to_request_auth_sanitized),
            http: http_section,
            assertions: spec_dto
                .assertions
                .unwrap_or_default()
                .into_iter()
                .map(|a| RequestAssertionSpec {
                    id: if a.id.trim().is_empty() {
                        format!("asrt_{}", Ulid::new())
                    } else {
                        a.id
                    },
                    target: a.target,
                    expression: a.expression,
                    operator: a.operator,
                    expected: a.expected,
                    enabled: a.enabled,
                })
                .collect(),
            pre_script: spec_dto.pre_script.filter(|s| !s.is_empty()),
            post_script: spec_dto.post_script.filter(|s| !s.is_empty()),
            chain_rules: spec_dto
                .chain_rules
                .unwrap_or_default()
                .into_iter()
                .map(|c| ChainRuleSpec {
                    id: if c.id.trim().is_empty() {
                        format!("chain_{}", Ulid::new())
                    } else {
                        c.id
                    },
                    variable_name: c.variable_name,
                    source_request_id: c.source_request_id,
                    json_path: c.json_path,
                    enabled: c.enabled,
                })
                .collect(),
            settings: spec_dto.settings.map(|s| RequestSettingsSpec {
                follow_redirects: s.follow_redirects,
                max_redirects: s.max_redirects,
                timeout_ms: s.timeout_ms,
                use_cookie_jar: s.use_cookie_jar,
                tls_skip_verify_host: s.tls_skip_verify_host,
            }),
            examples,
            graphql: spec_dto.graphql.map(|g| GraphqlSpec {
                endpoint: g.endpoint,
                query: g.query,
                variables_json: g.variables_json,
                operation_name: g.operation_name,
                headers: g.headers.into_iter().map(dto_to_header_item).collect(),
            }),
            grpc: spec_dto.grpc.map(|g| GrpcSpec {
                endpoint: g.endpoint,
                proto_path: g.proto_path,
                service: g.service,
                method: g.method,
                stream_mode: g.stream_mode,
                metadata: g.metadata.into_iter().map(dto_to_header_item).collect(),
                payload_json: g.payload_json,
            }),
            websocket: spec_dto.websocket.map(|w| WebsocketSpec {
                url: w.url,
                headers: w.headers.into_iter().map(dto_to_header_item).collect(),
                subprotocols: w.subprotocols,
                initial_message: w.initial_message,
            }),
            sse: spec_dto.sse.map(|s| SseSpec {
                url: s.url,
                headers: s.headers.into_iter().map(dto_to_header_item).collect(),
            }),
            mcp: spec_dto.mcp.map(|m| McpSpec {
                transport: m.transport,
                endpoint: m.endpoint,
                command: m.command,
                args: m.args,
            }),
        };

        write_yaml_lf(&target, &spec).map_err(|err| err.to_string())?;
        let inherited = resolve_folder_inheritance(&root, &rel_posix).ok();
        let item = request_spec_to_dto_with_inheritance(spec, Some(rel_posix), inherited);
        Ok(CollectionNodeDto::Request(Box::new(item)))
    }

    pub fn delete_workspace_request(&self, relative_path: &str) -> Result<(), String> {
        let root = self.require_workspace_root()?;
        let rel_posix = normalize_collection_rel_path(relative_path, None, false)?;
        if rel_posix == "collections" {
            return Err("cannot delete collections root directory".to_owned());
        }
        let target =
            resolve_workspace_rel_path(&root, &rel_posix).map_err(|err| err.to_string())?;
        let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if target.is_dir() {
            return Err("delete_workspace_request only deletes request files; use delete_workspace_folder for folders".to_owned());
        }
        if !target.is_file() {
            return Err(format!("request file not found: `{rel_posix}`"));
        }
        if file_name == "_folder.yaml" || !file_name.ends_with(".req.yaml") {
            return Err("only *.req.yaml request files can be deleted".to_owned());
        }
        fs::remove_file(&target).map_err(|err| err.to_string())?;
        Ok(())
    }

    pub fn delete_workspace_folder(&self, relative_path: &str) -> Result<(), String> {
        let root = self.require_workspace_root()?;
        let rel_posix = normalize_collection_rel_path(relative_path, None, false)?;
        if rel_posix == "collections" {
            return Err("cannot delete collections root directory".to_owned());
        }
        let target =
            resolve_workspace_rel_path(&root, &rel_posix).map_err(|err| err.to_string())?;
        let meta = fs::symlink_metadata(&target)
            .map_err(|_| format!("folder not found: `{rel_posix}`"))?;
        if meta.file_type().is_symlink() {
            return Err("refusing to delete symlinked folder".to_owned());
        }
        if !meta.is_dir() {
            return Err(format!("path is not a folder: `{rel_posix}`"));
        }
        fs::remove_dir_all(&target).map_err(|err| err.to_string())?;
        Ok(())
    }

    pub fn create_workspace_folder(
        &self,
        relative_path: &str,
        name: &str,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let display_name = name.trim();
        if display_name.is_empty() {
            return Err("folder name must not be empty".to_owned());
        }
        let slug = slugify_segment(display_name);
        let parent_rel = if relative_path.trim().is_empty() {
            "collections".to_owned()
        } else {
            normalize_collection_rel_path(relative_path, None, false)?
        };
        let combined = unique_folder_rel_path(&root, &parent_rel, &slug)?;
        let target_dir =
            resolve_workspace_rel_path(&root, &combined).map_err(|err| err.to_string())?;
        fs::create_dir_all(&target_dir).map_err(|err| err.to_string())?;

        let folder_spec = FolderSpec {
            schema_version: SCHEMA_VERSION,
            name: display_name.to_owned(),
            sort_order: 0,
            headers: Vec::new(),
            auth: None,
            variables: BTreeMap::new(),
        };
        write_yaml_lf(&target_dir.join(FOLDER_META_FILENAME), &folder_spec)
            .map_err(|err| err.to_string())?;

        Ok(CollectionNodeDto::Folder {
            id: format!("folder_{}", combined.replace('/', "_")),
            kind: "folder".to_owned(),
            name: display_name.to_owned(),
            relative_path: Some(combined),
            headers: Vec::new(),
            auth: None,
            variables: BTreeMap::new(),
            children: Vec::new(),
        })
    }

    pub fn move_workspace_node(
        &self,
        source_path: &str,
        target_folder_path: &str,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let src_rel = normalize_collection_rel_path(source_path, None, false)?;
        if src_rel == "collections" {
            return Err("cannot move collections root directory".to_owned());
        }
        let src_abs = resolve_workspace_rel_path(&root, &src_rel).map_err(|err| err.to_string())?;
        let src_meta = fs::symlink_metadata(&src_abs)
            .map_err(|_| format!("source node not found: `{src_rel}`"))?;
        if src_meta.file_type().is_symlink() {
            return Err("refusing to move symlinked path".to_owned());
        }

        let target_folder_rel = if target_folder_path.trim().is_empty() {
            "collections".to_owned()
        } else {
            normalize_collection_rel_path(target_folder_path, None, false)?
        };
        let target_dir_abs =
            resolve_workspace_rel_path(&root, &target_folder_rel).map_err(|err| err.to_string())?;
        if target_folder_rel == "collections" {
            fs::create_dir_all(&target_dir_abs).map_err(|err| err.to_string())?;
        }
        if !target_dir_abs.is_dir() {
            return Err(format!("target folder not found: `{target_folder_rel}`"));
        }

        let is_dir = src_meta.is_dir();
        if !is_dir && !src_rel.ends_with(".req.yaml") {
            return Err(format!("unsupported workspace node: `{src_rel}`"));
        }
        if is_dir
            && (target_folder_rel == src_rel
                || target_folder_rel.starts_with(&format!("{src_rel}/")))
        {
            return Err("cannot move a folder into itself or one of its descendants".to_owned());
        }

        let src_file_name = src_abs
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "source node has invalid filename".to_owned())?
            .to_owned();

        // No-op if already directly inside target folder.
        let src_parent_rel = src_rel
            .rsplit_once('/')
            .map_or("collections", |(parent, _)| parent);
        if src_parent_rel == target_folder_rel {
            return if is_dir {
                load_single_folder_node(&root, &src_rel)
            } else {
                load_single_request_node(&root, &src_rel)
            };
        }

        let dest_rel = if is_dir {
            unique_folder_rel_path(&root, &target_folder_rel, &src_file_name)?
        } else {
            let stem = src_file_name
                .strip_suffix(".req.yaml")
                .unwrap_or(&src_file_name);
            unique_request_rel_path(&root, &target_folder_rel, stem)?
        };
        let dest_abs =
            resolve_workspace_rel_path(&root, &dest_rel).map_err(|err| err.to_string())?;

        fs::rename(&src_abs, &dest_abs).map_err(|err| format!("failed to move node: {err}"))?;

        if is_dir {
            load_single_folder_node(&root, &dest_rel)
        } else {
            load_single_request_node(&root, &dest_rel)
        }
    }

    pub fn rename_workspace_node(
        &self,
        relative_path: &str,
        new_name: &str,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let trimmed_name = new_name.trim();
        if trimmed_name.is_empty() {
            return Err("new name must not be empty".to_owned());
        }
        let rel = normalize_collection_rel_path(relative_path, None, false)?;
        if rel == "collections" {
            return Err("cannot rename collections root directory".to_owned());
        }
        let abs = resolve_workspace_rel_path(&root, &rel).map_err(|err| err.to_string())?;
        let meta =
            fs::symlink_metadata(&abs).map_err(|_| format!("workspace node not found: `{rel}`"))?;
        if meta.file_type().is_symlink() {
            return Err("refusing to rename symlinked path".to_owned());
        }

        let parent_rel = rel
            .rsplit_once('/')
            .map_or("collections", |(parent, _)| parent);
        let slug = slugify_segment(trimmed_name);

        if meta.is_dir() {
            let meta_file = abs.join(FOLDER_META_FILENAME);
            let mut folder_spec = if meta_file.is_file() {
                read_yaml::<FolderSpec>(&meta_file).unwrap_or_default()
            } else {
                FolderSpec::default()
            };
            folder_spec.schema_version = SCHEMA_VERSION;
            trimmed_name.clone_into(&mut folder_spec.name);
            write_yaml_lf(&meta_file, &folder_spec).map_err(|err| err.to_string())?;

            let desired_rel = format!("{parent_rel}/{slug}");
            let final_rel = if desired_rel.eq_ignore_ascii_case(&rel) {
                rel
            } else {
                let unique = unique_folder_rel_path(&root, parent_rel, &slug)?;
                let dest_abs =
                    resolve_workspace_rel_path(&root, &unique).map_err(|err| err.to_string())?;
                fs::rename(&abs, &dest_abs)
                    .map_err(|err| format!("failed to rename folder: {err}"))?;
                unique
            };
            load_single_folder_node(&root, &final_rel)
        } else if meta.is_file() && rel.ends_with(".req.yaml") {
            let mut spec: RequestSpec = read_yaml(&abs).map_err(|err| err.to_string())?;
            trimmed_name.clone_into(&mut spec.name);
            let desired_rel = format!("{parent_rel}/{slug}.req.yaml");
            let final_rel = if desired_rel.eq_ignore_ascii_case(&rel) {
                write_yaml_lf(&abs, &spec).map_err(|err| err.to_string())?;
                rel
            } else {
                let unique = unique_request_rel_path(&root, parent_rel, &slug)?;
                let dest_abs =
                    resolve_workspace_rel_path(&root, &unique).map_err(|err| err.to_string())?;
                write_yaml_lf(&dest_abs, &spec).map_err(|err| err.to_string())?;
                let _ = fs::remove_file(&abs);
                unique
            };
            load_single_request_node(&root, &final_rel)
        } else {
            Err(format!("unsupported workspace node: `{rel}`"))
        }
    }

    pub fn duplicate_workspace_request(
        &self,
        relative_path: &str,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let rel = normalize_collection_rel_path(relative_path, None, true)?;
        let src_abs = resolve_workspace_rel_path(&root, &rel).map_err(|err| err.to_string())?;
        if !src_abs.is_file() {
            return Err(format!("request file not found: `{rel}`"));
        }

        let mut spec: RequestSpec = read_yaml(&src_abs).map_err(|err| err.to_string())?;
        spec.id = format!("req_{}", Ulid::new());
        spec.name = format!("{} (Copy)", spec.name.trim());

        let parent_rel = rel
            .rsplit_once('/')
            .map_or("collections", |(parent, _)| parent);
        let file_name = src_abs
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("request.req.yaml");
        let base_stem = file_name.strip_suffix(".req.yaml").unwrap_or(file_name);
        let copy_stem = format!("{base_stem}-copy");
        let dest_rel = unique_request_rel_path(&root, parent_rel, &copy_stem)?;
        let dest_abs =
            resolve_workspace_rel_path(&root, &dest_rel).map_err(|err| err.to_string())?;

        write_yaml_lf(&dest_abs, &spec).map_err(|err| err.to_string())?;
        load_single_request_node(&root, &dest_rel)
    }

    pub fn save_folder_meta(
        &self,
        args: SaveFolderMetaArgsDto,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let folder_rel = if args.relative_path.trim().is_empty() {
            "collections".to_owned()
        } else {
            normalize_collection_rel_path(&args.relative_path, None, false)?
        };
        let dir = resolve_workspace_rel_path(&root, &folder_rel).map_err(|err| err.to_string())?;
        if !dir.is_dir() {
            return Err(format!("folder not found: `{folder_rel}`"));
        }

        let meta_file = dir.join(FOLDER_META_FILENAME);
        let mut spec = if meta_file.is_file() {
            read_yaml::<FolderSpec>(&meta_file).unwrap_or_default()
        } else {
            FolderSpec::default()
        };
        spec.schema_version = SCHEMA_VERSION;

        if let Some(name) = args.name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                trimmed.clone_into(&mut spec.name);
            }
        }
        if let Some(headers) = args.headers {
            spec.headers = headers.into_iter().map(dto_to_header_item).collect();
        }
        if let Some(auth) = args.auth {
            let scheme = auth.scheme.trim().to_ascii_lowercase();
            if scheme.is_empty() || scheme == "inherit" {
                spec.auth = None;
            } else if scheme == "none" {
                spec.auth = Some(FolderAuthConfig {
                    scheme: "none".to_owned(),
                    params: BTreeMap::new(),
                });
            } else {
                spec.auth = Some(dto_to_folder_auth(auth));
            }
        }
        if let Some(variables) = args.variables {
            spec.variables = variables;
        }

        write_yaml_lf(&meta_file, &spec).map_err(|err| err.to_string())?;
        load_single_folder_node(&root, &folder_rel)
    }

    // -----------------------------------------------------------------------
    // Saved Response Examples & Mock Server Bridge
    // -----------------------------------------------------------------------

    pub fn save_response_example(
        &self,
        relative_path: &str,
        example: SaveResponseExampleInputDto,
    ) -> Result<CollectionNodeDto, String> {
        let root = self.require_workspace_root()?;
        let rel = normalize_collection_rel_path(relative_path, None, true)?;
        let abs = resolve_workspace_rel_path(&root, &rel).map_err(|err| err.to_string())?;
        if !abs.is_file() {
            return Err(format!("request file not found: `{rel}`"));
        }

        let mut spec: RequestSpec = read_yaml(&abs).map_err(|err| err.to_string())?;
        let ex_id = example
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("ex_{}", Ulid::new()));
        let ex_name = if example.name.trim().is_empty() {
            format!("HTTP {}", example.status)
        } else {
            example.name.trim().to_owned()
        };
        let entry = SavedResponseExample {
            id: ex_id.clone(),
            name: ex_name,
            status: example.status,
            headers: example.headers,
            body: truncate_utf8_bytes(&example.body, MAX_SAVED_EXAMPLE_BODY_BYTES),
            content_type: example.content_type,
            created_at: now_rfc3339(),
        };

        if let Some(existing) = spec.examples.iter_mut().find(|e| e.id == ex_id) {
            *existing = entry;
        } else {
            if spec.examples.len() >= MAX_SAVED_EXAMPLES_PER_REQUEST {
                return Err(format!(
                    "request already has the maximum of {MAX_SAVED_EXAMPLES_PER_REQUEST} saved examples"
                ));
            }
            spec.examples.push(entry);
        }

        write_yaml_lf(&abs, &spec).map_err(|err| err.to_string())?;
        load_single_request_node(&root, &rel)
    }

    pub fn delete_response_example(
        &self,
        relative_path: &str,
        example_id: &str,
    ) -> Result<(), String> {
        let root = self.require_workspace_root()?;
        let rel = normalize_collection_rel_path(relative_path, None, true)?;
        let abs = resolve_workspace_rel_path(&root, &rel).map_err(|err| err.to_string())?;
        if !abs.is_file() {
            return Err(format!("request file not found: `{rel}`"));
        }

        let mut spec: RequestSpec = read_yaml(&abs).map_err(|err| err.to_string())?;
        let before = spec.examples.len();
        spec.examples.retain(|e| e.id != example_id);
        if spec.examples.len() != before {
            write_yaml_lf(&abs, &spec).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    pub async fn serve_examples_in_mock(
        &self,
        port: Option<u16>,
    ) -> Result<MockServerStateDto, String> {
        let root = self.require_workspace_root()?;
        let loaded = load_workspace_requests(&root).map_err(|err| err.to_string())?;
        let mut routes: Vec<MockRouteConfigDto> = Vec::new();
        let mut seen_keys: HashSet<(String, String)> = HashSet::new();

        for item in loaded {
            let Some(http) = &item.request.http else {
                continue;
            };
            if item.request.examples.is_empty() {
                continue;
            }
            let route_path = extract_mock_route_path(&http.url);
            let method = http.method.trim().to_ascii_uppercase();
            for example in &item.request.examples {
                let key = (method.clone(), route_path.clone());
                if !seen_keys.insert(key) {
                    continue;
                }
                routes.push(MockRouteConfigDto {
                    id: format!("exmock_{}", example.id),
                    method: method.clone(),
                    path: route_path.clone(),
                    status: example.status,
                    latency_ms: 0,
                    error_rate: 0.0,
                    body: example.body.clone(),
                    enabled: true,
                });
            }
        }

        if routes.is_empty() {
            return Err("no saved response examples found in workspace".to_owned());
        }

        self.start_mock_server(port.unwrap_or(0), routes).await
    }

    // -----------------------------------------------------------------------
    // Data-Driven Collection Runner IPC
    // -----------------------------------------------------------------------

    pub async fn run_collection(
        &self,
        folder_path: Option<String>,
        env_name: Option<String>,
        stop_on_error: bool,
    ) -> Result<CollectionRunReportDto, String> {
        self.run_collection_with_options(RunCollectionOptionsDto {
            folder_path,
            env_name,
            stop_on_error,
            iterations: None,
            delay_ms: None,
            data_csv: None,
            data_json: None,
        })
        .await
    }

    #[allow(clippy::too_many_lines)]
    pub async fn run_collection_with_options(
        &self,
        opts: RunCollectionOptionsDto,
    ) -> Result<CollectionRunReportDto, String> {
        let root = self.require_workspace_root()?;
        let clean_folder = match opts
            .folder_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(rel) => normalize_collection_rel_path(rel, None, false)?,
            None => "collections".to_owned(),
        };
        let search_dir =
            resolve_workspace_rel_path(&root, &clean_folder).map_err(|err| err.to_string())?;
        if !search_dir.is_dir() {
            return Err(format!("collection folder not found: `{clean_folder}`"));
        }

        let data_rows =
            parse_runner_data_rows(opts.data_csv.as_deref(), opts.data_json.as_deref())?;
        let mut warnings = Vec::new();
        let iterations = match opts.iterations {
            Some(n) => {
                if n > MAX_COLLECTION_ITERATIONS {
                    warnings.push(format!(
                        "requested {n} iterations; capped at {MAX_COLLECTION_ITERATIONS}"
                    ));
                }
                n.clamp(1, MAX_COLLECTION_ITERATIONS)
            }
            None => {
                if data_rows.is_empty() {
                    1
                } else {
                    if data_rows.len() > MAX_COLLECTION_ITERATIONS {
                        warnings.push(format!(
                            "data source had {} rows; truncated to {MAX_COLLECTION_ITERATIONS} iterations",
                            data_rows.len()
                        ));
                    }
                    data_rows.len().clamp(1, MAX_COLLECTION_ITERATIONS)
                }
            }
        };
        let delay_ms = opts.delay_ms.unwrap_or(0).min(MAX_COLLECTION_DELAY_MS);

        // Load all requests with `_folder.yaml` inheritance in deterministic sort order.
        let loaded_all = load_workspace_requests(&root).map_err(|err| err.to_string())?;
        let folder_prefix = format!("{clean_folder}/");
        let loaded_requests: Vec<_> = loaded_all
            .into_iter()
            .filter(|item| {
                clean_folder == "collections" || item.rel_path.starts_with(&folder_prefix)
            })
            .collect();

        let (base_env_stack, _) = self.build_environment_stack(opts.env_name.as_deref(), None)?;
        let secrets_map: BTreeMap<String, SecretString> =
            self.known_secrets()?.into_iter().collect();
        let initial_chains: BTreeMap<String, serde_json::Value> = {
            let guard = self
                .chain_responses
                .read()
                .map_err(|_| "failed to acquire chain store read lock".to_owned())?;
            guard.clone()
        };

        let mut cases = Vec::with_capacity(loaded_requests.len() * iterations);
        let mut total_duration_ms = 0.0f64;
        let mut stopped_early = false;
        let mut executed_any = false;

        'outer: for iter_idx in 0..iterations {
            let iteration = iter_idx + 1;
            let mut env_stack = base_env_stack.clone();
            if !data_rows.is_empty() {
                let row = &data_rows[iter_idx % data_rows.len()];
                for (k, v) in row {
                    env_stack.runtime_ephemeral.insert(k.clone(), v.clone());
                }
            }
            let mut chain_map = initial_chains.clone();

            for loaded in &loaded_requests {
                let spec = &loaded.request;
                let Some(http) = &spec.http else {
                    continue;
                };

                if executed_any && delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                }
                executed_any = true;

                let mut req_env_stack = env_stack.clone();
                req_env_stack.folder_override = loaded.folder_variables.clone();

                // Check legacy raw YAML keys for backward compatibility (`script` / `radome_script::AssertionRule`).
                let file_path = resolve_workspace_rel_path(&root, &loaded.rel_path)
                    .map_err(|err| err.to_string())?;
                let raw_val = read_yaml::<serde_json::Value>(&file_path).ok();
                let legacy_assertions: Vec<AssertionRule> = raw_val
                    .as_ref()
                    .and_then(|v| v.get("assertions"))
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let pre_script = spec.pre_script.clone().or_else(|| {
                    raw_val
                        .as_ref()
                        .and_then(|v| v.get("pre_script"))
                        .and_then(serde_json::Value::as_str)
                        .map(ToOwned::to_owned)
                });
                let post_script = spec.post_script.clone().or_else(|| {
                    raw_val
                        .as_ref()
                        .and_then(|v| v.get("post_script").or_else(|| v.get("script")))
                        .and_then(serde_json::Value::as_str)
                        .map(ToOwned::to_owned)
                });

                let mut failures = Vec::new();
                let mut logs = Vec::new();

                // 1) Optional pre-script
                if let Some(code) = &pre_script {
                    let sctx = ScriptContext {
                        request: ScriptRequestContext {
                            method: http.method.clone(),
                            url: http.url.clone(),
                            headers: http
                                .headers
                                .iter()
                                .filter(|h| h.enabled)
                                .map(|h| (h.name.clone(), h.value.clone()))
                                .collect(),
                            body: http.body.clone(),
                        },
                        response: None,
                        env: req_env_stack.resolve_all(),
                    };
                    let code_owned = code.clone();
                    match tokio::task::spawn_blocking(move || {
                        execute_script(&code_owned, &sctx, SandboxLimits::default())
                    })
                    .await
                    {
                        Ok(Ok(out)) => {
                            logs.extend(out.logs);
                            for (k, v) in out.env_updates {
                                env_stack.runtime_ephemeral.insert(k.clone(), v.clone());
                                req_env_stack.runtime_ephemeral.insert(k, v);
                            }
                            for k in out.env_unset {
                                env_stack.runtime_ephemeral.remove(&k);
                                req_env_stack.runtime_ephemeral.remove(&k);
                            }
                        }
                        Ok(Err(err)) => failures.push(format!("pre-script error: {err}")),
                        Err(err) => failures.push(format!("pre-script join error: {err}")),
                    }
                }

                let mut tctx = TemplateContext::new()
                    .with_env(req_env_stack.clone())
                    .with_secrets(secrets_map.clone());
                for (k, v) in &chain_map {
                    tctx = tctx.with_chain_response(k.clone(), v.clone());
                }

                // 2) Expand URL + query params
                let mut expanded_url = match self.expand_template_str(&tctx, &http.url) {
                    Ok(u) => u,
                    Err(err) => {
                        failures.push(format!("template URL error: {err}"));
                        cases.push(CollectionRunCaseDto {
                            id: spec.id.clone(),
                            name: spec.name.clone(),
                            relative_path: loaded.rel_path.clone(),
                            method: http.method.clone(),
                            url: http.url.clone(),
                            iteration,
                            passed: false,
                            status: None,
                            duration_ms: 0.0,
                            failures,
                            logs,
                        });
                        if opts.stop_on_error {
                            stopped_early = true;
                            break 'outer;
                        }
                        continue;
                    }
                };

                if !http.query_params.is_empty()
                    && let Ok(mut parsed_u) = Url::parse(&expanded_url)
                {
                    let mut qp_pairs = Vec::new();
                    for qp in http.query_params.iter().filter(|q| q.enabled) {
                        match (
                            self.expand_template_str(&tctx, &qp.name),
                            self.expand_template_str(&tctx, &qp.value),
                        ) {
                            (Ok(k), Ok(v)) if !k.trim().is_empty() => qp_pairs.push((k, v)),
                            (Err(err), _) | (_, Err(err)) => {
                                failures.push(format!("template query param error: {err}"));
                                break;
                            }
                            _ => {}
                        }
                    }
                    if !qp_pairs.is_empty() {
                        let mut ser = parsed_u.query_pairs_mut();
                        for (k, v) in qp_pairs {
                            ser.append_pair(&k, &v);
                        }
                        drop(ser);
                        expanded_url = parsed_u.to_string();
                    }
                }

                // 3) Expand merged headers (folder + request own)
                let mut expanded_headers = Vec::new();
                for h in http.headers.iter().filter(|h| h.enabled) {
                    match (
                        self.expand_template_str(&tctx, &h.name),
                        self.expand_template_str(&tctx, &h.value),
                    ) {
                        (Ok(k), Ok(v)) => expanded_headers.push((k, v)),
                        (Err(err), _) | (_, Err(err)) => {
                            failures.push(format!("template header error: {err}"));
                            break;
                        }
                    }
                }

                // 4) Build body according to body_mode
                let (raw_body_bytes, typed_body, default_ct, expanded_body_str) =
                    match build_runner_request_body(self, &tctx, http) {
                        Ok(built) => built,
                        Err(err) => {
                            failures.push(err);
                            (Vec::new(), None, None, None)
                        }
                    };

                if let Some(ct) = default_ct
                    && !expanded_headers
                        .iter()
                        .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                {
                    expanded_headers.push(("Content-Type".to_owned(), ct));
                }

                // 5) Apply effective auth (`None`/empty/`inherit` inherits folder auth; explicit `none` disables auth)
                let request_explicit_none = spec
                    .auth
                    .as_ref()
                    .is_some_and(|a| a.auth_type.trim().eq_ignore_ascii_case("none"));
                let effective_raw_auth: Option<AuthConfigDto> = if request_explicit_none {
                    None
                } else {
                    spec.auth
                        .as_ref()
                        .and_then(request_auth_spec_to_exec_dto)
                        .or_else(|| {
                            loaded
                                .effective_auth
                                .as_ref()
                                .and_then(folder_auth_to_auth_config_dto)
                        })
                };

                let expanded_auth = match &effective_raw_auth {
                    Some(auth) => match expand_auth_config(self, &tctx, auth) {
                        Ok(a) => Some(a),
                        Err(err) => {
                            failures.push(format!("auth template error: {err}"));
                            None
                        }
                    },
                    None => None,
                };

                let is_digest = expanded_auth
                    .as_ref()
                    .is_some_and(|a| a.auth_type.eq_ignore_ascii_case("digest"));

                if failures.is_empty()
                    && let Some(auth) = &expanded_auth
                    && !is_digest
                    && let Err(err) = apply_auth_config(
                        self,
                        auth,
                        &http.method,
                        &mut expanded_url,
                        &mut expanded_headers,
                        &raw_body_bytes,
                    )
                {
                    failures.push(format!("auth error: {err}"));
                }

                if !failures.is_empty() {
                    cases.push(CollectionRunCaseDto {
                        id: spec.id.clone(),
                        name: spec.name.clone(),
                        relative_path: loaded.rel_path.clone(),
                        method: http.method.clone(),
                        url: expanded_url,
                        iteration,
                        passed: false,
                        status: None,
                        duration_ms: 0.0,
                        failures,
                        logs,
                    });
                    if opts.stop_on_error {
                        stopped_early = true;
                        break 'outer;
                    }
                    continue;
                }

                let use_cookies = spec
                    .settings
                    .as_ref()
                    .and_then(|s| s.use_cookie_jar)
                    .unwrap_or(true);
                if use_cookies {
                    self.apply_cookies_to_request(&expanded_url, &mut expanded_headers);
                }

                let tls_configs = match spec
                    .settings
                    .as_ref()
                    .and_then(|s| s.tls_skip_verify_host.as_ref())
                    .filter(|h| !h.trim().is_empty())
                {
                    Some(skip_host) => build_tls_configs(
                        &expanded_url,
                        Some(&TlsConfigDto {
                            ca_cert_path: String::new(),
                            client_cert_path: String::new(),
                            client_key_path: String::new(),
                            danger_skip_verify_for_host: Some(skip_host.clone()),
                        }),
                    )
                    .unwrap_or_default(),
                    None => Vec::new(),
                };

                let max_redirects = spec
                    .settings
                    .as_ref()
                    .and_then(|s| s.max_redirects)
                    .unwrap_or(radome_protocols::DEFAULT_MAX_REDIRECTS);

                let request_body_for_input = if typed_body.is_some()
                    || (raw_body_bytes.is_empty() && expanded_body_str.is_none())
                {
                    None
                } else {
                    Some(raw_body_bytes)
                };

                let input = HttpRequestInput {
                    method: http.method.clone(),
                    url: expanded_url.clone(),
                    headers: expanded_headers.clone(),
                    body: request_body_for_input.clone(),
                    max_redirects,
                };
                let options = HttpExecutionOptions {
                    body: typed_body.clone(),
                    tls_configs: tls_configs.clone(),
                    proxy: None,
                    measure_connection_timing: false,
                    follow_redirects: spec.settings.as_ref().and_then(|s| s.follow_redirects),
                    max_redirects: spec.settings.as_ref().and_then(|s| s.max_redirects),
                    timeout_ms: spec.settings.as_ref().and_then(|s| s.timeout_ms),
                };

                let exec_outcome = match self.http_engine.execute_detailed(&input, &options).await {
                    Ok(mut detailed) => {
                        let mut retry_err = None;
                        if is_digest
                            && detailed.result.status == 401
                            && let Some(auth) = &expanded_auth
                            && let Some((_, www_auth)) =
                                detailed.result.headers.iter().find(|(k, v)| {
                                    k.eq_ignore_ascii_case("www-authenticate")
                                        && v.trim_start()
                                            .get(..6)
                                            .is_some_and(|p| p.eq_ignore_ascii_case("digest"))
                                })
                        {
                            let orig_url = Url::parse(&expanded_url);
                            let final_url_str = detailed.result.final_url.clone();
                            let final_url = Url::parse(&final_url_str);
                            if let (Ok(ou), Ok(fu)) = (orig_url, final_url)
                                && is_same_origin(&ou, &fu)
                            {
                                match parse_digest_challenge(www_auth).and_then(|challenge| {
                                    let request_uri = match fu.query() {
                                        Some(q) => format!("{}?{q}", fu.path()),
                                        None => fu.path().to_owned(),
                                    };
                                    let creds = DigestCredentials {
                                        username: auth.username.clone().unwrap_or_default(),
                                        password: Zeroizing::new(
                                            auth.password.clone().unwrap_or_default(),
                                        ),
                                    };
                                    build_digest_authorization(
                                        &challenge,
                                        &creds,
                                        &http.method,
                                        &request_uri,
                                        None,
                                        1,
                                    )
                                }) {
                                    Ok(digest_header) => {
                                        let mut retry_headers = expanded_headers.clone();
                                        set_or_replace_header(
                                            &mut retry_headers,
                                            "Authorization",
                                            digest_header.as_str(),
                                        );
                                        let retry_input = HttpRequestInput {
                                            method: http.method.clone(),
                                            url: final_url_str,
                                            headers: retry_headers,
                                            body: request_body_for_input,
                                            max_redirects: 0,
                                        };
                                        let retry_options = HttpExecutionOptions {
                                            body: typed_body,
                                            tls_configs,
                                            proxy: None,
                                            measure_connection_timing: false,
                                            follow_redirects: Some(false),
                                            max_redirects: Some(0),
                                            timeout_ms: spec
                                                .settings
                                                .as_ref()
                                                .and_then(|s| s.timeout_ms),
                                        };
                                        match self
                                            .http_engine
                                            .execute_detailed(&retry_input, &retry_options)
                                            .await
                                        {
                                            Ok(retried) => {
                                                let prev =
                                                    std::mem::replace(&mut detailed, retried);
                                                remove_evicted_spill_file(Some(prev.result));
                                            }
                                            Err(err) => retry_err = Some(err),
                                        }
                                    }
                                    Err(err) => {
                                        failures
                                            .push(format!("digest auth challenge error: {err}"));
                                    }
                                }
                            }
                        }
                        if let Some(err) = retry_err {
                            Err(err)
                        } else {
                            Ok(detailed)
                        }
                    }
                    Err(err) => Err(err),
                };

                match exec_outcome {
                    Ok(detailed) => {
                        let res = detailed.result;
                        let duration_ms = res.timing.total_ms;
                        total_duration_ms += duration_ms;
                        if use_cookies {
                            self.capture_response_cookies(&res.final_url, &res.headers);
                        }

                        let body_text = match &res.payload {
                            PayloadStorage::Inline { bytes } => {
                                String::from_utf8_lossy(bytes).into_owned()
                            }
                            PayloadStorage::SpilledFile { path, .. } => {
                                let (bytes, truncated) =
                                    read_spilled_bounded(path, MAX_RUNNER_SPILLED_READ_BYTES);
                                let _ = fs::remove_file(path);
                                if truncated {
                                    logs.push(format!(
                                        "response body exceeded {MAX_RUNNER_SPILLED_READ_BYTES} bytes and was truncated for runner assertions/scripts"
                                    ));
                                }
                                String::from_utf8_lossy(&bytes).into_owned()
                            }
                        };

                        if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&body_text)
                        {
                            // Apply declarative chain extraction rules into runtime env.
                            for rule in spec.chain_rules.iter().filter(|r| r.enabled) {
                                if let Some(extracted) =
                                    extract_json_path(&json_val, &rule.json_path)
                                {
                                    let val_str = json_value_to_env_string(extracted);
                                    env_stack
                                        .runtime_ephemeral
                                        .insert(rule.variable_name.clone(), val_str.clone());
                                    req_env_stack
                                        .runtime_ephemeral
                                        .insert(rule.variable_name.clone(), val_str);
                                }
                            }
                            chain_map.insert(spec.id.clone(), json_val.clone());
                            chain_map.insert("last".to_owned(), json_val);
                        }

                        let enabled_spec_assertions: Vec<&RequestAssertionSpec> =
                            spec.assertions.iter().filter(|a| a.enabled).collect();
                        let has_checks = !enabled_spec_assertions.is_empty()
                            || !legacy_assertions.is_empty()
                            || post_script.is_some();

                        let snap = ResponseSnapshot {
                            status: res.status,
                            duration_ms,
                            headers: &res.headers,
                            body_text: &body_text,
                        };

                        for rule in &enabled_spec_assertions {
                            if let Err(msg) = evaluate_request_assertion(&snap, rule) {
                                failures.push(format!("assertion failed: {msg}"));
                            }
                        }

                        if !legacy_assertions.is_empty() {
                            for outcome in evaluate_assertions(&snap, &legacy_assertions) {
                                if !outcome.passed {
                                    failures.push(format!("assertion failed: {}", outcome.message));
                                }
                            }
                        }

                        if let Some(code) = &post_script {
                            let sctx = ScriptContext {
                                request: ScriptRequestContext {
                                    method: http.method.clone(),
                                    url: expanded_url.clone(),
                                    headers: expanded_headers,
                                    body: expanded_body_str,
                                },
                                response: Some(ScriptResponseContext {
                                    status: res.status,
                                    duration_ms,
                                    headers: res.headers.clone(),
                                    body_text,
                                }),
                                env: req_env_stack.resolve_all(),
                            };
                            let code_owned = code.clone();
                            match tokio::task::spawn_blocking(move || {
                                execute_script(&code_owned, &sctx, SandboxLimits::default())
                            })
                            .await
                            {
                                Ok(Ok(out)) => {
                                    logs.extend(out.logs);
                                    for (k, v) in out.env_updates {
                                        env_stack.runtime_ephemeral.insert(k, v);
                                    }
                                    for k in out.env_unset {
                                        env_stack.runtime_ephemeral.remove(&k);
                                    }
                                    for t in out.tests {
                                        if !t.passed {
                                            failures.push(format!(
                                                "script test `{}` failed: {}",
                                                t.name,
                                                t.error.unwrap_or_else(|| "failed".to_owned())
                                            ));
                                        }
                                    }
                                }
                                Ok(Err(err)) => failures.push(format!("post-script error: {err}")),
                                Err(err) => {
                                    failures.push(format!("post-script join error: {err}"));
                                }
                            }
                        }

                        if !has_checks && res.status >= 400 {
                            failures.push(format!("HTTP {}", res.status));
                        }

                        let passed = failures.is_empty();
                        cases.push(CollectionRunCaseDto {
                            id: spec.id.clone(),
                            name: spec.name.clone(),
                            relative_path: loaded.rel_path.clone(),
                            method: http.method.clone(),
                            url: expanded_url,
                            iteration,
                            passed,
                            status: Some(res.status),
                            duration_ms,
                            failures,
                            logs,
                        });
                        if !passed && opts.stop_on_error {
                            stopped_early = true;
                            break 'outer;
                        }
                    }
                    Err(err) => {
                        failures.push(err.to_string());
                        cases.push(CollectionRunCaseDto {
                            id: spec.id.clone(),
                            name: spec.name.clone(),
                            relative_path: loaded.rel_path.clone(),
                            method: http.method.clone(),
                            url: expanded_url,
                            iteration,
                            passed: false,
                            status: None,
                            duration_ms: 0.0,
                            failures,
                            logs,
                        });
                        if opts.stop_on_error {
                            stopped_early = true;
                            break 'outer;
                        }
                    }
                }
            }
        }

        let passed = cases.iter().filter(|c| c.passed).count();
        let failed = cases.len() - passed;

        let junit_xml = render_junit_xml(
            &clean_folder,
            cases.len(),
            failed,
            total_duration_ms,
            &cases,
        );
        let report_json = serde_json::to_string_pretty(&serde_json::json!({
            "folderPath": clean_folder,
            "envName": opts.env_name,
            "iterations": iterations,
            "total": cases.len(),
            "passed": passed,
            "failed": failed,
            "totalDurationMs": total_duration_ms,
            "stoppedEarly": stopped_early,
            "warnings": warnings,
            "cases": cases,
        }))
        .unwrap_or_else(|_| "{}".to_owned());

        Ok(CollectionRunReportDto {
            folder_path: clean_folder,
            env_name: opts.env_name,
            iterations,
            total: cases.len(),
            passed,
            failed,
            total_duration_ms,
            stopped_early,
            cases,
            warnings,
            junit_xml,
            report_json,
        })
    }
}

// ============================================================================
// Helpers
// ============================================================================

fn collect_resolved_variables(
    stack: &EnvironmentStack,
    secrets: &BTreeMap<String, SecretString>,
) -> Vec<ResolvedVariableInfoDto> {
    let mut winning: BTreeMap<String, (String, &'static str)> = BTreeMap::new();
    let layers: [(&BTreeMap<String, String>, &'static str); 5] = [
        (&stack.global, "global"),
        (&stack.workspace_base, "base"),
        (&stack.sub_environment, "env"),
        (&stack.folder_override, "folder"),
        (&stack.runtime_ephemeral, "runtime"),
    ];
    for (map, layer_name) in layers {
        for (k, v) in map {
            winning.insert(k.clone(), (v.clone(), layer_name));
        }
    }

    let mut out: Vec<ResolvedVariableInfoDto> = Vec::with_capacity(winning.len() + secrets.len());
    for (key, (val, layer)) in winning {
        let is_secret =
            val.trim().starts_with("$secret:") || radome_compat::looks_like_secret_key(&key);
        let masked_value = if is_secret {
            "••••".to_owned()
        } else {
            val
        };
        out.push(ResolvedVariableInfoDto {
            key,
            masked_value,
            layer: layer.to_owned(),
            is_secret,
        });
    }
    for secret_key in secrets.keys() {
        out.push(ResolvedVariableInfoDto {
            key: secret_key.clone(),
            masked_value: "••••".to_owned(),
            layer: "vault".to_owned(),
            is_secret: true,
        });
    }
    out
}

type BuiltRunnerBody = (Vec<u8>, Option<HttpBody>, Option<String>, Option<String>);

#[allow(clippy::too_many_lines)]
fn build_runner_request_body(
    state: &AppCoreState,
    tctx: &TemplateContext,
    http: &HttpSpec,
) -> Result<BuiltRunnerBody, String> {
    match http.body_mode.as_deref() {
        Some("form") => {
            let encoded = if http.form_fields.is_empty() {
                match &http.body {
                    Some(b) => Some(state.expand_template_str(tctx, b)?),
                    None => None,
                }
            } else {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                for field in http.form_fields.iter().filter(|f| f.enabled) {
                    let k = state.expand_template_str(tctx, &field.name)?;
                    let v = state.expand_template_str(tctx, &field.value)?;
                    ser.append_pair(&k, &v);
                }
                Some(ser.finish())
            };
            let raw = encoded
                .as_deref()
                .map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((
                raw,
                None,
                Some("application/x-www-form-urlencoded".to_owned()),
                encoded,
            ))
        }
        Some("multipart") => {
            let mut parts = Vec::new();
            let mut total_bytes = 0usize;
            for field in http.multipart_fields.iter().filter(|f| f.enabled) {
                let name = state.expand_template_str(tctx, &field.name)?;
                let is_file = field
                    .kind
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case("file"))
                    || field
                        .file_path
                        .as_deref()
                        .is_some_and(|p| !p.trim().is_empty());
                if is_file {
                    let Some(fp) = field
                        .file_path
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        return Err(format!("multipart file `{name}` missing filePath"));
                    };
                    let meta = fs::metadata(fp)
                        .map_err(|err| format!("failed to open multipart file `{fp}`: {err}"))?;
                    if !meta.is_file() {
                        return Err(format!("multipart file `{fp}` must be a regular file"));
                    }
                    if meta.len() > MAX_REQUEST_BODY_BYTES as u64 {
                        return Err(format!("multipart file `{fp}` exceeds size limit"));
                    }
                    let data = fs::read(fp)
                        .map_err(|err| format!("failed to read multipart file `{fp}`: {err}"))?;
                    total_bytes = total_bytes.saturating_add(data.len());
                    if total_bytes > MAX_REQUEST_BODY_BYTES {
                        return Err("multipart payload exceeds size limit".to_owned());
                    }
                    let file_name = field.file_name.clone().or_else(|| {
                        Path::new(fp)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(ToOwned::to_owned)
                    });
                    let ct = field.content_type.clone().unwrap_or_else(|| {
                        detect_mime_type(file_name.as_deref(), &data).to_owned()
                    });
                    parts.push(MultipartPart {
                        name,
                        file_name,
                        content_type: Some(ct),
                        data,
                    });
                } else {
                    let val =
                        state.expand_template_str(tctx, field.value.as_deref().unwrap_or(""))?;
                    total_bytes = total_bytes.saturating_add(val.len());
                    if total_bytes > MAX_REQUEST_BODY_BYTES {
                        return Err("multipart payload exceeds size limit".to_owned());
                    }
                    parts.push(MultipartPart {
                        name,
                        file_name: None,
                        content_type: field.content_type.clone(),
                        data: val.into_bytes(),
                    });
                }
            }
            Ok((Vec::new(), Some(HttpBody::Multipart { parts }), None, None))
        }
        Some("binary") => {
            let Some(fp) = http
                .binary_file_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return Ok((Vec::new(), None, None, None));
            };
            let meta = fs::metadata(fp)
                .map_err(|err| format!("failed to open binary file `{fp}`: {err}"))?;
            if !meta.is_file() {
                return Err(format!("binary file `{fp}` must be a regular file"));
            }
            if meta.len() > MAX_REQUEST_BODY_BYTES as u64 {
                return Err(format!("binary file `{fp}` exceeds size limit"));
            }
            let bytes =
                fs::read(fp).map_err(|err| format!("failed to read binary file `{fp}`: {err}"))?;
            let ct = http.binary_content_type.clone().unwrap_or_else(|| {
                detect_mime_type(http.binary_file_name.as_deref(), &bytes).to_owned()
            });
            Ok((
                bytes.clone(),
                Some(HttpBody::Binary {
                    bytes,
                    content_type: Some(ct.clone()),
                }),
                Some(ct),
                None,
            ))
        }
        Some("xml") => {
            let expanded = match &http.body {
                Some(b) => Some(state.expand_template_str(tctx, b)?),
                None => None,
            };
            let raw = expanded
                .as_deref()
                .map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((raw, None, Some("application/xml".to_owned()), expanded))
        }
        Some("json") => {
            let expanded = match &http.body {
                Some(b) => Some(state.expand_template_str(tctx, b)?),
                None => None,
            };
            let raw = expanded
                .as_deref()
                .map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((raw, None, Some("application/json".to_owned()), expanded))
        }
        _ => {
            let expanded = match &http.body {
                Some(b) => Some(state.expand_template_str(tctx, b)?),
                None => None,
            };
            let raw = expanded
                .as_deref()
                .map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((raw, None, None, expanded))
        }
    }
}

fn evaluate_request_assertion(
    snap: &ResponseSnapshot<'_>,
    rule: &RequestAssertionSpec,
) -> Result<(), String> {
    let target = rule.target.trim().to_ascii_lowercase();
    let op = rule.operator.trim().to_ascii_lowercase();
    let expected = rule.expected.trim();

    let actual_opt: Option<String> = match target.as_str() {
        "status" => Some(snap.status.to_string()),
        "latency_ms" => Some(format!("{:.2}", snap.duration_ms)),
        "header" => snap
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(rule.expression.trim()))
            .map(|(_, v)| v.clone()),
        "body_contains" => Some(snap.body_text.to_owned()),
        "jsonpath" => {
            let parsed = serde_json::from_str::<serde_json::Value>(snap.body_text).ok();
            parsed
                .as_ref()
                .and_then(|json| extract_json_path(json, rule.expression.trim()))
                .map(json_value_to_env_string)
        }
        other => return Err(format!("unsupported assertion target `{other}`")),
    };

    let passed = match op.as_str() {
        "exists" => actual_opt.as_deref().is_some_and(|v| !v.is_empty()),
        "eq" => actual_opt.as_deref() == Some(expected),
        "neq" => actual_opt.as_deref() != Some(expected),
        "contains" => actual_opt.as_deref().is_some_and(|v| v.contains(expected)),
        "lt" => {
            let lhs = actual_opt.as_deref().and_then(|s| s.parse::<f64>().ok());
            let rhs = expected.parse::<f64>().ok();
            matches!((lhs, rhs), (Some(a), Some(b)) if a < b)
        }
        "gt" => {
            let lhs = actual_opt.as_deref().and_then(|s| s.parse::<f64>().ok());
            let rhs = expected.parse::<f64>().ok();
            matches!((lhs, rhs), (Some(a), Some(b)) if a > b)
        }
        _ => false,
    };

    if passed {
        Ok(())
    } else {
        Err(format!(
            "{} {} {} {} (actual: {})",
            rule.target,
            rule.expression,
            rule.operator,
            rule.expected,
            actual_opt.as_deref().unwrap_or("<missing>")
        ))
    }
}

fn json_value_to_env_string(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn parse_runner_data_rows(
    data_csv: Option<&str>,
    data_json: Option<&str>,
) -> Result<Vec<BTreeMap<String, String>>, String> {
    if let Some(json_raw) = data_json.map(str::trim).filter(|s| !s.is_empty()) {
        let parsed: serde_json::Value = serde_json::from_str(json_raw)
            .map_err(|err| format!("invalid collection runner dataJson: {err}"))?;
        let Some(arr) = parsed.as_array() else {
            return Err("dataJson must be a JSON array of objects".to_owned());
        };
        let mut rows = Vec::with_capacity(arr.len());
        for (idx, item) in arr.iter().enumerate() {
            let Some(obj) = item.as_object() else {
                return Err(format!("dataJson row {idx} must be a JSON object"));
            };
            let mut row = BTreeMap::new();
            for (k, v) in obj {
                row.insert(k.clone(), json_value_to_env_string(v));
            }
            rows.push(row);
        }
        return Ok(rows);
    }

    if let Some(csv_raw) = data_csv.map(str::trim).filter(|s| !s.is_empty()) {
        return parse_csv_rows(csv_raw);
    }

    Ok(Vec::new())
}

fn parse_csv_rows(input: &str) -> Result<Vec<BTreeMap<String, String>>, String> {
    let cleaned = input.strip_prefix('\u{feff}').unwrap_or(input);
    let records = parse_csv_records(cleaned)?;
    let Some((header_row, data_records)) = records.split_first() else {
        return Ok(Vec::new());
    };
    let headers: Vec<String> = header_row.iter().map(|h| h.trim().to_owned()).collect();
    if headers.iter().all(String::is_empty) {
        return Err("dataCsv header row is empty".to_owned());
    }
    let mut rows = Vec::new();
    for rec in data_records {
        if rec.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let mut map = BTreeMap::new();
        for (idx, key) in headers.iter().enumerate() {
            if key.is_empty() {
                continue;
            }
            let val = rec.get(idx).cloned().unwrap_or_default();
            map.insert(key.clone(), val);
        }
        rows.push(map);
    }
    Ok(rows)
}

fn parse_csv_records(input: &str) -> Result<Vec<Vec<String>>, String> {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    let _ = chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' if field.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        let _ = chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut row));
                }
                other => field.push(other),
            }
        }
    }

    if in_quotes {
        return Err("unterminated quoted field in dataCsv".to_owned());
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        records.push(row);
    }
    Ok(records)
}

fn read_spilled_bounded(path: &Path, max_bytes: usize) -> (Vec<u8>, bool) {
    let Ok(file) = fs::File::open(path) else {
        return (Vec::new(), false);
    };
    let mut buf = Vec::new();
    let cap = (max_bytes as u64).saturating_add(1);
    let _ = file.take(cap).read_to_end(&mut buf);
    if buf.len() > max_bytes {
        buf.truncate(max_bytes);
        (buf, true)
    } else {
        (buf, false)
    }
}

fn is_valid_xml10_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x0001_0000..=0x0010_FFFF
    )
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if !is_valid_xml10_char(ch) {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn render_junit_xml(
    suite_name: &str,
    total: usize,
    failures: usize,
    total_duration_ms: f64,
    cases: &[CollectionRunCaseDto],
) -> String {
    let mut xml = String::new();
    let _ = writeln!(xml, r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    let _ = writeln!(
        xml,
        r#"<testsuites tests="{total}" failures="{failures}" time="{:.3}">"#,
        total_duration_ms / 1000.0
    );
    let _ = writeln!(
        xml,
        r#"  <testsuite name="{}" tests="{total}" failures="{failures}" time="{:.3}">"#,
        xml_escape(suite_name),
        total_duration_ms / 1000.0
    );
    for case in cases {
        let tc_name = if case.iteration > 1 {
            format!("{} [iter {}]", case.name, case.iteration)
        } else {
            case.name.clone()
        };
        if case.passed {
            let _ = writeln!(
                xml,
                r#"    <testcase classname="{}" name="{}" time="{:.3}" />"#,
                xml_escape(&case.relative_path),
                xml_escape(&tc_name),
                case.duration_ms / 1000.0
            );
        } else {
            let _ = writeln!(
                xml,
                r#"    <testcase classname="{}" name="{}" time="{:.3}">"#,
                xml_escape(&case.relative_path),
                xml_escape(&tc_name),
                case.duration_ms / 1000.0
            );
            let msg = case.failures.join("; ");
            let _ = writeln!(
                xml,
                r#"      <failure message="{}">{}</failure>"#,
                xml_escape(&msg),
                xml_escape(&msg)
            );
            let _ = writeln!(xml, "    </testcase>");
        }
    }
    let _ = writeln!(xml, "  </testsuite>");
    let _ = writeln!(xml, "</testsuites>");
    xml
}

fn extract_mock_route_path(raw_url: &str) -> String {
    let without_query = raw_url.split(['?', '#']).next().unwrap_or(raw_url).trim();
    if let Ok(parsed) = Url::parse(without_query) {
        let p = parsed.path();
        return if p.is_empty() {
            "/".to_owned()
        } else {
            p.to_owned()
        };
    }
    // Handle templated URLs like `{{ env.BASE_URL }}/v1/users`.
    if let Some(after_var) = without_query.rsplit_once("}}") {
        let tail = after_var.1.trim();
        if tail.is_empty() {
            return "/".to_owned();
        }
        return if tail.starts_with('/') {
            tail.to_owned()
        } else {
            format!("/{tail}")
        };
    }
    if without_query.starts_with('/') {
        without_query.to_owned()
    } else {
        format!("/{}", without_query.trim_start_matches('/'))
    }
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

fn unique_folder_rel_path(
    workspace_root: &Path,
    parent_rel: &str,
    slug: &str,
) -> Result<String, String> {
    let base = format!("{parent_rel}/{slug}");
    let abs = resolve_workspace_rel_path(workspace_root, &base).map_err(|err| err.to_string())?;
    if !abs.exists() {
        return Ok(base);
    }
    for idx in 2..=999usize {
        let candidate = format!("{parent_rel}/{slug}-{idx}");
        let cand_abs = resolve_workspace_rel_path(workspace_root, &candidate)
            .map_err(|err| err.to_string())?;
        if !cand_abs.exists() {
            return Ok(candidate);
        }
    }
    Err(format!("too many colliding folders for `{slug}`"))
}

fn unique_request_rel_path(
    workspace_root: &Path,
    parent_rel: &str,
    stem: &str,
) -> Result<String, String> {
    let base = format!("{parent_rel}/{stem}.req.yaml");
    let abs = resolve_workspace_rel_path(workspace_root, &base).map_err(|err| err.to_string())?;
    if !abs.exists() {
        return Ok(base);
    }
    for idx in 2..=999usize {
        let candidate = format!("{parent_rel}/{stem}-{idx}.req.yaml");
        let cand_abs = resolve_workspace_rel_path(workspace_root, &candidate)
            .map_err(|err| err.to_string())?;
        if !cand_abs.exists() {
            return Ok(candidate);
        }
    }
    Err(format!("too many colliding request files for `{stem}`"))
}

fn validate_env_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("environment name must be 1..64 characters".to_owned());
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(
            "environment name may only contain ASCII letters, digits, `-`, and `_`".to_owned(),
        );
    }
    Ok(trimmed.to_owned())
}

fn normalize_collection_rel_path(
    raw: &str,
    fallback_name: Option<&str>,
    require_req_ext: bool,
) -> Result<String, String> {
    let trimmed = raw.trim();
    let candidate = if trimmed.is_empty() {
        let slug = slugify_segment(fallback_name.unwrap_or("request"));
        format!("collections/{slug}.req.yaml")
    } else {
        let norm = normalize_posix_rel_path(Path::new(trimmed)).map_err(|err| err.to_string())?;
        if norm == "collections" || norm.starts_with("collections/") {
            norm
        } else {
            format!("collections/{norm}")
        }
    };
    if require_req_ext && !candidate.ends_with(".req.yaml") {
        Ok(format!("{candidate}.req.yaml"))
    } else {
        Ok(candidate)
    }
}
