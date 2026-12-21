//! GraphQL execution and schema introspection client (Milestone 3).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{HttpEngine, HttpRequestInput, PayloadStorage, ProtocolError, TimingBreakdown};

/// Maximum GraphQL response size materialized for JSON parsing (64 MiB).
const MAX_GRAPHQL_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;

struct SpillFileCleanup(PathBuf);

impl Drop for SpillFileCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Standard GraphQL Introspection query covering root types, object types, and fields.
pub const GRAPHQL_INTROSPECTION_QUERY: &str = r"
query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types {
      kind
      name
      description
      fields(includeDeprecated: true) {
        name
        description
        type {
          kind
          name
          ofType {
            kind
            name
            ofType {
              kind
              name
            }
          }
        }
      }
    }
  }
}
";

/// Builds a JSON GraphQL request payload.
pub fn build_graphql_payload(
    query: &str,
    variables: Option<&serde_json::Value>,
    operation_name: Option<&str>,
) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    obj.insert(
        "query".to_owned(),
        serde_json::Value::String(query.to_owned()),
    );
    if let Some(vars) = variables {
        obj.insert("variables".to_owned(), vars.clone());
    }
    if let Some(op) = operation_name {
        obj.insert(
            "operationName".to_owned(),
            serde_json::Value::String(op.to_owned()),
        );
    }
    serde_json::Value::Object(obj)
}

/// Source location inside a GraphQL error entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphqlErrorLocation {
    pub line: u64,
    pub column: u64,
}

/// Structured GraphQL error object returned in the `errors` array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphqlError {
    pub message: String,
    #[serde(default)]
    pub locations: Vec<GraphqlErrorLocation>,
    #[serde(default)]
    pub path: Vec<serde_json::Value>,
    #[serde(default)]
    pub extensions: Option<serde_json::Value>,
}

/// Result of executing a GraphQL operation over HTTP.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphqlExecutionResult {
    pub status: u16,
    pub final_url: String,
    pub data: Option<serde_json::Value>,
    pub errors: Vec<GraphqlError>,
    pub extensions: Option<serde_json::Value>,
    pub headers: Vec<(String, String)>,
    pub timing: TimingBreakdown,
}

/// Field entry extracted from GraphQL introspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphqlFieldSummary {
    pub name: String,
    pub description: Option<String>,
    pub type_name: Option<String>,
}

/// Type entry extracted from GraphQL introspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphqlTypeSummary {
    pub kind: String,
    pub name: String,
    pub description: Option<String>,
    #[serde(default)]
    pub fields: Vec<GraphqlFieldSummary>,
}

/// Structured summary of an introspected GraphQL schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphqlSchemaSummary {
    pub query_type: Option<String>,
    pub mutation_type: Option<String>,
    pub subscription_type: Option<String>,
    pub queries: Vec<String>,
    pub mutations: Vec<String>,
    pub subscriptions: Vec<String>,
    pub types: Vec<GraphqlTypeSummary>,
}

#[derive(Debug, Deserialize)]
struct RawGraphqlEnvelope {
    #[serde(default)]
    data: Option<serde_json::Value>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
    #[serde(default)]
    extensions: Option<serde_json::Value>,
}

/// Executes a GraphQL query or mutation via [`HttpEngine`] and parses `data`, `errors`,
/// and `extensions` alongside HTTP timing metadata.
pub async fn execute_graphql(
    engine: &HttpEngine,
    endpoint: &str,
    query: &str,
    variables: Option<&serde_json::Value>,
    operation_name: Option<&str>,
    headers: &[(String, String)],
) -> Result<GraphqlExecutionResult, ProtocolError> {
    let payload = build_graphql_payload(query, variables, operation_name);
    let body = serde_json::to_vec(&payload)
        .map_err(|err| ProtocolError::Graphql(format!("failed to serialize payload: {err}")))?;

    let mut req_headers = headers.to_vec();
    if !req_headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        req_headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
    }
    if !req_headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("accept"))
    {
        req_headers.push(("Accept".to_owned(), "application/json".to_owned()));
    }

    let exec = engine
        .execute(&HttpRequestInput {
            method: "POST".to_owned(),
            url: endpoint.to_owned(),
            headers: req_headers,
            body: Some(body),
            max_redirects: crate::DEFAULT_MAX_REDIRECTS,
        })
        .await?;

    let raw_bytes = match &exec.payload {
        PayloadStorage::Inline { bytes } => bytes.clone(),
        PayloadStorage::SpilledFile { path, .. } => {
            let _cleanup = SpillFileCleanup(path.clone());
            if exec.total_bytes > MAX_GRAPHQL_RESPONSE_BYTES {
                return Err(ProtocolError::Graphql(format!(
                    "GraphQL response size ({} bytes) exceeds {} byte limit",
                    exec.total_bytes, MAX_GRAPHQL_RESPONSE_BYTES
                )));
            }
            tokio::fs::read(path).await?
        }
    };

    let envelope: RawGraphqlEnvelope = serde_json::from_slice(&raw_bytes)
        .map_err(|err| ProtocolError::Graphql(format!("invalid GraphQL JSON response: {err}")))?;

    Ok(GraphqlExecutionResult {
        status: exec.status,
        final_url: exec.final_url,
        data: envelope.data,
        errors: envelope.errors,
        extensions: envelope.extensions,
        headers: exec.headers,
        timing: exec.timing,
    })
}

