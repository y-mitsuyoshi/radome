//! Streaming multi-protocol execution engine for Radome.
//!
//! Includes:
//! - HTTP/1.1 & HTTP/2 execution with cross-origin redirect header stripping, 256 KiB spill,
//!   per-host TLS/mTLS/custom CA (`HostTlsConfig`), HTTP/HTTPS/SOCKS5 proxies + `NO_PROXY`,
//!   multipart/binary bodies, and DNS/TCP/TTFB/Download waterfall timings
//! - GraphQL execution & introspection (`graphql`)
//! - Live async WebSocket client (`ws`)
//! - WHATWG-compliant SSE parser & live async stream client (`sse`)
//! - Protoc-free dynamic gRPC client (`grpc`)
//! - MCP Streamable HTTP & trust-gated `stdio` JSON-RPC 2.0 clients (`mcp`)

pub mod graphql;
pub mod grpc;
pub mod mcp;
pub mod multi;
pub mod sse;
pub mod ws;

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::hint::black_box;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, Instant};

use futures_util::StreamExt as _;
use radome_auth::HostTlsConfig;
use radome_core::HttpSpec;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::multipart::{Form, Part};
use reqwest::{Certificate, Client, Identity, Method, Proxy, redirect};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use tokio::net::{TcpStream, lookup_host};
use ulid::Ulid;
use url::Url;

pub use crate::graphql::{
    GRAPHQL_INTROSPECTION_QUERY, GraphqlError, GraphqlErrorLocation, GraphqlExecutionResult,
    GraphqlFieldSummary, GraphqlSchemaSummary, GraphqlTypeSummary, build_graphql_payload,
    execute_graphql, fetch_graphql_introspection, parse_graphql_introspection_summary,
};
pub use crate::grpc::{
    DynamicProtobufCodec, GrpcFieldSummary, GrpcMethodDescriptor, GrpcSchema,
    GrpcServiceDescriptor, GrpcStreamingMode, GrpcUnaryResult, compile_proto_files,
    compile_proto_source, compile_proto_sources, dynamic_protobuf_to_json, invoke_grpc_unary,
    is_valid_grpc_method_path, json_to_dynamic_protobuf,
};
pub use crate::mcp::{
    MCP_PROTOCOL_VERSION, McpHttpClient, McpInitializeResult, McpPromptInfo, McpResourceInfo,
    McpStdioClient, McpStdioConfig, McpToolInfo, McpTransport, McpTrustStore,
    build_mcp_jsonrpc_notification, build_mcp_jsonrpc_request, compute_mcp_stdio_config_trust_hash,
    compute_mcp_stdio_trust_hash, spawn_mcp_stdio,
};
pub use crate::sse::{
    SseEvent, SseStreamResult, combine_sse_text_chunks, parse_sse_stream, stream_sse,
};
pub use crate::ws::{DEFAULT_WS_MAX_HISTORY, WsClient, WsDirection, WsFrameKind, WsFrameRecord};

/// Payloads strictly larger than 256 KiB are spilled to a private temporary file.
pub const SPILL_THRESHOLD_BYTES: usize = 256 * 1024;

/// Default maximum redirect hops followed by `HttpEngine`.
pub const DEFAULT_MAX_REDIRECTS: usize = 10;

/// Maximum number of lines returned by a single `read_line_range` call.
///
/// `HttpExecutionResult::read_line_range` clamps `count` to this limit so IPC,
/// URI-protocol, and CLI callers cannot materialize an unbounded payload slice.
pub const MAX_LINES_PER_READ: usize = 2_000;

/// Maximum number of bytes returned by a single `read_line_range` call.
///
/// `HttpExecutionResult::read_line_range` clamps the returned slice length to
/// this limit for both inline and spilled payloads so a single giant line (or
/// corrupt offset table) cannot force an unbounded allocation.
pub const MAX_RANGE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum number of raw bytes returned by a single `read_byte_range` call (HEX viewer).
pub const MAX_RAW_SLICE_BYTES: usize = 256 * 1024;

/// Upper bound on redirects followed per request even if a caller specifies a larger value.
pub const MAX_ALLOWED_REDIRECTS: usize = 50;

/// Connect timeout for protocol clients (no global timeout: large bodies stream).
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

static RUSTLS_PROVIDER_INIT: Once = Once::new();

/// Ensures the `rustls` `ring` crypto provider is installed once for TLS clients
/// (`tokio-tungstenite`, `tonic`, `reqwest`).
#[allow(deprecated)] // Workspace locks `rustls` to the `ring` backend without aws-lc-rs/cmake.
pub fn ensure_rustls_crypto_provider() {
    RUSTLS_PROVIDER_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Errors produced by `radome-protocols`.
#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("invalid URL: {0}")]
    InvalidUrl(#[from] url::ParseError),
    #[error("unsupported URL scheme `{0}`")]
    UnsupportedScheme(String),
    #[error("invalid HTTP method: {0}")]
    InvalidMethod(String),
    #[error("invalid HTTP header name `{0}`")]
    InvalidHeaderName(String),
    #[error("invalid HTTP header value for `{0}`")]
    InvalidHeaderValue(String),
    #[error("HTTP transport error: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("maximum redirect count ({0}) exceeded")]
    TooManyRedirects(usize),
    #[error("missing Location header on redirect status {0}")]
    MissingRedirectLocation(u16),
    #[error("invalid payload state: {0}")]
    InvalidPayloadState(String),
    #[error("TLS configuration error: {0}")]
    TlsConfig(String),
    #[error("proxy configuration error: {0}")]
    ProxyConfig(String),
    #[error("multipart body error: {0}")]
    Multipart(String),
    #[error("GraphQL error: {0}")]
    Graphql(String),
    #[error("WebSocket error: {0}")]
    WebSocket(String),
    #[error("SSE error: {0}")]
    Sse(String),
    #[error("gRPC error: {0}")]
    Grpc(String),
    #[error("refusing to spawn unapproved MCP stdio command `{command}` (trust hash {trust_hash})")]
    McpUntrustedCommand { command: String, trust_hash: String },
    #[error("MCP JSON-RPC error ({code}): {message}")]
    McpRpc { code: i64, message: String },
    #[error("MCP transport error: {0}")]
    McpTransport(String),
    #[error("operation timed out: {0}")]
    Timeout(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Outbound HTTP request parameters.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpRequestInput {
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: Option<Vec<u8>>,
    #[serde(default = "default_max_redirects")]
    pub max_redirects: usize,
}

impl HttpRequestInput {
    /// Builds an [`HttpRequestInput`] from a workspace [`HttpSpec`].
    pub fn from_http_spec(spec: &HttpSpec) -> Self {
        Self {
            method: spec.method.clone(),
            url: spec.url.clone(),
            headers: spec
                .headers
                .iter()
                .filter(|h| h.enabled)
                .map(|h| (h.name.clone(), h.value.clone()))
                .collect(),
            body: spec.body.as_ref().map(|b| b.as_bytes().to_vec()),
            max_redirects: DEFAULT_MAX_REDIRECTS,
        }
    }
}

const fn default_max_redirects() -> usize {
    DEFAULT_MAX_REDIRECTS
}

/// A single part in a `multipart/form-data` request body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultipartPart {
    pub name: String,
    #[serde(default)]
    pub file_name: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    pub data: Vec<u8>,
}

/// Typed outbound HTTP body representation supporting text, JSON, raw binary, and multipart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HttpBody {
    Text {
        content: String,
        #[serde(default)]
        content_type: Option<String>,
    },
    Json {
        value: serde_json::Value,
    },
    Binary {
        bytes: Vec<u8>,
        #[serde(default)]
        content_type: Option<String>,
    },
    Multipart {
        parts: Vec<MultipartPart>,
    },
}

/// HTTP/HTTPS/SOCKS5 proxy configuration with `NO_PROXY` bypass patterns.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfig {
    /// Proxy URL (`http://...`, `https://...`, `socks5://...`, `socks5h://...`).
    pub url: String,
    /// Optional proxy Basic Auth username.
    #[serde(default)]
    pub username: Option<String>,
    /// Optional proxy Basic Auth password (redacted from `Debug` output).
    #[serde(default)]
    pub password: Option<String>,
    /// Host/domain patterns bypassing the proxy (`localhost`, `127.0.0.1`, `.internal`, `*.local`, `*`).
    #[serde(default)]
    pub no_proxy: Vec<String>,
}

impl std::fmt::Debug for ProxyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxyConfig")
            .field("url", &redact_url_password(&self.url))
            .field("username", &self.username)
            .field("has_password", &self.password.is_some())
            .field("no_proxy", &self.no_proxy)
            .finish()
    }
}

fn redact_url_password(raw_url: &str) -> String {
    match Url::parse(raw_url) {
        Ok(mut parsed) => {
            if parsed.password().is_some() {
                let _ = parsed.set_password(Some("***"));
            }
            parsed.to_string()
        }
        Err(_) => redact_userinfo_raw(raw_url),
    }
}

/// Best-effort credential redaction for malformed URLs that `Url::parse` rejects.
///
/// Masks the userinfo (between `://` and the last `@` of the authority) so a
/// malformed proxy URL containing a password never leaks it through `Debug`.
fn redact_userinfo_raw(raw_url: &str) -> String {
    let Some((scheme, rest)) = raw_url.split_once("://") else {
        return raw_url.to_owned();
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return raw_url.to_owned();
    };
    let userinfo = &authority[..at];
    let masked_userinfo = match userinfo.split_once(':') {
        Some((user, _)) => format!("{user}:***"),
        None => "***".to_owned(),
    };
    format!("{scheme}://{masked_userinfo}@{}", &rest[at + 1..])
}

impl ProxyConfig {
    /// Validates the proxy URL scheme (`http`, `https`, `socks5`, `socks5h`).
    pub fn validate(&self) -> Result<Url, ProtocolError> {
        let parsed = Url::parse(&self.url)
            .map_err(|err| ProtocolError::ProxyConfig(format!("invalid proxy URL: {err}")))?;
        match parsed.scheme() {
            "http" | "https" | "socks5" | "socks5h" => Ok(parsed),
            other => Err(ProtocolError::ProxyConfig(format!(
                "unsupported proxy scheme `{other}` (expected http, https, socks5, or socks5h)"
            ))),
        }
    }

    /// Returns `true` if `target_url` matches any pattern in `no_proxy`.
    pub fn should_bypass(&self, target_url: &Url) -> bool {
        let Some(host) = target_url.host_str() else {
            return false;
        };
        let host_lower = host
            .trim_matches(|c| c == '[' || c == ']')
            .to_ascii_lowercase();
        let port = target_url.port_or_known_default();

        for raw_entry in &self.no_proxy {
            let entry = raw_entry.trim();
            if entry.is_empty() {
                continue;
            }
            if entry == "*" {
                return true;
            }
            if let Some((pattern_host, pattern_port)) = split_host_port_pattern(entry) {
                if let Some(target_port) = port
                    && pattern_port == target_port
                    && no_proxy_host_matches(&host_lower, pattern_host)
                {
                    return true;
                }
            } else if no_proxy_host_matches(&host_lower, entry) {
                return true;
            }
        }
        false
    }
}

