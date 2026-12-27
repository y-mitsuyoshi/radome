//! Headless Axum web-bridge server for Radome.
//!
//! Serves the unmodified production `apps/desktop/dist` bundle while injecting a
//! runtime-only `window.__TAURI_INTERNALS__` shim on `index.html` responses that
//! dispatches all 69 Tauri IPC commands to the real `radome-app-core` Rust backend.
//!
//! Security model: the binary binds to loopback by default (`127.0.0.1:1420`,
//! overridable through `RADOME_BIND` for containerized demos), and every route
//! enforces a loopback `Host` allowlist (`localhost`, `127.0.0.1`, `[::1]`) to
//! block DNS-rebinding and non-loopback access. IPC routes additionally require
//! the per-boot bridge token (constant-time compared), a same-origin
//! `Sec-Fetch-Site` when present, and an allowlisted `Origin` host that matches
//! `Host` when an `Origin` header is present.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use radome_app_core::{
    AiSendArgsDto, AppCoreState, CookieEntryDto, DEFAULT_URI_COUNT, DEFAULT_URI_START_LINE,
    EnvironmentFileDto, ExecuteHttpArgs, FolderAuthConfigDto, GraphQlRequestArgsDto,
    GrpcRequestArgsDto, HeaderItemDto, McpServerConfigDto, MockRouteConfigDto, OAuth2FetchArgs,
    PayloadUriError, RunCollectionOptionsDto, SaveFolderMetaArgsDto, SaveResponseExampleInputDto,
    SaveWorkspaceRequestSpecDto, ScriptRunArgsDto, TeamPolicyDto, UpdateWorkspaceConfigArgsDto,
    cleanup_stale_spill_files, default_global_env_path, execute_grpc_request_standalone,
    generate_mock_routes_from_openapi_standalone, import_collection_standalone,
    is_valid_execution_id, lint_openapi_spec_standalone, payload_security_headers_for_content_type,
    preview_migration_standalone, reflect_grpc_services_standalone, run_quickjs_script_standalone,
};
use radome_core::WorkspaceAiPolicy;
use radome_protocols::{HttpEngine, MAX_LINES_PER_READ};
use rand::RngCore as _;
use rand::rngs::OsRng;
use serde::Deserialize;
use serde_json::Value;
use url::Url;

const BRIDGE_TOKEN_HEADER: &str = "x-radome-bridge-token";
const SEC_FETCH_SITE_HEADER: &str = "sec-fetch-site";
/// Loopback hostnames permitted in the `Host`/`Origin` headers of bridge requests.
const ALLOWED_LOOPBACK_HOSTS: &[&str] = &["localhost", "127.0.0.1", "[::1]", "::1"];
/// Maximum accepted IPC request body size; large enough for workspace imports and
/// saved-response example batches while still bounding memory per request.
const MAX_IPC_BODY_BYTES: usize = 64 * 1024 * 1024;
const DEMO_SEED_SECRET_NAME: &str = "DEMO_API_KEY";
const DEMO_SEED_SECRET_VALUE: &str = "radome_demo_sk_9f8e7d6c5b4a3210";

const BRIDGE_JS: &str = r#"(() => {
  const meta = document.querySelector('meta[name="radome-bridge-token"]');
  const token = meta ? meta.getAttribute("content") || "" : "";
  const callbacks = new Map();
  let nextCallbackId = 1;

  window.__TAURI_INTERNALS__ = {
    async invoke(cmd, args) {
      const response = await fetch("/__radome_ipc/" + encodeURIComponent(cmd), {
        method: "POST",
        credentials: "same-origin",
        headers: {
          "Content-Type": "application/json",
          "X-Radome-Bridge-Token": token,
        },
        body: JSON.stringify(args ?? {}),
      });
      if (!response.ok) {
        const text = await response.text();
        throw new Error(text || "Radome bridge IPC failed (" + response.status + ")");
      }
      if (cmd === "read_payload_lines" || cmd === "read_payload_raw_slice") {
        return await response.arrayBuffer();
      }
      return await response.json();
    },
    transformCallback(callback, once) {
      const id = nextCallbackId++;
      callbacks.set(id, { callback, once: Boolean(once) });
      return id;
    },
    unregisterCallback(id) {
      callbacks.delete(id);
    },
    convertFileSrc(filePath, protocol) {
      const raw = String(filePath ?? "");
      if (protocol === "radome-payload") {
        const cleaned = raw
          .replace(/^radome-payload:\/\/localhost\//i, "")
          .replace(/^https?:\/\/radome-payload\.localhost\//i, "")
          .replace(/^\/+/, "");
        const qIdx = cleaned.indexOf("?");
        if (qIdx >= 0) {
          const idPart = cleaned.slice(0, qIdx);
          const queryPart = cleaned.slice(qIdx);
          return "/__radome_payload/" + encodeURIComponent(idPart) + queryPart;
        }
        return "/__radome_payload/" + encodeURIComponent(cleaned);
      }
      return raw;
    },
  };
})();
"#;

/// Configuration for [`ServerState`] and [`build_router`].
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub dist_dir: PathBuf,
    pub spill_dir: PathBuf,
    pub demo_workspace: Option<PathBuf>,
    pub seed_demo_secret: bool,
    /// Optional persistent workspace registry path. When set, the last active workspace is
    /// restored on startup before falling back to the demo workspace.
    pub workspace_registry: Option<PathBuf>,
}

/// Shared runtime state for `radome-server`.
#[derive(Debug)]
pub struct ServerState {
    core: AppCoreState,
    dist_root: Option<PathBuf>,
    bridge_token: String,
}

impl ServerState {
    /// Initializes the real `AppCoreState`, cleans stale spill files, optionally opens the
    /// demo workspace and seeds a sample vault secret, and mints a per-boot bridge token.
    pub fn from_config(config: &ServerConfig) -> Result<Self, String> {
        cleanup_stale_spill_files(&config.spill_dir);
        let http_engine = HttpEngine::new(config.spill_dir.clone())
            .map_err(|err| format!("failed to initialize payload spill directory: {err}"))?;
        let core = AppCoreState::new(http_engine);
        let _ = core.set_workspace_registry_path(config.workspace_registry.clone());
        let global_env_path = config
            .workspace_registry
            .as_ref()
            .and_then(|p| p.parent().map(|d| d.join("global-env.yaml")))
            .or_else(default_global_env_path);
        let _ = core.set_global_env_path(global_env_path);

        let restored = config.workspace_registry.is_some()
            && matches!(core.restore_last_workspace(), Ok(Some(_)));

        let demo_workspace_present = config
            .demo_workspace
            .as_ref()
            .is_some_and(|ws_dir| ws_dir.exists());

        if !restored
            && let Some(ws_dir) = &config.demo_workspace
            && demo_workspace_present
            && let Err(err) = core.open_or_init_workspace(ws_dir, "Radome Docker Demo")
        {
            let mut stderr = std::io::stderr();
            let _ = writeln!(
                stderr,
                "radome-server: failed to open demo workspace {}: {err}",
                ws_dir.display()
            );
        }

        if config.seed_demo_secret && demo_workspace_present {
            let _ =
                core.seed_vault_secret_if_empty(DEMO_SEED_SECRET_NAME, DEMO_SEED_SECRET_VALUE)?;
        }

        let dist_root = std::fs::canonicalize(&config.dist_dir).ok();
        let bridge_token = generate_bridge_token();

        Ok(Self {
            core,
            dist_root,
            bridge_token,
        })
    }

    /// Returns the per-boot bridge token (used by tests and HTML runtime injection).
    pub fn bridge_token(&self) -> &str {
        &self.bridge_token
    }

    /// Returns a reference to the underlying [`AppCoreState`].
    pub const fn core(&self) -> &AppCoreState {
        &self.core
    }
}

/// Builds the Axum router exposing healthz, runtime bridge JS, authenticated IPC,
/// raw/range payload streaming, and path-traversal-guarded static asset serving.
/// Every route (including the static/SPA fallback) is gated by the loopback `Host`
/// allowlist middleware.
pub fn build_router(state: Arc<ServerState>) -> Router {
    Router::new()
        .route("/healthz", get(healthz_handler))
        .route("/__radome_bridge.js", get(bridge_js_handler))
        .route(
            "/__radome_ipc/{cmd}",
            post(ipc_handler).layer(DefaultBodyLimit::max(MAX_IPC_BODY_BYTES)),
        )
        .route("/__radome_payload/{id}", get(payload_handler))
        .route("/", get(index_handler))
        .fallback(get(static_or_spa_handler))
        .with_state(state)
        .layer(middleware::from_fn(enforce_loopback_host))
}

