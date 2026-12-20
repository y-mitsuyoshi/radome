//! `OpenAPI` 3.0/3.1 linter and embedded `axum` local mock server with
//! latency injection, forced status codes, path-parameter routing,
//! `OpenAPI` example/schema route generation, and bounded request inspection.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::header::{HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::{RwLock, oneshot};

/// Maximum number of inbound requests retained in memory by a running mock server.
pub const MAX_CAPTURED_REQUESTS: usize = 500;

/// Maximum number of bytes retained per captured request body (64 KiB).
pub const MAX_CAPTURED_BODY_BYTES: usize = 64 * 1024;

const MAX_SCHEMA_DEPTH: usize = 16;

/// Errors produced by `radome-mock`.
#[derive(Debug, Error)]
pub enum MockError {
    #[error("invalid mock route configuration: {0}")]
    InvalidRoute(String),
    #[error("invalid OpenAPI document: {0}")]
    InvalidOpenApi(#[from] serde_yaml_ng::Error),
    #[error("failed to bind mock server: {0}")]
    Bind(#[from] std::io::Error),
}

/// Severity of an `OpenAPI` lint finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LintSeverity {
    Error,
    Warning,
}

/// A single finding returned by `lint_openapi`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintFinding {
    pub severity: LintSeverity,
    pub rule: String,
    pub path: String,
    pub message: String,
}

/// Lints an `OpenAPI` 3.0/3.1 YAML or JSON specification.
pub fn lint_openapi(spec_text: &str) -> Result<Vec<LintFinding>, MockError> {
    let doc: serde_json::Value = serde_yaml_ng::from_str(spec_text)?;
    let mut findings = Vec::new();

    match doc.get("openapi").and_then(serde_json::Value::as_str) {
        Some(ver) if ver.starts_with("3.0") || ver.starts_with("3.1") => {}
        _ => findings.push(LintFinding {
            severity: LintSeverity::Error,
            rule: "openapi-version".to_owned(),
            path: "$.openapi".to_owned(),
            message: "expected OpenAPI 3.0.x or 3.1.x version field".to_owned(),
        }),
    }

    if doc
        .get("info")
        .and_then(|i| i.get("title"))
        .and_then(serde_json::Value::as_str)
        .is_none_or(|s| s.trim().is_empty())
    {
        findings.push(LintFinding {
            severity: LintSeverity::Error,
            rule: "info-title-required".to_owned(),
            path: "$.info.title".to_owned(),
            message: "info.title must be a non-empty string".to_owned(),
        });
    }

    let mut seen_op_ids = HashSet::new();
    if let Some(paths) = doc.get("paths").and_then(serde_json::Value::as_object) {
        for (route, item) in paths {
            if !route.starts_with('/') {
                findings.push(LintFinding {
                    severity: LintSeverity::Error,
                    rule: "path-leading-slash".to_owned(),
                    path: format!("$.paths.{route}"),
                    message: "path keys must start with `/`".to_owned(),
                });
            }
            let Some(ops) = item.as_object() else {
                continue;
            };
            for (method, op) in ops {
                if !is_http_method(method) {
                    continue;
                }
                if let Some(op_id) = op.get("operationId").and_then(serde_json::Value::as_str)
                    && !seen_op_ids.insert(op_id.to_owned())
                {
                    findings.push(LintFinding {
                        severity: LintSeverity::Error,
                        rule: "unique-operation-id".to_owned(),
                        path: format!("$.paths.{route}.{method}.operationId"),
                        message: format!("duplicate operationId `{op_id}`"),
                    });
                }
                if op
                    .get("responses")
                    .and_then(serde_json::Value::as_object)
                    .is_none_or(serde_json::Map::is_empty)
                {
                    findings.push(LintFinding {
                        severity: LintSeverity::Warning,
                        rule: "operation-responses".to_owned(),
                        path: format!("$.paths.{route}.{method}.responses"),
                        message: "operation should define at least one response".to_owned(),
                    });
                }
            }
        }
    } else {
        findings.push(LintFinding {
            severity: LintSeverity::Error,
            rule: "paths-required".to_owned(),
            path: "$.paths".to_owned(),
            message: "OpenAPI document must define a `paths` object".to_owned(),
        });
    }

    Ok(findings)
}

/// Static or parameterized mock route definition (supports `{param}` path templates).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MockRoute {
    pub method: String,
    pub path: String,
    pub status: u16,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

