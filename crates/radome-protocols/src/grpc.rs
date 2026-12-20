//! Protoc-free gRPC schema compiler (`protox 0.10`), dynamic JSON <-> Protobuf
//! codec (`prost-reflect 0.16`), and dynamic unary client (`tonic 0.14`) (Milestone 3).

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr as _;
use std::time::{Duration, Instant};

use prost::Message as _;
use prost::bytes::{Buf as _, BufMut as _};
use prost_reflect::{
    DescriptorPool, DynamicMessage, FieldDescriptor, Kind, MessageDescriptor, MethodDescriptor,
};
use protox::Compiler;
use protox::file::{ChainFileResolver, File, FileResolver, GoogleFileResolver};
use serde::{Deserialize, Serialize};
use tonic::client::Grpc;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::codegen::http::uri::PathAndQuery;
use tonic::metadata::{MetadataKey, MetadataValue};
use tonic::transport::Endpoint;
use tonic::{Request, Status};
use url::Url;

use crate::{CONNECT_TIMEOUT, ProtocolError, ensure_http_scheme, ensure_rustls_crypto_provider};

/// Validates a gRPC full method path (`/package.Service/Method`).
pub fn is_valid_grpc_method_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    let Some((service, method)) = rest.split_once('/') else {
        return false;
    };
    !service.is_empty() && !method.is_empty() && !method.contains('/')
}

/// RPC streaming mode for a gRPC method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrpcStreamingMode {
    Unary,
    ClientStreaming,
    ServerStreaming,
    BidiStreaming,
}

/// Summary of a protobuf message field for UI/schema discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrpcFieldSummary {
    pub name: String,
    pub json_name: String,
    pub number: u32,
    pub kind: String,
    pub is_list: bool,
    pub is_map: bool,
}

/// Introspected gRPC method descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrpcMethodDescriptor {
    pub name: String,
    pub full_path: String,
    pub input_type: String,
    pub output_type: String,
    pub input_fields: Vec<GrpcFieldSummary>,
    pub output_fields: Vec<GrpcFieldSummary>,
    pub streaming_mode: GrpcStreamingMode,
}

/// Introspected gRPC service descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrpcServiceDescriptor {
    pub full_name: String,
    pub name: String,
    pub package_name: String,
    pub methods: Vec<GrpcMethodDescriptor>,
}

/// Compiled protobuf schema containing the [`DescriptorPool`] and discovered gRPC services.
#[derive(Debug, Clone)]
pub struct GrpcSchema {
    pub pool: DescriptorPool,
    pub services: Vec<GrpcServiceDescriptor>,
}

impl GrpcSchema {
    /// Builds a [`GrpcSchema`] from an existing [`DescriptorPool`].
    pub fn from_pool(pool: DescriptorPool) -> Self {
        let services = extract_services(&pool);
        Self { pool, services }
    }

    /// Returns the underlying `prost-reflect` [`DescriptorPool`].
    pub const fn pool(&self) -> &DescriptorPool {
        &self.pool
    }

    /// Returns all discovered gRPC services and methods.
    pub fn services(&self) -> &[GrpcServiceDescriptor] {
        &self.services
    }
}

/// Result of a dynamic unary gRPC invocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrpcUnaryResult {
    pub status_code: i32,
    pub status_message: String,
    pub response_json: serde_json::Value,
    pub response_metadata: Vec<(String, String)>,
    pub elapsed_ms: f64,
}

/// Compiles one or more `.proto` files from disk without invoking `protoc`, returning a
/// [`GrpcSchema`] with a populated [`DescriptorPool`] and service/method catalog.
pub fn compile_proto_files<F, I>(files: &[F], includes: &[I]) -> Result<GrpcSchema, ProtocolError>
where
    F: AsRef<Path>,
    I: AsRef<Path>,
{
    let mut compiler =
        Compiler::new(includes).map_err(|err| ProtocolError::Grpc(err.to_string()))?;
    compiler
        .open_files(files)
        .map_err(|err| ProtocolError::Grpc(err.to_string()))?;
    Ok(GrpcSchema::from_pool(compiler.descriptor_pool()))
}

