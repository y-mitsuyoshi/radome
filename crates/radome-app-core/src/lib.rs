//! Core Tauri IPC business logic, DTOs, and security boundaries for Radome desktop.
//!
//! Kept free of `tauri::*` UI/WebKit imports so every handler, validator, URI parser,
//! secret-scrubbing bridge, and protocol adapter can be compiled and unit-tested even
//! in headless Linux environments.

pub mod export_ops;
pub mod media;
pub mod migration;
pub mod vault_team;
pub mod workspace_ops;
pub mod workspace_registry;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant};

pub use export_ops::{ExportWorkspaceDto, OpenApiCollectionSyncDto};
pub use media::{
    PAYLOAD_SVG_CSP_HEADER, decode_base64_bounded, detect_mime_type,
    payload_security_headers_for_content_type, safe_raw_content_type,
};
pub use migration::{
    MigrationApplyResult, MigrationEnvironmentPreviewDto, MigrationPreviewDto,
    MigrationRequestPreviewDto, MigrationSecretPreviewDto, import_format_label,
    parse_import_format_str, preview_migration_standalone,
};
pub use vault_team::{TeamBundleExportDto, TeamBundleImportResult, TeamPolicyDto, VaultStatusDto};
pub use workspace_ops::{
    ChainRuleDto, CollectionRunCaseDto, CollectionRunReportDto, CookieEntryDto, EnvironmentFileDto,
    FolderAuthConfigDto, GraphqlSpecDto, GrpcSpecDto, HeaderItemDto, InheritedFolderInfoDto,
    McpSpecDto, PersistedMultipartFieldDto, RequestAssertionDto, RequestAuthDto,
    RequestSettingsDto, ResolvedPreviewDto, ResolvedVariableInfoDto, RunCollectionOptionsDto,
    SaveFolderMetaArgsDto, SaveResponseExampleInputDto, SaveWorkspaceRequestSpecDto,
    SavedResponseExampleDto, SseSpecDto, UpdateWorkspaceConfigArgsDto, WebsocketSpecDto,
};
pub use workspace_registry::{
    WorkspaceEntryDto, WorkspaceListDto, default_global_env_path, default_workspace_registry_path,
};

use radome_ai::{
    AiProvider as _, AiWorkflowKind, HttpAiProvider, HttpAiProviderConfig, ProviderKind,
    SecretScrubber, build_workflow_prompt, to_schema_only_json,
};
use radome_auth::{
    ApiKeyConfig, ApiKeyInjection, ApiKeyLocation, AwsSigV4Credentials, DigestCredentials,
    GCP_DEFAULT_TOKEN_URI, GcpServiceAccountConfig, HawkAlgorithm, HawkCredentials,
    HawkRequestParams, HostTlsConfig, OAuth2AuthCodeConfig, apply_api_key_to_url,
    basic_header_value, bearer_header_value, build_api_key_injection, build_digest_authorization,
    build_gcp_jwt_signing_input, build_hawk_authorization, build_oauth2_authorize_url,
    compute_hawk_payload_hash, generate_pkce_s256, parse_digest_challenge, sign_aws_sigv4,
    sign_jwt_hs256,
};
use radome_compat::{ImportFormat, import_collection};
use radome_core::cookies::CookieJar;
use radome_core::{
    FolderAuthConfig, RequestSpec, TemplateContext, WORKSPACE_META_DIR, WorkspaceAiPolicy,
    WorkspaceConfig, WorkspaceTemplate, init_workspace_dir, init_workspace_dir_with_template,
    read_yaml, resolve_folder_inheritance, write_yaml_lf,
};
use radome_crypto::{OsKeyringBackend, SecretBackend as _, SecretString, fill_random_bytes};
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

pub(crate) struct StoredVaultSecret {
    pub(crate) value: SecretString,
    pub(crate) updated_at: String,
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

fn normalize_workspace_root(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("workspace path cannot be empty".to_owned());
    }
    let absolute =
        std::path::absolute(Path::new(trimmed)).unwrap_or_else(|_| PathBuf::from(trimmed));
    Ok(PathBuf::from(
        crate::workspace_registry::workspace_path_string(&absolute),
    ))
}

fn normalized_workspace_name(name: &str) -> &str {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        "Radome Workspace"
    } else {
        trimmed
    }
}

/// Shared application core state managed by Tauri or `radome-server`.
pub struct AppCoreState {
    pub(crate) http_engine: HttpEngine,
    executions: RwLock<ExecutionStore>,
    pub(crate) workspace_root: RwLock<Option<PathBuf>>,
    pub(crate) workspace_ai_policy: RwLock<WorkspaceAiPolicy>,
    pub(crate) workspace_registry_path: RwLock<Option<PathBuf>>,
    pub(crate) global_env_path: RwLock<Option<PathBuf>>,
    pub(crate) global_variables_mem: RwLock<BTreeMap<String, String>>,
    pub(crate) vault_secrets: RwLock<BTreeMap<String, StoredVaultSecret>>,
    pub(crate) unlocked_vault: RwLock<Option<vault_team::UnlockedVaultSlot>>,
    pub(crate) cookie_jar: RwLock<CookieJar>,
    pub(crate) chain_responses: RwLock<BTreeMap<String, serde_json::Value>>,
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
        let vault_unlocked = self
            .unlocked_vault
            .read()
            .is_ok_and(|guard| guard.is_some());
        let cookie_count = self.cookie_jar.read().ok().map_or(0, |g| g.len());
        f.debug_struct("AppCoreState")
            .field("workspace_open", &workspace_open)
            .field("vault_secret_count", &vault_secret_count)
            .field("vault_unlocked", &vault_unlocked)
            .field("cookie_count", &cookie_count)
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
            workspace_registry_path: RwLock::new(None),
            global_env_path: RwLock::new(None),
            global_variables_mem: RwLock::new(BTreeMap::new()),
            vault_secrets: RwLock::new(BTreeMap::new()),
            unlocked_vault: RwLock::new(None),
            cookie_jar: RwLock::new(CookieJar::default()),
            chain_responses: RwLock::new(BTreeMap::new()),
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

