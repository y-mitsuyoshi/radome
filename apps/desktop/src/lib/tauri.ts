import { invoke } from "@tauri-apps/api/core";
import { createMockIpc, type IpcBackend } from "./mockIpc";
import type {
  AiSendArgs,
  AiSendResult,
  CollectionNode,
  CollectionRunReportDto,
  CookieEntry,
  EnvironmentFileDto,
  ExecuteHttpArgs,
  ExecutionSummary,
  ExportWorkspaceDto,
  GitWorkspaceStatus,
  GraphQlRequestArgs,
  GraphQlSchemaSummary,
  GrpcExecutionResult,
  GrpcRequestArgs,
  ImportCollectionResult,
  ImportFormat,
  McpServerConfig,
  McpToolCallResult,
  McpToolInfo,
  McpTrustStatus,
  MigrationApplyResult,
  MigrationPreviewDto,
  MockRouteConfig,
  MockServerState,
  OAuth2FetchArgs,
  OAuth2TokenDto,
  OpenApiCollectionSyncDto,
  OpenApiLintIssue,
  ResolvedPreviewArgs,
  ResolvedPreviewDto,
  RunCollectionOptions,
  SaveFolderMetaArgs,
  SaveResponseExampleInput,
  SaveWorkspaceRequestSpec,
  ScriptExecutionReport,
  ScriptRunArgs,
  ScrubPreviewArgs,
  ScrubPreviewDto,
  SseEventItem,
  TeamBundleExportDto,
  TeamBundleImportResult,
  TeamPolicyDto,
  TimingBreakdown,
  UpdateWorkspaceConfigArgs,
  VaultSecretEntry,
  VaultStatusDto,
  WorkspaceConfigDto,
  WorkspaceEntryDto,
  WorkspaceExportFormat,
  WorkspaceListDto,
  WorkspaceTemplateKind,
  WsMessageItem,
} from "./types";

export type {
  AiSendArgs,
  AiSendResult,
  CollectionNode,
  CollectionRunReportDto,
  CookieEntry,
  EnvironmentFileDto,
  ExecuteHttpArgs,
  ExecutionSummary,
  ExportWorkspaceDto,
  GitWorkspaceStatus,
  GraphQlRequestArgs,
  GraphQlSchemaSummary,
  GrpcExecutionResult,
  GrpcRequestArgs,
  ImportCollectionResult,
  ImportFormat,
  McpServerConfig,
  McpToolCallResult,
  McpToolInfo,
  McpTrustStatus,
  MigrationApplyResult,
  MigrationPreviewDto,
  MockRouteConfig,
  MockServerState,
  OAuth2FetchArgs,
  OAuth2TokenDto,
  OpenApiCollectionSyncDto,
  OpenApiLintIssue,
  ResolvedPreviewArgs,
  ResolvedPreviewDto,
  RunCollectionOptions,
  SaveFolderMetaArgs,
  SaveResponseExampleInput,
  SaveWorkspaceRequestSpec,
  ScriptExecutionReport,
  ScriptRunArgs,
  ScrubPreviewArgs,
  ScrubPreviewDto,
  SseEventItem,
  TeamBundleExportDto,
  TeamBundleImportResult,
  TeamPolicyDto,
  TimingBreakdown,
  UpdateWorkspaceConfigArgs,
  VaultSecretEntry,
  VaultStatusDto,
  WorkspaceConfigDto,
  WorkspaceEntryDto,
  WorkspaceExportFormat,
  WorkspaceListDto,
  WorkspaceTemplateKind,
  WsMessageItem,
};

type TauriWindow = Window & {
  __TAURI_INTERNALS__?: unknown;
  __TAURI__?: unknown;
};

/** Returns true when running inside a Tauri webview (v2 runtime globals present). */
export function isTauriRuntime(): boolean {
  if (typeof window === "undefined") {
    return false;
  }
  const candidate = window as unknown as TauriWindow;
  return (
    candidate.__TAURI_INTERNALS__ !== undefined || candidate.__TAURI__ !== undefined
  );
}