fn split_host_port_pattern(entry: &str) -> Option<(&str, u16)> {
    // Do not split bare IPv6 addresses like `::1` without brackets.
    if entry.starts_with('[') {
        let (addr, rest) = entry.strip_prefix('[')?.split_once(']')?;
        let port_str = rest.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok()?;
        return Some((addr, port));
    }
    if entry.matches(':').count() == 1 {
        let (host, port_str) = entry.split_once(':')?;
        let port = port_str.parse::<u16>().ok()?;
        return Some((host, port));
    }
    None
}

fn no_proxy_host_matches(host_lower: &str, pattern: &str) -> bool {
    let cleaned = pattern
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if cleaned.is_empty() {
        return false;
    }
    if host_lower == cleaned {
        return true;
    }
    if let Some(suffix) = cleaned
        .strip_prefix("*.")
        .or_else(|| cleaned.strip_prefix('.'))
    {
        return !suffix.is_empty()
            && (host_lower == suffix || host_lower.ends_with(&format!(".{suffix}")));
    }
    false
}

/// Recorded redirect hop metadata for wire-level inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedirectHop {
    pub from_url: String,
    pub to_url: String,
    pub status: u16,
    #[serde(default)]
    pub stripped_headers: Vec<String>,
}

/// Optional per-request overrides for [`HttpEngine::execute_with_options`] and
/// [`HttpEngine::execute_detailed`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HttpExecutionOptions {
    /// Typed request body overriding `HttpRequestInput.body` when `Some`.
    #[serde(default)]
    pub body: Option<HttpBody>,
    /// Per-host TLS configurations (merged ahead of workspace defaults).
    #[serde(default)]
    pub tls_configs: Vec<HostTlsConfig>,
    /// Optional proxy configuration overriding workspace default proxy.
    #[serde(default)]
    pub proxy: Option<ProxyConfig>,
    /// When `true`, measures DNS lookup and TCP connect latency on direct connections.
    #[serde(default)]
    pub measure_connection_timing: bool,
    /// When `Some(false)`, disables redirect following and returns 3xx responses directly.
    #[serde(default)]
    pub follow_redirects: Option<bool>,
    /// Overrides `HttpRequestInput.max_redirects` when `Some` (clamped to [`MAX_ALLOWED_REDIRECTS`]).
    #[serde(default)]
    pub max_redirects: Option<usize>,
    /// Optional per-request total timeout in milliseconds.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

/// Measured DNS lookup and TCP connect timing probe (in milliseconds).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetworkTimingProbe {
    pub dns_lookup_ms: f64,
    pub tcp_connect_ms: f64,
    pub resolved_addr: Option<String>,
}

/// Timing breakdown recorded during HTTP execution (in milliseconds).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingBreakdown {
    pub ttfb_ms: f64,
    pub download_ms: f64,
    pub total_ms: f64,
    pub redirects_followed: usize,
}

impl TimingBreakdown {
    /// Combines this timing summary with an optional [`NetworkTimingProbe`] into a
    /// [`DetailedTimingBreakdown`], guaranteeing waterfall consistency
    /// (`total_ms >= dns_lookup_ms + tcp_connect_ms + ttfb_ms + download_ms`).
    pub fn with_connection_timing(
        &self,
        probe: Option<&NetworkTimingProbe>,
    ) -> DetailedTimingBreakdown {
        let dns_lookup_ms = probe.map(|p| p.dns_lookup_ms);
        let tcp_connect_ms = probe.map(|p| p.tcp_connect_ms);
        let component_sum = dns_lookup_ms.unwrap_or(0.0)
            + tcp_connect_ms.unwrap_or(0.0)
            + self.ttfb_ms
            + self.download_ms;
        let total_ms = self.total_ms.max(component_sum);
        DetailedTimingBreakdown {
            dns_lookup_ms,
            tcp_connect_ms,
            ttfb_ms: self.ttfb_ms,
            download_ms: self.download_ms,
            total_ms,
            redirects_followed: self.redirects_followed,
        }
    }
}

/// Waterfall timing breakdown including measured DNS lookup and TCP connect phases.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetailedTimingBreakdown {
    pub dns_lookup_ms: Option<f64>,
    pub tcp_connect_ms: Option<f64>,
    pub ttfb_ms: f64,
    pub download_ms: f64,
    pub total_ms: f64,
    pub redirects_followed: usize,
}

/// Completed HTTP execution result paired with measured waterfall connection timings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetailedHttpExecutionResult {
    pub result: HttpExecutionResult,
    pub detailed_timing: DetailedTimingBreakdown,
    pub resolved_addr: Option<String>,
}

/// Measures DNS resolution (`tokio::net::lookup_host`) and TCP handshake
/// (`tokio::net::TcpStream::connect`) latency for `url`.
pub async fn measure_connection_timing(url: &Url) -> Result<NetworkTimingProbe, ProtocolError> {
    ensure_http_scheme(url)?;
    let host = url.host_str().ok_or(url::ParseError::EmptyHost)?;
    let port = url
        .port_or_known_default()
        .ok_or(url::ParseError::InvalidPort)?;

    let dns_started = Instant::now();
    let mut addrs = lookup_host((host, port)).await?;
    let dns_lookup_ms = dns_started.elapsed().as_secs_f64() * 1000.0;

    let Some(target_addr) = addrs.next() else {
        return Err(ProtocolError::Io(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            format!("no socket addresses resolved for `{host}:{port}`"),
        )));
    };

    let tcp_started = Instant::now();
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target_addr))
        .await
        .map_err(|_| {
            ProtocolError::Timeout(format!("TCP connect timed out for {target_addr}"))
        })??;
    let tcp_connect_ms = tcp_started.elapsed().as_secs_f64() * 1000.0;
    drop(stream);

    Ok(NetworkTimingProbe {
        dns_lookup_ms,
        tcp_connect_ms,
        resolved_addr: Some(target_addr.to_string()),
    })
}

/// Storage representation of a downloaded response payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "storage", rename_all = "snake_case")]
pub enum PayloadStorage {
    Inline {
        bytes: Vec<u8>,
    },
    SpilledFile {
        path: PathBuf,
        line_offsets: Vec<u64>,
    },
}

/// Completed HTTP response metadata and payload handle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpExecutionResult {
    pub status: u16,
    pub final_url: String,
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub sent_headers: Vec<(String, String)>,
    #[serde(default)]
    pub redirect_hops: Vec<RedirectHop>,
    pub total_bytes: u64,
    pub total_lines: usize,
    pub sha256_hex: String,
    pub timing: TimingBreakdown,
    pub payload: PayloadStorage,
}

impl HttpExecutionResult {
    /// Reads an exact raw byte slice `[offset, offset + length)` without UTF-8 lossy decoding,
    /// clamped to [`MAX_RAW_SLICE_BYTES`]. Supports both inline and spilled payloads.
    pub fn read_byte_range(&self, offset: u64, length: usize) -> Result<Vec<u8>, ProtocolError> {
        let clamped_len = length.min(MAX_RAW_SLICE_BYTES);
        if clamped_len == 0 || offset >= self.total_bytes {
            return Ok(Vec::new());
        }
        let available = self.total_bytes.saturating_sub(offset);
        let to_read = usize::try_from(available).map_or(clamped_len, |a| a.min(clamped_len));
        if to_read == 0 {
            return Ok(Vec::new());
        }

        match &self.payload {
            PayloadStorage::Inline { bytes } => {
                let start = usize::try_from(offset).map_err(|_| {
                    ProtocolError::InvalidPayloadState("byte range offset overflow".to_owned())
                })?;
                if start >= bytes.len() {
                    return Ok(Vec::new());
                }
                let end = start.saturating_add(to_read).min(bytes.len());
                Ok(bytes[start..end].to_vec())
            }
            PayloadStorage::SpilledFile { path, .. } => {
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(offset))?;
                let mut buf = vec![0u8; to_read];
                let mut filled = 0usize;
                while filled < to_read {
                    let n = file.read(&mut buf[filled..])?;
                    if n == 0 {
                        break;
                    }
                    filled += n;
                }
                buf.truncate(filled);
                Ok(buf)
            }
        }
    }

    /// Reads a slice of lines `[start_line, start_line + count)` without loading
    /// the entire spilled file into memory.
    ///
    /// `count` is clamped to [`MAX_LINES_PER_READ`] and the returned slice length
    /// is clamped to [`MAX_RANGE_BYTES`]. Requests with `count == 0`
    /// or `start_line >= total_lines` return an empty buffer; corrupt offset
    /// tables yield [`ProtocolError::InvalidPayloadState`] instead of panicking.
    pub fn read_line_range(
        &self,
        start_line: usize,
        count: usize,
    ) -> Result<Vec<u8>, ProtocolError> {
        let count = count.min(MAX_LINES_PER_READ);
        if count == 0 || start_line >= self.total_lines {
            return Ok(Vec::new());
        }
        let end_line = start_line.saturating_add(count).min(self.total_lines);

        match &self.payload {
            PayloadStorage::Inline { bytes } => {
                let offsets = build_line_offsets(bytes);
                let start_pos = offsets
                    .get(start_line)
                    .and_then(|offset| usize::try_from(*offset).ok())
                    .ok_or_else(|| {
                        ProtocolError::InvalidPayloadState(format!(
                            "inline line offset {start_line} out of bounds"
                        ))
                    })?;
                let end_pos = if end_line < offsets.len() {
                    offsets
                        .get(end_line)
                        .and_then(|offset| usize::try_from(*offset).ok())
                        .ok_or_else(|| {
                            ProtocolError::InvalidPayloadState(format!(
                                "inline line offset {end_line} out of bounds"
                            ))
                        })?
                } else {
                    bytes.len()
                };
                let slice = bytes.get(start_pos..end_pos).ok_or_else(|| {
                    ProtocolError::InvalidPayloadState(
                        "inline line byte range out of bounds".to_owned(),
                    )
                })?;
                let len = slice.len().min(MAX_RANGE_BYTES);
                Ok(slice[..len].to_vec())
            }
            PayloadStorage::SpilledFile { path, line_offsets } => {
                let start_pos = *line_offsets.get(start_line).ok_or_else(|| {
                    ProtocolError::InvalidPayloadState(format!(
                        "spilled line offset {start_line} out of bounds"
                    ))
                })?;
                let end_pos = if end_line < line_offsets.len() {
                    *line_offsets.get(end_line).ok_or_else(|| {
                        ProtocolError::InvalidPayloadState(format!(
                            "spilled line offset {end_line} out of bounds"
                        ))
                    })?
                } else {
                    self.total_bytes
                };
                if end_pos < start_pos {
                    return Err(ProtocolError::InvalidPayloadState(
                        "line offsets are not monotonic".to_owned(),
                    ));
                }
                let len = usize::try_from(end_pos - start_pos)
                    .map_err(|_| {
                        ProtocolError::InvalidPayloadState("line range length overflow".to_owned())
                    })?
                    .min(MAX_RANGE_BYTES);
                let mut file = File::open(path)?;
                file.seek(SeekFrom::Start(start_pos))?;
                let mut buf = vec![0u8; len];
                file.read_exact(&mut buf)?;
                Ok(buf)
            }
        }
    }
}