    pub(crate) fn lookup_secret_opt(&self, key: &str) -> Option<SecretString> {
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

        // Cache JSON response bodies (<= 1 MiB) for downstream `{{ chain(...) }}` expressions.
        if let PayloadStorage::Inline { bytes } = &result.payload
            && bytes.len() <= 1024 * 1024
            && let Ok(parsed_json) = serde_json::from_slice::<serde_json::Value>(bytes)
            && let Ok(mut chain_guard) = self.chain_responses.write()
        {
            chain_guard.insert(execution_id.clone(), parsed_json.clone());
            chain_guard.insert("last".to_owned(), parsed_json);
        }

        let summary = ExecutionSummaryDto {
            execution_id: execution_id.clone(),
            status: result.status,
            final_url: result.final_url.clone(),
            headers: result.headers.clone(),
            sent_headers: result.sent_headers.clone(),
            redirect_hops: result
                .redirect_hops
                .iter()
                .map(|hop| RedirectHopDto {
                    from_url: hop.from_url.clone(),
                    to_url: hop.to_url.clone(),
                    status: hop.status,
                    stripped_headers: hop.stripped_headers.clone(),
                })
                .collect(),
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

    #[allow(clippy::too_many_lines)]
    pub async fn execute_http_request(
        &self,
        args: ExecuteHttpArgs,
    ) -> Result<ExecutionSummaryDto, String> {
        validate_execute_args(&args)?;

        let folder_ref = args
            .relative_path
            .as_deref()
            .or(args.folder_path.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let folder_inheritance = if let Some(rel) = folder_ref
            && let Some(root) = self
                .workspace_root
                .read()
                .ok()
                .and_then(|guard| guard.clone())
        {
            resolve_folder_inheritance(&root, rel).ok()
        } else {
            None
        };

        let (tctx, _is_prod) = self.build_template_context_for_folder(
            args.env_name.as_deref(),
            folder_inheritance.as_ref().map(|fi| &fi.variables),
            args.env_overrides.as_ref(),
        )?;

        let mut url = self.expand_template_str(&tctx, &args.url)?;

        // Merge inherited enabled folder headers underneath request headers (request wins).
        let mut merged_raw_headers: Vec<(String, String)> = Vec::new();
        if let Some(fi) = &folder_inheritance {
            for h in fi.headers.iter().filter(|h| h.enabled) {
                set_or_replace_header(&mut merged_raw_headers, &h.name, &h.value);
            }
        }
        for (k, v) in &args.headers {
            if let Some(existing) = merged_raw_headers
                .iter_mut()
                .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
            {
                v.clone_into(&mut existing.1);
            } else {
                merged_raw_headers.push((k.clone(), v.clone()));
            }
        }

        let mut headers = Vec::with_capacity(merged_raw_headers.len());
        for (k, v) in &merged_raw_headers {
            headers.push((
                self.expand_template_str(&tctx, k)?,
                self.expand_template_str(&tctx, v)?,
            ));
        }

        let expanded_body_str = match &args.body {
            Some(raw) => Some(self.expand_template_str(&tctx, raw)?),
            None => None,
        };

        // Build typed request body first so AWS SigV4 / Hawk can hash body bytes if needed.
        let (raw_body_for_signing, typed_body, default_ct) =
            build_request_body(self, &tctx, &args, expanded_body_str.as_deref())?;

        if let Some(ct) = default_ct
            && !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        {
            headers.push(("Content-Type".to_owned(), ct));
        }

        let use_cookies = args.use_cookie_jar.unwrap_or(true);
        if use_cookies {
            self.apply_cookies_to_request(&url, &mut headers);
        }

        // `None`, empty, or `"inherit"` inherits folder auth; explicit `"none"` disables auth.
        let (request_inherits_auth, request_explicit_none) = match &args.auth {
            None => (true, false),
            Some(a) => {
                let kind = a.auth_type.trim();
                if kind.is_empty() || kind.eq_ignore_ascii_case("inherit") {
                    (true, false)
                } else if kind.eq_ignore_ascii_case("none") {
                    (false, true)
                } else {
                    (false, false)
                }
            }
        };
        let folder_auth_dto: Option<AuthConfigDto> = if request_inherits_auth {
            folder_inheritance
                .as_ref()
                .and_then(|fi| fi.auth.as_ref())
                .and_then(folder_auth_to_auth_config_dto)
        } else {
            None
        };
        let effective_raw_auth: Option<&AuthConfigDto> = if request_inherits_auth {
            folder_auth_dto.as_ref()
        } else if request_explicit_none {
            None
        } else {
            args.auth.as_ref()
        };

        let expanded_auth = match effective_raw_auth {
            Some(auth) => Some(expand_auth_config(self, &tctx, auth)?),
            None => None,
        };

        let is_digest = expanded_auth
            .as_ref()
            .is_some_and(|a| a.auth_type.eq_ignore_ascii_case("digest"));

        if let Some(auth) = &expanded_auth
            && !is_digest
        {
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

        let max_redirects = args
            .max_redirects
            .unwrap_or(radome_protocols::DEFAULT_MAX_REDIRECTS);

        let input = HttpRequestInput {
            method: args.method.clone(),
            url: url.clone(),
            headers: headers.clone(),
            body: if typed_body.is_some() {
                None
            } else {
                expanded_body_str.as_ref().map(|s| s.as_bytes().to_vec())
            },
            max_redirects,
        };

        let options = HttpExecutionOptions {
            body: typed_body.clone(),
            tls_configs: tls_configs.clone(),
            proxy: proxy.clone(),
            measure_connection_timing: true,
            follow_redirects: args.follow_redirects,
            max_redirects: args.max_redirects,
            timeout_ms: args.timeout_ms,
        };

        let mut detailed = self
            .http_engine
            .execute_detailed(&input, &options)
            .await
            .map_err(|err| err.to_string())?;

        // RFC 7616 Digest Auth: on 401 with `WWW-Authenticate: Digest ...`, verify same-origin
        // before computing the SHA-256 Digest response and retrying once directly against `final_url`.
        if is_digest
            && detailed.result.status == 401
            && let Some(auth) = &expanded_auth
            && let Some((_, www_auth)) = detailed.result.headers.iter().find(|(k, v)| {
                k.eq_ignore_ascii_case("www-authenticate")
                    && v.trim_start()
                        .get(..6)
                        .is_some_and(|p| p.eq_ignore_ascii_case("digest"))
            })
        {
            let orig_url = Url::parse(&url).map_err(|err| err.to_string())?;
            let final_url_str = detailed.result.final_url.clone();
            let final_url = Url::parse(&final_url_str).map_err(|err| err.to_string())?;
            if is_same_origin(&orig_url, &final_url) {
                let challenge = parse_digest_challenge(www_auth).map_err(|err| err.to_string())?;
                let request_uri = match final_url.query() {
                    Some(q) => format!("{}?{q}", final_url.path()),
                    None => final_url.path().to_owned(),
                };
                let creds = DigestCredentials {
                    username: auth.username.clone().unwrap_or_default(),
                    password: Zeroizing::new(auth.password.clone().unwrap_or_default()),
                };
                let digest_header = build_digest_authorization(
                    &challenge,
                    &creds,
                    &args.method,
                    &request_uri,
                    None,
                    1,
                )
                .map_err(|err| err.to_string())?;

                let mut retry_headers = headers;
                set_or_replace_header(&mut retry_headers, "Authorization", digest_header.as_str());
                let retry_input = HttpRequestInput {
                    method: args.method,
                    url: final_url_str,
                    headers: retry_headers,
                    body: if typed_body.is_some() {
                        None
                    } else {
                        expanded_body_str.map(String::into_bytes)
                    },
                    max_redirects: 0,
                };
                let retry_options = HttpExecutionOptions {
                    body: typed_body,
                    tls_configs,
                    proxy,
                    measure_connection_timing: true,
                    follow_redirects: Some(false),
                    max_redirects: Some(0),
                    timeout_ms: args.timeout_ms,
                };
                // Clean up spilled payload from the 401 challenge response before replacing.
                remove_evicted_spill_file(Some(detailed.result));
                detailed = self
                    .http_engine
                    .execute_detailed(&retry_input, &retry_options)
                    .await
                    .map_err(|err| err.to_string())?;
            }
        }

        if use_cookies {
            self.capture_response_cookies(&detailed.result.final_url, &detailed.result.headers);
        }

        self.store_execution(detailed.result, Some(&detailed.detailed_timing))
    }

    #[allow(clippy::too_many_lines)]
    pub async fn oauth2_fetch_token(
        &self,
        args: OAuth2FetchArgs,
    ) -> Result<OAuth2TokenDto, String> {
        let (tctx, _) = self.build_template_context(None, None)?;
        let grant = args.grant_type.trim().to_ascii_lowercase();
        let client_id = self.expand_template_str(&tctx, &args.client_id)?;
        let client_secret = match &args.client_secret {
            Some(s) if !s.trim().is_empty() => Some(self.expand_template_secret(&tctx, s)?),
            _ => None,
        };
        let scope = match &args.scope {
            Some(s) if !s.trim().is_empty() => Some(self.expand_template_str(&tctx, s)?),
            _ => None,
        };

        // PKCE authorize URL generation mode (no network roundtrip required).
        if grant == "pkce_authorize_url"
            || (grant == "authorization_code"
                && args.code.as_deref().is_none_or(|c| c.trim().is_empty()))
        {
            let auth_url_raw = args
                .auth_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "authUrl is required to build a PKCE authorization URL".to_owned()
                })?;
            let auth_url = self.expand_template_str(&tctx, auth_url_raw)?;
            let redirect_uri = args
                .redirect_uri
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "http://127.0.0.1:8787/callback".to_owned());
            let state = args
                .state
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("st_{}", Ulid::new()));
            let pkce = generate_pkce_s256();
            let url = build_oauth2_authorize_url(
                &OAuth2AuthCodeConfig {
                    auth_url,
                    client_id,
                    redirect_uri,
                    scope: scope.clone(),
                    state: state.clone(),
                },
                &pkce,
            )
            .map_err(|err| err.to_string())?;
            return Ok(OAuth2TokenDto {
                access_token: String::new(),
                token_type: "Bearer".to_owned(),
                expires_in: None,
                refresh_token: None,
                scope,
                authorize_url: Some(url.to_string()),
                code_verifier: Some(pkce.verifier.as_str().to_owned()),
                state: Some(state),
            });
        }

        let token_url = self.expand_template_str(&tctx, args.token_url.trim())?;
        let parsed_token_url =
            Url::parse(&token_url).map_err(|err| format!("invalid OAuth2 tokenUrl: {err}"))?;
        if !matches!(parsed_token_url.scheme(), "http" | "https") {
            return Err(format!(
                "unsupported OAuth2 tokenUrl scheme `{}`",
                parsed_token_url.scheme()
            ));
        }

        let mut form_pairs: Vec<(String, String)> = Vec::new();
        match grant.as_str() {
            "client_credentials" => {
                form_pairs.push(("grant_type".to_owned(), "client_credentials".to_owned()));
                form_pairs.push(("client_id".to_owned(), client_id));
                if let Some(sec) = &client_secret {
                    form_pairs.push(("client_secret".to_owned(), sec.as_str().to_owned()));
                }
                if let Some(sc) = &scope {
                    form_pairs.push(("scope".to_owned(), sc.clone()));
                }
                if let Some(aud) = args
                    .audience
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    form_pairs.push(("audience".to_owned(), self.expand_template_str(&tctx, aud)?));
                }
            }
            "refresh_token" => {
                let rt = args
                    .refresh_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "refreshToken is required for refresh_token grant".to_owned())?;
                let rt_exp = self.expand_template_secret(&tctx, rt)?;
                form_pairs.push(("grant_type".to_owned(), "refresh_token".to_owned()));
                form_pairs.push(("refresh_token".to_owned(), rt_exp.as_str().to_owned()));
                form_pairs.push(("client_id".to_owned(), client_id));
                if let Some(sec) = &client_secret {
                    form_pairs.push(("client_secret".to_owned(), sec.as_str().to_owned()));
                }
                if let Some(sc) = &scope {
                    form_pairs.push(("scope".to_owned(), sc.clone()));
                }
            }
            "authorization_code" => {
                let code = args
                    .code
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "code is required for authorization_code exchange".to_owned())?;
                let redirect_uri = args
                    .redirect_uri
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        "redirectUri is required for authorization_code exchange".to_owned()
                    })?;
                form_pairs.push(("grant_type".to_owned(), "authorization_code".to_owned()));
                form_pairs.push(("code".to_owned(), code.to_owned()));
                form_pairs.push(("redirect_uri".to_owned(), redirect_uri.to_owned()));
                form_pairs.push(("client_id".to_owned(), client_id));
                if let Some(verifier) = args
                    .code_verifier
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    form_pairs.push(("code_verifier".to_owned(), verifier.to_owned()));
                }
                if let Some(sec) = &client_secret {
                    form_pairs.push(("client_secret".to_owned(), sec.as_str().to_owned()));
                }
            }
            other => {
                return Err(format!("unsupported OAuth2 grantType `{other}`"));
            }
        }

        let body_str = {
            let mut serializer = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in &form_pairs {
                serializer.append_pair(k, v);
            }
            Zeroizing::new(serializer.finish())
        };

        let input = HttpRequestInput {
            method: "POST".to_owned(),
            url: token_url,
            headers: vec![
                ("Accept".to_owned(), "application/json".to_owned()),
                (
                    "Content-Type".to_owned(),
                    "application/x-www-form-urlencoded".to_owned(),
                ),
            ],
            body: Some(body_str.as_bytes().to_vec()),
            max_redirects: 0,
        };
        let result = self
            .http_engine
            .execute(&input)
            .await
            .map_err(|err| format!("OAuth2 token request failed: {err}"))?;
        let raw_bytes = match &result.payload {
            PayloadStorage::Inline { bytes } => bytes.clone(),
            PayloadStorage::SpilledFile { path, .. } => {
                let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
                let _ = std::fs::remove_file(path);
                bytes
            }
        };
        let parsed: serde_json::Value = serde_json::from_slice(&raw_bytes).map_err(|err| {
            format!(
                "invalid JSON from OAuth2 token endpoint (HTTP {}): {err}",
                result.status
            )
        })?;

        if result.status >= 400 {
            let err_code = parsed
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("oauth2_error");
            let err_desc = parsed
                .get("error_description")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            return Err(if err_desc.is_empty() {
                format!(
                    "OAuth2 provider error `{err_code}` (HTTP {})",
                    result.status
                )
            } else {
                format!("OAuth2 provider error `{err_code}`: {err_desc}")
            });
        }

        let access_token = parsed
            .get("access_token")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "OAuth2 response missing `access_token`".to_owned())?
            .to_owned();
        let token_type = parsed
            .get("token_type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Bearer")
            .to_owned();
        let expires_in = parsed.get("expires_in").and_then(serde_json::Value::as_u64);
        let refresh_token = parsed
            .get("refresh_token")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| args.refresh_token.clone().filter(|s| !s.trim().is_empty()));
        let resp_scope = parsed
            .get("scope")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned)
            .or(scope);

        Ok(OAuth2TokenDto {
            access_token,
            token_type,
            expires_in,
            refresh_token,
            scope: resp_scope,
            authorize_url: None,
            code_verifier: None,
            state: None,
        })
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
            .map_err(map_protocol_range_error)
    }

    pub fn read_raw_slice(
        &self,
        execution_id: &str,
        offset: u64,
        length: usize,
    ) -> Result<Vec<u8>, PayloadUriError> {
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
        result
            .read_byte_range(offset, length)
            .map_err(map_protocol_range_error)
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

    fn set_workspace_state(&self, root: &Path, ai_policy: WorkspaceAiPolicy) -> Result<(), String> {
        {
            let mut policy_guard = self
                .workspace_ai_policy
                .write()
                .map_err(|_| "failed to acquire workspace AI policy lock".to_owned())?;
            let mut root_guard = self
                .workspace_root
                .write()
                .map_err(|_| "failed to acquire workspace lock".to_owned())?;
            if let Ok(mut vault_guard) = self.unlocked_vault.write() {
                *vault_guard = None;
            }
            *root_guard = Some(root.to_path_buf());
            *policy_guard = ai_policy;
        }
        self.record_workspace_opened(root);
        Ok(())
    }

    pub(crate) fn stored_ai_policy(&self) -> Result<WorkspaceAiPolicy, String> {
        let guard = self
            .workspace_ai_policy
            .read()
            .map_err(|_| "failed to acquire workspace AI policy lock".to_owned())?;
        Ok(*guard)
    }

    // Public workspace API keeps owned String paths from IPC callers; input is normalized before use.
    #[allow(clippy::needless_pass_by_value)]
    pub fn init_workspace(&self, path: String, name: &str) -> Result<String, String> {
        self.init_workspace_with_template(path, name, None)
    }

    // Public workspace API keeps owned String paths from IPC callers; input is normalized before use.
    #[allow(clippy::needless_pass_by_value)]
    pub fn init_workspace_with_template(
        &self,
        path: String,
        name: &str,
        template: Option<&str>,
    ) -> Result<String, String> {
        let root = normalize_workspace_root(&path)?;
        let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
        if ws_file.exists() {
            return Err(format!(
                "a Radome workspace already exists at `{}`; open it instead",
                root.display()
            ));
        }
        let parsed_template = match template {
            Some(raw) => WorkspaceTemplate::parse(raw).map_err(|err| err.to_string())?,
            None => WorkspaceTemplate::Empty,
        };
        let cfg = init_workspace_dir_with_template(
            &root,
            normalized_workspace_name(name),
            parsed_template,
        )
        .map_err(|err| err.to_string())?;
        self.set_workspace_state(&root, cfg.ai_policy)?;
        let dto = WorkspaceConfigDto {
            schema_version: cfg.schema_version,
            id: cfg.id,
            name: cfg.name,
            ai_policy: cfg.ai_policy,
            description: cfg.description,
            path: Some(crate::workspace_registry::workspace_path_string(&root)),
        };
        serde_json::to_string(&dto).map_err(|err| err.to_string())
    }

    pub fn update_workspace_config(
        &self,
        args: UpdateWorkspaceConfigArgsDto,
    ) -> Result<WorkspaceConfigDto, String> {
        let root = self.require_workspace_root()?;
        let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
        let mut cfg: WorkspaceConfig = read_yaml(&ws_file).map_err(|err| err.to_string())?;

        if let Some(new_name) = args.name {
            let trimmed = new_name.trim();
            if trimmed.is_empty() {
                return Err("workspace name must not be empty".to_owned());
            }
            trimmed.clone_into(&mut cfg.name);
        }
        if let Some(policy) = args.ai_policy {
            cfg.ai_policy = policy;
        }
        if let Some(desc) = args.description {
            let trimmed = desc.trim();
            cfg.description = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            };
        }

        write_yaml_lf(&ws_file, &cfg).map_err(|err| err.to_string())?;
        if let Ok(mut policy_guard) = self.workspace_ai_policy.write() {
            *policy_guard = cfg.ai_policy;
        }
        self.record_workspace_opened(&root);

        Ok(WorkspaceConfigDto {
            schema_version: cfg.schema_version,
            id: cfg.id,
            name: cfg.name,
            ai_policy: cfg.ai_policy,
            description: cfg.description,
            path: Some(crate::workspace_registry::workspace_path_string(&root)),
        })
    }

    // Public workspace API keeps owned String paths from IPC callers; input is normalized before use.
    #[allow(clippy::needless_pass_by_value)]
    pub fn open_workspace(&self, path: String) -> Result<WorkspaceConfigDto, String> {
        let root = normalize_workspace_root(&path)?;
        let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
        let cfg: WorkspaceConfig = read_yaml(&ws_file).map_err(|err| err.to_string())?;
        self.set_workspace_state(&root, cfg.ai_policy)?;
        Ok(WorkspaceConfigDto {
            schema_version: cfg.schema_version,
            id: cfg.id,
            name: cfg.name,
            ai_policy: cfg.ai_policy,
            description: cfg.description,
            path: Some(crate::workspace_registry::workspace_path_string(&root)),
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
        let raw = path.as_ref().to_string_lossy();
        let root = normalize_workspace_root(&raw)?;
        let ws_file = root.join(WORKSPACE_META_DIR).join("workspace.yaml");
        if ws_file.is_file() {
            self.open_workspace(root.to_string_lossy().into_owned())
        } else {
            let cfg = init_workspace_dir(&root, normalized_workspace_name(default_name))
                .map_err(|err| err.to_string())?;
            self.set_workspace_state(&root, cfg.ai_policy)?;
            Ok(WorkspaceConfigDto {
                schema_version: cfg.schema_version,
                id: cfg.id,
                name: cfg.name,
                ai_policy: cfg.ai_policy,
                description: cfg.description,
                path: Some(crate::workspace_registry::workspace_path_string(&root)),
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
        workspace_ops::build_full_collection_tree(&root)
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
        self.persist_secret_to_unlocked_vault(&trimmed, &secret)?;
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
        self.delete_secret_from_unlocked_vault(name)?;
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
        let (tctx, _) =
            self.build_template_context(args.env_name.as_deref(), args.env_overrides.as_ref())?;
        let endpoint = self.expand_template_str(&tctx, &args.endpoint)?;
        let query = self.expand_template_str(&tctx, &args.query)?;
        let variables_raw = self.expand_template_str(&tctx, &args.variables_json)?;
        let operation_name = match &args.operation_name {
            Some(op) => Some(self.expand_template_str(&tctx, op)?),
            None => None,
        };

        let variables: Option<serde_json::Value> = if variables_raw.trim().is_empty() {
            None
        } else {
            Some(
                serde_json::from_str(&variables_raw)
                    .map_err(|err| format!("invalid GraphQL variables JSON: {err}"))?,
            )
        };
        let payload = build_graphql_payload(&query, variables.as_ref(), operation_name.as_deref());
        let mut headers = Vec::with_capacity(args.headers.len() + 1);
        for (k, v) in &args.headers {
            headers.push((
                self.expand_template_str(&tctx, k)?,
                self.expand_template_str(&tctx, v)?,
            ));
        }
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
            url: endpoint,
            headers,
            body: Some(body_bytes),
            max_redirects: radome_protocols::DEFAULT_MAX_REDIRECTS,
        };
        let options = HttpExecutionOptions {
            body: None,
            tls_configs: Vec::new(),
            proxy: None,
            measure_connection_timing: true,
            follow_redirects: None,
            max_redirects: None,
            timeout_ms: None,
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
        let (tctx, _) = self.build_template_context(None, None)?;
        let expanded = self.expand_template_str(&tctx, &endpoint)?;
        let summary = fetch_graphql_introspection(&self.http_engine, &expanded, &[])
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
        let (tctx, _) = self.build_template_context(None, None)?;
        let expanded_url = self.expand_template_str(&tctx, &url)?;
        let client = WsClient::connect(&expanded_url, &[])
            .await
            .map_err(|err| err.to_string())?;
        let mut guard = self.ws_client.lock().await;
        *guard = Some(client);
        Ok(WsMessageItemDto {
            id: format!("ws_{}", Ulid::new()),
            direction: "system".to_owned(),
            timestamp: now_rfc3339(),
            payload: format!("Connected to {expanded_url}"),
            format: "text".to_owned(),
        })
    }

    pub async fn ws_send(
        &self,
        payload: String,
        format: String,
    ) -> Result<Vec<WsMessageItemDto>, String> {
        let (tctx, _) = self.build_template_context(None, None)?;
        let expanded_payload = if format.eq_ignore_ascii_case("binary") {
            payload
        } else {
            self.expand_template_str(&tctx, &payload)?
        };
        let mut guard = self.ws_client.lock().await;
        let Some(client) = guard.as_mut() else {
            return Err("WebSocket is not connected".to_owned());
        };
        let sent = if format.eq_ignore_ascii_case("binary") {
            client
                .send_binary(expanded_payload.into_bytes())
                .await
                .map_err(|err| err.to_string())?
        } else {
            client
                .send_text(expanded_payload)
                .await
                .map_err(|err| err.to_string())?
        };
        let mut items = vec![ws_record_to_dto(&sent)];
        if let Ok(Some(reply)) = client.recv_frame_timeout(Duration::from_millis(500)).await {
            items.push(ws_record_to_dto(&reply));
        }
        Ok(items)
    }

    pub async fn sse_connect(&self, url: String) -> Result<Vec<SseEventItemDto>, String> {
        let (tctx, _) = self.build_template_context(None, None)?;
        let expanded_url = self.expand_template_str(&tctx, &url)?;
        sse_connect_standalone(expanded_url).await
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

    pub fn export_workspace_collection(
        &self,
        format: &str,
        mask_secrets: bool,
    ) -> Result<ExportWorkspaceDto, String> {
        let root = self.require_workspace_root()?;
        export_ops::export_workspace_collection(&root, format, mask_secrets)
    }

    pub fn generate_collection_from_openapi(
        &self,
        spec_yaml: &str,
        target_folder: Option<&str>,
    ) -> Result<OpenApiCollectionSyncDto, String> {
        let root = self.require_workspace_root()?;
        export_ops::generate_collection_from_openapi(&root, spec_yaml, target_folder)
    }

    pub fn generate_openapi_from_workspace(
        &self,
        title: Option<&str>,
        version: Option<&str>,
    ) -> Result<String, String> {
        let root = self.require_workspace_root()?;
        export_ops::generate_openapi_from_workspace(&root, title, version)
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
    let trimmed_fmt = format.trim().to_ascii_lowercase();
    let specs = if trimmed_fmt == "insomnia" {
        import_collection(ImportFormat::InsomniaV5, raw_content)
            .or_else(|_| import_collection(ImportFormat::InsomniaV4, raw_content))
            .map_err(|err| err.to_string())?
    } else {
        let parsed_fmt = parse_import_format_str(&format)?;
        if parsed_fmt == ImportFormat::PostmanEnvironment {
            warnings.push(
                "Postman Environment contains variables only; use Migration Wizard to import environments."
                    .to_owned(),
            );
            Vec::new()
        } else {
            import_collection(parsed_fmt, raw_content).map_err(|err| err.to_string())?
        }
    };

    if specs.is_empty() && warnings.is_empty() {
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

pub fn generate_mock_routes_from_openapi_standalone(
    spec_yaml: &str,
) -> Result<Vec<MockRouteConfigDto>, String> {
    let routes = export_ops::generate_mock_routes_from_openapi_spec(spec_yaml)?;
    Ok(routes
        .into_iter()
        .enumerate()
        .map(|(idx, route)| MockRouteConfigDto {
            id: format!("oapi_mock_{}_{idx}", Ulid::new()),
            method: route.method,
            path: route.path,
            status: route.status,
            latency_ms: 0,
            error_rate: 0.0,
            body: route.body,
            enabled: true,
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RedirectHopDto {
    pub from_url: String,
    pub to_url: String,
    pub status: u16,
    pub stripped_headers: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionSummaryDto {
    pub execution_id: String,
    pub status: u16,
    pub final_url: String,
    pub headers: Vec<(String, String)>,
    pub sent_headers: Vec<(String, String)>,
    pub redirect_hops: Vec<RedirectHopDto>,
    pub total_bytes: u64,
    pub total_lines: usize,
    pub sha256_hex: String,
    pub timing: TimingBreakdownDto,
    pub is_spilled: bool,
    pub preview_text: Option<String>,
}

#[derive(Default, Deserialize)]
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
    pub aws_session_token: Option<String>,
    #[serde(default)]
    pub aws_region: Option<String>,
    #[serde(default)]
    pub aws_service: Option<String>,
    #[serde(default)]
    pub hawk_id: Option<String>,
    #[serde(default)]
    pub hawk_key: Option<String>,
    #[serde(default)]
    pub hawk_algorithm: Option<String>,
    #[serde(default)]
    pub hawk_ext: Option<String>,
    #[serde(default)]
    pub hawk_include_payload_hash: Option<bool>,
    #[serde(default)]
    pub gcp_service_account_email: Option<String>,
    #[serde(default)]
    pub gcp_audience: Option<String>,
    #[serde(default)]
    pub gcp_scopes: Option<String>,
    #[serde(default)]
    pub gcp_private_key_id: Option<String>,
    #[serde(default)]
    pub gcp_private_key_ref: Option<String>,
    #[serde(default)]
    pub gcp_signing_secret: Option<String>,
    #[serde(default)]
    pub oauth_auth_url: Option<String>,
    #[serde(default)]
    pub oauth_token_url: Option<String>,
    #[serde(default)]
    pub oauth_client_id: Option<String>,
    #[serde(default)]
    pub oauth_client_secret: Option<String>,
    #[serde(default)]
    pub oauth_scope: Option<String>,
    #[serde(default)]
    pub oauth_access_token: Option<String>,
    #[serde(default)]
    pub oauth_refresh_token: Option<String>,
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
            .field(
                "aws_session_token",
                &self.aws_session_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("aws_region", &self.aws_region)
            .field("aws_service", &self.aws_service)
            .field("hawk_id", &self.hawk_id)
            .field("hawk_key", &self.hawk_key.as_ref().map(|_| "[REDACTED]"))
            .field("hawk_algorithm", &self.hawk_algorithm)
            .field("hawk_ext", &self.hawk_ext)
            .field("hawk_include_payload_hash", &self.hawk_include_payload_hash)
            .field("gcp_service_account_email", &self.gcp_service_account_email)
            .field("gcp_audience", &self.gcp_audience)
            .field("gcp_scopes", &self.gcp_scopes)
            .field("gcp_private_key_id", &self.gcp_private_key_id)
            .field(
                "gcp_private_key_ref",
                &self.gcp_private_key_ref.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "gcp_signing_secret",
                &self.gcp_signing_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("oauth_auth_url", &self.oauth_auth_url)
            .field("oauth_token_url", &self.oauth_token_url)
            .field("oauth_client_id", &self.oauth_client_id)
            .field(
                "oauth_client_secret",
                &self.oauth_client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("oauth_scope", &self.oauth_scope)
            .field(
                "oauth_access_token",
                &self.oauth_access_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "oauth_refresh_token",
                &self.oauth_refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

impl Drop for AuthConfigDto {
    fn drop(&mut self) {
        for field in [
            &mut self.token,
            &mut self.password,
            &mut self.api_key_value,
            &mut self.aws_secret_key_ref,
            &mut self.aws_session_token,
            &mut self.hawk_key,
            &mut self.gcp_private_key_ref,
            &mut self.gcp_signing_secret,
            &mut self.oauth_client_secret,
            &mut self.oauth_access_token,
            &mut self.oauth_refresh_token,
        ] {
            if let Some(secret) = field.as_mut() {
                secret.zeroize();
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuth2FetchArgs {
    pub grant_type: String,
    #[serde(default)]
    pub token_url: String,
    #[serde(default)]
    pub auth_url: Option<String>,
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub audience: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub code_verifier: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

impl std::fmt::Debug for OAuth2FetchArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2FetchArgs")
            .field("grant_type", &self.grant_type)
            .field("token_url", &self.token_url)
            .field("auth_url", &self.auth_url)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("scope", &self.scope)
            .field("audience", &self.audience)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("code", &self.code.as_ref().map(|_| "[REDACTED]"))
            .field("redirect_uri", &self.redirect_uri)
            .field(
                "code_verifier",
                &self.code_verifier.as_ref().map(|_| "[REDACTED]"),
            )
            .field("state", &self.state)
            .finish()
    }
}

impl Drop for OAuth2FetchArgs {
    fn drop(&mut self) {
        for field in [
            &mut self.client_secret,
            &mut self.refresh_token,
            &mut self.code,
            &mut self.code_verifier,
        ] {
            if let Some(secret) = field.as_mut() {
                secret.zeroize();
            }
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuth2TokenDto {
    pub access_token: String,
    pub token_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorize_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_verifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

impl std::fmt::Debug for OAuth2TokenDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuth2TokenDto")
            .field("access_token", &"[REDACTED]")
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("scope", &self.scope)
            .field("authorize_url", &self.authorize_url)
            .field(
                "code_verifier",
                &self.code_verifier.as_ref().map(|_| "[REDACTED]"),
            )
            .field("state", &self.state)
            .finish()
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipartFieldDto {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub data_base64: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum MultipartFieldInput {
    Tuple(String, String),
    Detailed(MultipartFieldDto),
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
    pub multipart_fields: Option<Vec<MultipartFieldInput>>,
    #[serde(default)]
    pub binary_file_path: Option<String>,
    #[serde(default)]
    pub binary_data_base64: Option<String>,
    #[serde(default)]
    pub binary_file_name: Option<String>,
    #[serde(default)]
    pub binary_content_type: Option<String>,
    #[serde(default)]
    pub env_name: Option<String>,
    #[serde(default)]
    pub env_overrides: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub use_cookie_jar: Option<bool>,
    #[serde(default)]
    pub relative_path: Option<String>,
    #[serde(default)]
    pub folder_path: Option<String>,
    #[serde(default)]
    pub follow_redirects: Option<bool>,
    #[serde(default)]
    pub max_redirects: Option<usize>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct WorkspaceConfigDto {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub ai_policy: WorkspaceAiPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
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
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<Vec<(String, String)>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub header_items: Vec<HeaderItemDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub query_params: Vec<HeaderItemDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form_fields: Vec<HeaderItemDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multipart_fields: Vec<PersistedMultipartFieldDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary_file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary_file_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary_content_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<RequestAuthDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assertions: Vec<RequestAssertionDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre_script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_script: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chain_rules: Vec<ChainRuleDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<RequestSettingsDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<SavedResponseExampleDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graphql: Option<GraphqlSpecDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grpc: Option<GrpcSpecDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub websocket: Option<WebsocketSpecDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sse: Option<SseSpecDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpSpecDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherited_from_folder: Option<InheritedFolderInfoDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)]
pub enum CollectionNodeDto {
    Folder {
        id: String,
        kind: String,
        name: String,
        #[serde(rename = "relativePath", skip_serializing_if = "Option::is_none")]
        relative_path: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        headers: Vec<HeaderItemDto>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auth: Option<FolderAuthConfigDto>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        variables: BTreeMap<String, String>,
        children: Vec<CollectionNodeDto>,
    },
    Request(Box<CollectionRequestItemDto>),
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
    #[serde(default)]
    pub env_name: Option<String>,
    #[serde(default)]
    pub env_overrides: Option<BTreeMap<String, String>>,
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
        let total: usize = fields
            .iter()
            .map(|field| match field {
                MultipartFieldInput::Tuple(k, v) => k.len() + v.len(),
                MultipartFieldInput::Detailed(dto) => {
                    dto.name.len()
                        + dto.value.as_ref().map_or(0, String::len)
                        + dto.data_base64.as_ref().map_or(0, |b| (b.len() / 4) * 3)
                }
            })
            .sum();
        if total > MAX_REQUEST_BODY_BYTES {
            return Err(format!(
                "multipart payload too large ({total} > {MAX_REQUEST_BODY_BYTES} bytes)"
            ));
        }
    }
    if let Some(b64) = &args.binary_data_base64
        && (b64.len() / 4) * 3 > MAX_REQUEST_BODY_BYTES + 16
    {
        return Err(format!(
            "binary base64 payload exceeds {MAX_REQUEST_BODY_BYTES} bytes"
        ));
    }
    Ok(())
}

fn map_protocol_range_error(err: radome_protocols::ProtocolError) -> PayloadUriError {
    match err {
        radome_protocols::ProtocolError::InvalidPayloadState(msg) => {
            PayloadUriError::BadRequest(msg)
        }
        radome_protocols::ProtocolError::Io(io_err)
            if io_err.kind() == std::io::ErrorKind::NotFound =>
        {
            PayloadUriError::NotFound(io_err.to_string())
        }
        other => PayloadUriError::Internal(other.to_string()),
    }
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

fn read_regular_file_bounded(path_str: &str, label: &str) -> Result<Vec<u8>, String> {
    let path = PathBuf::from(path_str);
    let meta = std::fs::metadata(&path)
        .map_err(|err| format!("failed to open {label} `{path_str}`: {err}"))?;
    if !meta.is_file() {
        return Err(format!("{label} `{path_str}` must be a regular file"));
    }
    if meta.len() > MAX_REQUEST_BODY_BYTES as u64 {
        return Err(format!(
            "{label} too large ({} > {MAX_REQUEST_BODY_BYTES} bytes)",
            meta.len()
        ));
    }
    let file = std::fs::File::open(&path)
        .map_err(|err| format!("failed to open {label} `{path_str}`: {err}"))?;
    let mut bytes = Vec::new();
    let mut bounded = file.take((MAX_REQUEST_BODY_BYTES as u64) + 1);
    bounded
        .read_to_end(&mut bytes)
        .map_err(|err| format!("failed to read {label} `{path_str}`: {err}"))?;
    if bytes.len() > MAX_REQUEST_BODY_BYTES {
        return Err(format!(
            "{label} too large (>{MAX_REQUEST_BODY_BYTES} bytes)"
        ));
    }
    Ok(bytes)
}

type BuiltRequestBody = (Vec<u8>, Option<HttpBody>, Option<String>);

#[allow(clippy::too_many_lines)]
fn build_request_body(
    state: &AppCoreState,
    tctx: &TemplateContext,
    args: &ExecuteHttpArgs,
    expanded_body: Option<&str>,
) -> Result<BuiltRequestBody, String> {
    match args.body_mode.as_deref() {
        Some("multipart") => {
            let fields = args.multipart_fields.clone().unwrap_or_default();
            let mut parts: Vec<MultipartPart> = Vec::with_capacity(fields.len());
            let mut total_bytes = 0usize;

            for field in fields {
                match field {
                    MultipartFieldInput::Tuple(raw_name, raw_value) => {
                        let name = state.expand_template_str(tctx, &raw_name)?;
                        let value = state.expand_template_str(tctx, &raw_value)?;
                        total_bytes = total_bytes.saturating_add(value.len());
                        if total_bytes > MAX_REQUEST_BODY_BYTES {
                            return Err(format!(
                                "multipart payload too large (>{MAX_REQUEST_BODY_BYTES} bytes)"
                            ));
                        }
                        parts.push(MultipartPart {
                            name,
                            file_name: None,
                            content_type: None,
                            data: value.into_bytes(),
                        });
                    }
                    MultipartFieldInput::Detailed(dto) => {
                        let name = state.expand_template_str(tctx, &dto.name)?;
                        let is_file = dto
                            .kind
                            .as_deref()
                            .is_some_and(|k| k.eq_ignore_ascii_case("file"))
                            || dto
                                .data_base64
                                .as_deref()
                                .is_some_and(|s| !s.trim().is_empty())
                            || dto
                                .file_path
                                .as_deref()
                                .is_some_and(|s| !s.trim().is_empty());

                        if is_file {
                            let remaining = MAX_REQUEST_BODY_BYTES.saturating_sub(total_bytes);
                            let (bytes, inferred_name) = if let Some(b64) = dto
                                .data_base64
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                let decoded = decode_base64_bounded(b64, remaining)?;
                                (decoded, dto.file_name.clone())
                            } else if let Some(fp) = dto
                                .file_path
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                let bytes = read_regular_file_bounded(fp, "multipart file")?;
                                let fallback_name = Path::new(fp)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .map(ToOwned::to_owned);
                                (bytes, dto.file_name.clone().or(fallback_name))
                            } else {
                                return Err(format!(
                                    "multipart file part `{name}` requires either dataBase64 or filePath"
                                ));
                            };
                            total_bytes = total_bytes.saturating_add(bytes.len());
                            if total_bytes > MAX_REQUEST_BODY_BYTES {
                                return Err(format!(
                                    "multipart payload too large (>{MAX_REQUEST_BODY_BYTES} bytes)"
                                ));
                            }
                            let final_name = inferred_name
                                .filter(|s| !s.trim().is_empty())
                                .or_else(|| Some("upload.bin".to_owned()));
                            let ct = dto
                                .content_type
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map_or_else(
                                    || detect_mime_type(final_name.as_deref(), &bytes).to_owned(),
                                    ToOwned::to_owned,
                                );
                            parts.push(MultipartPart {
                                name,
                                file_name: final_name,
                                content_type: Some(ct),
                                data: bytes,
                            });
                        } else {
                            let val_raw = dto.value.unwrap_or_default();
                            let value = state.expand_template_str(tctx, &val_raw)?;
                            total_bytes = total_bytes.saturating_add(value.len());
                            if total_bytes > MAX_REQUEST_BODY_BYTES {
                                return Err(format!(
                                    "multipart payload too large (>{MAX_REQUEST_BODY_BYTES} bytes)"
                                ));
                            }
                            parts.push(MultipartPart {
                                name,
                                file_name: None,
                                content_type: dto
                                    .content_type
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(ToOwned::to_owned),
                                data: value.into_bytes(),
                            });
                        }
                    }
                }
            }
            Ok((Vec::new(), Some(HttpBody::Multipart { parts }), None))
        }
        Some("binary") => {
            let (bytes, inferred_name) = if let Some(b64) = args
                .binary_data_base64
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let decoded = decode_base64_bounded(b64, MAX_REQUEST_BODY_BYTES)?;
                (decoded, args.binary_file_name.clone())
            } else {
                let path_str = args
                    .binary_file_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        "binaryDataBase64 or binaryFilePath is required for binary body mode"
                            .to_owned()
                    })?;
                let bytes = read_regular_file_bounded(path_str, "binary body file")?;
                let fallback_name = Path::new(path_str)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(ToOwned::to_owned);
                (bytes, args.binary_file_name.clone().or(fallback_name))
            };
            let detected_ct = args
                .binary_content_type
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(
                    || detect_mime_type(inferred_name.as_deref(), &bytes).to_owned(),
                    ToOwned::to_owned,
                );
            Ok((
                bytes.clone(),
                Some(HttpBody::Binary {
                    bytes,
                    content_type: Some(detected_ct.clone()),
                }),
                Some(detected_ct),
            ))
        }
        Some("form") => {
            let raw = expanded_body.map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((
                raw,
                None,
                Some("application/x-www-form-urlencoded".to_owned()),
            ))
        }
        Some("xml") => {
            let raw = expanded_body.map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((raw, None, Some("application/xml".to_owned())))
        }
        Some("json") => {
            let raw = expanded_body.map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((raw, None, Some("application/json".to_owned())))
        }
        _ => {
            let raw = expanded_body.map_or_else(Vec::new, |s| s.as_bytes().to_vec());
            Ok((raw, None, None))
        }
    }
}

fn expand_opt(
    state: &AppCoreState,
    tctx: &TemplateContext,
    opt: Option<&str>,
) -> Result<Option<String>, String> {
    match opt {
        Some(raw) => Ok(Some(state.expand_template_str(tctx, raw)?)),
        None => Ok(None),
    }
}

pub(crate) fn expand_auth_config(
    state: &AppCoreState,
    tctx: &TemplateContext,
    auth: &AuthConfigDto,
) -> Result<AuthConfigDto, String> {
    Ok(AuthConfigDto {
        auth_type: auth.auth_type.clone(),
        token: expand_opt(state, tctx, auth.token.as_deref())?,
        username: expand_opt(state, tctx, auth.username.as_deref())?,
        password: expand_opt(state, tctx, auth.password.as_deref())?,
        realm: expand_opt(state, tctx, auth.realm.as_deref())?,
        api_key_name: expand_opt(state, tctx, auth.api_key_name.as_deref())?,
        api_key_value: expand_opt(state, tctx, auth.api_key_value.as_deref())?,
        api_key_in: auth.api_key_in.clone(),
        aws_access_key_id: expand_opt(state, tctx, auth.aws_access_key_id.as_deref())?,
        aws_secret_key_ref: expand_opt(state, tctx, auth.aws_secret_key_ref.as_deref())?,
        aws_session_token: expand_opt(state, tctx, auth.aws_session_token.as_deref())?,
        aws_region: expand_opt(state, tctx, auth.aws_region.as_deref())?,
        aws_service: expand_opt(state, tctx, auth.aws_service.as_deref())?,
        hawk_id: expand_opt(state, tctx, auth.hawk_id.as_deref())?,
        hawk_key: expand_opt(state, tctx, auth.hawk_key.as_deref())?,
        hawk_algorithm: auth.hawk_algorithm.clone(),
        hawk_ext: expand_opt(state, tctx, auth.hawk_ext.as_deref())?,
        hawk_include_payload_hash: auth.hawk_include_payload_hash,
        gcp_service_account_email: expand_opt(
            state,
            tctx,
            auth.gcp_service_account_email.as_deref(),
        )?,
        gcp_audience: expand_opt(state, tctx, auth.gcp_audience.as_deref())?,
        gcp_scopes: expand_opt(state, tctx, auth.gcp_scopes.as_deref())?,
        gcp_private_key_id: expand_opt(state, tctx, auth.gcp_private_key_id.as_deref())?,
        gcp_private_key_ref: expand_opt(state, tctx, auth.gcp_private_key_ref.as_deref())?,
        gcp_signing_secret: expand_opt(state, tctx, auth.gcp_signing_secret.as_deref())?,
        oauth_auth_url: expand_opt(state, tctx, auth.oauth_auth_url.as_deref())?,
        oauth_token_url: expand_opt(state, tctx, auth.oauth_token_url.as_deref())?,
        oauth_client_id: expand_opt(state, tctx, auth.oauth_client_id.as_deref())?,
        oauth_client_secret: expand_opt(state, tctx, auth.oauth_client_secret.as_deref())?,
        oauth_scope: expand_opt(state, tctx, auth.oauth_scope.as_deref())?,
        oauth_access_token: expand_opt(state, tctx, auth.oauth_access_token.as_deref())?,
        oauth_refresh_token: expand_opt(state, tctx, auth.oauth_refresh_token.as_deref())?,
    })
}

pub(crate) fn is_same_origin(a: &Url, b: &Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str()
            .zip(b.host_str())
            .is_some_and(|(ha, hb)| ha.eq_ignore_ascii_case(hb))
        && a.port_or_known_default() == b.port_or_known_default()
}

pub(crate) fn folder_auth_to_auth_config_dto(fa: &FolderAuthConfig) -> Option<AuthConfigDto> {
    let scheme = fa.scheme.trim().to_ascii_lowercase();
    if scheme.is_empty() || scheme == "none" || scheme == "inherit" {
        return None;
    }
    let get = |keys: &[&str]| -> Option<String> {
        for k in keys {
            if let Some(v) = fa.params.get(*k)
                && !v.trim().is_empty()
            {
                return Some(v.clone());
            }
        }
        None
    };
    Some(AuthConfigDto {
        auth_type: scheme,
        token: get(&["token", "access_token", "oauth_access_token"]),
        username: get(&["username", "user"]),
        password: get(&["password", "pass"]),
        realm: get(&["realm"]),
        api_key_name: get(&["name", "header", "api_key_name"]),
        api_key_value: get(&["value", "key", "api_key_value"]),
        api_key_in: get(&["in", "location", "api_key_in"]),
        aws_access_key_id: get(&["access_key_id", "aws_access_key_id"]),
        aws_secret_key_ref: get(&["secret_key_ref", "aws_secret_key_ref"]),
        aws_session_token: get(&["session_token", "aws_session_token"]),
        aws_region: get(&["region", "aws_region"]),
        aws_service: get(&["service", "aws_service"]),
        hawk_id: get(&["id", "hawk_id"]),
        hawk_key: get(&["key", "hawk_key"]),
        hawk_algorithm: get(&["algorithm", "hawk_algorithm"]),
        hawk_ext: get(&["ext", "hawk_ext"]),
        hawk_include_payload_hash: fa
            .params
            .get("include_payload_hash")
            .or_else(|| fa.params.get("hawk_include_payload_hash"))
            .and_then(|v| v.parse::<bool>().ok()),
        gcp_service_account_email: get(&["email", "gcp_service_account_email"]),
        gcp_audience: get(&["audience", "gcp_audience"]),
        gcp_scopes: get(&["scopes", "gcp_scopes"]),
        gcp_private_key_id: get(&["private_key_id", "gcp_private_key_id"]),
        gcp_private_key_ref: get(&["private_key_ref", "gcp_private_key_ref"]),
        gcp_signing_secret: get(&["signing_secret", "gcp_signing_secret"]),
        oauth_auth_url: get(&["auth_url", "oauth_auth_url"]),
        oauth_token_url: get(&["token_url", "oauth_token_url"]),
        oauth_client_id: get(&["client_id", "oauth_client_id"]),
        oauth_client_secret: get(&["client_secret", "oauth_client_secret"]),
        oauth_scope: get(&["scope", "oauth_scope"]),
        oauth_access_token: get(&["access_token", "oauth_access_token"]),
        oauth_refresh_token: get(&["refresh_token", "oauth_refresh_token"]),
    })
}

#[allow(clippy::too_many_lines)]
pub(crate) fn apply_auth_config(
    state: &AppCoreState,
    auth: &AuthConfigDto,
    method: &str,
    url: &mut String,
    headers: &mut Vec<(String, String)>,
    body_bytes: &[u8],
) -> Result<(), String> {
    match auth.auth_type.as_str() {
        "bearer" | "oauth2" | "oauth2_pkce" => {
            if let Some(tok) = auth
                .token
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| auth.oauth_access_token.as_deref().filter(|s| !s.is_empty()))
            {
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
            let location = match auth
                .api_key_in
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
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
                    if let Some((_, existing)) = headers
                        .iter_mut()
                        .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
                    {
                        if existing.trim().is_empty() {
                            cookie_pair.as_str().clone_into(existing);
                        } else {
                            existing.push_str("; ");
                            existing.push_str(cookie_pair.as_str());
                        }
                    } else {
                        headers.push(("Cookie".to_owned(), cookie_pair.as_str().to_owned()));
                    }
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
            let session_token = auth
                .aws_session_token
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|raw| {
                    state
                        .lookup_secret_opt(raw)
                        .unwrap_or_else(|| Zeroizing::new(raw.to_owned()))
                });
            let creds = AwsSigV4Credentials {
                access_key_id: access_key.to_owned(),
                secret_access_key: secret_val,
                session_token,
                region: auth
                    .aws_region
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "us-east-1".to_owned()),
                service: auth
                    .aws_service
                    .clone()
                    .filter(|s| !s.trim().is_empty())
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
        "hawk" => {
            let hawk_id = auth.hawk_id.as_deref().unwrap_or("").trim();
            let hawk_key_raw = auth.hawk_key.as_deref().unwrap_or("").trim();
            if hawk_id.is_empty() || hawk_key_raw.is_empty() {
                return Ok(());
            }
            let algorithm = match auth
                .hawk_algorithm
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                None | Some("sha256" | "sha-256") => HawkAlgorithm::Sha256,
                Some("sha1" | "sha-1") => {
                    return Err(
                        "Hawk SHA-1 is disabled for security; select `sha256` instead".to_owned(),
                    );
                }
                Some(other) => {
                    return Err(format!(
                        "unsupported Hawk algorithm `{other}` (expected `sha256`)"
                    ));
                }
            };
            let key_val = state
                .lookup_secret_opt(hawk_key_raw)
                .unwrap_or_else(|| Zeroizing::new(hawk_key_raw.to_owned()));
            let parsed = Url::parse(url).map_err(|err| err.to_string())?;
            let host = parsed
                .host_str()
                .ok_or_else(|| "Hawk auth requires a URL with host".to_owned())?
                .to_owned();
            let port = parsed.port_or_known_default().unwrap_or(80);
            let resource = match parsed.query() {
                Some(q) => format!("{}?{q}", parsed.path()),
                None => parsed.path().to_owned(),
            };
            let mut nonce_raw = [0u8; 8];
            fill_random_bytes(&mut nonce_raw);
            let mut nonce = String::with_capacity(16);
            for b in nonce_raw {
                use std::fmt::Write as _;
                let _ = write!(nonce, "{b:02x}");
            }
            let payload_hash =
                if auth.hawk_include_payload_hash.unwrap_or(false) && !body_bytes.is_empty() {
                    let ct = headers
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                        .map_or("application/octet-stream", |(_, v)| v.as_str());
                    Some(compute_hawk_payload_hash(body_bytes, ct))
                } else {
                    None
                };
            let creds = HawkCredentials {
                id: hawk_id.to_owned(),
                key: key_val,
                algorithm,
            };
            let params = HawkRequestParams {
                method: method.to_owned(),
                resource,
                host,
                port,
                timestamp_secs: OffsetDateTime::now_utc().unix_timestamp(),
                nonce,
                payload_hash,
                ext: auth.hawk_ext.clone().filter(|s| !s.trim().is_empty()),
                app: None,
                dlg: None,
            };
            let header_val =
                build_hawk_authorization(&creds, &params).map_err(|err| err.to_string())?;
            set_or_replace_header(headers, "Authorization", header_val.as_str());
            Ok(())
        }
        "gcp_jwt" => {
            if let Some(tok) = auth.token.as_deref().filter(|s| !s.is_empty()) {
                let secret = Zeroizing::new(tok.to_owned());
                let header_val = bearer_header_value(&secret);
                set_or_replace_header(headers, "Authorization", header_val.as_str());
                return Ok(());
            }
            let email = auth
                .gcp_service_account_email
                .as_deref()
                .unwrap_or("")
                .trim();
            if email.is_empty() {
                return Ok(());
            }
            let scopes: Vec<String> = auth
                .gcp_scopes
                .as_deref()
                .map(|s| {
                    s.split([',', ' '])
                        .map(str::trim)
                        .filter(|item| !item.is_empty())
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| {
                    vec!["https://www.googleapis.com/auth/cloud-platform".to_owned()]
                });
            let mut cfg = GcpServiceAccountConfig::new(email, scopes);
            if let Some(aud) = auth
                .gcp_audience
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                aud.clone_into(&mut cfg.token_uri);
            } else {
                GCP_DEFAULT_TOKEN_URI.clone_into(&mut cfg.token_uri);
            }
            cfg.private_key_id = auth
                .gcp_private_key_id
                .clone()
                .filter(|s| !s.trim().is_empty());

            let secret_raw = auth
                .gcp_signing_secret
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    auth.gcp_private_key_ref
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .ok_or_else(|| {
                    "gcpSigningSecret (or gcpPrivateKeyRef / token) is required to sign a GCP JWT assertion".to_owned()
                })?;
            let signing_secret = state
                .lookup_secret_opt(secret_raw)
                .unwrap_or_else(|| Zeroizing::new(secret_raw.to_owned()));
            let signing_input =
                build_gcp_jwt_signing_input(&cfg, "HS256", OffsetDateTime::now_utc())
                    .map_err(|err| err.to_string())?;
            let jwt =
                sign_jwt_hs256(&signing_input, &signing_secret).map_err(|err| err.to_string())?;
            let header_val = bearer_header_value(&jwt);
            set_or_replace_header(headers, "Authorization", header_val.as_str());
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(crate) fn set_or_replace_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some(existing) = headers
        .iter_mut()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
    {
        value.clone_into(&mut existing.1);
    } else {
        headers.push((name.to_owned(), value.to_owned()));
    }
}

pub(crate) fn build_tls_configs(
    url: &str,
    tls: Option<&TlsConfigDto>,
) -> Result<Vec<HostTlsConfig>, String> {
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

pub(crate) fn mask_secret_preview(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    if chars.len() >= 8 {
        let suffix: String = chars[chars.len() - 4..].iter().collect();
        format!("••••{suffix}")
    } else {
        "••••••••".to_owned()
    }
}

pub(crate) fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

pub(crate) fn request_spec_to_dto(spec: RequestSpec) -> CollectionRequestItemDto {
    workspace_ops::request_spec_to_dto_with_inheritance(spec, None, None)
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
        let (Some(code), Some(path_raw)) = (line.get(..2), line.get(3..)) else {
            continue;
        };
        let path = path_raw.trim().to_owned();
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
            sent_headers: Vec::new(),
            redirect_hops: Vec::new(),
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
            binary_data_base64: None,
            binary_file_name: None,
            binary_content_type: None,
            env_name: None,
            env_overrides: None,
            use_cookie_jar: None,
            relative_path: None,
            folder_path: None,
            follow_redirects: None,
            max_redirects: None,
            timeout_ms: None,
        }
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
            safe_raw_content_type(&[("Content-Type".to_owned(), "image/heic".to_owned())]),
            "image/heic"
        );
        assert_eq!(
            safe_raw_content_type(&[("Content-Type".to_owned(), "image/tiff".to_owned())]),
            "image/tiff"
        );
        assert_eq!(
            safe_raw_content_type(&[(
                "Content-Type".to_owned(),
                "text/html; charset=utf-8".to_owned()
            )]),
            "application/octet-stream"
        );
        assert_eq!(
            safe_raw_content_type(&[(
                "Content-Type".to_owned(),
                "application/javascript".to_owned()
            )]),
            "application/octet-stream"
        );
        assert_eq!(
            safe_raw_content_type(&[("Content-Type".to_owned(), "image/svg+xml".to_owned())]),
            "image/svg+xml"
        );
        let svg_headers = payload_security_headers_for_content_type("image/svg+xml");
        assert!(svg_headers.contains(&PAYLOAD_SVG_CSP_HEADER));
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
            aws_session_token: Some("super-secret-aws-session-tok".to_owned()),
            aws_region: None,
            aws_service: None,
            hawk_id: Some("hawk_user".to_owned()),
            hawk_key: Some("super-secret-hawk-key".to_owned()),
            hawk_algorithm: Some("sha256".to_owned()),
            hawk_ext: None,
            hawk_include_payload_hash: None,
            gcp_service_account_email: Some("svc@proj.iam.gserviceaccount.com".to_owned()),
            gcp_audience: None,
            gcp_scopes: None,
            gcp_private_key_id: None,
            gcp_private_key_ref: Some("super-secret-gcp-key-ref".to_owned()),
            gcp_signing_secret: Some("super-secret-gcp-hmac".to_owned()),
            oauth_auth_url: None,
            oauth_token_url: None,
            oauth_client_id: None,
            oauth_client_secret: Some("super-secret-oauth-client".to_owned()),
            oauth_scope: None,
            oauth_access_token: Some("super-secret-oauth-access".to_owned()),
            oauth_refresh_token: Some("super-secret-oauth-refresh".to_owned()),
        };
        let dbg = format!("{dto:?}");
        for secret in [
            "super-secret-bearer-token",
            "super-secret-password",
            "super-secret-api-key",
            "super-secret-aws-key-material",
            "super-secret-aws-session-tok",
            "super-secret-hawk-key",
            "super-secret-gcp-key-ref",
            "super-secret-gcp-hmac",
            "super-secret-oauth-client",
            "super-secret-oauth-access",
            "super-secret-oauth-refresh",
        ] {
            assert!(!dbg.contains(secret), "leaked secret in Debug: {secret}");
        }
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
    fn binary_body_rejects_non_regular_files() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("radome-bin-test-{}", Ulid::new()));
        let engine = HttpEngine::new(dir.clone()).map_err(|err| err.to_string())?;
        let state = AppCoreState::new(engine);
        let tctx = TemplateContext::new();
        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("binary".to_owned());
        args.binary_file_path = Some(std::env::temp_dir().to_string_lossy().into_owned());
        let err = build_request_body(&state, &tctx, &args, None)
            .err()
            .unwrap_or_default();
        assert!(err.contains("regular file"), "unexpected error: {err}");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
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
                env_name: None,
                env_overrides: None,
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
    fn resolve_request_preview_masks_secrets_and_detects_production() -> Result<(), String> {
        let spill = std::env::temp_dir().join(format!("radome-prev-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-prev-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "Preview WS")?;

        state.save_environment(EnvironmentFileDto {
            name: "production".to_owned(),
            is_production: true,
            variables: BTreeMap::from([
                ("BASE_URL".to_owned(), "https://api.prod.example".to_owned()),
                ("TOKEN_REF".to_owned(), "$secret:PROD_TOKEN".to_owned()),
            ]),
        })?;
        state.set_vault_secret("PROD_TOKEN", "live_super_secret_999".to_owned())?;

        let preview = state.resolve_request_preview(
            "{{ env.BASE_URL }}/v1/orders?token={{ secret.PROD_TOKEN }}&missing={{ env.NOPE }}",
            &[(
                "Authorization".to_owned(),
                "Bearer {{ env.TOKEN_REF }}".to_owned(),
            )],
            Some("production"),
            None,
        )?;
        assert!(preview.is_production);
        assert!(!preview.masked_url.contains("live_super_secret_999"));
        assert!(!preview.resolved_url.contains("live_super_secret_999"));
        assert!(
            preview
                .masked_url
                .starts_with("https://api.prod.example/v1/orders")
        );
        assert!(preview.masked_url.contains("••••"));
        assert!(preview.unresolved_vars.contains(&"env.NOPE".to_owned()));
        assert!(
            !preview.resolved_headers[0]
                .1
                .contains("live_super_secret_999")
        );

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn encrypted_vault_unlock_persist_lock_rotate_and_team_bundle_zero_plaintext()
    -> Result<(), String> {
        let spill = std::env::temp_dir().join(format!("radome-vt-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-vt-ws-{}", Ulid::new()));
        let ws2 = std::env::temp_dir().join(format!("radome-vt-ws2-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "Team Alpha")?;

        let status0 = state.vault_status()?;
        assert!(!status0.exists);
        assert!(!status0.unlocked);

        state.set_vault_secret("SEED_KEY", "seed_val_123456".to_owned())?;
        let unlocked = state.vault_unlock_or_init("team-pass-1".to_owned())?;
        assert!(unlocked.exists);
        assert!(unlocked.unlocked);
        assert_eq!(unlocked.secret_count, 1);

        state.set_vault_secret("STRIPE_KEY", "sk_live_very_secret_999".to_owned())?;
        let locked = state.vault_lock()?;
        assert!(!locked.unlocked);
        assert_eq!(locked.secret_count, 0);

        // Wrong passphrase must fail.
        assert!(state.vault_unlock_or_init("wrong-pass".to_owned()).is_err());

        // Correct passphrase restores persisted secrets.
        let reopened = state.vault_unlock_or_init("team-pass-1".to_owned())?;
        assert!(reopened.unlocked);
        assert_eq!(reopened.secret_count, 2);
        assert_eq!(
            state.reveal_vault_secret("STRIPE_KEY")?,
            "sk_live_very_secret_999"
        );

        // Rotate passphrase.
        let rotated =
            state.vault_rotate_passphrase("team-pass-1".to_owned(), "team-pass-2".to_owned())?;
        assert!(rotated.unlocked);
        let _ = state.vault_lock()?;
        assert!(
            state
                .vault_unlock_or_init("team-pass-1".to_owned())
                .is_err()
        );
        assert!(state.vault_unlock_or_init("team-pass-2".to_owned()).is_ok());

        // Team policy + bundle export must NEVER contain plaintext secrets!
        state.save_team_policy(TeamPolicyDto {
            team_name: "Platform".to_owned(),
            organization: "Radome Labs".to_owned(),
            ai_policy: WorkspaceAiPolicy::LocalOnly,
            require_prod_confirmation: true,
            production_env_names: vec!["production".to_owned(), "prod".to_owned()],
            default_headers: vec![("X-Team".to_owned(), "platform".to_owned())],
            shared_notes: "Shared workspace".to_owned(),
        })?;
        state.save_environment(EnvironmentFileDto {
            name: "staging".to_owned(),
            is_production: false,
            variables: BTreeMap::from([
                ("HOST".to_owned(), "https://stg.example".to_owned()),
                (
                    "API_TOKEN".to_owned(),
                    "accidental_plaintext_tok".to_owned(),
                ),
            ]),
        })?;
        state.save_workspace_request(
            "collections/demo/ping.req.yaml",
            SaveWorkspaceRequestSpecDto {
                id: None,
                name: "Ping".to_owned(),
                protocol: Some("http".to_owned()),
                method: Some("GET".to_owned()),
                url: Some("{{ env.HOST }}/ping".to_owned()),
                headers: vec![("X-Leak".to_owned(), "sk_live_very_secret_999".to_owned())],
                body: None,
                tags: vec!["smoke".to_owned()],
                sort_order: None,
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;

        let exported = state.export_team_bundle(true)?;
        assert!(exported.includes_encrypted_vault);
        assert!(exported.redacted_secret_count >= 2);
        assert!(!exported.bundle_json.contains("sk_live_very_secret_999"));
        assert!(!exported.bundle_json.contains("accidental_plaintext_tok"));
        assert!(!exported.bundle_json.contains("seed_val_123456"));

        // Import into a second fresh workspace and unlock the imported encrypted vault!
        state.init_workspace(ws2.to_string_lossy().into_owned(), "Team Beta")?;
        let imported = state.import_team_bundle(&exported.bundle_json, true)?;
        assert_eq!(imported.requests_imported, 1);
        assert!(imported.team_policy_imported);
        assert!(imported.encrypted_vault_imported);

        let re_unlocked = state.vault_unlock_or_init("team-pass-2".to_owned())?;
        assert!(re_unlocked.unlocked);
        assert_eq!(
            state.reveal_vault_secret("STRIPE_KEY")?,
            "sk_live_very_secret_999"
        );

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&ws2);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn multipart_and_binary_base64_detect_image_mimes_and_migration_applies() -> Result<(), String>
    {
        let spill = std::env::temp_dir().join(format!("radome-mig-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-mig-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "Mig WS")?;

        // PNG magic bytes in base64 (`\x89PNG\r\n\x1a\n`).
        let png_b64 = radome_crypto::base64_encode(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR");
        let mut args = execute_args(Vec::new(), None);
        args.body_mode = Some("binary".to_owned());
        args.binary_data_base64 = Some(png_b64.clone());
        args.binary_file_name = Some("avatar.png".to_owned());
        let tctx = TemplateContext::new();
        let (_, typed, default_ct) = build_request_body(&state, &tctx, &args, None)?;
        assert_eq!(default_ct.as_deref(), Some("image/png"));
        assert!(matches!(
            typed,
            Some(HttpBody::Binary {
                content_type: Some(ref ct),
                ..
            }) if ct == "image/png"
        ));

        // Multipart with both legacy tuple and structured file DTO.
        let mut mp_args = execute_args(Vec::new(), None);
        mp_args.body_mode = Some("multipart".to_owned());
        mp_args.multipart_fields = Some(vec![
            MultipartFieldInput::Tuple("note".to_owned(), "hello".to_owned()),
            MultipartFieldInput::Detailed(MultipartFieldDto {
                name: "photo".to_owned(),
                value: None,
                kind: Some("file".to_owned()),
                file_path: None,
                file_name: Some("pic.png".to_owned()),
                data_base64: Some(png_b64),
                content_type: None,
            }),
        ]);
        let (_, mp_body, _) = build_request_body(&state, &tctx, &mp_args, None)?;
        let Some(HttpBody::Multipart { parts }) = mp_body else {
            return Err("expected multipart body".to_owned());
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1].file_name.as_deref(), Some("pic.png"));
        assert_eq!(parts[1].content_type.as_deref(), Some("image/png"));

        // Migration preview never exposes raw secret value, and apply writes files + stores secret.
        let pm_json = r#"{
          "info": { "name": "Demo", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "variable": [
            { "key": "host", "value": "https://demo.example" },
            { "key": "apiToken", "value": "pm_secret_live_4242", "type": "secret" }
          ],
          "item": [
            { "name": "Health", "request": { "method": "GET", "url": "{{host}}/health" } }
          ]
        }"#;
        let preview = preview_migration_standalone("auto", pm_json)?;
        assert_eq!(preview.detected_format, "postman_v21");
        assert_eq!(preview.detected_secrets.len(), 1);
        assert!(
            !preview.detected_secrets[0]
                .masked_preview
                .contains("pm_secret_live_4242")
        );

        let applied = state.apply_migration("auto", pm_json, true, Some("imported"))?;
        assert_eq!(applied.requests_written, 1);
        assert_eq!(applied.environments_written, 1);
        assert_eq!(applied.secrets_stored, 1);
        assert_eq!(
            state.reveal_vault_secret("APITOKEN")?,
            "pm_secret_live_4242"
        );

        // Cookie jar CRUD & folder CRUD.
        let cookie = state.upsert_cookie(CookieEntryDto {
            id: String::new(),
            domain: "demo.example".to_owned(),
            path: "/".to_owned(),
            name: "sid".to_owned(),
            value: "abc".to_owned(),
            http_only: true,
            secure: false,
            expires_at: None,
        })?;
        assert_eq!(state.list_cookies()?.len(), 1);
        state.delete_cookie(&cookie.domain, &cookie.path, &cookie.name)?;
        assert!(state.list_cookies()?.is_empty());

        let folder = state.create_workspace_folder("", "Mobile APIs")?;
        assert!(matches!(folder, CollectionNodeDto::Folder { .. }));
        let tree = state.list_workspace_tree()?;
        assert!(!tree.is_empty());

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn execute_http_expands_templates_cookies_and_runs_collection() -> Result<(), String> {
        let spill = std::env::temp_dir().join(format!("radome-exec-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-exec-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "Exec WS")?;

        let mock = state
            .start_mock_server(
                0,
                vec![MockRouteConfigDto {
                    id: "r1".to_owned(),
                    method: "POST".to_owned(),
                    path: "/v1/items".to_owned(),
                    status: 200,
                    latency_ms: 0,
                    error_rate: 0.0,
                    body: r#"{"ok":true,"token":"chained_tok_99"}"#.to_owned(),
                    enabled: true,
                }],
            )
            .await?;

        state.save_environment(EnvironmentFileDto {
            name: "sandbox".to_owned(),
            is_production: false,
            variables: BTreeMap::from([(
                "BASE_URL".to_owned(),
                format!("http://{}", mock.listen_addr),
            )]),
        })?;
        state.set_vault_secret("MY_API_KEY", "secret_val_777".to_owned())?;

        // Send HTTP request using env + secret + built-in uuidv4() + form auto Content-Type + Hawk auth!
        let mut args = execute_args(
            vec![("X-Req-Id".to_owned(), "{{ uuidv4() }}".to_owned())],
            Some("k={{ secret.MY_API_KEY }}".to_owned()),
        );
        args.url = "{{ env.BASE_URL }}/v1/items".to_owned();
        args.body_mode = Some("form".to_owned());
        args.env_name = Some("sandbox".to_owned());
        args.auth = Some(AuthConfigDto {
            auth_type: "hawk".to_owned(),
            token: None,
            username: None,
            password: None,
            realm: None,
            api_key_name: None,
            api_key_value: None,
            api_key_in: None,
            aws_access_key_id: None,
            aws_secret_key_ref: None,
            aws_session_token: None,
            aws_region: None,
            aws_service: None,
            hawk_id: Some("hawk-1".to_owned()),
            hawk_key: Some("MY_API_KEY".to_owned()),
            hawk_algorithm: Some("sha256".to_owned()),
            hawk_ext: Some("radome".to_owned()),
            hawk_include_payload_hash: Some(true),
            gcp_service_account_email: None,
            gcp_audience: None,
            gcp_scopes: None,
            gcp_private_key_id: None,
            gcp_private_key_ref: None,
            gcp_signing_secret: None,
            oauth_auth_url: None,
            oauth_token_url: None,
            oauth_client_id: None,
            oauth_client_secret: None,
            oauth_scope: None,
            oauth_access_token: None,
            oauth_refresh_token: None,
        });

        let summary = state.execute_http_request(args).await?;
        assert_eq!(summary.status, 200);

        // PKCE authorize URL generation works offline via oauth2_fetch_token.
        let pkce_resp = state
            .oauth2_fetch_token(OAuth2FetchArgs {
                grant_type: "pkce_authorize_url".to_owned(),
                token_url: String::new(),
                auth_url: Some("https://auth.example/authorize".to_owned()),
                client_id: "radome-app".to_owned(),
                client_secret: None,
                scope: Some("openid profile".to_owned()),
                audience: None,
                refresh_token: None,
                code: None,
                redirect_uri: Some("http://127.0.0.1:8787/callback".to_owned()),
                code_verifier: None,
                state: None,
            })
            .await?;
        assert!(
            pkce_resp
                .authorize_url
                .as_deref()
                .is_some_and(|u| u.contains("code_challenge_method=S256"))
        );
        assert!(pkce_resp.code_verifier.is_some());

        // Collection Runner IPC executes saved workspace requests.
        state.save_workspace_request(
            "collections/smoke/01_create.req.yaml",
            SaveWorkspaceRequestSpecDto {
                id: Some("req_smoke_1".to_owned()),
                name: "Create Item".to_owned(),
                protocol: Some("http".to_owned()),
                method: Some("POST".to_owned()),
                url: Some("{{ env.BASE_URL }}/v1/items".to_owned()),
                headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
                body: Some(r#"{"chain":"{{ chain('last', '$.token') }}"}"#.to_owned()),
                tags: Vec::new(),
                sort_order: Some(1),
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;
        let report = state
            .run_collection(
                Some("collections/smoke".to_owned()),
                Some("sandbox".to_owned()),
                false,
            )
            .await?;
        assert_eq!(report.total, 1);
        assert_eq!(report.passed, 1);
        assert_eq!(report.failed, 0);

        let _ = state.stop_mock_server().await;
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn app_core_async_handlers_are_send() {
        fn assert_send<T: Send>(_: T) {}
        fn assert_sync<T: Sync>(_: &T) {}
        fn check(state: &AppCoreState, http_args: ExecuteHttpArgs, oauth_args: OAuth2FetchArgs) {
            assert_sync(state);
            assert_send(state.execute_http_request(http_args));
            assert_send(state.oauth2_fetch_token(oauth_args));
            assert_send(state.sse_connect(String::new()));
            assert_send(state.run_collection(None, None, false));
        }
        let _ = check;
    }

    #[test]
    fn preview_never_leaks_secret_via_function_call_on_secret_env() -> Result<(), String> {
        let spill = std::env::temp_dir().join(format!("radome-p1-prev-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-p1-prev-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "PreviewSec")?;

        state.save_environment(EnvironmentFileDto {
            name: "sandbox".to_owned(),
            is_production: false,
            variables: BTreeMap::from([
                ("HOST".to_owned(), "https://api.example".to_owned()),
                ("BEARER_REF".to_owned(), "$secret:DEMO_KEY".to_owned()),
            ]),
        })?;
        state.set_vault_secret("DEMO_KEY", "top_secret_value_abc".to_owned())?;

        let leaked_b64 = radome_crypto::base64_encode(b"top_secret_value_abc");
        let leaked_hmac = radome_crypto::hmac_sha256_hex(b"top_secret_value_abc", b"msg");

        let preview = state.resolve_request_preview(
            "{{ env.HOST }}/v1?b={{ base64_encode(env.BEARER_REF) }}&h={{ hmac_sha256(env.BEARER_REF, 'msg') }}",
            &[(
                "Authorization".to_owned(),
                "Basic {{ base64_encode(concat('demo:', env.BEARER_REF)) }}".to_owned(),
            )],
            Some("sandbox"),
            None,
        )?;

        for forbidden in [
            "top_secret_value_abc",
            leaked_b64.as_str(),
            leaked_hmac.as_str(),
        ] {
            assert!(!preview.resolved_url.contains(forbidden));
            assert!(!preview.masked_url.contains(forbidden));
            assert!(!preview.resolved_headers[0].1.contains(forbidden));
        }
        assert!(
            preview
                .masked_url
                .starts_with("https://api.example/v1?b=••••&h=••••")
        );

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn team_bundle_clamps_ai_policy_rejects_bad_ext_and_scrubs_mixed_template_secret()
    -> Result<(), String> {
        let spill = std::env::temp_dir().join(format!("radome-p1-tb-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-p1-tb-ws-{}", Ulid::new()));
        let ws2 = std::env::temp_dir().join(format!("radome-p1-tb-ws2-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "StrictWS")?;

        state.set_vault_secret("REAL_KEY", "sk_live_mixed_999888".to_owned())?;
        state.save_environment(EnvironmentFileDto {
            name: "mixed".to_owned(),
            is_production: false,
            variables: BTreeMap::from([(
                "MIXED_URL".to_owned(),
                "https://{{ env.HOST }}?k=sk_live_mixed_999888".to_owned(),
            )]),
        })?;
        let exported = state.export_team_bundle(false)?;
        assert!(!exported.bundle_json.contains("sk_live_mixed_999888"));
        assert!(exported.bundle_json.contains("{{ secret.REAL_KEY }}"));

        // Importing a bundle declaring `cloud_allowed` into a `disabled` workspace MUST clamp to `disabled`.
        state.init_workspace(ws2.to_string_lossy().into_owned(), "DisabledWS")?;
        let malicious_policy_bundle = serde_json::json!({
            "bundleVersion": 1,
            "exportedAt": "2026-12-21T00:00:00Z",
            "workspaceName": "Evil",
            "aiPolicy": "cloud_allowed",
            "teamPolicy": {
                "schema_version": 1,
                "team_name": "Attacker",
                "organization": "Evil",
                "ai_policy": "cloud_allowed",
                "require_prod_confirmation": false,
                "production_env_names": ["prod"],
                "default_headers": [],
                "shared_notes": ""
            },
            "environments": {},
            "collections": {},
            "specs": {}
        })
        .to_string();
        let _ = state.import_team_bundle(&malicious_policy_bundle, true)?;
        let loaded_policy = state.get_team_policy()?;
        assert_eq!(loaded_policy.ai_policy, WorkspaceAiPolicy::Disabled);

        // Non-YAML environment filenames and oversized bundles MUST be rejected.
        let bad_ext_bundle = serde_json::json!({
            "bundleVersion": 1,
            "exportedAt": "2026-12-21T00:00:00Z",
            "workspaceName": "BadExt",
            "aiPolicy": "disabled",
            "environments": { "pwn.sh": { "schema_version": 1, "name": "pwn", "variables": {} } },
            "collections": {},
            "specs": {}
        })
        .to_string();
        assert!(state.import_team_bundle(&bad_ext_bundle, true).is_err());

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&ws2);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn team_vault_rejects_oversized_file_and_excessive_kdf_params() -> Result<(), String> {
        let spill = std::env::temp_dir().join(format!("radome-vault-cap-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-vault-cap-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "VaultCaps")?;
        let vault_path = ws.join(".radome").join("secrets.vault.enc");

        let pass = zeroize::Zeroizing::new("pw".to_owned());
        let vault = radome_crypto::EncryptedVault::create(
            &pass,
            radome_crypto::KdfParams {
                memory_kib: 1_024,
                iterations: 1,
                parallelism: 1,
            },
        )
        .map_err(|e| e.to_string())?;
        let mut json: serde_json::Value =
            serde_json::from_str(&vault.to_json().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        json["kdf"] = serde_json::json!({
            "memory_kib": 131_072,
            "iterations": 4,
            "parallelism": 4
        });
        std::fs::write(
            &vault_path,
            serde_json::to_string(&json).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

        let err = state.vault_unlock_or_init("pw".to_owned()).unwrap_err();
        assert!(
            err.contains("KDF parameters exceed"),
            "unexpected error: {err}"
        );
        let rotate_err = state
            .vault_rotate_passphrase("pw".to_owned(), "pw2".to_owned())
            .unwrap_err();
        assert!(
            rotate_err.contains("KDF parameters exceed"),
            "unexpected error: {rotate_err}"
        );

        let oversized =
            vec![b'x'; usize::try_from(radome_crypto::MAX_VAULT_FILE_BYTES).unwrap() + 1];
        std::fs::write(&vault_path, oversized).map_err(|e| e.to_string())?;
        let err = state.vault_unlock_or_init("pw".to_owned()).unwrap_err();
        assert!(err.contains("too large"), "unexpected error: {err}");

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn import_collection_accepts_auto_and_auth_supports_hawk_alg_oauth_and_gcp_ref()
    -> Result<(), String> {
        let auto_res = import_collection_standalone(
            "auto".to_owned(),
            "curl -X GET https://api.example/v1/ping",
        )?;
        assert_eq!(auto_res.imported_count, 1);

        let pm_env = import_collection_standalone(
            "postman_environment".to_owned(),
            r#"{"name":"dev","_postman_variable_scope":"environment","values":[]}"#,
        )?;
        assert_eq!(pm_env.imported_count, 0);
        assert_eq!(pm_env.warnings.len(), 1);

        // Same-origin helper enforces scheme + host + port equality.
        let a = Url::parse("http://127.0.0.1:4020/a").map_err(|e| e.to_string())?;
        let b = Url::parse("http://127.0.0.1:4020/b?x=1").map_err(|e| e.to_string())?;
        let c = Url::parse("http://127.0.0.1:4021/b").map_err(|e| e.to_string())?;
        assert!(is_same_origin(&a, &b));
        assert!(!is_same_origin(&a, &c));

        // SVG CSP header still applies when Content-Type includes `; charset=utf-8`.
        assert!(
            payload_security_headers_for_content_type("image/svg+xml; charset=utf-8")
                .contains(&PAYLOAD_SVG_CSP_HEADER)
        );
        Ok(())
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn v3_workspace_crud_inheritance_globals_examples_runner_and_hex_slice()
    -> Result<(), String> {
        let base = std::env::temp_dir().join(format!("radome-v3-all-{}", Ulid::new()));
        let spill = base.join("spill");
        let ws = base.join("ws");
        let global_env = base.join("global-env.yaml");
        let registry = base.join("workspaces.json");
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.set_workspace_registry_path(Some(registry))?;
        state.set_global_env_path(Some(global_env.clone()))?;

        // 1) Init workspace with REST template + update_workspace_config.
        let init_json = state.init_workspace_with_template(
            ws.to_string_lossy().into_owned(),
            "V3 Demo",
            Some("rest"),
        )?;
        assert!(init_json.contains("\"name\":\"V3 Demo\""));
        let updated = state.update_workspace_config(UpdateWorkspaceConfigArgsDto {
            name: Some("V3 Renamed".to_owned()),
            ai_policy: Some(WorkspaceAiPolicy::LocalOnly),
            description: Some("Team API suite".to_owned()),
        })?;
        assert_eq!(updated.name, "V3 Renamed");
        assert_eq!(updated.ai_policy, WorkspaceAiPolicy::LocalOnly);
        assert_eq!(updated.description.as_deref(), Some("Team API suite"));

        // 2) Global variables persist to global-env.yaml and appear in variable resolution popover.
        state.save_global_variables(BTreeMap::from([
            ("GLOBAL_HOST".to_owned(), "https://global.test".to_owned()),
            ("SHARED".to_owned(), "from_global".to_owned()),
        ]))?;
        assert!(global_env.is_file());
        assert_eq!(
            state
                .get_global_variables()?
                .get("GLOBAL_HOST")
                .map(String::as_str),
            Some("https://global.test")
        );

        // 3) Folder CRUD, `_folder.yaml` meta (secret sanitization), move/rename/duplicate/delete.
        let folder_a = state.create_workspace_folder("", "Orders")?;
        let CollectionNodeDto::Folder {
            relative_path: Some(folder_a_path),
            ..
        } = folder_a
        else {
            return Err("expected folder node with relativePath".to_owned());
        };
        let folder_b = state.create_workspace_folder("", "Archive")?;
        let CollectionNodeDto::Folder {
            relative_path: Some(folder_b_path),
            ..
        } = folder_b
        else {
            return Err("expected folder B".to_owned());
        };

        let meta_updated = state.save_folder_meta(SaveFolderMetaArgsDto {
            relative_path: folder_a_path.clone(),
            name: Some("Orders API".to_owned()),
            headers: Some(vec![HeaderItemDto {
                name: "X-Folder-Scope".to_owned(),
                value: "orders".to_owned(),
                enabled: true,
            }]),
            auth: Some(FolderAuthConfigDto {
                scheme: "bearer".to_owned(),
                params: BTreeMap::from([
                    ("token".to_owned(), "{{ secret.FOLDER_TOK }}".to_owned()),
                    (
                        "password".to_owned(),
                        "plaintext_must_not_persist".to_owned(),
                    ),
                ]),
            }),
            variables: Some(BTreeMap::from([
                ("SHARED".to_owned(), "from_folder".to_owned()),
                ("FOLDER_TAG".to_owned(), "v3-orders".to_owned()),
            ])),
        })?;
        assert!(matches!(
            meta_updated,
            CollectionNodeDto::Folder {
                ref headers,
                auth: Some(_),
                ref variables,
                ..
            } if headers.len() == 1 && variables.contains_key("FOLDER_TAG")
        ));
        let folder_yaml_raw = std::fs::read_to_string(ws.join(&folder_a_path).join("_folder.yaml"))
            .map_err(|e| e.to_string())?;
        assert!(!folder_yaml_raw.contains("plaintext_must_not_persist"));
        assert!(folder_yaml_raw.contains("{{ secret.FOLDER_TOK }}"));

        // Reject moving folder into itself and reject moving `_folder.yaml`.
        assert!(
            state
                .move_workspace_node(&folder_a_path, &folder_a_path)
                .is_err()
        );
        assert!(
            state
                .move_workspace_node(&format!("{folder_a_path}/_folder.yaml"), &folder_b_path)
                .is_err()
        );

        // Save full request inside folder_a.
        let saved_req = state.save_workspace_request(
            &format!("{folder_a_path}/create_order.req.yaml"),
            SaveWorkspaceRequestSpecDto {
                name: "Create Order".to_owned(),
                method: Some("POST".to_owned()),
                url: Some("{{ env.BASE_URL }}/orders/{{ env.ROW_ID }}".to_owned()),
                description: Some("Creates an order".to_owned()),
                body_mode: Some("json".to_owned()),
                body: Some(r#"{"tag":"{{ env.FOLDER_TAG }}","item":"{{ env.ITEM }}"}"#.to_owned()),
                header_items: Some(vec![
                    HeaderItemDto {
                        name: "X-Req-Custom".to_owned(),
                        value: "yes".to_owned(),
                        enabled: true,
                    },
                    HeaderItemDto {
                        name: "X-Disabled".to_owned(),
                        value: "no".to_owned(),
                        enabled: false,
                    },
                ]),
                assertions: Some(vec![RequestAssertionDto {
                    id: "a1".to_owned(),
                    target: "status".to_owned(),
                    expression: String::new(),
                    operator: "eq".to_owned(),
                    expected: "200".to_owned(),
                    enabled: true,
                }]),
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;
        let CollectionNodeDto::Request(req_box) = saved_req else {
            return Err("expected request node".to_owned());
        };
        let req_rel = req_box
            .relative_path
            .clone()
            .ok_or_else(|| "missing relativePath".to_owned())?;
        assert_eq!(req_box.header_items.len(), 2);
        assert!(req_box.inherited_from_folder.is_some());

        // Variable inspection popover includes global, folder, runtime, and vault layers.
        state.set_vault_secret("FOLDER_TOK", "super_secret_folder_tok".to_owned())?;
        let preview = state.resolve_request_preview_with_folder(
            "{{ env.GLOBAL_HOST }}/{{ env.FOLDER_TAG }}/{{ env.SHARED }}",
            &[],
            None,
            Some(&BTreeMap::from([("EPHEM".to_owned(), "1".to_owned())])),
            Some(&req_rel),
        )?;
        assert!(
            preview
                .variables
                .iter()
                .any(|v| v.key == "GLOBAL_HOST" && v.layer == "global")
        );
        assert!(
            preview.variables.iter().any(|v| v.key == "SHARED"
                && v.layer == "folder"
                && v.masked_value == "from_folder")
        );
        assert!(
            preview
                .variables
                .iter()
                .any(|v| v.key == "EPHEM" && v.layer == "runtime")
        );
        assert!(
            preview
                .variables
                .iter()
                .any(|v| v.key == "FOLDER_TOK" && v.layer == "vault" && v.is_secret)
        );

        // Save response example + serve_examples_in_mock.
        let with_ex = state.save_response_example(
            &req_rel,
            SaveResponseExampleInputDto {
                id: Some("ex_ok".to_owned()),
                name: "Order Created".to_owned(),
                status: 200,
                headers: vec![("content-type".to_owned(), "application/json".to_owned())],
                body: r#"{"created":true}"#.to_owned(),
                content_type: Some("application/json".to_owned()),
            },
        )?;
        assert!(matches!(
            with_ex,
            CollectionNodeDto::Request(ref r) if r.examples.len() == 1
        ));

        let ex_mock = state.serve_examples_in_mock(Some(0)).await?;
        assert!(ex_mock.running);
        assert!(!ex_mock.routes.is_empty());
        let _ = state.stop_mock_server().await;

        // Data-driven collection runner (CSV rows + folder inheritance + JUnit XML + JSON report).
        let mock = state
            .start_mock_server(
                0,
                vec![
                    MockRouteConfigDto {
                        id: "r1".to_owned(),
                        method: "POST".to_owned(),
                        path: "/orders/101".to_owned(),
                        status: 200,
                        latency_ms: 0,
                        error_rate: 0.0,
                        body: r#"{"id":101,"ok":true}"#.to_owned(),
                        enabled: true,
                    },
                    MockRouteConfigDto {
                        id: "r2".to_owned(),
                        method: "POST".to_owned(),
                        path: "/orders/102".to_owned(),
                        status: 200,
                        latency_ms: 0,
                        error_rate: 0.0,
                        body: r#"{"id":102,"ok":true}"#.to_owned(),
                        enabled: true,
                    },
                ],
            )
            .await?;
        state.save_environment(EnvironmentFileDto {
            name: "sandbox".to_owned(),
            is_production: false,
            variables: BTreeMap::from([(
                "BASE_URL".to_owned(),
                format!("http://{}", mock.listen_addr),
            )]),
        })?;

        // Execute single request with folder inheritance + verify sentHeaders redaction.
        let mut exec_args = execute_args(
            Vec::new(),
            Some(r#"{"x":"{{ env.FOLDER_TAG }}"}"#.to_owned()),
        );
        exec_args.url = "{{ env.BASE_URL }}/orders/101".to_owned();
        exec_args.env_name = Some("sandbox".to_owned());
        exec_args.relative_path = Some(req_rel.clone());
        let exec_summary = state.execute_http_request(exec_args).await?;
        assert_eq!(exec_summary.status, 200);
        assert!(
            exec_summary
                .sent_headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("x-folder-scope") && v == "orders")
        );
        assert!(
            exec_summary
                .sent_headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("authorization") && v == "Bearer ••••")
        );

        let csv_report = state
            .run_collection_with_options(RunCollectionOptionsDto {
                folder_path: Some(folder_a_path.clone()),
                env_name: Some("sandbox".to_owned()),
                stop_on_error: false,
                iterations: None,
                delay_ms: Some(0),
                data_csv: Some("ROW_ID,ITEM\n101,Widget\n102,Gadget\n".to_owned()),
                data_json: None,
            })
            .await?;
        assert_eq!(csv_report.iterations, 2);
        assert_eq!(csv_report.total, 2);
        assert_eq!(csv_report.passed, 2);
        assert_eq!(csv_report.failed, 0);
        assert!(csv_report.junit_xml.contains("<testsuite"));
        assert!(csv_report.report_json.contains("\"iterations\": 2"));
        let _ = state.stop_mock_server().await;

        // Duplicate, rename, move, and delete folder.
        let dup = state.duplicate_workspace_request(&req_rel)?;
        let CollectionNodeDto::Request(dup_box) = dup else {
            return Err("expected duplicated request".to_owned());
        };
        assert_ne!(dup_box.id, req_box.id);
        let dup_rel = dup_box.relative_path.unwrap_or_default();

        let moved = state.move_workspace_node(&dup_rel, &folder_b_path)?;
        let CollectionNodeDto::Request(moved_box) = moved else {
            return Err("expected moved request".to_owned());
        };
        let moved_rel = moved_box.relative_path.unwrap_or_default();
        assert!(moved_rel.starts_with(&format!("{folder_b_path}/")));

        let renamed = state.rename_workspace_node(&moved_rel, "Archived Order")?;
        assert!(matches!(
            renamed,
            CollectionNodeDto::Request(ref r) if r.name == "Archived Order"
        ));

        state.delete_response_example(&req_rel, "ex_ok")?;
        state.delete_workspace_folder(&folder_b_path)?;
        assert!(!ws.join(&folder_b_path).exists());

        // Export & OpenAPI bidirectional sync wrappers work cleanly.
        let exported = state.export_workspace_collection("insomnia_v4", true)?;
        assert!(exported.request_count >= 1);
        let openapi_yaml = state.generate_openapi_from_workspace(Some("V3 API"), Some("1.0.0"))?;
        assert!(openapi_yaml.contains("openapi: 3.1.0"));
        let synced =
            state.generate_collection_from_openapi(&openapi_yaml, Some("openapi_synced"))?;
        assert!(synced.requests_created >= 1);
        let mock_routes = generate_mock_routes_from_openapi_standalone(&openapi_yaml)?;
        assert!(!mock_routes.is_empty());

        let _ = std::fs::remove_dir_all(&base);
        Ok(())
    }

    fn fresh_workspace_state(label: &str) -> Result<(AppCoreState, PathBuf, PathBuf), String> {
        let spill = std::env::temp_dir().join(format!("radome-{label}-spill-{}", Ulid::new()));
        let ws = std::env::temp_dir().join(format!("radome-{label}-ws-{}", Ulid::new()));
        let engine = HttpEngine::new(spill.clone()).map_err(|e| e.to_string())?;
        let state = AppCoreState::new(engine);
        state.init_workspace(ws.to_string_lossy().into_owned(), "Test WS")?;
        Ok((state, ws, spill))
    }

    #[test]
    fn save_workspace_request_non_http_omits_http_section() -> Result<(), String> {
        let (state, ws, spill) = fresh_workspace_state("nonhttp")?;
        let rel = "collections/graphql/query.req.yaml";
        state.save_workspace_request(
            rel,
            SaveWorkspaceRequestSpecDto {
                name: "Query".to_owned(),
                protocol: Some("graphql".to_owned()),
                graphql: Some(GraphqlSpecDto {
                    endpoint: "https://api.example/graphql".to_owned(),
                    query: "{ ping }".to_owned(),
                    ..GraphqlSpecDto::default()
                }),
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;

        let spec: RequestSpec = read_yaml(&ws.join(rel)).map_err(|e| e.to_string())?;
        assert!(spec.http.is_none());
        assert_eq!(
            spec.graphql.as_ref().map(|g| g.endpoint.as_str()),
            Some("https://api.example/graphql")
        );

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn save_workspace_request_preserves_omitted_tags_and_description() -> Result<(), String> {
        let (state, ws, spill) = fresh_workspace_state("preserve")?;
        let rel = "collections/demo/preserve.req.yaml";
        state.save_workspace_request(
            rel,
            SaveWorkspaceRequestSpecDto {
                name: "Preserve".to_owned(),
                protocol: Some("http".to_owned()),
                method: Some("GET".to_owned()),
                url: Some("https://example.test/one".to_owned()),
                description: Some("Keep me".to_owned()),
                tags: vec!["smoke".to_owned(), "v1".to_owned()],
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;
        state.save_workspace_request(
            rel,
            SaveWorkspaceRequestSpecDto {
                name: "Preserve".to_owned(),
                protocol: Some("http".to_owned()),
                method: Some("POST".to_owned()),
                url: Some("https://example.test/two".to_owned()),
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;

        let spec: RequestSpec = read_yaml(&ws.join(rel)).map_err(|e| e.to_string())?;
        assert_eq!(spec.tags, vec!["smoke".to_owned(), "v1".to_owned()]);
        assert_eq!(spec.description.as_deref(), Some("Keep me"));
        let http = spec
            .http
            .as_ref()
            .ok_or_else(|| "missing http".to_owned())?;
        assert_eq!(http.method, "POST");
        assert_eq!(http.url, "https://example.test/two");

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn delete_workspace_request_only_deletes_req_yaml_files() -> Result<(), String> {
        let (state, ws, spill) = fresh_workspace_state("delete-req")?;
        let folder = state.create_workspace_folder("", "Demo")?;
        let CollectionNodeDto::Folder {
            relative_path: Some(folder_rel),
            ..
        } = folder
        else {
            return Err("expected folder node".to_owned());
        };
        state.save_workspace_request(
            &format!("{folder_rel}/ping.req.yaml"),
            SaveWorkspaceRequestSpecDto {
                name: "Ping".to_owned(),
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;
        state.save_folder_meta(SaveFolderMetaArgsDto {
            relative_path: folder_rel.clone(),
            name: Some("Demo".to_owned()),
            ..SaveFolderMetaArgsDto::default()
        })?;
        assert!(state.delete_workspace_request(&folder_rel).is_err());
        assert!(
            state
                .delete_workspace_request(&format!("{folder_rel}/_folder.yaml"))
                .is_err()
        );
        assert!(ws.join(&folder_rel).join("_folder.yaml").is_file());
        state.delete_workspace_request(&format!("{folder_rel}/ping.req.yaml"))?;
        assert!(!ws.join(&folder_rel).join("ping.req.yaml").exists());

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn save_folder_meta_none_scheme_persists_explicit_override() -> Result<(), String> {
        let (state, ws, spill) = fresh_workspace_state("folder-none")?;
        let folder = state.create_workspace_folder("", "NoAuth")?;
        let CollectionNodeDto::Folder {
            relative_path: Some(folder_rel),
            ..
        } = folder
        else {
            return Err("expected folder node".to_owned());
        };
        state.save_folder_meta(SaveFolderMetaArgsDto {
            relative_path: folder_rel.clone(),
            auth: Some(FolderAuthConfigDto {
                scheme: "none".to_owned(),
                params: BTreeMap::new(),
            }),
            ..SaveFolderMetaArgsDto::default()
        })?;

        let spec: radome_core::FolderSpec =
            read_yaml(&ws.join(&folder_rel).join("_folder.yaml")).map_err(|e| e.to_string())?;
        assert_eq!(spec.auth.as_ref().map(|a| a.scheme.as_str()), Some("none"));

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn list_workspace_tree_skips_corrupted_yaml_files() -> Result<(), String> {
        let (state, ws, spill) = fresh_workspace_state("resilient-tree")?;
        let folder = state.create_workspace_folder("", "Resilient")?;
        let CollectionNodeDto::Folder {
            relative_path: Some(folder_rel),
            ..
        } = folder
        else {
            return Err("expected folder".to_owned());
        };
        std::fs::write(
            ws.join(&folder_rel).join("broken.req.yaml"),
            ":::invalid: [",
        )
        .map_err(|e| e.to_string())?;
        state.save_workspace_request(
            &format!("{folder_rel}/good.req.yaml"),
            SaveWorkspaceRequestSpecDto {
                name: "Good Req".to_owned(),
                method: Some("GET".to_owned()),
                url: Some("https://example.test/ok".to_owned()),
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;

        let tree = state.list_workspace_tree()?;
        let found = tree.iter().any(|n| match n {
            CollectionNodeDto::Folder { children, .. } => children.iter().any(|c| match c {
                CollectionNodeDto::Request(r) => r.name == "Good Req",
                CollectionNodeDto::Folder { .. } => false,
            }),
            CollectionNodeDto::Request(_) => false,
        });
        assert!(found);

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[test]
    fn api_key_in_location_is_case_insensitive() -> Result<(), String> {
        let (state, ws, spill) = fresh_workspace_state("apikey-case")?;
        let mut auth = AuthConfigDto::default();
        auth.auth_type = "api_key".to_owned();
        auth.api_key_name = Some("api_key".to_owned());
        auth.api_key_value = Some("abc123".to_owned());
        auth.api_key_in = Some("Query".to_owned());
        let mut url = "https://example.test/items".to_owned();
        let mut headers = Vec::new();
        apply_auth_config(&state, &auth, "GET", &mut url, &mut headers, b"")?;
        assert!(url.contains("api_key=abc123"));

        let mut cookie_auth = AuthConfigDto::default();
        cookie_auth.auth_type = "api_key".to_owned();
        cookie_auth.api_key_name = Some("sid".to_owned());
        cookie_auth.api_key_value = Some("xyz".to_owned());
        cookie_auth.api_key_in = Some("COOKIE".to_owned());
        apply_auth_config(&state, &cookie_auth, "GET", &mut url, &mut headers, b"")?;
        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "Cookie" && v.contains("sid=xyz"))
        );

        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn explicit_request_auth_none_disables_inherited_folder_auth() -> Result<(), String> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let server = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req_str = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                    let has_auth = req_str.contains("\r\nauthorization:");
                    let body = format!("{{\"hasAuth\":{has_auth}}}");
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let (state, ws, spill) = fresh_workspace_state("auth-none-override")?;
        state.set_vault_secret("FOLDER_TOK", "secret-folder-token".to_owned())?;
        let folder = state.create_workspace_folder("", "Secured")?;
        let CollectionNodeDto::Folder {
            relative_path: Some(folder_rel),
            ..
        } = folder
        else {
            return Err("expected folder".to_owned());
        };
        state.save_folder_meta(SaveFolderMetaArgsDto {
            relative_path: folder_rel.clone(),
            auth: Some(FolderAuthConfigDto {
                scheme: "bearer".to_owned(),
                params: BTreeMap::from([(
                    "token".to_owned(),
                    "{{ secret.FOLDER_TOK }}".to_owned(),
                )]),
            }),
            ..SaveFolderMetaArgsDto::default()
        })?;

        // 1) `inherit` (or omitted auth) inherits the folder Bearer token.
        let mut inherit_auth = AuthConfigDto::default();
        inherit_auth.auth_type = "inherit".to_owned();
        let inherited_res = state
            .execute_http_request(ExecuteHttpArgs {
                method: "GET".to_owned(),
                url: format!("http://{addr}/check"),
                headers: Vec::new(),
                body: None,
                auth: Some(inherit_auth),
                tls: None,
                proxy: None,
                body_mode: None,
                multipart_fields: None,
                binary_file_path: None,
                binary_data_base64: None,
                binary_file_name: None,
                binary_content_type: None,
                env_name: None,
                env_overrides: None,
                use_cookie_jar: Some(false),
                folder_path: Some(folder_rel.clone()),
                relative_path: None,
                follow_redirects: None,
                max_redirects: None,
                timeout_ms: None,
            })
            .await?;
        assert!(
            inherited_res
                .preview_text
                .as_deref()
                .unwrap_or("")
                .contains("\"hasAuth\":true")
        );

        // 2) Explicit `none` suppresses the inherited folder Bearer token.
        let mut none_auth = AuthConfigDto::default();
        none_auth.auth_type = "none".to_owned();
        let opt_out_res = state
            .execute_http_request(ExecuteHttpArgs {
                method: "GET".to_owned(),
                url: format!("http://{addr}/check"),
                headers: Vec::new(),
                body: None,
                auth: Some(none_auth),
                tls: None,
                proxy: None,
                body_mode: None,
                multipart_fields: None,
                binary_file_path: None,
                binary_data_base64: None,
                binary_file_name: None,
                binary_content_type: None,
                env_name: None,
                env_overrides: None,
                use_cookie_jar: Some(false),
                folder_path: Some(folder_rel),
                relative_path: None,
                follow_redirects: None,
                max_redirects: None,
                timeout_ms: None,
            })
            .await?;
        assert!(
            opt_out_res
                .preview_text
                .as_deref()
                .unwrap_or("")
                .contains("\"hasAuth\":false")
        );

        server.abort();
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }

    #[tokio::test]
    async fn runner_fails_unknown_assertion_sanitizes_junit_and_warns_truncated_rows()
    -> Result<(), String> {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| e.to_string())?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        let server = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let body = "ok\x00\x07\x1b";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let (state, ws, spill) = fresh_workspace_state("runner-hardening")?;
        state.save_workspace_request(
            "collections/check.req.yaml",
            SaveWorkspaceRequestSpecDto {
                name: "Ctrl\x00Check".to_owned(),
                method: Some("GET".to_owned()),
                url: Some(format!("http://{addr}/ctrl")),
                assertions: Some(vec![workspace_ops::RequestAssertionDto {
                    id: "a1".to_owned(),
                    target: "bogus_target".to_owned(),
                    expression: String::new(),
                    operator: "eq".to_owned(),
                    expected: "200".to_owned(),
                    enabled: true,
                }]),
                ..SaveWorkspaceRequestSpecDto::default()
            },
        )?;

        let mut rows_json = String::from("[");
        for i in 0..105usize {
            if i > 0 {
                rows_json.push(',');
            }
            let _ = std::fmt::Write::write_fmt(&mut rows_json, format_args!("{{\"i\":{i}}}"));
        }
        rows_json.push(']');

        let report = state
            .run_collection_with_options(RunCollectionOptionsDto {
                folder_path: None,
                env_name: None,
                stop_on_error: true,
                iterations: None,
                delay_ms: None,
                data_csv: None,
                data_json: Some(rows_json),
            })
            .await?;

        assert_eq!(report.failed, 1);
        assert!(
            report.cases[0]
                .failures
                .iter()
                .any(|f| f.contains("unsupported assertion target"))
        );
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("truncated"));
        assert!(!report.junit_xml.contains('\x00'));
        assert!(!report.junit_xml.contains('\x07'));

        server.abort();
        let _ = std::fs::remove_dir_all(&ws);
        let _ = std::fs::remove_dir_all(&spill);
        Ok(())
    }
}