/**
 * Mock IPC is only allowed for dev browser runs without a Tauri runtime.
 * `mockFlag` (VITE_RADOME_MOCK) can force it off with "0"/"false"/"no"/"off".
 */
export function shouldUseMockIpc(
  env: { dev: boolean; mockFlag?: string },
  hasTauri: boolean,
): boolean {
  if (!env.dev || hasTauri) {
    return false;
  }
  const flag = (env.mockFlag ?? "").trim().toLowerCase();
  if (flag === "0" || flag === "false" || flag === "no" || flag === "off") {
    return false;
  }
  return true;
}

function isArrayBufferValue(raw: unknown): raw is ArrayBuffer {
  return (
    raw instanceof ArrayBuffer ||
    Object.prototype.toString.call(raw) === "[object ArrayBuffer]"
  );
}

/**
 * Converts raw payload bytes returned by Tauri IPC into a Uint8Array,
 * accepting ArrayBuffer, TypedArray/DataView views, and number[].
 */
export function decodePayloadBytes(raw: unknown): Uint8Array {
  if (isArrayBufferValue(raw)) {
    return new Uint8Array(raw);
  }
  if (ArrayBuffer.isView(raw)) {
    return new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength);
  }
  if (Array.isArray(raw)) {
    if (!raw.every((byte) => typeof byte === "number")) {
      throw new TypeError("decodePayloadBytes: expected an array of byte numbers");
    }
    return new Uint8Array(raw);
  }
  throw new TypeError("decodePayloadBytes: unsupported payload representation");
}

/**
 * Decodes raw payload bytes returned by Tauri IPC, accepting ArrayBuffer,
 * TypedArray/DataView views (respecting byteOffset/byteLength) and number[].
 */
export function decodePayloadText(raw: unknown): string {
  return new TextDecoder("utf-8").decode(decodePayloadBytes(raw));
}

let mockBackend: IpcBackend | null = null;

function getMockBackend(): IpcBackend {
  if (mockBackend === null) {
    mockBackend = createMockIpc();
  }
  return mockBackend;
}

function isDevMockActive(): boolean {
  return (
    import.meta.env.DEV &&
    shouldUseMockIpc(
      { dev: true, mockFlag: import.meta.env.VITE_RADOME_MOCK },
      isTauriRuntime(),
    )
  );
}

export async function executeHttpRequest(args: ExecuteHttpArgs): Promise<ExecutionSummary> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().execute(args);
  }
  return invoke<ExecutionSummary>("execute_http_request", { args });
}

export async function fetchPayloadLines(
  executionId: string,
  startLine: number,
  count: number,
): Promise<string> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().fetchLines(executionId, startLine, count);
  }
  const raw: unknown = await invoke<unknown>("read_payload_lines", {
    executionId,
    startLine,
    count,
  });
  return decodePayloadText(raw);
}

export async function readPayloadRawSlice(
  executionId: string,
  offset = 0,
  length = 65536,
): Promise<Uint8Array> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().readPayloadRawSlice(executionId, offset, length);
  }
  const raw: unknown = await invoke<unknown>("read_payload_raw_slice", {
    executionId,
    offset,
    length,
  });
  return decodePayloadBytes(raw);
}

export async function initRadomeWorkspace(
  path: string,
  name: string,
  template?: WorkspaceTemplateKind,
): Promise<WorkspaceConfigDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().initWorkspace(path, name, template);
  }
  const payload = template ? { path, name, template } : { path, name };
  const raw = await invoke<string>("init_radome_workspace", payload);
  return JSON.parse(raw) as WorkspaceConfigDto;
}

export async function updateWorkspaceConfig(
  args: UpdateWorkspaceConfigArgs,
): Promise<WorkspaceConfigDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().updateWorkspaceConfig(args);
  }
  return invoke<WorkspaceConfigDto>("update_workspace_config", { ...args });
}

