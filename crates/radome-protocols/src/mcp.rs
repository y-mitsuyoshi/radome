//! Model Context Protocol (MCP) Streamable HTTP and trust-gated `stdio` JSON-RPC 2.0
//! clients (Milestone 3).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use eventsource_stream::Eventsource as _;
use futures_util::StreamExt as _;
use reqwest::{Client, redirect};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use url::Url;

use crate::{
    CONNECT_TIMEOUT, ProtocolError, build_header_map, ensure_http_scheme,
    ensure_rustls_crypto_provider,
};

/// Default JSON-RPC request timeout for MCP calls.
const DEFAULT_MCP_TIMEOUT: Duration = Duration::from_secs(15);

/// Upper bound on a single MCP Streamable HTTP JSON body (16 MiB).
const MAX_MCP_HTTP_JSON_BYTES: usize = 16 * 1024 * 1024;

/// MCP protocol version advertised during `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

/// MCP transport kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
pub enum McpTransport {
    StreamableHttp { url: String },
    Stdio { command: String, args: Vec<String> },
}

/// Complete launch specification for an MCP `stdio` server, binding every
/// security-relevant execution parameter (`command`, `args`, `cwd`, and `env`).
///
/// `Debug` intentionally redacts `env` values (printing keys only) to prevent
/// accidental secret leakage.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpStdioConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

impl std::fmt::Debug for McpStdioConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let env_keys: Vec<&str> = self.env.keys().map(String::as_str).collect();
        f.debug_struct("McpStdioConfig")
            .field("command", &self.command)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("env_keys", &env_keys)
            .finish()
    }
}

impl McpStdioConfig {
    /// Creates a new [`McpStdioConfig`] with no `cwd` or `env` overrides.
    pub fn new(command: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            command: command.into(),
            args,
            cwd: None,
            env: BTreeMap::new(),
        }
    }

    /// Computes the deterministic SHA-256 trust hash for this configuration.
    pub fn trust_hash(&self) -> String {
        compute_mcp_stdio_config_trust_hash(self)
    }
}

/// Computes a deterministic, domain-separated SHA-256 trust hash for an MCP `stdio`
/// command invocation binding `command`, `args`, `cwd`, and sorted `env` overrides
/// (preventing `PATH` / `LD_PRELOAD` / `NODE_OPTIONS` hijacking).
///
/// Per Radome security guardrails, `stdio` servers MUST NOT auto-start without
/// explicit user approval keyed to this exact hash.
pub fn compute_mcp_stdio_trust_hash(
    command: &str,
    args: &[String],
    cwd: Option<&Path>,
    env: &BTreeMap<String, String>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"radome-mcp-stdio-v2\0");

    update_len_prefixed(&mut hasher, command.as_bytes());

    let arg_count = u64::try_from(args.len()).unwrap_or(u64::MAX);
    hasher.update(arg_count.to_be_bytes());
    for arg in args {
        update_len_prefixed(&mut hasher, arg.as_bytes());
    }

    match cwd {
        Some(dir) => {
            hasher.update([1u8]);
            update_len_prefixed(&mut hasher, dir.to_string_lossy().as_bytes());
        }
        None => {
            hasher.update([0u8]);
        }
    }

    let env_count = u64::try_from(env.len()).unwrap_or(u64::MAX);
    hasher.update(env_count.to_be_bytes());
    for (k, v) in env {
        update_len_prefixed(&mut hasher, k.as_bytes());
        update_len_prefixed(&mut hasher, v.as_bytes());
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Computes the hardened SHA-256 trust hash for an [`McpStdioConfig`].
pub fn compute_mcp_stdio_config_trust_hash(config: &McpStdioConfig) -> String {
    compute_mcp_stdio_trust_hash(
        &config.command,
        &config.args,
        config.cwd.as_deref(),
        &config.env,
    )
}

fn update_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    hasher.update(len.to_be_bytes());
    hasher.update(bytes);
}

/// Registry of user-approved MCP `stdio` command hashes.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct McpTrustStore {
    approved_hashes: BTreeSet<String>,
}

