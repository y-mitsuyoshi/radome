import { splitPayloadLines } from "./payloadRange";
import { isLoopbackEndpointUrl } from "./responseUtils";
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
  VaultSecretEntry,
  WorkspaceConfigDto,
  WorkspaceEnvironmentsDto,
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
  initWorkspace(path: string, name: string): Promise<WorkspaceConfigDto>;
  openWorkspace(path: string): Promise<WorkspaceConfigDto>;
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
  loadWorkspaceEnvironments(): Promise<WorkspaceEnvironmentsDto>;
  saveWorkspaceEnvironment(name: string, variables: Record<string, string>): Promise<EnvironmentDto>;
  setActiveEnvironment(name: string): Promise<WorkspaceEnvironmentsDto>;
  teamVaultStatus(): Promise<TeamVaultStatus>;
  teamVaultCreate(passphrase: string): Promise<TeamVaultStatus>;
  teamVaultUnlock(passphrase: string): Promise<TeamVaultStatus>;
  teamVaultLock(): Promise<TeamVaultStatus>;
  teamVaultList(): Promise<VaultSecretEntry[]>;
  teamVaultSetSecret(name: string, value: string): Promise<VaultSecretEntry>;
  teamVaultDeleteSecret(name: string): Promise<void>;
  exportTeamBundle(args: ExportTeamBundleArgs): Promise<TeamBundleSummary>;
  importTeamBundle(args: ImportTeamBundleArgs): Promise<TeamBundleSummary>;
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
  const secrets = new Map<string, { value: string; updatedAt: string }>([
    ["API_TOKEN", { value: "radome_demo_secret_token_9876", updatedAt: "2026-12-20T12:00:00Z" }],
    ["DB_WEBHOOK_KEY", { value: "whsec_demo_001122334455", updatedAt: "2026-12-20T12:05:00Z" }],
  ]);
  const approvedMcpHashes = new Set<string>();
  const ENV_NAME_PATTERN = /^[A-Za-z0-9_-]{1,32}$/;
  const MAX_ENV_VARIABLES = 512;
  const MAX_ENV_TOTAL_BYTES = 256 * 1024;
  const ENV_DISPLAY_ORDER = ["base", "dev", "staging", "prod"];
  const TEAM_VAULT_PATH = ".radome/secrets.vault.enc";
  const environments = new Map<string, Record<string, string>>([
    ["base", { BASE_URL: "https://api.example.invalid", API_VERSION: "v1" }],
    ["dev", { BASE_URL: "http://mock.invalid" }],
    ["staging", { BASE_URL: "https://staging.example.invalid" }],
    ["prod", { BASE_URL: "https://prod.example.invalid" }],
  ]);
  let activeEnvironment = "dev";
  let teamVaultExists = false;
  let teamVaultUnlocked = false;
  let teamVaultPassphrase: string | null = null;
  const teamVaultSecrets = new Map<string, string>();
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

    const is404 = lowerUrl.includes("mock-404");
    const status = is404 ? 404 : 200;
    const body = `${JSON.stringify(
      { ok: !is404, status, method, url, source: RADOME_MOCK_MARKER },
      null,
      2,
    )}\n`;
    const lines = splitPayloadLines(body);
    executions.set(executionId, lines);
    return {
      executionId,
      status,
      finalUrl: url,
      headers: [
        ["content-type", "application/json"],
        ["x-radome-mock", RADOME_MOCK_MARKER],
      ],
      totalBytes: utf8ByteLength(body),
      totalLines: lines.length,
      sha256Hex: mockDigestHex(body),
      timing: { ...timing },
      isSpilled: false,
      previewText: body,
    };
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

  const initWorkspace = async (path: string, name: string): Promise<WorkspaceConfigDto> => ({
    schema_version: 1,
    id: `ws_${mockDigestHex(`${path}:${name}`).slice(0, 12)}`,
    name: name.trim() || "Radome Workspace",
    ai_policy: "disabled",
    path,
  });

  const openWorkspace = async (path: string): Promise<WorkspaceConfigDto> => ({
    schema_version: 1,
    id: `ws_${mockDigestHex(path).slice(0, 12)}`,
    name: path.split(/[\\/]/).filter(Boolean).pop() ?? "Radome Workspace",
    ai_policy: "local_only",
    path,
  });

  const listWorkspaceTree = async (): Promise<CollectionNode[]> => [
    {
      id: "fld-users",
      kind: "folder",
      name: "Users & Auth",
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
        },
      ],
    },
    {
      id: "fld-protocols",
      kind: "folder",
      name: "Multi-Protocol",
      children: [
        {
          id: "req-gql-viewer",
          kind: "request",
          name: "GraphQL Viewer",
          protocol: "graphql",
          method: "POST",
          url: "https://api.example.invalid/graphql",
          tags: ["graphql"],
        },
        {
          id: "req-grpc-health",
          kind: "request",
          name: "gRPC Health Check",
          protocol: "grpc",
          method: "UNARY",
          url: "https://grpc.example.invalid:443",
          tags: ["grpc"],
        },
        {
          id: "req-ws-events",
          kind: "request",
          name: "WebSocket Live Feed",
          protocol: "websocket",
          method: "WS",
          url: "wss://ws.example.invalid/v1/events",
          tags: ["ws"],
        },
        {
          id: "req-sse-llm",
          kind: "request",
          name: "SSE Token Stream",
          protocol: "sse",
          method: "SSE",
          url: "https://api.example.invalid/v1/chat/stream",
          tags: ["sse", "llm"],
        },
        {
          id: "req-mcp-tools",
          kind: "request",
          name: "MCP Local Tools",
          protocol: "mcp",
          method: "MCP",
          url: "http://127.0.0.1:8787/mcp",
          tags: ["mcp"],
        },
      ],
    },
  ];

  const listVaultSecrets = async (): Promise<VaultSecretEntry[]> =>
    Array.from(secrets.entries()).map(([name, meta]) => ({
      name,
      maskedPreview: `••••••••${meta.value.slice(-4)}`,
      updatedAt: meta.updatedAt,
    }));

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

  const validateEnvironmentName = (name: string): string => {
    const clean = name.trim();
    if (!ENV_NAME_PATTERN.test(clean)) {
      throw new Error(
        `Invalid environment name "${name}": use 1-32 characters from [A-Za-z0-9_-].`,
      );
    }
    return clean;
  };

  const normalizeEnvironmentVariables = (
    variables: Record<string, string>,
  ): Record<string, string> => {
    const entries = Object.entries(variables ?? {});
    if (entries.length > MAX_ENV_VARIABLES) {
      throw new Error(
        `Too many environment variables (${entries.length}); maximum is ${MAX_ENV_VARIABLES}.`,
      );
    }
    const normalized: Record<string, string> = {};
    let totalBytes = 0;
    for (const [rawKey, rawValue] of entries) {
      const key = rawKey.trim();
      if (!key) {
        throw new Error("Environment variable keys must not be empty.");
      }
      if (key.length > 128) {
        throw new Error(
          `Environment variable key "${key.slice(0, 24)}..." exceeds 128 characters.`,
        );
      }
      if (/[\r\n\0]/.test(key)) {
        throw new Error(`Environment variable key "${key.slice(0, 24)}" contains control characters.`);
      }
      if (Object.prototype.hasOwnProperty.call(normalized, key)) {
        throw new Error(`Duplicate environment variable key "${key}".`);
      }
      const value = typeof rawValue === "string" ? rawValue : String(rawValue ?? "");
      totalBytes += utf8ByteLength(key) + utf8ByteLength(value);
      normalized[key] = value;
    }
    if (totalBytes > MAX_ENV_TOTAL_BYTES) {
      throw new Error(
        `Environment variables exceed the 256 KiB limit (${totalBytes} bytes).`,
      );
    }
    return normalized;
  };

  const sortedEnvironmentNames = (): string[] =>
    Array.from(environments.keys()).sort((a, b) => {
      const ai = ENV_DISPLAY_ORDER.indexOf(a);
      const bi = ENV_DISPLAY_ORDER.indexOf(b);
      if (ai !== -1 || bi !== -1) {
        const orderA = ai === -1 ? ENV_DISPLAY_ORDER.length : ai;
        const orderB = bi === -1 ? ENV_DISPLAY_ORDER.length : bi;
        if (orderA !== orderB) {
          return orderA - orderB;
        }
      }
      return a < b ? -1 : a > b ? 1 : 0;
    });

  const toEnvironmentDto = (name: string): EnvironmentDto => ({
    name,
    fileName: `${name}.yaml`,
    variables: { ...(environments.get(name) ?? {}) },
  });

  const listEnvironmentsDto = (): WorkspaceEnvironmentsDto => ({
    activeEnv: activeEnvironment,
    environments: sortedEnvironmentNames().map(toEnvironmentDto),
  });

  const loadWorkspaceEnvironments = async (): Promise<WorkspaceEnvironmentsDto> =>
    listEnvironmentsDto();

  const saveWorkspaceEnvironment = async (
    name: string,
    variables: Record<string, string>,
  ): Promise<EnvironmentDto> => {
    const cleanName = validateEnvironmentName(name);
    const normalized = normalizeEnvironmentVariables(variables);
    environments.set(cleanName, normalized);
    return toEnvironmentDto(cleanName);
  };

  const setActiveEnvironment = async (name: string): Promise<WorkspaceEnvironmentsDto> => {
    const cleanName = validateEnvironmentName(name);
    activeEnvironment = cleanName;
    return listEnvironmentsDto();
  };

  const teamVaultStatus = async (): Promise<TeamVaultStatus> => ({
    exists: teamVaultExists,
    unlocked: teamVaultUnlocked,
    path: TEAM_VAULT_PATH,
    secretNames: teamVaultUnlocked
      ? Array.from(teamVaultSecrets.keys()).sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
      : [],
  });

  const requireUnlockedTeamVault = (): void => {
    if (!teamVaultExists || !teamVaultUnlocked) {
      throw new Error("team vault is locked");
    }
  };

  const teamVaultCreate = async (passphrase: string): Promise<TeamVaultStatus> => {
    if (teamVaultExists) {
      throw new Error("team vault already exists");
    }
    if (typeof passphrase !== "string" || passphrase.length === 0) {
      throw new Error("passphrase is required");
    }
    teamVaultExists = true;
    teamVaultUnlocked = true;
    teamVaultPassphrase = passphrase;
    teamVaultSecrets.clear();
    return teamVaultStatus();
  };

  const teamVaultUnlock = async (passphrase: string): Promise<TeamVaultStatus> => {
    if (!teamVaultExists) {
      throw new Error("team vault does not exist");
    }
    if (teamVaultPassphrase === null || passphrase !== teamVaultPassphrase) {
      throw new Error("invalid passphrase or corrupted vault");
    }
    teamVaultUnlocked = true;
    return teamVaultStatus();
  };

  const teamVaultLock = async (): Promise<TeamVaultStatus> => {
    teamVaultUnlocked = false;
    return teamVaultStatus();
  };

  const maskSecretPreview = (value: string): string => {
    const chars = Array.from(value);
    if (chars.length >= 8) {
      return `••••••••${chars.slice(-4).join("")}`;
    }
    return "••••••••";
  };

  const teamVaultList = async (): Promise<VaultSecretEntry[]> => {
    requireUnlockedTeamVault();
    return Array.from(teamVaultSecrets.entries())
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([name, value]) => ({
        name,
        maskedPreview: maskSecretPreview(value),
        updatedAt: "",
      }));
  };

  const teamVaultSetSecret = async (name: string, value: string): Promise<VaultSecretEntry> => {
    requireUnlockedTeamVault();
    const clean = name.trim();
    if (!clean) {
      throw new Error("Secret name is required");
    }
    teamVaultSecrets.set(clean, value);
    return {
      name: clean,
      maskedPreview: maskSecretPreview(value),
      updatedAt: "",
    };
  };

  const teamVaultDeleteSecret = async (name: string): Promise<void> => {
    requireUnlockedTeamVault();
    teamVaultSecrets.delete(name.trim());
  };

  const validateBundlePath = (rawPath: string, label: string): string => {
    const clean = typeof rawPath === "string" ? rawPath.trim() : "";
    if (!clean) {
      throw new Error(`${label} is required`);
    }
    if (/[\\/]$/.test(clean)) {
      throw new Error(`${label} must be a file path, not a directory: ${clean}`);
    }
    return clean;
  };

  const exportTeamBundle = async (args: ExportTeamBundleArgs): Promise<TeamBundleSummary> => {
    const outputPath = validateBundlePath(args.outputPath, "outputPath");
    const includeVault = Boolean(args.includeVault);
    if (outputPath.toLowerCase().includes("mock-error")) {
      throw new Error(`mock: failed to write team bundle: ${outputPath}`);
    }
    if (includeVault && !teamVaultExists) {
      throw new Error("cannot include team vault: team vault does not exist");
    }
    const snapshot = JSON.stringify({
      files: sortedEnvironmentNames().map((name) => [name, environments.get(name)]),
      includeVault,
    });
    return {
      path: outputPath,
      fileCount: 2 + environments.size,
      includedVault: includeVault,
      vaultImported: false,
      vaultSkippedExisting: false,
      bytes: utf8ByteLength(snapshot),
    };
  };

  const importTeamBundle = async (args: ImportTeamBundleArgs): Promise<TeamBundleSummary> => {
    const inputPath = validateBundlePath(args.inputPath, "inputPath");
    if (
      inputPath.toLowerCase().includes("mock-error") ||
      inputPath.toLowerCase().includes("missing")
    ) {
      throw new Error(`mock: team bundle not found: ${inputPath}`);
    }
    const includeVault = Boolean(args.includeVault);
    const overwriteVault = Boolean(args.overwriteVault);
    let vaultImported = false;
    let vaultSkippedExisting = false;
    if (includeVault) {
      if (teamVaultExists && !overwriteVault) {
        vaultSkippedExisting = true;
      } else {
        vaultImported = true;
        teamVaultExists = true;
        teamVaultUnlocked = false;
        teamVaultPassphrase = null;
        teamVaultSecrets.clear();
      }
    }
    const fileCount = 2 + environments.size;
    const snapshot = JSON.stringify({ inputPath, includeVault, overwriteVault, fileCount });
    return {
      path: inputPath,
      fileCount,
      includedVault: includeVault,
      vaultImported,
      vaultSkippedExisting,
      bytes: utf8ByteLength(snapshot),
    };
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

  return {
    execute,
    fetchLines,
    initWorkspace,
    openWorkspace,
    listWorkspaceTree,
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
    loadWorkspaceEnvironments,
    saveWorkspaceEnvironment,
    setActiveEnvironment,
    teamVaultStatus,
    teamVaultCreate,
    teamVaultUnlock,
    teamVaultLock,
    teamVaultList,
    teamVaultSetSecret,
    teamVaultDeleteSecret,
    exportTeamBundle,
    importTeamBundle,
  };
}