struct MemoryProtoResolver {
    files: BTreeMap<String, String>,
}

impl FileResolver for MemoryProtoResolver {
    fn open_file(&self, name: &str) -> Result<File, protox::Error> {
        let Some(source) = self.files.get(name) else {
            return Err(protox::Error::file_not_found(name));
        };
        File::from_source(name, source)
    }
}

/// Compiles an in-memory `.proto` source file without invoking `protoc` or touching disk.
pub fn compile_proto_source(file_name: &str, source: &str) -> Result<GrpcSchema, ProtocolError> {
    let mut map = BTreeMap::new();
    map.insert(file_name.to_owned(), source.to_owned());
    compile_proto_sources(&map, &[file_name])
}

/// Compiles multiple in-memory `.proto` sources (supporting cross-file imports and Google
/// well-known types) without invoking `protoc`.
pub fn compile_proto_sources(
    sources: &BTreeMap<String, String>,
    entry_files: &[&str],
) -> Result<GrpcSchema, ProtocolError> {
    let mut chain = ChainFileResolver::new();
    chain.add(MemoryProtoResolver {
        files: sources.clone(),
    });
    chain.add(GoogleFileResolver::new());

    let mut compiler = Compiler::with_file_resolver(chain);
    for entry in entry_files {
        compiler
            .open_file(entry)
            .map_err(|err| ProtocolError::Grpc(err.to_string()))?;
    }
    Ok(GrpcSchema::from_pool(compiler.descriptor_pool()))
}

/// Encodes a JSON value into wire-format protobuf bytes using `prost-reflect`.
pub fn json_to_dynamic_protobuf(
    pool: &DescriptorPool,
    message_name: &str,
    json: &serde_json::Value,
) -> Result<Vec<u8>, ProtocolError> {
    let desc = pool
        .get_message_by_name(message_name)
        .ok_or_else(|| ProtocolError::Grpc(format!("unknown protobuf message `{message_name}`")))?;
    let raw_json = serde_json::to_string(json)
        .map_err(|err| ProtocolError::Grpc(format!("failed to serialize request JSON: {err}")))?;
    let mut deserializer = serde_json::Deserializer::from_str(&raw_json);
    let msg = DynamicMessage::deserialize(desc, &mut deserializer)
        .map_err(|err| ProtocolError::Grpc(format!("JSON -> protobuf conversion failed: {err}")))?;
    deserializer.end().map_err(|err| {
        ProtocolError::Grpc(format!("trailing tokens in protobuf request JSON: {err}"))
    })?;
    Ok(msg.encode_to_vec())
}

/// Decodes wire-format protobuf bytes into a canonical JSON value using `prost-reflect`.
pub fn dynamic_protobuf_to_json(
    pool: &DescriptorPool,
    message_name: &str,
    bytes: &[u8],
) -> Result<serde_json::Value, ProtocolError> {
    let desc = pool
        .get_message_by_name(message_name)
        .ok_or_else(|| ProtocolError::Grpc(format!("unknown protobuf message `{message_name}`")))?;
    let msg = DynamicMessage::decode(desc, bytes)
        .map_err(|err| ProtocolError::Grpc(format!("protobuf decode failed: {err}")))?;
    serde_json::to_value(&msg)
        .map_err(|err| ProtocolError::Grpc(format!("protobuf -> JSON conversion failed: {err}")))
}

/// Dynamic raw-bytes gRPC codec allowing `tonic` to send and receive arbitrary
/// `prost-reflect`-encoded protobuf messages without generated stubs.
#[derive(Debug, Default, Clone, Copy)]
pub struct DynamicProtobufCodec;

/// Encoder for [`DynamicProtobufCodec`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DynamicProtobufEncoder;

/// Decoder for [`DynamicProtobufCodec`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DynamicProtobufDecoder;