export async function openRadomeWorkspace(path: string): Promise<WorkspaceConfigDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().openWorkspace(path);
  }
  return invoke<WorkspaceConfigDto>("open_radome_workspace", { path });
}

export async function listWorkspaces(): Promise<WorkspaceListDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().listWorkspaces();
  }
  return invoke<WorkspaceListDto>("list_workspaces");
}

export async function removeWorkspaceEntry(path: string): Promise<WorkspaceListDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().removeWorkspaceEntry(path);
  }
  return invoke<WorkspaceListDto>("remove_workspace_entry", { path });
}

export async function pickWorkspaceDirectory(): Promise<string | null> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return null;
  }
  try {
    const res = await invoke<string | string[] | null>("plugin:dialog|open", {
      options: {
        directory: true,
        multiple: false,
        title: "Select workspace folder",
      },
    });
    return typeof res === "string" ? res : Array.isArray(res) ? (res[0] ?? null) : null;
  } catch {
    return null;
  }
}

export async function listWorkspaceTree(): Promise<CollectionNode[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().listWorkspaceTree();
  }
  return invoke<CollectionNode[]>("list_workspace_tree");
}

export async function listVaultSecrets(): Promise<VaultSecretEntry[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().listVaultSecrets();
  }
  return invoke<VaultSecretEntry[]>("list_vault_secrets");
}

export async function setVaultSecret(
  name: string,
  value: string,
): Promise<VaultSecretEntry> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().setVaultSecret(name, value);
  }
  return invoke<VaultSecretEntry>("set_vault_secret", { name, value });
}

export async function revealVaultSecret(name: string): Promise<string> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().revealVaultSecret(name);
  }
  return invoke<string>("reveal_vault_secret", { name });
}

export async function deleteVaultSecret(name: string): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().deleteVaultSecret(name);
  }
  return invoke<void>("delete_vault_secret", { name });
}

export async function executeGraphQlRequest(
  args: GraphQlRequestArgs,
): Promise<ExecutionSummary> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().executeGraphQl(args);
  }
  return invoke<ExecutionSummary>("execute_graphql_request", { args });
}

export async function introspectGraphQlSchema(
  endpoint: string,
): Promise<GraphQlSchemaSummary> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().introspectGraphQl(endpoint);
  }
  return invoke<GraphQlSchemaSummary>("introspect_graphql_schema", { endpoint });
}

export async function executeGrpcRequest(
  args: GrpcRequestArgs,
): Promise<GrpcExecutionResult> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().executeGrpc(args);
  }
  return invoke<GrpcExecutionResult>("execute_grpc_request", { args });
}

export async function reflectGrpcServices(
  endpoint: string,
): Promise<Array<{ service: string; methods: string[] }>> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().reflectGrpcServices(endpoint);
  }
  return invoke<Array<{ service: string; methods: string[] }>>("reflect_grpc_services", {
    endpoint,
  });
}

export async function wsConnect(url: string): Promise<WsMessageItem> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().wsConnect(url);
  }
  return invoke<WsMessageItem>("ws_connect", { url });
}

export async function wsSend(
  payload: string,
  format: "text" | "binary",
): Promise<WsMessageItem[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().wsSend(payload, format);
  }
  return invoke<WsMessageItem[]>("ws_send", { payload, format });
}

export async function sseConnect(url: string): Promise<SseEventItem[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().sseConnect(url);
  }
  return invoke<SseEventItem[]>("sse_connect", { url });
}

export async function mcpCheckTrust(config: McpServerConfig): Promise<McpTrustStatus> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().mcpCheckTrust(config);
  }
  return invoke<McpTrustStatus>("mcp_check_trust", { config });
}