/// Generates mock routes from an `OpenAPI` 3.0 / 3.1 YAML or JSON specification
/// using declared examples or deterministic schema-synthesized payloads.
pub fn routes_from_openapi(spec_text: &str) -> Result<Vec<MockRoute>, MockError> {
    let doc: serde_json::Value = serde_yaml_ng::from_str(spec_text)?;
    let Some(paths) = doc.get("paths").and_then(serde_json::Value::as_object) else {
        return Err(MockError::InvalidRoute(
            "OpenAPI document is missing a `paths` object".to_owned(),
        ));
    };

    let mut routes = Vec::new();
    for (route_path, item) in paths {
        let Some(ops) = item.as_object() else {
            continue;
        };
        for (method, op) in ops {
            if !is_http_method(method) {
                continue;
            }
            let (status, content_type, body) = select_openapi_response(&doc, op);
            let mut headers = BTreeMap::new();
            if let Some(ct) = content_type {
                headers.insert("content-type".to_owned(), ct);
            }
            routes.push(MockRoute {
                method: method.to_ascii_uppercase(),
                path: route_path.clone(),
                status,
                headers,
                body,
            });
        }
    }

    routes.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.method.cmp(&b.method)));
    Ok(routes)
}

fn is_http_method(method: &str) -> bool {
    matches!(
        method.to_ascii_lowercase().as_str(),
        "get" | "post" | "put" | "patch" | "delete" | "head" | "options"
    )
}

fn select_openapi_response(
    doc: &serde_json::Value,
    op: &serde_json::Value,
) -> (u16, Option<String>, String) {
    let Some(responses) = op.get("responses").and_then(serde_json::Value::as_object) else {
        return (200, Some("application/json".to_owned()), "{}".to_owned());
    };

    // Prefer 200, then 201, then lowest numeric 2xx, then lowest numeric code, then `default`.
    let chosen_key = if responses.contains_key("200") {
        Some("200".to_owned())
    } else if responses.contains_key("201") {
        Some("201".to_owned())
    } else {
        let mut two_xx: Vec<(u16, &String)> = responses
            .keys()
            .filter_map(|k| {
                k.parse::<u16>()
                    .ok()
                    .filter(|&c| (200..300).contains(&c))
                    .map(|c| (c, k))
            })
            .collect();
        two_xx.sort_by_key(|(c, _)| *c);
        if let Some((_, k)) = two_xx.first() {
            Some((*k).clone())
        } else {
            let mut any_code: Vec<(u16, &String)> = responses
                .keys()
                .filter_map(|k| k.parse::<u16>().ok().map(|c| (c, k)))
                .collect();
            any_code.sort_by_key(|(c, _)| *c);
            any_code.first().map(|(_, k)| (*k).clone()).or_else(|| {
                responses
                    .contains_key("default")
                    .then(|| "default".to_owned())
            })
        }
    };

    let Some(key) = chosen_key else {
        return (200, Some("application/json".to_owned()), "{}".to_owned());
    };
    let status = key.parse::<u16>().unwrap_or(200);
    if status == 204 {
        return (204, None, String::new());
    }

    let resp_obj = resolve_ref_or_value(doc, &responses[&key], 0);
    let Some(content) = resp_obj
        .get("content")
        .and_then(serde_json::Value::as_object)
    else {
        return (status, Some("application/json".to_owned()), "{}".to_owned());
    };

    let selected_media = content
        .get("application/json")
        .map(|v| ("application/json", v))
        .or_else(|| {
            content
                .iter()
                .find(|(mt, _)| mt.contains("json"))
                .map(|(mt, v)| (mt.as_str(), v))
        })
        .or_else(|| content.iter().next().map(|(mt, v)| (mt.as_str(), v)));

    let Some((media_type, media_obj)) = selected_media else {
        return (status, Some("application/json".to_owned()), "{}".to_owned());
    };

    let value = extract_media_example(doc, media_obj).unwrap_or_else(|| {
        media_obj.get("schema").map_or_else(
            || serde_json::json!({}),
            |schema| synthesize_from_schema(doc, schema, 0),
        )
    });

    let body = if media_type.contains("json") {
        serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_owned())
    } else if let Some(s) = value.as_str() {
        s.to_owned()
    } else {
        serde_json::to_string(&value).unwrap_or_default()
    };

    (status, Some(media_type.to_owned()), body)
}

