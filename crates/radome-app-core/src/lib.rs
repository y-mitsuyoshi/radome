//! Core Tauri IPC business logic, DTOs, and security boundaries for Radome desktop.
//!
//! Kept free of `tauri::*` UI/WebKit imports so every handler, validator, URI parser,
//! secret-scrubbing bridge, and protocol adapter can be compiled and unit-tested even
//! in headless Linux environments.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex as StdMutex, RwLock};
use std::time::{Duration, Instant};

use radome_ai::{
    AiProvider as _, AiWorkflowKind, HttpAiProvider, HttpAiProviderConfig, ProviderKind,
    SecretScrubber, build_workflow_prompt, to_schema_only_json,
};
use radome_auth::{
    ApiKeyConfig, ApiKeyInjection, ApiKeyLocation, AwsSigV4Credentials, HostTlsConfig,
    apply_api_key_to_url, basic_header_value, bearer_header_value, build_api_key_injection,
    sign_aws_sigv4,
};
use radome_compat::{ImportFormat, import_collection};
use radome_core::{
    EnvironmentFile, EnvironmentStack, LoadedWorkspaceRequest, ProtocolKind, RequestSpec,
    SCHEMA_VERSION, TemplateContext, WORKSPACE_META_DIR, WorkspaceAiPolicy, WorkspaceConfig,
    init_workspace_dir, load_workspace_requests, read_yaml, write_yaml_lf,
};
use radome_crypto::{
    EncryptedVault, KdfParams, OsKeyringBackend, SecretBackend as _, SecretString, base64_decode,
};
use radome_mock::{
    LintSeverity, MockRoute, MockServerConfig, RunningMockServer, lint_openapi, spawn_mock_server,
};
use radome_protocols::{
    DetailedTimingBreakdown, HttpBody, HttpEngine, HttpExecutionOptions, HttpExecutionResult,
    HttpRequestInput, MAX_LINES_PER_READ, McpHttpClient, McpStdioConfig, McpTrustStore,
    MultipartPart, PayloadStorage, ProxyConfig, WsClient, WsDirection, WsFrameKind, WsFrameRecord,
    build_graphql_payload, compile_proto_files, compile_proto_source,
    compute_mcp_stdio_config_trust_hash, fetch_graphql_introspection, invoke_grpc_unary,
    spawn_mcp_stdio, stream_sse,
};
use radome_script::{
    DEFAULT_SCRIPT_MEMORY_LIMIT_BYTES, DEFAULT_SCRIPT_TIMEOUT_MS, SandboxLimits, ScriptContext,
    execute_script,
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::Mutex as AsyncMutex;
use ulid::Ulid;
use url::Url;
use zeroize::{Zeroize as _, Zeroizing};

pub const MAX_INLINE_PREVIEW_BYTES: usize = 64 * 1024;
pub const MAX_RETAINED_EXECUTIONS: usize = 16;
pub const MAX_REQUEST_BODY_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_REQUEST_HEADERS: usize = 256;
pub const MAX_MULTIPART_PARTS: usize = 128;
/// Upper bound for base64 text input that can decode to `MAX_REQUEST_BODY_BYTES`
/// (including padding and generous whitespace tolerance).
pub const MAX_BASE64_INPUT_LEN: usize = MAX_REQUEST_BODY_BYTES.div_ceil(3) * 4 + 1024;
pub const MAX_RAW_PAYLOAD_SERVE_BYTES: u64 = 64 * 1024 * 1024;
pub const DEFAULT_URI_START_LINE: usize = 0;
pub const DEFAULT_URI_COUNT: usize = 100;

const DESKTOP_KEYRING_SCOPE: &str = "radome-desktop";
const MAX_GIT_DIFF_PREVIEW_CHARS: usize = 4_000;
const MAX_GIT_DIFF_FILES: usize = 32;
const MOCK_BIND_MAX_ATTEMPTS: usize = 10;
const MULTIPART_PART_OVERHEAD_BYTES: usize = 64;
const MAX_UPLOAD_FILE_NAME_BYTES: usize = 255;
const DEFAULT_MULTIPART_FILE_NAME: &str = "file";
const MAX_ENVIRONMENT_NAME_LEN: usize = 32;
const MAX_ENVIRONMENT_FILE_BYTES: usize = 1024 * 1024;
const MAX_ENVIRONMENT_VARIABLES: usize = 512;
const MAX_ENVIRONMENT_KEY_LEN: usize = 128;
const MAX_ENVIRONMENT_TOTAL_BYTES: usize = 256 * 1024;
const MAX_SETTINGS_FILE_BYTES: u64 = 64 * 1024;
const DEFAULT_ACTIVE_ENV: &str = "dev";
const TEAM_VAULT_FILE_REL: &str = ".radome/secrets.vault.enc";
const WORKSPACE_SETTINGS_REL: &str = ".radome/settings.yaml";
const ENVIRONMENTS_DIR: &str = "environments";
const MIN_MASKED_SECRET_LEN: usize = 4;

pub const PAYLOAD_SECURITY_HEADERS: [(&str, &str); 2] = [
    ("cache-control", "no-store"),
    ("x-content-type-options", "nosniff"),
];

struct StoredVaultSecret {
    value: SecretString,
    updated_at: String,
}

impl std::fmt::Debug for StoredVaultSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredVaultSecret")
            .field("value", &"[REDACTED]")
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

struct MockServerSlot {
    server: Option<RunningMockServer>,
    routes: Vec<MockRouteConfigDto>,
}

/// Shared application core state managed by Tauri or `radome-server`.
pub struct AppCoreState {
    http_engine: HttpEngine,
    executions: RwLock<ExecutionStore>,
    workspace_root: RwLock<Option<PathBuf>>,
    workspace_ai_policy: RwLock<WorkspaceAiPolicy>,
    vault_secrets: RwLock<BTreeMap<String, StoredVaultSecret>>,
    team_vault: RwLock<Option<EncryptedVault>>,
    keyring: OsKeyringBackend,
    mcp_trust_store: RwLock<McpTrustStore>,
    ws_client: AsyncMutex<Option<WsClient>>,
    mock_server: AsyncMutex<MockServerSlot>,
}

impl std::fmt::Debug for AppCoreState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let workspace_open = self
            .workspace_root
            .read()
            .is_ok_and(|guard| guard.is_some());
        let vault_secret_count = self
            .vault_secrets
            .read()
            .ok()
            .map_or(0, |guard| guard.len());
        let team_vault_unlocked = self.team_vault.read().is_ok_and(|guard| guard.is_some());
        f.debug_struct("AppCoreState")
            .field("workspace_open", &workspace_open)
            .field("vault_secret_count", &vault_secret_count)
            .field("team_vault_unlocked", &team_vault_unlocked)
            .finish_non_exhaustive()
    }
}

impl AppCoreState {
    pub fn new(http_engine: HttpEngine) -> Self {
        Self {
            http_engine,
            executions: RwLock::new(ExecutionStore::new()),
            workspace_root: RwLock::new(None),
            workspace_ai_policy: RwLock::new(WorkspaceAiPolicy::Disabled),
            vault_secrets: RwLock::new(BTreeMap::new()),
            team_vault: RwLock::new(None),
            keyring: OsKeyringBackend::default(),
            mcp_trust_store: RwLock::new(McpTrustStore::default()),
            ws_client: AsyncMutex::new(None),
            mock_server: AsyncMutex::new(MockServerSlot {
                server: None,
                routes: Vec::new(),
            }),
        }
    }

    pub fn known_secrets(&self) -> Result<Vec<(String, SecretString)>, String> {
        let guard = self
            .vault_secrets
            .read()
            .map_err(|_| "failed to acquire vault read lock".to_owned())?;
        let mut known: Vec<(String, SecretString)> = guard
            .iter()
            .map(|(name, entry)| (name.clone(), entry.value.clone()))
            .collect();
        drop(guard);

        if let Ok(team_guard) = self.team_vault.read()
            && let Some(vault) = team_guard.as_ref()
        {
            for key in vault.keys() {
                if known.iter().any(|(existing, _)| existing == &key) {
                    continue;
                }
                if let Ok(Some(value)) = vault.get(&key) {
                    known.push((key, value));
                }
            }
        }
        Ok(known)
    }

    fn lookup_secret_opt(&self, key: &str) -> Option<SecretString> {
        if let Ok(guard) = self.vault_secrets.read()
            && let Some(entry) = guard.get(key)
        {
            return Some(entry.value.clone());
        }
        if let Ok(team_guard) = self.team_vault.read()
            && let Some(vault) = team_guard.as_ref()
            && let Ok(Some(secret)) = vault.get(key)
        {
            return Some(secret);
        }
        self.keyring
            .get_secret(DESKTOP_KEYRING_SCOPE, key)
            .ok()
            .flatten()
    }

    fn workspace_root_snapshot(&self) -> Result<Option<PathBuf>, String> {
        let guard = self
            .workspace_root
            .read()
            .map_err(|_| "failed to acquire workspace lock".to_owned())?;
        Ok(guard.clone())
    }

    fn store_execution(
        &self,
        result: HttpExecutionResult,
        detailed_timing: Option<&DetailedTimingBreakdown>,
    ) -> Result<ExecutionSummaryDto, String> {
        let known = self.known_secrets().unwrap_or_default();
        self.store_execution_with_secrets(result, detailed_timing, &known)
    }

    fn store_execution_with_secrets(
        &self,
        mut result: HttpExecutionResult,
        detailed_timing: Option<&DetailedTimingBreakdown>,
        secrets: &[(String, SecretString)],
    ) -> Result<ExecutionSummaryDto, String> {
        result.final_url = mask_secrets_in_text(&result.final_url, secrets);
        let is_spilled = matches!(result.payload, PayloadStorage::SpilledFile { .. });
        let preview_text = match &result.payload {
            PayloadStorage::Inline { bytes } if bytes.len() <= MAX_INLINE_PREVIEW_BYTES => {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
            _ => None,
        };

        let timing = match detailed_timing {
            Some(dt) => TimingBreakdownDto {
                ttfb_ms: dt.ttfb_ms,
                download_ms: dt.download_ms,
                total_ms: dt.total_ms,
                redirects_followed: dt.redirects_followed,
                dns_ms: dt.dns_lookup_ms,
                tcp_ms: dt.tcp_connect_ms,
                tls_ms: None,
                tls_version: None,
                cert_subject: None,
            },
            None => TimingBreakdownDto {
                ttfb_ms: result.timing.ttfb_ms,
                download_ms: result.timing.download_ms,
                total_ms: result.timing.total_ms,
                redirects_followed: result.timing.redirects_followed,
                dns_ms: None,
                tcp_ms: None,
                tls_ms: None,
                tls_version: None,
                cert_subject: None,
            },
        };

        let execution_id = format!("exec_{}", Ulid::new());
        let summary = ExecutionSummaryDto {
            execution_id: execution_id.clone(),
            status: result.status,
            final_url: result.final_url.clone(),
            headers: result.headers.clone(),
            total_bytes: result.total_bytes,
            total_lines: result.total_lines,
            sha256_hex: result.sha256_hex.clone(),
            timing,
            is_spilled,
            preview_text,
        };

        let evicted = {
            let mut guard = self
                .executions
                .write()
                .map_err(|_| "failed to acquire execution store lock".to_owned())?;
            guard.insert(execution_id, result)
        };
        remove_evicted_spill_file(evicted);

        Ok(summary)
    }

    pub async fn execute_http_request(
        &self,
        args: ExecuteHttpArgs,
    ) -> Result<ExecutionSummaryDto, String> {
        validate_execute_args(&args)?;

        let (env_stack, _workspace_root) =
            self.load_template_env_stack(args.environment.as_deref())?;
        let template_ctx = TemplateContext::new().with_env(env_stack);
        let resolved_secrets: StdMutex<Vec<(String, SecretString)>> = StdMutex::new(Vec::new());
        let render = |input: &str| -> Result<String, String> {
            let rendered = template_ctx
                .render_with_secret_lookup(input, |key| {
                    let found = self.lookup_secret_opt(key);
                    if let Some(secret) = &found {
                        let mut guard = resolved_secrets
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if !guard.iter().any(|(existing, _)| existing == key) {
                            guard.push((key.to_owned(), secret.clone()));
                        }
                    }
                    Ok::<Option<SecretString>, radome_core::CoreError>(found)
                })
                .map_err(|err| format!("template resolution failed: {err}"))?;
            Ok(rendered.as_str().to_owned())
        };

        let mut url = render(&args.url)?;
        let mut headers = Vec::with_capacity(args.headers.len());
        for (name, value) in &args.headers {
            let rendered_name = render(name)?;
            let rendered_value = render(value)?;
            validate_rendered_header(&rendered_name, &rendered_value)?;
            headers.push((rendered_name, rendered_value));
        }

        let resolved_auth = match &args.auth {
            Some(auth) => Some(resolve_auth_config(auth, &render)?),
            None => None,
        };

        // Build typed request body first so AWS SigV4 can hash body bytes if needed.
        let (raw_body_for_signing, typed_body) = build_request_body(&args, &render)?;

        if let Some(auth) = &resolved_auth {
            apply_auth_config(
                self,
                auth,
                &args.method,
                &mut url,
                &mut headers,
                &raw_body_for_signing,
            )?;
        }

        let tls_configs = build_tls_configs(&url, args.tls.as_ref())?;
        let proxy = build_proxy_config(args.proxy.as_ref())?;

        let raw_input_body = if typed_body.is_some() || args.body.is_none() {
            None
        } else {
            Some(raw_body_for_signing.clone())
        };

        let mut secrets_for_masking = self.known_secrets().unwrap_or_default();
        let looked_up = resolved_secrets
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (name, value) in looked_up {
            if !secrets_for_masking
                .iter()
                .any(|(existing, _)| existing == &name)
            {
                secrets_for_masking.push((name, value));
            }
        }
        if let Some(auth) = &resolved_auth {
            append_auth_secret_candidates(&mut secrets_for_masking, auth);
        }

        let input = HttpRequestInput {
            method: args.method.clone(),
            url,
            headers,
            body: raw_input_body,
            max_redirects: radome_protocols::DEFAULT_MAX_REDIRECTS,
        };

        let options = HttpExecutionOptions {
            body: typed_body,
            tls_configs,
            proxy,
            measure_connection_timing: true,
        };

        let detailed = self
            .http_engine
            .execute_detailed(&input, &options)
            .await
            .map_err(|err| mask_secrets_in_text(&err.to_string(), &secrets_for_masking))?;

        self.store_execution_with_secrets(
            detailed.result,
            Some(&detailed.detailed_timing),
            &secrets_for_masking,
        )
    }

    pub fn read_lines(
        &self,
        execution_id: &str,
        start_line: usize,
        count: usize,
    ) -> Result<Vec<u8>, PayloadUriError> {
        if !is_valid_execution_id(execution_id) {
            return Err(PayloadUriError::BadRequest(
                "invalid execution id".to_owned(),
            ));
        }
        let count = count.min(MAX_LINES_PER_READ);
        let guard = self.executions.read().map_err(|_| {
            PayloadUriError::Internal("failed to acquire execution store read lock".to_owned())
        })?;
        let result = guard.get(execution_id).ok_or_else(|| {
            PayloadUriError::NotFound(format!("execution `{execution_id}` not found"))
        })?;
        result
            .read_line_range(start_line, count)
            .map_err(|err| PayloadUriError::Internal(err.to_string()))
    }

    pub fn read_raw_payload(
        &self,
        execution_id: &str,
    ) -> Result<(Vec<u8>, String), PayloadUriError> {
        if !is_valid_execution_id(execution_id) {
            return Err(PayloadUriError::BadRequest(
                "invalid execution id".to_owned(),
            ));
        }
        let guard = self.executions.read().map_err(|_| {
            PayloadUriError::Internal("failed to acquire execution store read lock".to_owned())
        })?;
        let result = guard.get(execution_id).ok_or_else(|| {
            PayloadUriError::NotFound(format!("execution `{execution_id}` not found"))
        })?;
        let content_type = safe_raw_content_type(&result.headers);
        let bytes = match &result.payload {
            PayloadStorage::Inline { bytes } => bytes.clone(),
            PayloadStorage::SpilledFile { path, .. } => {
                let meta = std::fs::metadata(path)
                    .map_err(|err| PayloadUriError::Internal(err.to_string()))?;
                if meta.len() > MAX_RAW_PAYLOAD_SERVE_BYTES {
                    return Err(PayloadUriError::BadRequest(format!(
                        "raw payload exceeds {MAX_RAW_PAYLOAD_SERVE_BYTES} byte limit"
                    )));
                }
                std::fs::read(path).map_err(|err| PayloadUriError::Internal(err.to_string()))?
            }
        };
        Ok((bytes, content_type))
    }

    fn set_workspace_state(
        &self,
        root: PathBuf,
        ai_policy: WorkspaceAiPolicy,
    ) -> Result<(), String> {
        let mut policy_guard = self
            .workspace_ai_policy
            .write()
            .map_err(|_| "failed to acquire workspace AI policy lock".to_owned())?;
        let mut root_guard = self
            .workspace_root
            .write()
            .map_err(|_| "failed to acquire workspace lock".to_owned())?;
        {
            let mut vault_guard = self
                .team_vault
                .write()
                .map_err(|_| "failed to acquire team vault lock".to_owned())?;
            *vault_guard = None;
        }
        *root_guard = Some(root);
        *policy_guard = ai_policy;
        Ok(())
    }

    fn stored_ai_policy(&self) -> Result<WorkspaceAiPolicy, String> {
        let guard = self
            .workspace_ai_policy
            .read()
            .map_err(|_| "failed to acquire workspace AI policy lock".to_owned())?;
        Ok(*guard)
    }

    pub fn init_workspace(&self, path: String, name: &str) -> Result<String, String> {
        let root = PathBuf::from(&path);
        let cfg = init_workspace_dir(&root, name).map_err(|err| err.to_string())?;
        self.set_workspace_state(root, cfg.ai_policy)?;
        let dto = WorkspaceConfigDto {
            schema_version: cfg.schema_version,
            id: cfg.id,
            name: cfg.name,
            ai_policy: cfg.ai_policy,
            path: Some(path),
        };
        serde_json::to_string(&dto).map_err(|err| err.to_string())
    }

    pub fn open_workspace(&self, path: String) -> Result<WorkspaceConfigDto, String> {
        let root = PathBuf::from(&path);
        let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
        let cfg: WorkspaceConfig = read_yaml(&ws_file).map_err(|err| err.to_string())?;
        self.set_workspace_state(root, cfg.ai_policy)?;
        Ok(WorkspaceConfigDto {
            schema_version: cfg.schema_version,
            id: cfg.id,
            name: cfg.name,
            ai_policy: cfg.ai_policy,
            path: Some(path),
        })
    }

    /// Returns whether a workspace directory is currently open.
    pub fn has_workspace(&self) -> bool {
        self.workspace_root
            .read()
            .is_ok_and(|guard| guard.is_some())
    }

    /// Opens an existing workspace at `path` or initializes a new one when `.radome/workspace.yaml` is absent.
    pub fn open_or_init_workspace(
        &self,
        path: impl AsRef<Path>,
        default_name: &str,
    ) -> Result<WorkspaceConfigDto, String> {
        let root = path.as_ref();
        let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
        let path_str = root.to_string_lossy().into_owned();
        if ws_file.is_file() {
            self.open_workspace(path_str)
        } else {
            let cfg = init_workspace_dir(root, default_name).map_err(|err| err.to_string())?;
            self.set_workspace_state(root.to_path_buf(), cfg.ai_policy)?;
            Ok(WorkspaceConfigDto {
                schema_version: cfg.schema_version,
                id: cfg.id,
                name: cfg.name,
                ai_policy: cfg.ai_policy,
                path: Some(path_str),
            })
        }
    }

    /// Seeds a single vault secret only when the in-memory vault is currently empty.
    pub fn seed_vault_secret_if_empty(&self, name: &str, value: &str) -> Result<bool, String> {
        let is_empty = {
            let guard = self
                .vault_secrets
                .read()
                .map_err(|_| "failed to acquire vault read lock".to_owned())?;
            guard.is_empty()
        };
        if !is_empty {
            return Ok(false);
        }
        self.set_vault_secret(name, value.to_owned())?;
        Ok(true)
    }

    pub fn list_workspace_tree(&self) -> Result<Vec<CollectionNodeDto>, String> {
        let root = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };
        let Some(root) = root else {
            return Ok(Vec::new());
        };
        let loaded = load_workspace_requests(&root).map_err(|err| err.to_string())?;
        Ok(build_collection_tree(loaded))
    }

    pub fn list_vault_secrets(&self) -> Result<Vec<VaultSecretEntryDto>, String> {
        let guard = self
            .vault_secrets
            .read()
            .map_err(|_| "failed to acquire vault read lock".to_owned())?;
        Ok(guard
            .iter()
            .map(|(name, entry)| VaultSecretEntryDto {
                name: name.clone(),
                masked_preview: mask_secret_preview(entry.value.as_str()),
                updated_at: entry.updated_at.clone(),
            })
            .collect())
    }

    pub fn set_vault_secret(
        &self,
        name: &str,
        value: String,
    ) -> Result<VaultSecretEntryDto, String> {
        let trimmed = name.trim().to_owned();
        if trimmed.is_empty() {
            return Err("secret name must not be empty".to_owned());
        }
        let secret = Zeroizing::new(value);
        // Best-effort persistence to OS keyring (still retained in Zeroizing vault if
        // Secret Service daemon is unavailable on headless Linux).
        let _ = self
            .keyring
            .set_secret(DESKTOP_KEYRING_SCOPE, &trimmed, &secret);
        let updated_at = now_rfc3339();
        let preview = mask_secret_preview(secret.as_str());
        {
            let mut guard = self
                .vault_secrets
                .write()
                .map_err(|_| "failed to acquire vault write lock".to_owned())?;
            guard.insert(
                trimmed.clone(),
                StoredVaultSecret {
                    value: secret,
                    updated_at: updated_at.clone(),
                },
            );
        }
        Ok(VaultSecretEntryDto {
            name: trimmed,
            masked_preview: preview,
            updated_at,
        })
    }

    pub fn reveal_vault_secret(&self, name: &str) -> Result<String, String> {
        if let Some(secret) = self.lookup_secret_opt(name) {
            return Ok(secret.as_str().to_owned());
        }
        Err(format!("vault secret `{name}` not found"))
    }

    pub fn delete_vault_secret(&self, name: &str) -> Result<(), String> {
        {
            let mut guard = self
                .vault_secrets
                .write()
                .map_err(|_| "failed to acquire vault write lock".to_owned())?;
            guard.remove(name);
        }
        let _ = self.keyring.delete_secret(DESKTOP_KEYRING_SCOPE, name);
        Ok(())
    }

    pub async fn execute_graphql_request(
        &self,
        args: GraphQlRequestArgsDto,
    ) -> Result<ExecutionSummaryDto, String> {
        if args.headers.len() > MAX_REQUEST_HEADERS {
            return Err(format!(
                "too many request headers ({} > {MAX_REQUEST_HEADERS})",
                args.headers.len()
            ));
        }
        let variables: Option<serde_json::Value> = if args.variables_json.trim().is_empty() {
            None
        } else {
            Some(
                serde_json::from_str(&args.variables_json)
                    .map_err(|err| format!("invalid GraphQL variables JSON: {err}"))?,
            )
        };
        let payload = build_graphql_payload(
            &args.query,
            variables.as_ref(),
            args.operation_name.as_deref(),
        );
        let mut headers = args.headers;
        let has_ct = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-type"));
        if !has_ct {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        let body_bytes = serde_json::to_vec(&payload).map_err(|err| err.to_string())?;
        if body_bytes.len() > MAX_REQUEST_BODY_BYTES {
            return Err(format!(
                "GraphQL request body too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                body_bytes.len()
            ));
        }
        let input = HttpRequestInput {
            method: "POST".to_owned(),
            url: args.endpoint,
            headers,
            body: Some(body_bytes),
            max_redirects: radome_protocols::DEFAULT_MAX_REDIRECTS,
        };
        let options = HttpExecutionOptions {
            body: None,
            tls_configs: Vec::new(),
            proxy: None,
            measure_connection_timing: true,
        };
        let detailed = self
            .http_engine
            .execute_detailed(&input, &options)
            .await
            .map_err(|err| err.to_string())?;
        self.store_execution(detailed.result, Some(&detailed.detailed_timing))
    }

    pub async fn introspect_graphql_schema(
        &self,
        endpoint: String,
    ) -> Result<GraphQlSchemaSummaryDto, String> {
        let summary = fetch_graphql_introspection(&self.http_engine, &endpoint, &[])
            .await
            .map_err(|err| err.to_string())?;
        Ok(GraphQlSchemaSummaryDto {
            query_fields: summary.queries,
            mutation_fields: summary.mutations,
            subscription_fields: summary.subscriptions,
            type_count: summary.types.len(),
        })
    }

    pub async fn ws_connect(&self, url: String) -> Result<WsMessageItemDto, String> {
        let client = WsClient::connect(&url, &[])
            .await
            .map_err(|err| err.to_string())?;
        let mut guard = self.ws_client.lock().await;
        *guard = Some(client);
        Ok(WsMessageItemDto {
            id: format!("ws_{}", Ulid::new()),
            direction: "system".to_owned(),
            timestamp: now_rfc3339(),
            payload: format!("Connected to {url}"),
            format: "text".to_owned(),
        })
    }

    pub async fn ws_send(
        &self,
        payload: String,
        format: String,
    ) -> Result<Vec<WsMessageItemDto>, String> {
        let mut guard = self.ws_client.lock().await;
        let Some(client) = guard.as_mut() else {
            return Err("WebSocket is not connected".to_owned());
        };
        let sent = if format.eq_ignore_ascii_case("binary") {
            client
                .send_binary(payload.into_bytes())
                .await
                .map_err(|err| err.to_string())?
        } else {
            client
                .send_text(payload)
                .await
                .map_err(|err| err.to_string())?
        };
        let mut items = vec![ws_record_to_dto(&sent)];
        if let Ok(Some(reply)) = client.recv_frame_timeout(Duration::from_millis(500)).await {
            items.push(ws_record_to_dto(&reply));
        }
        Ok(items)
    }

    pub fn mcp_check_trust(&self, config: McpServerConfigDto) -> Result<McpTrustStatusDto, String> {
        if config.transport == "stdio" {
            let stdio = McpStdioConfig::new(&config.command, config.args.clone());
            let hash = compute_mcp_stdio_config_trust_hash(&stdio);
            let trusted = {
                let guard = self
                    .mcp_trust_store
                    .read()
                    .map_err(|_| "failed to acquire MCP trust store lock".to_owned())?;
                guard.is_hash_approved(&hash)
            };
            let preview = format_stdio_preview(&config.command, &config.args);
            Ok(McpTrustStatusDto {
                transport: config.transport,
                command_sha256: Some(hash),
                trusted,
                requires_approval: !trusted,
                command_preview: preview,
            })
        } else {
            Ok(McpTrustStatusDto {
                transport: config.transport,
                command_sha256: None,
                trusted: true,
                requires_approval: false,
                command_preview: config.endpoint,
            })
        }
    }

    pub fn mcp_approve_command(&self, command_sha256: &str) -> Result<McpTrustStatusDto, String> {
        let trimmed = command_sha256.trim().to_ascii_lowercase();
        if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("commandSha256 must be a 64-character hex SHA-256 digest".to_owned());
        }
        {
            let mut guard = self
                .mcp_trust_store
                .write()
                .map_err(|_| "failed to acquire MCP trust store lock".to_owned())?;
            guard.approve_hash(trimmed.clone());
        }
        Ok(McpTrustStatusDto {
            transport: "stdio".to_owned(),
            command_sha256: Some(trimmed),
            trusted: true,
            requires_approval: false,
            command_preview: "approved stdio command".to_owned(),
        })
    }

