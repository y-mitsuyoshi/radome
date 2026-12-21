//! Headless Axum web-bridge server for Radome.
//!
//! Serves the unmodified production `apps/desktop/dist` bundle while injecting a
//! runtime-only `window.__TAURI_INTERNALS__` shim on `index.html` responses that
//! dispatches all 40 Tauri IPC commands to the real `radome-app-core` Rust backend
//! (including environment persistence, team vault, and team bundle commands).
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
    AiSendArgsDto, AppCoreState, DEFAULT_URI_COUNT, DEFAULT_URI_START_LINE, ExecuteHttpArgs,
    ExportTeamBundleArgs, GraphQlRequestArgsDto, GrpcRequestArgsDto, ImportTeamBundleArgs,
    McpServerConfigDto, MockRouteConfigDto, PAYLOAD_SECURITY_HEADERS, PayloadUriError,
    ScriptRunArgsDto, cleanup_stale_spill_files, execute_grpc_request_standalone,
    import_collection_standalone, is_valid_execution_id, lint_openapi_spec_standalone,
    reflect_grpc_services_standalone, run_quickjs_script_standalone, sse_connect_standalone,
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
/// Maximum IPC request body accepted by the web bridge. Sized for a 16 MiB binary
/// payload encoded as base64 (~21.3 MiB) plus the surrounding JSON envelope and headers.
const MAX_IPC_BODY_BYTES: usize = 32 * 1024 * 1024;
const DEMO_SEED_SECRET_NAME: &str = "DEMO_API_KEY";
const DEMO_SEED_SECRET_VALUE: &str = "radome_demo_sk_9f8e7d6c5b4a3210";