/// Streaming HTTP client engine with strict redirect security, per-host TLS/mTLS,
/// proxy + `NO_PROXY` support, multipart/binary bodies, and 256 KiB payload spilling.
#[derive(Debug, Clone)]
pub struct HttpEngine {
    client: Client,
    spill_dir: PathBuf,
    spill_threshold_bytes: usize,
    tls_configs: Vec<HostTlsConfig>,
    proxy: Option<ProxyConfig>,
}

impl HttpEngine {
    /// Creates a new `HttpEngine` storing spilled payloads under `spill_dir`.
    pub fn new(spill_dir: PathBuf) -> Result<Self, ProtocolError> {
        Self::with_threshold(spill_dir, SPILL_THRESHOLD_BYTES)
    }

    /// Creates a new `HttpEngine` with a custom spill threshold (useful for tests).
    pub fn with_threshold(
        spill_dir: PathBuf,
        spill_threshold_bytes: usize,
    ) -> Result<Self, ProtocolError> {
        Self::with_config(spill_dir, spill_threshold_bytes, Vec::new(), None)
    }

    /// Creates a new `HttpEngine` with workspace-level per-host TLS settings and proxy config.
    pub fn with_config(
        spill_dir: PathBuf,
        spill_threshold_bytes: usize,
        tls_configs: Vec<HostTlsConfig>,
        proxy: Option<ProxyConfig>,
    ) -> Result<Self, ProtocolError> {
        ensure_rustls_crypto_provider();
        if let Some(p) = &proxy {
            p.validate()?;
        }
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .build()?;
        Ok(Self {
            client,
            spill_dir,
            spill_threshold_bytes,
            tls_configs,
            proxy,
        })
    }

    /// Executes an HTTP request with streaming body capture and safe redirect handling.
    pub async fn execute(
        &self,
        input: &HttpRequestInput,
    ) -> Result<HttpExecutionResult, ProtocolError> {
        self.execute_with_options(input, &HttpExecutionOptions::default())
            .await
    }

    /// Executes an HTTP request with per-request TLS, proxy, and typed body overrides.
    pub async fn execute_with_options(
        &self,
        input: &HttpRequestInput,
        options: &HttpExecutionOptions,
    ) -> Result<HttpExecutionResult, ProtocolError> {
        let detailed = self.execute_detailed(input, options).await?;
        Ok(detailed.result)
    }

    /// Executes an HTTP request and returns both [`HttpExecutionResult`] and waterfall
    /// [`DetailedTimingBreakdown`] (including measured DNS lookup & TCP connect when enabled).
    pub async fn execute_detailed(
        &self,
        input: &HttpRequestInput,
        options: &HttpExecutionOptions,
    ) -> Result<DetailedHttpExecutionResult, ProtocolError> {
        let initial_url = Url::parse(&input.url)?;
        ensure_http_scheme(&initial_url)?;

        let active_proxy = options.proxy.as_ref().or(self.proxy.as_ref());
        if let Some(p) = active_proxy {
            p.validate()?;
        }

        let probe = if options.measure_connection_timing
            && active_proxy.is_none_or(|p| p.should_bypass(&initial_url))
        {
            measure_connection_timing(&initial_url).await.ok()
        } else {
            None
        };

        let started = Instant::now();
        let timeout_budget = options
            .timeout_ms
            .filter(|&ms| ms > 0)
            .map(Duration::from_millis);

        let (response, redirects_followed, sent_headers, redirect_hops) =
            if let Some(budget) = timeout_budget {
                tokio::time::timeout(
                    budget,
                    self.send_following_redirects(input, options, active_proxy, Some(budget)),
                )
                .await
                .map_err(|_| {
                    ProtocolError::Timeout(format!(
                        "HTTP request timed out after {}ms",
                        budget.as_millis()
                    ))
                })??
            } else {
                self.send_following_redirects(input, options, active_proxy, None)
                    .await?
            };

        let ttfb_ms = started.elapsed().as_secs_f64() * 1000.0;
        let download_started = Instant::now();

        let status = response.status().as_u16();
        let final_url = response.url().to_string();
        let headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_owned(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();

        let (payload, total_bytes, total_lines, sha256_hex) = if let Some(budget) = timeout_budget {
            let remaining = budget
                .checked_sub(started.elapsed())
                .unwrap_or(Duration::from_millis(1));
            tokio::time::timeout(remaining, self.capture_response_body(response))
                .await
                .map_err(|_| {
                    ProtocolError::Timeout(format!(
                        "HTTP response body timed out after {}ms",
                        budget.as_millis()
                    ))
                })??
        } else {
            self.capture_response_body(response).await?
        };

        let download_ms = download_started.elapsed().as_secs_f64() * 1000.0;
        let total_ms = started.elapsed().as_secs_f64() * 1000.0;

        let mut timing = TimingBreakdown {
            ttfb_ms,
            download_ms,
            total_ms,
            redirects_followed,
        };
        let detailed_timing = timing.with_connection_timing(probe.as_ref());
        timing.total_ms = detailed_timing.total_ms;
        let resolved_addr = probe.and_then(|p| p.resolved_addr);

        let result = HttpExecutionResult {
            status,
            final_url,
            headers,
            sent_headers,
            redirect_hops,
            total_bytes,
            total_lines,
            sha256_hex,
            timing,
            payload,
        };

        Ok(DetailedHttpExecutionResult {
            result,
            detailed_timing,
            resolved_addr,
        })
    }

    async fn capture_response_body(
        &self,
        response: reqwest::Response,
    ) -> Result<(PayloadStorage, u64, usize, String), ProtocolError> {
        let mut stream = response.bytes_stream();
        let mut hasher = Sha256::new();
        let mut inline_buf = Vec::new();
        let mut spill_file: Option<(PathBuf, File)> = None;
        let mut spill_cleanup = SpillCleanupGuard::new();
        let mut line_offsets: Vec<u64> = vec![0];
        let mut total_bytes = 0u64;

        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res?;
            hasher.update(&chunk);

            // Track line starts for O(1) virtualized range reads.
            for (idx, &byte) in chunk.iter().enumerate() {
                if byte == b'\n' {
                    let next_offset = total_bytes + u64::try_from(idx + 1).unwrap_or(0);
                    line_offsets.push(next_offset);
                }
            }
            total_bytes += u64::try_from(chunk.len()).unwrap_or(0);

            if let Some((_, file)) = spill_file.as_mut() {
                file.write_all(&chunk)?;
            } else if inline_buf.len().saturating_add(chunk.len()) > self.spill_threshold_bytes {
                let (path, mut file) = create_private_spill_file(&self.spill_dir)?;
                spill_cleanup.arm(path.clone());
                if !inline_buf.is_empty() {
                    file.write_all(&inline_buf)?;
                    inline_buf.clear();
                    inline_buf.shrink_to_fit();
                }
                file.write_all(&chunk)?;
                spill_file = Some((path, file));
            } else {
                inline_buf.extend_from_slice(&chunk);
            }
        }

        // Remove trailing empty line offset if payload ended exactly on '\n'.
        if total_bytes > 0 && line_offsets.last().copied() == Some(total_bytes) {
            line_offsets.pop();
        }
        let total_lines = if total_bytes == 0 {
            0
        } else {
            line_offsets.len()
        };

        let payload = if let Some((path, mut file)) = spill_file {
            file.flush()?;
            spill_cleanup.disarm();
            PayloadStorage::SpilledFile { path, line_offsets }
        } else {
            PayloadStorage::Inline { bytes: inline_buf }
        };

        Ok((
            payload,
            total_bytes,
            total_lines,
            to_hex_lower(&hasher.finalize()),
        ))
    }

    /// Sends the request, following redirects manually with scheme validation,
    /// per-hop TLS/proxy scoping, and cross-origin header stripping.
    async fn send_following_redirects(
        &self,
        input: &HttpRequestInput,
        options: &HttpExecutionOptions,
        active_proxy: Option<&ProxyConfig>,
        per_hop_timeout: Option<Duration>,
    ) -> Result<
        (
            reqwest::Response,
            usize,
            Vec<(String, String)>,
            Vec<RedirectHop>,
        ),
        ProtocolError,
    > {
        let mut current_url = Url::parse(&input.url)?;
        ensure_http_scheme(&current_url)?;
        let mut current_method = Method::from_bytes(input.method.as_bytes())
            .map_err(|_| ProtocolError::InvalidMethod(input.method.clone()))?;
        let mut current_headers = build_header_map(&input.headers)?;

        let mut current_body = if let Some(typed) = &options.body {
            Some(ResolvedBody::Typed(typed.clone()))
        } else {
            input.body.clone().map(ResolvedBody::Raw)
        };

        let mut merged_tls: Vec<HostTlsConfig> = options.tls_configs.clone();
        merged_tls.extend(self.tls_configs.iter().cloned());

        let follow_redirects = options.follow_redirects.unwrap_or(true);
        let max_redirects = options
            .max_redirects
            .unwrap_or(input.max_redirects)
            .min(MAX_ALLOWED_REDIRECTS);

        let mut redirects_followed = 0usize;
        let mut redirect_hops: Vec<RedirectHop> = Vec::new();
        let mut last_sent_headers: Vec<(String, String)>;

        let response = loop {
            let hop_client = self.client_for_hop(&current_url, &merged_tls, active_proxy)?;
            let hop_headers = prepare_hop_headers(&current_headers, current_body.as_ref());
            last_sent_headers = redact_headers_for_trace(&hop_headers, current_body.as_ref());

            let mut req_builder = hop_client
                .request(current_method.clone(), current_url.clone())
                .headers(hop_headers.clone());
            if let Some(t) = per_hop_timeout {
                req_builder = req_builder.timeout(t);
            }

            req_builder = apply_resolved_body(req_builder, &hop_headers, current_body.as_ref())?;

            let resp = req_builder.send().await.map_err(|err| {
                if err.is_timeout() {
                    ProtocolError::Timeout(err.to_string())
                } else {
                    ProtocolError::Transport(err)
                }
            })?;
            let status = resp.status();

            if follow_redirects && is_redirect_status(status.as_u16()) {
                if redirects_followed >= max_redirects {
                    return Err(ProtocolError::TooManyRedirects(max_redirects));
                }

                let location_val = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .ok_or_else(|| ProtocolError::MissingRedirectLocation(status.as_u16()))?;
                let location_str = location_val
                    .to_str()
                    .map_err(|_| ProtocolError::MissingRedirectLocation(status.as_u16()))?;
                let next_url = current_url.join(location_str)?;
                ensure_http_scheme(&next_url)?;

                let stripped_headers = if same_origin(&current_url, &next_url) {
                    Vec::new()
                } else {
                    strip_sensitive_redirect_headers_tracked(&mut current_headers)
                };

                redirect_hops.push(RedirectHop {
                    from_url: current_url.to_string(),
                    to_url: next_url.to_string(),
                    status: status.as_u16(),
                    stripped_headers,
                });

                // RFC 9110: 301/302/303 change non-GET/HEAD to GET and drop body.
                if matches!(status.as_u16(), 301..=303)
                    && current_method != Method::GET
                    && current_method != Method::HEAD
                {
                    current_method = Method::GET;
                    current_body = None;
                    current_headers.remove(reqwest::header::CONTENT_LENGTH);
                    current_headers.remove(reqwest::header::CONTENT_TYPE);
                }

                current_url = next_url;
                redirects_followed += 1;
                continue;
            }

            break resp;
        };

        Ok((
            response,
            redirects_followed,
            last_sent_headers,
            redirect_hops,
        ))
    }