impl Encoder for DynamicProtobufEncoder {
    type Item = Vec<u8>;
    type Error = Status;

    fn encode(&mut self, item: Self::Item, dst: &mut EncodeBuf<'_>) -> Result<(), Self::Error> {
        dst.reserve(item.len());
        dst.put_slice(&item);
        Ok(())
    }
}

impl Decoder for DynamicProtobufDecoder {
    type Item = Vec<u8>;
    type Error = Status;

    fn decode(&mut self, src: &mut DecodeBuf<'_>) -> Result<Option<Self::Item>, Self::Error> {
        let len = src.remaining();
        let bytes = src.copy_to_bytes(len);
        Ok(Some(bytes.to_vec()))
    }
}

impl Codec for DynamicProtobufCodec {
    type Encode = Vec<u8>;
    type Decode = Vec<u8>;
    type Encoder = DynamicProtobufEncoder;
    type Decoder = DynamicProtobufDecoder;

    fn encoder(&mut self) -> Self::Encoder {
        DynamicProtobufEncoder
    }

    fn decoder(&mut self) -> Self::Decoder {
        DynamicProtobufDecoder
    }
}

/// Invokes a unary gRPC RPC dynamically using `tonic::client::Grpc` and a compiled
/// [`DescriptorPool`] (zero `protoc` required).
pub async fn invoke_grpc_unary(
    endpoint: &str,
    pool: &DescriptorPool,
    full_method_path: &str,
    request_json: &serde_json::Value,
    metadata: &[(String, String)],
    timeout: Duration,
) -> Result<GrpcUnaryResult, ProtocolError> {
    let started = Instant::now();
    if !is_valid_grpc_method_path(full_method_path) {
        return Err(ProtocolError::Grpc(format!(
            "invalid gRPC method path `{full_method_path}` (expected /package.Service/Method)"
        )));
    }

    let method_desc = resolve_method_descriptor(pool, full_method_path)?;
    if method_desc.is_client_streaming() || method_desc.is_server_streaming() {
        return Err(ProtocolError::Grpc(format!(
            "method `{full_method_path}` is not unary"
        )));
    }

    let input_name = method_desc.input().full_name().to_owned();
    let output_name = method_desc.output().full_name().to_owned();
    let encoded_req = json_to_dynamic_protobuf(pool, &input_name, request_json)?;

    let parsed_endpoint = Url::parse(endpoint)?;
    ensure_http_scheme(&parsed_endpoint)?;
    if parsed_endpoint.scheme() == "https" {
        ensure_rustls_crypto_provider();
    }

    let channel = Endpoint::from_shared(endpoint.to_owned())
        .map_err(|err| ProtocolError::Grpc(format!("invalid gRPC endpoint: {err}")))?
        .timeout(timeout)
        .connect_timeout(timeout.min(CONNECT_TIMEOUT))
        .connect()
        .await
        .map_err(|err| ProtocolError::Grpc(format!("gRPC connection failed: {err}")))?;

    let mut client = Grpc::new(channel);
    client
        .ready()
        .await
        .map_err(|err| ProtocolError::Grpc(format!("gRPC service not ready: {err}")))?;

    let mut request = Request::new(encoded_req);
    for (k, v) in metadata {
        let lower = k.to_ascii_lowercase();
        let key = MetadataKey::from_bytes(lower.as_bytes()).map_err(|_| {
            ProtocolError::InvalidHeaderName(format!("invalid gRPC metadata key `{k}`"))
        })?;
        let val = MetadataValue::try_from(v.as_str()).map_err(|_| {
            ProtocolError::InvalidHeaderValue(format!("invalid gRPC metadata value for `{k}`"))
        })?;
        request.metadata_mut().append(key, val);
    }

    let path = PathAndQuery::from_str(full_method_path)
        .map_err(|err| ProtocolError::Grpc(format!("invalid gRPC path: {err}")))?;

    let response = client
        .unary(request, path, DynamicProtobufCodec)
        .await
        .map_err(|status| {
            ProtocolError::Grpc(format!(
                "gRPC error (code {}): {}",
                status.code() as i32,
                status.message()
            ))
        })?;

    let response_metadata = response
        .metadata()
        .iter()
        .map(|entry| match entry {
            tonic::metadata::KeyAndValueRef::Ascii(k, v) => {
                (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned())
            }
            tonic::metadata::KeyAndValueRef::Binary(k, v) => (
                k.as_str().to_owned(),
                String::from_utf8_lossy(v.as_encoded_bytes()).into_owned(),
            ),
        })
        .collect();

    let response_bytes = response.into_inner();
    let response_json = dynamic_protobuf_to_json(pool, &output_name, &response_bytes)?;

    Ok(GrpcUnaryResult {
        status_code: 0,
        status_message: "OK".to_owned(),
        response_json,
        response_metadata,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    })
}