fn generate_bridge_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&left, &right) in a.iter().zip(b.iter()) {
        diff |= left ^ right;
    }
    diff == 0
}

/// Parses a `Host` header value (`host`, `host:port`, `[::1]`, `[::1]:port`) into a
/// lowercase hostname and port. Rejects userinfo/path/query/fragment/whitespace/control
/// characters so crafted values cannot be reinterpreted by the URL parser.
fn parse_host_authority(host_header: &str, scheme: &str) -> Option<(String, u16)> {
    let trimmed = host_header.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|ch| {
            ch.is_control() || ch.is_whitespace() || matches!(ch, '@' | '/' | '\\' | '?' | '#')
        })
    {
        return None;
    }
    let parsed = Url::parse(&format!("{scheme}://{trimmed}/")).ok()?;
    let host_part = parsed.host_str()?.to_ascii_lowercase();
    let port = parsed.port_or_known_default()?;
    Some((host_part, port))
}

fn is_allowed_loopback_host(host: &str) -> bool {
    ALLOWED_LOOPBACK_HOSTS.contains(&host)
}

fn normalize_host_header(host: &str, scheme: &str) -> Option<String> {
    let (host_part, port) = parse_host_authority(host, scheme)?;
    Some(format!("{host_part}:{port}"))
}

/// Global middleware enforcing the loopback `Host` allowlist on every route.
async fn enforce_loopback_host(request: Request, next: Next) -> Response {
    let Some(host_header) = request
        .headers()
        .get(HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return text_error_response(StatusCode::FORBIDDEN, "missing or invalid Host header");
    };
    let Some((host_name, _port)) = parse_host_authority(host_header, "http") else {
        return text_error_response(StatusCode::FORBIDDEN, "invalid Host header");
    };
    if !is_allowed_loopback_host(&host_name) {
        return text_error_response(
            StatusCode::FORBIDDEN,
            "Host header is not an allowed loopback host",
        );
    }
    next.run(request).await
}

fn verify_ipc_request(
    headers: &HeaderMap,
    expected_token: &str,
) -> Result<(), (StatusCode, String)> {
    let actual_token = headers
        .get(BRIDGE_TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            (
                StatusCode::FORBIDDEN,
                "missing X-Radome-Bridge-Token header".to_owned(),
            )
        })?;
    if !constant_time_eq(actual_token.as_bytes(), expected_token.as_bytes()) {
        return Err((
            StatusCode::FORBIDDEN,
            "invalid X-Radome-Bridge-Token".to_owned(),
        ));
    }

    let host_header = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            (
                StatusCode::FORBIDDEN,
                "missing or invalid Host header".to_owned(),
            )
        })?;
    let (host_name, _host_port) = parse_host_authority(host_header, "http")
        .ok_or_else(|| (StatusCode::FORBIDDEN, "invalid Host header".to_owned()))?;
    if !is_allowed_loopback_host(&host_name) {
        return Err((
            StatusCode::FORBIDDEN,
            format!("IPC Host {host_name} is not an allowed loopback host"),
        ));
    }

    if let Some(sec_fetch_site) = headers.get(SEC_FETCH_SITE_HEADER) {
        let site = sec_fetch_site.to_str().unwrap_or("");
        if !site.eq_ignore_ascii_case("same-origin") {
            return Err((
                StatusCode::FORBIDDEN,
                format!("cross-site IPC request rejected (Sec-Fetch-Site: {site})"),
            ));
        }
    }

    if let Some(origin_header) = headers.get(ORIGIN) {
        let origin_str = origin_header
            .to_str()
            .map_err(|_| (StatusCode::FORBIDDEN, "invalid Origin header".to_owned()))?;
        let origin_url = Url::parse(origin_str)
            .map_err(|_| (StatusCode::FORBIDDEN, "malformed Origin header".to_owned()))?;
        let scheme = origin_url.scheme();
        if !matches!(scheme, "http" | "https") {
            return Err((
                StatusCode::FORBIDDEN,
                "unsupported Origin scheme".to_owned(),
            ));
        }
        let origin_host = origin_url
            .host_str()
            .ok_or_else(|| (StatusCode::FORBIDDEN, "Origin missing host".to_owned()))?
            .to_ascii_lowercase();
        if !is_allowed_loopback_host(&origin_host) {
            return Err((
                StatusCode::FORBIDDEN,
                format!("IPC Origin host {origin_host} is not an allowed loopback host"),
            ));
        }
        let origin_port = origin_url
            .port_or_known_default()
            .ok_or_else(|| (StatusCode::FORBIDDEN, "Origin missing port".to_owned()))?;
        let origin_authority = format!("{origin_host}:{origin_port}");

        let host_authority = normalize_host_header(host_header, scheme)
            .ok_or_else(|| (StatusCode::FORBIDDEN, "invalid Host header".to_owned()))?;
        if origin_authority != host_authority {
            return Err((
                StatusCode::FORBIDDEN,
                format!(
                    "cross-origin IPC request rejected (Origin {origin_authority} != Host {host_authority})"
                ),
            ));
        }
    }

    Ok(())
}

async fn healthz_handler(State(state): State<Arc<ServerState>>) -> Response {
    let body = serde_json::json!({
        "status": "ok",
        "service": "radome-server",
        "workspace_loaded": state.core.has_workspace(),
        "dist_dir_ready": state.dist_root.as_ref().is_some_and(|dir| dir.join("index.html").is_file()),
    });
    json_ok_response(&body)
}

async fn bridge_js_handler() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/javascript; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(BRIDGE_JS))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn index_handler(State(state): State<Arc<ServerState>>) -> Response {
    serve_injected_index(&state)
}

async fn static_or_spa_handler(State(state): State<Arc<ServerState>>, uri: Uri) -> Response {
    let raw_path = uri.path();
    let trimmed = raw_path.trim_start_matches('/');
    if trimmed.is_empty() || trimmed == "index.html" {
        return serve_injected_index(&state);
    }

    let Some(dist_root) = &state.dist_root else {
        return (StatusCode::NOT_FOUND, "frontend dist directory not found").into_response();
    };

    if let Some(file_path) = resolve_safe_static_path(dist_root, trimmed) {
        match tokio::fs::read(&file_path).await {
            Ok(bytes) => {
                let mime = mime_for_path(&file_path);
                return Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, mime)
                    .header("x-content-type-options", "nosniff")
                    .body(Body::from(bytes))
                    .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
            }
            Err(_) => return (StatusCode::NOT_FOUND, "asset not found").into_response(),
        }
    }

    // Reject path traversal attempts explicitly with 400.
    if raw_path.contains("..") || raw_path.contains('\\') || raw_path.contains('\0') {
        return (StatusCode::BAD_REQUEST, "invalid static path").into_response();
    }

    (StatusCode::NOT_FOUND, "not found").into_response()
}

fn serve_injected_index(state: &ServerState) -> Response {
    let Some(dist_root) = &state.dist_root else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "RADOME_DIST_DIR is not configured or missing index.html",
        )
            .into_response();
    };
    let index_path = dist_root.join("index.html");
    let Ok(html) = std::fs::read_to_string(&index_path) else {
        return (StatusCode::NOT_FOUND, "dist/index.html not found").into_response();
    };
    let injected = inject_bridge_into_html(&html, &state.bridge_token);
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(injected))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Injects the per-boot bridge meta tag and script into `index.html` at runtime without
/// modifying any file on disk.
pub fn inject_bridge_into_html(html: &str, token: &str) -> String {
    let snippet = format!(
        "<meta name=\"radome-bridge-token\" content=\"{token}\" /><script src=\"/__radome_bridge.js\"></script>"
    );
    let lower = html.to_ascii_lowercase();
    if let Some(head_start) = lower.find("<head")
        && let Some(rel_end) = lower[head_start..].find('>')
    {
        let insert_at = head_start + rel_end + 1;
        let mut out = String::with_capacity(html.len() + snippet.len() + 2);
        out.push_str(&html[..insert_at]);
        out.push('\n');
        out.push_str(&snippet);
        out.push_str(&html[insert_at..]);
        return out;
    }
    format!("{snippet}\n{html}")
}

