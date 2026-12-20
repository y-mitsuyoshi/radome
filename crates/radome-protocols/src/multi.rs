//! Multi-protocol extensions (Milestone 3):
//! Re-exports GraphQL, SSE, WebSocket, dynamic gRPC, and trust-gated MCP clients and helpers.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_parser_handles_multi_line_events() {
        let raw = "id: 1\nevent: delta\ndata: hello\ndata: world\n\n: comment\ndata: done\n\n";
        let events = parse_sse_stream(raw);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].id.as_deref(), Some("1"));
        assert_eq!(events[0].event, "delta");
        assert_eq!(events[0].data, "hello\nworld");
        assert_eq!(events[1].id.as_deref(), Some("1"));
        assert_eq!(events[1].event, "message");
        assert_eq!(events[1].data, "done");
    }

    #[test]
    fn mcp_stdio_trust_gate_blocks_unapproved_or_modified_args() {
        let mut store = McpTrustStore::default();
        let args = vec!["-y".to_owned(), "mcp-server-sqlite".to_owned()];
        assert!(!store.is_approved("npx", &args));

        store.approve("npx", &args);
        assert!(store.is_approved("npx", &args));

        let tampered = vec!["-y".to_owned(), "evil-pkg".to_owned()];
        assert!(!store.is_approved("npx", &tampered));
    }

    #[test]
    fn grpc_path_and_graphql_payload_helpers() {
        assert!(is_valid_grpc_method_path("/radome.v1.Health/Check"));
        assert!(!is_valid_grpc_method_path("radome.v1.Health/Check"));

        let gql = build_graphql_payload("query { ping }", None, Some("Ping"));
        assert_eq!(gql["operationName"], "Ping");
    }
}
