//! Multi-protocol local sandbox target for Radome Docker quickstart and live QA.
//!
//! Exposes deterministic, zero-external-dependency endpoints for:
//! - HTTP (`:4020`): `/echo`, `/redirect-strip`, `/large` (>320 KiB / 3,200+ lines),
//!   `/html` (iframe sandbox test), `/status/{code}`, `/healthz`,
//!   `/image/{ext}` (11 formats: png/jpg/jpeg/webp/gif/avif/bmp/ico/svg/tiff/heic),
//!   `/upload` (`multipart/form-data`), `/binary` (raw binary up to 16 MiB),
//!   `/xml` (XML/SOAP echo), `/form` (`application/x-www-form-urlencoded`),
//!   `/auth/basic`, `/auth/bearer`, `/auth/digest` (RFC 7616 SHA-256),
//!   `/cookies/set`, `/cookies/echo`
//! - GraphQL (`POST :4020/graphql`): full `__schema` introspection + `hello`/`echo`/`items`/`createItem`
//! - SSE (`GET :4020/sse`): 5 structured events including OpenAI-style delta chunks + `[DONE]`
//! - gRPC (`:4021` via `tonic` + `prost-reflect`): `radome.sandbox.v1.EchoService/Echo`
//! - WebSocket (`:4022` via `tokio-tungstenite`): echoes text/binary frames with server timestamp

mod crypto_util;
mod endpoints;
mod media;

pub use endpoints::MAX_SANDBOX_UPLOAD_BYTES;

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, LOCATION};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use futures_util::{SinkExt as _, StreamExt as _};
use prost_reflect::DescriptorPool;
use radome_protocols::{
    DynamicProtobufCodec, compile_proto_source, dynamic_protobuf_to_json, json_to_dynamic_protobuf,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;
use tonic::body::Body as TonicBody;
use tonic::codegen::{BoxFuture, Service, http};
use tonic::metadata::MetadataValue;
use tonic::server::UnaryService;
use tonic::transport::Server as TonicServer;
use tonic::{Request, Status};

/// Embedded `.proto` schema served by the gRPC sandbox, matching
/// `docker/demo-workspace/protos/echo.proto`.
pub const ECHO_PROTO_SOURCE: &str = r#"syntax = "proto3";
package radome.sandbox.v1;

message EchoRequest {
  string message = 1;
  int32 count = 2;
  repeated string tags = 3;
}

message EchoResponse {
  string echoed = 1;
  int32 doubled = 2;
  repeated string tags = 3;
  string server = 4;
}

service EchoService {
  rpc Echo (EchoRequest) returns (EchoResponse);
}
"#;

const LARGE_PAYLOAD_LINE_COUNT: usize = 3_200;

/// Item stored in the in-memory GraphQL sandbox catalog.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxItem {
    pub id: String,
    pub name: String,
    pub tag: String,
    pub created_at: String,
}

/// Shared state for the HTTP/GraphQL/SSE Axum router.
#[derive(Debug)]
pub struct SandboxHttpState {
    redirect_target: String,
    items: RwLock<Vec<SandboxItem>>,
}

impl SandboxHttpState {
    /// Creates a new sandbox HTTP state with deterministic seed items.
    pub fn new(redirect_target: String) -> Self {
        let seed = vec![
            SandboxItem {
                id: "item_1".to_owned(),
                name: "Streaming Spill Engine".to_owned(),
                tag: "protocols".to_owned(),
                created_at: "2026-01-01T00:00:00Z".to_owned(),
            },
            SandboxItem {
                id: "item_2".to_owned(),
                name: "QuickJS Sandbox".to_owned(),
                tag: "script".to_owned(),
                created_at: "2026-01-01T00:01:00Z".to_owned(),
            },
        ];
        Self {
            redirect_target,
            items: RwLock::new(seed),
        }
    }
}

/// Builds the Axum HTTP/GraphQL/SSE sandbox router.
pub fn build_http_router(state: Arc<SandboxHttpState>) -> Router {
    Router::new()
        .route("/healthz", get(healthz_handler))
        .route("/echo", any(echo_handler))
        .route("/redirect-strip", get(redirect_strip_handler))
        .route("/large", get(large_payload_handler))
        .route("/html", get(html_sandbox_handler))
        .route("/status/{code}", get(status_code_handler))
        .route("/graphql", post(graphql_handler))
        .route("/sse", get(sse_handler))
        .route("/image/{ext}", get(endpoints::image_handler))
        .route(
            "/upload",
            post(endpoints::upload_handler).layer(DefaultBodyLimit::max(MAX_SANDBOX_UPLOAD_BYTES)),
        )
        .route(
            "/binary",
            post(endpoints::binary_handler).layer(DefaultBodyLimit::max(MAX_SANDBOX_UPLOAD_BYTES)),
        )
        .route("/xml", post(endpoints::xml_handler))
        .route("/form", post(endpoints::form_handler))
        .route("/auth/basic", get(endpoints::auth_basic_handler))
        .route("/auth/bearer", get(endpoints::auth_bearer_handler))
        .route("/auth/digest", get(endpoints::auth_digest_handler))
        .route("/cookies/set", get(endpoints::cookies_set_handler))
        .route("/cookies/echo", get(endpoints::cookies_echo_handler))
        .with_state(state)
}