fn resolve_safe_static_path(dist_root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\\') || rel.contains('\0') {
        return None;
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return None;
    }
    let mut clean = PathBuf::new();
    for component in rel_path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let candidate = dist_root.join(clean);
    let canonical = std::fs::canonicalize(&candidate).ok()?;
    if !canonical.starts_with(dist_root) || !canonical.is_file() {
        return None;
    }
    Some(canonical)
}

fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("tiff" | "tif") => "image/tiff",
        Some("heic") => "image/heic",
        Some("heif") => "image/heif",
        Some("pdf") => "application/pdf",
        Some("xml") => "application/xml; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn payload_handler(
    State(state): State<Arc<ServerState>>,
    AxumPath(id): AxumPath<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if !is_valid_execution_id(&id) {
        return payload_error_response(PayloadUriError::BadRequest(
            "invalid execution id".to_owned(),
        ));
    }

    let raw = match params.get("raw").map(String::as_str) {
        None | Some("0" | "false") => false,
        Some("1" | "true") => true,
        Some(_) => {
            return payload_error_response(PayloadUriError::BadRequest(
                "invalid `raw` query parameter".to_owned(),
            ));
        }
    };

    if raw {
        return match state.core.read_raw_payload(&id) {
            Ok((bytes, content_type)) => {
                payload_bytes_response(StatusCode::OK, &content_type, bytes)
            }
            Err(err) => payload_error_response(err),
        };
    }

    let start_line = match params.get("start") {
        Some(raw_start) => match raw_start.parse::<usize>() {
            Ok(v) => v,
            Err(_) => {
                return payload_error_response(PayloadUriError::BadRequest(
                    "invalid `start` query parameter".to_owned(),
                ));
            }
        },
        None => DEFAULT_URI_START_LINE,
    };
    let count = match params.get("count") {
        Some(raw_count) => match raw_count.parse::<usize>() {
            Ok(v) => v.min(MAX_LINES_PER_READ),
            Err(_) => {
                return payload_error_response(PayloadUriError::BadRequest(
                    "invalid `count` query parameter".to_owned(),
                ));
            }
        },
        None => DEFAULT_URI_COUNT,
    };

    match state.core.read_lines(&id, start_line, count) {
        Ok(bytes) => payload_bytes_response(StatusCode::OK, "text/plain; charset=utf-8", bytes),
        Err(err) => payload_error_response(err),
    }
}

fn payload_bytes_response(status: StatusCode, content_type: &str, bytes: Vec<u8>) -> Response {
    let mut builder = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, content_type);
    for (name, value) in payload_security_headers_for_content_type(content_type) {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            builder = builder.header(hn, hv);
        }
    }
    builder
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn payload_error_response(err: PayloadUriError) -> Response {
    let status = StatusCode::from_u16(err.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    payload_bytes_response(
        status,
        "text/plain; charset=utf-8",
        err.into_message().into_bytes(),
    )
}

fn parse_args<T: for<'de> Deserialize<'de>>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|err| format!("invalid IPC arguments: {err}"))
}

