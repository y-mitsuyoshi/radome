import { splitPayloadLines } from "./payloadRange";
import {
  isLoopbackEndpointUrl,
  isProductionEnvName,
  previewResolvedUrlLocally,
} from "./responseUtils";
import type {
  AiSendArgs,
  AiSendResult,
  CollectionFolderItem,
  CollectionNode,
  CollectionRequestItem,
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
  ResolvedVariableInfoDto,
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

/**
 * Marker embedded in mock response headers. Used by tests and production bundle
 * inspection to prove the dev mock backend is absent from production builds.
 */
export const RADOME_MOCK_MARKER = "radome-mock-fixture";

export interface IpcBackend {
  execute(args: ExecuteHttpArgs): Promise<ExecutionSummary>;
  fetchLines(executionId: string, startLine: number, count: number): Promise<string>;
  readPayloadRawSlice(executionId: string, offset: number, length: number): Promise<Uint8Array>;
  initWorkspace(
    path: string,
    name: string,
    template?: WorkspaceTemplateKind,
  ): Promise<WorkspaceConfigDto>;
  updateWorkspaceConfig(args: UpdateWorkspaceConfigArgs): Promise<WorkspaceConfigDto>;
  openWorkspace(path: string): Promise<WorkspaceConfigDto>;
  listWorkspaces(): Promise<WorkspaceListDto>;
  removeWorkspaceEntry(path: string): Promise<WorkspaceListDto>;
  listWorkspaceTree(): Promise<CollectionNode[]>;
  listVaultSecrets(): Promise<VaultSecretEntry[]>;
  setVaultSecret(name: string, value: string): Promise<VaultSecretEntry>;
  revealVaultSecret(name: string): Promise<string>;
  deleteVaultSecret(name: string): Promise<void>;
  executeGraphQl(args: GraphQlRequestArgs): Promise<ExecutionSummary>;
  introspectGraphQl(endpoint: string): Promise<GraphQlSchemaSummary>;
  executeGrpc(args: GrpcRequestArgs): Promise<GrpcExecutionResult>;
  reflectGrpcServices(endpoint: string): Promise<Array<{ service: string; methods: string[] }>>;
  wsConnect(url: string): Promise<WsMessageItem>;
  wsSend(payload: string, format: "text" | "binary"): Promise<WsMessageItem[]>;
  sseConnect(url: string): Promise<SseEventItem[]>;
  mcpCheckTrust(config: McpServerConfig): Promise<McpTrustStatus>;
  mcpApproveCommand(commandSha256: string): Promise<McpTrustStatus>;
  mcpListTools(config: McpServerConfig): Promise<McpToolInfo[]>;
  mcpCallTool(
    config: McpServerConfig,
    toolName: string,
    argsJson: string,
  ): Promise<McpToolCallResult>;
  runQuickJsScript(args: ScriptRunArgs): Promise<ScriptExecutionReport>;
  importCollection(format: ImportFormat, rawContent: string): Promise<ImportCollectionResult>;
  lintOpenApi(specYaml: string): Promise<OpenApiLintIssue[]>;
  startMockServer(port: number, routes: MockRouteConfig[]): Promise<MockServerState>;
  stopMockServer(): Promise<MockServerState>;
  gitWorkspaceStatus(): Promise<GitWorkspaceStatus>;
  previewAiScrub(args: ScrubPreviewArgs): Promise<ScrubPreviewDto>;
  sendScrubbedAiPrompt(args: AiSendArgs): Promise<AiSendResult>;
  resolveRequestPreview(args: ResolvedPreviewArgs): Promise<ResolvedPreviewDto>;
  oauth2FetchToken(args: OAuth2FetchArgs): Promise<OAuth2TokenDto>;
  vaultStatus(): Promise<VaultStatusDto>;
  vaultUnlockOrInit(passphrase: string): Promise<VaultStatusDto>;
  vaultLock(): Promise<VaultStatusDto>;
  vaultRotatePassphrase(currentPassphrase: string, newPassphrase: string): Promise<VaultStatusDto>;
  getTeamPolicy(): Promise<TeamPolicyDto>;
  saveTeamPolicy(policy: TeamPolicyDto): Promise<TeamPolicyDto>;
  exportTeamBundle(includeEncryptedVault: boolean): Promise<TeamBundleExportDto>;
  importTeamBundle(bundleJson: string, overwriteExisting: boolean): Promise<TeamBundleImportResult>;
  previewMigration(format: ImportFormat, rawContent: string): Promise<MigrationPreviewDto>;
  applyMigration(
    format: ImportFormat,
    rawContent: string,
    storeSecretsInVault: boolean,
    targetFolder?: string,
  ): Promise<MigrationApplyResult>;
  listCookies(): Promise<CookieEntry[]>;
  upsertCookie(cookie: CookieEntry): Promise<CookieEntry>;
  deleteCookie(cookie: Pick<CookieEntry, "id" | "domain" | "path" | "name">): Promise<void>;
  clearCookies(): Promise<void>;
  listEnvironments(): Promise<EnvironmentFileDto[]>;
  saveEnvironment(env: EnvironmentFileDto): Promise<EnvironmentFileDto>;
  deleteEnvironment(name: string): Promise<void>;
  saveWorkspaceRequest(
    relativePath: string,
    spec: SaveWorkspaceRequestSpec,
  ): Promise<CollectionNode>;
  deleteWorkspaceRequest(relativePath: string): Promise<void>;
  createWorkspaceFolder(relativePath: string, name: string): Promise<CollectionNode>;
  runCollection(
    folderPath: string,
    envName: string,
    stopOnError: boolean,
    options?: RunCollectionOptions,
  ): Promise<CollectionRunReportDto>;
  moveWorkspaceNode(sourcePath: string, targetFolderPath: string): Promise<CollectionNode>;
  renameWorkspaceNode(relativePath: string, newName: string): Promise<CollectionNode>;
  duplicateWorkspaceRequest(relativePath: string): Promise<CollectionNode>;
  deleteWorkspaceFolder(relativePath: string): Promise<void>;
  saveFolderMeta(args: SaveFolderMetaArgs): Promise<CollectionNode>;
  getGlobalVariables(): Promise<Record<string, string>>;
  saveGlobalVariables(variables: Record<string, string>): Promise<Record<string, string>>;
  saveResponseExample(
    relativePath: string,
    example: SaveResponseExampleInput,
  ): Promise<CollectionNode>;
  deleteResponseExample(relativePath: string, exampleId: string): Promise<void>;
  serveExamplesInMock(port?: number): Promise<MockServerState>;
  exportWorkspaceCollection(
    format: WorkspaceExportFormat,
    maskSecrets?: boolean,
  ): Promise<ExportWorkspaceDto>;
  generateCollectionFromOpenApi(
    specYaml: string,
    targetFolder?: string,
  ): Promise<OpenApiCollectionSyncDto>;
  generateOpenApiFromWorkspace(title?: string, version?: string): Promise<string>;
  generateMockRoutesFromOpenApi(specYaml: string): Promise<MockRouteConfig[]>;
}

const MOCK_MAX_LINES_PER_READ = 2_000;
const MOCK_LARGE_LINE_COUNT = 5_000;

/**
 * Dev-only in-memory mock IPC backend for browser UI verification outside Tauri.
 *
 * Keep this module free of top-level side effects and large literals: every
 * fixture is built inside `createMockIpc()` so production builds can tree-shake
 * the module when the `import.meta.env.DEV` branch is compiled out.
 */
export function createMockIpc(): IpcBackend {
  const timing = { ttfb_ms: 12.5, download_ms: 3.2, total_ms: 15.7, redirects_followed: 0 };
  const executions = new Map<string, string[]>();
  const rawBytePayloads = new Map<string, Uint8Array>();
  let globalVariables: Record<string, string> = {
    ORG_REGION: "ap-northeast-1",
    CLIENT_APP: "radome-desktop",
  };
  const secrets = new Map<string, { value: string; updatedAt: string }>([
    ["API_TOKEN", { value: "radome_demo_secret_token_9876", updatedAt: "2026-12-20T12:00:00Z" }],
    ["DB_WEBHOOK_KEY", { value: "whsec_demo_001122334455", updatedAt: "2026-12-20T12:05:00Z" }],
  ]);
  const approvedMcpHashes = new Set<string>();
  let mockServerState: MockServerState = {
    running: false,
    listenAddr: "127.0.0.1:4010",
    routes: [
      {
        id: "mr-1",
        method: "GET",
        path: "/v1/health",
        status: 200,
        latencyMs: 12,
        errorRate: 0,
        body: '{"status":"ok","service":"radome-mock"}',
        enabled: true,
      },
      {
        id: "mr-2",
        method: "POST",
        path: "/v1/orders",
        status: 201,
        latencyMs: 45,
        errorRate: 0,
        body: '{"id":"ord_01JRADOME","state":"created"}',
        enabled: true,
      },
    ],
    hitCount: 0,
  };
  let largeLines: string[] | null = null;
  let sequence = 0;

  const utf8ByteLength = (text: string): number => {
    let bytes = 0;
    for (let i = 0; i < text.length; i += 1) {
      const code = text.charCodeAt(i);
      if (code < 0x80) {
        bytes += 1;
      } else if (code < 0x800) {
        bytes += 2;
      } else if (
        code >= 0xd800 &&
        code <= 0xdbff &&
        i + 1 < text.length &&
        text.charCodeAt(i + 1) >= 0xdc00 &&
        text.charCodeAt(i + 1) <= 0xdfff
      ) {
        bytes += 4;
        i += 1;
      } else {
        bytes += 3;
      }
    }
    return bytes;
  };

  // Deterministic mock-only 64-hex digest (not a real SHA-256; fixtures only).
  const mockDigestHex = (text: string): string => {
    let hex = "";
    for (let lane = 0; lane < 8; lane += 1) {
      let hash = (0x811c9dc5 ^ (lane * 0x9e3779b1)) >>> 0;
      for (let i = 0; i < text.length; i += 1) {
        hash ^= text.charCodeAt(i);
        hash = Math.imul(hash, 0x01000193) >>> 0;
      }
      hex += hash.toString(16).padStart(8, "0");
    }
    return hex;
  };

  const getLargeLines = (): string[] => {
    if (largeLines === null) {
      const lines: string[] = [];
      for (let i = 0; i < MOCK_LARGE_LINE_COUNT; i += 1) {
        lines.push(JSON.stringify({ id: i, label: `record-${i}`, active: i % 2 === 0 }));
      }
      largeLines = lines;
    }
    return largeLines;
  };

  const nextExecutionId = (): string => {
    sequence += 1;
    return `mock-exec-${sequence}`;
  };

  const execute = async (args: ExecuteHttpArgs): Promise<ExecutionSummary> => {
    const url = typeof args.url === "string" ? args.url : "";
    const method = typeof args.method === "string" ? args.method : "GET";
    const lowerUrl = url.toLowerCase();

    if (lowerUrl.includes("mock-error") || lowerUrl.startsWith("mock://error")) {
      throw new Error(`mock: simulated network failure for ${url}`);
    }

    const executionId = nextExecutionId();

    if (lowerUrl.includes("mock-large")) {
      const lines = getLargeLines();
      executions.set(executionId, lines);
      const payloadText = `${lines.join("\n")}\n`;
      return {
        executionId,
        status: 200,
        finalUrl: url,
        headers: [
          ["content-type", "application/x-ndjson"],
          ["x-radome-mock", RADOME_MOCK_MARKER],
        ],
        totalBytes: utf8ByteLength(payloadText),
        totalLines: lines.length,
        sha256Hex: mockDigestHex(payloadText),
        timing: { ...timing },
        isSpilled: true,
        previewText: null,
      };
    }

    if (lowerUrl.includes("mock-medium")) {
      const lines: string[] = [];
      for (let i = 0; i < 1500; i += 1) {
        lines.push(JSON.stringify({ idx: i, chunk: "buffered-range-ipc-fixture", ok: true }));
      }
      executions.set(executionId, lines);
      const payloadText = `${lines.join("\n")}\n`;
      return {
        executionId,
        status: 200,
        finalUrl: url,
        headers: [
          ["content-type", "application/x-ndjson"],
          ["x-radome-mock", RADOME_MOCK_MARKER],
        ],
        totalBytes: utf8ByteLength(payloadText),
        totalLines: lines.length,
        sha256Hex: mockDigestHex(payloadText),
        timing: { ...timing },
        isSpilled: false,
        previewText: null,
      };
    }

    if (lowerUrl.includes("mock-png")) {
      const pngBytes = new Uint8Array([
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89,
      ]);
      rawBytePayloads.set(executionId, pngBytes);
      executions.set(executionId, ["\uFFFDPNG"]);
      return {
        executionId,
        status: 200,
        finalUrl: url,
        headers: [
          ["content-type", "image/png"],
          ["x-radome-mock", RADOME_MOCK_MARKER],
        ],
        totalBytes: pngBytes.byteLength,
        totalLines: 1,
        sha256Hex: mockDigestHex("mock-png"),
        timing: { ...timing },
        isSpilled: false,
        previewText: "\uFFFDPNG",
      };
    }

    const is404 = lowerUrl.includes("mock-404");
    const isRedirect = lowerUrl.includes("mock-redirect");
    const status = is404 ? 404 : 200;
    const body = `${JSON.stringify(
      { ok: !is404, status, method, url, source: RADOME_MOCK_MARKER },
      null,
      2,
    )}\n`;
    const lines = splitPayloadLines(body);
    executions.set(executionId, lines);
    rawBytePayloads.set(executionId, new TextEncoder().encode(body));
    const result: ExecutionSummary = {
      executionId,
      status,
      finalUrl: isRedirect ? "https://final.example.invalid/v1/ok" : url,
      headers: [
        ["content-type", "application/json"],
        ["x-radome-mock", RADOME_MOCK_MARKER],
      ],
      totalBytes: utf8ByteLength(body),
      totalLines: lines.length,
      sha256Hex: mockDigestHex(body),
      timing: isRedirect ? { ...timing, redirects_followed: 1 } : { ...timing },
      isSpilled: false,
      previewText: body,
    };
    if (isRedirect) {
      result.sentHeaders = [
        ["accept", "application/json"],
        ["authorization", "[REDACTED]"],
      ];
      result.redirectHops = [
        {
          fromUrl: url,
          toUrl: "https://final.example.invalid/v1/ok",
          status: 302,
          strippedHeaders: ["authorization", "cookie"],
        },
      ];
    }
    return result;
  };

  const readPayloadRawSlice = async (
    executionId: string,
    offset: number,
    length: number,
  ): Promise<Uint8Array> => {
    const existing = rawBytePayloads.get(executionId);
    if (existing) {
      const start = Math.max(0, Math.trunc(offset));
      const len = Math.max(0, Math.min(262144, Math.trunc(length)));
      return existing.slice(start, start + len);
    }
    const lines = executions.get(executionId);
    if (!lines) {
      throw new Error(`mock: unknown execution ${executionId}`);
    }
    const encoded = new TextEncoder().encode(`${lines.join("\n")}\n`);
    const start = Math.max(0, Math.trunc(offset));
    const len = Math.max(0, Math.min(262144, Math.trunc(length)));
    return encoded.slice(start, start + len);
  };

  const fetchLines = async (
    executionId: string,
    startLine: number,
    count: number,
  ): Promise<string> => {
    const lines = executions.get(executionId);
    if (!lines) {
      throw new Error(`mock: unknown execution ${executionId}`);
    }
    const start = Number.isFinite(startLine) ? Math.max(0, Math.trunc(startLine)) : 0;
    const requested = Number.isFinite(count) ? Math.max(0, Math.trunc(count)) : 0;
    const clamped = Math.min(requested, MOCK_MAX_LINES_PER_READ);
    const slice = lines.slice(start, start + clamped);
    return slice.length === 0 ? "" : `${slice.join("\n")}\n`;
  };

  const workspaceEntries = new Map<string, WorkspaceEntryDto>([
    ["./workspace", { path: "./workspace", name: "radome-workspace", available: true }],
  ]);
  let activeWorkspacePath: string | null = "./workspace";
  let activeWorkspaceConfig: WorkspaceConfigDto | null = {
    schema_version: 1,
    id: "ws_local_default",
    name: "radome-workspace",
    ai_policy: "local_only",
    path: "./workspace",
  };

  const normalizeWorkspaceKey = (path: string): string => {
    const trimmed = path.trim();
    const stripped = trimmed.replace(/[\\/]+$/, "");
    return stripped === "" ? trimmed : stripped;
  };

  const findWorkspaceEntry = (path: string): WorkspaceEntryDto | undefined => {
    const exact = workspaceEntries.get(path);
    if (exact) {
      return exact;
    }
    const key = normalizeWorkspaceKey(path);
    for (const [entryPath, entry] of workspaceEntries.entries()) {
      if (normalizeWorkspaceKey(entryPath) === key) {
        return entry;
      }
    }
    return undefined;
  };

  const upsertWorkspaceEntry = (entry: WorkspaceEntryDto): void => {
    // Keep the registry most-recent-first: move an existing entry to the front.
    workspaceEntries.delete(entry.path);
    const key = normalizeWorkspaceKey(entry.path);
    for (const entryPath of Array.from(workspaceEntries.keys())) {
      if (normalizeWorkspaceKey(entryPath) === key) {
        workspaceEntries.delete(entryPath);
      }
    }
    workspaceEntries.set(entry.path, entry);
  };

  const initWorkspace = async (
    path: string,
    name: string,
    _template?: WorkspaceTemplateKind,
  ): Promise<WorkspaceConfigDto> => {
    const cleanPath = path.trim();
    if (!cleanPath) {
      throw new Error("workspace path cannot be empty");
    }
    if (findWorkspaceEntry(cleanPath)) {
      throw new Error(`a Radome workspace already exists at ${cleanPath}; open it instead`);
    }
    const cleanName = name.trim() || "Radome Workspace";
    const cfg: WorkspaceConfigDto = {
      schema_version: 1,
      id: `ws_${mockDigestHex(`${cleanPath}:${name}`).slice(0, 12)}`,
      name: cleanName,
      ai_policy: "disabled",
      path: cleanPath,
    };
    upsertWorkspaceEntry({ path: cleanPath, name: cleanName, available: true });
    activeWorkspacePath = cleanPath;
    activeWorkspaceConfig = cfg;
    return cfg;
  };

  const updateWorkspaceConfig = async (
    args: UpdateWorkspaceConfigArgs,
  ): Promise<WorkspaceConfigDto> => {
    if (!activeWorkspaceConfig) {
      throw new Error("No active workspace");
    }
    const nextName = args.name !== undefined && args.name.trim() ? args.name.trim() : activeWorkspaceConfig.name;
    activeWorkspaceConfig = {
      ...activeWorkspaceConfig,
      name: nextName,
      ai_policy: args.aiPolicy ?? activeWorkspaceConfig.ai_policy,
      description: args.description !== undefined ? args.description : activeWorkspaceConfig.description,
    };
    if (activeWorkspacePath) {
      upsertWorkspaceEntry({ path: activeWorkspacePath, name: nextName, available: true });
    }
    return { ...activeWorkspaceConfig };
  };

  const openWorkspace = async (path: string): Promise<WorkspaceConfigDto> => {
    const cleanPath = path.trim();
    if (!cleanPath) {
      throw new Error("workspace path cannot be empty");
    }
    const existing = findWorkspaceEntry(cleanPath);
    const name =
      existing?.name ?? cleanPath.split(/[\\/]/).filter(Boolean).pop() ?? "Radome Workspace";
    const cfg: WorkspaceConfigDto = {
      schema_version: 1,
      id: `ws_${mockDigestHex(cleanPath).slice(0, 12)}`,
      name,
      ai_policy: "local_only",
      path: cleanPath,
    };
    upsertWorkspaceEntry({ path: cleanPath, name, available: true });
    activeWorkspacePath = cleanPath;
    activeWorkspaceConfig = cfg;
    return cfg;
  };

  const listWorkspaces = async (): Promise<WorkspaceListDto> => ({
    activePath: activeWorkspacePath,
    current: activeWorkspaceConfig ? { ...activeWorkspaceConfig } : null,
    workspaces: Array.from(workspaceEntries.values())
      .reverse()
      .map((entry) => ({ ...entry })),
  });

  const removeWorkspaceEntry = async (path: string): Promise<WorkspaceListDto> => {
    const cleanPath = path.trim();
    if (
      activeWorkspacePath !== null &&
      normalizeWorkspaceKey(cleanPath) === normalizeWorkspaceKey(activeWorkspacePath)
    ) {
      throw new Error("cannot remove the active workspace from the list");
    }
    const key = normalizeWorkspaceKey(cleanPath);
    workspaceEntries.delete(cleanPath);
    for (const entryPath of Array.from(workspaceEntries.keys())) {
      if (normalizeWorkspaceKey(entryPath) === key) {
        workspaceEntries.delete(entryPath);
      }
    }
    return listWorkspaces();
  };

  const listWorkspaceTree = async (): Promise<CollectionNode[]> => [
    {
      id: "fld-users",
      kind: "folder",
      name: "Users & Auth",
      relativePath: "collections/users",
      headers: [{ name: "X-Folder-Scope", value: "users", enabled: true }],
      variables: { API_SCOPE: "users" },
      children: [
        {
          id: "req-get-users",
          kind: "request",
          name: "List Users",
          protocol: "http",
          method: "GET",
          url: "https://api.example.invalid/v1/users?limit=20",
          tags: ["users", "read"],
          headers: [["Accept", "application/json"]],
          relativePath: "collections/users/list_users.req.yaml",
          inheritedFromFolder: {
            folderPath: "collections/users",
            folderChain: ["collections/users"],
            headers: [{ name: "X-Folder-Scope", value: "users", enabled: true }],
            variables: { API_SCOPE: "users" },
          },
        },
        {
          id: "req-create-session",
          kind: "request",
          name: "Create Session",
          protocol: "http",
          method: "POST",
          url: "https://api.example.invalid/v1/sessions",
          tags: ["auth"],
          headers: [
            ["Accept", "application/json"],
            ["Content-Type", "application/json"],
          ],
          body: '{\n  "email": "dev@example.invalid"\n}',
          relativePath: "collections/users/create_session.req.yaml",
        },
        {
          id: "req-large-ndjson",
          kind: "request",
          name: "Large Stream Fixture",
          protocol: "http",
          method: "GET",
          url: "http://mock.invalid/mock-large",
          tags: ["perf", "spilled"],
          headers: [["Accept", "application/x-ndjson"]],
          relativePath: "collections/users/large_stream.req.yaml",
        },
      ],
    },
    {
      id: "fld-protocols",
      kind: "folder",
      name: "Multi-Protocol",
      relativePath: "collections/protocols",
      children: [
        {
          id: "req-gql-viewer",
          kind: "request",
          name: "GraphQL Viewer",
          protocol: "graphql",
          method: "POST",
          url: "https://api.example.invalid/graphql",
          tags: ["graphql"],
          relativePath: "collections/protocols/graphql_viewer.req.yaml",
        },
        {
          id: "req-grpc-health",
          kind: "request",
          name: "gRPC Health Check",
          protocol: "grpc",
          method: "UNARY",
          url: "https://grpc.example.invalid:443",
          tags: ["grpc"],
          relativePath: "collections/protocols/grpc_health.req.yaml",
        },
        {
          id: "req-ws-events",
          kind: "request",
          name: "WebSocket Live Feed",
          protocol: "websocket",
          method: "WS",
          url: "wss://ws.example.invalid/v1/events",
          tags: ["ws"],
          relativePath: "collections/protocols/ws_events.req.yaml",
        },
        {
          id: "req-sse-llm",
          kind: "request",
          name: "SSE Token Stream",
          protocol: "sse",
          method: "SSE",
          url: "https://api.example.invalid/v1/chat/stream",
          tags: ["sse", "llm"],
          relativePath: "collections/protocols/sse_llm.req.yaml",
        },
        {
          id: "req-mcp-tools",
          kind: "request",
          name: "MCP Local Tools",
          protocol: "mcp",
          method: "MCP",
          url: "http://127.0.0.1:8787/mcp",
          tags: ["mcp"],
          relativePath: "collections/protocols/mcp_tools.req.yaml",
        },
      ],
    },
  ];

  const listVaultSecrets = async (): Promise<VaultSecretEntry[]> => {
    if (!vaultUnlocked) {
      return [];
    }
    return Array.from(secrets.entries()).map(([name, meta]) => ({
      name,
      maskedPreview: `••••••••${meta.value.slice(-4)}`,
      updatedAt: meta.updatedAt,
    }));
  };

  const setVaultSecret = async (name: string, value: string): Promise<VaultSecretEntry> => {
    const clean = name.trim();
    if (!clean) {
      throw new Error("Secret name is required");
    }
    const updatedAt = new Date().toISOString();
    secrets.set(clean, { value, updatedAt });
    return {
      name: clean,
      maskedPreview: `••••••••${value.slice(-4)}`,
      updatedAt,
    };
  };

  const revealVaultSecret = async (name: string): Promise<string> => {
    const found = secrets.get(name);
    if (!found) {
      throw new Error(`Vault secret "${name}" not found`);
    }
    return found.value;
  };

  const deleteVaultSecret = async (name: string): Promise<void> => {
    secrets.delete(name);
  };

  const executeGraphQl = async (args: GraphQlRequestArgs): Promise<ExecutionSummary> => {
    const executionId = nextExecutionId();
    const payload = `${JSON.stringify(
      {
        data: {
          viewer: { id: "usr_01", login: "radome-dev", role: "maintainer" },
          operation: args.operationName ?? "AnonymousQuery",
        },
        extensions: { source: RADOME_MOCK_MARKER },
      },
      null,
      2,
    )}\n`;
    const lines = splitPayloadLines(payload);
    executions.set(executionId, lines);
    return {
      executionId,
      status: 200,
      finalUrl: args.endpoint,
      headers: [
        ["content-type", "application/json"],
        ["x-radome-mock", RADOME_MOCK_MARKER],
      ],
      totalBytes: utf8ByteLength(payload),
      totalLines: lines.length,
      sha256Hex: mockDigestHex(payload),
      timing: { ...timing },
      isSpilled: false,
      previewText: payload,
    };
  };

  const introspectGraphQl = async (_endpoint: string): Promise<GraphQlSchemaSummary> => ({
    queryFields: ["viewer", "workspace(id: ID!)", "requests(filter: String)"],
    mutationFields: ["createRequest", "rotateSecret", "runSuite"],
    subscriptionFields: ["executionEvents"],
    typeCount: 18,
  });

  const executeGrpc = async (args: GrpcRequestArgs): Promise<GrpcExecutionResult> => ({
    statusCode: 0,
    statusName: "OK",
    responseJson: JSON.stringify(
      {
        service: args.service,
        method: args.method,
        streamMode: args.streamMode,
        status: "SERVING",
        source: RADOME_MOCK_MARKER,
      },
      null,
      2,
    ),
    trailers: [
      ["grpc-status", "0"],
      ["content-type", "application/grpc+proto"],
    ],
    durationMs: 14.2,
  });

  const reflectGrpcServices = async (_endpoint: string) => [
    { service: "grpc.health.v1.Health", methods: ["Check", "Watch"] },
    { service: "radome.v1.EchoService", methods: ["UnaryEcho", "ServerStreamEcho", "BidiEcho"] },
  ];

  const wsConnect = async (url: string): Promise<WsMessageItem> => ({
    id: `ws-${Date.now()}`,
    direction: "system",
    timestamp: new Date().toISOString(),
    payload: `Connected to ${url}`,
    format: "text",
  });

  const wsSend = async (payload: string, format: "text" | "binary"): Promise<WsMessageItem[]> => {
    const now = new Date().toISOString();
    return [
      { id: `ws-out-${++sequence}`, direction: "out", timestamp: now, payload, format },
      {
        id: `ws-in-${++sequence}`,
        direction: "in",
        timestamp: now,
        payload: JSON.stringify({ ack: true, echo: payload }),
        format: "text",
      },
    ];
  };

  const sseConnect = async (_url: string): Promise<SseEventItem[]> => {
    const ts = new Date().toISOString();
    return [
      {
        id: "sse-1",
        eventType: "chunk",
        data: JSON.stringify({ choices: [{ delta: { content: "Radome " } }] }),
        timestamp: ts,
      },
      {
        id: "sse-2",
        eventType: "chunk",
        data: JSON.stringify({ choices: [{ delta: { content: "streams " } }] }),
        timestamp: ts,
      },
      {
        id: "sse-3",
        eventType: "chunk",
        data: JSON.stringify({ choices: [{ delta: { content: "SSE cleanly." } }] }),
        timestamp: ts,
      },
      { id: "sse-4", eventType: "done", data: "[DONE]", timestamp: ts },
    ];
  };

  const mcpCheckTrust = async (config: McpServerConfig): Promise<McpTrustStatus> => {
    if (config.transport !== "stdio") {
      return {
        transport: config.transport,
        commandSha256: null,
        trusted: true,
        requiresApproval: false,
        commandPreview: config.endpoint,
      };
    }
    const preview = [config.command, ...config.args].filter(Boolean).join(" ").trim();
    const hash = mockDigestHex(`stdio:${preview}`);
    const trusted = approvedMcpHashes.has(hash);
    return {
      transport: "stdio",
      commandSha256: hash,
      trusted,
      requiresApproval: !trusted,
      commandPreview: preview,
    };
  };

  const mcpApproveCommand = async (commandSha256: string): Promise<McpTrustStatus> => {
    approvedMcpHashes.add(commandSha256);
    return {
      transport: "stdio",
      commandSha256,
      trusted: true,
      requiresApproval: false,
      commandPreview: `approved:${commandSha256.slice(0, 12)}`,
    };
  };

  const mcpListTools = async (config: McpServerConfig): Promise<McpToolInfo[]> => {
    const trust = await mcpCheckTrust(config);
    if (trust.requiresApproval) {
      throw new Error(
        `MCP stdio command requires explicit trust approval for sha256=${trust.commandSha256}`,
      );
    }
    return [
      {
        name: "workspace_search",
        description: "Search indexed API requests in the active Radome workspace",
        inputSchemaJson: '{"type":"object","properties":{"query":{"type":"string"}}}',
      },
      {
        name: "schema_validate",
        description: "Validate JSON payload against OpenAPI 3.1 schema",
        inputSchemaJson: '{"type":"object","properties":{"schema":{"type":"string"}}}',
      },
    ];
  };

  const mcpCallTool = async (
    config: McpServerConfig,
    toolName: string,
    argsJson: string,
  ): Promise<McpToolCallResult> => {
    const trust = await mcpCheckTrust(config);
    if (trust.requiresApproval) {
      throw new Error("MCP stdio command is not trusted");
    }
    return {
      toolName,
      isError: false,
      contentText: JSON.stringify({ ok: true, tool: toolName, receivedArgs: argsJson }, null, 2),
      durationMs: 9.4,
    };
  };

  const runQuickJsScript = async (args: ScriptRunArgs): Promise<ScriptExecutionReport> => {
    const logs = [`[quickjs ${args.phase}] sandbox initialized (32 MiB / 3000 ms)`];
    if (args.code.includes("require(") || args.code.includes("process.env")) {
      return {
        phase: args.phase,
        durationMs: 1.2,
        memoryLimitMb: 32,
        timeoutMs: 3000,
        logs,
        error: "SandboxError: host filesystem, shell, and process.env are forbidden in QuickJS",
        mutatedVars: {},
      };
    }
    logs.push(`[quickjs ${args.phase}] executed ${args.code.split("\n").length} line(s) cleanly`);
    return {
      phase: args.phase,
      durationMs: 2.8,
      memoryLimitMb: 32,
      timeoutMs: 3000,
      logs,
      error: null,
      mutatedVars: { LAST_SCRIPT_PHASE: args.phase },
    };
  };

  const importCollection = async (
    format: ImportFormat,
    rawContent: string,
  ): Promise<ImportCollectionResult> => {
    const nonEmpty = rawContent.trim().length > 0;
    const requests = nonEmpty
      ? [
          {
            id: `req-imp-${++sequence}`,
            kind: "request" as const,
            name: `Imported (${format.toUpperCase()}) Request`,
            protocol: "http" as const,
            method: "GET",
            url: "https://api.example.invalid/v1/imported",
            tags: ["imported", format],
          },
        ]
      : [];
    return {
      format,
      importedCount: requests.length,
      requests,
      warnings: nonEmpty ? [] : ["Input content was empty; nothing imported."],
    };
  };

  const lintOpenApi = async (specYaml: string): Promise<OpenApiLintIssue[]> => {
    const issues: OpenApiLintIssue[] = [];
    if (!specYaml.includes("openapi:")) {
      issues.push({
        severity: "error",
        path: "$.openapi",
        rule: "oas-version-required",
        message: "Missing top-level `openapi: 3.1.0` version header.",
      });
    }
    if (!specYaml.includes("paths:")) {
      issues.push({
        severity: "error",
        path: "$.paths",
        rule: "oas-paths-required",
        message: "Missing `paths:` definition.",
      });
    }
    if (!specYaml.includes("operationId:")) {
      issues.push({
        severity: "warning",
        path: "$.paths.*",
        rule: "operation-operationId",
        message: "Operations should define a stable `operationId`.",
      });
    }
    if (issues.length === 0) {
      issues.push({
        severity: "info",
        path: "$",
        rule: "oas-valid",
        message: "OpenAPI document passed all lint rules.",
      });
    }
    return issues;
  };

  const startMockServer = async (
    port: number,
    routes: MockRouteConfig[],
  ): Promise<MockServerState> => {
    mockServerState = {
      running: true,
      listenAddr: `127.0.0.1:${port}`,
      routes,
      hitCount: mockServerState.hitCount,
    };
    return { ...mockServerState };
  };

  const stopMockServer = async (): Promise<MockServerState> => {
    mockServerState = { ...mockServerState, running: false };
    return { ...mockServerState };
  };

  const gitWorkspaceStatus = async (): Promise<GitWorkspaceStatus> => ({
    branch: "feat/radome-full",
    ahead: 0,
    behind: 0,
    clean: false,
    files: [
      {
        path: ".radome/workspace.yaml",
        status: "M",
        diffPreview: "--- a/.radome/workspace.yaml\n+++ b/.radome/workspace.yaml\n-ai_policy: disabled\n+ai_policy: local_only\n",
      },
      {
        path: "collections/users/list_users.req.yaml",
        status: "A",
        diffPreview: "+++ b/collections/users/list_users.req.yaml\n+method: GET\n+url: '{{ env.BASE_URL }}/v1/users'\n",
      },
    ],
  });

  const previewAiScrub = async (args: ScrubPreviewArgs): Promise<ScrubPreviewDto> => {
    if (args.policy === "disabled") {
      throw new Error("AI features are disabled by workspace policy");
    }
    if (args.policy === "local_only" && !isLoopbackEndpointUrl(args.endpoint)) {
      throw new Error(`workspace policy \`local_only\` blocks non-loopback endpoint: ${args.endpoint}`);
    }

    let out = args.rawPrompt;
    let redactionCount = 0;

    for (const [name, meta] of secrets.entries()) {
      if (meta.value.length >= 4 && out.includes(meta.value)) {
        const parts = out.split(meta.value);
        redactionCount += parts.length - 1;
        out = parts.join(`[REDACTED:${name}]`);
      }
    }

    out = out.replace(
      /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)/g,
      () => {
        redactionCount += 1;
        return "[REDACTED:PEM_PRIVATE_KEY]";
      },
    );

    out = out.replace(
      /\b(Authorization|Proxy-Authorization|Cookie|Set-Cookie|X-Api-Key)\s*:\s*([^\r\n"',}\]]+)/gi,
      (_m, hdr: string) => {
        redactionCount += 1;
        return `${hdr}: [REDACTED:HEADER]`;
      },
    );

    out = out.replace(/\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b/g, () => {
      redactionCount += 1;
      return "[REDACTED:JWT]";
    });

    out = out.replace(
      /\b(?:sk-[A-Za-z0-9_-]{8,}|ghp_[A-Za-z0-9]{8,}|github_pat_[A-Za-z0-9_]{12,}|xoxb-[A-Za-z0-9-]{8,}|AIza[A-Za-z0-9_-]{20,}|AKIA[A-Z0-9]{16})\b/g,
      () => {
        redactionCount += 1;
        return "[REDACTED:TOKEN]";
      },
    );

    return {
      model: args.model,
      scrubbedPrompt: out,
      redactionCount,
    };
  };

  const sendScrubbedAiPrompt = async (args: AiSendArgs): Promise<AiSendResult> => {
    if (args.policy === "disabled") {
      throw new Error("AI features are disabled by workspace policy");
    }
    if (args.policy === "local_only" && !isLoopbackEndpointUrl(args.endpoint)) {
      throw new Error(`workspace policy \`local_only\` blocks non-loopback endpoint: ${args.endpoint}`);
    }
    return {
      model: args.model,
      provider: args.provider,
      workflow: args.workflow,
      output: [
        `# Radome AI (${args.workflow})`,
        `Model: ${args.model} | Provider: ${args.provider} | Schema-Only: ${args.schemaOnly ? "ON" : "OFF"} | Redactions: ${args.redactionCount}`,
        "",
        "Recommended action generated from scrubbed context:",
        "- Verified scrubbed prompt received via Rust core boundary.",
        "- Added declarative status=200 and JSONPath assertion suggestions.",
      ].join("\n"),
      redactionCount: args.redactionCount,
      schemaOnly: args.schemaOnly,
    };
  };

  let vaultUnlocked = true;
  let vaultExists = true;
  let vaultPassphrase = "radome-dev-passphrase";

  let teamPolicy: TeamPolicyDto = {
    teamName: "Platform API Engineering",
    organization: "Radome Labs",
    aiPolicy: "local_only",
    requireProdConfirmation: true,
    productionEnvNames: ["prod", "production"],
    defaultHeaders: [["X-Team-Workspace", "platform-api"]],
    sharedNotes: "Never commit plaintext secrets. Share `.radome/secrets.vault.enc` only with team passphrase.",
  };

  const cookies = new Map<string, CookieEntry>([
    [
      "ck-1",
      {
        id: "ck-1",
        domain: "api.example.invalid",
        path: "/",
        name: "radome_session",
        value: "dev_ephemeral_token",
        httpOnly: true,
        secure: true,
      },
    ],
  ]);

  const environments = new Map<string, EnvironmentFileDto>([
    [
      "base",
      {
        name: "base",
        isProduction: false,
        variables: { BASE_URL: "https://api.example.invalid", API_VERSION: "v1" },
      },
    ],
    [
      "sandbox",
      {
        name: "sandbox",
        isProduction: false,
        variables: { BASE_URL: "http://127.0.0.1:4100" },
      },
    ],
    [
      "dev",
      {
        name: "dev",
        isProduction: false,
        variables: { BASE_URL: "http://mock.invalid" },
      },
    ],
    [
      "staging",
      {
        name: "staging",
        isProduction: false,
        variables: { BASE_URL: "https://staging.example.invalid" },
      },
    ],
    [
      "prod",
      {
        name: "prod",
        isProduction: true,
        variables: { BASE_URL: "https://prod.example.invalid" },
      },
    ],
  ]);

  const customTreeNodes: CollectionNode[] = [];

  const listWorkspaceTreeWithCustom = async (): Promise<CollectionNode[]> => {
    const baseTree = await listWorkspaceTree();
    return [...baseTree, ...customTreeNodes];
  };

  const resolveRequestPreview = async (args: ResolvedPreviewArgs): Promise<ResolvedPreviewDto> => {
    const envName = args.envName ?? "dev";
    const baseVars = environments.get("base")?.variables ?? {};
    const envVars = environments.get(envName)?.variables ?? {};
    const overrides = args.envOverrides ?? {};
    const merged: Record<string, string> = {
      ...globalVariables,
      ...baseVars,
      ...envVars,
      ...overrides,
    };
    const preview = previewResolvedUrlLocally(args.url, merged, new Set(secrets.keys()));
    const envMeta = environments.get(envName);
    const resolvedHeaders: Array<[string, string]> = args.headers.map(([k, v]) => [
      k,
      previewResolvedUrlLocally(v, merged, new Set(secrets.keys())).maskedUrl,
    ]);
    const variables: ResolvedVariableInfoDto[] = [];
    const seen = new Set<string>();
    const pushLayer = (
      record: Record<string, string>,
      layer: ResolvedVariableInfoDto["layer"],
    ) => {
      for (const [key, val] of Object.entries(record)) {
        if (seen.has(key)) continue;
        seen.add(key);
        variables.push({ key, maskedValue: val, layer, isSecret: false });
      }
    };
    pushLayer(overrides, "runtime");
    pushLayer(envVars, "env");
    pushLayer(baseVars, "base");
    pushLayer(globalVariables, "global");
    for (const [secName, meta] of secrets.entries()) {
      variables.push({
        key: `secret.${secName}`,
        maskedValue: `••••••••${meta.value.slice(-4)}`,
        layer: "vault",
        isSecret: true,
      });
    }
    return {
      resolvedUrl: preview.maskedUrl,
      maskedUrl: preview.maskedUrl,
      resolvedHeaders,
      unresolvedVars: preview.unresolvedVars,
      isProduction:
        envMeta?.isProduction ?? isProductionEnvName(envName, teamPolicy.productionEnvNames),
      variables,
    };
  };

  const oauth2FetchToken = async (args: OAuth2FetchArgs): Promise<OAuth2TokenDto> => {
    const tokenUrl = args.tokenUrl ?? "";
    if (!tokenUrl.trim() && args.grantType !== "authorization_code") {
      throw new Error("OAuth2 tokenUrl is required");
    }
    const token = `radome_oauth2_${args.grantType}_${mockDigestHex(`${args.clientId}:${tokenUrl}`).slice(0, 12)}`;
    return {
      accessToken: token,
      tokenType: "Bearer",
      expiresIn: 3600,
      refreshToken: args.grantType === "authorization_code" ? `ref_${token.slice(-8)}` : null,
      scope: args.scope ?? "openid profile",
      authorizeUrl:
        args.grantType === "authorization_code" && args.authUrl
          ? `${args.authUrl}?response_type=code&client_id=${encodeURIComponent(args.clientId)}&code_challenge_method=S256`
          : null,
      codeVerifier:
        args.grantType === "authorization_code" ? "radome_pkce_verifier_demo_0123456789" : null,
      state: args.state ?? null,
    };
  };

  const buildVaultStatus = (): VaultStatusDto => ({
    exists: vaultExists,
    unlocked: vaultUnlocked,
    secretCount: vaultUnlocked ? secrets.size : 0,
    vaultPath: ".radome/secrets.vault.enc",
    kdfSummary: "Argon2id (64 MiB, t=3, p=1) + XChaCha20-Poly1305",
  });

  const vaultStatus = async (): Promise<VaultStatusDto> => buildVaultStatus();

  const vaultUnlockOrInit = async (passphrase: string): Promise<VaultStatusDto> => {
    if (!passphrase.trim()) {
      throw new Error("Vault passphrase is required");
    }
    if (vaultExists && !vaultUnlocked && passphrase !== vaultPassphrase && passphrase.length < 4) {
      throw new Error("Invalid vault passphrase");
    }
    if (!vaultExists) {
      vaultExists = true;
      vaultPassphrase = passphrase;
    }
    vaultUnlocked = true;
    return buildVaultStatus();
  };

  const vaultLock = async (): Promise<VaultStatusDto> => {
    vaultUnlocked = false;
    return buildVaultStatus();
  };

  const vaultRotatePassphrase = async (
    currentPassphrase: string,
    newPassphrase: string,
  ): Promise<VaultStatusDto> => {
    if (!currentPassphrase.trim() || newPassphrase.trim().length < 8) {
      throw new Error("New passphrase must be at least 8 characters");
    }
    vaultPassphrase = newPassphrase;
    vaultUnlocked = true;
    return buildVaultStatus();
  };

  const getTeamPolicy = async (): Promise<TeamPolicyDto> => ({ ...teamPolicy });

  const saveTeamPolicy = async (policy: TeamPolicyDto): Promise<TeamPolicyDto> => {
    teamPolicy = { ...policy };
    return { ...teamPolicy };
  };

  const exportTeamBundle = async (includeEncryptedVault: boolean): Promise<TeamBundleExportDto> => {
    const exportedAt = new Date().toISOString();
    const bundle = {
      bundleVersion: 1,
      exportedAt,
      workspaceName: "radome-workspace",
      teamPolicy,
      environments: Array.from(environments.values()),
      encryptedVaultCiphertext: includeEncryptedVault
        ? {
            format: "radome-vault-v1",
            cipher: "XChaCha20-Poly1305",
            kdf: "Argon2id",
            ciphertextB64: "UkFET01FX0VOQ1JZUFRFRF9WQVVMVF9DSVBIRVJURVhU",
          }
        : null,
    };
    return {
      bundleVersion: 1,
      exportedAt,
      workspaceName: "radome-workspace",
      includesEncryptedVault: includeEncryptedVault,
      requestCount: 8 + customTreeNodes.length,
      environmentCount: environments.size,
      specCount: 1,
      redactedSecretCount: secrets.size,
      bundleJson: JSON.stringify(bundle, null, 2),
    };
  };

  const importTeamBundle = async (
    bundleJson: string,
    _overwriteExisting: boolean,
  ): Promise<TeamBundleImportResult> => {
    const parsed = JSON.parse(bundleJson) as {
      workspaceName?: string;
      teamPolicy?: TeamPolicyDto;
      environments?: EnvironmentFileDto[];
      encryptedVaultCiphertext?: unknown;
    };
    if (parsed.teamPolicy) {
      teamPolicy = { ...parsed.teamPolicy };
    }
    let envCount = 0;
    if (Array.isArray(parsed.environments)) {
      for (const env of parsed.environments) {
        if (env && typeof env.name === "string") {
          environments.set(env.name, env);
          envCount += 1;
        }
      }
    }
    return {
      workspaceName: parsed.workspaceName ?? "radome-workspace",
      requestsImported: 2,
      environmentsImported: envCount,
      specsImported: 1,
      teamPolicyImported: Boolean(parsed.teamPolicy),
      encryptedVaultImported: Boolean(parsed.encryptedVaultCiphertext),
      skippedExisting: 0,
      warnings: [],
    };
  };

  const detectMigrationFormat = (format: ImportFormat, raw: string): string => {
    if (format !== "auto") {
      return format;
    }
    const trimmed = raw.trim();
    if (/^curl\s+/i.test(trimmed)) return "curl";
    if (trimmed.includes("_type") && trimmed.includes("export")) return "insomnia";
    if (trimmed.includes("_postman_variable_scope") || trimmed.includes('"values"')) {
      return "postman_environment";
    }
    if (trimmed.includes("getpostman.com") || trimmed.includes('"item"')) return "postman";
    if (trimmed.includes('"log"') && trimmed.includes('"entries"')) return "har";
    if (trimmed.includes("openapi:") || trimmed.includes('"openapi"')) return "openapi";
    return "bruno";
  };

  const previewMigration = async (
    format: ImportFormat,
    rawContent: string,
  ): Promise<MigrationPreviewDto> => {
    const detected = detectMigrationFormat(format, rawContent);
    const hasSecretKeyword = /(?:api_?key|token|secret|password|bearer)/i.test(rawContent);
    const hasScripts = rawContent.includes("pm.") || rawContent.includes("insomnia.");
    const rootFolder = detected === "insomnia" ? "Insomnia Core" : "Imported API";
    return {
      detectedFormat: detected,
      sourceName: `${detected.toUpperCase()} Workspace Export`,
      folders: [rootFolder],
      requests: rawContent.trim()
        ? [
            {
              name: `${detected.toUpperCase()} Health Check`,
              method: "GET",
              url: "{{ env.BASE_URL }}/v1/health",
              folderPath: [rootFolder],
              hasPreScript: false,
              hasPostScript: hasScripts,
              authSummary: hasSecretKeyword ? "bearer" : null,
            },
            {
              name: `${detected.toUpperCase()} Create Order`,
              method: "POST",
              url: "{{ env.BASE_URL }}/v1/orders",
              folderPath: [rootFolder],
              hasPreScript: hasScripts,
              hasPostScript: false,
              authSummary: null,
            },
          ]
        : [],
      environments: [
        {
          name: "sandbox",
          variableCount: 2,
          secretRefCount: hasSecretKeyword ? 1 : 0,
          variableKeys: ["BASE_URL", "API_VERSION"],
        },
        ...(detected === "insomnia" || detected === "postman_environment"
          ? [
              {
                name: "production",
                variableCount: 2,
                secretRefCount: hasSecretKeyword ? 1 : 0,
                variableKeys: ["BASE_URL", "API_VERSION"],
              },
            ]
          : []),
      ],
      detectedSecrets: hasSecretKeyword
        ? [
            {
              key: "MIGRATED_API_TOKEN",
              source: `${detected} export`,
              maskedPreview: "••••••••4f2a",
            },
          ]
        : [],
      warnings: rawContent.trim() ? [] : ["Input content is empty."],
    };
  };

  const applyMigration = async (
    format: ImportFormat,
    rawContent: string,
    storeSecretsInVault: boolean,
    targetFolder?: string,
  ): Promise<MigrationApplyResult> => {
    const preview = await previewMigration(format, rawContent);
    if (storeSecretsInVault && preview.detectedSecrets.length > 0) {
      for (const sec of preview.detectedSecrets) {
        secrets.set(sec.key, {
          value: `migrated_${sec.key.toLowerCase()}_4f2a`,
          updatedAt: new Date().toISOString(),
        });
      }
    }
    const folderName = targetFolder?.trim() || preview.folders[0] || "Migrated";
    const writtenPaths: string[] = [];
    if (preview.requests.length > 0) {
      customTreeNodes.push({
        id: `fld-mig-${++sequence}`,
        kind: "folder",
        name: folderName,
        children: preview.requests.map((r, idx) => {
          const rel = `collections/${folderName.toLowerCase().replace(/\s+/g, "-")}/${r.name.toLowerCase().replace(/[^a-z0-9]+/g, "_")}.req.yaml`;
          writtenPaths.push(rel);
          return {
            id: `req-mig-${sequence}-${idx}`,
            kind: "request",
            name: r.name,
            protocol: "http",
            method: r.method,
            url: r.url,
            tags: ["migrated", preview.detectedFormat],
            relativePath: rel,
          };
        }),
      });
    }
    return {
      detectedFormat: preview.detectedFormat,
      requestsWritten: preview.requests.length,
      environmentsWritten: preview.environments.length,
      secretsStored: storeSecretsInVault ? preview.detectedSecrets.length : 0,
      writtenPaths,
      warnings: preview.warnings,
    };
  };

  const listCookies = async (): Promise<CookieEntry[]> => Array.from(cookies.values());

  const upsertCookie = async (cookie: CookieEntry): Promise<CookieEntry> => {
    const id = cookie.id || `ck-${++sequence}`;
    const stored = { ...cookie, id };
    cookies.set(id, stored);
    return stored;
  };

  const deleteCookie = async (
    cookie: Pick<CookieEntry, "id" | "domain" | "path" | "name">,
  ): Promise<void> => {
    if (cookies.has(cookie.id)) {
      cookies.delete(cookie.id);
      return;
    }
    for (const [key, entry] of cookies.entries()) {
      if (
        entry.domain === cookie.domain &&
        entry.path === cookie.path &&
        entry.name === cookie.name
      ) {
        cookies.delete(key);
      }
    }
  };

  const clearCookies = async (): Promise<void> => {
    cookies.clear();
  };

  const listEnvironments = async (): Promise<EnvironmentFileDto[]> =>
    Array.from(environments.values());

  const saveEnvironment = async (env: EnvironmentFileDto): Promise<EnvironmentFileDto> => {
    const cleanName = env.name.trim();
    if (!cleanName) {
      throw new Error("Environment name is required");
    }
    const stored: EnvironmentFileDto = {
      name: cleanName,
      isProduction: env.isProduction,
      variables: { ...env.variables },
    };
    environments.set(cleanName, stored);
    return stored;
  };

  const deleteEnvironment = async (name: string): Promise<void> => {
    if (name === "base") {
      throw new Error("Cannot delete base environment");
    }
    environments.delete(name);
  };

  const saveWorkspaceRequest = async (
    relativePath: string,
    spec: SaveWorkspaceRequestSpec,
  ): Promise<CollectionNode> => {
    const item: CollectionRequestItem = {
      id: spec.id || `req-saved-${++sequence}`,
      kind: "request",
      name: spec.name,
      protocol: spec.protocol ?? "http",
      method: spec.method,
      url: spec.url,
      tags: spec.tags ?? [],
      headers: spec.headers,
      body: spec.body ?? undefined,
      relativePath,
      description: spec.description,
      headerItems: spec.headerItems,
      queryParams: spec.queryParams,
      bodyMode: spec.bodyMode,
      formFields: spec.formFields,
      multipartFields: spec.multipartFields,
      binaryFilePath: spec.binaryFilePath,
      binaryFileName: spec.binaryFileName,
      binaryContentType: spec.binaryContentType,
      auth: spec.auth,
      assertions: spec.assertions,
      preScript: spec.preScript,
      postScript: spec.postScript,
      chainRules: spec.chainRules,
      settings: spec.settings,
      examples: spec.examples,
      graphql: spec.graphql,
      grpc: spec.grpc,
      websocket: spec.websocket,
      sse: spec.sse,
      mcp: spec.mcp,
    };
    const existingIdx = customTreeNodes.findIndex(
      (n) => n.kind === "request" && n.relativePath === relativePath,
    );
    if (existingIdx >= 0) {
      customTreeNodes[existingIdx] = item;
    } else {
      customTreeNodes.push(item);
    }
    return item;
  };

  const deleteWorkspaceRequest = async (relativePath: string): Promise<void> => {
    const idx = customTreeNodes.findIndex((n) => n.relativePath === relativePath);
    if (idx >= 0) {
      customTreeNodes.splice(idx, 1);
    }
  };

  const createWorkspaceFolder = async (
    relativePath: string,
    name: string,
  ): Promise<CollectionNode> => {
    const cleanName = name.trim() || "New Folder";
    const slug =
      cleanName
        .toLowerCase()
        .replace(/[^a-z0-9_-]+/g, "-")
        .replace(/^-+|-+$/g, "") || "folder";
    const parent = relativePath.trim().replace(/^\/+|\/+$/g, "");
    const joinedPath = parent ? `${parent}/${slug}` : slug;
    const folder: CollectionNode = {
      id: `fld-${++sequence}`,
      kind: "folder",
      name: cleanName,
      children: [],
      relativePath: joinedPath,
    };
    customTreeNodes.push(folder);
    return folder;
  };

  const moveWorkspaceNode = async (
    sourcePath: string,
    targetFolderPath: string,
  ): Promise<CollectionNode> => {
    const filename = sourcePath.split("/").pop() ?? "moved.req.yaml";
    const cleanTarget = targetFolderPath.trim().replace(/^\/+|\/+$/g, "");
    const nextPath = cleanTarget ? `${cleanTarget}/${filename}` : `collections/${filename}`;
    const existingIdx = customTreeNodes.findIndex((n) => n.relativePath === sourcePath);
    if (existingIdx >= 0 && customTreeNodes[existingIdx]) {
      const updated = { ...customTreeNodes[existingIdx], relativePath: nextPath };
      customTreeNodes[existingIdx] = updated;
      return updated;
    }
    return {
      id: `moved-${++sequence}`,
      kind: "request",
      name: filename.replace(/\.req\.yaml$/, ""),
      protocol: "http",
      method: "GET",
      url: "https://api.example.invalid/v1/moved",
      tags: [],
      relativePath: nextPath,
    };
  };

  const renameWorkspaceNode = async (
    relativePath: string,
    newName: string,
  ): Promise<CollectionNode> => {
    const clean = newName.trim();
    const existingIdx = customTreeNodes.findIndex((n) => n.relativePath === relativePath);
    if (existingIdx >= 0 && customTreeNodes[existingIdx]) {
      const updated = { ...customTreeNodes[existingIdx], name: clean };
      customTreeNodes[existingIdx] = updated;
      return updated;
    }
    return {
      id: `renamed-${++sequence}`,
      kind: relativePath.endsWith(".req.yaml") ? "request" : "folder",
      name: clean,
      ...(relativePath.endsWith(".req.yaml")
        ? { protocol: "http" as const, method: "GET", url: "", tags: [] }
        : { children: [] }),
      relativePath,
    } as CollectionNode;
  };

  const duplicateWorkspaceRequest = async (relativePath: string): Promise<CollectionNode> => {
    const copyPath = relativePath.replace(/\.req\.yaml$/, `_copy_${++sequence}.req.yaml`);
    const existing = customTreeNodes.find(
      (n): n is CollectionRequestItem => n.kind === "request" && n.relativePath === relativePath,
    );
    const dup: CollectionRequestItem = existing
      ? { ...existing, id: `req-dup-${sequence}`, name: `${existing.name} (Copy)`, relativePath: copyPath }
      : {
          id: `req-dup-${sequence}`,
          kind: "request",
          name: "Duplicated Request (Copy)",
          protocol: "http",
          method: "GET",
          url: "https://api.example.invalid/v1/resource",
          tags: [],
          relativePath: copyPath,
        };
    customTreeNodes.push(dup);
    return dup;
  };

  const deleteWorkspaceFolder = async (relativePath: string): Promise<void> => {
    const idx = customTreeNodes.findIndex(
      (n) => n.kind === "folder" && n.relativePath === relativePath,
    );
    if (idx >= 0) {
      customTreeNodes.splice(idx, 1);
    }
  };

  const saveFolderMeta = async (args: SaveFolderMetaArgs): Promise<CollectionNode> => {
    const idx = customTreeNodes.findIndex(
      (n) => n.kind === "folder" && n.relativePath === args.relativePath,
    );
    const existing = idx >= 0 ? (customTreeNodes[idx] as CollectionFolderItem) : null;
    const updated: CollectionFolderItem = {
      id: existing?.id ?? `fld-meta-${++sequence}`,
      kind: "folder",
      name: args.name?.trim() || existing?.name || args.relativePath.split("/").pop() || "Folder",
      children: existing?.children ?? [],
      relativePath: args.relativePath,
      headers: args.headers,
      auth: args.auth,
      variables: args.variables,
    };
    if (idx >= 0) {
      customTreeNodes[idx] = updated;
    } else {
      customTreeNodes.push(updated);
    }
    return updated;
  };

  const getGlobalVariables = async (): Promise<Record<string, string>> => ({
    ...globalVariables,
  });

  const saveGlobalVariables = async (
    variables: Record<string, string>,
  ): Promise<Record<string, string>> => {
    globalVariables = { ...variables };
    return { ...globalVariables };
  };

  const saveResponseExample = async (
    relativePath: string,
    example: SaveResponseExampleInput,
  ): Promise<CollectionNode> => {
    const savedEx = {
      id: example.id || `ex-${++sequence}`,
      name: example.name,
      status: example.status,
      headers: example.headers ?? [],
      body: example.body ?? "",
      contentType: example.contentType,
      createdAt: new Date().toISOString(),
    };
    const idx = customTreeNodes.findIndex(
      (n) => n.kind === "request" && n.relativePath === relativePath,
    );
    if (idx >= 0 && customTreeNodes[idx]?.kind === "request") {
      const req = customTreeNodes[idx] as CollectionRequestItem;
      const next: CollectionRequestItem = {
        ...req,
        examples: [...(req.examples ?? []), savedEx],
      };
      customTreeNodes[idx] = next;
      return next;
    }
    const synthetic: CollectionRequestItem = {
      id: `req-ex-${++sequence}`,
      kind: "request",
      name: relativePath.split("/").pop()?.replace(/\.req\.yaml$/, "") || "Request",
      protocol: "http",
      method: "GET",
      url: "https://api.example.invalid/v1/resource",
      tags: [],
      relativePath,
      examples: [savedEx],
    };
    customTreeNodes.push(synthetic);
    return synthetic;
  };

  const deleteResponseExample = async (
    relativePath: string,
    exampleId: string,
  ): Promise<void> => {
    const idx = customTreeNodes.findIndex(
      (n) => n.kind === "request" && n.relativePath === relativePath,
    );
    if (idx >= 0 && customTreeNodes[idx]?.kind === "request") {
      const req = customTreeNodes[idx] as CollectionRequestItem;
      customTreeNodes[idx] = {
        ...req,
        examples: (req.examples ?? []).filter((e) => e.id !== exampleId),
      };
    }
  };

  const serveExamplesInMock = async (port = 4010): Promise<MockServerState> => {
    mockServerState = {
      ...mockServerState,
      running: true,
      listenAddr: `127.0.0.1:${port}`,
    };
    return { ...mockServerState };
  };

  const exportWorkspaceCollection = async (
    format: WorkspaceExportFormat,
    maskSecrets = true,
  ): Promise<ExportWorkspaceDto> => {
    const ext = format === "openapi_31" ? "yaml" : "json";
    const content =
      format === "openapi_31"
        ? `openapi: 3.1.0\ninfo:\n  title: ${activeWorkspaceConfig?.name ?? "Radome"}\n  version: 1.0.0\npaths:\n  /v1/users:\n    get:\n      summary: List Users\n`
        : JSON.stringify(
            {
              format,
              workspace: activeWorkspaceConfig?.name ?? "radome-workspace",
              maskSecrets,
              requests: 8 + customTreeNodes.length,
            },
            null,
            2,
          );
    return {
      format,
      filename: `radome-export.${format}.${ext}`,
      content,
      requestCount: 8 + customTreeNodes.length,
      environmentCount: environments.size,
      maskedSecretCount: maskSecrets ? secrets.size : 0,
    };
  };

  const generateCollectionFromOpenApi = async (
    specYaml: string,
    targetFolder?: string,
  ): Promise<OpenApiCollectionSyncDto> => {
    const folder = targetFolder?.trim() || "collections/openapi";
    const hasPaths = specYaml.includes("paths:");
    return {
      requestsCreated: hasPaths ? 2 : 0,
      writtenPaths: hasPaths
        ? [`${folder}/list_users.req.yaml`, `${folder}/create_user.req.yaml`]
        : [],
      warnings: hasPaths ? [] : ["No paths found in OpenAPI YAML"],
    };
  };

  const generateOpenApiFromWorkspace = async (title?: string, version?: string): Promise<string> =>
    `openapi: 3.1.0\ninfo:\n  title: ${title || activeWorkspaceConfig?.name || "Radome API"}\n  version: ${version || "1.0.0"}\npaths:\n  /v1/users:\n    get:\n      operationId: listUsers\n      responses:\n        "200":\n          description: OK\n`;

  const generateMockRoutesFromOpenApi = async (specYaml: string): Promise<MockRouteConfig[]> => {
    if (!specYaml.trim()) return [];
    return [
      {
        id: `mr-oas-${++sequence}`,
        method: "GET",
        path: "/v1/users",
        status: 200,
        latencyMs: 10,
        errorRate: 0,
        body: '{"items":[{"id":"u1"}]}',
        enabled: true,
      },
    ];
  };

  const runCollection = async (
    folderPath: string,
    envName: string,
    _stopOnError: boolean,
    options?: RunCollectionOptions,
  ): Promise<CollectionRunReportDto> => {
    const iterations = Math.max(1, Math.min(100, options?.iterations ?? 1));
    const cases: CollectionRunReportDto["cases"] = [];
    for (let iter = 1; iter <= iterations; iter += 1) {
      cases.push(
        {
          id: `req-get-users-${iter}`,
          name: "List Users",
          relativePath: `${folderPath || "collections"}/list_users.req.yaml`,
          method: "GET",
          url: "http://mock.invalid/v1/users",
          passed: true,
          status: 200,
          durationMs: 14.2,
          failures: [],
          logs: ["[assert] status == 200 PASS"],
          iteration: iter,
        },
        {
          id: `req-create-session-${iter}`,
          name: "Create Session",
          relativePath: `${folderPath || "collections"}/create_session.req.yaml`,
          method: "POST",
          url: "http://mock.invalid/v1/sessions",
          passed: true,
          status: 200,
          durationMs: 18.6,
          failures: [],
          logs: ["[assert] status == 200 PASS"],
          iteration: iter,
        },
      );
    }
    const report: CollectionRunReportDto = {
      folderPath: folderPath || "collections",
      envName,
      total: cases.length,
      passed: cases.length,
      failed: 0,
      totalDurationMs: Number((32.8 * iterations).toFixed(1)),
      stoppedEarly: false,
      cases,
      iterations,
      junitXml: `<?xml version="1.0" encoding="UTF-8"?><testsuite name="${folderPath || "collections"}" tests="${cases.length}" failures="0"></testsuite>`,
      reportJson: "",
    };
    report.reportJson = JSON.stringify({ ...report, reportJson: undefined }, null, 2);
    return report;
  };

  return {
    execute,
    fetchLines,
    readPayloadRawSlice,
    initWorkspace,
    updateWorkspaceConfig,
    openWorkspace,
    listWorkspaces,
    removeWorkspaceEntry,
    listWorkspaceTree: listWorkspaceTreeWithCustom,
    listVaultSecrets,
    setVaultSecret,
    revealVaultSecret,
    deleteVaultSecret,
    executeGraphQl,
    introspectGraphQl,
    executeGrpc,
    reflectGrpcServices,
    wsConnect,
    wsSend,
    sseConnect,
    mcpCheckTrust,
    mcpApproveCommand,
    mcpListTools,
    mcpCallTool,
    runQuickJsScript,
    importCollection,
    lintOpenApi,
    startMockServer,
    stopMockServer,
    gitWorkspaceStatus,
    previewAiScrub,
    sendScrubbedAiPrompt,
    resolveRequestPreview,
    oauth2FetchToken,
    vaultStatus,
    vaultUnlockOrInit,
    vaultLock,
    vaultRotatePassphrase,
    getTeamPolicy,
    saveTeamPolicy,
    exportTeamBundle,
    importTeamBundle,
    previewMigration,
    applyMigration,
    listCookies,
    upsertCookie,
    deleteCookie,
    clearCookies,
    listEnvironments,
    saveEnvironment,
    deleteEnvironment,
    saveWorkspaceRequest,
    deleteWorkspaceRequest,
    createWorkspaceFolder,
    runCollection,
    moveWorkspaceNode,
    renameWorkspaceNode,
    duplicateWorkspaceRequest,
    deleteWorkspaceFolder,
    saveFolderMeta,
    getGlobalVariables,
    saveGlobalVariables,
    saveResponseExample,
    deleteResponseExample,
    serveExamplesInMock,
    exportWorkspaceCollection,
    generateCollectionFromOpenApi,
    generateOpenApiFromWorkspace,
    generateMockRoutesFromOpenApi,
  };
}
