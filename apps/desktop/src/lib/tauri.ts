import { invoke } from "@tauri-apps/api/core";
import { createMockIpc, type IpcBackend } from "./mockIpc";
import type {
  AiSendArgs,
  AiSendResult,
  CollectionNode,
  EnvironmentDto,
  ExecuteHttpArgs,
  ExecutionSummary,
  ExportTeamBundleArgs,
  GitWorkspaceStatus,
  GraphQlRequestArgs,
  GraphQlSchemaSummary,
  GrpcExecutionResult,
  GrpcRequestArgs,
  ImportCollectionResult,
  ImportFormat,
  ImportTeamBundleArgs,
  McpServerConfig,
  McpToolCallResult,
  McpToolInfo,
  McpTrustStatus,
  MockRouteConfig,
  MockServerState,
  OpenApiLintIssue,
  ScriptExecutionReport,
  ScriptRunArgs,
  ScrubPreviewArgs,
  ScrubPreviewDto,
  SseEventItem,
  TeamBundleSummary,
  TeamVaultStatus,
  TimingBreakdown,
  VaultSecretEntry,
  WorkspaceConfigDto,
  WorkspaceEnvironmentsDto,
  WsMessageItem,
} from "./types";

export type {
  AiSendArgs,
  AiSendResult,
  CollectionNode,
  EnvironmentDto,
  ExecuteHttpArgs,
  ExecutionSummary,
  ExportTeamBundleArgs,
  GitWorkspaceStatus,
  GraphQlRequestArgs,
  GraphQlSchemaSummary,
  GrpcExecutionResult,
  GrpcRequestArgs,
  ImportCollectionResult,
  ImportFormat,
  ImportTeamBundleArgs,
  McpServerConfig,
  McpToolCallResult,
  McpToolInfo,
  McpTrustStatus,
  MockRouteConfig,
  MockServerState,
  OpenApiLintIssue,
  ScriptExecutionReport,
  ScriptRunArgs,
  ScrubPreviewArgs,
  ScrubPreviewDto,
  SseEventItem,
  TeamBundleSummary,
  TeamVaultStatus,
  TimingBreakdown,
  VaultSecretEntry,
  WorkspaceConfigDto,
  WorkspaceEnvironmentsDto,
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
 * Decodes raw payload bytes returned by Tauri IPC, accepting ArrayBuffer,
 * TypedArray/DataView views (respecting byteOffset/byteLength) and number[].
 */
export function decodePayloadText(raw: unknown): string {
  if (isArrayBufferValue(raw)) {
    return new TextDecoder("utf-8").decode(new Uint8Array(raw));
  }
  if (ArrayBuffer.isView(raw)) {
    return new TextDecoder("utf-8").decode(
      new Uint8Array(raw.buffer, raw.byteOffset, raw.byteLength),
    );
  }
  if (Array.isArray(raw)) {
    if (!raw.every((byte) => typeof byte === "number")) {
      throw new TypeError("decodePayloadText: expected an array of byte numbers");
    }
    return new TextDecoder("utf-8").decode(new Uint8Array(raw));
  }
  throw new TypeError("decodePayloadText: unsupported payload representation");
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

export async function initRadomeWorkspace(
  path: string,
  name: string,
): Promise<WorkspaceConfigDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().initWorkspace(path, name);
  }
  const raw = await invoke<string>("init_radome_workspace", { path, name });
  return JSON.parse(raw) as WorkspaceConfigDto;
}

export async function openRadomeWorkspace(path: string): Promise<WorkspaceConfigDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().openWorkspace(path);
  }
  return invoke<WorkspaceConfigDto>("open_radome_workspace", { path });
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

export async function loadWorkspaceEnvironments(): Promise<WorkspaceEnvironmentsDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().loadWorkspaceEnvironments();
  }
  return invoke<WorkspaceEnvironmentsDto>("load_workspace_environments");
}

export async function saveWorkspaceEnvironment(
  name: string,
  variables: Record<string, string>,
): Promise<EnvironmentDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().saveWorkspaceEnvironment(name, variables);
  }
  return invoke<EnvironmentDto>("save_workspace_environment", { name, variables });
}

export async function setActiveEnvironment(name: string): Promise<WorkspaceEnvironmentsDto> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().setActiveEnvironment(name);
  }
  return invoke<WorkspaceEnvironmentsDto>("set_active_environment", { name });
}

export async function teamVaultStatus(): Promise<TeamVaultStatus> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().teamVaultStatus();
  }
  return invoke<TeamVaultStatus>("team_vault_status");
}

export async function teamVaultCreate(passphrase: string): Promise<TeamVaultStatus> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().teamVaultCreate(passphrase);
  }
  return invoke<TeamVaultStatus>("team_vault_create", { passphrase });
}

export async function teamVaultUnlock(passphrase: string): Promise<TeamVaultStatus> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().teamVaultUnlock(passphrase);
  }
  return invoke<TeamVaultStatus>("team_vault_unlock", { passphrase });
}

export async function teamVaultLock(): Promise<TeamVaultStatus> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().teamVaultLock();
  }
  return invoke<TeamVaultStatus>("team_vault_lock");
}

export async function teamVaultList(): Promise<VaultSecretEntry[]> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().teamVaultList();
  }
  return invoke<VaultSecretEntry[]>("team_vault_list");
}

export async function teamVaultSetSecret(
  name: string,
  value: string,
): Promise<VaultSecretEntry> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().teamVaultSetSecret(name, value);
  }
  return invoke<VaultSecretEntry>("team_vault_set_secret", { name, value });
}

export async function teamVaultDeleteSecret(name: string): Promise<void> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().teamVaultDeleteSecret(name);
  }
  return invoke<void>("team_vault_delete_secret", { name });
}

export async function exportTeamBundle(args: ExportTeamBundleArgs): Promise<TeamBundleSummary> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().exportTeamBundle(args);
  }
  return invoke<TeamBundleSummary>("export_team_bundle", { args });
}

export async function importTeamBundle(args: ImportTeamBundleArgs): Promise<TeamBundleSummary> {
  if (import.meta.env.DEV && isDevMockActive()) {
    return getMockBackend().importTeamBundle(args);
  }
  return invoke<TeamBundleSummary>("import_team_bundle", { args });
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