    fn client_for_hop(
        &self,
        target_url: &Url,
        tls_configs: &[HostTlsConfig],
        proxy: Option<&ProxyConfig>,
    ) -> Result<Client, ProtocolError> {
        let matched_tls = find_matching_host_tls_config(target_url, tls_configs);
        let bypass_proxy = proxy.is_some_and(|p| p.should_bypass(target_url));
        let needs_custom_proxy = proxy.is_some();

        if matched_tls.is_none() && !needs_custom_proxy {
            return Ok(self.client.clone());
        }

        let mut builder = Client::builder()
            .redirect(redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT);

        if let Some(proxy_cfg) = proxy {
            if bypass_proxy {
                builder = builder.no_proxy();
            } else {
                proxy_cfg.validate()?;
                let mut req_proxy = Proxy::all(&proxy_cfg.url)
                    .map_err(|err| ProtocolError::ProxyConfig(err.to_string()))?;
                if let (Some(user), Some(pass)) = (&proxy_cfg.username, &proxy_cfg.password) {
                    req_proxy = req_proxy.basic_auth(user, pass);
                }
                builder = builder.proxy(req_proxy);
            }
        }

        if let Some(tls_cfg) = matched_tls {
            builder = apply_host_tls_config(builder, target_url, tls_cfg)?;
        }

        Ok(builder.build()?)
    }
}

#[derive(Debug, Clone)]
enum ResolvedBody {
    Raw(Vec<u8>),
    Typed(HttpBody),
}

/// Removes a partially written spill file on drop unless disarmed after a successful flush.
struct SpillCleanupGuard {
    path: Option<PathBuf>,
}

impl SpillCleanupGuard {
    fn new() -> Self {
        Self { path: None }
    }

    fn arm(&mut self, path: PathBuf) {
        self.path = Some(path);
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for SpillCleanupGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Builds the headers for a single request hop.
///
/// `reqwest`'s `RequestBuilder::multipart` appends its own `Content-Type`
/// (with boundary) and `Content-Length` headers, so any user-supplied values
/// must be dropped before the request is constructed to avoid duplicates.
fn prepare_hop_headers(headers: &HeaderMap, body: Option<&ResolvedBody>) -> HeaderMap {
    let mut prepared = headers.clone();
    if matches!(body, Some(ResolvedBody::Typed(HttpBody::Multipart { .. }))) {
        prepared.remove(reqwest::header::CONTENT_TYPE);
        prepared.remove(reqwest::header::CONTENT_LENGTH);
    }
    prepared
}

fn apply_resolved_body(
    mut req_builder: reqwest::RequestBuilder,
    headers: &HeaderMap,
    body: Option<&ResolvedBody>,
) -> Result<reqwest::RequestBuilder, ProtocolError> {
    let has_content_type = headers.contains_key(reqwest::header::CONTENT_TYPE);
    match body {
        None => Ok(req_builder),
        Some(ResolvedBody::Raw(bytes)) => Ok(req_builder.body(bytes.clone())),
        Some(ResolvedBody::Typed(HttpBody::Text {
            content,
            content_type,
        })) => {
            if !has_content_type {
                let ct = content_type
                    .as_deref()
                    .unwrap_or("text/plain; charset=utf-8");
                req_builder = req_builder.header(reqwest::header::CONTENT_TYPE, ct);
            }
            Ok(req_builder.body(content.clone()))
        }
        Some(ResolvedBody::Typed(HttpBody::Json { value })) => {
            let encoded = serde_json::to_vec(value)
                .map_err(|err| ProtocolError::InvalidPayloadState(err.to_string()))?;
            if !has_content_type {
                req_builder = req_builder.header(reqwest::header::CONTENT_TYPE, "application/json");
            }
            Ok(req_builder.body(encoded))
        }
        Some(ResolvedBody::Typed(HttpBody::Binary {
            bytes,
            content_type,
        })) => {
            if !has_content_type {
                let ct = content_type
                    .as_deref()
                    .unwrap_or("application/octet-stream");
                req_builder = req_builder.header(reqwest::header::CONTENT_TYPE, ct);
            }
            Ok(req_builder.body(bytes.clone()))
        }
        Some(ResolvedBody::Typed(HttpBody::Multipart { parts })) => {
            let mut form = Form::new();
            for part_spec in parts {
                let mut part = Part::bytes(part_spec.data.clone());
                if let Some(file_name) = &part_spec.file_name {
                    part = part.file_name(file_name.clone());
                }
                if let Some(ct) = &part_spec.content_type {
                    part = part
                        .mime_str(ct)
                        .map_err(|err| ProtocolError::Multipart(err.to_string()))?;
                }
                form = form.part(part_spec.name.clone(), part);
            }
            Ok(req_builder.multipart(form))
        }
    }
}

/// Returns `true` if `host` matches `pattern` strictly as an exact host (case-insensitive,
/// never accepting wildcards or empty strings).
pub fn host_matches_exact(host: &str, pattern: &str) -> bool {
    let h = host.trim().trim_matches(|c| c == '[' || c == ']');
    let p = pattern.trim().trim_matches(|c| c == '[' || c == ']');
    !h.is_empty() && !p.is_empty() && !p.contains('*') && h.eq_ignore_ascii_case(p)
}

/// Finds the most specific matching [`HostTlsConfig`] for `url`.
///
/// Security invariant: entries with `danger_skip_verify_for_host = true` ONLY match when
/// `host_pattern` is a strict exact host match (wildcards like `*` or `*.example.com` are
/// rejected for TLS verification bypass).
pub fn find_matching_host_tls_config<'a>(
    url: &Url,
    configs: &'a [HostTlsConfig],
) -> Option<&'a HostTlsConfig> {
    let host = url.host_str()?;

    // Priority 1: Exact host match (eligible for CA, mTLS, and opt-in danger_skip_verify_for_host).
    if let Some(exact) = configs
        .iter()
        .find(|cfg| host_matches_exact(host, &cfg.host_pattern))
    {
        return Some(exact);
    }

    // Priority 2: Safe suffix wildcard (`*.internal.local`) ONLY for non-bypass configs (CA/mTLS).
    let host_lower = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    configs.iter().find(|cfg| {
        if cfg.danger_skip_verify_for_host {
            return false;
        }
        let pattern = cfg.host_pattern.trim().to_ascii_lowercase();
        let Some(suffix) = pattern.strip_prefix("*.") else {
            return false;
        };
        !suffix.is_empty() && !suffix.contains('*') && host_lower.ends_with(&format!(".{suffix}"))
    })
}

/// Safe RAII buffer that wipes sensitive byte material (such as mTLS private keys)
/// on drop without requiring `unsafe` code.
struct WipedBytes(Vec<u8>);

impl Drop for WipedBytes {
    fn drop(&mut self) {
        self.0.fill(0);
        black_box(self.0.as_slice());
    }
}

fn apply_host_tls_config(
    mut builder: reqwest::ClientBuilder,
    target_url: &Url,
    cfg: &HostTlsConfig,
) -> Result<reqwest::ClientBuilder, ProtocolError> {
    if let Some(ca_path) = &cfg.custom_ca_pem_path {
        let pem = fs::read(ca_path).map_err(|err| {
            ProtocolError::TlsConfig(format!("failed to read custom CA PEM `{ca_path}`: {err}"))
        })?;
        let certs = Certificate::from_pem_bundle(&pem)
            .or_else(|_| Certificate::from_pem(&pem).map(|c| vec![c]))
            .map_err(|err| {
                ProtocolError::TlsConfig(format!("invalid custom CA PEM `{ca_path}`: {err}"))
            })?;
        if certs.is_empty() {
            return Err(ProtocolError::TlsConfig(format!(
                "custom CA PEM `{ca_path}` contains no valid certificates"
            )));
        }
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
    }

    match (&cfg.client_cert_pem_path, &cfg.client_key_pem_path) {
        (Some(cert_path), Some(key_path)) => {
            let mut combined = WipedBytes(fs::read(cert_path).map_err(|err| {
                ProtocolError::TlsConfig(format!(
                    "failed to read mTLS client cert `{cert_path}`: {err}"
                ))
            })?);
            let key_bytes = WipedBytes(fs::read(key_path).map_err(|err| {
                ProtocolError::TlsConfig(format!(
                    "failed to read mTLS client key `{key_path}`: {err}"
                ))
            })?);
            if !combined.0.ends_with(b"\n") {
                combined.0.push(b'\n');
            }
            combined.0.extend_from_slice(&key_bytes.0);
            let identity = Identity::from_pem(&combined.0).map_err(|err| {
                ProtocolError::TlsConfig(format!(
                    "invalid mTLS identity from `{cert_path}` + `{key_path}`: {err}"
                ))
            })?;
            builder = builder.identity(identity);
        }
        (Some(combined_path), None) => {
            let pem = WipedBytes(fs::read(combined_path).map_err(|err| {
                ProtocolError::TlsConfig(format!(
                    "failed to read mTLS combined PEM `{combined_path}`: {err}"
                ))
            })?);
            let identity = Identity::from_pem(&pem.0).map_err(|err| {
                ProtocolError::TlsConfig(format!(
                    "invalid mTLS identity in `{combined_path}`: {err}"
                ))
            })?;
            builder = builder.identity(identity);
        }
        (None, Some(key_path)) => {
            return Err(ProtocolError::TlsConfig(format!(
                "mTLS client key `{key_path}` provided without client_cert_pem_path"
            )));
        }
        (None, None) => {}
    }

    if cfg.danger_skip_verify_for_host {
        let host = target_url.host_str().unwrap_or("");
        if host_matches_exact(host, &cfg.host_pattern) {
            builder = builder.danger_accept_invalid_certs(true);
        } else {
            return Err(ProtocolError::TlsConfig(format!(
                "refusing danger_skip_verify_for_host for non-exact host pattern `{}`",
                cfg.host_pattern
            )));
        }
    }

    Ok(builder)
}

/// Returns `true` if two URLs share `(scheme, host, effective_port)`.
pub fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// Strips authentication, cookie, and origin-specific headers (including `Content-Length`)
/// on cross-origin redirects per Guardrail §2.
pub fn strip_sensitive_redirect_headers(headers: &mut HeaderMap) {
    let _ = strip_sensitive_redirect_headers_tracked(headers);
}

fn strip_sensitive_redirect_headers_tracked(headers: &mut HeaderMap) -> Vec<String> {
    let mut stripped = Vec::new();
    let targets = [
        reqwest::header::AUTHORIZATION,
        reqwest::header::PROXY_AUTHORIZATION,
        reqwest::header::COOKIE,
        reqwest::header::HOST,
        reqwest::header::CONTENT_LENGTH,
        HeaderName::from_static("x-api-key"),
    ];
    for name in targets {
        if headers.remove(&name).is_some() {
            stripped.push(name.as_str().to_owned());
        }
    }
    stripped
}

fn is_sensitive_trace_header(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "x-api-key"
            | "api-key"
            | "x-auth-token"
            | "x-access-token"
    ) || lower.contains("secret")
        || lower.contains("token")
}