export async function mcpApproveCommand(commandSha256: string): Promise<McpTrustStatus> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().mcpApproveCommand(commandSha256);
  }
  return invoke<McpTrustStatus>("mcp_approve_command", { commandSha256 });
}

export async function mcpListTools(config: McpServerConfig): Promise<McpToolInfo[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().mcpListTools(config);
  }
  return invoke<McpToolInfo[]>("mcp_list_tools", { config });
}

export async function mcpCallTool(
  config: McpServerConfig,
  toolName: string,
  argsJson: string,
): Promise<McpToolCallResult> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().mcpCallTool(config, toolName, argsJson);
  }
  return invoke<McpToolCallResult>("mcp_call_tool", { config, toolName, argsJson });
}

export async function runQuickJsScript(
  args: ScriptRunArgs,
): Promise<ScriptExecutionReport> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().runQuickJsScript(args);
  }
  return invoke<ScriptExecutionReport>("run_quickjs_script", { args });
}

export async function importCollection(
  format: ImportFormat,
  rawContent: string,
): Promise<ImportCollectionResult> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().importCollection(format, rawContent);
  }
  return invoke<ImportCollectionResult>("import_collection", { format, rawContent });
}

export async function lintOpenApiSpec(specYaml: string): Promise<OpenApiLintIssue[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().lintOpenApi(specYaml);
  }
  return invoke<OpenApiLintIssue[]>("lint_openapi_spec", { specYaml });
}

export async function startMockServer(
  port: number,
  routes: MockRouteConfig[],
): Promise<MockServerState> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().startMockServer(port, routes);
  }
  return invoke<MockServerState>("start_mock_server", { port, routes });
}

export async function stopMockServer(): Promise<MockServerState> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().stopMockServer();
  }
  return invoke<MockServerState>("stop_mock_server");
}

export async function gitWorkspaceStatus(): Promise<GitWorkspaceStatus> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().gitWorkspaceStatus();
  }
  return invoke<GitWorkspaceStatus>("git_workspace_status");
}

export async function previewAiScrub(args: ScrubPreviewArgs): Promise<ScrubPreviewDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().previewAiScrub(args);
  }
  return invoke<ScrubPreviewDto>("preview_ai_scrub", {
    policy: args.policy,
    endpoint: args.endpoint,
    model: args.model,
    rawPrompt: args.rawPrompt,
  });
}

export async function sendScrubbedAiPrompt(args: AiSendArgs): Promise<AiSendResult> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().sendScrubbedAiPrompt(args);
  }
  return invoke<AiSendResult>("send_scrubbed_ai_prompt", { args });
}

export async function resolveRequestPreview(
  args: ResolvedPreviewArgs,
): Promise<ResolvedPreviewDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().resolveRequestPreview(args);
  }
  return invoke<ResolvedPreviewDto>("resolve_request_preview", {
    url: args.url,
    headers: args.headers,
    envName: args.envName,
    envOverrides: args.envOverrides,
    folderPath: args.folderPath,
    relativePath: args.relativePath,
  });
}

export async function oauth2FetchToken(args: OAuth2FetchArgs): Promise<OAuth2TokenDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().oauth2FetchToken(args);
  }
  return invoke<OAuth2TokenDto>("oauth2_fetch_token", { args });
}

export async function getVaultStatus(): Promise<VaultStatusDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().vaultStatus();
  }
  return invoke<VaultStatusDto>("vault_status");
}

export async function vaultUnlockOrInit(passphrase: string): Promise<VaultStatusDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().vaultUnlockOrInit(passphrase);
  }
  return invoke<VaultStatusDto>("vault_unlock_or_init", { passphrase });
}

export async function vaultLock(): Promise<VaultStatusDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().vaultLock();
  }
  return invoke<VaultStatusDto>("vault_lock");
}

export async function vaultRotatePassphrase(
  currentPassphrase: string,
  newPassphrase: string,
): Promise<VaultStatusDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().vaultRotatePassphrase(currentPassphrase, newPassphrase);
  }
  return invoke<VaultStatusDto>("vault_rotate_passphrase", {
    currentPassphrase,
    newPassphrase,
  });
}