fn json_ok_response<T: serde::Serialize>(value: &T) -> Response {
    match serde_json::to_vec(value) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .header(CACHE_CONTROL, "no-store")
            .header("x-content-type-options", "nosniff")
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Err(err) => text_error_response(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

fn text_error_response(status: StatusCode, msg: &str) -> Response {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(msg.to_owned()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn map_json_result<T: serde::Serialize>(res: Result<T, String>) -> Response {
    match res {
        Ok(val) => json_ok_response(&val),
        Err(msg) => text_error_response(StatusCode::BAD_REQUEST, &msg),
    }
}

#[derive(Deserialize)]
struct WrapArgs<T> {
    args: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadPayloadLinesArgs {
    execution_id: String,
    start_line: usize,
    count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadPayloadRawSliceArgs {
    execution_id: String,
    offset: u64,
    length: usize,
}

#[derive(Deserialize)]
struct InitWorkspaceArgs {
    path: String,
    name: String,
    #[serde(default)]
    template: Option<String>,
}

#[derive(Deserialize)]
struct OpenWorkspaceArgs {
    path: String,
}

#[derive(Deserialize)]
struct RemoveWorkspaceEntryArgs {
    path: String,
}

#[derive(Deserialize)]
struct SetVaultSecretArgs {
    name: String,
    value: String,
}

#[derive(Deserialize)]
struct SecretNameArgs {
    name: String,
}

#[derive(Deserialize)]
struct EndpointArgs {
    endpoint: String,
}

#[derive(Deserialize)]
struct UrlArgs {
    url: String,
}

#[derive(Deserialize)]
struct WsSendArgs {
    payload: String,
    format: String,
}

#[derive(Deserialize)]
struct McpConfigArgs {
    config: McpServerConfigDto,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpApproveArgs {
    command_sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpCallToolArgs {
    config: McpServerConfigDto,
    tool_name: String,
    args_json: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportCollectionArgs {
    format: String,
    raw_content: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LintOpenApiArgs {
    spec_yaml: String,
}

#[derive(Deserialize)]
struct StartMockServerArgs {
    port: u16,
    routes: Vec<MockRouteConfigDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewAiScrubArgs {
    policy: WorkspaceAiPolicy,
    endpoint: String,
    model: String,
    raw_prompt: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolvePreviewArgs {
    url: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default)]
    env_name: Option<String>,
    #[serde(default)]
    env_overrides: Option<BTreeMap<String, String>>,
    #[serde(default)]
    folder_path: Option<String>,
    #[serde(default)]
    relative_path: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultPassphraseArgs {
    passphrase: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultRotateArgs {
    current_passphrase: String,
    new_passphrase: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveTeamPolicyArgs {
    policy: TeamPolicyDto,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportTeamBundleArgs {
    #[serde(default)]
    include_encrypted_vault: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportTeamBundleArgs {
    bundle_json: String,
    #[serde(default)]
    overwrite_existing: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewMigrationArgs {
    #[serde(default)]
    format: String,
    raw_content: String,
}

const fn default_true_bool() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplyMigrationArgs {
    #[serde(default)]
    format: String,
    raw_content: String,
    #[serde(default = "default_true_bool")]
    store_secrets_in_vault: bool,
    #[serde(default)]
    target_folder: Option<String>,
}

#[derive(Deserialize)]
struct UpsertCookieArgs {
    cookie: CookieEntryDto,
}

#[derive(Deserialize)]
struct DeleteCookieArgs {
    domain: String,
    path: String,
    name: String,
}

#[derive(Deserialize)]
struct SaveEnvironmentArgs {
    env: EnvironmentFileDto,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveWorkspaceRequestArgs {
    relative_path: String,
    spec: SaveWorkspaceRequestSpecDto,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteWorkspaceRequestArgs {
    relative_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateWorkspaceFolderArgs {
    #[serde(default)]
    relative_path: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunCollectionArgs {
    #[serde(default)]
    folder_path: Option<String>,
    #[serde(default)]
    env_name: Option<String>,
    #[serde(default)]
    stop_on_error: bool,
    #[serde(default)]
    iterations: Option<usize>,
    #[serde(default)]
    delay_ms: Option<u64>,
    #[serde(default)]
    data_csv: Option<String>,
    #[serde(default)]
    data_json: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveWorkspaceNodeArgs {
    source_path: String,
    #[serde(default)]
    target_folder_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameWorkspaceNodeArgs {
    relative_path: String,
    new_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveGlobalVariablesArgs {
    variables: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveFolderMetaIpcArgs {
    relative_path: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    headers: Option<Vec<HeaderItemDto>>,
    #[serde(default)]
    auth: Option<FolderAuthConfigDto>,
    #[serde(default)]
    variables: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveResponseExampleArgs {
    relative_path: String,
    example: SaveResponseExampleInputDto,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteResponseExampleArgs {
    relative_path: String,
    example_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServeExamplesInMockArgs {
    #[serde(default)]
    port: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportWorkspaceCollectionArgs {
    format: String,
    #[serde(default = "default_true_bool")]
    mask_secrets: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenerateCollectionFromOpenApiArgs {
    spec_yaml: String,
    #[serde(default)]
    target_folder: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenerateOpenApiFromWorkspaceArgs {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    version: Option<String>,
}

#[allow(clippy::too_many_lines)]
async fn ipc_handler(
    State(state): State<Arc<ServerState>>,
    AxumPath(cmd): AxumPath<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Err((status, msg)) = verify_ipc_request(&headers, &state.bridge_token) {
        return text_error_response(status, &msg);
    }

    let payload: Value = if body.is_empty() {
        Value::Object(serde_json::Map::new())
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(err) => {
                return text_error_response(
                    StatusCode::BAD_REQUEST,
                    &format!("invalid JSON body: {err}"),
                );
            }
        }
    };

    match cmd.as_str() {
        "execute_http_request" => match parse_args::<WrapArgs<ExecuteHttpArgs>>(payload) {
            Ok(req) => map_json_result(state.core.execute_http_request(req.args).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "read_payload_lines" => match parse_args::<ReadPayloadLinesArgs>(payload) {
            Ok(req) => match state
                .core
                .read_lines(&req.execution_id, req.start_line, req.count)
            {
                Ok(bytes) => {
                    payload_bytes_response(StatusCode::OK, "application/octet-stream", bytes)
                }
                Err(err) => payload_error_response(err),
            },
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "read_payload_raw_slice" => match parse_args::<ReadPayloadRawSliceArgs>(payload) {
            Ok(req) => match state
                .core
                .read_raw_slice(&req.execution_id, req.offset, req.length)
            {
                Ok(bytes) => {
                    payload_bytes_response(StatusCode::OK, "application/octet-stream", bytes)
                }
                Err(err) => payload_error_response(err),
            },
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "init_radome_workspace" => match parse_args::<InitWorkspaceArgs>(payload) {
            Ok(req) => map_json_result(state.core.init_workspace_with_template(
                req.path,
                &req.name,
                req.template.as_deref(),
            )),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "update_workspace_config" => match parse_args::<UpdateWorkspaceConfigArgsDto>(payload) {
            Ok(req) => map_json_result(state.core.update_workspace_config(req)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "open_radome_workspace" => match parse_args::<OpenWorkspaceArgs>(payload) {
            Ok(req) => map_json_result(state.core.open_workspace(req.path)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "list_workspaces" => map_json_result(state.core.list_workspaces()),
        "remove_workspace_entry" => match parse_args::<RemoveWorkspaceEntryArgs>(payload) {
            Ok(req) => map_json_result(state.core.remove_workspace_entry(&req.path)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "list_workspace_tree" => map_json_result(state.core.list_workspace_tree()),
        "list_vault_secrets" => map_json_result(state.core.list_vault_secrets()),
        "set_vault_secret" => match parse_args::<SetVaultSecretArgs>(payload) {
            Ok(req) => map_json_result(state.core.set_vault_secret(&req.name, req.value)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "reveal_vault_secret" => match parse_args::<SecretNameArgs>(payload) {
            Ok(req) => map_json_result(state.core.reveal_vault_secret(&req.name)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "delete_vault_secret" => match parse_args::<SecretNameArgs>(payload) {
            Ok(req) => map_json_result(state.core.delete_vault_secret(&req.name)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "execute_graphql_request" => match parse_args::<WrapArgs<GraphQlRequestArgsDto>>(payload) {
            Ok(req) => map_json_result(state.core.execute_graphql_request(req.args).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "introspect_graphql_schema" => match parse_args::<EndpointArgs>(payload) {
            Ok(req) => map_json_result(state.core.introspect_graphql_schema(req.endpoint).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "execute_grpc_request" => match parse_args::<WrapArgs<GrpcRequestArgsDto>>(payload) {
            Ok(req) => map_json_result(execute_grpc_request_standalone(req.args).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "reflect_grpc_services" => match parse_args::<EndpointArgs>(payload) {
            Ok(req) => map_json_result(reflect_grpc_services_standalone(&req.endpoint)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "ws_connect" => match parse_args::<UrlArgs>(payload) {
            Ok(req) => map_json_result(state.core.ws_connect(req.url).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "ws_send" => match parse_args::<WsSendArgs>(payload) {
            Ok(req) => map_json_result(state.core.ws_send(req.payload, req.format).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "sse_connect" => match parse_args::<UrlArgs>(payload) {
            Ok(req) => map_json_result(state.core.sse_connect(req.url).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "mcp_check_trust" => match parse_args::<McpConfigArgs>(payload) {
            Ok(req) => map_json_result(state.core.mcp_check_trust(req.config)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "mcp_approve_command" => match parse_args::<McpApproveArgs>(payload) {
            Ok(req) => map_json_result(state.core.mcp_approve_command(&req.command_sha256)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "mcp_list_tools" => match parse_args::<McpConfigArgs>(payload) {
            Ok(req) => map_json_result(state.core.mcp_list_tools(req.config).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "mcp_call_tool" => match parse_args::<McpCallToolArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .mcp_call_tool(req.config, req.tool_name, req.args_json)
                    .await,
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "run_quickjs_script" => match parse_args::<WrapArgs<ScriptRunArgsDto>>(payload) {
            Ok(req) => map_json_result(run_quickjs_script_standalone(req.args).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "import_collection" => match parse_args::<ImportCollectionArgs>(payload) {
            Ok(req) => map_json_result(import_collection_standalone(req.format, &req.raw_content)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "lint_openapi_spec" => match parse_args::<LintOpenApiArgs>(payload) {
            Ok(req) => map_json_result(lint_openapi_spec_standalone(&req.spec_yaml)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "start_mock_server" => match parse_args::<StartMockServerArgs>(payload) {
            Ok(req) => map_json_result(state.core.start_mock_server(req.port, req.routes).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "stop_mock_server" => map_json_result(state.core.stop_mock_server().await),
        "git_workspace_status" => map_json_result(state.core.git_workspace_status().await),
        "preview_ai_scrub" => match parse_args::<PreviewAiScrubArgs>(payload) {
            Ok(req) => map_json_result(state.core.preview_ai_scrub(
                req.policy,
                &req.endpoint,
                req.model,
                &req.raw_prompt,
            )),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "send_scrubbed_ai_prompt" => match parse_args::<WrapArgs<AiSendArgsDto>>(payload) {
            Ok(req) => map_json_result(state.core.send_scrubbed_ai_prompt(req.args).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "resolve_request_preview" => match parse_args::<ResolvePreviewArgs>(payload) {
            Ok(req) => map_json_result(state.core.resolve_request_preview_with_folder(
                &req.url,
                &req.headers,
                req.env_name.as_deref(),
                req.env_overrides.as_ref(),
                req.relative_path.as_deref().or(req.folder_path.as_deref()),
            )),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "oauth2_fetch_token" => match parse_args::<WrapArgs<OAuth2FetchArgs>>(payload) {
            Ok(req) => map_json_result(state.core.oauth2_fetch_token(req.args).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "vault_status" => map_json_result(state.core.vault_status()),
        "vault_unlock_or_init" => match parse_args::<VaultPassphraseArgs>(payload) {
            Ok(req) => map_json_result(state.core.vault_unlock_or_init(req.passphrase)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "vault_lock" => map_json_result(state.core.vault_lock()),
        "vault_rotate_passphrase" => match parse_args::<VaultRotateArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .vault_rotate_passphrase(req.current_passphrase, req.new_passphrase),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "get_team_policy" => map_json_result(state.core.get_team_policy()),
        "save_team_policy" => match parse_args::<SaveTeamPolicyArgs>(payload) {
            Ok(req) => map_json_result(state.core.save_team_policy(req.policy)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "export_team_bundle" => match parse_args::<ExportTeamBundleArgs>(payload) {
            Ok(req) => map_json_result(state.core.export_team_bundle(req.include_encrypted_vault)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "import_team_bundle" => match parse_args::<ImportTeamBundleArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .import_team_bundle(&req.bundle_json, req.overwrite_existing),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "preview_migration" => match parse_args::<PreviewMigrationArgs>(payload) {
            Ok(req) => map_json_result(preview_migration_standalone(&req.format, &req.raw_content)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "apply_migration" => match parse_args::<ApplyMigrationArgs>(payload) {
            Ok(req) => map_json_result(state.core.apply_migration(
                &req.format,
                &req.raw_content,
                req.store_secrets_in_vault,
                req.target_folder.as_deref(),
            )),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "list_cookies" => map_json_result(state.core.list_cookies()),
        "upsert_cookie" => match parse_args::<UpsertCookieArgs>(payload) {
            Ok(req) => map_json_result(state.core.upsert_cookie(req.cookie)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "delete_cookie" => match parse_args::<DeleteCookieArgs>(payload) {
            Ok(req) => map_json_result(state.core.delete_cookie(&req.domain, &req.path, &req.name)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "clear_cookies" => map_json_result(state.core.clear_cookies()),
        "list_environments" => map_json_result(state.core.list_environments()),
        "save_environment" => match parse_args::<SaveEnvironmentArgs>(payload) {
            Ok(req) => map_json_result(state.core.save_environment(req.env)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "delete_environment" => match parse_args::<SecretNameArgs>(payload) {
            Ok(req) => map_json_result(state.core.delete_environment(&req.name)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "save_workspace_request" => match parse_args::<SaveWorkspaceRequestArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .save_workspace_request(&req.relative_path, req.spec),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "delete_workspace_request" => match parse_args::<DeleteWorkspaceRequestArgs>(payload) {
            Ok(req) => map_json_result(state.core.delete_workspace_request(&req.relative_path)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "create_workspace_folder" => match parse_args::<CreateWorkspaceFolderArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .create_workspace_folder(&req.relative_path, &req.name),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "run_collection" => match parse_args::<RunCollectionArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .run_collection_with_options(RunCollectionOptionsDto {
                        folder_path: req.folder_path,
                        env_name: req.env_name,
                        stop_on_error: req.stop_on_error,
                        iterations: req.iterations,
                        delay_ms: req.delay_ms,
                        data_csv: req.data_csv,
                        data_json: req.data_json,
                    })
                    .await,
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "move_workspace_node" => match parse_args::<MoveWorkspaceNodeArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .move_workspace_node(&req.source_path, &req.target_folder_path),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "rename_workspace_node" => match parse_args::<RenameWorkspaceNodeArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .rename_workspace_node(&req.relative_path, &req.new_name),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "duplicate_workspace_request" => match parse_args::<DeleteWorkspaceRequestArgs>(payload) {
            Ok(req) => map_json_result(state.core.duplicate_workspace_request(&req.relative_path)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "delete_workspace_folder" => match parse_args::<DeleteWorkspaceRequestArgs>(payload) {
            Ok(req) => map_json_result(state.core.delete_workspace_folder(&req.relative_path)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "save_folder_meta" => match parse_args::<SaveFolderMetaIpcArgs>(payload) {
            Ok(req) => map_json_result(state.core.save_folder_meta(SaveFolderMetaArgsDto {
                relative_path: req.relative_path,
                name: req.name,
                headers: req.headers,
                auth: req.auth,
                variables: req.variables,
            })),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "get_global_variables" => map_json_result(state.core.get_global_variables()),
        "save_global_variables" => match parse_args::<SaveGlobalVariablesArgs>(payload) {
            Ok(req) => map_json_result(state.core.save_global_variables(req.variables)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "save_response_example" => match parse_args::<SaveResponseExampleArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .save_response_example(&req.relative_path, req.example),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "delete_response_example" => match parse_args::<DeleteResponseExampleArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .delete_response_example(&req.relative_path, &req.example_id),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "serve_examples_in_mock" => match parse_args::<ServeExamplesInMockArgs>(payload) {
            Ok(req) => map_json_result(state.core.serve_examples_in_mock(req.port).await),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "export_workspace_collection" => match parse_args::<ExportWorkspaceCollectionArgs>(payload)
        {
            Ok(req) => map_json_result(
                state
                    .core
                    .export_workspace_collection(&req.format, req.mask_secrets),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "generate_collection_from_openapi" => {
            match parse_args::<GenerateCollectionFromOpenApiArgs>(payload) {
                Ok(req) => map_json_result(state.core.generate_collection_from_openapi(
                    &req.spec_yaml,
                    req.target_folder.as_deref(),
                )),
                Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
            }
        }
        "generate_openapi_from_workspace" => {
            match parse_args::<GenerateOpenApiFromWorkspaceArgs>(payload) {
                Ok(req) => {
                    map_json_result(state.core.generate_openapi_from_workspace(
                        req.title.as_deref(),
                        req.version.as_deref(),
                    ))
                }
                Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
            }
        }
        "generate_mock_routes_from_openapi" => match parse_args::<LintOpenApiArgs>(payload) {
            Ok(req) => {
                map_json_result(generate_mock_routes_from_openapi_standalone(&req.spec_yaml))
            }
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        other => text_error_response(
            StatusCode::NOT_FOUND,
            &format!("unknown IPC command `{other}`"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    async fn spawn_server_from_config(cfg: &ServerConfig) -> (std::net::SocketAddr, String) {
        let state = Arc::new(ServerState::from_config(cfg).unwrap());
        let token = state.bridge_token().to_owned();
        let router = build_router(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (addr, token)
    }

    async fn spawn_test_server(
        dist_dir: PathBuf,
        demo_ws: Option<PathBuf>,
    ) -> (std::net::SocketAddr, String, tempfile::TempDir) {
        let spill = tempfile::tempdir().unwrap();
        let cfg = ServerConfig {
            dist_dir,
            spill_dir: spill.path().to_path_buf(),
            demo_workspace: demo_ws,
            seed_demo_secret: true,
            workspace_registry: None,
        };
        let (addr, token) = spawn_server_from_config(&cfg).await;
        (addr, token, spill)
    }

    async fn post_ipc(
        client: &reqwest::Client,
        addr: std::net::SocketAddr,
        token: &str,
        cmd: &str,
        body: Value,
    ) -> reqwest::Response {
        client
            .post(format!("http://{addr}/__radome_ipc/{cmd}"))
            .header("X-Radome-Bridge-Token", token)
            .json(&body)
            .send()
            .await
            .unwrap()
    }

    fn workspace_field(list: &Value, field: &str) -> Vec<String> {
        list["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry.get(field).and_then(Value::as_str).unwrap().to_owned())
            .collect()
    }

    #[tokio::test]
    async fn index_html_injects_bridge_without_mutating_disk_and_enforces_token_and_origin() {
        let dist = tempfile::tempdir().unwrap();
        let original_html = "<!doctype html><html><head><title>Radome</title></head><body><div id=\"root\"></div></body></html>";
        std::fs::write(dist.path().join("index.html"), original_html).unwrap();

        let ws = tempfile::tempdir().unwrap();
        let (addr, token, _spill) =
            spawn_test_server(dist.path().to_path_buf(), Some(ws.path().to_path_buf())).await;
        let client = reqwest::Client::new();

        // 1) healthz reports ready + workspace loaded
        let health: Value = client
            .get(format!("http://{addr}/healthz"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(health["status"], "ok");
        assert_eq!(health["workspace_loaded"], true);
        assert_eq!(health["dist_dir_ready"], true);

        // 2) index.html has injected token + script, while file on disk is untouched
        let html = client
            .get(format!("http://{addr}/"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(html.contains(&format!("content=\"{token}\"")));
        assert!(html.contains("/__radome_bridge.js"));
        assert_eq!(
            std::fs::read_to_string(dist.path().join("index.html")).unwrap(),
            original_html
        );

        // 3) Missing token rejected with 403
        let no_tok = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(no_tok.status(), 403);

        // 4) Cross-site Sec-Fetch-Site rejected with 403 even with valid token
        let cross_site = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .header("X-Radome-Bridge-Token", &token)
            .header("Sec-Fetch-Site", "cross-site")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(cross_site.status(), 403);

        // 5) Cross-origin Origin header rejected with 403 even with valid token
        let cross_origin = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .header("X-Radome-Bridge-Token", &token)
            .header("Origin", "https://evil.example")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(cross_origin.status(), 403);

        // 6) Valid same-origin IPC call returns seeded DEMO_API_KEY secret
        let ok_secrets: Value = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .header("X-Radome-Bridge-Token", &token)
            .header("Sec-Fetch-Site", "same-origin")
            .header("Origin", format!("http://{addr}"))
            .body("{}")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let arr = ok_secrets.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["name"], DEMO_SEED_SECRET_NAME);

        // 7) Path traversal and unknown paths blocked (no SPA fallback leak)
        let trav = client
            .get(format!("http://{addr}/..%2f..%2fetc%2fpasswd"))
            .send()
            .await
            .unwrap();
        assert!(trav.status().is_client_error());

        let normalized_trav = client
            .get(format!("http://{addr}/etc/passwd"))
            .send()
            .await
            .unwrap();
        assert_eq!(normalized_trav.status(), 404);
    }

    #[tokio::test]
    async fn execute_http_request_and_binary_read_payload_lines_and_raw_endpoint_work() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let (addr, token, _spill) = spawn_test_server(dist.path().to_path_buf(), None).await;
        let client = reqwest::Client::new();

        // Execute real HTTP request against our own /healthz endpoint
        let exec_resp = client
            .post(format!("http://{addr}/__radome_ipc/execute_http_request"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({
                "args": {
                    "method": "GET",
                    "url": format!("http://{addr}/healthz"),
                    "headers": [],
                    "body": null
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(exec_resp.status(), 200);
        let summary: Value = exec_resp.json().await.unwrap();
        assert_eq!(summary["status"], 200);
        let exec_id = summary["executionId"].as_str().unwrap();

        // read_payload_lines returns raw bytes
        let lines_resp = client
            .post(format!("http://{addr}/__radome_ipc/read_payload_lines"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({
                "executionId": exec_id,
                "startLine": 0,
                "count": 10
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(lines_resp.status(), 200);
        let raw_bytes = lines_resp.bytes().await.unwrap();
        assert!(String::from_utf8_lossy(&raw_bytes).contains("radome-server"));

        // GET /__radome_payload/{id}?raw=1 includes nosniff + no-store
        let raw_resp = client
            .get(format!("http://{addr}/__radome_payload/{exec_id}?raw=1"))
            .send()
            .await
            .unwrap();
        assert_eq!(raw_resp.status(), 200);
        assert_eq!(
            raw_resp
                .headers()
                .get("cache-control")
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            raw_resp
                .headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn new_ipc_commands_and_svg_sandbox_csp_work_over_http_bridge() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let ws = tempfile::tempdir().unwrap();
        let (addr, token, _spill) =
            spawn_test_server(dist.path().to_path_buf(), Some(ws.path().to_path_buf())).await;
        let client = reqwest::Client::new();

        // BRIDGE_JS handles ?raw=1 in convertFileSrc cleanly.
        let bridge_js = client
            .get(format!("http://{addr}/__radome_bridge.js"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(bridge_js.contains("indexOf(\"?\")"));

        // vault_status -> exists=false, unlocked=false
        let st: Value = client
            .post(format!("http://{addr}/__radome_ipc/vault_status"))
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(st["exists"], false);
        assert_eq!(st["unlocked"], false);

        // save_environment + resolve_request_preview masks secret
        let env_save = client
            .post(format!("http://{addr}/__radome_ipc/save_environment"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({
                "env": {
                    "name": "production",
                    "isProduction": true,
                    "variables": { "API": "https://prod.example" }
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(env_save.status(), 200);

        let prev: Value = client
            .post(format!(
                "http://{addr}/__radome_ipc/resolve_request_preview"
            ))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({
                "url": "{{ env.API }}/v1?k={{ secret.DEMO_API_KEY }}",
                "headers": [],
                "envName": "production"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(prev["isProduction"], true);
        assert!(
            !prev["maskedUrl"]
                .as_str()
                .unwrap()
                .contains(DEMO_SEED_SECRET_VALUE)
        );

        // get_team_policy + export_team_bundle + preview_migration + list_cookies
        for cmd in ["get_team_policy", "list_environments", "list_cookies"] {
            let resp = client
                .post(format!("http://{addr}/__radome_ipc/{cmd}"))
                .header("X-Radome-Bridge-Token", &token)
                .body("{}")
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), 200, "IPC `{cmd}` failed");
        }

        let bundle_resp: Value = client
            .post(format!("http://{addr}/__radome_ipc/export_team_bundle"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({ "includeEncryptedVault": false }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(
            !bundle_resp["bundleJson"]
                .as_str()
                .unwrap()
                .contains(DEMO_SEED_SECRET_VALUE)
        );

        let mig_resp: Value = client
            .post(format!("http://{addr}/__radome_ipc/preview_migration"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({
                "format": "auto",
                "rawContent": "curl -H 'Authorization: Bearer sec_12345678' https://api.example/v1"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(mig_resp["detectedFormat"], "curl");
        assert_eq!(mig_resp["detectedSecrets"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn parse_host_authority_accepts_loopback_forms_and_rejects_crafted_values() {
        assert_eq!(
            parse_host_authority("localhost:1420", "http"),
            Some(("localhost".to_owned(), 1420))
        );
        assert_eq!(
            parse_host_authority("127.0.0.1:1420", "http"),
            Some(("127.0.0.1".to_owned(), 1420))
        );
        assert_eq!(
            parse_host_authority("[::1]:1420", "http"),
            Some(("[::1]".to_owned(), 1420))
        );
        assert!(is_allowed_loopback_host("localhost"));
        assert!(is_allowed_loopback_host("127.0.0.1"));
        assert!(is_allowed_loopback_host("[::1]"));
        assert!(is_allowed_loopback_host("::1"));
        assert!(!is_allowed_loopback_host("evil.example"));
        assert!(!is_allowed_loopback_host("localhost.evil.example"));
        for bad in [
            "",
            "evil.example",
            "evil@localhost",
            "localhost/evil",
            "localhost\\evil",
            "localhost?x",
            "localhost#x",
            "localhost:notaport",
            "127.0.0.1:99999",
            "localhost evil",
        ] {
            if let Some((host, _port)) = parse_host_authority(bad, "http") {
                assert!(
                    !is_allowed_loopback_host(&host),
                    "crafted Host {bad:?} was parsed as loopback host {host:?}"
                );
            }
        }
        assert_eq!(parse_host_authority("", "http"), None);
        assert_eq!(parse_host_authority("localhost:notaport", "http"), None);
        assert_eq!(parse_host_authority("localhost/evil", "http"), None);
        assert_eq!(parse_host_authority("evil@localhost", "http"), None);
    }

    #[test]
    fn verify_ipc_request_requires_allowlisted_host_and_origin() {
        let token = "test-token";
        let mut headers = HeaderMap::new();
        headers.insert(BRIDGE_TOKEN_HEADER, HeaderValue::from_static("test-token"));

        // Missing Host is rejected even with a valid token.
        assert_eq!(
            verify_ipc_request(&headers, token).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        headers.insert(HOST, HeaderValue::from_static("127.0.0.1:1420"));
        assert!(verify_ipc_request(&headers, token).is_ok());

        headers.insert(HOST, HeaderValue::from_static("evil.example:1420"));
        assert_eq!(
            verify_ipc_request(&headers, token).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        // Loopback Host with a non-loopback Origin is rejected.
        headers.insert(HOST, HeaderValue::from_static("localhost:1420"));
        headers.insert(ORIGIN, HeaderValue::from_static("http://evil.example:1420"));
        assert_eq!(
            verify_ipc_request(&headers, token).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        // Matching loopback Origin/Host passes.
        headers.insert(ORIGIN, HeaderValue::from_static("http://localhost:1420"));
        assert!(verify_ipc_request(&headers, token).is_ok());

        // IPv6 loopback Origin/Host passes.
        headers.insert(HOST, HeaderValue::from_static("[::1]:1420"));
        headers.insert(ORIGIN, HeaderValue::from_static("http://[::1]:1420"));
        assert!(verify_ipc_request(&headers, token).is_ok());

        // Origin/Host mismatch on loopback ports is rejected.
        headers.insert(ORIGIN, HeaderValue::from_static("http://localhost:1420"));
        assert_eq!(
            verify_ipc_request(&headers, token).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        // Malformed Host is rejected.
        headers.remove(ORIGIN);
        headers.insert(HOST, HeaderValue::from_static("localhost:notaport"));
        assert_eq!(
            verify_ipc_request(&headers, token).unwrap_err().0,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn list_workspaces_and_remove_workspace_entry_work_over_http_bridge() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let (addr, token, _spill) = spawn_test_server(dist.path().to_path_buf(), None).await;
        let client = reqwest::Client::new();

        let list_resp = client
            .post(format!("http://{addr}/__radome_ipc/list_workspaces"))
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(list_resp.status(), 200);
        let list: Value = list_resp.json().await.unwrap();
        assert!(list.get("activePath").is_some());
        assert!(list["activePath"].is_null());
        assert!(list["current"].is_null());
        assert!(list["workspaces"].as_array().is_some_and(Vec::is_empty));

        let remove_resp = client
            .post(format!("http://{addr}/__radome_ipc/remove_workspace_entry"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({ "path": "/nonexistent/workspace" }))
            .send()
            .await
            .unwrap();
        assert_eq!(remove_resp.status(), 200);
        let removed: Value = remove_resp.json().await.unwrap();
        assert!(removed.get("activePath").is_some());
        assert!(removed["workspaces"].as_array().is_some_and(Vec::is_empty));

        let invalid_resp = client
            .post(format!("http://{addr}/__radome_ipc/remove_workspace_entry"))
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(invalid_resp.status(), 400);
    }

    #[tokio::test]
    async fn loopback_host_allowlist_blocks_non_loopback_hosts_on_all_routes() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let (addr, token, _spill) = spawn_test_server(dist.path().to_path_buf(), None).await;
        let client = reqwest::Client::new();
        let port = addr.port();

        // 1) Non-loopback Host on `/` is rejected before the token-injected HTML is served.
        let evil_index = client
            .get(format!("http://{addr}/"))
            .header("Host", "evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(evil_index.status(), 403);
        let evil_index_body = evil_index.text().await.unwrap();
        assert!(!evil_index_body.contains(&token));

        // 2) Non-loopback Host on healthz is rejected as well.
        let evil_health = client
            .get(format!("http://{addr}/healthz"))
            .header("Host", "evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(evil_health.status(), 403);

        // 3) Non-loopback Host with a valid token on IPC is rejected.
        let evil_ipc = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .header("Host", "evil.example")
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(evil_ipc.status(), 403);

        // 4) DNS-rebinding shape: Origin == Host == evil.example:<port> + same-origin is rejected.
        let rebinding = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .header("Host", format!("evil.example:{port}"))
            .header("X-Radome-Bridge-Token", &token)
            .header("Origin", format!("http://evil.example:{port}"))
            .header("Sec-Fetch-Site", "same-origin")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(rebinding.status(), 403);

        // 5) Loopback Host aliases are accepted on normal routes.
        for host in [
            format!("localhost:{port}"),
            format!("127.0.0.1:{port}"),
            format!("[::1]:{port}"),
        ] {
            let ok_health = client
                .get(format!("http://{addr}/healthz"))
                .header("Host", &host)
                .send()
                .await
                .unwrap();
            assert_eq!(
                ok_health.status(),
                200,
                "expected loopback Host {host} to be allowed"
            );
        }

        // 6) Normal loopback Host + matching Origin + valid token still works.
        let ok_ipc = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .header("Host", format!("localhost:{port}"))
            .header("X-Radome-Bridge-Token", &token)
            .header("Sec-Fetch-Site", "same-origin")
            .header("Origin", format!("http://localhost:{port}"))
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(ok_ipc.status(), 200);

        // 7) Loopback Host + non-loopback Origin is rejected even with a valid token.
        let evil_origin = client
            .post(format!("http://{addr}/__radome_ipc/list_vault_secrets"))
            .header("Host", format!("127.0.0.1:{port}"))
            .header("X-Radome-Bridge-Token", &token)
            .header("Sec-Fetch-Site", "same-origin")
            .header("Origin", "http://evil.example")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(evil_origin.status(), 403);
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn workspace_registry_persists_switches_rejects_overwrite_and_restores_over_http_bridge()
    {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let spill = tempfile::tempdir().unwrap();
        let demo_ws = tempfile::tempdir().unwrap();
        let workspace_base = tempfile::tempdir().unwrap();
        let config_base = tempfile::tempdir().unwrap();

        let registry_path = config_base.path().join("radome").join("workspaces.json");
        let beta = workspace_base.path().join("beta");
        let beta_str = std::path::absolute(&beta)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let demo_str = std::path::absolute(demo_ws.path())
            .unwrap()
            .to_string_lossy()
            .into_owned();

        let config = ServerConfig {
            dist_dir: dist.path().to_path_buf(),
            spill_dir: spill.path().to_path_buf(),
            demo_workspace: Some(demo_ws.path().to_path_buf()),
            seed_demo_secret: true,
            workspace_registry: Some(registry_path.clone()),
        };
        let (addr, token) = spawn_server_from_config(&config).await;
        let client = reqwest::Client::new();

        // 1) init_radome_workspace creates beta and returns its serialized DTO.
        let init_resp = post_ipc(
            &client,
            addr,
            &token,
            "init_radome_workspace",
            serde_json::json!({ "path": beta_str, "name": "Beta" }),
        )
        .await;
        assert_eq!(init_resp.status(), 200);
        let init_body: String = init_resp.json().await.unwrap();
        let init_dto: Value = serde_json::from_str(&init_body).unwrap();
        assert_eq!(init_dto["name"], "Beta");
        assert_eq!(init_dto["path"], beta_str);

        // 2) list_workspaces puts beta active + first, demo second.
        let list: Value = post_ipc(
            &client,
            addr,
            &token,
            "list_workspaces",
            serde_json::json!({}),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(list["activePath"], beta_str);
        assert_eq!(list["current"]["name"], "Beta");
        assert_eq!(
            workspace_field(&list, "name"),
            vec!["Beta".to_owned(), "Radome Docker Demo".to_owned()]
        );
        assert_eq!(
            workspace_field(&list, "path"),
            vec![beta_str.clone(), demo_str.clone()]
        );

        // 3) Switching to the demo workspace succeeds and reorders recency.
        let open_demo = post_ipc(
            &client,
            addr,
            &token,
            "open_radome_workspace",
            serde_json::json!({ "path": demo_str }),
        )
        .await;
        assert_eq!(open_demo.status(), 200);
        let demo_dto: Value = open_demo.json().await.unwrap();
        assert_eq!(demo_dto["name"], "Radome Docker Demo");
        let list: Value = post_ipc(
            &client,
            addr,
            &token,
            "list_workspaces",
            serde_json::json!({}),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(list["activePath"], demo_str);
        assert_eq!(list["current"]["name"], "Radome Docker Demo");
        assert_eq!(
            workspace_field(&list, "name"),
            vec!["Radome Docker Demo".to_owned(), "Beta".to_owned()]
        );
        assert_eq!(
            workspace_field(&list, "path"),
            vec![demo_str.clone(), beta_str.clone()]
        );

        // 4) Re-initializing an existing workspace is rejected without modifying anything.
        let beta_yaml = beta
            .join(radome_core::WORKSPACE_META_DIR)
            .join("workspace.yaml");
        let yaml_before = std::fs::read_to_string(&beta_yaml).unwrap();
        let registry_before = std::fs::read_to_string(&registry_path).unwrap();
        assert!(yaml_before.contains("name: Beta"));

        let rejected = post_ipc(
            &client,
            addr,
            &token,
            "init_radome_workspace",
            serde_json::json!({ "path": beta_str, "name": "Beta Replacement" }),
        )
        .await;
        assert_eq!(rejected.status(), 400);
        let rejected_body = rejected.text().await.unwrap();
        assert!(
            rejected_body.contains("already exists"),
            "unexpected error body: {rejected_body}"
        );
        assert_eq!(std::fs::read_to_string(&beta_yaml).unwrap(), yaml_before);
        assert_eq!(
            std::fs::read_to_string(&registry_path).unwrap(),
            registry_before
        );

        // 5) Switch back to beta and simulate a restart with the same config.
        let open_beta = post_ipc(
            &client,
            addr,
            &token,
            "open_radome_workspace",
            serde_json::json!({ "path": beta_str }),
        )
        .await;
        assert_eq!(open_beta.status(), 200);
        let beta_dto: Value = open_beta.json().await.unwrap();
        assert_eq!(beta_dto["name"], "Beta");
        let list: Value = post_ipc(
            &client,
            addr,
            &token,
            "list_workspaces",
            serde_json::json!({}),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(list["activePath"], beta_str);
        assert_eq!(
            workspace_field(&list, "name"),
            vec!["Beta".to_owned(), "Radome Docker Demo".to_owned()]
        );

        let restarted = ServerState::from_config(&config).unwrap();
        assert!(restarted.core().has_workspace());
        let restored = restarted.core().list_workspaces().unwrap();
        assert_eq!(restored.active_path.as_deref(), Some(beta_str.as_str()));
        assert_eq!(restored.current.as_ref().unwrap().name, "Beta");
        assert_eq!(
            restored
                .workspaces
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Beta", "Radome Docker Demo"]
        );
        assert_eq!(
            restored
                .workspaces
                .iter()
                .map(|entry| entry.path.as_str())
                .collect::<Vec<_>>(),
            vec![beta_str.as_str(), demo_str.as_str()]
        );
        let seeded_secrets = restarted.core().list_vault_secrets().unwrap();
        assert!(
            seeded_secrets
                .iter()
                .any(|s| s.name == DEMO_SEED_SECRET_NAME),
            "demo secret should be seeded even when a non-demo workspace is restored"
        );
    }

    #[tokio::test]
    async fn stale_registry_active_path_falls_back_to_demo_workspace_and_seeds_secret() {
        let dist = tempfile::tempdir().unwrap();
        let spill = tempfile::tempdir().unwrap();
        let demo_ws = tempfile::tempdir().unwrap();
        let config_base = tempfile::tempdir().unwrap();

        let registry_path = config_base.path().join("radome").join("workspaces.json");
        std::fs::create_dir_all(registry_path.parent().unwrap()).unwrap();
        let stale = config_base
            .path()
            .join("gone")
            .to_string_lossy()
            .into_owned();
        let registry = serde_json::json!({
            "schema_version": 1,
            "active_path": stale.clone(),
            "workspaces": [{ "path": stale.clone(), "name": "Gone" }],
        });
        std::fs::write(&registry_path, serde_json::to_vec(&registry).unwrap()).unwrap();

        let config = ServerConfig {
            dist_dir: dist.path().to_path_buf(),
            spill_dir: spill.path().to_path_buf(),
            demo_workspace: Some(demo_ws.path().to_path_buf()),
            seed_demo_secret: true,
            workspace_registry: Some(registry_path),
        };
        let booted = ServerState::from_config(&config).unwrap();
        assert!(booted.core().has_workspace());

        let demo_abs = std::path::absolute(demo_ws.path())
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let list = booted.core().list_workspaces().unwrap();
        assert_eq!(list.current.as_ref().unwrap().name, "Radome Docker Demo");
        assert_eq!(list.workspaces[0].name, "Radome Docker Demo");
        assert_eq!(list.active_path.as_deref(), Some(demo_abs.as_str()));

        // Listing twice keeps the active demo workspace first.
        let again = booted.core().list_workspaces().unwrap();
        assert_eq!(again.current.as_ref().unwrap().name, "Radome Docker Demo");
        assert_eq!(again.workspaces[0].name, "Radome Docker Demo");
        assert_eq!(again.active_path.as_deref(), Some(demo_abs.as_str()));

        let seeded_secrets = booted.core().list_vault_secrets().unwrap();
        assert!(
            seeded_secrets
                .iter()
                .any(|s| s.name == DEMO_SEED_SECRET_NAME),
            "demo secret should be seeded on fallback to the demo workspace"
        );
    }

    #[tokio::test]
    async fn corrupt_demo_workspace_does_not_prevent_server_startup() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let spill = tempfile::tempdir().unwrap();
        let demo_ws = tempfile::tempdir().unwrap();
        let meta = demo_ws.path().join(radome_core::WORKSPACE_META_DIR);
        std::fs::create_dir_all(&meta).unwrap();
        std::fs::write(meta.join("workspace.yaml"), "name: [broken").unwrap();

        let cfg = ServerConfig {
            dist_dir: dist.path().to_path_buf(),
            spill_dir: spill.path().to_path_buf(),
            demo_workspace: Some(demo_ws.path().to_path_buf()),
            seed_demo_secret: true,
            workspace_registry: None,
        };
        let state = ServerState::from_config(&cfg).unwrap();
        assert!(!state.core().has_workspace());
        let list = state.core().list_workspaces().unwrap();
        assert!(list.current.is_none());
        let secrets = state.core().list_vault_secrets().unwrap();
        assert!(
            secrets.iter().any(|s| s.name == DEMO_SEED_SECRET_NAME),
            "demo secret should still be seeded when the demo workspace is corrupt"
        );
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn v3_ipc_commands_and_raw_slice_work_over_http_bridge() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let ws_base = tempfile::tempdir().unwrap();
        let spill = tempfile::tempdir().unwrap();
        let registry_file = ws_base.path().join("cfg").join("workspaces.json");
        let cfg = ServerConfig {
            dist_dir: dist.path().to_path_buf(),
            spill_dir: spill.path().to_path_buf(),
            demo_workspace: None,
            seed_demo_secret: false,
            workspace_registry: Some(registry_file),
        };
        let (addr, token) = spawn_server_from_config(&cfg).await;
        let client = reqwest::Client::new();

        // 1) Init workspace with template + update_workspace_config
        let ws_path = ws_base.path().join("rest_ws");
        let resp = post_ipc(
            &client,
            addr,
            &token,
            "init_radome_workspace",
            serde_json::json!({
                "path": ws_path.to_string_lossy(),
                "name": "Bridge V3",
                "template": "rest"
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let updated: Value = post_ipc(
            &client,
            addr,
            &token,
            "update_workspace_config",
            serde_json::json!({ "name": "Bridge V3 Updated", "description": "Ready" }),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(updated["name"], "Bridge V3 Updated");
        assert_eq!(updated["description"], "Ready");

        // 2) Global variables round-trip
        let saved_globals: Value = post_ipc(
            &client,
            addr,
            &token,
            "save_global_variables",
            serde_json::json!({ "variables": { "G_KEY": "g_val" } }),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(saved_globals["G_KEY"], "g_val");
        let fetched_globals: Value = post_ipc(
            &client,
            addr,
            &token,
            "get_global_variables",
            serde_json::json!({}),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(fetched_globals["G_KEY"], "g_val");

        // 3) Export & OpenAPI sync over bridge
        let exported: Value = post_ipc(
            &client,
            addr,
            &token,
            "export_workspace_collection",
            serde_json::json!({ "format": "postman_v21", "maskSecrets": true }),
        )
        .await
        .json()
        .await
        .unwrap();
        assert!(exported["requestCount"].as_u64().unwrap_or(0) >= 2);

        let openapi_yaml: String = post_ipc(
            &client,
            addr,
            &token,
            "generate_openapi_from_workspace",
            serde_json::json!({ "title": "Bridge API" }),
        )
        .await
        .json()
        .await
        .unwrap();
        assert!(openapi_yaml.contains("openapi: 3.1.0"));

        let mock_routes: Value = post_ipc(
            &client,
            addr,
            &token,
            "generate_mock_routes_from_openapi",
            serde_json::json!({ "specYaml": openapi_yaml }),
        )
        .await
        .json()
        .await
        .unwrap();
        assert_ne!(mock_routes.as_array().unwrap().len(), 0);

        // 4) read_payload_raw_slice returns exact raw PNG bytes (0x89 0x50 0x4E 0x47)
        let png_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let png_addr = png_listener.local_addr().unwrap();
        let png_srv = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            loop {
                let (mut socket, _) = png_listener.accept().await.unwrap();
                let mut buf = vec![0u8; 2048];
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    // Connection timing probe closed without sending HTTP bytes.
                    continue;
                }
                let mut resp = b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 8\r\nConnection: close\r\n\r\n".to_vec();
                resp.extend_from_slice(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
                socket.write_all(&resp).await.unwrap();
                break;
            }
        });

        let exec: Value = post_ipc(
            &client,
            addr,
            &token,
            "execute_http_request",
            serde_json::json!({
                "args": {
                    "method": "GET",
                    "url": format!("http://{png_addr}/logo.png"),
                    "headers": [],
                    "body": null
                }
            }),
        )
        .await
        .json()
        .await
        .unwrap();
        png_srv.await.unwrap();
        let exec_id = exec["executionId"].as_str().unwrap();

        let raw_slice_resp = post_ipc(
            &client,
            addr,
            &token,
            "read_payload_raw_slice",
            serde_json::json!({
                "executionId": exec_id,
                "offset": 0,
                "length": 4
            }),
        )
        .await;
        assert_eq!(raw_slice_resp.status(), StatusCode::OK);
        let raw_bytes = raw_slice_resp.bytes().await.unwrap();
        assert_eq!(&raw_bytes[..], &[0x89, 0x50, 0x4E, 0x47]);
    }
}
