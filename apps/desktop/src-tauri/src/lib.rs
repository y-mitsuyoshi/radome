//! Tauri v2 desktop backend for Radome.
//!
//! Enforces strict IPC boundaries: response bodies larger than 256 KiB are never
//! serialized as JSON strings over standard `invoke`. Instead, metadata is returned
//! immediately and line ranges or raw media payloads are streamed on demand via
//! `tauri::ipc::Response` or the custom `radome-payload://` URI protocol.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::PathBuf;

use radome_app_core::{
    AiSendArgsDto, AiSendResultDto, AppCoreState, CollectionNodeDto, EnvironmentDto,
    ExecuteHttpArgs, ExecutionSummaryDto, ExportTeamBundleArgs, GitWorkspaceStatusDto,
    GraphQlRequestArgsDto, GraphQlSchemaSummaryDto, GrpcExecutionResultDto,
    GrpcReflectedServiceDto, GrpcRequestArgsDto, ImportCollectionResultDto, ImportTeamBundleArgs,
    McpServerConfigDto, McpToolCallResultDto, McpToolInfoDto, McpTrustStatusDto,
    MockRouteConfigDto, MockServerStateDto, OpenApiLintIssueDto, PAYLOAD_SECURITY_HEADERS,
    PayloadUriError, ScriptExecutionReportDto, ScriptRunArgsDto, ScrubPreviewDto, SseEventItemDto,
    TeamBundleSummaryDto, TeamVaultStatusDto, VaultSecretEntryDto, WorkspaceConfigDto,
    WorkspaceEnvironmentsDto, WsMessageItemDto, cleanup_stale_spill_files,
    execute_grpc_request_standalone, import_collection_standalone, lint_openapi_spec_standalone,
    parse_payload_uri, reflect_grpc_services_standalone, run_quickjs_script_standalone,
    sse_connect_standalone,
};
use radome_core::WorkspaceAiPolicy;
use radome_protocols::HttpEngine;
use tauri::{Manager as _, State};

struct AppState(AppCoreState);

#[tauri::command]
async fn execute_http_request(
    state: State<'_, AppState>,
    args: ExecuteHttpArgs,
) -> Result<ExecutionSummaryDto, String> {
    state.0.execute_http_request(args).await
}