impl McpTrustStore {
    /// Approves an MCP `stdio` command with default (`None`) `cwd` and empty `env`.
    pub fn approve(&mut self, command: &str, args: &[String]) -> String {
        self.approve_with_context(command, args, None, &BTreeMap::new())
    }

    /// Checks whether a command with default (`None`) `cwd` and empty `env` is approved.
    pub fn is_approved(&self, command: &str, args: &[String]) -> bool {
        self.is_approved_with_context(command, args, None, &BTreeMap::new())
    }

    /// Approves an MCP `stdio` invocation binding `command`, `args`, `cwd`, and `env`.
    pub fn approve_with_context(
        &mut self,
        command: &str,
        args: &[String],
        cwd: Option<&Path>,
        env: &BTreeMap<String, String>,
    ) -> String {
        let hash = compute_mcp_stdio_trust_hash(command, args, cwd, env);
        self.approved_hashes.insert(hash.clone());
        hash
    }

    /// Checks whether an invocation with exact `(command, args, cwd, env)` is approved.
    pub fn is_approved_with_context(
        &self,
        command: &str,
        args: &[String],
        cwd: Option<&Path>,
        env: &BTreeMap<String, String>,
    ) -> bool {
        let hash = compute_mcp_stdio_trust_hash(command, args, cwd, env);
        self.approved_hashes.contains(&hash)
    }

    /// Approves a full [`McpStdioConfig`].
    pub fn approve_stdio(&mut self, config: &McpStdioConfig) -> String {
        let hash = compute_mcp_stdio_config_trust_hash(config);
        self.approved_hashes.insert(hash.clone());
        hash
    }

    /// Checks whether a full [`McpStdioConfig`] is approved.
    pub fn is_stdio_approved(&self, config: &McpStdioConfig) -> bool {
        let hash = compute_mcp_stdio_config_trust_hash(config);
        self.approved_hashes.contains(&hash)
    }

    /// Approves an already-computed SHA-256 trust hash.
    pub fn approve_hash(&mut self, hash: String) {
        self.approved_hashes.insert(hash);
    }

    /// Returns whether an already-computed hash is present in the store.
    pub fn is_hash_approved(&self, hash: &str) -> bool {
        self.approved_hashes.contains(hash)
    }
}

/// Builds a JSON-RPC 2.0 request envelope for MCP (`initialize`, `tools/list`, `tools/call`, etc.).
pub fn build_mcp_jsonrpc_request(
    id: u64,
    method: &str,
    params: &serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    })
}

/// Builds a JSON-RPC 2.0 notification envelope (no `id` field).
pub fn build_mcp_jsonrpc_notification(
    method: &str,
    params: &serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params
    })
}

/// Metadata returned by an MCP `initialize` handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpInitializeResult {
    pub protocol_version: String,
    #[serde(default)]
    pub server_name: Option<String>,
    #[serde(default)]
    pub server_version: Option<String>,
    #[serde(default)]
    pub capabilities: serde_json::Value,
}

/// Tool definition returned by `tools/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "inputSchema")]
    pub input_schema: serde_json::Value,
}

/// Resource entry returned by `resources/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpResourceInfo {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, rename = "mimeType")]
    pub mime_type: Option<String>,
}

/// Prompt entry returned by `prompts/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpPromptInfo {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub arguments: Vec<serde_json::Value>,
}

/// MCP Streamable HTTP JSON-RPC 2.0 client.
#[derive(Debug, Clone)]
pub struct McpHttpClient {
    endpoint: Url,
    headers: Vec<(String, String)>,
    client: Client,
    session_id: Option<String>,
    next_id: u64,
    timeout: Duration,
}

impl McpHttpClient {
    /// Creates a new MCP Streamable HTTP client targeting `endpoint` (`http://` or `https://`).
    pub fn new(endpoint: &str, headers: Vec<(String, String)>) -> Result<Self, ProtocolError> {
        let parsed = Url::parse(endpoint)?;
        ensure_http_scheme(&parsed)?;
        if parsed.scheme() == "https" {
            ensure_rustls_crypto_provider();
        }
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .build()?;
        Ok(Self {
            endpoint: parsed,
            headers,
            client,
            session_id: None,
            next_id: 1,
            timeout: DEFAULT_MCP_TIMEOUT,
        })
    }