fn redact_trace_header_value(name: &str, raw_value: &str) -> String {
    if !is_sensitive_trace_header(name) || raw_value.trim().is_empty() {
        return raw_value.to_owned();
    }
    if (name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("proxy-authorization"))
        && let Some((scheme, _)) = raw_value.trim().split_once(' ')
    {
        return format!("{scheme} ••••");
    }
    "••••".to_owned()
}

fn redact_headers_for_trace(
    headers: &HeaderMap,
    body: Option<&ResolvedBody>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| {
            let key = k.as_str().to_owned();
            let raw = String::from_utf8_lossy(v.as_bytes());
            let val = redact_trace_header_value(&key, &raw);
            (key, val)
        })
        .collect();
    let has_ct = headers.contains_key(reqwest::header::CONTENT_TYPE);
    if !has_ct {
        match body {
            Some(ResolvedBody::Typed(HttpBody::Text { content_type, .. })) => {
                out.push((
                    "content-type".to_owned(),
                    content_type
                        .as_deref()
                        .unwrap_or("text/plain; charset=utf-8")
                        .to_owned(),
                ));
            }
            Some(ResolvedBody::Typed(HttpBody::Json { .. })) => {
                out.push(("content-type".to_owned(), "application/json".to_owned()));
            }
            Some(ResolvedBody::Typed(HttpBody::Binary { content_type, .. })) => {
                out.push((
                    "content-type".to_owned(),
                    content_type
                        .as_deref()
                        .unwrap_or("application/octet-stream")
                        .to_owned(),
                ));
            }
            Some(ResolvedBody::Typed(HttpBody::Multipart { .. })) => {
                out.push(("content-type".to_owned(), "multipart/form-data".to_owned()));
            }
            _ => {}
        }
    }
    out
}

/// Rejects any URL whose scheme is not `http` or `https`.
pub(crate) fn ensure_http_scheme(url: &Url) -> Result<(), ProtocolError> {
    match url.scheme() {
        "http" | "https" => Ok(()),
        other => Err(ProtocolError::UnsupportedScheme(other.to_owned())),
    }
}

const fn is_redirect_status(code: u16) -> bool {
    matches!(code, 301 | 302 | 303 | 307 | 308)
}

pub(crate) fn build_header_map(pairs: &[(String, String)]) -> Result<HeaderMap, ProtocolError> {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ProtocolError::InvalidHeaderName(name.clone()))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|_| ProtocolError::InvalidHeaderValue(name.clone()))?;
        map.append(header_name, header_value);
    }
    Ok(map)
}

fn create_private_spill_file(dir: &Path) -> Result<(PathBuf, File), ProtocolError> {
    create_private_dir(dir)?;
    let path = dir.join(format!("payload_{}.bin", Ulid::new()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(&path)?;
    Ok((path, file))
}

fn create_private_dir(dir: &Path) -> Result<(), ProtocolError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                return Err(ProtocolError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("spill directory `{}` must not be a symlink", dir.display()),
                )));
            }
            if !file_type.is_dir() {
                return Err(ProtocolError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("spill path `{}` is not a directory", dir.display()),
                )));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = meta.permissions().mode() & 0o777;
                if mode != 0o700 {
                    return Err(ProtocolError::Io(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!(
                            "spill directory `{}` must have permissions 0700 (found {mode:04o})",
                            dir.display()
                        ),
                    )));
                }
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                builder.mode(0o700);
            }
            builder.create(dir)?;
            Ok(())
        }
        Err(err) => Err(ProtocolError::Io(err)),
    }
}

fn build_line_offsets(bytes: &[u8]) -> Vec<u64> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut offsets = vec![0u64];
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' && idx + 1 < bytes.len() {
            offsets.push(u64::try_from(idx + 1).unwrap_or(0));
        }
    }
    offsets
}