const BRIDGE_JS: &str = r#"window.__RADOME_SERVER_BRIDGE__ = true;
(() => {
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
      if (cmd === "read_payload_lines") {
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
      if (protocol === "radome-payload") {
        return "/__radome_payload/" + encodeURIComponent(String(filePath));
      }
      return String(filePath);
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

        if let Some(ws_dir) = &config.demo_workspace
            && ws_dir.exists()
        {
            core.open_or_init_workspace(ws_dir, "Radome Docker Demo")?;
            if config.seed_demo_secret {
                let _ =
                    core.seed_vault_secret_if_empty(DEMO_SEED_SECRET_NAME, DEMO_SEED_SECRET_VALUE)?;
            }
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
        Some("ico") => "image/x-icon",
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
    for (name, value) in PAYLOAD_SECURITY_HEADERS {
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
struct InitWorkspaceArgs {
    path: String,
    name: String,
}

#[derive(Deserialize)]
struct OpenWorkspaceArgs {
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
struct SaveEnvironmentArgs {
    name: String,
    variables: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct PassphraseArgs {
    passphrase: String,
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
        "init_radome_workspace" => match parse_args::<InitWorkspaceArgs>(payload) {
            Ok(req) => map_json_result(state.core.init_workspace(req.path, &req.name)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "open_radome_workspace" => match parse_args::<OpenWorkspaceArgs>(payload) {
            Ok(req) => map_json_result(state.core.open_workspace(req.path)),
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
            Ok(req) => map_json_result(sse_connect_standalone(req.url).await),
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
        "load_workspace_environments" => map_json_result(state.core.load_workspace_environments()),
        "save_workspace_environment" => match parse_args::<SaveEnvironmentArgs>(payload) {
            Ok(req) => map_json_result(
                state
                    .core
                    .save_workspace_environment(&req.name, req.variables),
            ),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "set_active_environment" => match parse_args::<SecretNameArgs>(payload) {
            Ok(req) => map_json_result(state.core.set_active_environment(&req.name)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "team_vault_status" => map_json_result(state.core.team_vault_status()),
        "team_vault_create" => match parse_args::<PassphraseArgs>(payload) {
            Ok(req) => map_json_result(state.core.team_vault_create(req.passphrase)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "team_vault_unlock" => match parse_args::<PassphraseArgs>(payload) {
            Ok(req) => map_json_result(state.core.team_vault_unlock(req.passphrase)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "team_vault_lock" => map_json_result(state.core.team_vault_lock()),
        "team_vault_list" => map_json_result(state.core.team_vault_list()),
        "team_vault_set_secret" => match parse_args::<SetVaultSecretArgs>(payload) {
            Ok(req) => map_json_result(state.core.team_vault_set_secret(&req.name, req.value)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "team_vault_delete_secret" => match parse_args::<SecretNameArgs>(payload) {
            Ok(req) => map_json_result(state.core.team_vault_delete_secret(&req.name)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "export_team_bundle" => match parse_args::<WrapArgs<ExportTeamBundleArgs>>(payload) {
            Ok(req) => map_json_result(state.core.export_team_bundle(req.args)),
            Err(err) => text_error_response(StatusCode::BAD_REQUEST, &err),
        },
        "import_team_bundle" => match parse_args::<WrapArgs<ImportTeamBundleArgs>>(payload) {
            Ok(req) => map_json_result(state.core.import_team_bundle(req.args)),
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
        };
        let state = Arc::new(ServerState::from_config(&cfg).unwrap());
        let token = state.bridge_token().to_owned();
        let router = build_router(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        (addr, token, spill)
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
    async fn environment_team_vault_and_unknown_command_bridge_roundtrips() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let ws = tempfile::tempdir().unwrap();
        let (addr, token, _spill) =
            spawn_test_server(dist.path().to_path_buf(), Some(ws.path().to_path_buf())).await;
        let client = reqwest::Client::new();
        let ipc_url = |cmd: &str| format!("http://{addr}/__radome_ipc/{cmd}");

        // 1) load_workspace_environments returns defaults for an opened workspace
        let initial_resp = client
            .post(ipc_url("load_workspace_environments"))
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(initial_resp.status(), 200);
        let initial: Value = initial_resp.json().await.unwrap();
        assert_eq!(initial["activeEnv"], "dev");
        assert!(initial["environments"].is_array());

        // 2) save_workspace_environment returns the DTO and persists to disk
        let saved_resp = client
            .post(ipc_url("save_workspace_environment"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({
                "name": "dev",
                "variables": { "BASE_URL": "http://127.0.0.1:4020" }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(saved_resp.status(), 200);
        let saved: Value = saved_resp.json().await.unwrap();
        assert_eq!(saved["name"], "dev");
        assert_eq!(saved["fileName"], "dev.yaml");
        assert_eq!(saved["variables"]["BASE_URL"], "http://127.0.0.1:4020");

        // 3) reloading returns the persisted environment (roundtrip through disk)
        let reloaded_resp = client
            .post(ipc_url("load_workspace_environments"))
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(reloaded_resp.status(), 200);
        let reloaded: Value = reloaded_resp.json().await.unwrap();
        let envs = reloaded["environments"].as_array().unwrap();
        assert!(envs.iter().any(|env| {
            env["name"] == "dev" && env["variables"]["BASE_URL"] == "http://127.0.0.1:4020"
        }));

        // 4) set_active_environment persists the selection and returns the updated list
        let active_resp = client
            .post(ipc_url("set_active_environment"))
            .header("X-Radome-Bridge-Token", &token)
            .json(&serde_json::json!({ "name": "staging" }))
            .send()
            .await
            .unwrap();
        assert_eq!(active_resp.status(), 200);
        let active: Value = active_resp.json().await.unwrap();
        assert_eq!(active["activeEnv"], "staging");

        // 5) team_vault_status reports a locked, non-existent vault for a fresh workspace
        let vault_resp = client
            .post(ipc_url("team_vault_status"))
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(vault_resp.status(), 200);
        let vault: Value = vault_resp.json().await.unwrap();
        assert_eq!(vault["exists"], false);
        assert_eq!(vault["unlocked"], false);
        assert_eq!(vault["secretNames"], serde_json::json!([]));

        // 6) unknown commands still return 404
        let unknown_resp = client
            .post(ipc_url("no_such_command"))
            .header("X-Radome-Bridge-Token", &token)
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(unknown_resp.status(), 404);
    }

    #[tokio::test]
    async fn bridge_js_sets_server_bridge_marker_and_ipc_limit_is_32_mib() {
        assert_eq!(MAX_IPC_BODY_BYTES, 32 * 1024 * 1024);
        assert!(BRIDGE_JS.starts_with("window.__RADOME_SERVER_BRIDGE__ = true;"));
        assert!(BRIDGE_JS.contains("window.__TAURI_INTERNALS__"));

        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let (addr, _token, _spill) = spawn_test_server(dist.path().to_path_buf(), None).await;
        let client = reqwest::Client::new();

        let resp = client
            .get(format!("http://{addr}/__radome_bridge.js"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(
            resp.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("application/javascript; charset=utf-8")
        );
        let body = resp.text().await.unwrap();
        assert!(body.starts_with("window.__RADOME_SERVER_BRIDGE__ = true;"));
    }

    #[tokio::test]
    async fn ipc_body_limit_accepts_above_20_mib_and_rejects_above_32_mib() {
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html><head></head></html>").unwrap();
        let (addr, token, _spill) = spawn_test_server(dist.path().to_path_buf(), None).await;
        let client = reqwest::Client::new();

        // A ~21 MiB JSON body (over the old 20 MiB cap) is accepted by the transport
        // limit and reaches command dispatch, which reports the unknown command as 404.
        let over_old_limit = format!("{{\"padding\":\"{}\"}}", "a".repeat(21 * 1024 * 1024));
        let accepted = client
            .post(format!(
                "http://{addr}/__radome_ipc/unknown_large_body_probe"
            ))
            .header("X-Radome-Bridge-Token", &token)
            .body(over_old_limit)
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status(), 404);

        // A body above 32 MiB is rejected by the body limit with 413.
        let too_large = format!(
            "{{\"padding\":\"{}\"}}",
            "a".repeat(32 * 1024 * 1024 + 1024)
        );
        let rejected = client
            .post(format!(
                "http://{addr}/__radome_ipc/unknown_large_body_probe"
            ))
            .header("X-Radome-Bridge-Token", &token)
            .body(too_large)
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), 413);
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
}