    /// Overrides the per-request timeout.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Returns the server-issued `Mcp-Session-Id` if one was negotiated.
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// Performs the MCP `initialize` handshake and sends `notifications/initialized`.
    pub async fn initialize(
        &mut self,
        client_name: &str,
        client_version: &str,
    ) -> Result<McpInitializeResult, ProtocolError> {
        let params = serde_json::json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": client_name,
                "version": client_version,
            }
        });
        let result = self.request("initialize", params).await?;
        let _ = self
            .notify("notifications/initialized", serde_json::json!({}))
            .await;
        Ok(parse_initialize_result(&result))
    }

    /// Calls `tools/list` and returns discovered tools.
    pub async fn list_tools(&mut self) -> Result<Vec<McpToolInfo>, ProtocolError> {
        let result = self.request("tools/list", serde_json::json!({})).await?;
        parse_list_field(&result, "tools")
    }

    /// Calls `tools/call` with the specified tool `name` and JSON `arguments`.
    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, ProtocolError> {
        self.request(
            "tools/call",
            serde_json::json!({
                "name": name,
                "arguments": arguments,
            }),
        )
        .await
    }

    /// Calls `resources/list` and returns discovered resources.
    pub async fn list_resources(&mut self) -> Result<Vec<McpResourceInfo>, ProtocolError> {
        let result = self
            .request("resources/list", serde_json::json!({}))
            .await?;
        parse_list_field(&result, "resources")
    }

    /// Calls `prompts/list` and returns discovered prompts.
    pub async fn list_prompts(&mut self) -> Result<Vec<McpPromptInfo>, ProtocolError> {
        let result = self.request("prompts/list", serde_json::json!({})).await?;
        parse_list_field(&result, "prompts")
    }

    /// Sends a JSON-RPC 2.0 request and extracts the `result` payload (supporting both
    /// `application/json` and `text/event-stream` Streamable HTTP responses).
    pub async fn request(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ProtocolError> {
        let deadline = Instant::now() + self.timeout;
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let payload = build_mcp_jsonrpc_request(id, method, &params);
        let req_headers = self.build_request_headers()?;

        let send_remaining = remaining_until(deadline, method)?;
        let resp = tokio::time::timeout(
            send_remaining,
            self.client
                .post(self.endpoint.clone())
                .headers(req_headers)
                .json(&payload)
                .send(),
        )
        .await
        .map_err(|_| ProtocolError::Timeout(format!("MCP HTTP `{method}` timed out")))??;

        if let Some(session) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            self.session_id = Some(session.to_owned());
        }

        let status = resp.status();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if !status.is_success() {
            let body_bytes = read_bounded_response_bytes(resp, deadline, method).await?;
            let body = String::from_utf8_lossy(&body_bytes);
            return Err(ProtocolError::McpTransport(format!(
                "MCP HTTP endpoint returned status {}: {body}",
                status.as_u16()
            )));
        }

        let envelope = if content_type.contains("text/event-stream") {
            read_jsonrpc_from_sse_stream(resp, id, deadline, method).await?
        } else {
            let body_bytes = read_bounded_response_bytes(resp, deadline, method).await?;
            serde_json::from_slice::<serde_json::Value>(&body_bytes).map_err(|err| {
                ProtocolError::McpTransport(format!("invalid MCP JSON-RPC response: {err}"))
            })?
        };

        extract_jsonrpc_result(&envelope)
    }

    /// Sends a JSON-RPC 2.0 notification over Streamable HTTP.
    pub async fn notify(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<(), ProtocolError> {
        let payload = build_mcp_jsonrpc_notification(method, &params);
        let req_headers = self.build_request_headers()?;
        let _ = tokio::time::timeout(
            self.timeout,
            self.client
                .post(self.endpoint.clone())
                .headers(req_headers)
                .json(&payload)
                .send(),
        )
        .await
        .map_err(|_| ProtocolError::Timeout(format!("MCP HTTP `{method}` timed out")))??;
        Ok(())
    }

    fn build_request_headers(&self) -> Result<reqwest::header::HeaderMap, ProtocolError> {
        let mut map = build_header_map(&self.headers)?;
        if !map.contains_key(reqwest::header::ACCEPT) {
            map.insert(
                reqwest::header::ACCEPT,
                reqwest::header::HeaderValue::from_static("application/json, text/event-stream"),
            );
        }
        if !map.contains_key(reqwest::header::CONTENT_TYPE) {
            map.insert(
                reqwest::header::CONTENT_TYPE,
                reqwest::header::HeaderValue::from_static("application/json"),
            );
        }
        if let Some(session_id) = &self.session_id {
            let val = reqwest::header::HeaderValue::from_str(session_id)
                .map_err(|_| ProtocolError::InvalidHeaderValue("mcp-session-id".to_owned()))?;
            map.insert(
                reqwest::header::HeaderName::from_static("mcp-session-id"),
                val,
            );
        }
        Ok(map)
    }
}