/// Sends the standard GraphQL Introspection query and parses root operations and types
/// into a [`GraphqlSchemaSummary`].
pub async fn fetch_graphql_introspection(
    engine: &HttpEngine,
    endpoint: &str,
    headers: &[(String, String)],
) -> Result<GraphqlSchemaSummary, ProtocolError> {
    let result = execute_graphql(
        engine,
        endpoint,
        GRAPHQL_INTROSPECTION_QUERY,
        None,
        Some("IntrospectionQuery"),
        headers,
    )
    .await?;

    if !result.errors.is_empty() && result.data.is_none() {
        let joined = result
            .errors
            .iter()
            .map(|e| e.message.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(ProtocolError::Graphql(format!(
            "introspection returned errors: {joined}"
        )));
    }

    let data = result.data.ok_or_else(|| {
        ProtocolError::Graphql("introspection response missing `data` field".to_owned())
    })?;

    parse_graphql_introspection_summary(&data)
}

/// Parses a GraphQL introspection `data` object (`{"__schema": ...}`) into a [`GraphqlSchemaSummary`].
pub fn parse_graphql_introspection_summary(
    data: &serde_json::Value,
) -> Result<GraphqlSchemaSummary, ProtocolError> {
    let schema = data.get("__schema").ok_or_else(|| {
        ProtocolError::Graphql("introspection data missing `__schema` object".to_owned())
    })?;

    let query_type = schema
        .get("queryType")
        .and_then(|v| v.get("name"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let mutation_type = schema
        .get("mutationType")
        .and_then(|v| v.get("name"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let subscription_type = schema
        .get("subscriptionType")
        .and_then(|v| v.get("name"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);

    let mut types = Vec::new();
    let mut queries = Vec::new();
    let mut mutations = Vec::new();
    let mut subscriptions = Vec::new();

    if let Some(raw_types) = schema.get("types").and_then(serde_json::Value::as_array) {
        for raw_type in raw_types {
            let Some(name) = raw_type.get("name").and_then(serde_json::Value::as_str) else {
                continue;
            };
            if name.starts_with("__") {
                continue;
            }
            let kind = raw_type
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("OBJECT")
                .to_owned();
            let description = raw_type
                .get("description")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned);

            let mut fields = Vec::new();
            if let Some(raw_fields) = raw_type.get("fields").and_then(serde_json::Value::as_array) {
                for raw_field in raw_fields {
                    let Some(field_name) =
                        raw_field.get("name").and_then(serde_json::Value::as_str)
                    else {
                        continue;
                    };
                    let field_desc = raw_field
                        .get("description")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned);
                    let type_name = raw_field.get("type").and_then(format_graphql_type_ref);
                    fields.push(GraphqlFieldSummary {
                        name: field_name.to_owned(),
                        description: field_desc,
                        type_name,
                    });
                }
            }

            if query_type.as_deref() == Some(name) {
                queries = fields.iter().map(|f| f.name.clone()).collect();
            }
            if mutation_type.as_deref() == Some(name) {
                mutations = fields.iter().map(|f| f.name.clone()).collect();
            }
            if subscription_type.as_deref() == Some(name) {
                subscriptions = fields.iter().map(|f| f.name.clone()).collect();
            }

            types.push(GraphqlTypeSummary {
                kind,
                name: name.to_owned(),
                description,
                fields,
            });
        }
    }

    Ok(GraphqlSchemaSummary {
        query_type,
        mutation_type,
        subscription_type,
        queries,
        mutations,
        subscriptions,
        types,
    })
}

fn format_graphql_type_ref(type_obj: &serde_json::Value) -> Option<String> {
    let kind = type_obj.get("kind").and_then(serde_json::Value::as_str);
    let name = type_obj.get("name").and_then(serde_json::Value::as_str);
    match kind {
        Some("NON_NULL") => type_obj
            .get("ofType")
            .and_then(format_graphql_type_ref)
            .map(|inner| format!("{inner}!")),
        Some("LIST") => type_obj
            .get("ofType")
            .and_then(format_graphql_type_ref)
            .map(|inner| format!("[{inner}]")),
        _ => name.map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    use super::*;

    async fn spawn_graphql_server(response_json: String) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let _ = socket.read(&mut buf).await.unwrap();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });
        addr
    }

    #[tokio::test]
    async fn execute_graphql_parses_data_and_errors() {
        let payload = serde_json::json!({
            "data": { "user": { "id": "42", "name": "Ada" } },
            "errors": [
                {
                    "message": "partial field warning",
                    "locations": [{ "line": 2, "column": 5 }],
                    "path": ["user", "email"]
                }
            ]
        })
        .to_string();
        let addr = spawn_graphql_server(payload).await;
        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();

        let vars = serde_json::json!({ "id": "42" });
        let res = execute_graphql(
            &engine,
            &format!("http://{addr}/graphql"),
            "query GetUser($id: ID!) { user(id: $id) { id name } }",
            Some(&vars),
            Some("GetUser"),
            &[("X-Client".to_owned(), "radome".to_owned())],
        )
        .await
        .unwrap();

        assert_eq!(res.status, 200);
        assert_eq!(res.data.as_ref().unwrap()["user"]["name"], "Ada");
        assert_eq!(res.errors.len(), 1);
        assert_eq!(res.errors[0].message, "partial field warning");
        assert_eq!(res.errors[0].locations[0].line, 2);
        assert!(res.timing.total_ms >= 0.0);
    }

    #[tokio::test]
    async fn fetch_graphql_introspection_parses_schema_summary() {
        let payload = serde_json::json!({
            "data": {
                "__schema": {
                    "queryType": { "name": "Query" },
                    "mutationType": { "name": "Mutation" },
                    "subscriptionType": { "name": "Subscription" },
                    "types": [
                        { "kind": "OBJECT", "name": "__Schema", "description": "internal" },
                        {
                            "kind": "OBJECT",
                            "name": "Query",
                            "description": "Root queries",
                            "fields": [
                                {
                                    "name": "health",
                                    "description": "Health check",
                                    "type": { "kind": "NON_NULL", "name": null, "ofType": { "kind": "SCALAR", "name": "String" } }
                                },
                                {
                                    "name": "users",
                                    "type": { "kind": "LIST", "name": null, "ofType": { "kind": "OBJECT", "name": "User" } }
                                }
                            ]
                        },
                        {
                            "kind": "OBJECT",
                            "name": "Mutation",
                            "fields": [
                                { "name": "createUser", "type": { "kind": "OBJECT", "name": "User" } }
                            ]
                        },
                        {
                            "kind": "OBJECT",
                            "name": "Subscription",
                            "fields": [
                                { "name": "userCreated", "type": { "kind": "OBJECT", "name": "User" } }
                            ]
                        },
                        {
                            "kind": "OBJECT",
                            "name": "User",
                            "description": "User record",
                            "fields": [
                                { "name": "id", "type": { "kind": "SCALAR", "name": "ID" } }
                            ]
                        }
                    ]
                }
            }
        })
        .to_string();
        let addr = spawn_graphql_server(payload).await;
        let dir = tempfile::tempdir().unwrap();
        let engine = HttpEngine::new(dir.path().to_path_buf()).unwrap();

        let summary = fetch_graphql_introspection(&engine, &format!("http://{addr}/graphql"), &[])
            .await
            .unwrap();

        assert_eq!(summary.query_type.as_deref(), Some("Query"));
        assert_eq!(summary.mutation_type.as_deref(), Some("Mutation"));
        assert_eq!(summary.subscription_type.as_deref(), Some("Subscription"));
        assert_eq!(summary.queries, vec!["health", "users"]);
        assert_eq!(summary.mutations, vec!["createUser"]);
        assert_eq!(summary.subscriptions, vec!["userCreated"]);
        assert!(!summary.types.iter().any(|t| t.name.starts_with("__")));
        let query_ty = summary.types.iter().find(|t| t.name == "Query").unwrap();
        assert_eq!(query_ty.fields[0].type_name.as_deref(), Some("String!"));
        assert_eq!(query_ty.fields[1].type_name.as_deref(), Some("[User]"));
    }

    #[tokio::test]
    async fn execute_graphql_cleans_up_spilled_files_on_success_and_error() {
        let dir = tempfile::tempdir().unwrap();
        let spill_dir = dir.path().join("spill");
        std::fs::create_dir(&spill_dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&spill_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let engine = HttpEngine::with_threshold(spill_dir.clone(), 16).unwrap();

        // 1) Spilled valid GraphQL response cleans up its spill file.
        let ok_payload = serde_json::json!({
            "data": { "message": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }
        })
        .to_string();
        let addr_ok = spawn_graphql_server(ok_payload).await;
        let res = execute_graphql(
            &engine,
            &format!("http://{addr_ok}/graphql"),
            "query { message }",
            None,
            None,
            &[],
        )
        .await
        .unwrap();
        assert!(res.data.is_some());
        let leftover_ok: Vec<_> = std::fs::read_dir(&spill_dir).unwrap().collect();
        assert!(
            leftover_ok.is_empty(),
            "spilled GraphQL file must be removed after success"
        );

        // 2) Spilled invalid JSON response also cleans up its spill file.
        let bad_payload = "not-json-at-all-exceeding-the-sixteen-byte-spill-threshold".to_owned();
        let addr_bad = spawn_graphql_server(bad_payload).await;
        let err = execute_graphql(
            &engine,
            &format!("http://{addr_bad}/graphql"),
            "query { message }",
            None,
            None,
            &[],
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ProtocolError::Graphql(_)));
        let leftover_err: Vec<_> = std::fs::read_dir(&spill_dir).unwrap().collect();
        assert!(
            leftover_err.is_empty(),
            "spilled GraphQL file must be removed even on parse error"
        );
    }
}