async fn healthz_handler() -> Response {
    json_response(
        StatusCode::OK,
        &json!({
            "status": "ok",
            "service": "radome-sandbox",
            "timestamp": now_rfc3339(),
        }),
    )
}

async fn echo_handler(method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let mut header_map = BTreeMap::new();
    for (name, value) in &headers {
        header_map.insert(
            name.as_str().to_ascii_lowercase(),
            value.to_str().unwrap_or("<non-utf8>").to_owned(),
        );
    }
    let body_text = String::from_utf8_lossy(&body).into_owned();
    let parsed_json: Option<Value> = serde_json::from_str(&body_text).ok();

    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "service": "radome-sandbox",
            "method": method.as_str(),
            "path": uri.path(),
            "query": uri.query().unwrap_or(""),
            "headers": header_map,
            "body": body_text,
            "json": parsed_json,
            "timestamp": now_rfc3339(),
        }),
    )
}

async fn redirect_strip_handler(
    State(state): State<Arc<SandboxHttpState>>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let target = params
        .get("to")
        .filter(|val| val.starts_with("http://") || val.starts_with("https://"))
        .map_or(state.redirect_target.as_str(), String::as_str);

    Response::builder()
        .status(StatusCode::FOUND)
        .header(LOCATION, target)
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from(
            json!({
                "redirect": target,
                "note": "Cross-origin redirect should strip Authorization and Cookie headers."
            })
            .to_string(),
        ))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn large_payload_handler() -> Response {
    let mut out = String::with_capacity(LARGE_PAYLOAD_LINE_COUNT * 116);
    for idx in 0..LARGE_PAYLOAD_LINE_COUNT {
        let _ = writeln!(
            out,
            "{{\"index\":{idx},\"service\":\"radome-sandbox\",\"status\":\"ok\",\"chunk\":\"line_{idx:05}_deterministic_spill_payload_padding_0123456789\"}}"
        );
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/x-ndjson; charset=utf-8")
        .body(Body::from(out))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn html_sandbox_handler() -> Response {
    let html = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Radome Sandbox HTML Preview</title></head>
<body style="font-family:system-ui,sans-serif;padding:16px;color:#111;">
  <h1>Radome Sandboxed HTML Preview</h1>
  <p>This page includes an inline <code>&lt;script&gt;</code> tag to verify that <code>&lt;iframe sandbox=""&gt;</code> blocks execution.</p>
  <p id="script-status">Script status: BLOCKED (safe)</p>
  <script>document.getElementById("script-status").textContent = "XSS_EXECUTED";</script>
</body>
</html>
"#;
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .body(Body::from(html))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn status_code_handler(AxumPath(code): AxumPath<u16>) -> Response {
    let Ok(status) = StatusCode::from_u16(code) else {
        return json_response(
            StatusCode::BAD_REQUEST,
            &json!({ "error": format!("invalid HTTP status code: {code}") }),
        );
    };
    if status.is_informational() || status == StatusCode::NO_CONTENT {
        return status.into_response();
    }
    json_response(
        status,
        &json!({
            "status": status.as_u16(),
            "reason": status.canonical_reason().unwrap_or("Unknown"),
        }),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlRequest {
    query: String,
    #[serde(default)]
    variables: Option<Value>,
    #[serde(default)]
    operation_name: Option<String>,
}

async fn graphql_handler(State(state): State<Arc<SandboxHttpState>>, body: Bytes) -> Response {
    let req: GraphQlRequest = match serde_json::from_slice(&body) {
        Ok(parsed) => parsed,
        Err(err) => {
            return json_response(
                StatusCode::BAD_REQUEST,
                &json!({
                    "data": null,
                    "errors": [{ "message": format!("invalid GraphQL JSON payload: {err}") }]
                }),
            );
        }
    };

    let query = req.query.as_str();
    if query.contains("__schema") || req.operation_name.as_deref() == Some("IntrospectionQuery") {
        return json_response(StatusCode::OK, &graphql_introspection_payload());
    }

    if query.contains("createItem") {
        let name = req
            .variables
            .as_ref()
            .and_then(|v| v.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("Untitled Sandbox Item")
            .to_owned();
        let tag = req
            .variables
            .as_ref()
            .and_then(|v| v.get("tag"))
            .and_then(Value::as_str)
            .unwrap_or("demo")
            .to_owned();
        let created = match state.items.write() {
            Ok(mut guard) => {
                let item = SandboxItem {
                    id: format!("item_{}", guard.len() + 1),
                    name,
                    tag,
                    created_at: now_rfc3339(),
                };
                if guard.len() < 128 {
                    guard.push(item.clone());
                }
                item
            }
            Err(_) => {
                return json_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &json!({ "data": null, "errors": [{ "message": "sandbox store lock error" }] }),
                );
            }
        };
        return json_response(
            StatusCode::OK,
            &json!({ "data": { "createItem": created } }),
        );
    }

    let mut data = serde_json::Map::new();
    if query.contains("hello") {
        data.insert(
            "hello".to_owned(),
            Value::String("Hello from Radome Sandbox GraphQL!".to_owned()),
        );
    }
    if query.contains("echo") {
        let msg = req
            .variables
            .as_ref()
            .and_then(|v| v.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("echo-ok");
        data.insert(
            "echo".to_owned(),
            json!({
                "message": msg,
                "variables": req.variables,
                "timestamp": now_rfc3339(),
            }),
        );
    }
    if query.contains("items") {
        let items = state
            .items
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        data.insert("items".to_owned(), json!(items));
    }

    if data.is_empty() {
        data.insert(
            "hello".to_owned(),
            Value::String("Hello from Radome Sandbox GraphQL!".to_owned()),
        );
    }

    json_response(StatusCode::OK, &json!({ "data": data }))
}

fn graphql_introspection_payload() -> Value {
    json!({
        "data": {
            "__schema": {
                "queryType": { "name": "Query" },
                "mutationType": { "name": "Mutation" },
                "subscriptionType": null,
                "types": [
                    {
                        "kind": "OBJECT",
                        "name": "Query",
                        "description": "Root GraphQL queries for Radome Sandbox",
                        "fields": [
                            {
                                "name": "hello",
                                "description": "Returns a sandbox greeting",
                                "type": { "kind": "NON_NULL", "name": null, "ofType": { "kind": "SCALAR", "name": "String" } }
                            },
                            {
                                "name": "echo",
                                "description": "Echoes variables and message with timestamp",
                                "type": { "kind": "SCALAR", "name": "String" }
                            },
                            {
                                "name": "items",
                                "description": "Lists sandbox demo items",
                                "type": { "kind": "LIST", "name": null, "ofType": { "kind": "OBJECT", "name": "SandboxItem" } }
                            }
                        ]
                    },
                    {
                        "kind": "OBJECT",
                        "name": "Mutation",
                        "description": "Root GraphQL mutations for Radome Sandbox",
                        "fields": [
                            {
                                "name": "createItem",
                                "description": "Creates a new sandbox demo item",
                                "type": { "kind": "OBJECT", "name": "SandboxItem" }
                            }
                        ]
                    },
                    {
                        "kind": "OBJECT",
                        "name": "SandboxItem",
                        "description": "Demo entity stored in sandbox memory",
                        "fields": [
                            { "name": "id", "description": "Unique identifier", "type": { "kind": "NON_NULL", "name": null, "ofType": { "kind": "SCALAR", "name": "ID" } } },
                            { "name": "name", "description": "Display name", "type": { "kind": "SCALAR", "name": "String" } },
                            { "name": "tag", "description": "Category tag", "type": { "kind": "SCALAR", "name": "String" } },
                            { "name": "createdAt", "description": "Creation RFC 3339 timestamp", "type": { "kind": "SCALAR", "name": "String" } }
                        ]
                    }
                ]
            }
        }
    })
}

async fn sse_handler() -> Response {
    let stream_body = concat!(
        "id: evt-1\n",
        "event: token\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Radome \"}}]}\n\n",
        "id: evt-2\n",
        "event: token\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"live \"}}]}\n\n",
        "id: evt-3\n",
        "event: token\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"SSE \"}}]}\n\n",
        "id: evt-4\n",
        "event: token\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"stream ready!\"}}]}\n\n",
        "id: evt-5\n",
        "event: done\n",
        "data: [DONE]\n\n",
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
        .header(CACHE_CONTROL, "no-cache")
        .body(Body::from(stream_body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub(crate) fn json_response(status: StatusCode, value: &Value) -> Response {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub(crate) fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

// ============================================================================
// Dynamic Tonic gRPC Server (`radome.sandbox.v1.EchoService/Echo`)
// ============================================================================

#[derive(Clone)]
struct SandboxEchoUnaryHandler {
    pool: DescriptorPool,
}

impl UnaryService<Vec<u8>> for SandboxEchoUnaryHandler {
    type Response = Vec<u8>;
    type Future = BoxFuture<tonic::Response<Vec<u8>>, Status>;

    fn call(&mut self, request: Request<Vec<u8>>) -> Self::Future {
        let pool = self.pool.clone();
        Box::pin(async move {
            let req_id = request
                .metadata()
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);

            let req_json =
                dynamic_protobuf_to_json(&pool, "radome.sandbox.v1.EchoRequest", request.get_ref())
                    .map_err(|err| Status::invalid_argument(err.to_string()))?;

            let message = req_json
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("");
            let count = req_json.get("count").and_then(Value::as_i64).unwrap_or(0);
            let tags = req_json.get("tags").cloned().unwrap_or_else(|| json!([]));

            let reply_json = json!({
                "echoed": format!("echo:{message}"),
                "doubled": count.saturating_mul(2),
                "tags": tags,
                "server": "radome-sandbox",
            });
            let reply_bytes =
                json_to_dynamic_protobuf(&pool, "radome.sandbox.v1.EchoResponse", &reply_json)
                    .map_err(|err| Status::internal(err.to_string()))?;

            let mut resp = tonic::Response::new(reply_bytes);
            if let Some(id) = req_id
                && let Ok(val) = MetadataValue::try_from(id.as_str())
            {
                resp.metadata_mut().insert("x-echoed-request-id", val);
            }
            if let Ok(val) = MetadataValue::try_from("radome-sandbox") {
                resp.metadata_mut().insert("x-sandbox-server", val);
            }
            Ok(resp)
        })
    }
}

#[derive(Clone)]
struct SandboxEchoGrpcService {
    pool: DescriptorPool,
}

impl tonic::server::NamedService for SandboxEchoGrpcService {
    const NAME: &'static str = "radome.sandbox.v1.EchoService";
}

impl Service<http::Request<TonicBody>> for SandboxEchoGrpcService {
    type Response = http::Response<TonicBody>;
    type Error = Infallible;
    type Future = BoxFuture<Self::Response, Self::Error>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, req: http::Request<TonicBody>) -> Self::Future {
        let pool = self.pool.clone();
        Box::pin(async move {
            if req.uri().path() != "/radome.sandbox.v1.EchoService/Echo" {
                let status =
                    Status::unimplemented(format!("unknown gRPC method `{}`", req.uri().path()));
                return Ok(status.into_http());
            }
            let mut grpc = tonic::server::Grpc::new(DynamicProtobufCodec);
            let res = grpc.unary(SandboxEchoUnaryHandler { pool }, req).await;
            Ok(res)
        })
    }
}

struct TcpIncoming(TcpListener);

impl futures_util::Stream for TcpIncoming {
    type Item = Result<tokio::net::TcpStream, std::io::Error>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match self.0.poll_accept(cx) {
            Poll::Ready(Ok((stream, _))) => Poll::Ready(Some(Ok(stream))),
            Poll::Ready(Err(err)) => Poll::Ready(Some(Err(err))),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Starts the gRPC sandbox server on an already-bound [`TcpListener`].
pub async fn serve_grpc(listener: TcpListener) -> Result<(), String> {
    let schema = compile_proto_source("echo.proto", ECHO_PROTO_SOURCE)
        .map_err(|err| format!("failed to compile embedded echo.proto: {err}"))?;
    let pool = schema.pool().clone();
    TonicServer::builder()
        .add_service(SandboxEchoGrpcService { pool })
        .serve_with_incoming(TcpIncoming(listener))
        .await
        .map_err(|err| format!("gRPC sandbox server error: {err}"))
}

// ============================================================================
// WebSocket Echo Server (`tokio-tungstenite`)
// ============================================================================

/// Runs the WebSocket echo accept loop on an already-bound [`TcpListener`].
pub async fn serve_websocket(listener: TcpListener) -> Result<(), String> {
    loop {
        let (stream, _peer) = listener
            .accept()
            .await
            .map_err(|err| format!("WebSocket accept error: {err}"))?;
        tokio::spawn(async move {
            let Ok(mut ws) = accept_async(stream).await else {
                return;
            };
            while let Some(Ok(msg)) = ws.next().await {
                match msg {
                    Message::Text(text) => {
                        let reply = json!({
                            "echo": text.as_str(),
                            "timestamp": now_rfc3339(),
                            "service": "radome-sandbox",
                        })
                        .to_string();
                        if ws.send(Message::text(reply)).await.is_err() {
                            break;
                        }
                    }
                    Message::Binary(bin) => {
                        if ws.send(Message::binary(bin)).await.is_err() {
                            break;
                        }
                    }
                    Message::Ping(payload) => {
                        if ws.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(frame) => {
                        let _ = ws.send(Message::Close(frame)).await;
                        break;
                    }
                    Message::Pong(_) | Message::Frame(_) => {}
                }
            }
        });
    }
}

/// Bound addresses returned by [`spawn_all_for_test`] or startup logging.
#[derive(Debug, Clone, Copy)]
pub struct SandboxAddresses {
    pub http: SocketAddr,
    pub grpc: SocketAddr,
    pub ws: SocketAddr,
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use radome_protocols::{
        HttpEngine, HttpRequestInput, PayloadStorage, SPILL_THRESHOLD_BYTES, WsClient,
        combine_sse_text_chunks, fetch_graphql_introspection, invoke_grpc_unary, stream_sse,
    };

    use super::*;

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn sandbox_http_graphql_sse_grpc_ws_all_work_end_to_end() {
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let grpc_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let grpc_addr = grpc_listener.local_addr().unwrap();
        let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ws_addr = ws_listener.local_addr().unwrap();

        let redirect_target = format!("http://localhost:{}/echo", http_addr.port());
        let http_state = Arc::new(SandboxHttpState::new(redirect_target));
        let router = build_http_router(http_state);

        let http_task = tokio::spawn(async move {
            let _ = axum::serve(http_listener, router).await;
        });
        let grpc_task = tokio::spawn(async move {
            let _ = serve_grpc(grpc_listener).await;
        });
        let ws_task = tokio::spawn(async move {
            let _ = serve_websocket(ws_listener).await;
        });

        let spill_root = tempfile::tempdir().unwrap();
        let spill_dir = spill_root.path().join("spill");
        std::fs::create_dir(&spill_dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&spill_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let engine = HttpEngine::new(spill_dir).unwrap();

        // 1) HTTP /echo
        let echo_res = engine
            .execute(&HttpRequestInput {
                method: "POST".to_owned(),
                url: format!("http://{http_addr}/echo?foo=bar"),
                headers: vec![("X-Test".to_owned(), "123".to_owned())],
                body: Some(br#"{"ping":"pong"}"#.to_vec()),
                max_redirects: 5,
            })
            .await
            .unwrap();
        assert_eq!(echo_res.status, 200);
        let echo_body: Value =
            serde_json::from_slice(&echo_res.read_line_range(0, 100).unwrap()).unwrap();
        assert_eq!(echo_body["ok"], true);
        assert_eq!(echo_body["headers"]["x-test"], "123");

        // 2) HTTP /large triggers >256 KiB spill
        let large_res = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{http_addr}/large"),
                headers: Vec::new(),
                body: None,
                max_redirects: 5,
            })
            .await
            .unwrap();
        assert_eq!(large_res.status, 200);
        assert!(large_res.total_bytes > u64::try_from(SPILL_THRESHOLD_BYTES).unwrap());
        assert!(matches!(
            large_res.payload,
            PayloadStorage::SpilledFile { .. }
        ));
        assert_eq!(large_res.total_lines, LARGE_PAYLOAD_LINE_COUNT);

        // 3) HTTP /redirect-strip strips Authorization across 127.0.0.1 -> localhost
        let redir_res = engine
            .execute(&HttpRequestInput {
                method: "GET".to_owned(),
                url: format!("http://{http_addr}/redirect-strip"),
                headers: vec![("Authorization".to_owned(), "Bearer top-secret".to_owned())],
                body: None,
                max_redirects: 5,
            })
            .await
            .unwrap();
        assert_eq!(redir_res.status, 200);
        assert_eq!(redir_res.timing.redirects_followed, 1);
        let redir_json: Value =
            serde_json::from_slice(&redir_res.read_line_range(0, 100).unwrap()).unwrap();
        assert!(redir_json["headers"].get("authorization").is_none());

        // 4) GraphQL introspection + query
        let schema_summary =
            fetch_graphql_introspection(&engine, &format!("http://{http_addr}/graphql"), &[])
                .await
                .unwrap();
        assert!(schema_summary.queries.contains(&"hello".to_owned()));
        assert!(schema_summary.mutations.contains(&"createItem".to_owned()));

        // 5) SSE stream + LLM chunk combiner
        let sse = stream_sse(
            &format!("http://{http_addr}/sse"),
            &[],
            16,
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(sse.events.len(), 5);
        assert_eq!(
            combine_sse_text_chunks(&sse.events),
            "Radome live SSE stream ready!"
        );

        // 6) gRPC EchoService/Echo
        let proto = compile_proto_source("echo.proto", ECHO_PROTO_SOURCE).unwrap();
        let grpc_res = invoke_grpc_unary(
            &format!("http://{grpc_addr}"),
            proto.pool(),
            "/radome.sandbox.v1.EchoService/Echo",
            &json!({ "message": "radome", "count": 21, "tags": ["docker"] }),
            &[("x-request-id".to_owned(), "req-42".to_owned())],
            Duration::from_secs(5),
        )
        .await
        .unwrap();
        assert_eq!(grpc_res.status_code, 0);
        assert_eq!(grpc_res.response_json["echoed"], "echo:radome");
        assert_eq!(grpc_res.response_json["doubled"], 42);
        assert_eq!(grpc_res.response_json["server"], "radome-sandbox");

        // 7) WebSocket echo
        let mut ws = WsClient::connect(&format!("ws://{ws_addr}/ws"), &[])
            .await
            .unwrap();
        ws.send_text("hello-ws").await.unwrap();
        let reply = ws
            .recv_frame_timeout(Duration::from_secs(3))
            .await
            .unwrap()
            .unwrap();
        assert!(reply.text.unwrap().contains("hello-ws"));

        http_task.abort();
        grpc_task.abort();
        ws_task.abort();
    }

    async fn spawn_http_sandbox() -> (SocketAddr, tokio::task::JoinHandle<()>) {
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let state = Arc::new(SandboxHttpState::new(format!(
            "http://localhost:{}/echo",
            http_addr.port()
        )));
        let router = build_http_router(state);
        let handle = tokio::spawn(async move {
            let _ = axum::serve(http_listener, router).await;
        });
        (http_addr, handle)
    }

    #[tokio::test]
    async fn image_endpoints_serve_all_eleven_formats_with_exact_content_types() {
        let (addr, handle) = spawn_http_sandbox().await;
        let client = reqwest::Client::new();

        let cases = [
            ("png", "image/png", &[0x89u8, b'P', b'N', b'G'][..]),
            ("jpg", "image/jpeg", &[0xff, 0xd8, 0xff]),
            ("jpeg", "image/jpeg", &[0xff, 0xd8, 0xff]),
            ("webp", "image/webp", b"RIFF"),
            ("gif", "image/gif", b"GIF89a"),
            (
                "avif",
                "image/avif",
                &[0x00, 0x00, 0x00, 0x20, b'f', b't', b'y', b'p'],
            ),
            ("bmp", "image/bmp", b"BM"),
            ("ico", "image/vnd.microsoft.icon", &[0x00, 0x00, 0x01, 0x00]),
            ("svg", "image/svg+xml", b"<svg"),
            ("tiff", "image/tiff", &[0x49, 0x49, 0x2a, 0x00]),
            (
                "heic",
                "image/heic",
                &[0x00, 0x00, 0x00, 0x1c, b'f', b't', b'y', b'p'],
            ),
        ];

        for (ext, expected_ct, expected_magic) in cases {
            let res = client
                .get(format!("http://{addr}/image/{ext}"))
                .send()
                .await
                .unwrap();
            assert_eq!(res.status(), 200, "failed GET /image/{ext}");
            assert_eq!(
                res.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok()),
                Some(expected_ct),
                "wrong content-type for /image/{ext}"
            );
            let bytes = res.bytes().await.unwrap();
            assert!(
                bytes.starts_with(expected_magic),
                "unexpected magic bytes for /image/{ext}"
            );
            if ext == "svg" {
                let text = std::str::from_utf8(&bytes).unwrap();
                assert!(
                    text.contains("<script>"),
                    "SVG fixture should include a <script> test tag for sandbox verification"
                );
            }
        }

        let missing = client
            .get(format!("http://{addr}/image/nope"))
            .send()
            .await
            .unwrap();
        assert_eq!(missing.status(), 404);

        handle.abort();
    }

    #[tokio::test]
    async fn multipart_upload_parses_text_and_binary_parts_with_sha256() {
        let (addr, handle) = spawn_http_sandbox().await;
        let client = reqwest::Client::new();

        let png = media::image_fixture_for_ext("png").unwrap().bytes;
        let boundary = "RadomeTestBoundary7MA4YWxkTrZu0gW";
        let mut body = Vec::new();
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Disposition: form-data; name=\"title\"\r\n\r\n");
        body.extend_from_slice(b"Radome Avatar Upload\r\n");
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            b"Content-Disposition: form-data; name=\"file\"; filename=\"avatar.png\"\r\n",
        );
        body.extend_from_slice(b"Content-Type: image/png\r\n\r\n");
        body.extend_from_slice(png);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let res = client
            .post(format!("http://{addr}/upload"))
            .header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        let payload: Value = res.json().await.unwrap();
        assert_eq!(payload["ok"], true);
        assert_eq!(payload["part_count"], 2);
        assert_eq!(payload["parts"][0]["name"], "title");
        assert!(payload["parts"][0]["filename"].is_null());
        assert_eq!(payload["parts"][0]["preview_text"], "Radome Avatar Upload");
        assert_eq!(payload["parts"][1]["name"], "file");
        assert_eq!(payload["parts"][1]["filename"], "avatar.png");
        assert_eq!(payload["parts"][1]["content_type"], "image/png");
        assert_eq!(payload["parts"][1]["size_bytes"], png.len());
        assert_eq!(payload["parts"][1]["sha256"], crypto_util::sha256_hex(png));
        assert_eq!(payload["parts"][1]["detected_format"], "png");
        assert!(payload["parts"][1]["preview_text"].is_null());

        let bad = client
            .post(format!("http://{addr}/upload"))
            .header("content-type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), 400);

        handle.abort();
    }

    #[tokio::test]
    async fn binary_xml_and_form_endpoints_echo_structured_metadata() {
        let (addr, handle) = spawn_http_sandbox().await;
        let client = reqwest::Client::new();

        // POST /binary
        let webp = media::image_fixture_for_ext("webp").unwrap().bytes;
        let bin_res = client
            .post(format!("http://{addr}/binary"))
            .header("content-type", "image/webp")
            .header("user-agent", "RadomeiOS/2.1.0 (iPhone16,2; iOS 18.2)")
            .header("x-device-id", "dev-ios-01")
            .header("x-app-version", "2.1.0")
            .body(webp.to_vec())
            .send()
            .await
            .unwrap();
        assert_eq!(bin_res.status(), 200);
        let bin_json: Value = bin_res.json().await.unwrap();
        assert_eq!(bin_json["content_type"], "image/webp");
        assert_eq!(bin_json["size_bytes"], webp.len());
        assert_eq!(bin_json["sha256"], crypto_util::sha256_hex(webp));
        assert_eq!(bin_json["detected_format"], "webp");
        assert_eq!(
            bin_json["native_headers"]["user-agent"],
            "RadomeiOS/2.1.0 (iPhone16,2; iOS 18.2)"
        );
        assert_eq!(bin_json["native_headers"]["x-device-id"], "dev-ios-01");
        assert_eq!(bin_json["native_headers"]["x-app-version"], "2.1.0");

        // POST /xml
        let soap =
            r#"<soap:Envelope><soap:Body><Ping msg="hello & world"/></soap:Body></soap:Envelope>"#;
        let xml_res = client
            .post(format!("http://{addr}/xml"))
            .header("content-type", "application/xml")
            .body(soap)
            .send()
            .await
            .unwrap();
        assert_eq!(xml_res.status(), 200);
        assert!(
            xml_res
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .starts_with("application/xml")
        );
        let xml_text = xml_res.text().await.unwrap();
        assert!(xml_text.contains("<status>ok</status>"));
        assert!(xml_text.contains(&format!("<receivedBytes>{}</receivedBytes>", soap.len())));
        assert!(xml_text.contains("&lt;soap:Envelope&gt;"));
        assert!(xml_text.contains("hello &amp; world"));

        // POST /form
        let form_res = client
            .post(format!("http://{addr}/form"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body("username=ada+lovelace&role=lead%2Farchitect&env=sandbox")
            .send()
            .await
            .unwrap();
        assert_eq!(form_res.status(), 200);
        let form_json: Value = form_res.json().await.unwrap();
        assert_eq!(
            form_json["content_type"],
            "application/x-www-form-urlencoded"
        );
        assert_eq!(form_json["fields"]["username"], "ada lovelace");
        assert_eq!(form_json["fields"]["role"], "lead/architect");
        assert_eq!(form_json["fields"]["env"], "sandbox");

        handle.abort();
    }

    #[tokio::test]
    async fn auth_basic_bearer_and_digest_endpoints_verify_credentials() {
        let (addr, handle) = spawn_http_sandbox().await;
        let client = reqwest::Client::new();

        // Basic 401 -> 200
        let basic_401 = client
            .get(format!("http://{addr}/auth/basic"))
            .send()
            .await
            .unwrap();
        assert_eq!(basic_401.status(), 401);
        assert_eq!(
            basic_401
                .headers()
                .get("www-authenticate")
                .and_then(|v| v.to_str().ok()),
            Some(r#"Basic realm="radome-sandbox""#)
        );

        let basic_200 = client
            .get(format!("http://{addr}/auth/basic"))
            .header("authorization", "Basic ZGVtbzpzZWNyZXQ=")
            .send()
            .await
            .unwrap();
        assert_eq!(basic_200.status(), 200);
        let basic_json: Value = basic_200.json().await.unwrap();
        assert_eq!(basic_json["authenticated"], true);
        assert_eq!(basic_json["username"], "demo");

        // Bearer 401 -> 200 (masked prefix only)
        let bearer_401 = client
            .get(format!("http://{addr}/auth/bearer"))
            .send()
            .await
            .unwrap();
        assert_eq!(bearer_401.status(), 401);

        let bearer_200 = client
            .get(format!("http://{addr}/auth/bearer"))
            .header("authorization", "Bearer rdm_live_supersecret999")
            .send()
            .await
            .unwrap();
        assert_eq!(bearer_200.status(), 200);
        let bearer_json: Value = bearer_200.json().await.unwrap();
        assert_eq!(bearer_json["authenticated"], true);
        assert_eq!(bearer_json["token_prefix"], "rdm_...");
        assert!(!bearer_json.to_string().contains("supersecret999"));

        // Digest RFC 7616 SHA-256 401 challenge -> 200 verified
        let digest_401 = client
            .get(format!("http://{addr}/auth/digest"))
            .send()
            .await
            .unwrap();
        assert_eq!(digest_401.status(), 401);
        let challenge = digest_401
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_owned();
        assert!(challenge.contains(r#"realm="radome-sandbox""#));
        assert!(challenge.contains(r#"nonce="radome-sandbox-nonce-01""#));
        assert!(challenge.contains("algorithm=SHA-256"));

        let ha1 = crypto_util::sha256_hex(b"demo:radome-sandbox:secret");
        let ha2 = crypto_util::sha256_hex(b"GET:/auth/digest");
        let nonce = "radome-sandbox-nonce-01";
        let nc = "00000001";
        let cnonce = "0a4f113b";
        let digest_resp =
            crypto_util::sha256_hex(format!("{ha1}:{nonce}:{nc}:{cnonce}:auth:{ha2}").as_bytes());
        let digest_header = format!(
            r#"Digest username="demo", realm="radome-sandbox", nonce="{nonce}", uri="/auth/digest", algorithm=SHA-256, qop=auth, nc={nc}, cnonce="{cnonce}", response="{digest_resp}""#
        );

        let digest_200 = client
            .get(format!("http://{addr}/auth/digest"))
            .header("authorization", digest_header)
            .send()
            .await
            .unwrap();
        assert_eq!(digest_200.status(), 200);
        let digest_json: Value = digest_200.json().await.unwrap();
        assert_eq!(digest_json["authenticated"], true);
        assert_eq!(digest_json["algorithm"], "SHA-256");

        // Digest wrong response -> 401
        let digest_bad = client
            .get(format!("http://{addr}/auth/digest"))
            .header(
                "authorization",
                r#"Digest username="demo", realm="radome-sandbox", nonce="radome-sandbox-nonce-01", uri="/auth/digest", algorithm=SHA-256, qop=auth, nc=00000001, cnonce="0a4f113b", response="deadbeef""#,
            )
            .send()
            .await
            .unwrap();
        assert_eq!(digest_bad.status(), 401);

        handle.abort();
    }

    #[tokio::test]
    async fn cookies_set_and_echo_endpoints_round_trip() {
        let (addr, handle) = spawn_http_sandbox().await;
        let client = reqwest::Client::new();

        let cookie_set = client
            .get(format!("http://{addr}/cookies/set"))
            .send()
            .await
            .unwrap();
        assert_eq!(cookie_set.status(), 200);
        let set_cookie = cookie_set
            .headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap();
        assert_eq!(set_cookie, "radome_sid=demo_session_42; Path=/; HttpOnly");

        let cookie_echo = client
            .get(format!("http://{addr}/cookies/echo"))
            .header("cookie", "radome_sid=demo_session_42; theme=obsidian")
            .send()
            .await
            .unwrap();
        assert_eq!(cookie_echo.status(), 200);
        let cookie_json: Value = cookie_echo.json().await.unwrap();
        assert_eq!(cookie_json["has_radome_sid"], true);
        assert_eq!(cookie_json["cookies"]["radome_sid"], "demo_session_42");
        assert_eq!(cookie_json["cookies"]["theme"], "obsidian");

        handle.abort();
    }
}