fn extract_media_example(
    doc: &serde_json::Value,
    media_obj: &serde_json::Value,
) -> Option<serde_json::Value> {
    if let Some(ex) = media_obj.get("example") {
        return Some(ex.clone());
    }
    if let Some(examples) = media_obj
        .get("examples")
        .and_then(serde_json::Value::as_object)
    {
        for entry in examples.values() {
            let resolved = resolve_ref_or_value(doc, entry, 0);
            if let Some(val) = resolved.get("value") {
                return Some(val.clone());
            }
        }
    }
    None
}

fn resolve_ref_or_value<'a>(
    doc: &'a serde_json::Value,
    node: &'a serde_json::Value,
    depth: usize,
) -> &'a serde_json::Value {
    if depth >= MAX_SCHEMA_DEPTH {
        return node;
    }
    if let Some(ref_str) = node.get("$ref").and_then(serde_json::Value::as_str)
        && let Some(pointer) = ref_str.strip_prefix('#')
        && let Some(target) = doc.pointer(pointer)
    {
        return resolve_ref_or_value(doc, target, depth + 1);
    }
    node
}

fn synthesize_from_schema(
    doc: &serde_json::Value,
    schema: &serde_json::Value,
    depth: usize,
) -> serde_json::Value {
    if depth >= MAX_SCHEMA_DEPTH {
        return serde_json::Value::Null;
    }
    let resolved = resolve_ref_or_value(doc, schema, depth);

    if let Some(ex) = resolved
        .get("example")
        .or_else(|| resolved.get("default"))
        .or_else(|| resolved.get("const"))
    {
        return ex.clone();
    }
    if let Some(first_enum) = resolved
        .get("enum")
        .and_then(serde_json::Value::as_array)
        .and_then(|arr| arr.first())
    {
        return first_enum.clone();
    }

    if let Some(all_of) = resolved.get("allOf").and_then(serde_json::Value::as_array) {
        let mut merged = serde_json::Map::new();
        for sub in all_of {
            if let serde_json::Value::Object(map) = synthesize_from_schema(doc, sub, depth + 1) {
                for (k, v) in map {
                    merged.insert(k, v);
                }
            }
        }
        return serde_json::Value::Object(merged);
    }
    for combiner in ["oneOf", "anyOf"] {
        if let Some(first) = resolved
            .get(combiner)
            .and_then(serde_json::Value::as_array)
            .and_then(|arr| arr.first())
        {
            return synthesize_from_schema(doc, first, depth + 1);
        }
    }

    let schema_type = match resolved.get("type") {
        Some(serde_json::Value::String(s)) => s.as_str(),
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(serde_json::Value::as_str)
            .find(|t| *t != "null")
            .unwrap_or("object"),
        _ if resolved.get("properties").is_some() => "object",
        _ if resolved.get("items").is_some() => "array",
        _ => "object",
    };

    match schema_type {
        "object" => {
            let mut map = serde_json::Map::new();
            if let Some(props) = resolved
                .get("properties")
                .and_then(serde_json::Value::as_object)
            {
                for (k, prop_schema) in props {
                    map.insert(
                        k.clone(),
                        synthesize_from_schema(doc, prop_schema, depth + 1),
                    );
                }
            }
            serde_json::Value::Object(map)
        }
        "array" => {
            let item = resolved.get("items").map_or_else(
                || serde_json::json!("item"),
                |item_schema| synthesize_from_schema(doc, item_schema, depth + 1),
            );
            serde_json::Value::Array(vec![item])
        }
        "string" => {
            let sample = match resolved.get("format").and_then(serde_json::Value::as_str) {
                Some("uuid") => "00000000-0000-4000-8000-000000000000",
                Some("email") => "user@example.invalid",
                Some("date-time") => "2026-01-01T00:00:00Z",
                Some("date") => "2026-01-01",
                Some("uri" | "url") => "https://example.invalid/resource",
                _ => "string",
            };
            serde_json::Value::String(sample.to_owned())
        }
        "integer" => resolved
            .get("minimum")
            .and_then(serde_json::Value::as_i64)
            .map_or_else(|| serde_json::json!(0), |min| serde_json::json!(min)),
        "number" => resolved
            .get("minimum")
            .and_then(serde_json::Value::as_f64)
            .map_or_else(|| serde_json::json!(0.0), |min| serde_json::json!(min)),
        "boolean" => serde_json::Value::Bool(true),
        "null" => serde_json::Value::Null,
        _ => serde_json::json!({}),
    }
}