    pub async fn mcp_list_tools(
        &self,
        config: McpServerConfigDto,
    ) -> Result<Vec<McpToolInfoDto>, String> {
        let tools = if config.transport == "stdio" {
            let stdio = McpStdioConfig::new(&config.command, config.args.clone());
            let trust_snapshot = {
                let guard = self
                    .mcp_trust_store
                    .read()
                    .map_err(|_| "failed to acquire MCP trust store lock".to_owned())?;
                guard.clone()
            };
            let mut client = spawn_mcp_stdio(&stdio, &trust_snapshot)
                .await
                .map_err(|err| err.to_string())?;
            client
                .initialize("radome-desktop", env!("CARGO_PKG_VERSION"))
                .await
                .map_err(|err| err.to_string())?;
            let list = client.list_tools().await.map_err(|err| err.to_string())?;
            let _ = client.shutdown().await;
            list
        } else {
            let mut client =
                McpHttpClient::new(&config.endpoint, Vec::new()).map_err(|err| err.to_string())?;
            client
                .initialize("radome-desktop", env!("CARGO_PKG_VERSION"))
                .await
                .map_err(|err| err.to_string())?;
            client.list_tools().await.map_err(|err| err.to_string())?
        };

        Ok(tools
            .into_iter()
            .map(|tool| McpToolInfoDto {
                name: tool.name,
                description: tool.description.unwrap_or_default(),
                input_schema_json: serde_json::to_string_pretty(&tool.input_schema)
                    .unwrap_or_else(|_| "{}".to_owned()),
            })
            .collect())
    }

    pub async fn mcp_call_tool(
        &self,
        config: McpServerConfigDto,
        tool_name: String,
        args_json: String,
    ) -> Result<McpToolCallResultDto, String> {
        let started = Instant::now();
        let arguments: serde_json::Value = if args_json.trim().is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_str(&args_json)
                .map_err(|err| format!("invalid MCP tool arguments JSON: {err}"))?
        };

        let raw_result = if config.transport == "stdio" {
            let stdio = McpStdioConfig::new(&config.command, config.args.clone());
            let trust_snapshot = {
                let guard = self
                    .mcp_trust_store
                    .read()
                    .map_err(|_| "failed to acquire MCP trust store lock".to_owned())?;
                guard.clone()
            };
            let mut client = spawn_mcp_stdio(&stdio, &trust_snapshot)
                .await
                .map_err(|err| err.to_string())?;
            client
                .initialize("radome-desktop", env!("CARGO_PKG_VERSION"))
                .await
                .map_err(|err| err.to_string())?;
            let res = client
                .call_tool(&tool_name, arguments)
                .await
                .map_err(|err| err.to_string())?;
            let _ = client.shutdown().await;
            res
        } else {
            let mut client =
                McpHttpClient::new(&config.endpoint, Vec::new()).map_err(|err| err.to_string())?;
            client
                .initialize("radome-desktop", env!("CARGO_PKG_VERSION"))
                .await
                .map_err(|err| err.to_string())?;
            client
                .call_tool(&tool_name, arguments)
                .await
                .map_err(|err| err.to_string())?
        };

        let is_error = raw_result
            .get("isError")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let content_text =
            serde_json::to_string_pretty(&raw_result).unwrap_or_else(|_| raw_result.to_string());

        Ok(McpToolCallResultDto {
            tool_name,
            is_error,
            content_text,
            duration_ms: started.elapsed().as_secs_f64() * 1_000.0,
        })
    }

    pub async fn start_mock_server(
        &self,
        port: u16,
        routes: Vec<MockRouteConfigDto>,
    ) -> Result<MockServerStateDto, String> {
        let active_routes: Vec<MockRoute> = routes
            .iter()
            .filter(|r| r.enabled)
            .map(|r| MockRoute {
                method: r.method.clone(),
                path: r.path.clone(),
                status: r.status,
                headers: BTreeMap::new(),
                body: r.body.clone(),
            })
            .collect();
        let artificial_latency_ms = routes
            .iter()
            .filter(|r| r.enabled)
            .map(|r| r.latency_ms)
            .max()
            .unwrap_or(0);

        let mut slot = self.mock_server.lock().await;
        let had_previous = if let Some(prev) = slot.server.take() {
            prev.shutdown();
            true
        } else {
            false
        };

        let mut last_err = None;
        let mut started_server = None;
        let max_attempts = if had_previous && port != 0 {
            MOCK_BIND_MAX_ATTEMPTS
        } else {
            1
        };

        for attempt in 0..max_attempts {
            let cfg = MockServerConfig {
                bind_addr: format!("127.0.0.1:{port}"),
                artificial_latency_ms,
                routes: active_routes.clone(),
            };
            match spawn_mock_server(cfg).await {
                Ok(running) => {
                    started_server = Some(running);
                    break;
                }
                Err(radome_mock::MockError::Bind(io_err))
                    if io_err.kind() == std::io::ErrorKind::AddrInUse
                        && attempt + 1 < max_attempts =>
                {
                    last_err = Some(radome_mock::MockError::Bind(io_err).to_string());
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(err) => {
                    return Err(err.to_string());
                }
            }
        }

        let running = started_server.ok_or_else(|| {
            last_err.unwrap_or_else(|| format!("failed to bind mock server on 127.0.0.1:{port}"))
        })?;
        let listen_addr = running.addr().to_string();
        slot.routes.clone_from(&routes);
        slot.server = Some(running);

        Ok(MockServerStateDto {
            running: true,
            listen_addr,
            routes,
            hit_count: 0,
        })
    }

    pub async fn stop_mock_server(&self) -> Result<MockServerStateDto, String> {
        let mut slot = self.mock_server.lock().await;
        let hit_count = if let Some(server) = slot.server.take() {
            let count = server.captured_requests().await.len();
            server.shutdown();
            count
        } else {
            0
        };
        Ok(MockServerStateDto {
            running: false,
            listen_addr: String::new(),
            routes: slot.routes.clone(),
            hit_count,
        })
    }

    pub async fn git_workspace_status(&self) -> Result<GitWorkspaceStatusDto, String> {
        let root = {
            let guard = self
                .workspace_root
                .read()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            guard.clone()
        };
        let Some(root) = root else {
            return Ok(GitWorkspaceStatusDto {
                branch: "(no workspace open)".to_owned(),
                ahead: 0,
                behind: 0,
                clean: true,
                files: Vec::new(),
            });
        };

        let status_out = tokio::process::Command::new("git")
            .args([
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "--branch",
            ])
            .current_dir(&root)
            .output()
            .await
            .map_err(|err| format!("failed to run git status: {err}"))?;
        if !status_out.status.success() {
            let stderr = String::from_utf8_lossy(&status_out.stderr);
            return Err(format!("git status failed: {}", stderr.trim()));
        }

        let stdout = String::from_utf8_lossy(&status_out.stdout);
        let mut parsed = parse_git_porcelain_v1(&stdout);

        let mut diff_count = 0usize;
        for file in &mut parsed.files {
            if diff_count >= MAX_GIT_DIFF_FILES {
                break;
            }
            if file.status != "??" {
                diff_count += 1;
                if let Ok(diff_out) = tokio::process::Command::new("git")
                    .args(["--no-optional-locks", "diff", "--", &file.path])
                    .current_dir(&root)
                    .output()
                    .await
                    && diff_out.status.success()
                {
                    let diff_text = String::from_utf8_lossy(&diff_out.stdout);
                    file.diff_preview =
                        diff_text.chars().take(MAX_GIT_DIFF_PREVIEW_CHARS).collect();
                }
            }
        }

        Ok(parsed)
    }

    pub fn preview_ai_scrub(
        &self,
        policy: WorkspaceAiPolicy,
        endpoint: &str,
        model: String,
        raw_prompt: &str,
    ) -> Result<ScrubPreviewDto, String> {
        let effective_policy = effective_ai_policy(self.stored_ai_policy()?, policy);
        let parsed_url = Url::parse(endpoint).map_err(|err| err.to_string())?;
        let known_secrets = self.known_secrets()?;
        let scrubber = SecretScrubber::new(known_secrets);
        let sanitized = scrubber
            .scrub(effective_policy, &parsed_url, model, raw_prompt)
            .map_err(|err| err.to_string())?;

        Ok(ScrubPreviewDto {
            model: sanitized.model().to_owned(),
            scrubbed_prompt: sanitized.prompt().to_owned(),
            redaction_count: sanitized.redaction_count(),
        })
    }

    pub async fn send_scrubbed_ai_prompt(
        &self,
        args: AiSendArgsDto,
    ) -> Result<AiSendResultDto, String> {
        let effective_policy = effective_ai_policy(self.stored_ai_policy()?, args.policy);
        let parsed_url = Url::parse(&args.endpoint).map_err(|err| err.to_string())?;
        let known_secrets = self.known_secrets()?;
        let scrubber = SecretScrubber::new(known_secrets);

        let prompt_body = if args.schema_only {
            if let Ok(json_val) =
                serde_json::from_str::<serde_json::Value>(&args.approved_scrubbed_prompt)
            {
                let schema_only = to_schema_only_json(&json_val);
                let schema_str = serde_json::to_string_pretty(&schema_only)
                    .unwrap_or_else(|_| args.approved_scrubbed_prompt.clone());
                build_workflow_prompt(args.workflow, &schema_str)
            } else {
                build_workflow_prompt(args.workflow, &args.approved_scrubbed_prompt)
            }
        } else {
            build_workflow_prompt(args.workflow, &args.approved_scrubbed_prompt)
        };

        let sanitized = scrubber
            .scrub(
                effective_policy,
                &parsed_url,
                args.model.clone(),
                &prompt_body,
            )
            .map_err(|err| err.to_string())?;

        let api_key = resolve_ai_provider_api_key(self, args.provider);
        let provider_cfg =
            HttpAiProviderConfig::new(args.provider, parsed_url, api_key, effective_policy);
        let client = HttpAiProvider::new(provider_cfg).map_err(|err| err.to_string())?;
        let completion = client
            .complete(&sanitized)
            .await
            .map_err(|err| err.to_string())?;

        Ok(AiSendResultDto {
            model: completion.model,
            provider: args.provider,
            workflow: args.workflow,
            output: completion.content,
            redaction_count: args
                .redaction_count
                .saturating_add(sanitized.redaction_count()),
            schema_only: args.schema_only,
        })
    }

    pub fn load_workspace_environments(&self) -> Result<WorkspaceEnvironmentsDto, String> {
        let Some(root) = self.workspace_root_snapshot()? else {
            return Ok(WorkspaceEnvironmentsDto {
                active_env: default_active_env(),
                environments: Vec::new(),
            });
        };
        Ok(load_environments_from_root(&root))
    }

    pub fn save_workspace_environment(
        &self,
        name: &str,
        variables: BTreeMap<String, String>,
    ) -> Result<EnvironmentDto, String> {
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        let name = validate_environment_name(name)?;
        let variables = validate_environment_variables(variables)?;
        let env_dir = root.join(ENVIRONMENTS_DIR);
        match std::fs::symlink_metadata(&env_dir) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err("environments directory must not be a symlink".to_owned());
            }
            Ok(meta) if !meta.is_dir() => {
                return Err("environments path is not a directory".to_owned());
            }
            _ => {}
        }
        let file_name = format!("{name}.yaml");
        let env_file = EnvironmentFile {
            schema_version: SCHEMA_VERSION,
            name: name.clone(),
            variables: variables.clone(),
        };
        write_yaml_lf(&env_dir.join(&file_name), &env_file).map_err(|err| err.to_string())?;
        Ok(EnvironmentDto {
            name,
            file_name,
            variables,
        })
    }

    pub fn set_active_environment(&self, name: &str) -> Result<WorkspaceEnvironmentsDto, String> {
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        let name = validate_environment_name(name)?;
        let mut settings = load_workspace_settings(&root);
        if settings.schema_version == 0 {
            settings.schema_version = SCHEMA_VERSION;
        }
        settings.active_env = name;
        save_workspace_settings(&root, &settings)?;
        Ok(load_environments_from_root(&root))
    }

    fn load_template_env_stack(
        &self,
        requested_env: Option<&str>,
    ) -> Result<(EnvironmentStack, Option<PathBuf>), String> {
        let Some(root) = self.workspace_root_snapshot()? else {
            return Ok((EnvironmentStack::default(), None));
        };
        let envs_dir = root.join(ENVIRONMENTS_DIR);
        let mut stack = EnvironmentStack::default();
        if let Some(base_path) = find_environment_file(&envs_dir, "base") {
            let base_file = load_environment_file_bounded(&base_path)?;
            stack.workspace_base = base_file.variables;
        }
        let env_name = match requested_env.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => validate_environment_name(name)?,
            None => load_workspace_settings(&root).active_env,
        };
        if env_name != "base"
            && let Some(sub_path) = find_environment_file(&envs_dir, &env_name)
        {
            let sub_file = load_environment_file_bounded(&sub_path)?;
            stack.sub_environment = sub_file.variables;
        }
        Ok((stack, Some(root)))
    }

    pub fn team_vault_status(&self) -> Result<TeamVaultStatusDto, String> {
        let Some(root) = self.workspace_root_snapshot()? else {
            return Ok(TeamVaultStatusDto {
                exists: false,
                unlocked: false,
                path: None,
                secret_names: Vec::new(),
            });
        };
        let path = team_vault_path(&root);
        let exists = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file());
        let guard = self
            .team_vault
            .read()
            .map_err(|_| "failed to acquire team vault lock".to_owned())?;
        let (unlocked, secret_names) = match guard.as_ref() {
            Some(vault) => (true, vault.keys()),
            None => (false, Vec::new()),
        };
        Ok(TeamVaultStatusDto {
            exists,
            unlocked,
            path: Some(path.to_string_lossy().into_owned()),
            secret_names,
        })
    }

    pub fn team_vault_create(&self, passphrase: String) -> Result<TeamVaultStatusDto, String> {
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        ensure_radome_dir_usable(&root)?;
        let path = team_vault_path(&root);
        if std::fs::symlink_metadata(&path).is_ok() {
            return Err("team vault already exists".to_owned());
        }
        let passphrase = Zeroizing::new(passphrase);
        if passphrase.is_empty() {
            return Err("team vault passphrase must not be empty".to_owned());
        }
        let vault = EncryptedVault::create(&passphrase, KdfParams::PRODUCTION)
            .map_err(|err| format!("failed to create team vault: {err}"))?;
        vault
            .save(&path)
            .map_err(|err| format!("failed to save team vault: {err}"))?;
        {
            let mut guard = self
                .team_vault
                .write()
                .map_err(|_| "failed to acquire team vault lock".to_owned())?;
            *guard = Some(vault);
        }
        self.team_vault_status()
    }

    pub fn team_vault_unlock(&self, passphrase: String) -> Result<TeamVaultStatusDto, String> {
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        ensure_radome_dir_usable(&root)?;
        let path = team_vault_path(&root);
        if !std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file()) {
            return Err("team vault does not exist".to_owned());
        }
        if std::fs::symlink_metadata(&path)
            .is_ok_and(|meta| meta.len() > radome_crypto::MAX_VAULT_FILE_BYTES)
        {
            return Err("team vault file is too large".to_owned());
        }
        let raw = std::fs::read_to_string(&path)
            .map_err(|_| "invalid passphrase or corrupted vault".to_owned())?;
        let kdf = radome_crypto::vault_kdf_params_from_json(&raw)
            .map_err(|_| "invalid passphrase or corrupted vault".to_owned())?;
        if kdf.memory_kib > 65_536 || kdf.iterations > 3 || kdf.parallelism > 4 {
            return Err("team vault KDF parameters exceed supported limits".to_owned());
        }
        let passphrase = Zeroizing::new(passphrase);
        let vault = EncryptedVault::from_json(&raw, &passphrase)
            .map_err(|_| "invalid passphrase or corrupted vault".to_owned())?;
        {
            let mut guard = self
                .team_vault
                .write()
                .map_err(|_| "failed to acquire team vault lock".to_owned())?;
            *guard = Some(vault);
        }
        self.team_vault_status()
    }

    pub fn team_vault_lock(&self) -> Result<TeamVaultStatusDto, String> {
        if self.workspace_root_snapshot()?.is_none() {
            return Err("no workspace is open".to_owned());
        }
        {
            let mut guard = self
                .team_vault
                .write()
                .map_err(|_| "failed to acquire team vault lock".to_owned())?;
            *guard = None;
        }
        self.team_vault_status()
    }

    pub fn team_vault_list(&self) -> Result<Vec<VaultSecretEntryDto>, String> {
        if self.workspace_root_snapshot()?.is_none() {
            return Err("no workspace is open".to_owned());
        }
        let guard = self
            .team_vault
            .read()
            .map_err(|_| "failed to acquire team vault lock".to_owned())?;
        let Some(vault) = guard.as_ref() else {
            return Err("team vault is locked".to_owned());
        };
        let mut entries = Vec::new();
        for name in vault.keys() {
            let secret = vault
                .get(&name)
                .map_err(|_| format!("failed to decrypt team vault secret `{name}`"))?
                .ok_or_else(|| format!("failed to decrypt team vault secret `{name}`"))?;
            entries.push(VaultSecretEntryDto {
                name,
                masked_preview: mask_secret_preview(secret.as_str()),
                updated_at: String::new(),
            });
        }
        Ok(entries)
    }

    pub fn team_vault_set_secret(
        &self,
        name: &str,
        value: String,
    ) -> Result<VaultSecretEntryDto, String> {
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        ensure_radome_dir_usable(&root)?;
        let trimmed = name.trim().to_owned();
        if trimmed.is_empty() {
            return Err("secret name must not be empty".to_owned());
        }
        let path = team_vault_path(&root);
        let secret = Zeroizing::new(value);
        let preview = mask_secret_preview(secret.as_str());
        let mut guard = self
            .team_vault
            .write()
            .map_err(|_| "failed to acquire team vault lock".to_owned())?;
        let Some(vault) = guard.as_ref() else {
            return Err("team vault is locked".to_owned());
        };
        let mut updated = vault.clone();
        updated
            .set(&trimmed, &secret)
            .map_err(|err| format!("failed to encrypt team vault secret: {err}"))?;
        updated
            .save(&path)
            .map_err(|err| format!("failed to save team vault: {err}"))?;
        *guard = Some(updated);
        Ok(VaultSecretEntryDto {
            name: trimmed,
            masked_preview: preview,
            updated_at: now_rfc3339(),
        })
    }

    pub fn team_vault_delete_secret(&self, name: &str) -> Result<(), String> {
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        ensure_radome_dir_usable(&root)?;
        let path = team_vault_path(&root);
        let mut guard = self
            .team_vault
            .write()
            .map_err(|_| "failed to acquire team vault lock".to_owned())?;
        let Some(vault) = guard.as_ref() else {
            return Err("team vault is locked".to_owned());
        };
        let mut updated = vault.clone();
        updated.remove(name.trim());
        updated
            .save(&path)
            .map_err(|err| format!("failed to save team vault: {err}"))?;
        *guard = Some(updated);
        Ok(())
    }

    pub fn export_team_bundle(
        &self,
        args: ExportTeamBundleArgs,
    ) -> Result<TeamBundleSummaryDto, String> {
        let ExportTeamBundleArgs {
            output_path,
            include_vault,
        } = args;
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        let output_raw = output_path.trim();
        if output_raw.is_empty() {
            return Err("outputPath is required".to_owned());
        }
        let output_path = PathBuf::from(output_raw);
        if std::fs::symlink_metadata(&output_path).is_ok_and(|meta| meta.is_dir()) {
            return Err(format!("output path `{output_raw}` is a directory"));
        }
        let bundle = radome_core::team_bundle::build_team_bundle(&root, include_vault)
            .map_err(|err| err.to_string())?;
        radome_core::team_bundle::write_team_bundle_file(&output_path, &bundle)
            .map_err(|err| err.to_string())?;
        let bytes = std::fs::metadata(&output_path)
            .map_or(0, |meta| usize::try_from(meta.len()).unwrap_or(usize::MAX));
        Ok(TeamBundleSummaryDto {
            path: output_path.to_string_lossy().into_owned(),
            file_count: bundle.files.len(),
            included_vault: bundle.vault.included,
            vault_imported: false,
            vault_skipped_existing: false,
            bytes,
        })
    }

    pub fn import_team_bundle(
        &self,
        args: ImportTeamBundleArgs,
    ) -> Result<TeamBundleSummaryDto, String> {
        let ImportTeamBundleArgs {
            input_path,
            include_vault,
            overwrite_vault,
        } = args;
        let root = self
            .workspace_root_snapshot()?
            .ok_or_else(|| "no workspace is open".to_owned())?;
        let input_raw = input_path.trim();
        if input_raw.is_empty() {
            return Err("inputPath is required".to_owned());
        }
        let input_path = PathBuf::from(input_raw);
        let meta = std::fs::metadata(&input_path)
            .map_err(|err| format!("failed to read input bundle `{input_raw}`: {err}"))?;
        if !meta.is_file() {
            return Err(format!("input bundle `{input_raw}` must be a regular file"));
        }
        let bytes =
            usize::try_from(meta.len()).map_err(|_| "input bundle file is too large".to_owned())?;
        let bundle = radome_core::team_bundle::read_team_bundle_file(&input_path)
            .map_err(|err| err.to_string())?;
        let mut imported_workspace_cfg: Option<WorkspaceConfig> = None;
        if let Some(file) = bundle
            .files
            .iter()
            .find(|file| file.path == ".radome/workspace.yaml")
        {
            imported_workspace_cfg = Some(
                radome_core::team_bundle::parse_workspace_config_yaml(&file.content)
                    .map_err(|err| err.to_string())?,
            );
        }
        let file_count = bundle.files.len();
        let included_vault = bundle.vault.included;
        let report = radome_core::team_bundle::import_team_bundle(
            &root,
            &bundle,
            include_vault,
            overwrite_vault,
        )
        .map_err(|err| err.to_string())?;

        if report.vault_imported {
            let mut guard = self
                .team_vault
                .write()
                .map_err(|_| "failed to acquire team vault lock".to_owned())?;
            *guard = None;
        }
        if let Some(cfg) = imported_workspace_cfg {
            let mut policy_guard = self
                .workspace_ai_policy
                .write()
                .map_err(|_| "failed to acquire workspace AI policy lock".to_owned())?;
            *policy_guard = cfg.ai_policy;
        }

        Ok(TeamBundleSummaryDto {
            path: input_path.to_string_lossy().into_owned(),
            file_count,
            included_vault,
            vault_imported: report.vault_imported,
            vault_skipped_existing: report.vault_skipped_existing,
            bytes,
        })
    }
}

/// Returns the strictest of the stored workspace AI policy and the client-requested policy.
///
/// Ordering: `Disabled` > `LocalOnly` > `CloudAllowed`. The client may tighten the
/// workspace policy persisted in `.radome/workspace.yaml` but can never loosen it.
pub fn effective_ai_policy(
    stored: WorkspaceAiPolicy,
    requested: WorkspaceAiPolicy,
) -> WorkspaceAiPolicy {
    use WorkspaceAiPolicy::{CloudAllowed, Disabled, LocalOnly};
    match (stored, requested) {
        (Disabled, _) | (_, Disabled) => Disabled,
        (LocalOnly, _) | (_, LocalOnly) => LocalOnly,
        (CloudAllowed, CloudAllowed) => CloudAllowed,
    }
}

/// Returns `true` when a gRPC `protoPath` argument looks like inline `.proto` source
/// rather than a filesystem path.
///
/// Filesystem paths can legitimately contain words such as `syntax` (for example
/// `/home/user/syntax/foo.proto`), so the heuristic requires proto statement punctuation
/// (`;` or `{`) or a newline together with a proto declaration keyword.
fn proto_path_is_inline_source(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return false;
    }
    let has_newline = trimmed.contains('\n') || trimmed.contains('\r');
    let has_proto_keyword = [
        "syntax", "message ", "service ", "package ", "import ", "rpc ", "enum ",
    ]
    .iter()
    .any(|keyword| trimmed.contains(keyword));
    if !has_proto_keyword {
        return false;
    }
    let has_proto_statement_syntax = trimmed.contains(';') || trimmed.contains('{');
    let is_plain_proto_path = !has_newline
        && !has_proto_statement_syntax
        && Path::new(trimmed)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("proto"));
    if is_plain_proto_path {
        return false;
    }
    has_newline || has_proto_statement_syntax
}