fn resolve_method_descriptor(
    pool: &DescriptorPool,
    full_method_path: &str,
) -> Result<MethodDescriptor, ProtocolError> {
    let trimmed = full_method_path.trim_start_matches('/');
    let (service_name, method_name) = trimmed.split_once('/').ok_or_else(|| {
        ProtocolError::Grpc(format!("invalid gRPC method path `{full_method_path}`"))
    })?;
    let service = pool
        .get_service_by_name(service_name)
        .ok_or_else(|| ProtocolError::Grpc(format!("unknown gRPC service `{service_name}`")))?;
    service
        .methods()
        .find(|m| m.name() == method_name)
        .ok_or_else(|| {
            ProtocolError::Grpc(format!(
                "unknown gRPC method `{method_name}` on service `{service_name}`"
            ))
        })
}

fn extract_services(pool: &DescriptorPool) -> Vec<GrpcServiceDescriptor> {
    pool.services()
        .map(|svc| {
            let methods = svc
                .methods()
                .map(|m| {
                    let streaming_mode = match (m.is_client_streaming(), m.is_server_streaming()) {
                        (false, false) => GrpcStreamingMode::Unary,
                        (true, false) => GrpcStreamingMode::ClientStreaming,
                        (false, true) => GrpcStreamingMode::ServerStreaming,
                        (true, true) => GrpcStreamingMode::BidiStreaming,
                    };
                    GrpcMethodDescriptor {
                        name: m.name().to_owned(),
                        full_path: format!("/{}/{}", svc.full_name(), m.name()),
                        input_type: m.input().full_name().to_owned(),
                        output_type: m.output().full_name().to_owned(),
                        input_fields: summarize_message_fields(&m.input()),
                        output_fields: summarize_message_fields(&m.output()),
                        streaming_mode,
                    }
                })
                .collect();

            GrpcServiceDescriptor {
                full_name: svc.full_name().to_owned(),
                name: svc.name().to_owned(),
                package_name: svc.package_name().to_owned(),
                methods,
            }
        })
        .collect()
}

fn summarize_message_fields(msg: &MessageDescriptor) -> Vec<GrpcFieldSummary> {
    msg.fields()
        .map(|field| GrpcFieldSummary {
            name: field.name().to_owned(),
            json_name: field.json_name().to_owned(),
            number: field.number(),
            kind: describe_field_kind(&field),
            is_list: field.is_list(),
            is_map: field.is_map(),
        })
        .collect()
}