/// Configuration for a local mock server instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockServerConfig {
    pub bind_addr: String,
    pub artificial_latency_ms: u64,
    pub routes: Vec<MockRoute>,
}

impl Default for MockServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:0".to_owned(),
            artificial_latency_ms: 0,
            routes: Vec::new(),
        }
    }
}

/// Record of an inbound HTTP request captured by the local mock server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedRequest {
    pub method: String,
    pub path: String,
    pub body: String,
}

struct MockState {
    latency_ms: u64,
    routes: Vec<MockRoute>,
    captured: RwLock<VecDeque<CapturedRequest>>,
}

/// Handle to a running embedded `axum` mock server.
///
/// Automatically triggers graceful shutdown on `Drop` if `shutdown()` was not
/// called explicitly.
pub struct RunningMockServer {
    addr: SocketAddr,
    state: Arc<MockState>,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl std::fmt::Debug for RunningMockServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunningMockServer")
            .field("addr", &self.addr)
            .finish_non_exhaustive()
    }
}

impl Drop for RunningMockServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl RunningMockServer {
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub async fn captured_requests(&self) -> Vec<CapturedRequest> {
        self.state.captured.read().await.iter().cloned().collect()
    }

    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Starts an embedded `axum` mock server on `config.bind_addr`.
pub async fn spawn_mock_server(config: MockServerConfig) -> Result<RunningMockServer, MockError> {
    let listener = TcpListener::bind(&config.bind_addr).await?;
    let addr = listener.local_addr()?;

    let state = Arc::new(MockState {
        latency_ms: config.artificial_latency_ms,
        routes: config.routes,
        captured: RwLock::new(VecDeque::with_capacity(MAX_CAPTURED_REQUESTS.min(64))),
    });

    let router = Router::new()
        .fallback(any(handle_mock_request))
        .with_state(Arc::clone(&state));

    let (tx, rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
    });

    Ok(RunningMockServer {
        addr,
        state,
        shutdown_tx: Some(tx),
    })
}

/// Matches an `OpenAPI` path template (e.g. `/users/{id}/orders/{orderId}`) against
/// an actual request path. Returns `Some(literal_segment_count)` on match so callers
/// can prefer more specific routes.
fn match_route_path(template: &str, actual: &str) -> Option<usize> {
    if template == actual {
        return Some(usize::MAX);
    }
    let tpl_trimmed = template.trim_start_matches('/');
    let act_trimmed = actual.trim_start_matches('/');
    let tpl_segs: Vec<&str> = if tpl_trimmed.is_empty() {
        Vec::new()
    } else {
        tpl_trimmed.split('/').collect()
    };
    let act_segs: Vec<&str> = if act_trimmed.is_empty() {
        Vec::new()
    } else {
        act_trimmed.split('/').collect()
    };
    if tpl_segs.len() != act_segs.len() {
        return None;
    }

    let mut literal_matches = 0usize;
    for (tpl, act) in tpl_segs.iter().zip(act_segs.iter()) {
        if tpl.starts_with('{') && tpl.ends_with('}') && tpl.len() > 2 {
            if act.is_empty() {
                return None;
            }
        } else if tpl == act {
            literal_matches += 1;
        } else {
            return None;
        }
    }
    Some(literal_matches)
}

fn find_matching_route<'a>(
    routes: &'a [MockRoute],
    method: &str,
    path: &str,
) -> Option<&'a MockRoute> {
    let mut best: Option<(usize, &'a MockRoute)> = None;
    for route in routes {
        if !route.method.eq_ignore_ascii_case(method) {
            continue;
        }
        if let Some(specificity) = match_route_path(&route.path, path)
            && best.is_none_or(|(best_spec, _)| specificity > best_spec)
        {
            best = Some((specificity, route));
        }
    }
    best.map(|(_, route)| route)
}