fn to_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;

    /// Creates a private (0700 on Unix) spill subdirectory under a tempdir root.
    ///
    /// `tempfile::tempdir()` creates 0755 directories under a typical umask, which
    /// the spill directory validation correctly rejects.
    fn private_spill_dir(root: &Path) -> PathBuf {
        let spill_dir = root.join("spill");
        create_private_dir(&spill_dir).unwrap();
        spill_dir
    }

    #[tokio::test]
    async fn cross_origin_redirect_strips_auth_and_cookie() {
        // Target server (different port -> different origin).
        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();

        let target_handle = tokio::spawn(async move {
            let (mut socket, _) = target_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            let req_text = String::from_utf8_lossy(&buf[..n]).to_lowercase();

            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            socket.write_all(resp.as_bytes()).await.unwrap();
            req_text
        });

        // Origin server redirects to target_addr.
        let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_addr = origin_listener.local_addr().unwrap();

        let origin_handle = tokio::spawn(async move {
            let (mut socket, _) = origin_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        let res = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{origin_addr}/start"),
                headers: vec![
                    (
                        "Authorization".to_owned(),
                        "Bearer top-secret-token".to_owned(),
                    ),
                    ("Cookie".to_owned(), "session=super-secret".to_owned()),
                    ("X-Custom".to_owned(), "keep-me".to_owned()),
                ],
                body: None,
                max_redirects: 5,
            })
            .await
            .unwrap();

        origin_handle.await.unwrap();
        let received_at_target = target_handle.await.unwrap();

        assert_eq!(res.status, 200);
        assert_eq!(res.timing.redirects_followed, 1);
        assert!(!received_at_target.contains("authorization:"));
        assert!(!received_at_target.contains("cookie:"));
        assert!(received_at_target.contains("x-custom: keep-me"));
    }

    #[tokio::test]
    async fn cross_origin_307_and_308_redirect_strips_content_length_and_auth() {
        for status_line in ["307 Temporary Redirect", "308 Permanent Redirect"] {
            let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let target_addr = target_listener.local_addr().unwrap();
            let target_handle = tokio::spawn(async move {
                let (mut socket, _) = target_listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                let req_text = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                socket.write_all(resp.as_bytes()).await.unwrap();
                req_text
            });

            let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let origin_addr = origin_listener.local_addr().unwrap();
            let status_owned = status_line.to_owned();
            let origin_handle = tokio::spawn(async move {
                let (mut socket, _) = origin_listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let _ = socket.read(&mut buf).await.unwrap();
                let resp = format!(
                    "HTTP/1.1 {status_owned}\r\nLocation: http://{target_addr}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                socket.write_all(resp.as_bytes()).await.unwrap();
            });

            let dir = tempfile::tempdir().unwrap();
            let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
            let res = engine
                .execute(&HttpRequestInput {
                    method: "GET".to_owned(),
                    url: format!("http://{origin_addr}/start"),
                    headers: vec![
                        ("Authorization".to_owned(), "Bearer top-secret".to_owned()),
                        (
                            "Proxy-Authorization".to_owned(),
                            "Basic proxy-secret".to_owned(),
                        ),
                        ("Cookie".to_owned(), "sid=secret".to_owned()),
                        ("Host".to_owned(), "origin.override.local".to_owned()),
                        ("X-Api-Key".to_owned(), "api-secret".to_owned()),
                        ("Content-Length".to_owned(), "0".to_owned()),
                        ("X-Keep".to_owned(), "still-here".to_owned()),
                    ],
                    body: None,
                    max_redirects: 5,
                })
                .await
                .unwrap();

            origin_handle.await.unwrap();
            let received = target_handle.await.unwrap();

            assert_eq!(res.status, 200);
            assert_eq!(res.timing.redirects_followed, 1);
            for absent in [
                "authorization:",
                "proxy-authorization:",
                "cookie:",
                "host: origin.override.local",
                "x-api-key:",
                "content-length:",
            ] {
                assert!(
                    !received.contains(absent),
                    "cross-origin {status_line} must strip {absent}, got:\n{received}"
                );
            }
            assert!(received.contains("x-keep: still-here"));
        }
    }

    #[test]
    fn host_tls_config_enforces_exact_host_for_danger_skip_verify() {
        let configs = vec![
            HostTlsConfig {
                host_pattern: "*".to_owned(),
                client_cert_pem_path: None,
                client_key_pem_path: None,
                custom_ca_pem_path: None,
                danger_skip_verify_for_host: true,
            },
            HostTlsConfig {
                host_pattern: "*.internal.local".to_owned(),
                client_cert_pem_path: None,
                client_key_pem_path: None,
                custom_ca_pem_path: None,
                danger_skip_verify_for_host: true,
            },
            HostTlsConfig {
                host_pattern: "dev.internal.local".to_owned(),
                client_cert_pem_path: None,
                client_key_pem_path: None,
                custom_ca_pem_path: None,
                danger_skip_verify_for_host: true,
            },
            HostTlsConfig {
                host_pattern: "*.corp.local".to_owned(),
                client_cert_pem_path: None,
                client_key_pem_path: None,
                custom_ca_pem_path: Some("/nonexistent/ca.pem".to_owned()),
                danger_skip_verify_for_host: false,
            },
        ];

        // Wildcard danger_skip_verify_for_host MUST NEVER match.
        let other_internal = Url::parse("https://prod.internal.local/api").unwrap();
        assert!(find_matching_host_tls_config(&other_internal, &configs).is_none());

        // Exact host match works for danger_skip_verify_for_host.
        let dev = Url::parse("https://DEV.INTERNAL.LOCAL/api").unwrap();
        let matched_dev = find_matching_host_tls_config(&dev, &configs).unwrap();
        assert_eq!(matched_dev.host_pattern, "dev.internal.local");
        assert!(matched_dev.danger_skip_verify_for_host);

        // Non-bypass wildcard CA config matches subdomain.
        let corp = Url::parse("https://api.corp.local/v1").unwrap();
        let matched_corp = find_matching_host_tls_config(&corp, &configs).unwrap();
        assert_eq!(matched_corp.host_pattern, "*.corp.local");
        assert!(!matched_corp.danger_skip_verify_for_host);
    }

    #[tokio::test]
    async fn invalid_tls_pem_paths_return_typed_tls_config_error() {
        let dir = tempfile::tempdir().unwrap();
        let bad_pem = dir.path().join("bad-ca.pem");
        fs::write(&bad_pem, b"not a valid pem certificate").unwrap();

        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        let err = engine
            .execute_with_options(
                &HttpRequestInput {
                    method: "GET".to_owned(),
                    url: "https://exact.local/test".to_owned(),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    tls_configs: vec![HostTlsConfig {
                        host_pattern: "exact.local".to_owned(),
                        client_cert_pem_path: None,
                        client_key_pem_path: None,
                        custom_ca_pem_path: Some(bad_pem.to_string_lossy().into_owned()),
                        danger_skip_verify_for_host: false,
                    }],
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ProtocolError::TlsConfig(_)));

        // Key without cert must also fail cleanly with TlsConfig.
        let key_only_err = engine
            .execute_with_options(
                &HttpRequestInput {
                    method: "GET".to_owned(),
                    url: "https://exact.local/test".to_owned(),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    tls_configs: vec![HostTlsConfig {
                        host_pattern: "exact.local".to_owned(),
                        client_cert_pem_path: None,
                        client_key_pem_path: Some(bad_pem.to_string_lossy().into_owned()),
                        custom_ca_pem_path: None,
                        danger_skip_verify_for_host: false,
                    }],
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(key_only_err, ProtocolError::TlsConfig(_)));

        // HttpRequestInput::from_http_spec filters disabled headers cleanly.
        let spec = radome_core::HttpSpec {
            method: "POST".to_owned(),
            url: "http://127.0.0.1/test".to_owned(),
            headers: vec![
                radome_core::HeaderItem {
                    name: "X-On".to_owned(),
                    value: "1".to_owned(),
                    enabled: true,
                },
                radome_core::HeaderItem {
                    name: "X-Off".to_owned(),
                    value: "0".to_owned(),
                    enabled: false,
                },
            ],
            body: Some("hello".to_owned()),
            body_mode: None,
            query_params: Vec::new(),
            form_fields: Vec::new(),
            multipart_fields: Vec::new(),
            binary_file_path: None,
            binary_file_name: None,
            binary_content_type: None,
        };
        let converted = HttpRequestInput::from_http_spec(&spec);
        assert_eq!(converted.headers, vec![("X-On".to_owned(), "1".to_owned())]);
        assert_eq!(converted.body.as_deref(), Some(b"hello".as_slice()));
    }

    #[tokio::test]
    async fn proxy_routes_traffic_and_no_proxy_bypasses() {
        // Local mock HTTP proxy returning a marker header when hit.
        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let proxy_server = tokio::spawn(async move {
            let (mut socket, _) = proxy_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let resp = "HTTP/1.1 200 OK\r\nX-Via-Proxy: yes\r\nContent-Length: 7\r\nConnection: close\r\n\r\nproxied";
            socket.write_all(resp.as_bytes()).await.unwrap();
            req
        });

        // Direct origin server for NO_PROXY bypass verification.
        let direct_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let direct_addr = direct_listener.local_addr().unwrap();
        let direct_server = tokio::spawn(async move {
            let (mut socket, _) = direct_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = "HTTP/1.1 200 OK\r\nX-Via-Proxy: no\r\nContent-Length: 6\r\nConnection: close\r\n\r\ndirect";
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let proxy_cfg = ProxyConfig {
            url: format!("http://{proxy_addr}"),
            username: Some("alice".to_owned()),
            password: Some("super-secret-pass".to_owned()),
            no_proxy: vec![
                format!("127.0.0.1:{}", direct_addr.port()),
                ".bypass.local".to_owned(),
            ],
        };

        // Ensure Debug redacts proxy password AND any userinfo password embedded in URL.
        let dbg_str = format!("{proxy_cfg:?}");
        assert!(!dbg_str.contains("super-secret-pass"));
        assert!(dbg_str.contains("has_password: true"));

        let url_pass_proxy = ProxyConfig {
            url: "http://alice:embedded-url-secret@127.0.0.1:8080".to_owned(),
            ..ProxyConfig::default()
        };
        let url_dbg = format!("{url_pass_proxy:?}");
        assert!(!url_dbg.contains("embedded-url-secret"));
        assert!(url_dbg.contains("***"));

        // Verify socks5 URL validation passes and unknown scheme fails.
        let socks = ProxyConfig {
            url: "socks5h://127.0.0.1:1080".to_owned(),
            ..ProxyConfig::default()
        };
        assert!(socks.validate().is_ok());
        let bad = ProxyConfig {
            url: "ftp://127.0.0.1:21".to_owned(),
            ..ProxyConfig::default()
        };
        assert!(matches!(bad.validate(), Err(ProtocolError::ProxyConfig(_))));

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();

        // 1) Request to non-bypassed host hits the proxy.
        let proxied_res = engine
            .execute_with_options(
                &HttpRequestInput {
                    method: "GET".to_owned(),
                    url: "http://proxied.example.invalid/resource".to_owned(),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    proxy: Some(proxy_cfg.clone()),
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap();
        let proxy_seen = proxy_server.await.unwrap();
        assert_eq!(proxied_res.status, 200);
        assert!(proxy_seen.contains("proxied.example.invalid"));
        assert!(
            proxied_res
                .headers
                .iter()
                .any(|(k, v)| k == "x-via-proxy" && v == "yes")
        );

        // 2) Request to NO_PROXY host goes direct.
        let direct_res = engine
            .execute_with_options(
                &HttpRequestInput {
                    method: "GET".to_owned(),
                    url: format!("http://{direct_addr}/direct"),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    proxy: Some(proxy_cfg),
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap();
        direct_server.await.unwrap();
        assert_eq!(direct_res.status, 200);
        assert!(
            direct_res
                .headers
                .iter()
                .any(|(k, v)| k == "x-via-proxy" && v == "no")
        );
    }

    #[tokio::test]
    async fn multipart_and_binary_bodies_and_detailed_timings_work() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let mut captured = Vec::new();
            // Accept connection probe + multipart request + binary request.
            for _ in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    // Connection timing probe closed immediately after TCP connect.
                    continue;
                }
                captured.push(buf[..n].to_vec());
                let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
            captured
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();

        let detailed = engine
            .execute_detailed(
                &HttpRequestInput {
                    method: "POST".to_owned(),
                    url: format!("http://{addr}/upload"),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    body: Some(HttpBody::Multipart {
                        parts: vec![
                            MultipartPart {
                                name: "note".to_owned(),
                                file_name: None,
                                content_type: Some("text/plain".to_owned()),
                                data: b"hello multipart".to_vec(),
                            },
                            MultipartPart {
                                name: "attachment".to_owned(),
                                file_name: Some("sample.bin".to_owned()),
                                content_type: Some("application/octet-stream".to_owned()),
                                data: vec![0xDE, 0xAD, 0xBE, 0xEF],
                            },
                        ],
                    }),
                    measure_connection_timing: true,
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap();

        assert_eq!(detailed.result.status, 200);
        assert!(detailed.detailed_timing.dns_lookup_ms.is_some());
        assert!(detailed.detailed_timing.tcp_connect_ms.is_some());
        assert!(detailed.resolved_addr.is_some());

        let bin_res = engine
            .execute_with_options(
                &HttpRequestInput {
                    method: "PUT".to_owned(),
                    url: format!("http://{addr}/blob"),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    body: Some(HttpBody::Binary {
                        bytes: vec![0x00, 0x01, 0x02, 0xFF],
                        content_type: None,
                    }),
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(bin_res.status, 200);

        let captured = server.await.unwrap();
        assert_eq!(captured.len(), 2);

        let mp_str = String::from_utf8_lossy(&captured[0]);
        assert!(mp_str.to_lowercase().contains("multipart/form-data"));
        assert!(mp_str.contains("name=\"note\""));
        assert!(mp_str.contains("hello multipart"));
        assert!(mp_str.contains("filename=\"sample.bin\""));

        let bin_str = String::from_utf8_lossy(&captured[1]).to_lowercase();
        assert!(bin_str.contains("content-type: application/octet-stream"));
        assert!(captured[1].ends_with(&[0x00, 0x01, 0x02, 0xFF]));
    }

    #[test]
    fn proxy_config_debug_redacts_malformed_url_password() {
        let cfg = ProxyConfig {
            url: "http://alice:malformed-url-secret@host.invalid:99999".to_owned(),
            ..ProxyConfig::default()
        };
        assert!(Url::parse(&cfg.url).is_err());
        let dbg = format!("{cfg:?}");
        assert!(
            !dbg.contains("malformed-url-secret"),
            "malformed URL password leaked in Debug: {dbg}"
        );
        assert!(dbg.contains("***"), "expected redaction marker: {dbg}");
        assert!(dbg.contains("host.invalid:99999"), "URL host lost: {dbg}");
    }

    #[test]
    fn prepare_hop_headers_strips_multipart_content_type_and_length() {
        let mut headers = HeaderMap::new();
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        headers.insert(
            reqwest::header::CONTENT_LENGTH,
            HeaderValue::from_static("999"),
        );
        headers.insert("x-custom", HeaderValue::from_static("keep-me"));

        let multipart = ResolvedBody::Typed(HttpBody::Multipart { parts: Vec::new() });
        let prepared = prepare_hop_headers(&headers, Some(&multipart));
        assert!(!prepared.contains_key(reqwest::header::CONTENT_TYPE));
        assert!(!prepared.contains_key(reqwest::header::CONTENT_LENGTH));
        assert_eq!(prepared.get("x-custom").unwrap(), "keep-me");

        let raw = ResolvedBody::Raw(b"x".to_vec());
        let kept = prepare_hop_headers(&headers, Some(&raw));
        assert!(kept.contains_key(reqwest::header::CONTENT_TYPE));
        assert!(kept.contains_key(reqwest::header::CONTENT_LENGTH));
    }

    #[tokio::test]
    async fn multipart_body_deduplicates_content_type_and_content_length() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let mut buf = [0u8; 2048];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..pos]).to_lowercase();
                    let content_length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if data.len() >= pos + 4 + content_length {
                        break;
                    }
                }
            }
            let req = String::from_utf8_lossy(&data).into_owned();
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            socket.write_all(resp.as_bytes()).await.unwrap();
            req
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        let res = engine
            .execute_with_options(
                &HttpRequestInput {
                    method: "POST".to_owned(),
                    url: format!("http://{addr}/upload"),
                    headers: vec![
                        ("Content-Type".to_owned(), "application/json".to_owned()),
                        ("Content-Length".to_owned(), "999".to_owned()),
                        ("X-Custom".to_owned(), "keep-me".to_owned()),
                    ],
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    body: Some(HttpBody::Multipart {
                        parts: vec![MultipartPart {
                            name: "file".to_owned(),
                            file_name: Some("a.txt".to_owned()),
                            content_type: Some("text/plain".to_owned()),
                            data: b"hello".to_vec(),
                        }],
                    }),
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap();
        let req = server.await.unwrap();
        assert_eq!(res.status, 200);
        let head = req.split("\r\n\r\n").next().unwrap().to_lowercase();
        assert_eq!(
            head.matches("content-type:").count(),
            1,
            "duplicate Content-Type in headers:\n{head}"
        );
        assert_eq!(
            head.matches("content-length:").count(),
            1,
            "duplicate Content-Length in headers:\n{head}"
        );
        assert!(head.contains("content-type: multipart/form-data; boundary="));
        assert!(!head.contains("application/json"));
        assert!(head.contains("x-custom: keep-me"));
        assert!(req.contains("name=\"file\""));
        assert!(req.contains("hello"));
    }

    #[tokio::test]
    async fn large_payload_spills_to_disk_and_reads_line_range() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // Generate ~512 KiB of line-delimited JSON (> 256 KiB spill threshold).
        let line_count = 8_000usize;
        let mut body = String::new();
        for i in 0..line_count {
            let _ = writeln!(
                body,
                "{{\"index\":{i},\"payload\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}}"
            );
        }
        let body_len = body.len();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 2048];
            let _ = socket.read(&mut buf).await.unwrap();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(body.as_bytes()).await.unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(private_spill_dir(dir.path())).unwrap();
        let res = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/large"),
                headers: Vec::new(),
                body: None,
                max_redirects: 3,
            })
            .await
            .unwrap();

        server.await.unwrap();

        assert_eq!(res.status, 200);
        assert_eq!(res.total_lines, line_count);
        assert!(matches!(res.payload, PayloadStorage::SpilledFile { .. }));

        let slice = res.read_line_range(7_998, 2).unwrap();
        let text = String::from_utf8(slice).unwrap();
        assert!(text.contains("\"index\":7998"));
        assert!(text.contains("\"index\":7999"));
        assert!(!text.contains("\"index\":7997"));
    }

    fn inline_result(bytes: &[u8]) -> HttpExecutionResult {
        let line_offsets = build_line_offsets(bytes);
        HttpExecutionResult {
            status: 200,
            final_url: "http://example.test/".to_owned(),
            headers: Vec::new(),
            sent_headers: Vec::new(),
            redirect_hops: Vec::new(),
            total_bytes: u64::try_from(bytes.len()).unwrap(),
            total_lines: line_offsets.len(),
            sha256_hex: String::new(),
            timing: TimingBreakdown {
                ttfb_ms: 0.0,
                download_ms: 0.0,
                total_ms: 0.0,
                redirects_followed: 0,
            },
            payload: PayloadStorage::Inline {
                bytes: bytes.to_vec(),
            },
        }
    }

    #[test]
    fn read_line_range_bounds_and_caps() {
        let mut body = String::new();
        for i in 0..2_500 {
            let _ = writeln!(body, "line-{i}");
        }
        let result = inline_result(body.as_bytes());
        assert_eq!(result.total_lines, 2_500);

        assert_eq!(result.read_line_range(0, 0).unwrap(), Vec::<u8>::new());
        assert_eq!(result.read_line_range(2_500, 1).unwrap(), Vec::<u8>::new());
        assert_eq!(
            result.read_line_range(usize::MAX, usize::MAX).unwrap(),
            Vec::<u8>::new()
        );

        let capped = result.read_line_range(0, usize::MAX).unwrap();
        let text = String::from_utf8(capped).unwrap();
        assert_eq!(text.lines().count(), MAX_LINES_PER_READ);
        assert!(text.starts_with("line-0\n"));
        assert!(text.ends_with("line-1999\n"));
        assert!(!text.contains("line-2000"));

        let tail = result.read_line_range(2_499, 10).unwrap();
        assert_eq!(tail, b"line-2499\n");
        assert_eq!(result.read_line_range(2_499, 0).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn read_line_range_caps_huge_single_line_to_max_range_bytes() {
        let huge_len = MAX_RANGE_BYTES + 1024 * 1024;

        // Spilled payload: a single line larger than MAX_RANGE_BYTES (no newline).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge-single-line.bin");
        fs::write(&path, vec![b'a'; huge_len]).unwrap();
        let spilled = HttpExecutionResult {
            status: 200,
            final_url: "http://example.test/".to_owned(),
            headers: Vec::new(),
            sent_headers: Vec::new(),
            redirect_hops: Vec::new(),
            total_bytes: u64::try_from(huge_len).unwrap(),
            total_lines: 1,
            sha256_hex: String::new(),
            timing: TimingBreakdown {
                ttfb_ms: 0.0,
                download_ms: 0.0,
                total_ms: 0.0,
                redirects_followed: 0,
            },
            payload: PayloadStorage::SpilledFile {
                path,
                line_offsets: vec![0],
            },
        };
        let spilled_slice = spilled.read_line_range(0, 1).unwrap();
        assert_eq!(spilled_slice.len(), MAX_RANGE_BYTES);
        assert!(spilled_slice.iter().all(|&b| b == b'a'));

        // Inline payload is clamped identically.
        let huge_inline = vec![b'a'; huge_len];
        let inline = inline_result(&huge_inline);
        assert_eq!(inline.total_lines, 1);
        let inline_slice = inline.read_line_range(0, 1).unwrap();
        assert_eq!(inline_slice.len(), MAX_RANGE_BYTES);
        assert!(inline_slice.iter().all(|&b| b == b'a'));
    }

    #[test]
    fn inline_line_range_matches_lines_with_and_without_trailing_newline() {
        let with_newline = inline_result(b"alpha\nbeta\ngamma\n");
        assert_eq!(with_newline.total_lines, 3);
        assert_eq!(
            with_newline.read_line_range(0, 2).unwrap(),
            b"alpha\nbeta\n"
        );
        assert_eq!(with_newline.read_line_range(2, 1).unwrap(), b"gamma\n");
        assert_eq!(
            with_newline.read_line_range(3, 5).unwrap(),
            Vec::<u8>::new()
        );

        let without_newline = inline_result(b"alpha\nbeta\ngamma");
        assert_eq!(without_newline.total_lines, 3);
        assert_eq!(
            without_newline.read_line_range(1, 2).unwrap(),
            b"beta\ngamma"
        );
        assert_eq!(without_newline.read_line_range(0, 1).unwrap(), b"alpha\n");

        let empty = inline_result(b"");
        assert_eq!(empty.total_lines, 0);
        assert_eq!(empty.read_line_range(0, 10).unwrap(), Vec::<u8>::new());
    }

    #[cfg(unix)]
    #[test]
    fn spill_file_is_private() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let spill_dir = dir.path().join("private-spill");
        let (path, _file) = create_private_spill_file(&spill_dir).unwrap();

        let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let dir_mode = fs::metadata(&spill_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600, "spill file must be 0600");
        assert_eq!(dir_mode, 0o700, "spill dir must be 0700");
        let name = path.file_name().and_then(|n| n.to_str()).unwrap();
        assert!(name.starts_with("payload_"));
        assert!(
            std::path::Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn spill_dir_rejects_symlink_and_non_directory() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = tempfile::tempdir().unwrap();

        // Regular file is rejected.
        let not_a_dir = dir.path().join("not-a-dir");
        fs::write(&not_a_dir, b"x").unwrap();
        let err = create_private_spill_file(&not_a_dir).unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::Io(ref io) if io.kind() == std::io::ErrorKind::PermissionDenied
        ));

        // Symlink to a valid 0700 directory is rejected and nothing is written through it.
        let target = dir.path().join("real-target");
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
        let link = dir.path().join("symlink-dir");
        symlink(&target, &link).unwrap();
        let err = create_private_spill_file(&link).unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::Io(ref io) if io.kind() == std::io::ErrorKind::PermissionDenied
        ));
        assert!(fs::read_dir(&target).unwrap().next().is_none());

        // World-readable 0755 directory is rejected too.
        let loose = dir.path().join("loose-dir");
        fs::create_dir(&loose).unwrap();
        fs::set_permissions(&loose, fs::Permissions::from_mode(0o755)).unwrap();
        let err = create_private_spill_file(&loose).unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::Io(ref io) if io.kind() == std::io::ErrorKind::PermissionDenied
        ));
    }

    #[test]
    fn spilled_line_range_invalid_offsets_returns_error_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrupt.bin");
        fs::write(&path, b"abc").unwrap();
        let res = HttpExecutionResult {
            status: 200,
            final_url: "http://example.test/".to_owned(),
            headers: Vec::new(),
            sent_headers: Vec::new(),
            redirect_hops: Vec::new(),
            total_bytes: 3,
            total_lines: 1,
            sha256_hex: String::new(),
            timing: TimingBreakdown {
                ttfb_ms: 0.0,
                download_ms: 0.0,
                total_ms: 0.0,
                redirects_followed: 0,
            },
            payload: PayloadStorage::SpilledFile {
                path,
                line_offsets: Vec::new(),
            },
        };
        let err = res.read_line_range(0, 1).unwrap_err();
        assert!(matches!(err, ProtocolError::InvalidPayloadState(_)));
    }

    #[tokio::test]
    async fn spilled_line_range_across_small_chunks() {
        let body = "first\nsecond\nthird\nfourth\n";
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body_bytes = body.as_bytes().to_vec();
        let body_len = body_bytes.len();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 1024];
            let _ = socket.read(&mut buf).await.unwrap();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(&body_bytes).await.unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::with_threshold(private_spill_dir(dir.path()), 16).unwrap();
        let res = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/small"),
                headers: Vec::new(),
                body: None,
                max_redirects: 0,
            })
            .await
            .unwrap();
        server.await.unwrap();

        assert_eq!(res.status, 200);
        assert!(matches!(res.payload, PayloadStorage::SpilledFile { .. }));
        assert_eq!(res.total_lines, 4);
        assert_eq!(res.read_line_range(0, 1).unwrap(), b"first\n");
        assert_eq!(res.read_line_range(1, 2).unwrap(), b"second\nthird\n");
        assert_eq!(res.read_line_range(3, 5).unwrap(), b"fourth\n");
        assert_eq!(res.read_line_range(4, 1).unwrap(), Vec::<u8>::new());
    }

    #[tokio::test]
    async fn partial_spill_file_removed_on_stream_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            let header = "HTTP/1.1 200 OK\r\nContent-Length: 10000\r\nConnection: close\r\n\r\n";
            socket.write_all(header.as_bytes()).await.unwrap();
            // Write more than the spill threshold, then close before Content-Length is met.
            let _ = socket.write_all(&[b'x'; 128]).await;
            drop(socket);
        });

        let dir = tempfile::tempdir().unwrap();
        let spill_dir = private_spill_dir(dir.path());
        let engine = HttpEngine::with_threshold(spill_dir.clone(), 16).unwrap();
        let err = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/truncated"),
                headers: Vec::new(),
                body: None,
                max_redirects: 0,
            })
            .await
            .unwrap_err();
        server.await.unwrap();
        assert!(
            matches!(err, ProtocolError::Transport(_)),
            "unexpected error: {err}"
        );
        let leftovers: Vec<String> = fs::read_dir(&spill_dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| {
                name.starts_with("payload_")
                    && std::path::Path::new(name)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
            })
            .collect();
        assert_eq!(leftovers, Vec::<String>::new());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn execute_rejects_insecure_spill_directory() {
        use std::os::unix::fs::PermissionsExt as _;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 64\r\nConnection: close\r\n\r\n";
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.write_all(&[b'z'; 64]).await;
        });

        let dir = tempfile::tempdir().unwrap();
        let insecure = dir.path().join("insecure-spill");
        fs::create_dir(&insecure).unwrap();
        fs::set_permissions(&insecure, fs::Permissions::from_mode(0o755)).unwrap();

        // Direct helper check.
        let err = create_private_spill_file(&insecure).unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::Io(ref io) if io.kind() == std::io::ErrorKind::PermissionDenied
        ));
        assert!(fs::read_dir(&insecure).unwrap().next().is_none());

        // End-to-end execute check leaves the insecure directory empty.
        let engine = HttpEngine::with_threshold(insecure.clone(), 16).unwrap();
        let err = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/spill"),
                headers: Vec::new(),
                body: None,
                max_redirects: 0,
            })
            .await
            .unwrap_err();
        server.await.unwrap();
        assert!(matches!(
            err,
            ProtocolError::Io(ref io) if io.kind() == std::io::ErrorKind::PermissionDenied
        ));
        assert!(fs::read_dir(&insecure).unwrap().next().is_none());
    }

    #[tokio::test]
    async fn non_http_initial_url_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        for url in ["file:///etc/passwd", "ftp://example.test/file"] {
            let err = engine
                .execute(&HttpRequestInput {
                    method: "GET".to_owned(),
                    url: url.to_owned(),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                })
                .await
                .unwrap_err();
            assert!(matches!(err, ProtocolError::UnsupportedScheme(_)));
        }
    }

    #[tokio::test]
    async fn redirect_to_non_http_scheme_rejected() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 2048];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = "HTTP/1.1 302 Found\r\nLocation: file:///etc/passwd\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        let err = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/start"),
                headers: Vec::new(),
                body: None,
                max_redirects: 5,
            })
            .await
            .unwrap_err();
        server.await.unwrap();
        assert!(matches!(
            err,
            ProtocolError::UnsupportedScheme(ref scheme) if scheme == "file"
        ));
    }

    #[test]
    fn same_origin_matrix() {
        let url = |raw: &str| Url::parse(raw).unwrap();
        assert!(same_origin(
            &url("http://a.example/x"),
            &url("http://a.example/y")
        ));
        assert!(same_origin(
            &url("http://a.example"),
            &url("http://a.example:80/")
        ));
        assert!(same_origin(
            &url("https://a.example"),
            &url("https://a.example:443/")
        ));
        assert!(!same_origin(
            &url("http://a.example"),
            &url("https://a.example")
        ));
        assert!(!same_origin(
            &url("http://a.example"),
            &url("http://b.example")
        ));
        assert!(!same_origin(
            &url("http://a.example"),
            &url("http://a.example:8080")
        ));
        assert!(!same_origin(
            &url("http://a.example:80"),
            &url("http://a.example:81")
        ));
    }

    #[test]
    fn strip_sensitive_redirect_headers_targets_only() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("authorization", "Bearer abc"),
            ("proxy-authorization", "Basic xyz"),
            ("cookie", "sid=1"),
            ("host", "override.example"),
            ("content-length", "42"),
            ("x-api-key", "secret-key"),
            ("x-custom", "keep-me"),
            ("content-type", "application/json"),
        ] {
            headers.insert(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        strip_sensitive_redirect_headers(&mut headers);
        for removed in [
            "authorization",
            "proxy-authorization",
            "cookie",
            "host",
            "content-length",
            "x-api-key",
        ] {
            assert!(
                !headers.contains_key(removed),
                "{removed} should be stripped"
            );
        }
        assert_eq!(headers.get("x-custom").unwrap(), "keep-me");
        assert_eq!(headers.get("content-type").unwrap(), "application/json");
    }

    #[tokio::test]
    async fn cross_origin_redirect_strips_host_and_body_headers() {
        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        let target_handle = tokio::spawn(async move {
            let (mut socket, _) = target_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let n = socket.read(&mut buf).await.unwrap();
            let req_text = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            socket.write_all(resp.as_bytes()).await.unwrap();
            req_text
        });

        let origin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin_addr = origin_listener.local_addr().unwrap();
        let origin_handle = tokio::spawn(async move {
            let (mut socket, _) = origin_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        let res = engine
            .execute(&HttpRequestInput {
                method: "POST".to_owned(),
                url: format!("http://{origin_addr}/start"),
                headers: vec![
                    ("Host".to_owned(), "override.example".to_owned()),
                    ("Authorization".to_owned(), "Bearer top-secret".to_owned()),
                    ("Cookie".to_owned(), "sid=secret".to_owned()),
                    ("X-Api-Key".to_owned(), "api-secret".to_owned()),
                    ("Content-Type".to_owned(), "application/json".to_owned()),
                    ("Content-Length".to_owned(), "7".to_owned()),
                    ("X-Custom".to_owned(), "keep-me".to_owned()),
                ],
                body: Some(b"{\"a\":1}".to_vec()),
                max_redirects: 5,
            })
            .await
            .unwrap();

        origin_handle.await.unwrap();
        let received_at_target = target_handle.await.unwrap();

        assert_eq!(res.status, 200);
        assert_eq!(res.timing.redirects_followed, 1);
        assert!(received_at_target.starts_with("get /final"));
        for absent in [
            "authorization:",
            "cookie:",
            "x-api-key:",
            "host: override.example",
            "content-length:",
            "content-type:",
        ] {
            assert!(
                !received_at_target.contains(absent),
                "target request must not contain {absent}: {received_at_target}"
            );
        }
        assert!(received_at_target.contains("x-custom: keep-me"));
    }

    #[tokio::test]
    async fn relative_and_same_origin_redirect_keeps_auth() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            socket.write_all(resp.as_bytes()).await.unwrap();

            let (mut socket2, _) = listener.accept().await.unwrap();
            let mut buf2 = vec![0u8; 4096];
            let n = socket2.read(&mut buf2).await.unwrap();
            let text = String::from_utf8_lossy(&buf2[..n]).to_lowercase();
            let resp2 = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            socket2.write_all(resp2.as_bytes()).await.unwrap();
            text
        });

        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        let res = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/start"),
                headers: vec![("Authorization".to_owned(), "Bearer keep-token".to_owned())],
                body: None,
                max_redirects: 5,
            })
            .await
            .unwrap();
        let received = server.await.unwrap();

        assert_eq!(res.status, 200);
        assert_eq!(res.timing.redirects_followed, 1);
        assert!(received.starts_with("get /next"));
        assert!(received.contains("authorization: bearer keep-token"));
    }

    #[tokio::test]
    async fn max_redirects_zero_and_chain_exceeded() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 2048];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            socket.write_all(resp.as_bytes()).await.unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();
        let err = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/start"),
                headers: Vec::new(),
                body: None,
                max_redirects: 0,
            })
            .await
            .unwrap_err();
        server.await.unwrap();
        assert!(matches!(err, ProtocolError::TooManyRedirects(0)));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 2048];
                let _ = socket.read(&mut buf).await.unwrap();
                let resp = "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
        });
        let err = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{addr}/loop"),
                headers: Vec::new(),
                body: None,
                max_redirects: 2,
            })
            .await
            .unwrap_err();
        server.await.unwrap();
        assert!(matches!(err, ProtocolError::TooManyRedirects(2)));
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn per_request_options_wire_trace_timing_math_and_raw_byte_slice() {
        // 1) Waterfall timing invariant: total_ms >= dns + tcp + ttfb + download.
        let raw_timing = TimingBreakdown {
            ttfb_ms: 0.6,
            download_ms: 0.4,
            total_ms: 1.0,
            redirects_followed: 0,
        };
        let probe = NetworkTimingProbe {
            dns_lookup_ms: 4.1,
            tcp_connect_ms: 0.5,
            resolved_addr: Some("127.0.0.1:80".to_owned()),
        };
        let detailed_timing = raw_timing.with_connection_timing(Some(&probe));
        assert!(
            detailed_timing.total_ms >= 4.1 + 0.5 + 0.6 + 0.4 - f64::EPSILON,
            "total_ms ({}) must be >= component sum",
            detailed_timing.total_ms
        );

        // 2) Exact binary byte slice without UTF-8 lossy corruption (inline + spilled).
        let png_bytes: Vec<u8> = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0xFF, 0xFE];
        let inline = inline_result(&png_bytes);
        assert_eq!(
            inline.read_byte_range(0, 4).unwrap(),
            vec![0x89, 0x50, 0x4E, 0x47]
        );
        assert_eq!(inline.read_byte_range(8, 10).unwrap(), vec![0xFF, 0xFE]);
        assert_eq!(inline.read_byte_range(100, 10).unwrap(), Vec::<u8>::new());

        let spill_dir = tempfile::tempdir().unwrap();
        let spill_file = spill_dir.path().join("png.bin");
        fs::write(&spill_file, &png_bytes).unwrap();
        let spilled = HttpExecutionResult {
            status: 200,
            final_url: "http://example.test/img.png".to_owned(),
            headers: Vec::new(),
            sent_headers: Vec::new(),
            redirect_hops: Vec::new(),
            total_bytes: u64::try_from(png_bytes.len()).unwrap(),
            total_lines: 1,
            sha256_hex: String::new(),
            timing: raw_timing,
            payload: PayloadStorage::SpilledFile {
                path: spill_file,
                line_offsets: vec![0],
            },
        };
        assert_eq!(
            spilled.read_byte_range(0, 4).unwrap(),
            vec![0x89, 0x50, 0x4E, 0x47]
        );

        // 3) follow_redirects=false returns 302 directly; cross-origin hop records stripped_headers & redacted sent_headers.
        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        let target_srv = tokio::spawn(async move {
            let (mut socket, _) = target_listener.accept().await.unwrap();
            let mut buf = vec![0u8; 2048];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            socket.write_all(resp.as_bytes()).await.unwrap();
        });

        let redir_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redir_addr = redir_listener.local_addr().unwrap();
        let redir_srv = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = redir_listener.accept().await.unwrap();
                let mut buf = vec![0u8; 2048];
                let _ = socket.read(&mut buf).await.unwrap();
                let resp = format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://{target_addr}/done\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let engine = HttpEngine::new(spill_dir.path().to_path_buf()).unwrap();
        let input = HttpRequestInput {
            method: "GET".to_owned(),
            url: format!("http://{redir_addr}/go"),
            headers: vec![
                (
                    "Authorization".to_owned(),
                    "Bearer top_secret_tok".to_owned(),
                ),
                ("Cookie".to_owned(), "sid=abc".to_owned()),
                ("X-Api-Key".to_owned(), "k_live_999".to_owned()),
                ("X-Trace".to_owned(), "keep-me".to_owned()),
            ],
            body: None,
            max_redirects: 5,
        };

        // 3a) follow_redirects = false
        let no_follow = engine
            .execute_with_options(
                &input,
                &HttpExecutionOptions {
                    follow_redirects: Some(false),
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(no_follow.status, 302);
        assert_eq!(no_follow.redirect_hops, Vec::<RedirectHop>::new());
        let auth_trace = no_follow
            .sent_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            .map(|(_, v)| v.as_str());
        assert_eq!(auth_trace, Some("Bearer ••••"));
        assert!(
            no_follow
                .sent_headers
                .iter()
                .all(|(_, v)| !v.contains("top_secret_tok") && !v.contains("k_live_999"))
        );

        // 3b) follow_redirects = true across origins -> records stripped headers
        let followed = engine
            .execute_with_options(&input, &HttpExecutionOptions::default())
            .await
            .unwrap();
        assert_eq!(followed.status, 200);
        assert_eq!(followed.redirect_hops.len(), 1);
        assert_eq!(followed.redirect_hops[0].status, 302);
        assert!(
            followed.redirect_hops[0]
                .stripped_headers
                .contains(&"authorization".to_owned())
        );
        assert!(
            followed.redirect_hops[0]
                .stripped_headers
                .contains(&"cookie".to_owned())
        );
        assert!(
            followed.redirect_hops[0]
                .stripped_headers
                .contains(&"x-api-key".to_owned())
        );

        redir_srv.await.unwrap();
        target_srv.await.unwrap();

        // 4) Per-request timeout_ms fires cleanly.
        let slow_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_addr = slow_listener.local_addr().unwrap();
        let _slow_srv = tokio::spawn(async move {
            let (_socket, _) = slow_listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
        });
        let timeout_err = engine
            .execute_with_options(
                &HttpRequestInput {
                    method: "GET".to_owned(),
                    url: format!("http://{slow_addr}/slow"),
                    headers: Vec::new(),
                    body: None,
                    max_redirects: 0,
                },
                &HttpExecutionOptions {
                    timeout_ms: Some(80),
                    ..HttpExecutionOptions::default()
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(timeout_err, ProtocolError::Timeout(_)));
    }
}