/// Trust-gated MCP `stdio` JSON-RPC 2.0 client managing a child server process.
///
/// Dropping this handle terminates the child process automatically.
pub struct McpStdioClient {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    trust_hash: String,
    command: String,
    next_id: u64,
    timeout: Duration,
}

impl std::fmt::Debug for McpStdioClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpStdioClient")
            .field("command", &self.command)
            .field("trust_hash", &self.trust_hash)
            .field("pid", &self.child.id())
            .finish_non_exhaustive()
    }
}

impl Drop for McpStdioClient {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.start_kill();
    }
}

/// Spawns an MCP `stdio` server ONLY if its exact `(command, args, cwd, env)` SHA-256
/// trust hash is explicitly approved in `trust_store`.
///
/// Returns [`ProtocolError::McpUntrustedCommand`] without spawning any process if unapproved.
pub async fn spawn_mcp_stdio(
    config: &McpStdioConfig,
    trust_store: &McpTrustStore,
) -> Result<McpStdioClient, ProtocolError> {
    let trust_hash = compute_mcp_stdio_config_trust_hash(config);
    if !trust_store.is_stdio_approved(config) {
        return Err(ProtocolError::McpUntrustedCommand {
            command: config.command.clone(),
            trust_hash,
        });
    }

    if config.command.trim().is_empty() {
        return Err(ProtocolError::McpTransport(
            "MCP stdio command cannot be empty".to_owned(),
        ));
    }

    let mut cmd = Command::new(&config.command);
    cmd.args(&config.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    if let Some(cwd) = &config.cwd {
        cmd.current_dir(cwd);
    }
    if !config.env.is_empty() {
        cmd.envs(&config.env);
    }

    let mut child = cmd.spawn().map_err(|err| {
        ProtocolError::McpTransport(format!(
            "failed to spawn approved MCP stdio command `{}`: {err}",
            config.command
        ))
    })?;

    let stdin = child.stdin.take().ok_or_else(|| {
        ProtocolError::McpTransport("failed to capture MCP stdio child stdin".to_owned())
    })?;
    let stdout = child.stdout.take().ok_or_else(|| {
        ProtocolError::McpTransport("failed to capture MCP stdio child stdout".to_owned())
    })?;

    Ok(McpStdioClient {
        child,
        stdin: Some(stdin),
        stdout: BufReader::new(stdout),
        trust_hash,
        command: config.command.clone(),
        next_id: 1,
        timeout: DEFAULT_MCP_TIMEOUT,
    })
}

impl McpStdioClient {
    /// Overrides the per-request timeout.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Returns the approved SHA-256 trust hash of the spawned command.
    pub fn trust_hash(&self) -> &str {
        &self.trust_hash
    }

    /// Performs the MCP `initialize` handshake and sends `notifications/initialized`.
    pub async fn initialize(
        &mut self,
        client_name: &str,
        client_version: &str,
    ) -> Result<McpInitializeResult, ProtocolError> {
        let params = serde_json::json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": client_name,
                "version": client_version,
            }
        });
        let result = self.request("initialize", params).await?;
        let _ = self
            .notify("notifications/initialized", serde_json::json!({}))
            .await;
        Ok(parse_initialize_result(&result))
    }

    /// Calls `tools/list` and returns discovered tools.
    pub async fn list_tools(&mut self) -> Result<Vec<McpToolInfo>, ProtocolError> {
        let result = self.request("tools/list", serde_json::json!({})).await?;
        parse_list_field(&result, "tools")
    }

    /// Calls `tools/call` with the specified tool `name` and JSON `arguments`.
    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, ProtocolError> {
        self.request(
            "tools/call",
            serde_json::json!({
                "name": name,
                "arguments": arguments,
            }),
        )
        .await
    }

    /// Calls `resources/list` and returns discovered resources.
    pub async fn list_resources(&mut self) -> Result<Vec<McpResourceInfo>, ProtocolError> {
        let result = self
            .request("resources/list", serde_json::json!({}))
            .await?;
        parse_list_field(&result, "resources")
    }

    /// Calls `prompts/list` and returns discovered prompts.
    pub async fn list_prompts(&mut self) -> Result<Vec<McpPromptInfo>, ProtocolError> {
        let result = self.request("prompts/list", serde_json::json!({})).await?;
        parse_list_field(&result, "prompts")
    }

    /// Sends a newline-delimited JSON-RPC 2.0 request over `stdio` and reads responses
    /// until the matching `id` arrives (or timeout expires).
    pub async fn request(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ProtocolError> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let payload = build_mcp_jsonrpc_request(id, method, &params);
        self.write_json_line(&payload).await?;

        let read_fut = async {
            let mut line = String::new();
            loop {
                line.clear();
                let n = self.stdout.read_line(&mut line).await?;
                if n == 0 {
                    return Err(ProtocolError::McpTransport(
                        "MCP stdio server closed stdout before sending a response".to_owned(),
                    ));
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                    continue;
                };
                if value.get("id").and_then(serde_json::Value::as_u64) == Some(id) {
                    return extract_jsonrpc_result(&value);
                }
            }
        };

        tokio::time::timeout(self.timeout, read_fut)
            .await
            .map_err(|_| ProtocolError::Timeout(format!("MCP stdio `{method}` timed out")))?
    }

    /// Sends a newline-delimited JSON-RPC 2.0 notification over `stdio`.
    pub async fn notify(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<(), ProtocolError> {
        let payload = build_mcp_jsonrpc_notification(method, &params);
        self.write_json_line(&payload).await
    }

    /// Gracefully closes stdin and waits briefly for the child process to exit,
    /// forcefully killing it if it does not terminate in time.
    pub async fn shutdown(mut self) -> Result<(), ProtocolError> {
        self.stdin.take();
        if tokio::time::timeout(Duration::from_secs(2), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
        Ok(())
    }

    async fn write_json_line(&mut self, value: &serde_json::Value) -> Result<(), ProtocolError> {
        let stdin = self.stdin.as_mut().ok_or_else(|| {
            ProtocolError::McpTransport("MCP stdio stdin is already closed".to_owned())
        })?;
        let mut encoded = serde_json::to_string(value)
            .map_err(|err| ProtocolError::McpTransport(format!("JSON-RPC encode error: {err}")))?;
        encoded.push('\n');
        stdin.write_all(encoded.as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    }
}

fn remaining_until(deadline: Instant, method: &str) -> Result<Duration, ProtocolError> {
    deadline
        .checked_duration_since(Instant::now())
        .ok_or_else(|| ProtocolError::Timeout(format!("MCP HTTP `{method}` timed out")))
}

async fn read_bounded_response_bytes(
    resp: reqwest::Response,
    deadline: Instant,
    method: &str,
) -> Result<Vec<u8>, ProtocolError> {
    let mut stream = resp.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk_res) =
        tokio::time::timeout(remaining_until(deadline, method)?, stream.next())
            .await
            .map_err(|_| {
                ProtocolError::Timeout(format!("MCP HTTP `{method}` body read timed out"))
            })?
    {
        let chunk = chunk_res?;
        if out.len().saturating_add(chunk.len()) > MAX_MCP_HTTP_JSON_BYTES {
            return Err(ProtocolError::McpTransport(format!(
                "MCP HTTP `{method}` response exceeded {MAX_MCP_HTTP_JSON_BYTES} byte limit"
            )));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

async fn read_jsonrpc_from_sse_stream(
    resp: reqwest::Response,
    expected_id: u64,
    deadline: Instant,
    method: &str,
) -> Result<serde_json::Value, ProtocolError> {
    let mut stream = resp.bytes_stream().eventsource();
    let mut fallback = None;
    while let Some(event_res) =
        tokio::time::timeout(remaining_until(deadline, method)?, stream.next())
            .await
            .map_err(|_| ProtocolError::Timeout(format!("MCP HTTP SSE `{method}` timed out")))?
    {
        let ev = event_res.map_err(|err| {
            ProtocolError::McpTransport(format!("MCP HTTP SSE parse error: {err}"))
        })?;
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(ev.data.trim()) {
            if val.get("id").and_then(serde_json::Value::as_u64) == Some(expected_id) {
                return Ok(val);
            }
            if val.get("result").is_some() || val.get("error").is_some() {
                fallback = Some(val);
            }
        }
    }
    fallback.ok_or_else(|| {
        ProtocolError::McpTransport("SSE response contained no JSON-RPC result frame".to_owned())
    })
}

fn extract_jsonrpc_result(
    envelope: &serde_json::Value,
) -> Result<serde_json::Value, ProtocolError> {
    if let Some(err_obj) = envelope.get("error") {
        let code = err_obj
            .get("code")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(-32603);
        let message = err_obj
            .get("message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown MCP JSON-RPC error")
            .to_owned();
        return Err(ProtocolError::McpRpc { code, message });
    }
    envelope.get("result").cloned().ok_or_else(|| {
        ProtocolError::McpTransport("JSON-RPC response missing `result` field".to_owned())
    })
}

fn parse_initialize_result(value: &serde_json::Value) -> McpInitializeResult {
    let protocol_version = value
        .get("protocolVersion")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(MCP_PROTOCOL_VERSION)
        .to_owned();
    let server_info = value.get("serverInfo");
    let server_name = server_info
        .and_then(|s| s.get("name"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let server_version = server_info
        .and_then(|s| s.get("version"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let capabilities = value
        .get("capabilities")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    McpInitializeResult {
        protocol_version,
        server_name,
        server_version,
        capabilities,
    }
}

fn parse_list_field<T: for<'de> Deserialize<'de>>(
    value: &serde_json::Value,
    field: &str,
) -> Result<Vec<T>, ProtocolError> {
    let Some(arr) = value.get(field) else {
        return Ok(Vec::new());
    };
    serde_json::from_value::<Vec<T>>(arr.clone())
        .map_err(|err| ProtocolError::McpTransport(format!("invalid MCP `{field}` payload: {err}")))
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt as _;
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn trust_hash_binds_command_args_cwd_and_sorted_env() {
        let mut store = McpTrustStore::default();
        let mut base = McpStdioConfig {
            command: "npx".to_owned(),
            args: vec!["-y".to_owned(), "mcp-server-sqlite".to_owned()],
            cwd: Some(PathBuf::from("/workspace/safe")),
            env: BTreeMap::from([("SAFE_FLAG".to_owned(), "1".to_owned())]),
        };

        assert!(!store.is_stdio_approved(&base));
        let approved_hash = store.approve_stdio(&base);
        assert!(store.is_stdio_approved(&base));
        assert!(store.is_hash_approved(&approved_hash));

        // Tampering with args invalidates trust.
        let mut tampered_args = base.clone();
        tampered_args.args[1] = "evil-mcp".to_owned();
        assert!(!store.is_stdio_approved(&tampered_args));

        // Tampering with cwd invalidates trust.
        let mut tampered_cwd = base.clone();
        tampered_cwd.cwd = Some(PathBuf::from("/tmp/attacker"));
        assert!(!store.is_stdio_approved(&tampered_cwd));

        // Injecting LD_PRELOAD, PATH, or NODE_OPTIONS invalidates trust.
        for (k, v) in [
            ("LD_PRELOAD", "/tmp/evil.so"),
            ("PATH", "/tmp/evil-bin:/usr/bin"),
            ("NODE_OPTIONS", "--require=/tmp/pwn.js"),
        ] {
            let mut tampered_env = base.clone();
            tampered_env.env.insert(k.to_owned(), v.to_owned());
            assert!(
                !store.is_stdio_approved(&tampered_env),
                "env override {k} must invalidate trust hash"
            );
        }

        // Key insertion order in BTreeMap is deterministic.
        base.env.insert("ALPHA".to_owned(), "a".to_owned());
        let h1 = compute_mcp_stdio_config_trust_hash(&base);
        let reordered = McpStdioConfig {
            command: base.command.clone(),
            args: base.args.clone(),
            cwd: base.cwd.clone(),
            env: BTreeMap::from([
                ("ALPHA".to_owned(), "a".to_owned()),
                ("SAFE_FLAG".to_owned(), "1".to_owned()),
            ]),
        };
        assert_eq!(h1, compute_mcp_stdio_config_trust_hash(&reordered));

        // Debug must redact env values while preserving key names.
        let mut with_secret = base;
        with_secret
            .env
            .insert("API_TOKEN".to_owned(), "super-secret-mcp-token".to_owned());
        let dbg = format!("{with_secret:?}");
        assert!(!dbg.contains("super-secret-mcp-token"));
        assert!(dbg.contains("API_TOKEN"));
    }

    #[tokio::test]
    async fn spawn_mcp_stdio_rejects_untrusted_command_without_spawning() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("must_not_exist.txt");

        let config = McpStdioConfig {
            command: "/bin/sh".to_owned(),
            args: vec!["-c".to_owned(), format!("touch '{}'", marker.display())],
            cwd: Some(dir.path().to_path_buf()),
            env: BTreeMap::new(),
        };

        let store = McpTrustStore::default();
        let err = spawn_mcp_stdio(&config, &store).await.unwrap_err();
        assert!(matches!(
            err,
            ProtocolError::McpUntrustedCommand { ref command, ref trust_hash }
            if command == "/bin/sh" && trust_hash == &config.trust_hash()
        ));
        assert!(
            !marker.exists(),
            "untrusted MCP stdio command must NEVER be spawned"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_mcp_stdio_runs_approved_command_and_handles_jsonrpc() {
        // Minimal POSIX shell JSON-RPC echo responder for initialize + tools/list + tools/call.
        let script = r#"
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-03-26","serverInfo":{"name":"local-sh-mcp","version":"0.1.0"},"capabilities":{"tools":{}}}}\n'
      ;;
    *'"method":"tools/list"'*)
      printf '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"Echoes text","inputSchema":{"type":"object"}}]}}\n'
      ;;
    *'"method":"tools/call"'*)
      printf '{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"pong-from-stdio"}]}}\n'
      ;;
  esac
done
"#;
        let config = McpStdioConfig {
            command: "/bin/sh".to_owned(),
            args: vec!["-c".to_owned(), script.to_owned()],
            cwd: None,
            env: BTreeMap::from([("RADOME_TEST".to_owned(), "ok".to_owned())]),
        };

        let mut store = McpTrustStore::default();
        let expected_hash = store.approve_stdio(&config);

        let mut client = spawn_mcp_stdio(&config, &store).await.unwrap();
        assert_eq!(client.trust_hash(), expected_hash);

        let init = client.initialize("radome", "0.1.0").await.unwrap();
        assert_eq!(init.server_name.as_deref(), Some("local-sh-mcp"));

        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "echo");

        let call = client
            .call_tool("echo", serde_json::json!({ "msg": "hi" }))
            .await
            .unwrap();
        assert_eq!(call["content"][0]["text"], "pong-from-stdio");

        client.shutdown().await.unwrap();
    }

    fn build_mock_mcp_http_response(method: &str, id: Option<u64>) -> String {
        match method {
            "initialize" => {
                let b = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(1),
                    "result": {
                        "protocolVersion": "2025-03-26",
                        "serverInfo": { "name": "http-mcp", "version": "1.0.0" },
                        "capabilities": { "tools": {}, "resources": {}, "prompts": {} }
                    }
                })
                .to_string();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: sess-abc\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    b.len(),
                    b
                )
            }
            "notifications/initialized" => {
                "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
            }
            "tools/list" => {
                let sse = format!(
                    "event: message\ndata: {}\n\n",
                    serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": id.unwrap_or(2),
                        "result": {
                            "tools": [{ "name": "search", "description": "Search docs", "inputSchema": { "type": "object" } }]
                        }
                    })
                );
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                )
            }
            "tools/call" => {
                let b = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(3),
                    "result": { "content": [{ "type": "text", "text": "found 3 items" }] }
                })
                .to_string();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    b.len(),
                    b
                )
            }
            "resources/list" => {
                let b = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(4),
                    "result": { "resources": [{ "uri": "file:///readme.md", "name": "README" }] }
                })
                .to_string();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    b.len(),
                    b
                )
            }
            "prompts/list" => {
                let b = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(5),
                    "result": { "prompts": [{ "name": "summarize", "description": "Summarize text" }] }
                })
                .to_string();
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    b.len(),
                    b
                )
            }
            _ => "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_owned(),
        }
    }

    #[tokio::test]
    async fn mcp_streamable_http_client_handles_json_sse_and_session_header() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let mut saw_session_on_followup = false;
            for _ in 0..6 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                if req.to_lowercase().contains("mcp-session-id: sess-abc") {
                    saw_session_on_followup = true;
                }

                let body_part = req.split("\r\n\r\n").nth(1).unwrap_or("");
                let json: serde_json::Value =
                    serde_json::from_str(body_part).unwrap_or(serde_json::Value::Null);
                let resp = build_mock_mcp_http_response(
                    json["method"].as_str().unwrap_or(""),
                    json["id"].as_u64(),
                );
                socket.write_all(resp.as_bytes()).await.unwrap();
            }
            saw_session_on_followup
        });

        let mut client = McpHttpClient::new(&format!("http://{addr}/mcp"), Vec::new()).unwrap();
        let init = client.initialize("radome", "0.1.0").await.unwrap();
        assert_eq!(init.server_name.as_deref(), Some("http-mcp"));
        assert_eq!(client.session_id(), Some("sess-abc"));

        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "search");

        let call = client
            .call_tool("search", serde_json::json!({ "q": "rust" }))
            .await
            .unwrap();
        assert_eq!(call["content"][0]["text"], "found 3 items");

        let resources = client.list_resources().await.unwrap();
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].uri, "file:///readme.md");

        let prompts = client.list_prompts().await.unwrap();
        assert_eq!(prompts.len(), 1);
        assert_eq!(prompts[0].name, "summarize");

        let saw_session = server.await.unwrap();
        assert!(
            saw_session,
            "Mcp-Session-Id must be echoed on follow-up requests"
        );
    }

    #[tokio::test]
    async fn mcp_streamable_http_sse_returns_immediately_without_waiting_for_eof() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = socket.read(&mut buf).await.unwrap();
            let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\n";
            socket.write_all(headers.as_bytes()).await.unwrap();
            let event = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"tools\":[{\"name\":\"ping\",\"inputSchema\":{}}]}}\n\n";
            socket.write_all(event.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            // Intentionally keep the SSE stream open until the client finishes!
            let _ = release_rx.await;
        });

        let mut client = McpHttpClient::new(&format!("http://{addr}/mcp"), Vec::new())
            .unwrap()
            .with_timeout(Duration::from_secs(2));
        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "ping");

        let _ = release_tx.send(());
        server.await.unwrap();
    }
}
