//! Multi-protocol local sandbox target for Radome Docker quickstart and live QA.
//!
//! Exposes deterministic, zero-external-dependency endpoints for:
//! - HTTP (`:4020`): `/echo`, `/redirect-strip`, `/large` (>320 KiB / 3,200+ lines),
//!   `/html` (iframe sandbox test), `/image` (PNG fixture), `/image.svg` (SVG fixture),
//!   `/status/{code}`, `/healthz`
//! - GraphQL (`POST :4020/graphql`): full `__schema` introspection + `hello`/`echo`/`items`/`createItem`
//! - SSE (`GET :4020/sse`): 5 structured events including OpenAI-style delta chunks + `[DONE]`
//! - gRPC (`:4021` via `tonic` + `prost-reflect`): `radome.sandbox.v1.EchoService/Echo`
//! - WebSocket (`:4022` via `tokio-tungstenite`): echoes text/binary frames with server timestamp

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path as AxumPath, Query, State};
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

/// Deterministic 16x16 RGBA PNG fixture served by `GET /image` for response image preview checks.
const IMAGE_PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x10, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0xf3, 0xff,
    0x61, 0x00, 0x00, 0x01, 0xf7, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x15, 0xcc, 0x91, 0xd2, 0x10,
    0x41, 0x00, 0x00, 0xe0, 0x1e, 0xe2, 0xc7, 0x30, 0x0c, 0xc3, 0x30, 0x0c, 0xc3, 0x30, 0x0c, 0x83,
    0x83, 0x66, 0x69, 0x69, 0x27, 0x38, 0x3a, 0x5a, 0x3a, 0x5a, 0x3a, 0x5a, 0x68, 0x6e, 0x82, 0x85,
    0x66, 0x27, 0x58, 0x68, 0x6e, 0x82, 0x20, 0x08, 0x82, 0x20, 0xf8, 0xdf, 0x60, 0xfb, 0xee, 0x7b,
    0x80, 0xef, 0xc9, 0xc3, 0x52, 0xe7, 0xd3, 0xe5, 0xf3, 0x7c, 0xb6, 0x7c, 0x99, 0xcf, 0x97, 0x36,
    0x5f, 0x2c, 0x5f, 0xe7, 0xcb, 0xe5, 0xdb, 0x7c, 0xb5, 0x8c, 0xf9, 0x7a, 0xf9, 0x3e, 0xdf, 0x2c,
    0x3f, 0xe6, 0xdb, 0xe5, 0xe7, 0x7c, 0xb7, 0xfc, 0x9a, 0xef, 0x97, 0xdf, 0xf3, 0xc3, 0xf2, 0x67,
    0x7e, 0x5c, 0xfe, 0xce, 0xb8, 0xfc, 0x9b, 0x9f, 0x96, 0xc7, 0xf9, 0xe4, 0x21, 0x08, 0x82, 0x20,
    0x08, 0x82, 0x20, 0x08, 0x82, 0x20, 0x08, 0x82, 0x20, 0x08, 0x82, 0x20, 0x08, 0x82, 0x20, 0x08,
    0x82, 0x20, 0x08, 0xc2, 0x1d, 0x44, 0x41, 0x14, 0x44, 0x41, 0x14, 0x44, 0x41, 0x14, 0x44, 0x41,
    0x14, 0x44, 0x41, 0x14, 0x44, 0x41, 0x14, 0x44, 0x41, 0x14, 0x44, 0x41, 0x14, 0x44, 0x41, 0x14,
    0x44, 0x41, 0x14, 0x44, 0x41, 0x14, 0x44, 0x41, 0xbc, 0x83, 0x24, 0x48, 0x82, 0x24, 0x48, 0x82,
    0x24, 0x48, 0x82, 0x24, 0x48, 0x82, 0x24, 0x48, 0x82, 0x24, 0x48, 0x82, 0x24, 0x48, 0x82, 0x24,
    0x48, 0x77, 0xb0, 0x0a, 0x56, 0xc1, 0x2a, 0x58, 0x05, 0xab, 0x60, 0x15, 0xac, 0x82, 0x55, 0xb0,
    0x0a, 0x56, 0xc1, 0x2a, 0x58, 0x05, 0xab, 0x60, 0x15, 0xac, 0x82, 0xf5, 0x0e, 0x36, 0xc1, 0x26,
    0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b,
    0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c,
    0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0,
    0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x0d, 0x76, 0xc1,
    0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05,
    0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17,
    0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d,
    0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76,
    0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8,
    0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60,
    0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82,
    0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b,
    0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e,
    0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb,
    0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec,
    0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0,
    0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1,
    0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05,
    0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17,
    0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d,
    0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76,
    0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8,
    0x05, 0xbb, 0x60, 0x17, 0xec, 0x82, 0x5d, 0xb0, 0x0b, 0x76, 0xc1, 0x2e, 0xd8, 0x05, 0xbb, 0x60,
    0x17, 0xec, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82,
    0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09,
    0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26,
    0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b,
    0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c,
    0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0,
    0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1,
    0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04,
    0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13,
    0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d,
    0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36,
    0xc1, 0x26, 0xd8, 0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x09, 0x36, 0xc1, 0x26, 0xd8,
    0x04, 0x9b, 0x60, 0x13, 0x6c, 0x82, 0x4d, 0xb0, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Deterministic SVG fixture served by `GET /image.svg` to verify safe SVG response handling.