export async function getTeamPolicy(): Promise<TeamPolicyDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().getTeamPolicy();
  }
  return invoke<TeamPolicyDto>("get_team_policy");
}

export async function saveTeamPolicy(policy: TeamPolicyDto): Promise<TeamPolicyDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().saveTeamPolicy(policy);
  }
  return invoke<TeamPolicyDto>("save_team_policy", { policy });
}

export async function exportTeamBundle(
  includeEncryptedVault: boolean,
): Promise<TeamBundleExportDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().exportTeamBundle(includeEncryptedVault);
  }
  return invoke<TeamBundleExportDto>("export_team_bundle", { includeEncryptedVault });
}

export async function importTeamBundle(
  bundleJson: string,
  overwriteExisting: boolean,
): Promise<TeamBundleImportResult> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().importTeamBundle(bundleJson, overwriteExisting);
  }
  return invoke<TeamBundleImportResult>("import_team_bundle", {
    bundleJson,
    overwriteExisting,
  });
}

export async function previewMigration(
  format: ImportFormat,
  rawContent: string,
): Promise<MigrationPreviewDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().previewMigration(format, rawContent);
  }
  return invoke<MigrationPreviewDto>("preview_migration", { format, rawContent });
}

export async function applyMigration(
  format: ImportFormat,
  rawContent: string,
  storeSecretsInVault: boolean,
  targetFolder?: string,
): Promise<MigrationApplyResult> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().applyMigration(format, rawContent, storeSecretsInVault, targetFolder);
  }
  return invoke<MigrationApplyResult>("apply_migration", {
    format,
    rawContent,
    storeSecretsInVault,
    targetFolder: targetFolder ?? null,
  });
}

export async function listCookies(): Promise<CookieEntry[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().listCookies();
  }
  return invoke<CookieEntry[]>("list_cookies");
}

export async function upsertCookie(cookie: CookieEntry): Promise<CookieEntry> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().upsertCookie(cookie);
  }
  return invoke<CookieEntry>("upsert_cookie", { cookie });
}

export async function deleteCookie(cookie: Pick<CookieEntry, "id" | "domain" | "path" | "name">): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().deleteCookie(cookie);
  }
  return invoke<void>("delete_cookie", {
    domain: cookie.domain,
    path: cookie.path,
    name: cookie.name,
  });
}

export async function clearCookies(): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().clearCookies();
  }
  return invoke<void>("clear_cookies");
}

export async function listEnvironments(): Promise<EnvironmentFileDto[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().listEnvironments();
  }
  return invoke<EnvironmentFileDto[]>("list_environments");
}

export async function saveEnvironment(env: EnvironmentFileDto): Promise<EnvironmentFileDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().saveEnvironment(env);
  }
  return invoke<EnvironmentFileDto>("save_environment", { env });
}

export async function deleteEnvironment(name: string): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().deleteEnvironment(name);
  }
  return invoke<void>("delete_environment", { name });
}

export async function saveWorkspaceRequest(
  relativePath: string,
  spec: SaveWorkspaceRequestSpec,
): Promise<CollectionNode> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().saveWorkspaceRequest(relativePath, spec);
  }
  return invoke<CollectionNode>("save_workspace_request", { relativePath, spec });
}

export async function deleteWorkspaceRequest(relativePath: string): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().deleteWorkspaceRequest(relativePath);
  }
  return invoke<void>("delete_workspace_request", { relativePath });
}

export async function createWorkspaceFolder(
  relativePath: string,
  name: string,
): Promise<CollectionNode> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().createWorkspaceFolder(relativePath, name);
  }
  return invoke<CollectionNode>("create_workspace_folder", { relativePath, name });
}

