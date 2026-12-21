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
    AiSendArgsDto, AiSendResultDto, AppCoreState, CollectionNodeDto, CollectionRunReportDto,
    CookieEntryDto, EnvironmentFileDto, ExecuteHttpArgs, ExecutionSummaryDto, ExportWorkspaceDto,
    FolderAuthConfigDto, GitWorkspaceStatusDto, GraphQlRequestArgsDto, GraphQlSchemaSummaryDto,
    GrpcExecutionResultDto, GrpcReflectedServiceDto, GrpcRequestArgsDto, HeaderItemDto,
    ImportCollectionResultDto, McpServerConfigDto, McpToolCallResultDto, McpToolInfoDto,
    McpTrustStatusDto, MigrationApplyResult, MigrationPreviewDto, MockRouteConfigDto,
    MockServerStateDto, OAuth2FetchArgs, OAuth2TokenDto, OpenApiCollectionSyncDto,
    OpenApiLintIssueDto, PayloadUriError, ResolvedPreviewDto, RunCollectionOptionsDto,
    SaveFolderMetaArgsDto, SaveResponseExampleInputDto, SaveWorkspaceRequestSpecDto,
    ScriptExecutionReportDto, ScriptRunArgsDto, ScrubPreviewDto, SseEventItemDto,
    TeamBundleExportDto, TeamBundleImportResult, TeamPolicyDto, UpdateWorkspaceConfigArgsDto,
    VaultSecretEntryDto, VaultStatusDto, WorkspaceConfigDto, WorkspaceListDto, WsMessageItemDto,
    cleanup_stale_spill_files, default_global_env_path, default_workspace_registry_path,
    execute_grpc_request_standalone, generate_mock_routes_from_openapi_standalone,
    import_collection_standalone, lint_openapi_spec_standalone, parse_payload_uri,
    payload_security_headers_for_content_type, preview_migration_standalone,
    reflect_grpc_services_standalone, run_quickjs_script_standalone,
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
fn read_payload_raw_slice(
    state: State<'_, AppState>,
    execution_id: String,
    offset: u64,
    length: usize,
) -> Result<tauri::ipc::Response, String> {
    let bytes = state
        .0
        .read_raw_slice(&execution_id, offset, length)
        .map_err(PayloadUriError::into_message)?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn init_radome_workspace(
    state: State<'_, AppState>,
    path: String,
    name: String,
    template: Option<String>,
) -> Result<String, String> {
    state
        .0
        .init_workspace_with_template(path, &name, template.as_deref())
}

#[tauri::command]
fn update_workspace_config(
    state: State<'_, AppState>,
    name: Option<String>,
    ai_policy: Option<WorkspaceAiPolicy>,
    description: Option<String>,
) -> Result<WorkspaceConfigDto, String> {
    state
        .0
        .update_workspace_config(UpdateWorkspaceConfigArgsDto {
            name,
            ai_policy,
            description,
        })
}

#[tauri::command]
fn open_radome_workspace(
    state: State<'_, AppState>,
    path: String,
) -> Result<WorkspaceConfigDto, String> {
    state.0.open_workspace(path)
}

#[tauri::command]
fn list_workspaces(state: State<'_, AppState>) -> Result<WorkspaceListDto, String> {
    state.0.list_workspaces()
}

#[tauri::command]
fn remove_workspace_entry(
    state: State<'_, AppState>,
    path: String,
) -> Result<WorkspaceListDto, String> {
    state.0.remove_workspace_entry(&path)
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
async fn sse_connect(
    state: State<'_, AppState>,
    url: String,
) -> Result<Vec<SseEventItemDto>, String> {
    state.0.sse_connect(url).await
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
fn resolve_request_preview(
    state: State<'_, AppState>,
    url: String,
    headers: Option<Vec<(String, String)>>,
    env_name: Option<String>,
    env_overrides: Option<BTreeMap<String, String>>,
    folder_path: Option<String>,
    relative_path: Option<String>,
) -> Result<ResolvedPreviewDto, String> {
    let hdrs = headers.unwrap_or_default();
    state.0.resolve_request_preview_with_folder(
        &url,
        &hdrs,
        env_name.as_deref(),
        env_overrides.as_ref(),
        relative_path.as_deref().or(folder_path.as_deref()),
    )
}

#[tauri::command]
async fn oauth2_fetch_token(
    state: State<'_, AppState>,
    args: OAuth2FetchArgs,
) -> Result<OAuth2TokenDto, String> {
    state.0.oauth2_fetch_token(args).await
}

#[tauri::command]
fn vault_status(state: State<'_, AppState>) -> Result<VaultStatusDto, String> {
    state.0.vault_status()
}

#[tauri::command]
fn vault_unlock_or_init(
    state: State<'_, AppState>,
    passphrase: String,
) -> Result<VaultStatusDto, String> {
    state.0.vault_unlock_or_init(passphrase)
}

#[tauri::command]
fn vault_lock(state: State<'_, AppState>) -> Result<VaultStatusDto, String> {
    state.0.vault_lock()
}

#[tauri::command]
fn vault_rotate_passphrase(
    state: State<'_, AppState>,
    current_passphrase: String,
    new_passphrase: String,
) -> Result<VaultStatusDto, String> {
    state
        .0
        .vault_rotate_passphrase(current_passphrase, new_passphrase)
}

#[tauri::command]
fn get_team_policy(state: State<'_, AppState>) -> Result<TeamPolicyDto, String> {
    state.0.get_team_policy()
}

#[tauri::command]
fn save_team_policy(
    state: State<'_, AppState>,
    policy: TeamPolicyDto,
) -> Result<TeamPolicyDto, String> {
    state.0.save_team_policy(policy)
}

#[tauri::command]
fn export_team_bundle(
    state: State<'_, AppState>,
    include_encrypted_vault: Option<bool>,
) -> Result<TeamBundleExportDto, String> {
    state
        .0
        .export_team_bundle(include_encrypted_vault.unwrap_or(false))
}

#[tauri::command]
fn import_team_bundle(
    state: State<'_, AppState>,
    bundle_json: String,
    overwrite_existing: Option<bool>,
) -> Result<TeamBundleImportResult, String> {
    state
        .0
        .import_team_bundle(&bundle_json, overwrite_existing.unwrap_or(false))
}

#[tauri::command]
fn preview_migration(
    format: Option<String>,
    raw_content: String,
) -> Result<MigrationPreviewDto, String> {
    preview_migration_standalone(format.as_deref().unwrap_or("auto"), &raw_content)
}

#[tauri::command]
fn apply_migration(
    state: State<'_, AppState>,
    format: Option<String>,
    raw_content: String,
    store_secrets_in_vault: Option<bool>,
    target_folder: Option<String>,
) -> Result<MigrationApplyResult, String> {
    state.0.apply_migration(
        format.as_deref().unwrap_or("auto"),
        &raw_content,
        store_secrets_in_vault.unwrap_or(true),
        target_folder.as_deref(),
    )
}

#[tauri::command]
fn list_cookies(state: State<'_, AppState>) -> Result<Vec<CookieEntryDto>, String> {
    state.0.list_cookies()
}

#[tauri::command]
fn upsert_cookie(
    state: State<'_, AppState>,
    cookie: CookieEntryDto,
) -> Result<CookieEntryDto, String> {
    state.0.upsert_cookie(cookie)
}

#[tauri::command]
fn delete_cookie(
    state: State<'_, AppState>,
    domain: String,
    path: String,
    name: String,
) -> Result<(), String> {
    state.0.delete_cookie(&domain, &path, &name)
}

#[tauri::command]
fn clear_cookies(state: State<'_, AppState>) -> Result<(), String> {
    state.0.clear_cookies()
}

#[tauri::command]
fn list_environments(state: State<'_, AppState>) -> Result<Vec<EnvironmentFileDto>, String> {
    state.0.list_environments()
}

#[tauri::command]
fn save_environment(
    state: State<'_, AppState>,
    env: EnvironmentFileDto,
) -> Result<EnvironmentFileDto, String> {
    state.0.save_environment(env)
}

#[tauri::command]
fn delete_environment(state: State<'_, AppState>, name: String) -> Result<(), String> {
    state.0.delete_environment(&name)
}

#[tauri::command]
fn save_workspace_request(
    state: State<'_, AppState>,
    relative_path: String,
    spec: SaveWorkspaceRequestSpecDto,
) -> Result<CollectionNodeDto, String> {
    state.0.save_workspace_request(&relative_path, spec)
}

#[tauri::command]
fn delete_workspace_request(
    state: State<'_, AppState>,
    relative_path: String,
) -> Result<(), String> {
    state.0.delete_workspace_request(&relative_path)
}

#[tauri::command]
fn create_workspace_folder(
    state: State<'_, AppState>,
    relative_path: Option<String>,
    name: String,
) -> Result<CollectionNodeDto, String> {
    state
        .0
        .create_workspace_folder(relative_path.as_deref().unwrap_or(""), &name)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn run_collection(
    state: State<'_, AppState>,
    folder_path: Option<String>,
    env_name: Option<String>,
    stop_on_error: Option<bool>,
    iterations: Option<usize>,
    delay_ms: Option<u64>,
    data_csv: Option<String>,
    data_json: Option<String>,
) -> Result<CollectionRunReportDto, String> {
    state
        .0
        .run_collection_with_options(RunCollectionOptionsDto {
            folder_path,
            env_name,
            stop_on_error: stop_on_error.unwrap_or(false),
            iterations,
            delay_ms,
            data_csv,
            data_json,
        })
        .await
}

#[tauri::command]
fn move_workspace_node(
    state: State<'_, AppState>,
    source_path: String,
    target_folder_path: Option<String>,
) -> Result<CollectionNodeDto, String> {
    state
        .0
        .move_workspace_node(&source_path, target_folder_path.as_deref().unwrap_or(""))
}

#[tauri::command]
fn rename_workspace_node(
    state: State<'_, AppState>,
    relative_path: String,
    new_name: String,
) -> Result<CollectionNodeDto, String> {
    state.0.rename_workspace_node(&relative_path, &new_name)
}

#[tauri::command]
fn duplicate_workspace_request(
    state: State<'_, AppState>,
    relative_path: String,
) -> Result<CollectionNodeDto, String> {
    state.0.duplicate_workspace_request(&relative_path)
}

#[tauri::command]
fn delete_workspace_folder(
    state: State<'_, AppState>,
    relative_path: String,
) -> Result<(), String> {
    state.0.delete_workspace_folder(&relative_path)
}

#[tauri::command]
fn save_folder_meta(
    state: State<'_, AppState>,
    relative_path: String,
    name: Option<String>,
    headers: Option<Vec<HeaderItemDto>>,
    auth: Option<FolderAuthConfigDto>,
    variables: Option<BTreeMap<String, String>>,
) -> Result<CollectionNodeDto, String> {
    state.0.save_folder_meta(SaveFolderMetaArgsDto {
        relative_path,
        name,
        headers,
        auth,
        variables,
    })
}

#[tauri::command]
fn get_global_variables(state: State<'_, AppState>) -> Result<BTreeMap<String, String>, String> {
    state.0.get_global_variables()
}

#[tauri::command]
fn save_global_variables(
    state: State<'_, AppState>,
    variables: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    state.0.save_global_variables(variables)
}

#[tauri::command]
fn save_response_example(
    state: State<'_, AppState>,
    relative_path: String,
    example: SaveResponseExampleInputDto,
) -> Result<CollectionNodeDto, String> {
    state.0.save_response_example(&relative_path, example)
}

#[tauri::command]
fn delete_response_example(
    state: State<'_, AppState>,
    relative_path: String,
    example_id: String,
) -> Result<(), String> {
    state.0.delete_response_example(&relative_path, &example_id)
}

#[tauri::command]
async fn serve_examples_in_mock(
    state: State<'_, AppState>,
    port: Option<u16>,
) -> Result<MockServerStateDto, String> {
    state.0.serve_examples_in_mock(port).await
}

#[tauri::command]
fn export_workspace_collection(
    state: State<'_, AppState>,
    format: String,
    mask_secrets: Option<bool>,
) -> Result<ExportWorkspaceDto, String> {
    state
        .0
        .export_workspace_collection(&format, mask_secrets.unwrap_or(true))
}

#[tauri::command]
fn generate_collection_from_openapi(
    state: State<'_, AppState>,
    spec_yaml: String,
    target_folder: Option<String>,
) -> Result<OpenApiCollectionSyncDto, String> {
    state
        .0
        .generate_collection_from_openapi(&spec_yaml, target_folder.as_deref())
}

#[tauri::command]
fn generate_openapi_from_workspace(
    state: State<'_, AppState>,
    title: Option<String>,
    version: Option<String>,
) -> Result<String, String> {
    state
        .0
        .generate_openapi_from_workspace(title.as_deref(), version.as_deref())
}

#[tauri::command]
fn generate_mock_routes_from_openapi(spec_yaml: String) -> Result<Vec<MockRouteConfigDto>, String> {
    generate_mock_routes_from_openapi_standalone(&spec_yaml)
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
    for (name, value) in payload_security_headers_for_content_type(content_type) {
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
            let core = AppCoreState::new(http_engine);
            let _ = core.set_workspace_registry_path(default_workspace_registry_path());
            let _ = core.set_global_env_path(default_global_env_path());
            let _ = core.restore_last_workspace();
            app.manage(AppState(core));
            Ok(())
        })
        .register_uri_scheme_protocol("radome-payload", |ctx, request| {
            handle_payload_protocol(ctx.app_handle(), request)
        })
        .invoke_handler(tauri::generate_handler![
            execute_http_request,
            read_payload_lines,
            read_payload_raw_slice,
            init_radome_workspace,
            update_workspace_config,
            open_radome_workspace,
            list_workspaces,
            remove_workspace_entry,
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
            resolve_request_preview,
            oauth2_fetch_token,
            vault_status,
            vault_unlock_or_init,
            vault_lock,
            vault_rotate_passphrase,
            get_team_policy,
            save_team_policy,
            export_team_bundle,
            import_team_bundle,
            preview_migration,
            apply_migration,
            list_cookies,
            upsert_cookie,
            delete_cookie,
            clear_cookies,
            list_environments,
            save_environment,
            delete_environment,
            save_workspace_request,
            delete_workspace_request,
            create_workspace_folder,
            run_collection,
            move_workspace_node,
            rename_workspace_node,
            duplicate_workspace_request,
            delete_workspace_folder,
            save_folder_meta,
            get_global_variables,
            save_global_variables,
            save_response_example,
            delete_response_example,
            serve_examples_in_mock,
            export_workspace_collection,
            generate_collection_from_openapi,
            generate_openapi_from_workspace,
            generate_mock_routes_from_openapi,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        let mut stderr = std::io::stderr();
        let _ = writeln!(stderr, "radome desktop failed to start: {err}");
        std::process::exit(1);
    }
}