fn describe_field_kind(field: &FieldDescriptor) -> String {
    match field.kind() {
        Kind::Double => "double".to_owned(),
        Kind::Float => "float".to_owned(),
        Kind::Int32 => "int32".to_owned(),
        Kind::Int64 => "int64".to_owned(),
        Kind::Uint32 => "uint32".to_owned(),
        Kind::Uint64 => "uint64".to_owned(),
        Kind::Sint32 => "sint32".to_owned(),
        Kind::Sint64 => "sint64".to_owned(),
        Kind::Fixed32 => "fixed32".to_owned(),
        Kind::Fixed64 => "fixed64".to_owned(),
        Kind::Sfixed32 => "sfixed32".to_owned(),
        Kind::Sfixed64 => "sfixed64".to_owned(),
        Kind::Bool => "bool".to_owned(),
        Kind::String => "string".to_owned(),
        Kind::Bytes => "bytes".to_owned(),
        Kind::Message(m) => m.full_name().to_owned(),
        Kind::Enum(e) => e.full_name().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use tokio::net::TcpListener;
    use tonic::body::Body as TonicBody;
    use tonic::codegen::{BoxFuture, Service, http};
    use tonic::server::UnaryService;
    use tonic::transport::Server;

    use super::*;

    const SAMPLE_PROTO: &str = r#"
syntax = "proto3";
package radome.echo.v1;

message EchoRequest {
  string message = 1;
  int32 count = 2;
  repeated string tags = 3;
}

message EchoReply {
  string echoed = 1;
  int32 doubled = 2;
  repeated string tags = 3;
}

service EchoService {
  rpc Echo (EchoRequest) returns (EchoReply);
  rpc StreamReplies (EchoRequest) returns (stream EchoReply);
  rpc UploadBatch (stream EchoRequest) returns (EchoReply);
  rpc Chat (stream EchoRequest) returns (stream EchoReply);
}
"#;

    #[test]
    fn protox_compiles_in_memory_and_roundtrips_json_protobuf() {
        let schema = compile_proto_source("echo.proto", SAMPLE_PROTO).unwrap();
        assert_eq!(schema.services().len(), 1);
        let svc = &schema.services()[0];
        assert_eq!(svc.full_name, "radome.echo.v1.EchoService");
        assert_eq!(svc.methods.len(), 4);

        let by_name = |n: &str| svc.methods.iter().find(|m| m.name == n).unwrap();
        assert_eq!(by_name("Echo").streaming_mode, GrpcStreamingMode::Unary);
        assert_eq!(
            by_name("StreamReplies").streaming_mode,
            GrpcStreamingMode::ServerStreaming
        );
        assert_eq!(
            by_name("UploadBatch").streaming_mode,
            GrpcStreamingMode::ClientStreaming
        );
        assert_eq!(
            by_name("Chat").streaming_mode,
            GrpcStreamingMode::BidiStreaming
        );
        assert_eq!(
            by_name("Echo").full_path,
            "/radome.echo.v1.EchoService/Echo"
        );

        let input_json = serde_json::json!({
            "message": "hello radome",
            "count": 7,
            "tags": ["fast", "local"]
        });
        let wire =
            json_to_dynamic_protobuf(schema.pool(), "radome.echo.v1.EchoRequest", &input_json)
                .unwrap();
        assert_ne!(wire.len(), 0);

        let decoded =
            dynamic_protobuf_to_json(schema.pool(), "radome.echo.v1.EchoRequest", &wire).unwrap();
        assert_eq!(decoded["message"], "hello radome");
        assert_eq!(decoded["count"], 7);
        assert_eq!(decoded["tags"], serde_json::json!(["fast", "local"]));
    }

    #[test]
    fn compile_proto_files_from_disk_works() {
        let dir = tempfile::tempdir().unwrap();
        let proto_path = dir.path().join("echo.proto");
        std::fs::write(&proto_path, SAMPLE_PROTO).unwrap();

        let schema = compile_proto_files(&[&proto_path], &[dir.path()]).unwrap();
        assert_eq!(schema.services().len(), 1);
        assert_eq!(schema.services()[0].name, "EchoService");
    }

    #[derive(Clone)]
    struct DynamicEchoHandler {
        pool: DescriptorPool,
    }

    impl UnaryService<Vec<u8>> for DynamicEchoHandler {
        type Response = Vec<u8>;
        type Future = BoxFuture<tonic::Response<Vec<u8>>, Status>;

        fn call(&mut self, request: Request<Vec<u8>>) -> Self::Future {
            let pool = self.pool.clone();
            Box::pin(async move {
                let req_id = request
                    .metadata()
                    .get("x-request-id")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("none")
                    .to_owned();
                let req_json = dynamic_protobuf_to_json(
                    &pool,
                    "radome.echo.v1.EchoRequest",
                    request.get_ref(),
                )
                .map_err(|err| Status::invalid_argument(err.to_string()))?;

                let msg = req_json["message"].as_str().unwrap_or("");
                let count = req_json["count"].as_i64().unwrap_or(0);
                let tags = req_json
                    .get("tags")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([]));

                let reply_json = serde_json::json!({
                    "echoed": format!("{msg}:{req_id}"),
                    "doubled": count * 2,
                    "tags": tags,
                });
                let reply_bytes =
                    json_to_dynamic_protobuf(&pool, "radome.echo.v1.EchoReply", &reply_json)
                        .map_err(|err| Status::internal(err.to_string()))?;

                let mut resp = tonic::Response::new(reply_bytes);
                resp.metadata_mut().insert(
                    "x-echoed-id",
                    MetadataValue::try_from(req_id.as_str()).unwrap(),
                );
                Ok(resp)
            })
        }
    }

    #[derive(Clone)]
    struct DynamicEchoServer {
        pool: DescriptorPool,
    }

    impl tonic::server::NamedService for DynamicEchoServer {
        const NAME: &'static str = "radome.echo.v1.EchoService";
    }

    impl Service<http::Request<TonicBody>> for DynamicEchoServer {
        type Response = http::Response<TonicBody>;
        type Error = Infallible;
        type Future = BoxFuture<Self::Response, Self::Error>;

        fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }

        fn call(&mut self, req: http::Request<TonicBody>) -> Self::Future {
            let pool = self.pool.clone();
            Box::pin(async move {
                let mut grpc = tonic::server::Grpc::new(DynamicProtobufCodec);
                let res = grpc.unary(DynamicEchoHandler { pool }, req).await;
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

    #[tokio::test]
    async fn invoke_grpc_unary_against_local_tonic_server() {
        let schema = compile_proto_source("echo.proto", SAMPLE_PROTO).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let incoming = TcpIncoming(listener);

        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let server_pool = schema.pool().clone();
        let server_handle = tokio::spawn(async move {
            Server::builder()
                .add_service(DynamicEchoServer { pool: server_pool })
                .serve_with_incoming_shutdown(incoming, async {
                    let _ = rx.await;
                })
                .await
                .unwrap();
        });

        let result = invoke_grpc_unary(
            &format!("http://{addr}"),
            schema.pool(),
            "/radome.echo.v1.EchoService/Echo",
            &serde_json::json!({
                "message": "hello-grpc",
                "count": 21,
                "tags": ["protox", "dynamic"]
            }),
            &[("x-request-id".to_owned(), "req-99".to_owned())],
            Duration::from_secs(5),
        )
        .await
        .unwrap();

        let _ = tx.send(());
        server_handle.await.unwrap();

        assert_eq!(result.status_code, 0);
        assert_eq!(result.response_json["echoed"], "hello-grpc:req-99");
        assert_eq!(result.response_json["doubled"], 42);
        assert_eq!(
            result.response_json["tags"],
            serde_json::json!(["protox", "dynamic"])
        );
        assert!(
            result
                .response_metadata
                .iter()
                .any(|(k, v)| k == "x-echoed-id" && v == "req-99")
        );
    }

    #[tokio::test]
    async fn invoke_grpc_unary_rejects_non_http_schemes() {
        let schema = compile_proto_source("echo.proto", SAMPLE_PROTO).unwrap();
        for bad_endpoint in ["file:///etc/passwd", "ftp://127.0.0.1:21"] {
            let err = invoke_grpc_unary(
                bad_endpoint,
                schema.pool(),
                "/radome.echo.v1.EchoService/Echo",
                &serde_json::json!({ "message": "x" }),
                &[],
                Duration::from_secs(2),
            )
            .await
            .unwrap_err();
            assert!(matches!(err, ProtocolError::UnsupportedScheme(_)));
        }
    }
}