#[tauri::command]
fn read_payload_lines(
    state: State<'_, AppState>,
    execution_id: String,
    start_line: usize,
    count: usize,
) -> Result<tauri::ipc::Response, String> {
    let bytes = state
        .0
        .read_lines(&execution_id, start_line, count)
        .map_err(PayloadUriError::into_message)?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn init_radome_workspace(
    state: State<'_, AppState>,
    path: String,
    name: String,
) -> Result<String, String> {
    state.0.init_workspace(path, &name)
}

#[tauri::command]
fn open_radome_workspace(
    state: State<'_, AppState>,
    path: String,
) -> Result<WorkspaceConfigDto, String> {
    state.0.open_workspace(path)
}

#[tauri::command]
fn list_workspace_tree(state: State<'_, AppState>) -> Result<Vec<CollectionNodeDto>, String> {
    state.0.list_workspace_tree()
}

#[tauri::command]
fn list_vault_secrets(state: State<'_, AppState>) -> Result<Vec<VaultSecretEntryDto>, String> {
    state.0.list_vault_secrets()
}

#[tauri::command]
fn set_vault_secret(
    state: State<'_, AppState>,
    name: String,
    value: String,
) -> Result<VaultSecretEntryDto, String> {
    state.0.set_vault_secret(&name, value)
}

#[tauri::command]
fn reveal_vault_secret(state: State<'_, AppState>, name: String) -> Result<String, String> {
    state.0.reveal_vault_secret(&name)
}

#[tauri::command]
fn delete_vault_secret(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.0.delete_vault_secret(&name)
}

#[tauri::command]
async fn execute_graphql_request(
    state: State<'_, AppState>,
    args: GraphQlRequestArgsDto,
) -> Result<ExecutionSummaryDto, String> {
    state.0.execute_graphql_request(args).await
}

#[tauri::command]
async fn introspect_graphql_schema(
    state: State<'_, AppState>,
    endpoint: String,
) -> Result<GraphQlSchemaSummaryDto, String> {
    state.0.introspect_graphql_schema(endpoint).await
}

#[tauri::command]
async fn execute_grpc_request(args: GrpcRequestArgsDto) -> Result<GrpcExecutionResultDto, String> {
    execute_grpc_request_standalone(args).await
}

#[tauri::command]
fn reflect_grpc_services(endpoint: String) -> Result<Vec<GrpcReflectedServiceDto>, String> {
    reflect_grpc_services_standalone(&endpoint)
}

#[tauri::command]
async fn ws_connect(state: State<'_, AppState>, url: String) -> Result<WsMessageItemDto, String> {
    state.0.ws_connect(url).await
}

#[tauri::command]
async fn ws_send(
    state: State<'_, AppState>,
    payload: String,
    format: String,
) -> Result<Vec<WsMessageItemDto>, String> {
    state.0.ws_send(payload, format).await
}

#[tauri::command]
async fn sse_connect(url: String) -> Result<Vec<SseEventItemDto>, String> {
    sse_connect_standalone(url).await
}

#[tauri::command]
fn mcp_check_trust(
    state: State<'_, AppState>,
    config: McpServerConfigDto,
) -> Result<McpTrustStatusDto, String> {
    state.0.mcp_check_trust(config)
}

#[tauri::command]
fn mcp_approve_command(
    state: State<'_, AppState>,
    command_sha256: String,
) -> Result<McpTrustStatusDto, String> {
    state.0.mcp_approve_command(&command_sha256)
}

#[tauri::command]
async fn mcp_list_tools(
    state: State<'_, AppState>,
    config: McpServerConfigDto,
) -> Result<Vec<McpToolInfoDto>, String> {
    state.0.mcp_list_tools(config).await
}

#[tauri::command]
async fn mcp_call_tool(
    state: State<'_, AppState>,
    config: McpServerConfigDto,
    tool_name: String,
    args_json: String,
) -> Result<McpToolCallResultDto, String> {
    state.0.mcp_call_tool(config, tool_name, args_json).await
}

#[tauri::command]
async fn run_quickjs_script(args: ScriptRunArgsDto) -> Result<ScriptExecutionReportDto, String> {
    run_quickjs_script_standalone(args).await
}

#[tauri::command]
fn import_collection(
    format: String,
    raw_content: String,
) -> Result<ImportCollectionResultDto, String> {
    import_collection_standalone(format, &raw_content)
}

#[tauri::command]
fn lint_openapi_spec(spec_yaml: String) -> Result<Vec<OpenApiLintIssueDto>, String> {
    lint_openapi_spec_standalone(&spec_yaml)
}

#[tauri::command]
async fn start_mock_server(
    state: State<'_, AppState>,
    port: u16,
    routes: Vec<MockRouteConfigDto>,
) -> Result<MockServerStateDto, String> {
    state.0.start_mock_server(port, routes).await
}

#[tauri::command]
async fn stop_mock_server(state: State<'_, AppState>) -> Result<MockServerStateDto, String> {
    state.0.stop_mock_server().await
}

#[tauri::command]
async fn git_workspace_status(state: State<'_, AppState>) -> Result<GitWorkspaceStatusDto, String> {
    state.0.git_workspace_status().await
}

#[tauri::command]
fn preview_ai_scrub(
    state: State<'_, AppState>,
    policy: WorkspaceAiPolicy,
    endpoint: String,
    model: String,
    raw_prompt: String,
) -> Result<ScrubPreviewDto, String> {
    state
        .0
        .preview_ai_scrub(policy, &endpoint, model, &raw_prompt)
}

#[tauri::command]
async fn send_scrubbed_ai_prompt(
    state: State<'_, AppState>,
    args: AiSendArgsDto,
) -> Result<AiSendResultDto, String> {
    state.0.send_scrubbed_ai_prompt(args).await
}

#[tauri::command]
fn load_workspace_environments(
    state: State<'_, AppState>,
) -> Result<WorkspaceEnvironmentsDto, String> {
    state.0.load_workspace_environments()
}

#[tauri::command]
fn save_workspace_environment(
    state: State<'_, AppState>,
    name: String,
    variables: BTreeMap<String, String>,
) -> Result<EnvironmentDto, String> {
    state.0.save_workspace_environment(&name, variables)
}

#[tauri::command]
fn set_active_environment(
    state: State<'_, AppState>,
    name: String,
) -> Result<WorkspaceEnvironmentsDto, String> {
    state.0.set_active_environment(&name)
}

#[tauri::command]
fn team_vault_status(state: State<'_, AppState>) -> Result<TeamVaultStatusDto, String> {
    state.0.team_vault_status()
}

#[tauri::command]
fn team_vault_create(
    state: State<'_, AppState>,
    passphrase: String,
) -> Result<TeamVaultStatusDto, String> {
    state.0.team_vault_create(passphrase)
}

#[tauri::command]
fn team_vault_unlock(
    state: State<'_, AppState>,
    passphrase: String,
) -> Result<TeamVaultStatusDto, String> {
    state.0.team_vault_unlock(passphrase)
}

#[tauri::command]
fn team_vault_lock(state: State<'_, AppState>) -> Result<TeamVaultStatusDto, String> {
    state.0.team_vault_lock()
}

#[tauri::command]
fn team_vault_list(state: State<'_, AppState>) -> Result<Vec<VaultSecretEntryDto>, String> {
    state.0.team_vault_list()
}

#[tauri::command]
fn team_vault_set_secret(
    state: State<'_, AppState>,
    name: String,
    value: String,
) -> Result<VaultSecretEntryDto, String> {
    state.0.team_vault_set_secret(&name, value)
}

#[tauri::command]
fn team_vault_delete_secret(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.0.team_vault_delete_secret(&name)
}

#[tauri::command]
fn export_team_bundle(
    state: State<'_, AppState>,
    args: ExportTeamBundleArgs,
) -> Result<TeamBundleSummaryDto, String> {
    state.0.export_team_bundle(args)
}

#[tauri::command]
fn import_team_bundle(
    state: State<'_, AppState>,
    args: ImportTeamBundleArgs,
) -> Result<TeamBundleSummaryDto, String> {
    state.0.import_team_bundle(args)
}

fn handle_payload_protocol(
    app: &tauri::AppHandle,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let uri = request.uri().to_string();
    match handle_payload_request(app, &uri) {
        Ok((bytes, content_type)) => payload_response(200, &content_type, bytes),
        Err(err) => {
            let status = err.status();
            error_response(status, &err.into_message())
        }
    }
}

fn handle_payload_request(
    app: &tauri::AppHandle,
    uri: &str,
) -> Result<(Vec<u8>, String), PayloadUriError> {
    let range = parse_payload_uri(uri)?;
    let state = app.state::<AppState>();
    if range.raw {
        state.0.read_raw_payload(&range.execution_id)
    } else {
        let bytes = state
            .0
            .read_lines(&range.execution_id, range.start_line, range.count)?;
        Ok((bytes, "text/plain; charset=utf-8".to_owned()))
    }
}

fn payload_response(
    status: u16,
    content_type: &str,
    body: Vec<u8>,
) -> tauri::http::Response<Vec<u8>> {
    let mut builder = tauri::http::Response::builder()
        .status(status)
        .header("content-type", content_type);
    for (name, value) in PAYLOAD_SECURITY_HEADERS {
        builder = builder.header(name, value);
    }
    builder
        .body(body)
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

fn error_response(status: u16, message: &str) -> tauri::http::Response<Vec<u8>> {
    payload_response(
        status,
        "text/plain; charset=utf-8",
        message.as_bytes().to_vec(),
    )
}

fn spill_dir_for(app: &tauri::App) -> PathBuf {
    let base_dir = app.path().app_cache_dir().unwrap_or_else(|_| {
        std::env::temp_dir().join(format!("radome-desktop-{}", std::process::id()))
    });
    base_dir.join("payload-spill")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let spill_dir = spill_dir_for(app);
            cleanup_stale_spill_files(&spill_dir);
            let http_engine = HttpEngine::new(spill_dir)
                .map_err(|err| format!("failed to initialize payload spill directory: {err}"))?;
            app.manage(AppState(AppCoreState::new(http_engine)));
            Ok(())
        })
        .register_uri_scheme_protocol("radome-payload", |ctx, request| {
            handle_payload_protocol(ctx.app_handle(), request)
        })
        .invoke_handler(tauri::generate_handler![
            execute_http_request,
            read_payload_lines,
            init_radome_workspace,
            open_radome_workspace,
            list_workspace_tree,
            list_vault_secrets,
            set_vault_secret,
            reveal_vault_secret,
            delete_vault_secret,
            execute_graphql_request,
            introspect_graphql_schema,
            execute_grpc_request,
            reflect_grpc_services,
            ws_connect,
            ws_send,
            sse_connect,
            mcp_check_trust,
            mcp_approve_command,
            mcp_list_tools,
            mcp_call_tool,
            run_quickjs_script,
            import_collection,
            lint_openapi_spec,
            start_mock_server,
            stop_mock_server,
            git_workspace_status,
            preview_ai_scrub,
            send_scrubbed_ai_prompt,
            load_workspace_environments,
            save_workspace_environment,
            set_active_environment,
            team_vault_status,
            team_vault_create,
            team_vault_unlock,
            team_vault_lock,
            team_vault_list,
            team_vault_set_secret,
            team_vault_delete_secret,
            export_team_bundle,
            import_team_bundle,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        let mut stderr = std::io::stderr();
        let _ = writeln!(stderr, "radome desktop failed to start: {err}");
        std::process::exit(1);
    }
}
