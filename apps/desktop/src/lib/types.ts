export type ProtocolKind = "http" | "graphql" | "grpc" | "websocket" | "sse" | "mcp";

export type WorkspaceAiPolicy = "disabled" | "local_only" | "cloud_allowed";

/** Environment layer/lookup name. Backend environment files are user-extensible, so any string is allowed. */
export type EnvironmentLayerName = string;

export type BodyMode = "json" | "xml" | "raw" | "form" | "multipart" | "binary";

export type AuthType =
  | "none"
  | "bearer"
  | "basic"
  | "digest"
  | "api_key"
  | "oauth2_pkce"
  | "aws_sigv4"
  | "gcp_jwt";

export type ApiKeyLocation = "header" | "query" | "cookie";

export interface AuthConfig {
  type: AuthType;
  token?: string;
  username?: string;
  password?: string;
  realm?: string;
  apiKeyName?: string;
  apiKeyValue?: string;
  apiKeyIn?: ApiKeyLocation;
  oauthAuthUrl?: string;
  oauthTokenUrl?: string;
  oauthClientId?: string;
  oauthScope?: string;
  awsAccessKeyId?: string;
  awsSecretKeyRef?: string;
  awsRegion?: string;
  awsService?: string;
  gcpServiceAccountEmail?: string;
  gcpAudience?: string;
}

export interface TlsConfig {
  caCertPath: string;
  clientCertPath: string;
  clientKeyPath: string;
  /**
   * Per-host explicit opt-in ONLY. Global TLS verification bypass is forbidden.
   * When non-empty and matching the request host, the UI shows a persistent warning badge.
   */
  dangerSkipVerifyForHost: string | null;
}

export interface ProxyConfig {
  enabled: boolean;
  url: string;
  noProxy: string;
}

export interface KeyValueRow {
  id: string;
  name: string;
  value: string;
  enabled: boolean;
}

export interface CookieEntry {
  id: string;
  domain: string;
  path: string;
  name: string;
  value: string;
  httpOnly: boolean;
  secure: boolean;
}

export interface TimingBreakdown {
  ttfb_ms: number;
  download_ms: number;
  total_ms: number;
  redirects_followed: number;
  dns_ms?: number;
  tcp_ms?: number;
  tls_ms?: number;
  tls_version?: string;
  cert_subject?: string;
}

export interface ExecutionSummary {
  executionId: string;
  status: number;
  finalUrl: string;
  headers: Array<[string, string]>;
  totalBytes: number;
  totalLines: number;
  sha256Hex: string;
  timing: TimingBreakdown;
  isSpilled: boolean;
  previewText: string | null;
}

export interface MultipartPartInput {
  name: string;
  kind: "text" | "file";
  value?: string;
  fileName?: string;
  contentType?: string;
  dataBase64?: string;
  filePath?: string;
}

export interface ExecuteHttpArgs {
  method: string;
  url: string;
  headers: Array<[string, string]>;
  body: string | null;
  auth?: AuthConfig;
  tls?: TlsConfig;
  proxy?: ProxyConfig;
  bodyMode?: BodyMode;
  /** Legacy text-only multipart fallback; new clients send `multipartParts`. */
  multipartFields?: Array<[string, string]>;
  formFields?: Array<[string, string]>;
  multipartParts?: MultipartPartInput[];
  /** Legacy binary-by-path fallback; new clients send base64 bytes + metadata. */
  binaryFilePath?: string;
  binaryDataBase64?: string;
  binaryFileName?: string;
  binaryContentType?: string;
  /** Active environment name used for backend `{{ env.* }}` / `{{ secret.* }}` resolution. */
  environment?: string;
}

export interface WorkspaceConfigDto {
  schema_version: number;
  id: string;
  name: string;
  ai_policy: WorkspaceAiPolicy;
  path?: string;
}

export interface CollectionRequestItem {
  id: string;
  kind: "request";
  name: string;
  protocol: ProtocolKind;
  method: string;
  url: string;
  tags: string[];
  headers?: Array<[string, string]>;
  body?: string;
}

export interface CollectionFolderItem {
  id: string;
  kind: "folder";
  name: string;
  children: CollectionNode[];
}

export type CollectionNode = CollectionFolderItem | CollectionRequestItem;

export interface EnvironmentVariable {
  id: string;
  key: string;
  value: string;
  layer: EnvironmentLayerName;
  enabled: boolean;
}

export interface VaultSecretEntry {
  name: string;
  maskedPreview: string;
  updatedAt: string;
}

export interface EnvironmentDto {
  name: string;
  fileName: string;
  variables: Record<string, string>;
}

export interface WorkspaceEnvironmentsDto {
  activeEnv: string;
  environments: EnvironmentDto[];
}

export interface TeamVaultStatus {
  exists: boolean;
  unlocked: boolean;
  path: string | null;
  secretNames: string[];
}

export interface ExportTeamBundleArgs {
  outputPath: string;
  includeVault: boolean;
}

export interface ImportTeamBundleArgs {
  inputPath: string;
  includeVault: boolean;
  overwriteVault: boolean;
}