/// Standalone multi-protocol / script / tool handlers that do not require `AppCoreState`.
pub async fn execute_grpc_request_standalone(
    args: GrpcRequestArgsDto,
) -> Result<GrpcExecutionResultDto, String> {
    let proto_trimmed = args.proto_path.trim();
    if proto_trimmed.is_empty() {
        return Err("protoPath is required to compile gRPC service descriptors".to_owned());
    }
    let schema = if proto_path_is_inline_source(proto_trimmed) {
        compile_proto_source("inline.proto", proto_trimmed).map_err(|err| err.to_string())?
    } else {
        let proto_path = PathBuf::from(proto_trimmed);
        let include_dir = proto_path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        compile_proto_files(&[proto_path], &[include_dir]).map_err(|err| err.to_string())?
    };

    let request_json: serde_json::Value = if args.payload_json.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(&args.payload_json)
            .map_err(|err| format!("invalid gRPC payload JSON: {err}"))?
    };

    let full_method_path = format!(
        "/{}/{}",
        args.service.trim_start_matches('/'),
        args.method.trim_start_matches('/')
    );
    let result = invoke_grpc_unary(
        &args.endpoint,
        schema.pool(),
        &full_method_path,
        &request_json,
        &args.metadata,
        Duration::from_secs(30),
    )
    .await
    .map_err(|err| err.to_string())?;

    let status_name = grpc_status_name(result.status_code).to_owned();
    let response_json = serde_json::to_string_pretty(&result.response_json)
        .unwrap_or_else(|_| result.response_json.to_string());

    Ok(GrpcExecutionResultDto {
        status_code: result.status_code,
        status_name,
        response_json,
        trailers: result.response_metadata,
        duration_ms: result.elapsed_ms,
    })
}

pub fn reflect_grpc_services_standalone(
    endpoint: &str,
) -> Result<Vec<GrpcReflectedServiceDto>, String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return Err("gRPC endpoint or .proto path must not be empty".to_owned());
    }
    let candidate = PathBuf::from(trimmed);
    if candidate.is_file() {
        let include_dir = candidate
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let schema =
            compile_proto_files(&[candidate], &[include_dir]).map_err(|err| err.to_string())?;
        return Ok(schema
            .services()
            .iter()
            .map(|svc| GrpcReflectedServiceDto {
                service: svc.full_name.clone(),
                methods: svc.methods.iter().map(|m| m.name.clone()).collect(),
            })
            .collect());
    }
    let _ = Url::parse(trimmed).map_err(|err| format!("invalid gRPC endpoint URL: {err}"))?;
    Err(
        "live gRPC server reflection requires a local .proto path or reflection-enabled endpoint"
            .to_owned(),
    )
}

pub async fn sse_connect_standalone(url: String) -> Result<Vec<SseEventItemDto>, String> {
    let result = stream_sse(&url, &[], 64, Duration::from_secs(10))
        .await
        .map_err(|err| err.to_string())?;
    let ts = now_rfc3339();
    Ok(result
        .events
        .into_iter()
        .enumerate()
        .map(|(idx, ev)| SseEventItemDto {
            id: ev.id.unwrap_or_else(|| format!("sse_{idx}")),
            event_type: ev.event,
            data: ev.data,
            timestamp: ts.clone(),
        })
        .collect())
}

pub async fn run_quickjs_script_standalone(
    args: ScriptRunArgsDto,
) -> Result<ScriptExecutionReportDto, String> {
    let phase = args.phase.clone();
    let code = args.code.clone();
    let ctx: ScriptContext = if args.context_json.trim().is_empty() {
        ScriptContext::default()
    } else {
        serde_json::from_str(&args.context_json)
            .map_err(|err| format!("invalid script context JSON: {err}"))?
    };

    let started = Instant::now();
    let outcome =
        tokio::task::spawn_blocking(move || execute_script(&code, &ctx, SandboxLimits::default()))
            .await
            .map_err(|err| format!("QuickJS worker join error: {err}"))?;

    let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;
    let memory_limit_mb = (DEFAULT_SCRIPT_MEMORY_LIMIT_BYTES / (1024 * 1024)) as u64;

    match outcome {
        Ok(res) => {
            let mut logs = res.logs;
            for test in res.tests {
                let status = if test.passed { "PASS" } else { "FAIL" };
                match test.error {
                    Some(err) => logs.push(format!("[{status}] {}: {err}", test.name)),
                    None => logs.push(format!("[{status}] {}", test.name)),
                }
            }
            Ok(ScriptExecutionReportDto {
                phase,
                duration_ms,
                memory_limit_mb,
                timeout_ms: DEFAULT_SCRIPT_TIMEOUT_MS,
                logs,
                error: None,
                mutated_vars: res.env_updates,
            })
        }
        Err(err) => Ok(ScriptExecutionReportDto {
            phase,
            duration_ms,
            memory_limit_mb,
            timeout_ms: DEFAULT_SCRIPT_TIMEOUT_MS,
            logs: Vec::new(),
            error: Some(err.to_string()),
            mutated_vars: BTreeMap::new(),
        }),
    }
}

pub fn import_collection_standalone(
    format: String,
    raw_content: &str,
) -> Result<ImportCollectionResultDto, String> {
    let mut warnings = Vec::new();
    let specs = match format.as_str() {
        "postman" => import_collection(ImportFormat::PostmanV21, raw_content),
        "insomnia" => import_collection(ImportFormat::InsomniaV5, raw_content)
            .or_else(|_| import_collection(ImportFormat::InsomniaV4, raw_content)),
        "bruno" => import_collection(ImportFormat::Bruno, raw_content),
        "openapi" => import_collection(ImportFormat::OpenApi3, raw_content),
        "har" => import_collection(ImportFormat::Har12, raw_content),
        "curl" => import_collection(ImportFormat::Curl, raw_content),
        other => {
            return Err(format!("unsupported import format `{other}`"));
        }
    }
    .map_err(|err| err.to_string())?;

    if specs.is_empty() {
        warnings.push("No requests were found in the imported document.".to_owned());
    }

    let requests: Vec<CollectionRequestItemDto> =
        specs.into_iter().map(request_spec_to_dto).collect();
    let imported_count = requests.len();

    Ok(ImportCollectionResultDto {
        format,
        imported_count,
        requests,
        warnings,
    })
}

pub fn lint_openapi_spec_standalone(spec_yaml: &str) -> Result<Vec<OpenApiLintIssueDto>, String> {
    let findings = lint_openapi(spec_yaml).map_err(|err| err.to_string())?;
    Ok(findings
        .into_iter()
        .map(|f| OpenApiLintIssueDto {
            severity: match f.severity {
                LintSeverity::Error => "error".to_owned(),
                LintSeverity::Warning => "warning".to_owned(),
            },
            path: f.path,
            rule: f.rule,
            message: f.message,
        })
        .collect())
}

/// Bounded FIFO cache of recent executions keyed by execution id.
pub struct ExecutionStore {
    order: VecDeque<String>,
    entries: HashMap<String, HttpExecutionResult>,
}

