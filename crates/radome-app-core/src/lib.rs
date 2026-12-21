//! Core Tauri IPC business logic, DTOs, and security boundaries for Radome desktop.
//!
//! Kept free of `tauri::*` UI/WebKit imports so every handler, validator, URI parser,
//! secret-scrubbing bridge, and protocol adapter can be compiled and unit-tested even
//! in headless Linux environments.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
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
    LoadedWorkspaceRequest, ProtocolKind, RequestSpec, WORKSPACE_META_DIR, WorkspaceAiPolicy,
    WorkspaceConfig, init_workspace_dir, load_workspace_requests, read_yaml,
};
use radome_crypto::{OsKeyringBackend, SecretBackend as _, SecretString};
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
pub const MAX_RAW_PAYLOAD_SERVE_BYTES: u64 = 64 * 1024 * 1024;
pub const DEFAULT_URI_START_LINE: usize = 0;
pub const DEFAULT_URI_COUNT: usize = 100;

const DESKTOP_KEYRING_SCOPE: &str = "radome-desktop";
const MAX_GIT_DIFF_PREVIEW_CHARS: usize = 4_000;
const MAX_GIT_DIFF_FILES: usize = 32;
const MOCK_BIND_MAX_ATTEMPTS: usize = 10;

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
    vault_secrets: RwLock<BTreeMap<String, StoredVaultSecret>>,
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
        f.debug_struct("AppCoreState")
            .field("workspace_open", &workspace_open)
            .field("vault_secret_count", &vault_secret_count)
            .finish_non_exhaustive()
    }
}

impl AppCoreState {
    pub fn new(http_engine: HttpEngine) -> Self {
        Self {
            http_engine,
            executions: RwLock::new(ExecutionStore::new()),
            workspace_root: RwLock::new(None),
            vault_secrets: RwLock::new(BTreeMap::new()),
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
        Ok(guard
            .iter()
            .map(|(name, entry)| (name.clone(), entry.value.clone()))
            .collect())
    }

    fn lookup_secret_opt(&self, key: &str) -> Option<SecretString> {
        if let Ok(guard) = self.vault_secrets.read()
            && let Some(entry) = guard.get(key)
        {
            return Some(entry.value.clone());
        }
        self.keyring
            .get_secret(DESKTOP_KEYRING_SCOPE, key)
            .ok()
            .flatten()
    }

    fn store_execution(
        &self,
        result: HttpExecutionResult,
        detailed_timing: Option<&DetailedTimingBreakdown>,
    ) -> Result<ExecutionSummaryDto, String> {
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

        let mut url = args.url.clone();
        let mut headers = args.headers.clone();

        // Build typed request body first so AWS SigV4 can hash body bytes if needed.
        let (raw_body_for_signing, typed_body) = build_request_body(&args)?;

        if let Some(auth) = &args.auth {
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

        let input = HttpRequestInput {
            method: args.method,
            url,
            headers,
            body: if typed_body.is_some() {
                None
            } else {
                args.body.map(String::into_bytes)
            },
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
            .map_err(|err| err.to_string())?;

        self.store_execution(detailed.result, Some(&detailed.detailed_timing))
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

    pub fn init_workspace(&self, path: String, name: &str) -> Result<String, String> {
        let root = PathBuf::from(&path);
        let cfg = init_workspace_dir(&root, name).map_err(|err| err.to_string())?;
        if let Ok(mut guard) = self.workspace_root.write() {
            *guard = Some(root);
        }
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
        if let Ok(mut guard) = self.workspace_root.write() {
            *guard = Some(root);
        }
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
            if let Ok(mut guard) = self.workspace_root.write() {
                *guard = Some(root.to_path_buf());
            }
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
        let parsed_url = Url::parse(endpoint).map_err(|err| err.to_string())?;
        let known_secrets = self.known_secrets()?;
        let scrubber = SecretScrubber::new(known_secrets);
        let sanitized = scrubber
            .scrub(policy, &parsed_url, model, raw_prompt)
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
            .scrub(args.policy, &parsed_url, args.model.clone(), &prompt_body)
            .map_err(|err| err.to_string())?;

        let api_key = resolve_ai_provider_api_key(self, args.provider);
        let provider_cfg =
            HttpAiProviderConfig::new(args.provider, parsed_url, api_key, args.policy);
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
}

/// Standalone multi-protocol / script / tool handlers that do not require `AppCoreState`.
pub async fn execute_grpc_request_standalone(
    args: GrpcRequestArgsDto,
) -> Result<GrpcExecutionResultDto, String> {
    let proto_trimmed = args.proto_path.trim();
    if proto_trimmed.is_empty() {
        return Err("protoPath is required to compile gRPC service descriptors".to_owned());
    }
    let schema = if proto_trimmed.contains("syntax") || proto_trimmed.contains("service ") {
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
            .field("aws_secret_key_ref", &self.aws_secret_key_ref)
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

#[derive(Debug, Deserialize)]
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
            | "image/bmp" | "image/x-icon" | "application/pdf" | "audio/mpeg" | "audio/ogg"
            | "audio/wav" | "video/mp4" | "video/webm" | "application/json" | "text/plain"),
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

fn build_request_body(args: &ExecuteHttpArgs) -> Result<(Vec<u8>, Option<HttpBody>), String> {
    match args.body_mode.as_deref() {
        Some("multipart") => {
            let fields = args.multipart_fields.clone().unwrap_or_default();
            let parts: Vec<MultipartPart> = fields
                .into_iter()
                .map(|(name, value)| MultipartPart {
                    name,
                    file_name: None,
                    content_type: None,
                    data: value.into_bytes(),
                })
                .collect();
            Ok((Vec::new(), Some(HttpBody::Multipart { parts })))
        }
        Some("binary") => {
            let path_str = args
                .binary_file_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "binaryFilePath is required for binary body mode".to_owned())?;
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
            Ok((
                bytes.clone(),
                Some(HttpBody::Binary {
                    bytes,
                    content_type: None,
                }),
            ))
        }
        _ => {
            let raw = args
                .body
                .as_ref()
                .map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((raw, None))
        }
    }
}

fn apply_auth_config(
    state: &AppCoreState,
    auth: &AuthConfigDto,
    method: &str,
    url: &mut String,
    headers: &mut Vec<(String, String)>,
    body_bytes: &[u8],
) -> Result<(), String> {
    match auth.auth_type.as_str() {
        "bearer" | "oauth2_pkce" => {
            if let Some(tok) = auth.token.as_deref().filter(|s| !s.is_empty()) {
                let secret = Zeroizing::new(tok.to_owned());
                let header_val = bearer_header_value(&secret);
                set_or_replace_header(headers, "Authorization", header_val.as_str());
            }
            Ok(())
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
            let location = match auth.api_key_in.as_deref() {
                Some("query") => ApiKeyLocation::Query,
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
        _ => Ok(()),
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
        }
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
        let engine = HttpEngine::new(dir.clone()).map_err(|err| err.to_string())?;
        let state = AppCoreState::new(engine);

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
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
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
            aws_secret_key_ref: Some("AWS_SECRET".to_owned()),
            aws_region: None,
            aws_service: None,
        };
        let dbg = format!("{dto:?}");
        assert!(!dbg.contains("super-secret-bearer-token"));
        assert!(!dbg.contains("super-secret-password"));
        assert!(!dbg.contains("super-secret-api-key"));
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
        let err = build_request_body(&args).err().unwrap_or_default();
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
}