export interface TeamBundleSummary {
  path: string;
  fileCount: number;
  includedVault: boolean;
  vaultImported: boolean;
  vaultSkippedExisting: boolean;
  bytes: number;
}

export interface GraphQlRequestArgs {
  endpoint: string;
  query: string;
  variablesJson: string;
  operationName?: string;
  headers: Array<[string, string]>;
}

export interface GraphQlSchemaSummary {
  queryFields: string[];
  mutationFields: string[];
  subscriptionFields: string[];
  typeCount: number;
}

export interface GrpcRequestArgs {
  endpoint: string;
  protoPath: string;
  service: string;
  method: string;
  streamMode: "unary" | "server_streaming" | "client_streaming" | "bidi_streaming";
  metadata: Array<[string, string]>;
  payloadJson: string;
}

export interface GrpcExecutionResult {
  statusCode: number;
  statusName: string;
  responseJson: string;
  trailers: Array<[string, string]>;
  durationMs: number;
}

export interface WsMessageItem {
  id: string;
  direction: "in" | "out" | "system";
  timestamp: string;
  payload: string;
  format: "text" | "binary";
}

export interface SseEventItem {
  id: string;
  eventType: string;
  data: string;
  timestamp: string;
}

export type McpTransport = "http" | "sse" | "stdio";

export interface McpServerConfig {
  transport: McpTransport;
  endpoint: string;
  command: string;
  args: string[];
}

export interface McpTrustStatus {
  transport: McpTransport;
  commandSha256: string | null;
  trusted: boolean;
  requiresApproval: boolean;
  commandPreview: string;
}

export interface McpToolInfo {
  name: string;
  description: string;
  inputSchemaJson: string;
}

export interface McpToolCallResult {
  toolName: string;
  isError: boolean;
  contentText: string;
  durationMs: number;
}

export type AssertionTarget = "status" | "header" | "jsonpath" | "latency_ms" | "body_contains";
export type AssertionOperator = "eq" | "neq" | "contains" | "lt" | "gt" | "exists";

export interface AssertionRule {
  id: string;
  target: AssertionTarget;
  expression: string;
  operator: AssertionOperator;
  expected: string;
  enabled: boolean;
}

export interface AssertionResult {
  ruleId: string;
  passed: boolean;
  actual: string;
  message: string;
}

export interface ChainExtractionRule {
  id: string;
  variableName: string;
  sourceRequestId: string;
  jsonPath: string;
  enabled: boolean;
}

export interface ScriptRunArgs {
  phase: "pre" | "post";
  code: string;
  contextJson: string;
}

export interface ScriptExecutionReport {
  phase: "pre" | "post";
  durationMs: number;
  memoryLimitMb: number;
  timeoutMs: number;
  logs: string[];
  error: string | null;
  mutatedVars: Record<string, string>;
}

export interface ExecutionHistoryEntry {
  executionId: string;
  timestamp: string;
  protocol: ProtocolKind;
  method: string;
  url: string;
  status: number;
  totalMs: number;
  totalBytes: number;
  summary: ExecutionSummary;
}

export type SnippetLanguage = "curl" | "rust" | "go" | "typescript" | "python";
export type ImportFormat = "postman" | "insomnia" | "bruno" | "openapi" | "har" | "curl";

export interface ImportCollectionResult {
  format: ImportFormat;
  importedCount: number;
  requests: CollectionRequestItem[];
  warnings: string[];
}

export interface OpenApiLintIssue {
  severity: "error" | "warning" | "info";
  path: string;
  rule: string;
  message: string;
}

export interface MockRouteConfig {
  id: string;
  method: string;
  path: string;
  status: number;
  latencyMs: number;
  errorRate: number;
  body: string;
  enabled: boolean;
}

export interface MockServerState {
  running: boolean;
  listenAddr: string;
  routes: MockRouteConfig[];
  hitCount: number;
}

export interface GitFileStatus {
  path: string;
  status: "M" | "A" | "D" | "??";
  diffPreview: string;
}

export interface GitWorkspaceStatus {
  branch: string;
  ahead: number;
  behind: number;
  clean: boolean;
  files: GitFileStatus[];
}

export type AiProviderKind =
  | "open_ai"
  | "anthropic"
  | "gemini"
  | "ollama"
  | "open_ai_compatible";

export type AiWorkflowKind =
  | "generate_request"
  | "generate_tests_and_schema"
  | "diagnose_error"
  | "generate_mock_and_fuzz"
  | "synthesize_open_api";

export interface ScrubPreviewArgs {
  policy: WorkspaceAiPolicy;
  endpoint: string;
  model: string;
  rawPrompt: string;
}

export interface ScrubPreviewDto {
  model: string;
  scrubbedPrompt: string;
  redactionCount: number;
}

export interface AiSendArgs {
  policy: WorkspaceAiPolicy;
  provider: AiProviderKind;
  endpoint: string;
  model: string;
  workflow: AiWorkflowKind;
  schemaOnly: boolean;
  approvedScrubbedPrompt: string;
  redactionCount: number;
}

export interface AiSendResult {
  model: string;
  provider: AiProviderKind;
  workflow: AiWorkflowKind;
  output: string;
  redactionCount: number;
  schemaOnly: boolean;
}