async fn handle_mock_request(
    State(state): State<Arc<MockState>>,
    method: Method,
    uri: Uri,
    _headers: HeaderMap,
    body: Bytes,
) -> Response {
    if state.latency_ms > 0 {
        tokio::time::sleep(Duration::from_millis(state.latency_ms)).await;
    }

    let path = uri.path().to_owned();
    {
        let mut guard = state.captured.write().await;
        if guard.len() >= MAX_CAPTURED_REQUESTS {
            guard.pop_front();
        }
        let body_slice = &body[..body.len().min(MAX_CAPTURED_BODY_BYTES)];
        guard.push_back(CapturedRequest {
            method: method.as_str().to_owned(),
            path: path.clone(),
            body: String::from_utf8_lossy(body_slice).into_owned(),
        });
    }

    if let Some(route) = find_matching_route(&state.routes, method.as_str(), &path) {
        let status = StatusCode::from_u16(route.status).unwrap_or(StatusCode::OK);
        let mut response = (status, route.body.clone()).into_response();
        for (name, value) in &route.headers {
            if let (Ok(header_name), Ok(header_value)) = (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_bytes(value.as_bytes()),
            ) {
                response.headers_mut().insert(header_name, header_value);
            }
        }
        return response;
    }

    (
        StatusCode::NOT_FOUND,
        format!(
            "{{\"error\":\"no mock route for {} {path}\"}}",
            method.as_str()
        ),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openapi_linter_detects_duplicate_operation_ids() {
        let spec = r#"
openapi: "3.1.0"
info:
  title: Test API
  version: "1.0.0"
paths:
  /a:
    get:
      operationId: dupOp
      responses:
        "200":
          description: ok
  /b:
    get:
      operationId: dupOp
      responses:
        "200":
          description: ok
"#;
        let findings = lint_openapi(spec).unwrap();
        assert!(findings.iter().any(|f| f.rule == "unique-operation-id"));
    }

    #[tokio::test]
    async fn embedded_axum_mock_serves_routes_and_captures_requests() {
        let server = spawn_mock_server(MockServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            artificial_latency_ms: 0,
            routes: vec![MockRoute {
                method: "GET".to_owned(),
                path: "/v1/ping".to_owned(),
                status: 200,
                headers: BTreeMap::new(),
                body: r#"{"pong":true}"#.to_owned(),
            }],
        })
        .await
        .unwrap();

        let url = format!("http://{}/v1/ping", server.addr());
        let resp = reqwest::get(&url).await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.text().await.unwrap(), r#"{"pong":true}"#);

        let captured = server.captured_requests().await;
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].path, "/v1/ping");

        server.shutdown();
    }

    #[tokio::test]
    async fn embedded_axum_mock_applies_route_headers() {
        let mut headers = BTreeMap::new();
        headers.insert("x-mock-header".to_owned(), "hello".to_owned());
        headers.insert("X-Mixed-Case".to_owned(), "world".to_owned());
        // Invalid header names/values must be skipped without panicking.
        headers.insert("invalid header name".to_owned(), "value".to_owned());
        headers.insert("x-bad-value".to_owned(), "line\nbreak".to_owned());

        let server = spawn_mock_server(MockServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            artificial_latency_ms: 0,
            routes: vec![MockRoute {
                method: "GET".to_owned(),
                path: "/v1/headers".to_owned(),
                status: 201,
                headers,
                body: r#"{"ok":true}"#.to_owned(),
            }],
        })
        .await
        .unwrap();

        let url = format!("http://{}/v1/headers", server.addr());
        let resp = reqwest::get(&url).await.unwrap();
        assert_eq!(resp.status().as_u16(), 201);
        assert_eq!(
            resp.headers()
                .get("x-mock-header")
                .and_then(|value| value.to_str().ok()),
            Some("hello")
        );
        assert_eq!(
            resp.headers()
                .get("x-mixed-case")
                .and_then(|value| value.to_str().ok()),
            Some("world")
        );
        assert!(!resp.headers().contains_key("invalid header name"));
        assert!(!resp.headers().contains_key("x-bad-value"));
        assert_eq!(resp.text().await.unwrap(), r#"{"ok":true}"#);

        server.shutdown();
    }

    #[tokio::test]
    async fn captured_requests_ring_buffer_is_bounded() {
        let server = spawn_mock_server(MockServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            artificial_latency_ms: 0,
            routes: vec![MockRoute {
                method: "GET".to_owned(),
                path: "/items/{id}".to_owned(),
                status: 200,
                headers: BTreeMap::new(),
                body: r#"{"ok":true}"#.to_owned(),
            }],
        })
        .await
        .unwrap();

        let client = reqwest::Client::new();
        let total = MAX_CAPTURED_REQUESTS + 25;
        for idx in 0..total {
            let url = format!("http://{}/items/{idx}", server.addr());
            let resp = client.get(&url).send().await.unwrap();
            assert_eq!(resp.status().as_u16(), 200);
        }

        let captured = server.captured_requests().await;
        assert_eq!(captured.len(), MAX_CAPTURED_REQUESTS);
        assert_eq!(captured.first().unwrap().path, "/items/25");
        assert_eq!(
            captured.last().unwrap().path,
            format!("/items/{}", total - 1)
        );
    }

    #[tokio::test]
    async fn captured_request_body_is_truncated_at_cap() {
        let server = spawn_mock_server(MockServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            artificial_latency_ms: 0,
            routes: vec![MockRoute {
                method: "POST".to_owned(),
                path: "/upload".to_owned(),
                status: 200,
                headers: BTreeMap::new(),
                body: "ok".to_owned(),
            }],
        })
        .await
        .unwrap();

        let huge_body = "x".repeat(MAX_CAPTURED_BODY_BYTES * 2);
        let client = reqwest::Client::new();
        let resp = client
            .post(format!("http://{}/upload", server.addr()))
            .body(huge_body)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);

        let captured = server.captured_requests().await;
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].body.len(), MAX_CAPTURED_BODY_BYTES);
    }

    #[tokio::test]
    async fn dropping_mock_server_triggers_graceful_shutdown() {
        let addr = {
            let server = spawn_mock_server(MockServerConfig {
                bind_addr: "127.0.0.1:0".to_owned(),
                artificial_latency_ms: 0,
                routes: vec![MockRoute {
                    method: "GET".to_owned(),
                    path: "/alive".to_owned(),
                    status: 200,
                    headers: BTreeMap::new(),
                    body: "yes".to_owned(),
                }],
            })
            .await
            .unwrap();
            let addr = server.addr();
            let resp = reqwest::get(format!("http://{addr}/alive")).await.unwrap();
            assert_eq!(resp.status().as_u16(), 200);
            addr
        };

        // Give the background axum task a brief moment to complete graceful shutdown.
        let mut closed = false;
        for _ in 0..20 {
            if tokio::net::TcpStream::connect(addr).await.is_err() {
                closed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(closed, "mock server listener remained open after Drop");
    }

    #[tokio::test]
    async fn openapi_routes_and_path_params_work_end_to_end() {
        let spec = r##"
openapi: "3.1.0"
info:
  title: Users API
  version: "1.0.0"
components:
  schemas:
    User:
      type: object
      properties:
        id:
          type: string
          format: uuid
        email:
          type: string
          format: email
        active:
          type: boolean
paths:
  /users/me:
    get:
      responses:
        "200":
          description: current user
          content:
            application/json:
              example:
                id: "me"
                role: "owner"
  /users/{id}:
    get:
      responses:
        "200":
          description: user by id
          content:
            application/json:
              schema:
                $ref: "#/components/schemas/User"
  /users:
    post:
      responses:
        "201":
          description: created
          content:
            application/json:
              examples:
                created:
                  value:
                    created: true
"##;

        let routes = routes_from_openapi(spec).unwrap();
        assert_eq!(routes.len(), 3);

        let server = spawn_mock_server(MockServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            artificial_latency_ms: 0,
            routes,
        })
        .await
        .unwrap();

        let client = reqwest::Client::new();

        // Exact match `/users/me` wins over parameterized `/users/{id}`.
        let me_resp = client
            .get(format!("http://{}/users/me", server.addr()))
            .send()
            .await
            .unwrap();
        assert_eq!(me_resp.status().as_u16(), 200);
        let me_json: serde_json::Value = me_resp.json().await.unwrap();
        assert_eq!(me_json["id"], "me");

        // Parameterized match `/users/{id}` serves schema-synthesized User.
        let user_resp = client
            .get(format!("http://{}/users/42", server.addr()))
            .send()
            .await
            .unwrap();
        assert_eq!(user_resp.status().as_u16(), 200);
        assert_eq!(
            user_resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
        let user_json: serde_json::Value = user_resp.json().await.unwrap();
        assert_eq!(user_json["email"], "user@example.invalid");
        assert_eq!(user_json["active"], true);

        // Non-matching deeper path returns 404.
        let missing = client
            .get(format!("http://{}/users/42/extra", server.addr()))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status().as_u16(), 404);

        // POST /users returns 201 from `examples`.
        let created = client
            .post(format!("http://{}/users", server.addr()))
            .send()
            .await
            .unwrap();
        assert_eq!(created.status().as_u16(), 201);
        let created_json: serde_json::Value = created.json().await.unwrap();
        assert_eq!(created_json["created"], true);
    }
}