export async function runCollection(
  folderPath: string,
  envName: string,
  stopOnError = false,
  options?: RunCollectionOptions,
): Promise<CollectionRunReportDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().runCollection(folderPath, envName, stopOnError, options);
  }
  return invoke<CollectionRunReportDto>("run_collection", {
    folderPath,
    envName,
    stopOnError,
    iterations: options?.iterations,
    delayMs: options?.delayMs,
    dataCsv: options?.dataCsv,
    dataJson: options?.dataJson,
  });
}

export async function moveWorkspaceNode(
  sourcePath: string,
  targetFolderPath: string,
): Promise<CollectionNode> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().moveWorkspaceNode(sourcePath, targetFolderPath);
  }
  return invoke<CollectionNode>("move_workspace_node", { sourcePath, targetFolderPath });
}

export async function renameWorkspaceNode(
  relativePath: string,
  newName: string,
): Promise<CollectionNode> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().renameWorkspaceNode(relativePath, newName);
  }
  return invoke<CollectionNode>("rename_workspace_node", { relativePath, newName });
}

export async function duplicateWorkspaceRequest(relativePath: string): Promise<CollectionNode> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().duplicateWorkspaceRequest(relativePath);
  }
  return invoke<CollectionNode>("duplicate_workspace_request", { relativePath });
}

export async function deleteWorkspaceFolder(relativePath: string): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().deleteWorkspaceFolder(relativePath);
  }
  return invoke<void>("delete_workspace_folder", { relativePath });
}

export async function saveFolderMeta(args: SaveFolderMetaArgs): Promise<CollectionNode> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().saveFolderMeta(args);
  }
  return invoke<CollectionNode>("save_folder_meta", { ...args });
}

export async function getGlobalVariables(): Promise<Record<string, string>> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().getGlobalVariables();
  }
  return invoke<Record<string, string>>("get_global_variables");
}

export async function saveGlobalVariables(
  variables: Record<string, string>,
): Promise<Record<string, string>> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().saveGlobalVariables(variables);
  }
  return invoke<Record<string, string>>("save_global_variables", { variables });
}

export async function saveResponseExample(
  relativePath: string,
  example: SaveResponseExampleInput,
): Promise<CollectionNode> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().saveResponseExample(relativePath, example);
  }
  return invoke<CollectionNode>("save_response_example", { relativePath, example });
}

export async function deleteResponseExample(
  relativePath: string,
  exampleId: string,
): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().deleteResponseExample(relativePath, exampleId);
  }
  return invoke<void>("delete_response_example", { relativePath, exampleId });
}

export async function serveExamplesInMock(port?: number): Promise<MockServerState> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().serveExamplesInMock(port);
  }
  return invoke<MockServerState>("serve_examples_in_mock", port !== undefined ? { port } : {});
}

export async function exportWorkspaceCollection(
  format: WorkspaceExportFormat,
  maskSecrets = true,
): Promise<ExportWorkspaceDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().exportWorkspaceCollection(format, maskSecrets);
  }
  return invoke<ExportWorkspaceDto>("export_workspace_collection", { format, maskSecrets });
}

export async function generateCollectionFromOpenApi(
  specYaml: string,
  targetFolder?: string,
): Promise<OpenApiCollectionSyncDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().generateCollectionFromOpenApi(specYaml, targetFolder);
  }
  return invoke<OpenApiCollectionSyncDto>("generate_collection_from_openapi", {
    specYaml,
    targetFolder,
  });
}

export async function generateOpenApiFromWorkspace(
  title?: string,
  version?: string,
): Promise<string> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().generateOpenApiFromWorkspace(title, version);
  }
  return invoke<string>("generate_openapi_from_workspace", { title, version });
}

export async function generateMockRoutesFromOpenApi(
  specYaml: string,
): Promise<MockRouteConfig[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().generateMockRoutesFromOpenApi(specYaml);
  }
  return invoke<MockRouteConfig[]>("generate_mock_routes_from_openapi", { specYaml });
}