const IMAGE_SVG_BODY: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96" role="img" aria-label="Radome sandbox SVG fixture">
  <rect width="96" height="96" rx="16" fill="#0f172a"/>
  <circle cx="48" cy="50" r="28" fill="none" stroke="#38bdf8" stroke-width="6"/>
  <path d="M20 50h56" stroke="#a78bfa" stroke-width="6" stroke-linecap="round"/>
  <text x="48" y="90" font-family="system-ui,sans-serif" font-size="11" text-anchor="middle" fill="#e2e8f0">Radome SVG fixture</text>
</svg>
"##;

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
        .route("/image", get(image_png_handler))
        .route("/image.svg", get(image_svg_handler))
        .route("/status/{code}", get(status_code_handler))
        .route("/graphql", post(graphql_handler))
        .route("/sse", get(sse_handler))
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

async fn image_png_handler() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "image/png")
        .header("x-content-type-options", "nosniff")
        .body(Body::from(IMAGE_PNG_BYTES))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn image_svg_handler() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "image/svg+xml")
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "default-src 'none'; sandbox")
        .body(Body::from(IMAGE_SVG_BODY))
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

fn json_response(status: StatusCode, value: &Value) -> Response {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .body(Body::from(body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn now_rfc3339() -> String {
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

    #[tokio::test]
    async fn image_fixtures_serve_png_and_svg_with_expected_content_types() {
        let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_listener.local_addr().unwrap();
        let redirect_target = format!("http://localhost:{}/echo", http_addr.port());
        let router = build_http_router(Arc::new(SandboxHttpState::new(redirect_target)));
        let http_task = tokio::spawn(async move {
            let _ = axum::serve(http_listener, router).await;
        });
        let client = reqwest::Client::new();

        let png_resp = client
            .get(format!("http://{http_addr}/image"))
            .send()
            .await
            .unwrap();
        assert_eq!(png_resp.status(), 200);
        assert_eq!(
            png_resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        assert_eq!(
            png_resp
                .headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        let png_bytes = png_resp.bytes().await.unwrap();
        assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(png_bytes.as_ref(), IMAGE_PNG_BYTES);

        let svg_resp = client
            .get(format!("http://{http_addr}/image.svg"))
            .send()
            .await
            .unwrap();
        assert_eq!(svg_resp.status(), 200);
        assert_eq!(
            svg_resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/svg+xml")
        );
        assert_eq!(
            svg_resp
                .headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            svg_resp
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok()),
            Some("default-src 'none'; sandbox")
        );
        let svg_body = svg_resp.text().await.unwrap();
        assert!(svg_body.starts_with("<svg"));
        assert_eq!(svg_body, IMAGE_SVG_BODY);

        http_task.abort();
    }
}