impl std::fmt::Debug for ExecutionStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecutionStore")
            .field("retained_count", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl Default for ExecutionStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecutionStore {
    pub fn new() -> Self {
        Self {
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    pub fn insert(
        &mut self,
        execution_id: String,
        result: HttpExecutionResult,
    ) -> Option<HttpExecutionResult> {
        let evicted = if self.entries.len() >= MAX_RETAINED_EXECUTIONS {
            self.order
                .pop_front()
                .and_then(|oldest| self.entries.remove(&oldest))
        } else {
            None
        };
        self.order.push_back(execution_id.clone());
        self.entries.insert(execution_id, result);
        evicted
    }

    pub fn get(&self, execution_id: &str) -> Option<&HttpExecutionResult> {
        self.entries.get(execution_id)
    }
}

/// A validated `radome-payload://` request (either line-range or raw bytes via `?raw=1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadRangeRequest {
    pub execution_id: String,
    pub start_line: usize,
    pub count: usize,
    pub raw: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PayloadUriError {
    BadRequest(String),
    NotFound(String),
    Internal(String),
}

impl PayloadUriError {
    pub fn status(&self) -> u16 {
        match self {
            Self::BadRequest(_) => 400,
            Self::NotFound(_) => 404,
            Self::Internal(_) => 500,
        }
    }

    pub fn into_message(self) -> String {
        match self {
            Self::BadRequest(message) | Self::NotFound(message) | Self::Internal(message) => {
                message
            }
        }
    }
}

// ============================================================================
// IPC DTOs (exact match with `apps/desktop/src/lib/types.ts`)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct TimingBreakdownDto {
    pub ttfb_ms: f64,
    pub download_ms: f64,
    pub total_ms: f64,
    pub redirects_followed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tcp_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cert_subject: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionSummaryDto {
    pub execution_id: String,
    pub status: u16,
    pub final_url: String,
    pub headers: Vec<(String, String)>,
    pub total_bytes: u64,
    pub total_lines: usize,
    pub sha256_hex: String,
    pub timing: TimingBreakdownDto,
    pub is_spilled: bool,
    pub preview_text: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthConfigDto {
    #[serde(rename = "type")]
    pub auth_type: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub realm: Option<String>,
    #[serde(default)]
    pub api_key_name: Option<String>,
    #[serde(default)]
    pub api_key_value: Option<String>,
    #[serde(default)]
    pub api_key_in: Option<String>,
    #[serde(default)]
    pub aws_access_key_id: Option<String>,
    #[serde(default)]
    pub aws_secret_key_ref: Option<String>,
    #[serde(default)]
    pub aws_region: Option<String>,
    #[serde(default)]
    pub aws_service: Option<String>,
}

impl std::fmt::Debug for AuthConfigDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthConfigDto")
            .field("auth_type", &self.auth_type)
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("realm", &self.realm)
            .field("api_key_name", &self.api_key_name)
            .field(
                "api_key_value",
                &self.api_key_value.as_ref().map(|_| "[REDACTED]"),
            )
            .field("api_key_in", &self.api_key_in)
            .field("aws_access_key_id", &self.aws_access_key_id)
            .field(
                "aws_secret_key_ref",
                &self.aws_secret_key_ref.as_ref().map(|_| "[REDACTED]"),
            )
            .field("aws_region", &self.aws_region)
            .field("aws_service", &self.aws_service)
            .finish()
    }
}

impl Drop for AuthConfigDto {
    fn drop(&mut self) {
        if let Some(tok) = self.token.as_mut() {
            tok.zeroize();
        }
        if let Some(pass) = self.password.as_mut() {
            pass.zeroize();
        }
        if let Some(key) = self.api_key_value.as_mut() {
            key.zeroize();
        }
        if let Some(secret) = self.aws_secret_key_ref.as_mut() {
            secret.zeroize();
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TlsConfigDto {
    #[serde(default)]
    pub ca_cert_path: String,
    #[serde(default)]
    pub client_cert_path: String,
    #[serde(default)]
    pub client_key_path: String,
    #[serde(default)]
    pub danger_skip_verify_for_host: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfigDto {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub no_proxy: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipartPartDto {
    pub name: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub data_base64: Option<String>,
    #[serde(default)]
    pub file_path: Option<String>,
}

impl std::fmt::Debug for MultipartPartDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MultipartPartDto")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("value", &self.value)
            .field("file_name", &self.file_name)
            .field("content_type", &self.content_type)
            .field(
                "data_base64_len",
                &self.data_base64.as_ref().map(String::len),
            )
            .field("file_path", &self.file_path)
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteHttpArgs {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    #[serde(default)]
    pub auth: Option<AuthConfigDto>,
    #[serde(default)]
    pub tls: Option<TlsConfigDto>,
    #[serde(default)]
    pub proxy: Option<ProxyConfigDto>,
    #[serde(default)]
    pub body_mode: Option<String>,
    #[serde(default)]
    pub multipart_fields: Option<Vec<(String, String)>>,
    #[serde(default)]
    pub binary_file_path: Option<String>,
    #[serde(default)]
    pub form_fields: Option<Vec<(String, String)>>,
    #[serde(default)]
    pub multipart_parts: Option<Vec<MultipartPartDto>>,
    #[serde(default)]
    pub binary_data_base64: Option<String>,
    #[serde(default)]
    pub binary_file_name: Option<String>,
    #[serde(default)]
    pub binary_content_type: Option<String>,
    #[serde(default)]
    pub environment: Option<String>,
}

impl std::fmt::Debug for ExecuteHttpArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExecuteHttpArgs")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &self.headers)
            .field("body", &self.body)
            .field("auth", &self.auth)
            .field("tls", &self.tls)
            .field("proxy", &self.proxy)
            .field("body_mode", &self.body_mode)
            .field("multipart_fields", &self.multipart_fields)
            .field("binary_file_path", &self.binary_file_path)
            .field("form_fields", &self.form_fields)
            .field("multipart_parts", &self.multipart_parts)
            .field(
                "binary_data_base64_len",
                &self.binary_data_base64.as_ref().map(String::len),
            )
            .field("binary_file_name", &self.binary_file_name)
            .field("binary_content_type", &self.binary_content_type)
            .field("environment", &self.environment)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentDto {
    pub name: String,
    pub file_name: String,
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEnvironmentsDto {
    pub active_env: String,
    pub environments: Vec<EnvironmentDto>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamVaultStatusDto {
    pub exists: bool,
    pub unlocked: bool,
    pub path: Option<String>,
    pub secret_names: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTeamBundleArgs {
    pub output_path: String,
    #[serde(default)]
    pub include_vault: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportTeamBundleArgs {
    pub input_path: String,
    #[serde(default)]
    pub include_vault: bool,
    #[serde(default)]
    pub overwrite_vault: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TeamBundleSummaryDto {
    pub path: String,
    pub file_count: usize,
    pub included_vault: bool,
    pub vault_imported: bool,
    pub vault_skipped_existing: bool,
    pub bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct WorkspaceSettings {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default = "default_active_env")]
    active_env: String,
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            schema_version: default_schema_version(),
            active_env: default_active_env(),
        }
    }
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_active_env() -> String {
    DEFAULT_ACTIVE_ENV.to_owned()
}

#[derive(Debug, Serialize)]
pub struct WorkspaceConfigDto {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub ai_policy: WorkspaceAiPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRequestItemDto {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub protocol: String,
    pub method: String,
    pub url: String,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<(String, String)>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum CollectionNodeDto {
    Folder {
        id: String,
        kind: String,
        name: String,
        children: Vec<CollectionNodeDto>,
    },
    Request(CollectionRequestItemDto),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultSecretEntryDto {
    pub name: String,
    pub masked_preview: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphQlRequestArgsDto {
    pub endpoint: String,
    pub query: String,
    #[serde(default)]
    pub variables_json: String,
    #[serde(default)]
    pub operation_name: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphQlSchemaSummaryDto {
    pub query_fields: Vec<String>,
    pub mutation_fields: Vec<String>,
    pub subscription_fields: Vec<String>,
    pub type_count: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrpcRequestArgsDto {
    pub endpoint: String,
    pub proto_path: String,
    pub service: String,
    pub method: String,
    #[serde(default)]
    pub stream_mode: String,
    #[serde(default)]
    pub metadata: Vec<(String, String)>,
    #[serde(default)]
    pub payload_json: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrpcExecutionResultDto {
    pub status_code: i32,
    pub status_name: String,
    pub response_json: String,
    pub trailers: Vec<(String, String)>,
    pub duration_ms: f64,
}

#[derive(Debug, Serialize)]
pub struct GrpcReflectedServiceDto {
    pub service: String,
    pub methods: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WsMessageItemDto {
    pub id: String,
    pub direction: String,
    pub timestamp: String,
    pub payload: String,
    pub format: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SseEventItemDto {
    pub id: String,
    pub event_type: String,
    pub data: String,
    pub timestamp: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfigDto {
    pub transport: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTrustStatusDto {
    pub transport: String,
    pub command_sha256: Option<String>,
    pub trusted: bool,
    pub requires_approval: bool,
    pub command_preview: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolInfoDto {
    pub name: String,
    pub description: String,
    pub input_schema_json: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolCallResultDto {
    pub tool_name: String,
    pub is_error: bool,
    pub content_text: String,
    pub duration_ms: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRunArgsDto {
    pub phase: String,
    pub code: String,
    #[serde(default)]
    pub context_json: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptExecutionReportDto {
    pub phase: String,
    pub duration_ms: f64,
    pub memory_limit_mb: u64,
    pub timeout_ms: u64,
    pub logs: Vec<String>,
    pub error: Option<String>,
    pub mutated_vars: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportCollectionResultDto {
    pub format: String,
    pub imported_count: usize,
    pub requests: Vec<CollectionRequestItemDto>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenApiLintIssueDto {
    pub severity: String,
    pub path: String,
    pub rule: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MockRouteConfigDto {
    pub id: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    #[serde(default)]
    pub latency_ms: u64,
    #[serde(default)]
    pub error_rate: f64,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MockServerStateDto {
    pub running: bool,
    pub listen_addr: String,
    pub routes: Vec<MockRouteConfigDto>,
    pub hit_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileStatusDto {
    pub path: String,
    pub status: String,
    pub diff_preview: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitWorkspaceStatusDto {
    pub branch: String,
    pub ahead: usize,
    pub behind: usize,
    pub clean: bool,
    pub files: Vec<GitFileStatusDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrubPreviewDto {
    pub model: String,
    pub scrubbed_prompt: String,
    pub redaction_count: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSendArgsDto {
    pub policy: WorkspaceAiPolicy,
    pub provider: ProviderKind,
    pub endpoint: String,
    pub model: String,
    pub workflow: AiWorkflowKind,
    pub schema_only: bool,
    pub approved_scrubbed_prompt: String,
    #[serde(default)]
    pub redaction_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSendResultDto {
    pub model: String,
    pub provider: ProviderKind,
    pub workflow: AiWorkflowKind,
    pub output: String,
    pub redaction_count: usize,
    pub schema_only: bool,
}

// ============================================================================
// Validation, Parsing & Helper Functions
// ============================================================================

pub fn validate_execute_args(args: &ExecuteHttpArgs) -> Result<(), String> {
    if args.headers.len() > MAX_REQUEST_HEADERS {
        return Err(format!(
            "too many request headers ({} > {MAX_REQUEST_HEADERS})",
            args.headers.len()
        ));
    }
    let body_len = args.body.as_ref().map_or(0, String::len);
    if body_len > MAX_REQUEST_BODY_BYTES {
        return Err(format!(
            "request body too large ({body_len} > {MAX_REQUEST_BODY_BYTES} bytes)"
        ));
    }
    if let Some(fields) = &args.multipart_fields {
        let total: usize = fields.iter().map(|(k, v)| k.len() + v.len()).sum();
        if total > MAX_REQUEST_BODY_BYTES {
            return Err(format!(
                "multipart payload too large ({total} > {MAX_REQUEST_BODY_BYTES} bytes)"
            ));
        }
    }
    if let Some(fields) = &args.form_fields {
        let total: usize = fields.iter().map(|(k, v)| k.len() + v.len()).sum();
        if total > MAX_REQUEST_BODY_BYTES {
            return Err(format!(
                "form payload too large ({total} > {MAX_REQUEST_BODY_BYTES} bytes)"
            ));
        }
    }
    if let Some(parts) = &args.multipart_parts {
        if parts.len() > MAX_MULTIPART_PARTS {
            return Err(format!(
                "too many multipart parts ({} > {MAX_MULTIPART_PARTS})",
                parts.len()
            ));
        }
        let mut estimated_total = 0usize;
        for part in parts {
            let text_len = part.name.len()
                + part.value.as_ref().map_or(0, String::len)
                + part.file_name.as_ref().map_or(0, String::len)
                + part.content_type.as_ref().map_or(0, String::len)
                + part.file_path.as_ref().map_or(0, String::len);
            if text_len > MAX_REQUEST_BODY_BYTES {
                return Err(format!(
                    "multipart payload too large ({text_len} > {MAX_REQUEST_BODY_BYTES} bytes)"
                ));
            }
            let mut decoded_estimate = 0usize;
            if let Some(encoded) = &part.data_base64 {
                if encoded.len() > MAX_BASE64_INPUT_LEN {
                    return Err(format!(
                        "multipart part base64 payload too large ({} > {MAX_BASE64_INPUT_LEN} bytes)",
                        encoded.len()
                    ));
                }
                decoded_estimate = encoded.len().saturating_mul(3) / 4;
            }
            estimated_total = estimated_total
                .saturating_add(text_len)
                .saturating_add(decoded_estimate)
                .saturating_add(MULTIPART_PART_OVERHEAD_BYTES);
            if estimated_total > MAX_REQUEST_BODY_BYTES {
                return Err(format!(
                    "multipart payload too large ({estimated_total} > {MAX_REQUEST_BODY_BYTES} bytes)"
                ));
            }
        }
    }
    if let Some(encoded) = &args.binary_data_base64
        && encoded.len() > MAX_BASE64_INPUT_LEN
    {
        return Err(format!(
            "binary base64 payload too large ({} > {MAX_BASE64_INPUT_LEN} bytes)",
            encoded.len()
        ));
    }
    if let Some(auth) = &args.auth {
        if auth.auth_type == "aws_sigv4" {
            let is_multipart = args.body_mode.as_deref().map(str::trim) == Some("multipart")
                || args
                    .multipart_fields
                    .as_ref()
                    .is_some_and(|fields| !fields.is_empty());
            if is_multipart {
                return Err(
                    "AWS SigV4 signing is not supported with multipart/form-data bodies".to_owned(),
                );
            }
        }
        if auth.auth_type == "api_key"
            && let Some(raw) = auth.api_key_in.as_deref()
        {
            let normalized = raw.trim().to_ascii_lowercase();
            if !matches!(normalized.as_str(), "" | "header" | "query" | "cookie") {
                return Err(format!("unsupported apiKeyIn location: {raw}"));
            }
        }
    }
    Ok(())
}

pub fn is_valid_execution_id(execution_id: &str) -> bool {
    !execution_id.is_empty()
        && execution_id.len() <= 64
        && execution_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Parses both payload URI forms emitted by Tauri across platforms:
///
/// - `radome-payload://localhost/<execution_id>?start=<line>&count=<lines>` (Linux/macOS)
/// - `http://radome-payload.localhost/<execution_id>?start=<line>&count=<lines>` (Windows)
/// - `?raw=1` returns raw payload bytes for media/binary viewers.
pub fn parse_payload_uri(uri: &str) -> Result<PayloadRangeRequest, PayloadUriError> {
    let parsed = Url::parse(uri)
        .map_err(|_| PayloadUriError::BadRequest("invalid radome-payload URI".to_owned()))?;

    let origin_supported = match parsed.scheme() {
        "radome-payload" => parsed.host_str() == Some("localhost"),
        "http" => parsed.host_str() == Some("radome-payload.localhost"),
        _ => false,
    } && parsed.port().is_none();
    if !origin_supported {
        return Err(PayloadUriError::BadRequest(
            "unsupported radome-payload URI origin".to_owned(),
        ));
    }

    let Some(mut segments) = parsed.path_segments() else {
        return Err(PayloadUriError::BadRequest(
            "radome-payload URI is missing an execution id".to_owned(),
        ));
    };
    let Some(execution_id) = segments.next() else {
        return Err(PayloadUriError::BadRequest(
            "radome-payload URI is missing an execution id".to_owned(),
        ));
    };
    if segments.next().is_some() || !is_valid_execution_id(execution_id) {
        return Err(PayloadUriError::BadRequest(
            "radome-payload URI must contain a single valid execution id segment".to_owned(),
        ));
    }

    let mut start_line = DEFAULT_URI_START_LINE;
    let mut count = DEFAULT_URI_COUNT;
    let mut raw = false;
    for (key, value) in parsed.query_pairs() {
        match key.as_ref() {
            "start" => {
                start_line = value.parse::<usize>().map_err(|_| {
                    PayloadUriError::BadRequest("invalid `start` query parameter".to_owned())
                })?;
            }
            "count" => {
                let parsed_count = value.parse::<usize>().map_err(|_| {
                    PayloadUriError::BadRequest("invalid `count` query parameter".to_owned())
                })?;
                count = parsed_count.min(MAX_LINES_PER_READ);
            }
            "raw" => match value.as_ref() {
                "1" | "true" => raw = true,
                "0" | "false" => raw = false,
                _ => {
                    return Err(PayloadUriError::BadRequest(
                        "invalid `raw` query parameter".to_owned(),
                    ));
                }
            },
            _ => {}
        }
    }

    Ok(PayloadRangeRequest {
        execution_id: execution_id.to_owned(),
        start_line,
        count,
        raw,
    })
}

/// Returns a safe non-executable Content-Type for `?raw=1` responses.
/// Active document types (`text/html`, `image/svg+xml`, `application/javascript`) are
/// downgraded to `application/octet-stream` to prevent XSS inside the `WebView`.
pub fn safe_raw_content_type(headers: &[(String, String)]) -> String {
    let raw_ct = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        });
    match raw_ct.as_deref() {
        Some(
            ct @ ("image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif"
            | "image/bmp" | "image/x-icon" | "image/tiff" | "image/apng" | "application/pdf"
            | "audio/mpeg" | "audio/ogg" | "audio/wav" | "video/mp4" | "video/webm"
            | "application/json" | "text/plain"),
        ) => ct.to_owned(),
        _ => "application/octet-stream".to_owned(),
    }
}

/// Best-effort deletion of an evicted execution's spilled payload file.
pub fn remove_evicted_spill_file(evicted: Option<HttpExecutionResult>) {
    let Some(HttpExecutionResult {
        payload: PayloadStorage::SpilledFile { path, .. },
        ..
    }) = evicted
    else {
        return;
    };
    let _ = std::fs::remove_file(path);
}

/// Best-effort removal of stale spill files left behind by previous runs.
pub fn cleanup_stale_spill_files(spill_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(spill_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name.starts_with("payload_")
            && Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Maps an image file extension (with or without a leading `.`, case-insensitive)
/// to its MIME type. Covers the 12 image extensions supported for uploads.
pub fn image_mime_for_extension(ext: &str) -> Option<&'static str> {
    let normalized = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match normalized.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "avif" => Some("image/avif"),
        "tiff" | "tif" => Some("image/tiff"),
        "apng" => Some("image/apng"),
        _ => None,
    }
}

/// Infers an upload MIME type from a file name's extension (images, json/xml/txt/csv/pdf/zip/yaml).
pub fn mime_type_for_file_name(name: &str) -> Option<&'static str> {
    let trimmed = name.trim();
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let (_, ext) = base.rsplit_once('.')?;
    if ext.is_empty() {
        return None;
    }
    if let Some(mime) = image_mime_for_extension(ext) {
        return Some(mime);
    }
    match ext.to_ascii_lowercase().as_str() {
        "json" => Some("application/json"),
        "xml" => Some("application/xml"),
        "txt" => Some("text/plain"),
        "csv" => Some("text/csv"),
        "pdf" => Some("application/pdf"),
        "zip" => Some("application/zip"),
        "yaml" | "yml" => Some("application/yaml"),
        _ => None,
    }
}

/// Returns the caller-provided content type when non-empty, otherwise detects one
/// from `file_name`, falling back to `application/octet-stream`.
pub fn detect_upload_mime(file_name: &str, provided: Option<&str>) -> String {
    if let Some(ct) = provided.map(str::trim).filter(|s| !s.is_empty()) {
        return ct.to_owned();
    }
    mime_type_for_file_name(file_name)
        .unwrap_or("application/octet-stream")
        .to_owned()
}

fn is_mime_token_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#' | b'$' | b'&' | b'-' | b'^' | b'_' | b'.' | b'+' | b'~'
        )
}

fn validate_upload_content_type(raw: &str) -> Result<String, String> {
    let ct = raw.trim();
    if ct.is_empty() {
        return Err("content type must not be empty".to_owned());
    }
    if ct.len() > 256 {
        return Err("content type exceeds 256 bytes".to_owned());
    }
    if ct.bytes().any(|b| b.is_ascii_control() || b == 0x7f) {
        return Err("content type must not contain control characters".to_owned());
    }
    let (essence, params) = match ct.split_once(';') {
        Some((essence, params)) => (essence.trim(), Some(params)),
        None => (ct, None),
    };
    let Some((ty, subtype)) = essence.split_once('/') else {
        return Err(format!(
            "invalid content type `{ct}` (expected type/subtype)"
        ));
    };
    let token_ok = |part: &str| !part.is_empty() && part.bytes().all(is_mime_token_char);
    if !token_ok(ty) || !token_ok(subtype) || subtype.contains('/') {
        return Err(format!(
            "invalid content type `{ct}` (expected type/subtype)"
        ));
    }
    if let Some(params) = params {
        for param in params.split(';') {
            let param = param.trim();
            if param.is_empty() || !param.contains('=') {
                return Err(format!("invalid content type parameters in `{ct}`"));
            }
        }
    }
    Ok(ct.to_owned())
}

/// Normalizes an upload file name to a safe basename: path separators become `/`
/// and only the basename is kept, control characters are stripped, empty names
/// fall back to `file`, and names are truncated to 255 UTF-8 bytes.
fn sanitize_upload_file_name(raw: Option<&str>) -> String {
    let raw = raw.unwrap_or("");
    let normalized = raw.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    let cleaned: String = base.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return DEFAULT_MULTIPART_FILE_NAME.to_owned();
    }
    if trimmed.len() <= MAX_UPLOAD_FILE_NAME_BYTES {
        return trimmed.to_owned();
    }
    let mut end = MAX_UPLOAD_FILE_NAME_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let truncated = trimmed[..end].trim_end();
    if truncated.is_empty() {
        DEFAULT_MULTIPART_FILE_NAME.to_owned()
    } else {
        truncated.to_owned()
    }
}

fn validate_multipart_part_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("multipart part name must not be empty".to_owned());
    }
    if name.len() > 256 {
        return Err("multipart part name exceeds 256 bytes".to_owned());
    }
    if name.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err("multipart part name must not contain CR, LF, or NUL".to_owned());
    }
    Ok(())
}

fn strip_data_url_prefix_and_whitespace(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim_start();
    let mut body = raw;
    if trimmed
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
    {
        let Some(comma) = trimmed.find(',') else {
            return Err("data URL payload is missing a comma separator".to_owned());
        };
        let header = &trimmed[..comma];
        if !header.to_ascii_lowercase().ends_with(";base64") {
            return Err("data URL payload must be base64-encoded".to_owned());
        }
        body = &trimmed[comma + 1..];
    }
    Ok(body.chars().filter(|c| !c.is_ascii_whitespace()).collect())
}

fn decode_base64_payload(encoded: &str) -> Result<Vec<u8>, String> {
    let cleaned = strip_data_url_prefix_and_whitespace(encoded)?;
    base64_decode(&cleaned).map_err(|err| err.to_string())
}

fn validate_rendered_header(name: &str, value: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err(
            "resolved header name must not be empty or contain control characters".to_owned(),
        );
    }
    if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err("resolved header value must not contain control characters".to_owned());
    }
    Ok(())
}

fn render_optional_auth_field(
    render: &dyn Fn(&str) -> Result<String, String>,
    value: Option<&String>,
) -> Result<Option<String>, String> {
    match value {
        Some(raw) => Ok(Some(render(raw)?)),
        None => Ok(None),
    }
}

fn resolve_auth_config(
    auth: &AuthConfigDto,
    render: &dyn Fn(&str) -> Result<String, String>,
) -> Result<AuthConfigDto, String> {
    Ok(AuthConfigDto {
        auth_type: auth.auth_type.clone(),
        token: render_optional_auth_field(render, auth.token.as_ref())?,
        username: render_optional_auth_field(render, auth.username.as_ref())?,
        password: render_optional_auth_field(render, auth.password.as_ref())?,
        realm: render_optional_auth_field(render, auth.realm.as_ref())?,
        api_key_name: render_optional_auth_field(render, auth.api_key_name.as_ref())?,
        api_key_value: render_optional_auth_field(render, auth.api_key_value.as_ref())?,
        api_key_in: auth.api_key_in.clone(),
        aws_access_key_id: render_optional_auth_field(render, auth.aws_access_key_id.as_ref())?,
        aws_secret_key_ref: render_optional_auth_field(render, auth.aws_secret_key_ref.as_ref())?,
        aws_region: render_optional_auth_field(render, auth.aws_region.as_ref())?,
        aws_service: render_optional_auth_field(render, auth.aws_service.as_ref())?,
    })
}

fn push_mask_needle(entries: &mut Vec<(String, String)>, needle: String, placeholder: &str) {
    if needle.len() < MIN_MASKED_SECRET_LEN {
        return;
    }
    if entries.iter().any(|(existing, _)| existing == &needle) {
        return;
    }
    entries.push((needle, placeholder.to_owned()));
}

/// Replaces known secret values (length >= 4) with `{{ secret.NAME }}` placeholders.
///
/// Matching is single-pass (longest needle first) over the original text so inserted
/// placeholders are never re-scanned. Both the raw value and its form-urlencoded form
/// are masked so secrets injected into query strings are also covered.
fn mask_secrets_in_text(text: &str, secrets: &[(String, SecretString)]) -> String {
    let mut entries: Vec<(String, String)> = Vec::new();
    for (name, value) in secrets {
        if name.is_empty() {
            continue;
        }
        let raw = value.as_str();
        if raw.len() < MIN_MASKED_SECRET_LEN {
            continue;
        }
        let placeholder = format!("{{{{ secret.{name} }}}}");
        push_mask_needle(&mut entries, raw.to_owned(), &placeholder);
        let encoded: String = url::form_urlencoded::byte_serialize(raw.as_bytes()).collect();
        if encoded != raw {
            push_mask_needle(&mut entries, encoded, &placeholder);
        }
    }
    if entries.is_empty() {
        return text.to_owned();
    }
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.0.len()));
    let mut out = String::with_capacity(text.len());
    let mut idx = 0usize;
    while idx < text.len() {
        if let Some((needle, placeholder)) = entries
            .iter()
            .find(|(needle, _)| text[idx..].starts_with(needle.as_str()))
        {
            out.push_str(placeholder);
            idx += needle.len();
        } else {
            let Some(ch) = text[idx..].chars().next() else {
                break;
            };
            out.push(ch);
            idx += ch.len_utf8();
        }
    }
    out
}

fn append_auth_secret_candidates(out: &mut Vec<(String, SecretString)>, auth: &AuthConfigDto) {
    let candidates: [(&str, Option<&str>); 4] = [
        ("AUTH_TOKEN", auth.token.as_deref()),
        ("AUTH_PASSWORD", auth.password.as_deref()),
        ("AUTH_API_KEY", auth.api_key_value.as_deref()),
        ("AUTH_AWS_SECRET", auth.aws_secret_key_ref.as_deref()),
    ];
    for (name, value) in candidates {
        let Some(value) = value else {
            continue;
        };
        if value.len() < MIN_MASKED_SECRET_LEN {
            continue;
        }
        if out.iter().any(|(_, existing)| existing.as_str() == value) {
            continue;
        }
        out.push((name.to_owned(), Zeroizing::new(value.to_owned())));
    }
}

fn team_vault_path(root: &Path) -> PathBuf {
    root.join(TEAM_VAULT_FILE_REL)
}

fn ensure_radome_dir_usable(root: &Path) -> Result<(), String> {
    let meta_dir = root.join(WORKSPACE_META_DIR);
    match std::fs::symlink_metadata(&meta_dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(".radome directory must not be a symlink".to_owned())
        }
        Ok(meta) if !meta.is_dir() => Err(".radome path must be a directory".to_owned()),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("failed to inspect .radome directory: {err}")),
    }
}

fn validate_environment_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("environment name must not be empty".to_owned());
    }
    if trimmed.len() > MAX_ENVIRONMENT_NAME_LEN
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "invalid environment name `{trimmed}` (expected 1-{MAX_ENVIRONMENT_NAME_LEN} characters of letters, digits, `_`, or `-`)"
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_environment_variables(
    variables: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    if variables.len() > MAX_ENVIRONMENT_VARIABLES {
        return Err(format!(
            "too many environment variables ({} > {MAX_ENVIRONMENT_VARIABLES})",
            variables.len()
        ));
    }
    let mut total = 0usize;
    let mut validated = BTreeMap::new();
    for (raw_key, value) in variables {
        let key = raw_key.trim().to_owned();
        if key.is_empty() {
            return Err("environment variable key must not be empty".to_owned());
        }
        if key.len() > MAX_ENVIRONMENT_KEY_LEN {
            return Err(format!(
                "environment variable key exceeds {MAX_ENVIRONMENT_KEY_LEN} bytes"
            ));
        }
        if key.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
            return Err("environment variable key must not contain control characters".to_owned());
        }
        if validated.contains_key(&key) {
            return Err(format!("duplicate environment variable key `{key}`"));
        }
        total = total.saturating_add(key.len()).saturating_add(value.len());
        if total > MAX_ENVIRONMENT_TOTAL_BYTES {
            return Err(format!(
                "environment variables exceed {MAX_ENVIRONMENT_TOTAL_BYTES} byte limit"
            ));
        }
        validated.insert(key, value);
    }
    Ok(validated)
}

fn find_environment_file(envs_dir: &Path, name: &str) -> Option<PathBuf> {
    for ext in ["yaml", "yml"] {
        let candidate = envs_dir.join(format!("{name}.{ext}"));
        if let Ok(meta) = std::fs::symlink_metadata(&candidate)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            return Some(candidate);
        }
    }
    None
}

fn load_environment_file_bounded(path: &Path) -> Result<EnvironmentFile, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|_| "failed to read environment file".to_owned())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("environment file must be a regular file".to_owned());
    }
    if meta.len() > MAX_ENVIRONMENT_FILE_BYTES as u64 {
        return Err(format!(
            "environment file exceeds {MAX_ENVIRONMENT_FILE_BYTES} byte limit"
        ));
    }
    read_yaml::<EnvironmentFile>(path)
        .map_err(|err| format!("failed to parse environment file: {err}"))
}

fn load_workspace_settings(root: &Path) -> WorkspaceSettings {
    let path = root.join(WORKSPACE_SETTINGS_REL);
    let default = WorkspaceSettings::default();
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return default;
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_SETTINGS_FILE_BYTES {
        return default;
    }
    let Ok(settings) = read_yaml::<WorkspaceSettings>(&path) else {
        return default;
    };
    match validate_environment_name(&settings.active_env) {
        Ok(active_env) => WorkspaceSettings {
            schema_version: if settings.schema_version == 0 {
                SCHEMA_VERSION
            } else {
                settings.schema_version
            },
            active_env,
        },
        Err(_) => default,
    }
}

fn save_workspace_settings(root: &Path, settings: &WorkspaceSettings) -> Result<(), String> {
    let meta_dir = root.join(WORKSPACE_META_DIR);
    match std::fs::symlink_metadata(&meta_dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(".radome directory must not be a symlink".to_owned());
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(".radome path is not a directory".to_owned());
        }
        _ => {}
    }
    write_yaml_lf(&meta_dir.join("settings.yaml"), settings).map_err(|err| err.to_string())
}

fn load_environments_from_root(root: &Path) -> WorkspaceEnvironmentsDto {
    let active_env = load_workspace_settings(root).active_env;
    let envs_dir = root.join(ENVIRONMENTS_DIR);
    let mut stems = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(&envs_dir) {
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() || !file_type.is_file() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(file_name) = file_name.to_str() else {
                continue;
            };
            let stem = file_name
                .strip_suffix(".yaml")
                .or_else(|| file_name.strip_suffix(".yml"));
            let Some(stem) = stem else {
                continue;
            };
            if validate_environment_name(stem).is_ok() {
                stems.insert(stem.to_owned());
            }
        }
    }
    let mut environments = Vec::new();
    for stem in stems {
        let Some(path) = find_environment_file(&envs_dir, &stem) else {
            continue;
        };
        let Ok(env_file) = load_environment_file_bounded(&path) else {
            continue;
        };
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        environments.push(EnvironmentDto {
            name: stem,
            file_name,
            variables: env_file.variables,
        });
    }
    WorkspaceEnvironmentsDto {
        active_env,
        environments,
    }
}

fn account_multipart_size(
    total: &mut usize,
    name_len: usize,
    file_name_len: usize,
    data_len: usize,
) -> Result<(), String> {
    *total = total
        .saturating_add(name_len)
        .saturating_add(file_name_len)
        .saturating_add(data_len)
        .saturating_add(MULTIPART_PART_OVERHEAD_BYTES);
    if *total > MAX_REQUEST_BODY_BYTES {
        return Err(format!(
            "multipart payload too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
            *total
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn build_multipart_body(
    args: &ExecuteHttpArgs,
    render: &dyn Fn(&str) -> Result<String, String>,
) -> Result<(Vec<u8>, Option<HttpBody>), String> {
    let mut parts: Vec<MultipartPart> = Vec::new();
    let mut total_size = 0usize;

    if let Some(part_dtos) = &args.multipart_parts {
        for dto in part_dtos {
            let name = render(&dto.name)?;
            validate_multipart_part_name(&name)?;
            let kind = dto
                .kind
                .as_deref()
                .map(str::trim)
                .filter(|kind| !kind.is_empty())
                .unwrap_or("text");
            match kind.to_ascii_lowercase().as_str() {
                "text" => {
                    let raw_value = dto.value.clone().unwrap_or_default();
                    let value = render(&raw_value)?;
                    let content_type = match &dto.content_type {
                        Some(ct) if !ct.trim().is_empty() => {
                            Some(validate_upload_content_type(ct)?)
                        }
                        _ => None,
                    };
                    let data = value.into_bytes();
                    account_multipart_size(&mut total_size, name.len(), 0, data.len())?;
                    parts.push(MultipartPart {
                        name,
                        file_name: None,
                        content_type,
                        data,
                    });
                }
                "file" => {
                    let (data, inferred_name) = if let Some(encoded) = dto
                        .data_base64
                        .as_deref()
                        .map(str::trim)
                        .filter(|encoded| !encoded.is_empty())
                    {
                        let bytes = decode_base64_payload(encoded).map_err(|err| {
                            format!("multipart file part has invalid base64 data: {err}")
                        })?;
                        if bytes.len() > MAX_REQUEST_BODY_BYTES {
                            return Err(format!(
                                "multipart file part exceeds {MAX_REQUEST_BODY_BYTES} bytes"
                            ));
                        }
                        (bytes, None)
                    } else if let Some(path_str) = dto
                        .file_path
                        .as_deref()
                        .map(str::trim)
                        .filter(|path| !path.is_empty())
                    {
                        let path = PathBuf::from(path_str);
                        let file = std::fs::File::open(&path)
                            .map_err(|err| format!("failed to open multipart file part: {err}"))?;
                        let meta = file
                            .metadata()
                            .map_err(|err| format!("failed to stat multipart file part: {err}"))?;
                        if !meta.is_file() {
                            return Err(
                                "multipart file part path must be a regular file".to_owned()
                            );
                        }
                        if meta.len() > MAX_REQUEST_BODY_BYTES as u64 {
                            return Err(format!(
                                "multipart file part too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                                meta.len()
                            ));
                        }
                        let mut bytes = Vec::new();
                        let mut bounded = file.take((MAX_REQUEST_BODY_BYTES as u64) + 1);
                        bounded
                            .read_to_end(&mut bytes)
                            .map_err(|err| format!("failed to read multipart file part: {err}"))?;
                        if bytes.len() > MAX_REQUEST_BODY_BYTES {
                            return Err(format!(
                                "multipart file part exceeds {MAX_REQUEST_BODY_BYTES} bytes"
                            ));
                        }
                        let basename = path.file_name().and_then(|n| n.to_str()).map(str::to_owned);
                        (bytes, basename)
                    } else {
                        return Err(
                            "multipart file part requires dataBase64 or filePath".to_owned()
                        );
                    };
                    let file_name = sanitize_upload_file_name(
                        dto.file_name.as_deref().or(inferred_name.as_deref()),
                    );
                    let content_type = Some(match &dto.content_type {
                        Some(ct) if !ct.trim().is_empty() => validate_upload_content_type(ct)?,
                        _ => detect_upload_mime(&file_name, None),
                    });
                    account_multipart_size(
                        &mut total_size,
                        name.len(),
                        file_name.len(),
                        data.len(),
                    )?;
                    parts.push(MultipartPart {
                        name,
                        file_name: Some(file_name),
                        content_type,
                        data,
                    });
                }
                other => {
                    return Err(format!("unsupported multipart part kind `{other}`"));
                }
            }
        }
    } else {
        for (field_name, field_value) in args.multipart_fields.as_deref().unwrap_or(&[]) {
            let name = render(field_name)?;
            validate_multipart_part_name(&name)?;
            let value = render(field_value)?;
            let data = value.into_bytes();
            account_multipart_size(&mut total_size, name.len(), 0, data.len())?;
            parts.push(MultipartPart {
                name,
                file_name: None,
                content_type: None,
                data,
            });
        }
    }

    Ok((Vec::new(), Some(HttpBody::Multipart { parts })))
}

fn build_binary_body(args: &ExecuteHttpArgs) -> Result<(Vec<u8>, Option<HttpBody>), String> {
    if let Some(encoded) = args
        .binary_data_base64
        .as_deref()
        .map(str::trim)
        .filter(|encoded| !encoded.is_empty())
    {
        let bytes = decode_base64_payload(encoded)
            .map_err(|err| format!("binary body has invalid base64 data: {err}"))?;
        if bytes.len() > MAX_REQUEST_BODY_BYTES {
            return Err(format!(
                "binary body too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                bytes.len()
            ));
        }
        let content_type = match &args.binary_content_type {
            Some(ct) if !ct.trim().is_empty() => validate_upload_content_type(ct)?,
            _ => detect_upload_mime(args.binary_file_name.as_deref().unwrap_or(""), None),
        };
        return Ok((
            bytes.clone(),
            Some(HttpBody::Binary {
                bytes,
                content_type: Some(content_type),
            }),
        ));
    }

    let path_str = args
        .binary_file_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "binary body requires binaryDataBase64 or binaryFilePath".to_owned())?;
    let path = PathBuf::from(path_str);
    let file = std::fs::File::open(&path)
        .map_err(|err| format!("failed to open binary body file `{path_str}`: {err}"))?;
    let meta = file
        .metadata()
        .map_err(|err| format!("failed to stat binary body file `{path_str}`: {err}"))?;
    if !meta.is_file() {
        return Err(format!(
            "binary body path `{path_str}` must be a regular file"
        ));
    }
    if meta.len() > MAX_REQUEST_BODY_BYTES as u64 {
        return Err(format!(
            "binary body file too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
            meta.len()
        ));
    }
    let mut bytes = Vec::new();
    let mut bounded = file.take((MAX_REQUEST_BODY_BYTES as u64) + 1);
    bounded
        .read_to_end(&mut bytes)
        .map_err(|err| format!("failed to read binary body file `{path_str}`: {err}"))?;
    if bytes.len() > MAX_REQUEST_BODY_BYTES {
        return Err(format!(
            "binary body file too large (>{MAX_REQUEST_BODY_BYTES} bytes)"
        ));
    }
    let content_type = match &args.binary_content_type {
        Some(ct) if !ct.trim().is_empty() => validate_upload_content_type(ct)?,
        _ => {
            let name = args
                .binary_file_name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .or_else(|| path.file_name().and_then(|name| name.to_str()))
                .unwrap_or("");
            detect_upload_mime(name, None)
        }
    };
    Ok((
        bytes.clone(),
        Some(HttpBody::Binary {
            bytes,
            content_type: Some(content_type),
        }),
    ))
}

fn build_request_body(
    args: &ExecuteHttpArgs,
    render: &dyn Fn(&str) -> Result<String, String>,
) -> Result<(Vec<u8>, Option<HttpBody>), String> {
    let mode = args.body_mode.as_deref().map_or("", str::trim);
    match mode {
        "multipart" => build_multipart_body(args, render),
        "form" => {
            if let Some(fields) = &args.form_fields {
                let mut serializer = url::form_urlencoded::Serializer::new(String::new());
                for (name, value) in fields {
                    let name = render(name)?;
                    let value = render(value)?;
                    serializer.append_pair(&name, &value);
                }
                let content = serializer.finish();
                if content.len() > MAX_REQUEST_BODY_BYTES {
                    return Err(format!(
                        "form payload too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                        content.len()
                    ));
                }
                let raw = content.as_bytes().to_vec();
                Ok((
                    raw,
                    Some(HttpBody::Text {
                        content,
                        content_type: Some("application/x-www-form-urlencoded".to_owned()),
                    }),
                ))
            } else if let Some(body) = &args.body {
                let content = render(body)?;
                if content.len() > MAX_REQUEST_BODY_BYTES {
                    return Err(format!(
                        "request body too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                        content.len()
                    ));
                }
                let raw = content.as_bytes().to_vec();
                Ok((
                    raw,
                    Some(HttpBody::Text {
                        content,
                        content_type: Some("application/x-www-form-urlencoded".to_owned()),
                    }),
                ))
            } else {
                Ok((Vec::new(), None))
            }
        }
        "json" | "xml" => {
            let Some(body) = &args.body else {
                return Ok((Vec::new(), None));
            };
            let content = render(body)?;
            if content.len() > MAX_REQUEST_BODY_BYTES {
                return Err(format!(
                    "request body too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                    content.len()
                ));
            }
            let content_type = if mode == "json" {
                "application/json"
            } else {
                "application/xml; charset=utf-8"
            };
            let raw = content.as_bytes().to_vec();
            Ok((
                raw,
                Some(HttpBody::Text {
                    content,
                    content_type: Some(content_type.to_owned()),
                }),
            ))
        }
        "binary" => build_binary_body(args),
        _ => {
            let raw = match &args.body {
                Some(body) => {
                    let rendered = render(body)?;
                    if rendered.len() > MAX_REQUEST_BODY_BYTES {
                        return Err(format!(
                            "request body too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                            rendered.len()
                        ));
                    }
                    rendered.into_bytes()
                }
                None => Vec::new(),
            };
            Ok((raw, None))
        }
    }
}

#[allow(clippy::too_many_lines)]
fn apply_auth_config(
    state: &AppCoreState,
    auth: &AuthConfigDto,
    method: &str,
    url: &mut String,
    headers: &mut Vec<(String, String)>,
    body_bytes: &[u8],
) -> Result<(), String> {
    match auth.auth_type.as_str() {
        "bearer" => {
            if let Some(tok) = auth.token.as_deref().filter(|s| !s.is_empty()) {
                let secret = Zeroizing::new(tok.to_owned());
                let header_val = bearer_header_value(&secret);
                set_or_replace_header(headers, "Authorization", header_val.as_str());
            }
            Ok(())
        }
        "oauth2_pkce" => {
            if let Some(tok) = auth.token.as_deref().filter(|s| !s.is_empty()) {
                let secret = Zeroizing::new(tok.to_owned());
                let header_val = bearer_header_value(&secret);
                set_or_replace_header(headers, "Authorization", header_val.as_str());
                Ok(())
            } else {
                Err(
                    "oauth2_pkce requires an access token for desktop send (interactive PKCE flow is not wired yet)"
                        .to_owned(),
                )
            }
        }
        "basic" => {
            let user = auth.username.as_deref().unwrap_or("");
            let pass = Zeroizing::new(auth.password.clone().unwrap_or_default());
            if !user.is_empty() || !pass.is_empty() {
                let header_val = basic_header_value(user, &pass);
                set_or_replace_header(headers, "Authorization", header_val.as_str());
            }
            Ok(())
        }
        "api_key" => {
            let name = auth.api_key_name.as_deref().unwrap_or("").trim();
            let val = auth.api_key_value.as_deref().unwrap_or("");
            if name.is_empty() || val.is_empty() {
                return Ok(());
            }
            let location = match auth
                .api_key_in
                .as_deref()
                .map(str::trim)
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("query") => ApiKeyLocation::Query,
                Some("cookie") => ApiKeyLocation::Cookie,
                _ => ApiKeyLocation::Header,
            };
            let cfg = ApiKeyConfig {
                name: name.to_owned(),
                value: Zeroizing::new(val.to_owned()),
                location,
            };
            match build_api_key_injection(&cfg).map_err(|err| err.to_string())? {
                ApiKeyInjection::Header { name, value } => {
                    set_or_replace_header(headers, &name, value.as_str());
                }
                ApiKeyInjection::QueryParam { .. } => {
                    let parsed = Url::parse(url).map_err(|err| err.to_string())?;
                    let updated =
                        apply_api_key_to_url(&parsed, &cfg).map_err(|err| err.to_string())?;
                    updated.as_str().clone_into(url);
                }
                ApiKeyInjection::Cookie { cookie_pair } => {
                    set_or_replace_header(headers, "Cookie", cookie_pair.as_str());
                }
            }
            Ok(())
        }
        "aws_sigv4" => {
            let access_key = auth.aws_access_key_id.as_deref().unwrap_or("").trim();
            if access_key.is_empty() {
                return Ok(());
            }
            let secret_ref = auth.aws_secret_key_ref.as_deref().unwrap_or("").trim();
            let secret_val = state
                .lookup_secret_opt(secret_ref)
                .unwrap_or_else(|| Zeroizing::new(secret_ref.to_owned()));
            let creds = AwsSigV4Credentials {
                access_key_id: access_key.to_owned(),
                secret_access_key: secret_val,
                session_token: None,
                region: auth
                    .aws_region
                    .clone()
                    .unwrap_or_else(|| "us-east-1".to_owned()),
                service: auth
                    .aws_service
                    .clone()
                    .unwrap_or_else(|| "execute-api".to_owned()),
            };
            let parsed = Url::parse(url).map_err(|err| err.to_string())?;
            let signed = sign_aws_sigv4(
                &creds,
                method,
                &parsed,
                headers,
                body_bytes,
                OffsetDateTime::now_utc(),
            )
            .map_err(|err| err.to_string())?;
            set_or_replace_header(headers, "Authorization", signed.authorization.as_str());
            set_or_replace_header(headers, "X-Amz-Date", &signed.x_amz_date);
            set_or_replace_header(
                headers,
                "X-Amz-Content-Sha256",
                &signed.x_amz_content_sha256,
            );
            if let Some(tok) = signed.x_amz_security_token {
                set_or_replace_header(headers, "X-Amz-Security-Token", tok.as_str());
            }
            Ok(())
        }
        "digest" => Err("digest auth is not yet supported for desktop sends".to_owned()),
        "gcp_jwt" => Err("gcp_jwt auth is not yet supported for desktop sends".to_owned()),
        "none" | "" => Ok(()),
        other => Err(format!("unsupported auth type: {other}")),
    }
}

fn set_or_replace_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some(existing) = headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
    {
        value.clone_into(&mut existing.1);
    } else {
        headers.push((name.to_owned(), value.to_owned()));
    }
}

fn build_tls_configs(url: &str, tls: Option<&TlsConfigDto>) -> Result<Vec<HostTlsConfig>, String> {
    let Some(tls) = tls else {
        return Ok(Vec::new());
    };
    let ca = non_empty_opt(&tls.ca_cert_path);
    let cert = non_empty_opt(&tls.client_cert_path);
    let key = non_empty_opt(&tls.client_key_path);
    let skip_host = tls
        .danger_skip_verify_for_host
        .as_deref()
        .and_then(non_empty_opt);

    let has_cert_material = ca.is_some() || cert.is_some() || key.is_some();
    if !has_cert_material && skip_host.is_none() {
        return Ok(Vec::new());
    }

    let mut configs = Vec::new();
    if has_cert_material {
        let parsed = Url::parse(url).map_err(|err| err.to_string())?;
        let req_host = parsed
            .host_str()
            .ok_or_else(|| "request URL is missing host for TLS config".to_owned())?;
        let skip_matches_req = skip_host
            .as_deref()
            .is_some_and(|sh| sh.eq_ignore_ascii_case(req_host));
        configs.push(HostTlsConfig {
            host_pattern: req_host.to_owned(),
            client_cert_pem_path: cert,
            client_key_pem_path: key,
            custom_ca_pem_path: ca,
            danger_skip_verify_for_host: skip_matches_req,
        });
        if let Some(sh) = skip_host
            && !skip_matches_req
        {
            configs.push(HostTlsConfig {
                host_pattern: sh,
                client_cert_pem_path: None,
                client_key_pem_path: None,
                custom_ca_pem_path: None,
                danger_skip_verify_for_host: true,
            });
        }
    } else if let Some(sh) = skip_host {
        configs.push(HostTlsConfig {
            host_pattern: sh,
            client_cert_pem_path: None,
            client_key_pem_path: None,
            custom_ca_pem_path: None,
            danger_skip_verify_for_host: true,
        });
    }

    Ok(configs)
}

fn build_proxy_config(proxy: Option<&ProxyConfigDto>) -> Result<Option<ProxyConfig>, String> {
    let Some(proxy) = proxy else {
        return Ok(None);
    };
    if !proxy.enabled || proxy.url.trim().is_empty() {
        return Ok(None);
    }
    let no_proxy: Vec<String> = proxy
        .no_proxy
        .split([',', ';', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let cfg = ProxyConfig {
        url: proxy.url.trim().to_owned(),
        username: None,
        password: None,
        no_proxy,
    };
    cfg.validate().map_err(|err| err.to_string())?;
    Ok(Some(cfg))
}

fn non_empty_opt(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn resolve_ai_provider_api_key(
    state: &AppCoreState,
    provider: ProviderKind,
) -> Option<SecretString> {
    let candidates: &[&str] = match provider {
        ProviderKind::OpenRouter => &["OPENROUTER_API_KEY", "AI_API_KEY"],
        ProviderKind::Anthropic => &["ANTHROPIC_API_KEY", "AI_API_KEY"],
        ProviderKind::Gemini => &["GEMINI_API_KEY", "GOOGLE_API_KEY", "AI_API_KEY"],
        ProviderKind::Ollama => &["OLLAMA_API_KEY"],
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => &["OPENAI_API_KEY", "AI_API_KEY"],
    };
    for key in candidates {
        if let Some(secret) = state.lookup_secret_opt(key) {
            return Some(secret);
        }
    }
    None
}

fn mask_secret_preview(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() >= 8 {
        let suffix: String = chars[chars.len() - 4..].iter().collect();
        format!("••••{suffix}")
    } else {
        "••••••••".to_owned()
    }
}

fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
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

fn request_spec_to_dto(spec: RequestSpec) -> CollectionRequestItemDto {
    let (method, url, headers, body) = match spec.http {
        Some(http) => {
            let hdrs: Vec<(String, String)> = http
                .headers
                .into_iter()
                .filter(|h| h.enabled)
                .map(|h| (h.name, h.value))
                .collect();
            (
                http.method,
                http.url,
                if hdrs.is_empty() { None } else { Some(hdrs) },
                http.body,
            )
        }
        None => ("GET".to_owned(), String::new(), None, None),
    };
    CollectionRequestItemDto {
        id: spec.id,
        kind: "request".to_owned(),
        name: spec.name,
        protocol: protocol_kind_str(spec.protocol).to_owned(),
        method,
        url,
        tags: spec.tags,
        headers,
        body,
    }
}

fn build_collection_tree(loaded: Vec<LoadedWorkspaceRequest>) -> Vec<CollectionNodeDto> {
    let mut root_nodes: Vec<CollectionNodeDto> = Vec::new();
    for item in loaded {
        let req_node = CollectionNodeDto::Request(request_spec_to_dto(item.request));
        insert_into_folder_chain(&mut root_nodes, &item.folder_chain, req_node);
    }
    root_nodes
}

fn insert_into_folder_chain(
    nodes: &mut Vec<CollectionNodeDto>,
    folder_chain: &[String],
    leaf: CollectionNodeDto,
) {
    let Some((first, rest)) = folder_chain.split_first() else {
        nodes.push(leaf);
        return;
    };
    for node in nodes.iter_mut() {
        if let CollectionNodeDto::Folder { name, children, .. } = node
            && name == first
        {
            insert_into_folder_chain(children, rest, leaf);
            return;
        }
    }
    let mut children = Vec::new();
    insert_into_folder_chain(&mut children, rest, leaf);
    nodes.push(CollectionNodeDto::Folder {
        id: format!("folder_{}", first.replace(' ', "_")),
        kind: "folder".to_owned(),
        name: first.clone(),
        children,
    });
}

fn ws_record_to_dto(record: &WsFrameRecord) -> WsMessageItemDto {
    let direction = match record.direction {
        WsDirection::Sent => "out",
        WsDirection::Received => "in",
    };
    let (format, payload) = match record.kind {
        WsFrameKind::Binary => (
            "binary",
            String::from_utf8_lossy(&record.bytes).into_owned(),
        ),
        WsFrameKind::Close => (
            "text",
            format!(
                "CLOSE {} {}",
                record.close_code.unwrap_or(1000),
                record.close_reason.as_deref().unwrap_or("")
            ),
        ),
        _ => (
            "text",
            record
                .text
                .clone()
                .unwrap_or_else(|| String::from_utf8_lossy(&record.bytes).into_owned()),
        ),
    };
    WsMessageItemDto {
        id: format!("ws_{}", Ulid::new()),
        direction: direction.to_owned(),
        timestamp: now_rfc3339(),
        payload,
        format: format.to_owned(),
    }
}

fn format_stdio_preview(command: &str, args: &[String]) -> String {
    if args.is_empty() {
        command.to_owned()
    } else {
        format!("{command} {}", args.join(" "))
    }
}

fn grpc_status_name(code: i32) -> &'static str {
    match code {
        0 => "OK",
        1 => "CANCELLED",
        3 => "INVALID_ARGUMENT",
        4 => "DEADLINE_EXCEEDED",
        5 => "NOT_FOUND",
        6 => "ALREADY_EXISTS",
        7 => "PERMISSION_DENIED",
        8 => "RESOURCE_EXHAUSTED",
        9 => "FAILED_PRECONDITION",
        10 => "ABORTED",
        11 => "OUT_OF_RANGE",
        12 => "UNIMPLEMENTED",
        13 => "INTERNAL",
        14 => "UNAVAILABLE",
        15 => "DATA_LOSS",
        16 => "UNAUTHENTICATED",
        _ => "UNKNOWN",
    }
}

pub fn parse_git_porcelain_v1(output: &str) -> GitWorkspaceStatusDto {
    let mut branch = "HEAD".to_owned();
    let mut ahead = 0usize;
    let mut behind = 0usize;
    let mut files = Vec::new();

    for line in output.lines() {
        if let Some(header) = line.strip_prefix("## ") {
            let main_part = header.split("...").next().unwrap_or(header).trim();
            if !main_part.is_empty() {
                main_part.clone_into(&mut branch);
            }
            if let Some(bracket_start) = header.find('[')
                && let Some(bracket_end) = header[bracket_start..].find(']')
            {
                let meta = &header[bracket_start + 1..bracket_start + bracket_end];
                for part in meta.split(',') {
                    let trimmed = part.trim();
                    if let Some(n) = trimmed.strip_prefix("ahead ") {
                        ahead = n.trim().parse().unwrap_or(0);
                    } else if let Some(n) = trimmed.strip_prefix("behind ") {
                        behind = n.trim().parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }
        if line.len() < 4 {
            continue;
        }
        let code = &line[..2];
        let path = line[3..].trim().to_owned();
        let status = if code == "??" {
            "??"
        } else if code.contains('D') {
            "D"
        } else if code.contains('A') {
            "A"
        } else {
            "M"
        };
        files.push(GitFileStatusDto {
            path,
            status: status.to_owned(),
            diff_preview: String::new(),
        });
    }

    let clean = files.is_empty();
    GitWorkspaceStatusDto {
        branch,
        ahead,
        behind,
        clean,
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use radome_protocols::TimingBreakdown;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    fn test_result(marker: u64) -> HttpExecutionResult {
        HttpExecutionResult {
            status: 200,
            final_url: "http://example.invalid/".to_owned(),
            headers: vec![("content-type".to_owned(), "image/png".to_owned())],
            total_bytes: marker,
            total_lines: 1,
            sha256_hex: String::new(),
            timing: TimingBreakdown {
                ttfb_ms: 0.0,
                download_ms: 0.0,
                total_ms: 0.0,
                redirects_followed: 0,
            },
            payload: PayloadStorage::Inline {
                bytes: marker.to_string().into_bytes(),
            },
        }
    }

    fn execute_args(headers: Vec<(String, String)>, body: Option<String>) -> ExecuteHttpArgs {
        ExecuteHttpArgs {
            method: "POST".to_owned(),
            url: "http://example.invalid/".to_owned(),
            headers,
            body,
            auth: None,
            tls: None,
            proxy: None,
            body_mode: None,
            multipart_fields: None,
            binary_file_path: None,
            form_fields: None,
            multipart_parts: None,
            binary_data_base64: None,
            binary_file_name: None,
            binary_content_type: None,
            environment: None,
        }
    }

    fn no_render(input: &str) -> Result<String, String> {
        if input.contains("{{") {
            return Err("unexpected template expression in test input".to_owned());
        }
        Ok(input.to_owned())
    }

    fn test_state() -> Result<(AppCoreState, PathBuf), String> {
        let spill = std::env::temp_dir().join(format!("radome-appcore-spill-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|err| err.to_string())?;
        Ok((AppCoreState::new(engine), spill))
    }

    fn temp_dir(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("radome-appcore-{prefix}-{}", Ulid::new()))
    }

    fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        std::fs::write(path, bytes).map_err(|err| err.to_string())
    }

    fn auth_config(auth_type: &str) -> AuthConfigDto {
        AuthConfigDto {
            auth_type: auth_type.to_owned(),
            token: None,
            username: None,
            password: None,
            realm: None,
            api_key_name: None,
            api_key_value: None,
            api_key_in: None,
            aws_access_key_id: None,
            aws_secret_key_ref: None,
            aws_region: None,
            aws_service: None,
        }
    }

    fn multipart_part(name: &str) -> MultipartPartDto {
        MultipartPartDto {
            name: name.to_owned(),
            kind: None,
            value: None,
            file_name: None,
            content_type: None,
            data_base64: None,
            file_path: None,
        }
    }

    fn http_request_bytes_complete(data: &[u8]) -> bool {
        let Some(pos) = data.windows(4).position(|window| window == b"\r\n\r\n") else {
            return false;
        };
        let head = String::from_utf8_lossy(&data[..pos]);
        let content_length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name.trim().eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        data.len() >= pos + 4 + content_length
    }

    /// Minimal HTTP/1.1 capture server accepting `count` sequential requests.
    async fn spawn_capture_server(
        count: usize,
    ) -> Result<(String, tokio::sync::mpsc::Receiver<String>), String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|err| err.to_string())?;
        let addr = listener.local_addr().map_err(|err| err.to_string())?;
        let (tx, rx) = tokio::sync::mpsc::channel(count + 1);
        tokio::spawn(async move {
            let mut captured_count = 0usize;
            while captured_count < count {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 16 * 1024];
                let mut data = Vec::new();
                loop {
                    match tokio::time::timeout(
                        std::time::Duration::from_millis(1_000),
                        socket.read(&mut buf),
                    )
                    .await
                    {
                        Ok(Ok(0) | Err(_)) | Err(_) => break,
                        Ok(Ok(n)) => {
                            data.extend_from_slice(&buf[..n]);
                            if http_request_bytes_complete(&data) {
                                break;
                            }
                        }
                    }
                }
                // `HttpEngine::execute_detailed` probes the host with a bare TCP connect
                // for timing before the real request; ignore such empty connections.
                if data.is_empty() {
                    continue;
                }
                let response = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
                let captured = String::from_utf8_lossy(&data).into_owned();
                if tx.send(captured).await.is_err() {
                    break;
                }
                captured_count += 1;
            }
        });
        Ok((format!("http://{addr}"), rx))
    }

    fn open_test_workspace(
        state: &AppCoreState,
        dir: &Path,
        ai_policy: &str,
    ) -> Result<(), String> {
        let meta_dir = dir.join(WORKSPACE_META_DIR);
        std::fs::create_dir_all(&meta_dir).map_err(|err| err.to_string())?;
        std::fs::write(
            meta_dir.join("workspace.yaml"),
            format!(
                "schema_version: 1\nid: ws_test\nname: test workspace\nai_policy: {ai_policy}\n"
            ),
        )
        .map_err(|err| err.to_string())?;
        state.open_workspace(dir.to_string_lossy().into_owned())?;
        Ok(())
    }

    #[test]
    fn store_evicts_oldest_and_returns_evicted() {
        let mut store = ExecutionStore::new();
        assert_eq!(MAX_RETAINED_EXECUTIONS, 16);

        for marker in 0..MAX_RETAINED_EXECUTIONS as u64 {
            let evicted = store.insert(format!("exec_{marker}"), test_result(marker));
            assert!(evicted.is_none());
        }
        assert_eq!(store.entries.len(), MAX_RETAINED_EXECUTIONS);
        assert_eq!(store.order.len(), MAX_RETAINED_EXECUTIONS);

        let evicted = store.insert("exec_16".to_owned(), test_result(16));
        assert_eq!(evicted.map(|result| result.total_bytes), Some(0));
        assert!(store.get("exec_0").is_none());
        assert!(store.get("exec_16").is_some());
    }

    #[test]
    fn evicted_spilled_file_is_removed() {
        let path = std::env::temp_dir().join(format!("radome-tauri-test-{}.bin", Ulid::new()));
        assert!(std::fs::write(&path, b"spilled payload").is_ok());

        let mut spilled = test_result(0);
        spilled.payload = PayloadStorage::SpilledFile {
            path: path.clone(),
            line_offsets: Vec::new(),
        };
        remove_evicted_spill_file(Some(spilled));
        assert!(!path.exists());

        remove_evicted_spill_file(Some(test_result(1)));
        remove_evicted_spill_file(None);
    }

    #[test]
    fn cleanup_removes_only_stale_payload_spill_files() {
        let dir = std::env::temp_dir().join(format!("radome-tauri-cleanup-{}", Ulid::new()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let stale = dir.join("payload_01JSTALEBIN.bin");
        let keep_txt = dir.join("keep.txt");
        let keep_other_bin = dir.join("other.bin");
        let keep_dir = dir.join("payload_dir.bin");
        assert!(std::fs::write(&stale, b"stale").is_ok());
        assert!(std::fs::write(&keep_txt, b"keep").is_ok());
        assert!(std::fs::write(&keep_other_bin, b"keep").is_ok());
        assert!(std::fs::create_dir_all(&keep_dir).is_ok());

        cleanup_stale_spill_files(&dir);

        assert!(!stale.exists());
        assert!(keep_txt.exists());
        assert!(keep_other_bin.exists());
        assert!(keep_dir.is_dir());

        cleanup_stale_spill_files(&dir.join("missing"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn payload_uri_parses_clamps_and_supports_raw_flag() {
        assert_eq!(MAX_LINES_PER_READ, 2_000);

        assert_eq!(
            parse_payload_uri("radome-payload://localhost/exec_01?start=200&count=999999"),
            Ok(PayloadRangeRequest {
                execution_id: "exec_01".to_owned(),
                start_line: 200,
                count: MAX_LINES_PER_READ,
                raw: false,
            })
        );
        assert_eq!(
            parse_payload_uri("http://radome-payload.localhost/exec_01?raw=1"),
            Ok(PayloadRangeRequest {
                execution_id: "exec_01".to_owned(),
                start_line: 0,
                count: 100,
                raw: true,
            })
        );
        assert_eq!(
            parse_payload_uri("radome-payload://localhost/exec_01?raw=true"),
            Ok(PayloadRangeRequest {
                execution_id: "exec_01".to_owned(),
                start_line: 0,
                count: 100,
                raw: true,
            })
        );
        assert!(matches!(
            parse_payload_uri("radome-payload://localhost/exec_01?raw=maybe"),
            Err(PayloadUriError::BadRequest(_))
        ));
    }

    #[test]
    fn safe_raw_content_type_blocks_active_documents() {
        assert_eq!(
            safe_raw_content_type(&[("Content-Type".to_owned(), "image/png".to_owned())]),
            "image/png"
        );
        assert_eq!(
            safe_raw_content_type(&[(
                "Content-Type".to_owned(),
                "text/html; charset=utf-8".to_owned()
            )]),
            "application/octet-stream"
        );
        assert_eq!(
            safe_raw_content_type(&[("Content-Type".to_owned(), "image/svg+xml".to_owned())]),
            "application/octet-stream"
        );
    }

    #[test]
    fn preview_ai_scrub_uses_loaded_vault_secrets() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("radome-tauri-scrub-{}", Ulid::new()));
        let ws_dir = std::env::temp_dir().join(format!("radome-tauri-scrub-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(dir.clone()).map_err(|err| err.to_string())?;
        let state = AppCoreState::new(engine);
        open_test_workspace(&state, &ws_dir, "local_only")?;

        state.set_vault_secret(
            "CUSTOM_INTERNAL_KEY",
            "my-ultra-secret-value-987654".to_owned(),
        )?;

        let preview = state.preview_ai_scrub(
            WorkspaceAiPolicy::LocalOnly,
            "http://127.0.0.1:11434/api/chat",
            "llama3.2".to_owned(),
            "Debug token: my-ultra-secret-value-987654",
        )?;

        assert!(
            !preview
                .scrubbed_prompt
                .contains("my-ultra-secret-value-987654")
        );
        assert!(preview.redaction_count >= 1);
        let _ = std::fs::remove_dir_all(&ws_dir);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn effective_ai_policy_never_loosens_stored_policy() {
        use WorkspaceAiPolicy::{CloudAllowed, Disabled, LocalOnly};

        assert_eq!(effective_ai_policy(Disabled, CloudAllowed), Disabled);
        assert_eq!(effective_ai_policy(Disabled, LocalOnly), Disabled);
        assert_eq!(effective_ai_policy(Disabled, Disabled), Disabled);
        assert_eq!(effective_ai_policy(LocalOnly, CloudAllowed), LocalOnly);
        assert_eq!(effective_ai_policy(LocalOnly, LocalOnly), LocalOnly);
        assert_eq!(effective_ai_policy(LocalOnly, Disabled), Disabled);
        assert_eq!(effective_ai_policy(CloudAllowed, LocalOnly), LocalOnly);
        assert_eq!(effective_ai_policy(CloudAllowed, Disabled), Disabled);
        assert_eq!(
            effective_ai_policy(CloudAllowed, CloudAllowed),
            CloudAllowed
        );
    }

    #[test]
    fn preview_ai_scrub_stored_policy_is_enforced_in_rust_state() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("radome-tauri-policy-{}", Ulid::new()));
        let ws_dir = std::env::temp_dir().join(format!("radome-tauri-policy-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(dir.clone()).map_err(|err| err.to_string())?;
        let state = AppCoreState::new(engine);

        // Default stored policy before a workspace is opened is Disabled: a client asking
        // for CloudAllowed must still be rejected.
        let default_err = state
            .preview_ai_scrub(
                WorkspaceAiPolicy::CloudAllowed,
                "http://127.0.0.1:11434/api/chat",
                "llama3.2".to_owned(),
                "hello",
            )
            .err()
            .unwrap_or_default();
        assert!(
            default_err.contains("disabled by workspace policy"),
            "unexpected error: {default_err}"
        );

        // A workspace declaring `ai_policy: disabled` rejects even a CloudAllowed request.
        open_test_workspace(&state, &ws_dir, "disabled")?;
        let disabled_err = state
            .preview_ai_scrub(
                WorkspaceAiPolicy::CloudAllowed,
                "http://127.0.0.1:11434/api/chat",
                "llama3.2".to_owned(),
                "hello",
            )
            .err()
            .unwrap_or_default();
        assert!(
            disabled_err.contains("disabled by workspace policy"),
            "unexpected error: {disabled_err}"
        );

        // `local_only` cannot be loosened to `cloud_allowed` by the client.
        open_test_workspace(&state, &ws_dir, "local_only")?;
        let local_only_err = state
            .preview_ai_scrub(
                WorkspaceAiPolicy::CloudAllowed,
                "https://api.openai.com/v1/chat/completions",
                "gpt-4o".to_owned(),
                "hello",
            )
            .err()
            .unwrap_or_default();
        assert!(
            local_only_err.contains("local_only"),
            "unexpected error: {local_only_err}"
        );

        // `cloud_allowed` still lets a client request the stricter `local_only` policy.
        open_test_workspace(&state, &ws_dir, "cloud_allowed")?;
        let strict_err = state
            .preview_ai_scrub(
                WorkspaceAiPolicy::LocalOnly,
                "https://api.openai.com/v1/chat/completions",
                "gpt-4o".to_owned(),
                "hello",
            )
            .err()
            .unwrap_or_default();
        assert!(
            strict_err.contains("local_only"),
            "unexpected error: {strict_err}"
        );
        let local_preview = state.preview_ai_scrub(
            WorkspaceAiPolicy::LocalOnly,
            "http://127.0.0.1:11434/api/chat",
            "llama3.2".to_owned(),
            "hello",
        )?;
        assert_eq!(local_preview.model, "llama3.2");

        let _ = std::fs::remove_dir_all(&ws_dir);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn grpc_proto_heuristic_distinguishes_inline_source_from_paths() {
        assert!(!proto_path_is_inline_source("/home/user/syntax/foo.proto"));
        assert!(!proto_path_is_inline_source(
            "/home/user/service /foo.proto"
        ));
        assert!(!proto_path_is_inline_source("protos/echo.proto"));
        assert!(!proto_path_is_inline_source("   "));
        assert!(proto_path_is_inline_source(
            "syntax = \"proto3\";\npackage echo;\nservice Echo { rpc Ping(Req) returns (Resp); }\nmessage Req {}\nmessage Resp {}\n"
        ));
        assert!(proto_path_is_inline_source(
            "syntax = \"proto3\"; message Echo {}"
        ));
        assert!(proto_path_is_inline_source(
            "service Echo { rpc Ping(Req) returns (Resp); }"
        ));
    }

    #[test]
    fn mcp_trust_store_requires_explicit_sha256_approval() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("radome-tauri-mcp-{}", Ulid::new()));
        let engine = HttpEngine::new(dir.clone()).map_err(|err| err.to_string())?;
        let state = AppCoreState::new(engine);

        let cfg = McpServerConfigDto {
            transport: "stdio".to_owned(),
            endpoint: String::new(),
            command: "npx".to_owned(),
            args: vec![
                "-y".to_owned(),
                "@modelcontextprotocol/server-memory".to_owned(),
            ],
        };
        let initial = state.mcp_check_trust(cfg)?;
        assert!(!initial.trusted);
        assert!(initial.requires_approval);
        let hash = initial
            .command_sha256
            .ok_or_else(|| "expected command sha256".to_owned())?;

        let approved = state.mcp_approve_command(&hash)?;
        assert!(approved.trusted);
        assert!(!approved.requires_approval);

        let recheck = state.mcp_check_trust(McpServerConfigDto {
            transport: "stdio".to_owned(),
            endpoint: String::new(),
            command: "npx".to_owned(),
            args: vec![
                "-y".to_owned(),
                "@modelcontextprotocol/server-memory".to_owned(),
            ],
        })?;
        assert!(recheck.trusted);
        assert_eq!(recheck.command_sha256.as_deref(), Some(hash.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn git_porcelain_parser_extracts_branch_counts_and_files() {
        let sample = "## feat/radome-full...origin/feat/radome-full [ahead 2, behind 1]\n M apps/desktop/src/App.tsx\nA  crates/new.rs\n?? scratch.txt\n";
        let status = parse_git_porcelain_v1(sample);
        assert_eq!(status.branch, "feat/radome-full");
        assert_eq!(status.ahead, 2);
        assert_eq!(status.behind, 1);
        assert!(!status.clean);
        assert_eq!(status.files.len(), 3);
        assert_eq!(status.files[0].status, "M");
        assert_eq!(status.files[1].status, "A");
        assert_eq!(status.files[2].status, "??");
    }

    #[test]
    fn execute_args_validation_enforces_caps() {
        assert_eq!(
            validate_execute_args(&execute_args(Vec::new(), None)),
            Ok(())
        );
        assert_eq!(
            validate_execute_args(&execute_args(
                vec![("x-test".to_owned(), "value".to_owned()); MAX_REQUEST_HEADERS + 1],
                None
            )),
            Err(format!(
                "too many request headers ({} > {MAX_REQUEST_HEADERS})",
                MAX_REQUEST_HEADERS + 1
            ))
        );
        assert_eq!(
            validate_execute_args(&execute_args(
                Vec::new(),
                Some("x".repeat(MAX_REQUEST_BODY_BYTES + 1))
            )),
            Err(format!(
                "request body too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
                MAX_REQUEST_BODY_BYTES + 1
            ))
        );
    }

    #[test]
    fn auth_config_dto_debug_redacts_all_secret_fields() {
        let dto = AuthConfigDto {
            auth_type: "bearer".to_owned(),
            token: Some("super-secret-bearer-token".to_owned()),
            username: Some("alice".to_owned()),
            password: Some("super-secret-password".to_owned()),
            realm: None,
            api_key_name: Some("X-Api-Key".to_owned()),
            api_key_value: Some("super-secret-api-key".to_owned()),
            api_key_in: Some("header".to_owned()),
            aws_access_key_id: Some("AKIAEXAMPLE".to_owned()),
            aws_secret_key_ref: Some("super-secret-aws-key-material".to_owned()),
            aws_region: None,
            aws_service: None,
        };
        let dbg = format!("{dto:?}");
        assert!(!dbg.contains("super-secret-bearer-token"));
        assert!(!dbg.contains("super-secret-password"));
        assert!(!dbg.contains("super-secret-api-key"));
        assert!(!dbg.contains("super-secret-aws-key-material"));
        assert!(dbg.contains("[REDACTED]"));
        assert!(dbg.contains("alice"));
    }

    #[test]
    fn build_tls_configs_separates_ca_host_and_distinct_skip_host() -> Result<(), String> {
        let tls = TlsConfigDto {
            ca_cert_path: "/tmp/ca.pem".to_owned(),
            client_cert_path: String::new(),
            client_key_path: String::new(),
            danger_skip_verify_for_host: Some("dev.local".to_owned()),
        };
        let cfgs = build_tls_configs("https://api.example.com/v1", Some(&tls))?;
        assert_eq!(cfgs.len(), 2);
        assert_eq!(cfgs[0].host_pattern, "api.example.com");
        assert_eq!(cfgs[0].custom_ca_pem_path.as_deref(), Some("/tmp/ca.pem"));
        assert!(!cfgs[0].danger_skip_verify_for_host);
        assert_eq!(cfgs[1].host_pattern, "dev.local");
        assert!(cfgs[1].custom_ca_pem_path.is_none());
        assert!(cfgs[1].danger_skip_verify_for_host);

        let same_host = build_tls_configs("https://dev.local/v1", Some(&tls))?;
        assert_eq!(same_host.len(), 1);
        assert_eq!(same_host[0].host_pattern, "dev.local");
        assert_eq!(
            same_host[0].custom_ca_pem_path.as_deref(),
            Some("/tmp/ca.pem")
        );
        assert!(same_host[0].danger_skip_verify_for_host);
        Ok(())
    }

    #[test]
    fn binary_body_rejects_non_regular_files() {
        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("binary".to_owned());
        args.binary_file_path = Some(std::env::temp_dir().to_string_lossy().into_owned());
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(err.contains("regular file"), "unexpected error: {err}");
    }

    #[tokio::test]
    async fn start_mock_server_restarts_cleanly_on_same_port() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("radome-tauri-mock-{}", Ulid::new()));
        let engine = HttpEngine::new(dir.clone()).map_err(|err| err.to_string())?;
        let state = AppCoreState::new(engine);

        let route_v1 = vec![MockRouteConfigDto {
            id: "r1".to_owned(),
            method: "GET".to_owned(),
            path: "/ping".to_owned(),
            status: 200,
            latency_ms: 0,
            error_rate: 0.0,
            body: "v1".to_owned(),
            enabled: true,
        }];
        let first = state.start_mock_server(0, route_v1).await?;
        let bound_port: u16 = first
            .listen_addr
            .rsplit(':')
            .next()
            .ok_or_else(|| "missing port".to_owned())?
            .parse()
            .map_err(|_| "invalid port".to_owned())?;

        let route_v2 = vec![MockRouteConfigDto {
            id: "r2".to_owned(),
            method: "GET".to_owned(),
            path: "/ping".to_owned(),
            status: 200,
            latency_ms: 0,
            error_rate: 0.0,
            body: "v2".to_owned(),
            enabled: true,
        }];
        let second = state.start_mock_server(bound_port, route_v2).await?;
        assert!(second.running);
        assert_eq!(second.listen_addr, first.listen_addr);

        let stopped = state.stop_mock_server().await?;
        assert!(!stopped.running);
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[tokio::test]
    async fn execute_graphql_rejects_excessive_headers_and_quickjs_rejects_bad_context()
    -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("radome-tauri-gql-{}", Ulid::new()));
        let engine = HttpEngine::new(dir.clone()).map_err(|err| err.to_string())?;
        let state = AppCoreState::new(engine);

        let gql_err = state
            .execute_graphql_request(GraphQlRequestArgsDto {
                endpoint: "http://127.0.0.1:1/graphql".to_owned(),
                query: "{ ping }".to_owned(),
                variables_json: String::new(),
                operation_name: None,
                headers: vec![("x-h".to_owned(), "v".to_owned()); MAX_REQUEST_HEADERS + 1],
            })
            .await
            .err()
            .unwrap_or_default();
        assert!(gql_err.contains("too many request headers"));

        let script_err = run_quickjs_script_standalone(ScriptRunArgsDto {
            phase: "post".to_owned(),
            code: "1 + 1".to_owned(),
            context_json: "{not valid json".to_owned(),
        })
        .await
        .err()
        .unwrap_or_default();
        assert!(script_err.contains("invalid script context JSON"));

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn form_body_encodes_fields_and_sets_content_type() -> Result<(), String> {
        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("form".to_owned());
        args.form_fields = Some(vec![
            ("a".to_owned(), "b c".to_owned()),
            ("sym".to_owned(), "1&2=3".to_owned()),
            ("ja".to_owned(), "値".to_owned()),
            ("tpl".to_owned(), "{{ env.V }}".to_owned()),
        ]);
        let render = |input: &str| -> Result<String, String> {
            Ok(input
                .replace("{{ env.V }}", "x y")
                .replace("{{ env.K }}", "key"))
        };
        let (raw, typed) = build_request_body(&args, &render)?;
        let expected = "a=b+c&sym=1%262%3D3&ja=%E5%80%A4&tpl=x+y";
        assert_eq!(raw.as_slice(), expected.as_bytes());
        assert_eq!(
            typed,
            Some(HttpBody::Text {
                content: expected.to_owned(),
                content_type: Some("application/x-www-form-urlencoded".to_owned()),
            })
        );

        // Field names are template-resolved as well.
        args.form_fields = Some(vec![("{{ env.K }}".to_owned(), "v".to_owned())]);
        let (raw, _) = build_request_body(&args, &render)?;
        assert_eq!(raw.as_slice(), b"key=v");

        // Legacy form body (no form_fields) keeps rendered text with the form content type.
        args.form_fields = None;
        args.body = Some("a=1&b={{ env.V }}".to_owned());
        let (raw, typed) = build_request_body(&args, &render)?;
        assert_eq!(raw.as_slice(), b"a=1&b=x y");
        assert_eq!(
            typed,
            Some(HttpBody::Text {
                content: "a=1&b=x y".to_owned(),
                content_type: Some("application/x-www-form-urlencoded".to_owned()),
            })
        );

        // No fields and no body -> no body at all.
        args.body = None;
        assert_eq!(build_request_body(&args, &render)?, (Vec::new(), None));
        Ok(())
    }

    #[test]
    fn multipart_parts_build_text_and_file_parts_safely() -> Result<(), String> {
        let dir = temp_dir("mp");
        let file_path = dir.join("upload.JSON");
        write_file(&file_path, br#"{"ok":true}"#)?;
        let png_bytes = b"\x89PNG\r\n\x1a\nfake-png";
        let b64 = radome_crypto::base64_encode(png_bytes);
        let messy = format!("data:image/png;base64,{}\r\n {}", &b64[..4], &b64[4..]);

        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("multipart".to_owned());
        let mut text_plain = multipart_part("field");
        text_plain.value = Some("hello".to_owned());
        let mut text_typed = multipart_part("typed");
        text_typed.value = Some("v".to_owned());
        text_typed.content_type = Some("text/plain; charset=utf-8".to_owned());
        let mut base64_file = multipart_part("avatar");
        base64_file.kind = Some("file".to_owned());
        base64_file.file_name = Some("..\\evil\r\n/Photo.PNG".to_owned());
        base64_file.data_base64 = Some(messy);
        let mut path_file = multipart_part("pathfile");
        path_file.kind = Some("file".to_owned());
        path_file.file_path = Some(file_path.to_string_lossy().into_owned());
        let mut unnamed_file = multipart_part("blob");
        unnamed_file.kind = Some("file".to_owned());
        unnamed_file.data_base64 = Some(radome_crypto::base64_encode(b"z"));
        args.multipart_parts = Some(vec![
            text_plain,
            text_typed,
            base64_file,
            path_file,
            unnamed_file,
        ]);

        let (raw, typed) = build_request_body(&args, &no_render)?;
        assert_eq!(raw.len(), 0);
        let Some(HttpBody::Multipart { parts }) = typed else {
            return Err("expected multipart body".to_owned());
        };
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].name, "field");
        assert!(parts[0].file_name.is_none());
        assert!(parts[0].content_type.is_none());
        assert_eq!(parts[0].data.as_slice(), b"hello");
        assert_eq!(
            parts[1].content_type.as_deref(),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(parts[2].name, "avatar");
        assert_eq!(parts[2].file_name.as_deref(), Some("Photo.PNG"));
        assert_eq!(parts[2].content_type.as_deref(), Some("image/png"));
        assert_eq!(parts[2].data.as_slice(), png_bytes.as_slice());
        assert_eq!(parts[3].name, "pathfile");
        assert_eq!(parts[3].file_name.as_deref(), Some("upload.JSON"));
        assert_eq!(parts[3].content_type.as_deref(), Some("application/json"));
        assert_eq!(parts[3].data.as_slice(), br#"{"ok":true}"#.as_slice());
        assert_eq!(parts[4].file_name.as_deref(), Some("file"));
        assert_eq!(
            parts[4].content_type.as_deref(),
            Some("application/octet-stream")
        );
        assert_eq!(parts[4].data.as_slice(), b"z");

        // Legacy `multipart_fields` fallback builds text-only parts.
        let mut legacy = execute_args(Vec::new(), None);
        legacy.body_mode = Some("multipart".to_owned());
        legacy.multipart_fields = Some(vec![("f".to_owned(), "v".to_owned())]);
        let (_, typed) = build_request_body(&legacy, &no_render)?;
        let Some(HttpBody::Multipart { parts }) = typed else {
            return Err("expected legacy multipart body".to_owned());
        };
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].name, "f");
        assert_eq!(parts[0].file_name, None);
        assert_eq!(parts[0].content_type, None);
        assert_eq!(parts[0].data.as_slice(), b"v");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn multipart_parts_reject_invalid_inputs() {
        let base_args = || {
            let mut args = execute_args(Vec::new(), None);
            args.body_mode = Some("multipart".to_owned());
            args
        };

        let mut args = base_args();
        let mut bad_name = multipart_part("a\r\nb");
        bad_name.value = Some("v".to_owned());
        args.multipart_parts = Some(vec![bad_name]);
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(err.contains("must not contain"), "unexpected error: {err}");

        let mut args = base_args();
        let mut empty_name = multipart_part("  ");
        empty_name.value = Some("v".to_owned());
        args.multipart_parts = Some(vec![empty_name]);
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(err.contains("must not be empty"), "unexpected error: {err}");

        let mut args = base_args();
        let mut missing = multipart_part("upload");
        missing.kind = Some("file".to_owned());
        args.multipart_parts = Some(vec![missing]);
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("requires dataBase64 or filePath"),
            "unexpected error: {err}"
        );

        let mut args = base_args();
        let mut bad_b64 = multipart_part("upload");
        bad_b64.kind = Some("file".to_owned());
        bad_b64.data_base64 = Some("!!!not-base64!!!".to_owned());
        args.multipart_parts = Some(vec![bad_b64]);
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(err.contains("invalid base64"), "unexpected error: {err}");

        let mut args = base_args();
        let mut bad_ct = multipart_part("field");
        bad_ct.value = Some("v".to_owned());
        bad_ct.content_type = Some("not-a-mime".to_owned());
        args.multipart_parts = Some(vec![bad_ct]);
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("invalid content type"),
            "unexpected error: {err}"
        );

        let mut args = base_args();
        let mut bad_kind = multipart_part("field");
        bad_kind.kind = Some("bogus".to_owned());
        args.multipart_parts = Some(vec![bad_kind]);
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("unsupported multipart part kind"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn upload_file_names_are_sanitized() {
        assert_eq!(sanitize_upload_file_name(None), "file");
        assert_eq!(sanitize_upload_file_name(Some("")), "file");
        assert_eq!(
            sanitize_upload_file_name(Some("../../etc/passwd")),
            "passwd"
        );
        assert_eq!(
            sanitize_upload_file_name(Some("C:\\Users\\me\\Photo.JPG")),
            "Photo.JPG"
        );
        assert_eq!(sanitize_upload_file_name(Some("..\\..")), "file");
        assert_eq!(
            sanitize_upload_file_name(Some("bad\r\n\x00name.txt")),
            "badname.txt"
        );
        assert_eq!(
            sanitize_upload_file_name(Some("  spaced.txt  ")),
            "spaced.txt"
        );
        let long = format!("{}.png", "a".repeat(400));
        let sanitized = sanitize_upload_file_name(Some(&long));
        assert_eq!(sanitized.len(), 255);
        let multibyte = format!("{}.png", "é".repeat(200));
        let sanitized_mb = sanitize_upload_file_name(Some(&multibyte));
        assert!(sanitized_mb.len() <= 255);
        assert!(multibyte.starts_with(&sanitized_mb));
    }

    #[test]
    fn body_validation_enforces_multipart_and_base64_caps() {
        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("multipart".to_owned());
        args.multipart_parts = Some(
            (0..=MAX_MULTIPART_PARTS)
                .map(|idx| {
                    let mut part = multipart_part(&format!("f{idx}"));
                    part.value = Some("v".to_owned());
                    part
                })
                .collect(),
        );
        let err = validate_execute_args(&args).err().unwrap_or_default();
        assert!(
            err.contains("too many multipart parts"),
            "unexpected error: {err}"
        );

        let mut args = execute_args(Vec::new(), None);
        args.binary_data_base64 = Some("A".repeat(MAX_BASE64_INPUT_LEN + 1));
        let err = validate_execute_args(&args).err().unwrap_or_default();
        assert!(
            err.contains("binary base64 payload too large"),
            "unexpected error: {err}"
        );

        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("multipart".to_owned());
        let mut huge_part = multipart_part("upload");
        huge_part.kind = Some("file".to_owned());
        huge_part.data_base64 = Some("A".repeat(MAX_BASE64_INPUT_LEN + 1));
        args.multipart_parts = Some(vec![huge_part]);
        let err = validate_execute_args(&args).err().unwrap_or_default();
        assert!(
            err.contains("multipart part base64 payload too large"),
            "unexpected error: {err}"
        );

        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("form".to_owned());
        args.form_fields = Some(vec![("k".to_owned(), "x".repeat(MAX_REQUEST_BODY_BYTES))]);
        let err = validate_execute_args(&args).err().unwrap_or_default();
        assert!(
            err.contains("form payload too large"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn multipart_builder_enforces_decoded_total_size() {
        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("multipart".to_owned());
        let text_part = |name: &str| {
            let mut part = multipart_part(name);
            part.kind = Some("text".to_owned());
            part.value = Some("{{ big }}".to_owned());
            part
        };
        args.multipart_parts = Some(vec![text_part("a"), text_part("b")]);
        let big = "x".repeat(MAX_REQUEST_BODY_BYTES);
        let render = |input: &str| -> Result<String, String> {
            if input == "{{ big }}" {
                Ok(big.clone())
            } else {
                Ok(input.to_owned())
            }
        };
        let err = build_request_body(&args, &render).err().unwrap_or_default();
        assert!(
            err.contains("multipart payload too large"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn binary_body_uses_base64_and_path_with_mime_detection() -> Result<(), String> {
        let dir = temp_dir("binary");
        let raw_bytes: &[u8] = b"\x00\x01binary-payload\xff";
        let b64 = radome_crypto::base64_encode(raw_bytes);
        let messy = format!(
            "data:application/octet-stream;base64,{}\r\n {}",
            &b64[..4],
            &b64[4..]
        );

        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("binary".to_owned());
        args.binary_data_base64 = Some(messy);
        args.binary_file_name = Some("pic.WEBP".to_owned());
        // Base64 bytes take priority over a (missing) legacy path.
        args.binary_file_path = Some(
            dir.join("does-not-exist.bin")
                .to_string_lossy()
                .into_owned(),
        );
        let (signing, typed) = build_request_body(&args, &no_render)?;
        assert_eq!(signing.as_slice(), raw_bytes);
        assert_eq!(
            typed,
            Some(HttpBody::Binary {
                bytes: raw_bytes.to_vec(),
                content_type: Some("image/webp".to_owned()),
            })
        );

        args.binary_content_type = Some("application/x-custom".to_owned());
        let (_, typed) = build_request_body(&args, &no_render)?;
        assert_eq!(
            typed,
            Some(HttpBody::Binary {
                bytes: raw_bytes.to_vec(),
                content_type: Some("application/x-custom".to_owned()),
            })
        );

        args.binary_content_type = Some("bad content type".to_owned());
        let err = build_request_body(&args, &no_render)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("invalid content type"),
            "unexpected error: {err}"
        );

        // Legacy path fallback with MIME detection from the path extension.
        let sample_bytes: &[u8] = b"II*\x00tiff-bytes";
        let sample = dir.join("sample.tiff");
        write_file(&sample, sample_bytes)?;
        let mut path_args = execute_args(Vec::new(), None);
        path_args.body_mode = Some("binary".to_owned());
        path_args.binary_file_path = Some(sample.to_string_lossy().into_owned());
        let (signing, typed) = build_request_body(&path_args, &no_render)?;
        assert_eq!(signing.as_slice(), sample_bytes);
        assert_eq!(
            typed,
            Some(HttpBody::Binary {
                bytes: sample_bytes.to_vec(),
                content_type: Some("image/tiff".to_owned()),
            })
        );
        path_args.binary_file_name = Some("override.png".to_owned());
        let (_, typed) = build_request_body(&path_args, &no_render)?;
        assert_eq!(
            typed,
            Some(HttpBody::Binary {
                bytes: sample_bytes.to_vec(),
                content_type: Some("image/png".to_owned()),
            })
        );

        let mut empty = execute_args(Vec::new(), None);
        empty.body_mode = Some("binary".to_owned());
        let err = build_request_body(&empty, &no_render)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("requires binaryDataBase64 or binaryFilePath"),
            "unexpected error: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn json_xml_and_raw_bodies_render_with_expected_defaults() -> Result<(), String> {
        let render = |input: &str| -> Result<String, String> {
            Ok(input.replace("{{ env.V }}", "resolved"))
        };
        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("json".to_owned());
        args.body = Some("{\"v\":\"{{ env.V }}\"}".to_owned());
        let (raw, typed) = build_request_body(&args, &render)?;
        assert_eq!(raw.as_slice(), b"{\"v\":\"resolved\"}");
        assert_eq!(
            typed,
            Some(HttpBody::Text {
                content: "{\"v\":\"resolved\"}".to_owned(),
                content_type: Some("application/json".to_owned()),
            })
        );

        args.body = None;
        assert_eq!(build_request_body(&args, &render)?, (Vec::new(), None));

        args.body_mode = Some("xml".to_owned());
        args.body = Some("<root>{{ env.V }}</root>".to_owned());
        let (raw, typed) = build_request_body(&args, &render)?;
        assert_eq!(raw.as_slice(), b"<root>resolved</root>");
        assert_eq!(
            typed,
            Some(HttpBody::Text {
                content: "<root>resolved</root>".to_owned(),
                content_type: Some("application/xml; charset=utf-8".to_owned()),
            })
        );
        args.body = None;
        assert_eq!(build_request_body(&args, &render)?, (Vec::new(), None));

        // raw / unspecified: rendered bytes, no typed body, no automatic content type.
        args.body_mode = Some("raw".to_owned());
        args.body = Some("plain {{ env.V }}".to_owned());
        let (raw, typed) = build_request_body(&args, &render)?;
        assert_eq!(raw.as_slice(), b"plain resolved");
        assert_eq!(typed, None);
        args.body_mode = None;
        args.body = None;
        assert_eq!(build_request_body(&args, &render)?, (Vec::new(), None));
        Ok(())
    }

    #[test]
    fn mime_tables_cover_images_and_common_upload_types() {
        let images = [
            ("png", "image/png"),
            ("jpg", "image/jpeg"),
            ("jpeg", "image/jpeg"),
            ("gif", "image/gif"),
            ("webp", "image/webp"),
            ("svg", "image/svg+xml"),
            ("bmp", "image/bmp"),
            ("ico", "image/x-icon"),
            ("avif", "image/avif"),
            ("tiff", "image/tiff"),
            ("tif", "image/tiff"),
            ("apng", "image/apng"),
        ];
        assert_eq!(images.len(), 12);
        for (ext, expected) in images {
            assert_eq!(image_mime_for_extension(ext), Some(expected));
            assert_eq!(
                image_mime_for_extension(&ext.to_ascii_uppercase()),
                Some(expected)
            );
            assert_eq!(image_mime_for_extension(&format!(".{ext}")), Some(expected));
        }
        assert_eq!(image_mime_for_extension("exe"), None);
        assert_eq!(image_mime_for_extension(""), None);

        let files = [
            ("photo.JPG", "image/jpeg"),
            ("dir\\nested\\pic.apng", "image/apng"),
            ("data.json", "application/json"),
            ("feed.xml", "application/xml"),
            ("notes.txt", "text/plain"),
            ("table.csv", "text/csv"),
            ("doc.pdf", "application/pdf"),
            ("archive.zip", "application/zip"),
            ("config.yaml", "application/yaml"),
            ("config.YML", "application/yaml"),
        ];
        for (name, expected) in files {
            assert_eq!(mime_type_for_file_name(name), Some(expected));
        }
        assert_eq!(mime_type_for_file_name("README"), None);
        assert_eq!(mime_type_for_file_name("archive.tar.gz"), None);
        assert_eq!(mime_type_for_file_name("file."), None);

        assert_eq!(detect_upload_mime("pic.png", None), "image/png");
        assert_eq!(
            detect_upload_mime("pic.png", Some("image/custom")),
            "image/custom"
        );
        assert_eq!(
            detect_upload_mime("unknown.bin", None),
            "application/octet-stream"
        );
        assert_eq!(detect_upload_mime("pic.png", Some("   ")), "image/png");
    }

    #[test]
    fn safe_raw_content_type_allows_tiff_and_apng_only_as_raster_images() {
        for allowed in ["image/tiff", "image/apng", "image/png", "application/pdf"] {
            assert_eq!(
                safe_raw_content_type(&[("Content-Type".to_owned(), allowed.to_owned())]),
                allowed
            );
        }
        for blocked in [
            "image/svg+xml",
            "text/html",
            "application/javascript",
            "text/xml",
        ] {
            assert_eq!(
                safe_raw_content_type(&[(
                    "Content-Type".to_owned(),
                    format!("{blocked}; charset=utf-8")
                )]),
                "application/octet-stream"
            );
        }
        assert_eq!(
            safe_raw_content_type(&[(
                "Content-Type".to_owned(),
                "image/tiff; charset=binary".to_owned()
            )]),
            "image/tiff"
        );
        assert_eq!(safe_raw_content_type(&[]), "application/octet-stream");
    }

    #[test]
    fn dto_deserialization_and_debug_redaction() -> Result<(), String> {
        let json = r#"{
            "method": "POST",
            "url": "http://example.invalid/",
            "headers": [["X-A", "1"]],
            "body": null,
            "bodyMode": "multipart",
            "formFields": [["a", "b"]],
            "multipartFields": [["legacy", "v"]],
            "multipartParts": [{
                "name": "file",
                "kind": "file",
                "fileName": "photo.png",
                "contentType": "image/png",
                "dataBase64": "c2VjcmV0LWJhc2U2NC1kYXRh",
                "filePath": "/tmp/x"
            }],
            "binaryDataBase64": "YmluYXJ5LXNlY3JldC1kYXRh",
            "binaryFileName": "blob.bin",
            "binaryContentType": "application/octet-stream",
            "environment": "staging",
            "auth": { "type": "bearer", "token": "token-secret-value" }
        }"#;
        let args: ExecuteHttpArgs = serde_json::from_str(json).map_err(|err| err.to_string())?;
        assert_eq!(args.body_mode.as_deref(), Some("multipart"));
        assert_eq!(
            args.form_fields,
            Some(vec![("a".to_owned(), "b".to_owned())])
        );
        assert_eq!(args.environment.as_deref(), Some("staging"));
        let parts = args.multipart_parts.as_ref().ok_or("missing parts")?;
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].kind.as_deref(), Some("file"));
        assert_eq!(
            parts[0].data_base64.as_deref(),
            Some("c2VjcmV0LWJhc2U2NC1kYXRh")
        );
        let part_dbg = format!("{:?}", parts[0]);
        assert!(!part_dbg.contains("c2VjcmV0LWJhc2U2NC1kYXRh"));
        assert!(part_dbg.contains("data_base64_len"));
        let args_dbg = format!("{args:?}");
        assert!(!args_dbg.contains("YmluYXJ5LXNlY3JldC1kYXRh"));
        assert!(args_dbg.contains("binary_data_base64_len"));
        assert!(!args_dbg.contains("token-secret-value"));

        let env_dto = EnvironmentDto {
            name: "dev".to_owned(),
            file_name: "dev.yaml".to_owned(),
            variables: BTreeMap::new(),
        };
        let env_json = serde_json::to_value(&env_dto).map_err(|err| err.to_string())?;
        assert_eq!(env_json["fileName"], "dev.yaml");
        let status_dto = TeamVaultStatusDto {
            exists: true,
            unlocked: false,
            path: None,
            secret_names: vec!["K".to_owned()],
        };
        let status_json = serde_json::to_value(&status_dto).map_err(|err| err.to_string())?;
        assert_eq!(status_json["exists"], serde_json::json!(true));
        assert_eq!(status_json["secretNames"][0], "K");
        let summary = TeamBundleSummaryDto {
            path: "p".to_owned(),
            file_count: 2,
            included_vault: true,
            vault_imported: true,
            vault_skipped_existing: false,
            bytes: 10,
        };
        let summary_json = serde_json::to_value(&summary).map_err(|err| err.to_string())?;
        assert_eq!(summary_json["fileCount"], 2);
        assert_eq!(summary_json["includedVault"], serde_json::json!(true));
        assert_eq!(summary_json["vaultImported"], serde_json::json!(true));
        assert_eq!(
            summary_json["vaultSkippedExisting"],
            serde_json::json!(false)
        );
        Ok(())
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn workspace_environments_load_save_and_active_persistence() -> Result<(), String> {
        let (state, spill) = test_state()?;

        // Unopened workspace behaviour.
        let empty = state.load_workspace_environments()?;
        assert_eq!(empty.active_env, "dev");
        assert_eq!(empty.environments.len(), 0);
        assert_eq!(
            state
                .save_workspace_environment("dev", BTreeMap::new())
                .err()
                .unwrap_or_default(),
            "no workspace is open"
        );
        assert_eq!(
            state
                .set_active_environment("dev")
                .err()
                .unwrap_or_default(),
            "no workspace is open"
        );

        let ws = temp_dir("env-ws");
        open_test_workspace(&state, &ws, "disabled")?;

        let mut dev_vars = BTreeMap::new();
        dev_vars.insert("BASE_URL".to_owned(), "http://127.0.0.1:4020".to_owned());
        dev_vars.insert("EMPTY".to_owned(), String::new());
        let saved = state.save_workspace_environment("dev", dev_vars.clone())?;
        assert_eq!(saved.name, "dev");
        assert_eq!(saved.file_name, "dev.yaml");
        assert_eq!(saved.variables, dev_vars);
        let dev_path = ws.join("environments").join("dev.yaml");
        let dev_text = std::fs::read_to_string(&dev_path).map_err(|err| err.to_string())?;
        assert!(!dev_text.contains('\r'));
        assert!(dev_text.contains("BASE_URL"));

        let mut staging_vars = BTreeMap::new();
        staging_vars.insert(
            "BASE_URL".to_owned(),
            "https://staging.example.test".to_owned(),
        );
        state.save_workspace_environment("staging", staging_vars)?;

        // A `.yml` file is listed with its real file name.
        write_file(
            &ws.join("environments").join("sandbox.yml"),
            b"schema_version: 1\nname: sandbox\nvariables:\n  BASE_URL: http://sandbox.test\n",
        )?;
        // Unsafe names are ignored.
        write_file(
            &ws.join("environments").join("Bad Name.yaml"),
            b"schema_version: 1\nname: bad\nvariables: {}\n",
        )?;
        // Symlinked environment files are ignored.
        #[cfg(unix)]
        {
            let link = ws.join("environments").join("linked.yaml");
            std::os::unix::fs::symlink(&dev_path, link).map_err(|err| err.to_string())?;
        }

        let listed = state.load_workspace_environments()?;
        assert_eq!(listed.active_env, "dev");
        let names: Vec<&str> = listed
            .environments
            .iter()
            .map(|env| env.name.as_str())
            .collect();
        assert_eq!(names, vec!["dev", "sandbox", "staging"]);
        let sandbox = listed
            .environments
            .iter()
            .find(|env| env.name == "sandbox")
            .ok_or("missing sandbox environment")?;
        assert_eq!(sandbox.file_name, "sandbox.yml");

        let updated = state.set_active_environment("staging")?;
        assert_eq!(updated.active_env, "staging");
        let settings_path = ws.join(".radome").join("settings.yaml");
        let settings_text =
            std::fs::read_to_string(&settings_path).map_err(|err| err.to_string())?;
        assert!(settings_text.contains("active_env: staging"));
        assert!(!settings_text.contains('\r'));

        // Persisted across a fresh state bound to the same workspace.
        let (state2, spill2) = test_state()?;
        open_test_workspace(&state2, &ws, "disabled")?;
        let reloaded = state2.load_workspace_environments()?;
        assert_eq!(reloaded.active_env, "staging");
        assert_eq!(reloaded.environments.len(), 3);

        // Corrupt or unsafe settings fall back to `dev`.
        write_file(&settings_path, b"active_env: \"../escape\"\n")?;
        assert_eq!(state2.load_workspace_environments()?.active_env, "dev");
        write_file(&settings_path, b"not: [valid: yaml")?;
        assert_eq!(state2.load_workspace_environments()?.active_env, "dev");

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        let _ = std::fs::remove_dir_all(&spill2);
        Ok(())
    }

    #[test]
    fn environment_save_validation_rejects_unsafe_names_and_large_variables() -> Result<(), String>
    {
        let (state, spill) = test_state()?;
        let ws = temp_dir("env-validate");
        open_test_workspace(&state, &ws, "disabled")?;

        let long_name = "a".repeat(33);
        for bad_name in [
            "",
            "   ",
            "../evil",
            "a/b",
            "a.b",
            "has space",
            long_name.as_str(),
        ] {
            let err = state
                .save_workspace_environment(bad_name, BTreeMap::new())
                .err()
                .unwrap_or_default();
            assert!(
                err.contains("environment name") || err.contains("invalid environment name"),
                "name `{bad_name}`: {err}"
            );
        }

        let mut empty_key = BTreeMap::new();
        empty_key.insert("   ".to_owned(), "v".to_owned());
        let err = state
            .save_workspace_environment("dev", empty_key)
            .err()
            .unwrap_or_default();
        assert!(err.contains("must not be empty"), "unexpected error: {err}");

        let mut long_key = BTreeMap::new();
        long_key.insert("k".repeat(129), "v".to_owned());
        let err = state
            .save_workspace_environment("dev", long_key)
            .err()
            .unwrap_or_default();
        assert!(err.contains("exceeds 128"), "unexpected error: {err}");

        let mut control_key = BTreeMap::new();
        control_key.insert("A\r\nB".to_owned(), "v".to_owned());
        let err = state
            .save_workspace_environment("dev", control_key)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("control characters"),
            "unexpected error: {err}"
        );

        let mut dup_key = BTreeMap::new();
        dup_key.insert("DUP".to_owned(), "a".to_owned());
        dup_key.insert(" DUP ".to_owned(), "b".to_owned());
        let err = state
            .save_workspace_environment("dev", dup_key)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("duplicate environment variable key"),
            "unexpected error: {err}"
        );

        let many: BTreeMap<String, String> = (0..=MAX_ENVIRONMENT_VARIABLES)
            .map(|idx| (format!("K{idx}"), "v".to_owned()))
            .collect();
        let err = state
            .save_workspace_environment("dev", many)
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("too many environment variables"),
            "unexpected error: {err}"
        );

        let mut big = BTreeMap::new();
        big.insert("BIG".to_owned(), "x".repeat(MAX_ENVIRONMENT_TOTAL_BYTES));
        let err = state
            .save_workspace_environment("dev", big)
            .err()
            .unwrap_or_default();
        assert!(err.contains("byte limit"), "unexpected error: {err}");

        // Keys are trimmed before persistence and empty values are allowed.
        let mut trimmed = BTreeMap::new();
        trimmed.insert("  TRIMMED  ".to_owned(), String::new());
        let saved = state.save_workspace_environment(" dev ", trimmed)?;
        assert_eq!(saved.name, "dev");
        assert!(saved.variables.contains_key("TRIMMED"));
        assert!(!ws.join("environments").join("../evil.yaml").exists());

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn env_stack_loads_base_only_when_sub_environment_missing_and_rejects_oversized_files()
    -> Result<(), String> {
        let (state, spill) = test_state()?;
        let ws = temp_dir("env-stack-ws");
        open_test_workspace(&state, &ws, "disabled")?;
        let mut base = BTreeMap::new();
        base.insert("FROM_BASE".to_owned(), "base".to_owned());
        state.save_workspace_environment("base", base)?;
        let (stack, _) = state.load_template_env_stack(Some("missing"))?;
        assert_eq!(
            stack.workspace_base.get("FROM_BASE").map(String::as_str),
            Some("base")
        );
        assert!(stack.sub_environment.is_empty());

        let mut dev = BTreeMap::new();
        dev.insert("FROM_DEV".to_owned(), "dev".to_owned());
        state.save_workspace_environment("dev", dev)?;
        let (stack, _) = state.load_template_env_stack(None)?;
        assert_eq!(
            stack.sub_environment.get("FROM_DEV").map(String::as_str),
            Some("dev")
        );

        // Oversized environment file is ignored in listings and rejected when loaded.
        let huge_path = ws.join("environments").join("huge.yaml");
        write_file(
            &huge_path,
            format!("# {}\n", "x".repeat(MAX_ENVIRONMENT_FILE_BYTES)).as_bytes(),
        )?;
        let listed = state.load_workspace_environments()?;
        assert!(!listed.environments.iter().any(|env| env.name == "huge"));
        let err = state
            .load_template_env_stack(Some("huge"))
            .err()
            .unwrap_or_default();
        assert!(err.contains("byte limit"), "unexpected error: {err}");

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn execute_resolves_templates_across_url_headers_body_and_auth() -> Result<(), String> {
        let (state, spill) = test_state()?;
        let ws = temp_dir("tmpl-ws");
        open_test_workspace(&state, &ws, "local_only")?;
        let (base_url, mut rx) = spawn_capture_server(4).await?;

        state.set_vault_secret("API_KEY", "vault-secret-value-9876".to_owned())?;
        let mut base_vars = BTreeMap::new();
        base_vars.insert("BASE_URL".to_owned(), base_url);
        base_vars.insert("TOKEN".to_owned(), "base-token".to_owned());
        base_vars.insert(
            "NESTED".to_owned(),
            "prefix {{ secret.API_KEY }}".to_owned(),
        );
        state.save_workspace_environment("base", base_vars)?;
        let mut dev_vars = BTreeMap::new();
        dev_vars.insert("TOKEN".to_owned(), "dev-token".to_owned());
        state.save_workspace_environment("dev", dev_vars)?;
        let mut staging_vars = BTreeMap::new();
        staging_vars.insert("TOKEN".to_owned(), "staging-token".to_owned());
        state.save_workspace_environment("staging", staging_vars)?;
        state.set_active_environment("staging")?;

        // 1) Active env from settings + env/secret templates in URL, headers, body and auth.
        let mut args = execute_args(
            vec![
                ("X-Token".to_owned(), "{{ env.TOKEN }}".to_owned()),
                ("X-Nested".to_owned(), "{{ env.NESTED }}".to_owned()),
            ],
            Some("{\"token\":\"{{ secret.API_KEY }}\"}".to_owned()),
        );
        args.url =
            "{{ env.BASE_URL }}/echo?api_key={{ secret.API_KEY }}&env={{ env.TOKEN }}".to_owned();
        args.body_mode = Some("json".to_owned());
        let mut auth = auth_config("bearer");
        auth.token = Some("{{ secret.API_KEY }}".to_owned());
        args.auth = Some(auth);
        let summary = state.execute_http_request(args).await?;
        let captured = rx.recv().await.ok_or("missing captured request")?;
        let lower = captured.to_ascii_lowercase();
        assert!(
            captured.starts_with(
                "POST /echo?api_key=vault-secret-value-9876&env=staging-token HTTP/1.1"
            ),
            "captured: {captured}"
        );
        assert!(
            lower.contains("x-token: staging-token"),
            "captured: {captured}"
        );
        assert!(
            lower.contains("x-nested: prefix {{ secret.api_key }}"),
            "single-pass expected, captured: {captured}"
        );
        assert!(
            lower.contains("authorization: bearer vault-secret-value-9876"),
            "captured: {captured}"
        );
        assert!(lower.contains("content-type: application/json"));
        assert_eq!(lower.matches("content-type:").count(), 1);
        assert!(captured.contains("{\"token\":\"vault-secret-value-9876\"}"));
        assert!(!summary.final_url.contains("vault-secret-value-9876"));
        assert!(summary.final_url.contains("api_key={{ secret.API_KEY }}"));
        assert!(summary.final_url.contains("env=staging-token"));

        // 2) Explicit `environment` overrides settings.
        let mut dev_args = execute_args(
            vec![("X-Token".to_owned(), "{{ env.TOKEN }}".to_owned())],
            None,
        );
        dev_args.method = "GET".to_owned();
        dev_args.url = "{{ env.BASE_URL }}/dev".to_owned();
        dev_args.environment = Some("dev".to_owned());
        state.execute_http_request(dev_args).await?;
        let captured_dev = rx.recv().await.ok_or("missing dev request")?;
        assert!(captured_dev.starts_with("GET /dev HTTP/1.1"));
        assert!(
            captured_dev
                .to_ascii_lowercase()
                .contains("x-token: dev-token")
        );

        // 3) Missing sub-environment continues with base vars; user Content-Type wins.
        let mut base_only = execute_args(
            vec![
                ("X-Base".to_owned(), "{{ env.TOKEN }}".to_owned()),
                (
                    "Content-Type".to_owned(),
                    "application/vnd.custom+xml".to_owned(),
                ),
            ],
            Some("<root/>".to_owned()),
        );
        base_only.url = "{{ env.BASE_URL }}/qa".to_owned();
        base_only.body_mode = Some("xml".to_owned());
        base_only.environment = Some("qa".to_owned());
        state.execute_http_request(base_only).await?;
        let captured_qa = rx.recv().await.ok_or("missing qa request")?;
        let lower_qa = captured_qa.to_ascii_lowercase();
        assert!(lower_qa.contains("x-base: base-token"));
        assert!(lower_qa.contains("content-type: application/vnd.custom+xml"));
        assert!(!lower_qa.contains("content-type: application/xml"));
        assert_eq!(lower_qa.matches("content-type:").count(), 1);
        assert!(captured_qa.contains("<root/>"));

        // 4) XML body without a user Content-Type gets the default XML content type.
        let mut xml_default = execute_args(Vec::new(), Some("<a/>".to_owned()));
        xml_default.url = "{{ env.BASE_URL }}/xml".to_owned();
        xml_default.body_mode = Some("xml".to_owned());
        state.execute_http_request(xml_default).await?;
        let captured_xml = rx.recv().await.ok_or("missing xml request")?;
        let lower_xml = captured_xml.to_ascii_lowercase();
        assert!(lower_xml.contains("content-type: application/xml; charset=utf-8"));
        assert_eq!(lower_xml.matches("content-type:").count(), 1);

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[tokio::test]
    async fn execute_reports_unresolved_templates_without_leaking_secrets() -> Result<(), String> {
        let (state, spill) = test_state()?;
        let ws = temp_dir("tmpl-err-ws");
        open_test_workspace(&state, &ws, "local_only")?;
        state.set_vault_secret("API_KEY", "vault-secret-value-9876".to_owned())?;
        let mut base_vars = BTreeMap::new();
        base_vars.insert("BASE_URL".to_owned(), "http://127.0.0.1:9".to_owned());
        state.save_workspace_environment("base", base_vars)?;

        // Unresolved env variable.
        let mut args = execute_args(
            vec![("X-Test".to_owned(), "{{ env.NO_SUCH_VAR }}".to_owned())],
            None,
        );
        args.url = "{{ env.BASE_URL }}/x".to_owned();
        let err = state
            .execute_http_request(args)
            .await
            .err()
            .unwrap_or_default();
        assert!(err.contains("NO_SUCH_VAR"), "unexpected error: {err}");
        assert!(!err.contains("vault-secret-value-9876"));

        // Unresolved secret does not leak other known secrets.
        let mut args = execute_args(
            vec![(
                "X-Test".to_owned(),
                "{{ secret.NO_SUCH_SECRET }}".to_owned(),
            )],
            None,
        );
        args.url = "{{ env.BASE_URL }}/x".to_owned();
        let err = state
            .execute_http_request(args)
            .await
            .err()
            .unwrap_or_default();
        assert!(err.contains("NO_SUCH_SECRET"), "unexpected error: {err}");
        assert!(!err.contains("vault-secret-value-9876"));

        // Unsupported expression.
        let mut args = execute_args(
            vec![("X-Test".to_owned(), "{{ unknown_expr }}".to_owned())],
            None,
        );
        args.url = "{{ env.BASE_URL }}/x".to_owned();
        let err = state
            .execute_http_request(args)
            .await
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("unsupported template expression"),
            "unexpected error: {err}"
        );

        // Unsafe environment name is rejected before any file lookup.
        let mut args = execute_args(Vec::new(), None);
        args.url = "{{ env.BASE_URL }}/x".to_owned();
        args.environment = Some("../escape".to_owned());
        let err = state
            .execute_http_request(args)
            .await
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("invalid environment name"),
            "unexpected error: {err}"
        );

        // An unclosed `{{` stays literal (core template semantics) and is sent as-is.
        let (echo_url, mut rx) = spawn_capture_server(1).await?;
        let mut base_vars = BTreeMap::new();
        base_vars.insert("BASE_URL".to_owned(), echo_url);
        state.save_workspace_environment("base", base_vars)?;
        let mut args = execute_args(
            vec![("X-Open".to_owned(), "keep {{ literal".to_owned())],
            None,
        );
        args.url = "{{ env.BASE_URL }}/open".to_owned();
        state.execute_http_request(args).await?;
        let captured = rx.recv().await.ok_or("missing open request")?;
        assert!(captured.contains("keep {{ literal"));

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn team_vault_lifecycle_errors_and_persistence() -> Result<(), String> {
        let (state, spill) = test_state()?;
        // Unopened workspace behaviour.
        let status = state.team_vault_status()?;
        assert!(!status.exists);
        assert!(!status.unlocked);
        assert!(status.path.is_none());
        assert_eq!(status.secret_names.len(), 0);
        assert_eq!(
            state
                .team_vault_create("passphrase".to_owned())
                .err()
                .unwrap_or_default(),
            "no workspace is open"
        );
        assert_eq!(
            state
                .team_vault_unlock("passphrase".to_owned())
                .err()
                .unwrap_or_default(),
            "no workspace is open"
        );
        assert_eq!(
            state.team_vault_lock().err().unwrap_or_default(),
            "no workspace is open"
        );
        assert_eq!(
            state.team_vault_list().err().unwrap_or_default(),
            "no workspace is open"
        );
        assert_eq!(
            state
                .team_vault_set_secret("K", "v".to_owned())
                .err()
                .unwrap_or_default(),
            "no workspace is open"
        );
        assert_eq!(
            state
                .team_vault_delete_secret("K")
                .err()
                .unwrap_or_default(),
            "no workspace is open"
        );

        let ws = temp_dir("vault-ws");
        open_test_workspace(&state, &ws, "disabled")?;
        let vault_path = ws.join(".radome").join("secrets.vault.enc");

        let status = state.team_vault_status()?;
        assert!(!status.exists);
        assert!(!status.unlocked);
        assert!(
            status
                .path
                .as_deref()
                .is_some_and(|path| path.ends_with("secrets.vault.enc"))
        );
        assert_eq!(
            state.team_vault_list().err().unwrap_or_default(),
            "team vault is locked"
        );
        assert_eq!(
            state
                .team_vault_set_secret("K", "v".to_owned())
                .err()
                .unwrap_or_default(),
            "team vault is locked"
        );
        assert_eq!(
            state
                .team_vault_delete_secret("K")
                .err()
                .unwrap_or_default(),
            "team vault is locked"
        );

        let passphrase = "correct horse battery staple";
        let status = state.team_vault_create(passphrase.to_owned())?;
        assert!(status.exists);
        assert!(status.unlocked);
        assert_eq!(status.secret_names.len(), 0);
        assert!(vault_path.is_file());
        let vault_text = std::fs::read_to_string(&vault_path).map_err(|err| err.to_string())?;
        assert!(!vault_text.contains(passphrase));
        assert_eq!(
            state
                .team_vault_create("other".to_owned())
                .err()
                .unwrap_or_default(),
            "team vault already exists"
        );

        let entry =
            state.team_vault_set_secret("TEAM_TOKEN", "team-secret-value-9876".to_owned())?;
        assert_eq!(entry.name, "TEAM_TOKEN");
        assert_eq!(entry.masked_preview, "••••9876");
        assert_ne!(entry.updated_at, "");
        let short = state.team_vault_set_secret("SHORT", "abc".to_owned())?;
        assert_eq!(short.masked_preview, "••••••••");

        let listed = state.team_vault_list()?;
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "SHORT");
        assert_eq!(listed[0].updated_at, "");
        assert_eq!(listed[1].name, "TEAM_TOKEN");
        assert_eq!(listed[1].masked_preview, "••••9876");
        assert!(!listed[1].masked_preview.contains("team-secret-value"));

        let locked = state.team_vault_lock()?;
        assert!(!locked.unlocked);
        assert_eq!(locked.secret_names.len(), 0);
        assert!(locked.exists);
        assert_eq!(
            state.team_vault_list().err().unwrap_or_default(),
            "team vault is locked"
        );
        assert_eq!(
            state
                .team_vault_unlock("wrong passphrase".to_owned())
                .err()
                .unwrap_or_default(),
            "invalid passphrase or corrupted vault"
        );

        let unlocked = state.team_vault_unlock(passphrase.to_owned())?;
        assert!(unlocked.unlocked);
        assert_eq!(
            unlocked.secret_names,
            vec!["SHORT".to_owned(), "TEAM_TOKEN".to_owned()]
        );
        state.team_vault_delete_secret("SHORT")?;
        assert_eq!(state.team_vault_list()?.len(), 1);

        // Persistence across a fresh state bound to the same workspace.
        let (state2, spill2) = test_state()?;
        open_test_workspace(&state2, &ws, "disabled")?;
        let blocked = state2.team_vault_status()?;
        assert!(blocked.exists);
        assert!(!blocked.unlocked);
        assert_eq!(
            state2
                .team_vault_unlock("nope".to_owned())
                .err()
                .unwrap_or_default(),
            "invalid passphrase or corrupted vault"
        );
        let reopened = state2.team_vault_unlock(passphrase.to_owned())?;
        assert_eq!(reopened.secret_names, vec!["TEAM_TOKEN".to_owned()]);
        assert_eq!(
            state2
                .lookup_secret_opt("TEAM_TOKEN")
                .map(|secret| secret.as_str().to_owned()),
            Some("team-secret-value-9876".to_owned())
        );
        state2.team_vault_lock()?;

        // Corrupted vault file is reported with the generic error.
        write_file(&vault_path, b"not a vault")?;
        assert_eq!(
            state2
                .team_vault_unlock(passphrase.to_owned())
                .err()
                .unwrap_or_default(),
            "invalid passphrase or corrupted vault"
        );

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        let _ = std::fs::remove_dir_all(&spill2);
        Ok(())
    }

    #[test]
    fn team_vault_feeds_secret_lookup_known_secrets_and_templates() -> Result<(), String> {
        let (state, spill) = test_state()?;
        let ws = temp_dir("vault-lookup-ws");
        open_test_workspace(&state, &ws, "disabled")?;
        state.team_vault_create("team passphrase".to_owned())?;
        state.team_vault_set_secret("TEAM_ONLY", "team-only-secret-value".to_owned())?;
        state.team_vault_set_secret("SHARED", "team-shared-value".to_owned())?;

        // Team vault is consulted when the local vault has no entry.
        assert_eq!(
            state
                .lookup_secret_opt("TEAM_ONLY")
                .map(|secret| secret.as_str().to_owned()),
            Some("team-only-secret-value".to_owned())
        );
        let known = state.known_secrets()?;
        assert!(
            known
                .iter()
                .any(|(name, value)| name == "TEAM_ONLY"
                    && value.as_str() == "team-only-secret-value")
        );

        // Local vault takes priority over the team vault.
        state.set_vault_secret("SHARED", "local-shared-value".to_owned())?;
        assert_eq!(
            state
                .lookup_secret_opt("SHARED")
                .map(|secret| secret.as_str().to_owned()),
            Some("local-shared-value".to_owned())
        );
        let known = state.known_secrets()?;
        assert_eq!(known.iter().filter(|(name, _)| name == "SHARED").count(), 1);
        assert!(
            known
                .iter()
                .any(|(name, value)| name == "SHARED" && value.as_str() == "local-shared-value")
        );
        state.delete_vault_secret("SHARED")?;
        assert_eq!(
            state
                .lookup_secret_opt("SHARED")
                .map(|secret| secret.as_str().to_owned()),
            Some("team-shared-value".to_owned())
        );

        // Template resolution uses the team vault through the secret lookup callback.
        let template = TemplateContext::new();
        let rendered = template
            .render_with_secret_lookup("Bearer {{ secret.TEAM_ONLY }}", |key| {
                Ok::<Option<SecretString>, radome_core::CoreError>(state.lookup_secret_opt(key))
            })
            .map_err(|err| err.to_string())?;
        assert_eq!(rendered.as_str(), "Bearer team-only-secret-value");

        // Locking removes team secrets from lookup and known secrets.
        state.team_vault_lock()?;
        assert!(state.lookup_secret_opt("TEAM_ONLY").is_none());
        let known_after = state.known_secrets()?;
        assert!(!known_after.iter().any(|(name, _)| name == "TEAM_ONLY"));

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn team_bundle_export_import_roundtrip_and_vault_rules() -> Result<(), String> {
        let (state1, spill1) = test_state()?;
        let ws1 = temp_dir("bundle-ws1");
        open_test_workspace(&state1, &ws1, "local_only")?;
        let mut dev = BTreeMap::new();
        dev.insert("BASE_URL".to_owned(), "http://example.test".to_owned());
        state1.save_workspace_environment("dev", dev)?;
        let mut staging = BTreeMap::new();
        staging.insert(
            "BASE_URL".to_owned(),
            "https://staging.example.test".to_owned(),
        );
        state1.save_workspace_environment("staging", staging)?;
        state1.set_active_environment("staging")?;
        write_file(
            &ws1.join("collections").join("hello.req.yaml"),
            b"schema_version: 1\nid: req_hello\nname: hello\nprotocol: http\nhttp:\n  method: GET\n  url: \"{{ env.BASE_URL }}/hello\"\n",
        )?;
        let passphrase = "bundle team passphrase";
        state1.team_vault_create(passphrase.to_owned())?;
        state1.team_vault_set_secret("SHARED_KEY", "shared-secret-value-4321".to_owned())?;
        state1.team_vault_lock()?;

        let out_dir = temp_dir("bundle-out");
        let plain_bundle = out_dir.join("plain.bundle.json");
        let plain = state1.export_team_bundle(ExportTeamBundleArgs {
            output_path: plain_bundle.to_string_lossy().into_owned(),
            include_vault: false,
        })?;
        assert_eq!(plain.path, plain_bundle.to_string_lossy());
        assert!(!plain.included_vault);
        assert!(!plain.vault_imported);
        assert!(!plain.vault_skipped_existing);
        assert!(
            plain.file_count >= 5,
            "expected workspace/settings/env/collection files, got {}",
            plain.file_count
        );
        let plain_meta = std::fs::metadata(&plain_bundle).map_err(|err| err.to_string())?;
        assert_eq!(plain.bytes, usize::try_from(plain_meta.len()).unwrap_or(0));
        assert!(plain.bytes > 0);
        let plain_json = std::fs::read_to_string(&plain_bundle).map_err(|err| err.to_string())?;
        assert!(!plain_json.contains(".radome/secrets.vault.enc"));

        let vault_bundle = out_dir.join("vault.bundle.json");
        let with_vault = state1.export_team_bundle(ExportTeamBundleArgs {
            output_path: vault_bundle.to_string_lossy().into_owned(),
            include_vault: true,
        })?;
        assert!(with_vault.included_vault);
        assert_eq!(with_vault.file_count, plain.file_count);
        assert!(with_vault.bytes > plain.bytes);

        // Export validation.
        let dir_err = state1
            .export_team_bundle(ExportTeamBundleArgs {
                output_path: out_dir.to_string_lossy().into_owned(),
                include_vault: false,
            })
            .err()
            .unwrap_or_default();
        assert!(
            dir_err.contains("is a directory"),
            "unexpected error: {dir_err}"
        );
        let empty_err = state1
            .export_team_bundle(ExportTeamBundleArgs {
                output_path: "   ".to_owned(),
                include_vault: false,
            })
            .err()
            .unwrap_or_default();
        assert!(
            empty_err.contains("outputPath is required"),
            "unexpected error: {empty_err}"
        );

        // Import into a second workspace whose policy starts as `disabled`.
        let (state2, spill2) = test_state()?;
        let ws2 = temp_dir("bundle-ws2");
        open_test_workspace(&state2, &ws2, "disabled")?;
        let import_args = |include_vault: bool, overwrite_vault: bool| ImportTeamBundleArgs {
            input_path: vault_bundle.to_string_lossy().into_owned(),
            include_vault,
            overwrite_vault,
        };
        let first = state2.import_team_bundle(import_args(true, false))?;
        assert_eq!(first.file_count, with_vault.file_count);
        assert!(first.included_vault);
        assert!(first.vault_imported);
        assert!(!first.vault_skipped_existing);
        assert_eq!(first.bytes, with_vault.bytes);

        let envs2 = state2.load_workspace_environments()?;
        assert_eq!(envs2.active_env, "staging");
        assert!(envs2.environments.iter().any(|env| env.name == "dev"));
        assert!(ws2.join("collections").join("hello.req.yaml").is_file());

        // ai_policy refreshed from the imported workspace.yaml (`local_only` now enforced).
        let preview = state2.preview_ai_scrub(
            WorkspaceAiPolicy::LocalOnly,
            "http://127.0.0.1:11434/api/chat",
            "llama3.2".to_owned(),
            "hello",
        )?;
        assert_eq!(preview.model, "llama3.2");

        // Imported vault is locked in memory afterward and unlocks with the passphrase.
        let status = state2.team_vault_status()?;
        assert!(status.exists);
        assert!(!status.unlocked);
        let unlocked = state2.team_vault_unlock(passphrase.to_owned())?;
        assert_eq!(unlocked.secret_names, vec!["SHARED_KEY".to_owned()]);
        assert_eq!(
            state2
                .lookup_secret_opt("SHARED_KEY")
                .map(|secret| secret.as_str().to_owned()),
            Some("shared-secret-value-4321".to_owned())
        );
        state2.team_vault_lock()?;

        // Existing vault is skipped unless overwrite_vault is set.
        let skipped = state2.import_team_bundle(import_args(true, false))?;
        assert!(!skipped.vault_imported);
        assert!(skipped.vault_skipped_existing);
        let overwritten = state2.import_team_bundle(import_args(true, true))?;
        assert!(overwritten.vault_imported);
        assert!(!overwritten.vault_skipped_existing);
        assert!(!state2.team_vault_status()?.unlocked);
        let no_vault = state2.import_team_bundle(import_args(false, true))?;
        assert!(!no_vault.vault_imported);
        assert!(!no_vault.vault_skipped_existing);

        // Import validation errors.
        let dir_err = state2
            .import_team_bundle(ImportTeamBundleArgs {
                input_path: ws2.to_string_lossy().into_owned(),
                include_vault: false,
                overwrite_vault: false,
            })
            .err()
            .unwrap_or_default();
        assert!(
            dir_err.contains("must be a regular file"),
            "unexpected error: {dir_err}"
        );
        let missing_err = state2
            .import_team_bundle(ImportTeamBundleArgs {
                input_path: out_dir.join("missing.json").to_string_lossy().into_owned(),
                include_vault: false,
                overwrite_vault: false,
            })
            .err()
            .unwrap_or_default();
        assert!(
            missing_err.contains("failed to read input bundle"),
            "unexpected error: {missing_err}"
        );

        for dir in [&ws1, &ws2, &out_dir, &spill1, &spill2] {
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(())
    }

    #[test]
    fn bundle_commands_require_an_open_workspace() -> Result<(), String> {
        let (state, spill) = test_state()?;
        let err = state
            .export_team_bundle(ExportTeamBundleArgs {
                output_path: "/tmp/radome-unused-bundle.json".to_owned(),
                include_vault: false,
            })
            .err()
            .unwrap_or_default();
        assert_eq!(err, "no workspace is open");
        let err = state
            .import_team_bundle(ImportTeamBundleArgs {
                input_path: "/tmp/radome-unused-bundle.json".to_owned(),
                include_vault: false,
                overwrite_vault: false,
            })
            .err()
            .unwrap_or_default();
        assert_eq!(err, "no workspace is open");
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn auth_application_maps_locations_and_reports_unsupported_schemes() -> Result<(), String> {
        let (state, spill) = test_state()?;
        let apply =
            |auth: &AuthConfigDto, url: &mut String, headers: &mut Vec<(String, String)>| {
                apply_auth_config(&state, auth, "GET", url, headers, b"")
            };

        // api_key: cookie
        let mut auth = auth_config("api_key");
        auth.api_key_name = Some("sid".to_owned());
        auth.api_key_value = Some("cookie-secret".to_owned());
        auth.api_key_in = Some("cookie".to_owned());
        let mut url = "http://example.invalid/path".to_owned();
        let mut headers: Vec<(String, String)> = Vec::new();
        apply(&auth, &mut url, &mut headers)?;
        assert_eq!(url, "http://example.invalid/path");
        assert_eq!(
            headers,
            vec![("Cookie".to_owned(), "sid=cookie-secret".to_owned())]
        );

        // api_key: query
        auth.api_key_in = Some("query".to_owned());
        let mut url = "http://example.invalid/path?existing=1".to_owned();
        let mut headers = Vec::new();
        apply(&auth, &mut url, &mut headers)?;
        assert!(url.contains("sid=cookie-secret"), "url: {url}");
        assert_eq!(headers.len(), 0);

        // api_key: header (default for unknown locations)
        for location in [Some("header"), Some("unexpected"), None] {
            auth.api_key_in = location.map(str::to_owned);
            let mut url = "http://example.invalid/path".to_owned();
            let mut headers = Vec::new();
            apply(&auth, &mut url, &mut headers)?;
            assert_eq!(
                headers,
                vec![("sid".to_owned(), "cookie-secret".to_owned())]
            );
        }

        // basic
        let mut basic = auth_config("basic");
        basic.username = Some("alice".to_owned());
        basic.password = Some("pw".to_owned());
        let mut url = "http://example.invalid/".to_owned();
        let mut headers = Vec::new();
        apply(&basic, &mut url, &mut headers)?;
        assert_eq!(
            headers,
            vec![("Authorization".to_owned(), "Basic YWxpY2U6cHc=".to_owned())]
        );

        // bearer: empty token is a silent no-op; non-empty adds Authorization.
        let mut bearer = auth_config("bearer");
        let mut headers = Vec::new();
        apply(&bearer, &mut url, &mut headers)?;
        assert_eq!(headers.len(), 0);
        bearer.token = Some("bearer-token-value".to_owned());
        apply(&bearer, &mut url, &mut headers)?;
        assert_eq!(
            headers,
            vec![(
                "Authorization".to_owned(),
                "Bearer bearer-token-value".to_owned()
            )]
        );

        // oauth2_pkce: token applies Bearer; missing/empty token is an explicit error.
        let mut oauth = auth_config("oauth2_pkce");
        assert!(
            apply(&oauth, &mut url, &mut headers)
                .err()
                .unwrap_or_default()
                .contains("oauth2_pkce requires an access token")
        );
        oauth.token = Some(String::new());
        assert!(
            apply(&oauth, &mut url, &mut headers)
                .err()
                .unwrap_or_default()
                .contains("oauth2_pkce requires an access token")
        );
        oauth.token = Some("access-token".to_owned());
        let mut headers = Vec::new();
        apply(&oauth, &mut url, &mut headers)?;
        assert_eq!(
            headers,
            vec![("Authorization".to_owned(), "Bearer access-token".to_owned())]
        );

        // Explicit errors for unwired schemes and unknown types; `none`/empty are no-ops.
        assert_eq!(
            apply(&auth_config("digest"), &mut url, &mut headers)
                .err()
                .unwrap_or_default(),
            "digest auth is not yet supported for desktop sends"
        );
        assert_eq!(
            apply(&auth_config("gcp_jwt"), &mut url, &mut headers)
                .err()
                .unwrap_or_default(),
            "gcp_jwt auth is not yet supported for desktop sends"
        );
        assert_eq!(
            apply(&auth_config("hawk"), &mut url, &mut headers)
                .err()
                .unwrap_or_default(),
            "unsupported auth type: hawk"
        );
        let mut noop_headers = Vec::new();
        apply(&auth_config("none"), &mut url, &mut noop_headers)?;
        apply(&auth_config(""), &mut url, &mut noop_headers)?;
        assert_eq!(noop_headers.len(), 0);

        // AWS SigV4 resolves the secret reference from the vault and signs the request.
        state.set_vault_secret(
            "AWS_SECRET_TEST",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned(),
        )?;
        let mut aws = auth_config("aws_sigv4");
        aws.aws_access_key_id = Some("AKIAIOSFODNN7EXAMPLE".to_owned());
        aws.aws_secret_key_ref = Some("AWS_SECRET_TEST".to_owned());
        aws.aws_region = Some("us-east-1".to_owned());
        aws.aws_service = Some("s3".to_owned());
        let mut aws_url = "https://examplebucket.s3.amazonaws.com/test.txt".to_owned();
        let mut aws_headers = Vec::new();
        apply_auth_config(&state, &aws, "GET", &mut aws_url, &mut aws_headers, b"")?;
        assert!(aws_headers.iter().any(|(name, value)| {
            name == "Authorization"
                && value.starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/")
        }));
        assert!(aws_headers.iter().any(|(name, _)| name == "X-Amz-Date"));
        assert!(
            aws_headers
                .iter()
                .any(|(name, _)| name == "X-Amz-Content-Sha256")
        );

        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn auth_fields_are_template_resolved_before_application() -> Result<(), String> {
        let mut auth = auth_config("api_key");
        auth.api_key_name = Some("X-{{ env.NAME }}".to_owned());
        auth.api_key_value = Some("{{ secret.KEY }}".to_owned());
        auth.api_key_in = Some("header".to_owned());
        let render = |input: &str| -> Result<String, String> {
            Ok(input
                .replace("{{ env.NAME }}", "Api-Key")
                .replace("{{ secret.KEY }}", "resolved-secret-value"))
        };
        let resolved = resolve_auth_config(&auth, &render)?;
        assert_eq!(resolved.api_key_name.as_deref(), Some("X-Api-Key"));
        assert_eq!(
            resolved.api_key_value.as_deref(),
            Some("resolved-secret-value")
        );
        assert!(!format!("{resolved:?}").contains("resolved-secret-value"));
        Ok(())
    }

    #[test]
    fn secret_masking_replaces_longest_values_and_encoded_forms() {
        let secrets = vec![
            (
                "API_KEY".to_owned(),
                Zeroizing::new("super-secret-value".to_owned()),
            ),
            ("SHORT".to_owned(), Zeroizing::new("abc".to_owned())),
            (
                "SPECIAL".to_owned(),
                Zeroizing::new("s3cr3t&value/1".to_owned()),
            ),
            ("LONG".to_owned(), Zeroizing::new("abcdef".to_owned())),
            ("PREFIX".to_owned(), Zeroizing::new("abcd".to_owned())),
        ];
        let url =
            "http://example.invalid/?k=super-secret-value&s=abc&p=s3cr3t%26value%2F1&l=abcdef";
        let masked = mask_secrets_in_text(url, &secrets);
        assert_eq!(
            masked,
            "http://example.invalid/?k={{ secret.API_KEY }}&s=abc&p={{ secret.SPECIAL }}&l={{ secret.LONG }}"
        );
        assert!(!masked.contains("super-secret-value"));
        assert!(!masked.contains("s3cr3t"));

        let raw = mask_secrets_in_text("prefix s3cr3t&value/1 suffix", &secrets);
        assert_eq!(raw, "prefix {{ secret.SPECIAL }} suffix");
        assert_eq!(mask_secrets_in_text("abc", &secrets), "abc");
        let extra = [(String::new(), Zeroizing::new("nameless-secret".to_owned()))];
        assert_eq!(
            mask_secrets_in_text("nameless-secret", &extra),
            "nameless-secret"
        );
    }

    #[cfg(unix)]
    #[test]
    fn team_vault_create_rejects_symlinked_radome_dir() -> Result<(), String> {
        use std::os::unix::fs::symlink;

        let (state, spill) = test_state()?;
        let outside = temp_dir("vault-symlink-outside");
        std::fs::create_dir_all(&outside).map_err(|err| err.to_string())?;
        write_file(
            &outside.join("workspace.yaml"),
            b"schema_version: 1\nid: ws_test\nname: test workspace\nai_policy: disabled\n",
        )?;
        let ws = temp_dir("vault-symlink-ws");
        std::fs::create_dir_all(&ws).map_err(|err| err.to_string())?;
        symlink(&outside, ws.join(".radome")).map_err(|err| err.to_string())?;
        state.open_workspace(ws.to_string_lossy().into_owned())?;

        let err = state
            .team_vault_create("symlink passphrase".to_owned())
            .err()
            .unwrap_or_default();
        assert_eq!(err, ".radome directory must not be a symlink");
        assert!(!outside.join("secrets.vault.enc").exists());
        assert_eq!(
            state
                .team_vault_unlock("symlink passphrase".to_owned())
                .err()
                .unwrap_or_default(),
            ".radome directory must not be a symlink"
        );

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&outside);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn team_vault_set_secret_is_atomic_when_save_fails() -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt as _;

        let (state, spill) = test_state()?;
        let ws = temp_dir("vault-atomic-ws");
        open_test_workspace(&state, &ws, "disabled")?;
        state.team_vault_create("atomic passphrase".to_owned())?;
        let radome = ws.join(".radome");
        let vault_path = radome.join("secrets.vault.enc");
        let original = std::fs::read(&vault_path).map_err(|err| err.to_string())?;

        std::fs::set_permissions(&radome, std::fs::Permissions::from_mode(0o555))
            .map_err(|err| err.to_string())?;
        let probe = radome.join(".write-probe");
        let writable = std::fs::write(&probe, b"x").is_ok();
        if writable {
            let _ = std::fs::remove_file(&probe);
        }
        let result = state.team_vault_set_secret("NEW_SECRET", "new-secret-value".to_owned());
        std::fs::set_permissions(&radome, std::fs::Permissions::from_mode(0o755))
            .map_err(|err| err.to_string())?;

        if !writable {
            assert!(
                result.is_err(),
                "expected save failure in read-only .radome, got {result:?}"
            );
            assert!(
                state
                    .team_vault_list()?
                    .iter()
                    .all(|e| e.name != "NEW_SECRET")
            );
            assert!(state.lookup_secret_opt("NEW_SECRET").is_none());
            assert_eq!(
                std::fs::read(&vault_path).map_err(|err| err.to_string())?,
                original
            );
        }

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn team_vault_unlock_rejects_weak_kdf_and_oversized_files() -> Result<(), String> {
        let (state, spill) = test_state()?;
        let ws = temp_dir("vault-kdf-ws");
        open_test_workspace(&state, &ws, "disabled")?;
        let vault_path = ws.join(".radome").join("secrets.vault.enc");

        let pass = Zeroizing::new("pw".to_owned());
        let vault = EncryptedVault::create(
            &pass,
            KdfParams {
                memory_kib: 131_072,
                iterations: 4,
                parallelism: 4,
            },
        )
        .map_err(|err| err.to_string())?;
        vault.save(&vault_path).map_err(|err| err.to_string())?;
        let err = state
            .team_vault_unlock("pw".to_owned())
            .err()
            .unwrap_or_default();
        assert!(
            err.contains("KDF parameters exceed"),
            "unexpected error: {err}"
        );

        let oversized = vec![
            b'x';
            usize::try_from(radome_crypto::MAX_VAULT_FILE_BYTES)
                .map_err(|e| e.to_string())?
                + 1
        ];
        write_file(&vault_path, &oversized)?;
        let err = state
            .team_vault_unlock("pw".to_owned())
            .err()
            .unwrap_or_default();
        assert_eq!(err, "team vault file is too large");

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn auth_secret_candidates_keep_api_key_when_name_already_present() {
        let mut out: Vec<(String, SecretString)> = vec![(
            "AUTH_API_KEY".to_owned(),
            Zeroizing::new("different-value".to_owned()),
        )];
        let mut auth = auth_config("api_key");
        auth.api_key_name = Some("X-Key".to_owned());
        auth.api_key_value = Some("the-api-key-value".to_owned());
        append_auth_secret_candidates(&mut out, &auth);
        assert!(out.iter().any(|(name, value)| {
            name == "AUTH_API_KEY" && value.as_str() == "the-api-key-value"
        }));
        assert!(
            out.iter()
                .any(|(_, value)| value.as_str() == "different-value")
        );
    }

    #[test]
    fn validate_execute_args_rejects_sigv4_multipart_and_unknown_api_key_in() -> Result<(), String>
    {
        let mut args = execute_args(Vec::new(), None);
        args.auth = Some(auth_config("aws_sigv4"));
        args.body_mode = Some("multipart".to_owned());
        let err = validate_execute_args(&args).err().unwrap_or_default();
        assert!(err.contains("AWS SigV4"), "unexpected error: {err}");

        let mut args = execute_args(Vec::new(), None);
        args.auth = Some(auth_config("aws_sigv4"));
        args.multipart_fields = Some(vec![("f".to_owned(), "v".to_owned())]);
        let err = validate_execute_args(&args).err().unwrap_or_default();
        assert!(err.contains("AWS SigV4"), "unexpected error: {err}");

        let mut args = execute_args(Vec::new(), None);
        let mut auth = auth_config("api_key");
        auth.api_key_in = Some("weird".to_owned());
        args.auth = Some(auth);
        let err = validate_execute_args(&args).err().unwrap_or_default();
        assert!(
            err.contains("unsupported apiKeyIn"),
            "unexpected error: {err}"
        );

        let mut args = execute_args(Vec::new(), None);
        let mut auth = auth_config("api_key");
        auth.api_key_in = Some(" Query ".to_owned());
        args.auth = Some(auth);
        validate_execute_args(&args)?;
        Ok(())
    }

    #[test]
    fn import_team_bundle_rejects_malformed_workspace_yaml_before_writes() -> Result<(), String> {
        let (state, spill) = test_state()?;
        let ws = temp_dir("bundle-malformed-ws");
        open_test_workspace(&state, &ws, "disabled")?;
        let existing = ws.join("collections").join("existing.req.yaml");
        write_file(&existing, b"keep: true\n")?;

        let bundle = radome_core::team_bundle::TeamBundle {
            format: radome_core::team_bundle::TEAM_BUNDLE_FORMAT.to_owned(),
            version: radome_core::team_bundle::TEAM_BUNDLE_VERSION,
            exported_at: "2026-12-21T00:00:00Z".to_owned(),
            files: vec![
                radome_core::team_bundle::TeamBundleFile {
                    path: ".radome/workspace.yaml".to_owned(),
                    content: "not: [valid".to_owned(),
                },
                radome_core::team_bundle::TeamBundleFile {
                    path: "collections/from_bundle.yaml".to_owned(),
                    content: "content: from-bundle\n".to_owned(),
                },
            ],
            vault: radome_core::team_bundle::TeamBundleVault::default(),
        };
        let out_dir = temp_dir("bundle-malformed-out");
        let bundle_path = out_dir.join("bad.bundle.json");
        radome_core::team_bundle::write_team_bundle_file(&bundle_path, &bundle)
            .map_err(|err| err.to_string())?;

        let err = state
            .import_team_bundle(ImportTeamBundleArgs {
                input_path: bundle_path.to_string_lossy().into_owned(),
                include_vault: false,
                overwrite_vault: false,
            })
            .err()
            .unwrap_or_default();
        assert!(!err.is_empty(), "malformed workspace.yaml must be rejected");
        assert!(!ws.join("collections").join("from_bundle.yaml").exists());
        assert_eq!(
            std::fs::read_to_string(&existing).map_err(|err| err.to_string())?,
            "keep: true\n"
        );
        let ws_text = std::fs::read_to_string(ws.join(".radome").join("workspace.yaml"))
            .map_err(|err| err.to_string())?;
        assert!(ws_text.contains("ai_policy: disabled"));
        assert!(radome_core::team_bundle::parse_workspace_config_yaml(&ws_text).is_ok());

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&out_dir);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }
}
