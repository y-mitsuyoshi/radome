export type ProtocolKind = "http" | "graphql" | "grpc" | "websocket" | "sse" | "mcp";

export type WorkspaceAiPolicy = "disabled" | "local_only" | "cloud_allowed";

export type WorkspaceTemplateKind = "empty" | "rest" | "graphql" | "sandbox";

export type WorkspaceExportFormat = "insomnia_v4" | "postman_v21" | "openapi_31" | "har_12";

export type ThemeMode = "dark" | "light";

export type EnvironmentLayerName = string;

export type BodyMode = "json" | "xml" | "raw" | "form" | "multipart" | "binary";

export type AuthType =
  | "inherit"
  | "none"
  | "bearer"
  | "basic"
  | "digest"
  | "hawk"
  | "api_key"
  | "oauth2"
  | "oauth2_pkce"
  | "aws_sigv4"
  | "gcp_jwt";

export type OAuth2GrantType = "client_credentials" | "authorization_code" | "refresh_token";

export interface AuthConfig {
  type: AuthType;
  token?: string;
  username?: string;
  password?: string;
  realm?: string;
  hawkId?: string;
  hawkKey?: string;
  hawkAlgorithm?: "sha256" | "sha1";
  hawkExt?: string;
  hawkIncludePayloadHash?: boolean;
  apiKeyName?: string;
  apiKeyValue?: string;
  apiKeyIn?: "header" | "query" | "cookie";
  oauthGrantType?: OAuth2GrantType;
  oauthAuthUrl?: string;
  oauthTokenUrl?: string;
  oauthClientId?: string;
  oauthClientSecret?: string;
  oauthScope?: string;
  oauthRedirectUri?: string;
  oauthRefreshToken?: string;
  oauthAccessToken?: string;
  awsAccessKeyId?: string;
  awsSecretKeyRef?: string;
  awsSessionToken?: string;
  awsRegion?: string;
  awsService?: string;
  gcpServiceAccountEmail?: string;
  gcpAudience?: string;
  gcpScopes?: string;
  gcpPrivateKeyId?: string;
  gcpSigningSecret?: string;
  gcpPrivateKeyRef?: string;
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
  kind?: "text" | "file";
  filePath?: string;
  fileName?: string;
  dataBase64?: string;
  contentType?: string;
  previewDataUrl?: string;
}

export interface MultipartFieldDto {
  name: string;
  value?: string;
  kind?: "text" | "file";
  filePath?: string;
  fileName?: string;
  dataBase64?: string;
  contentType?: string;
}

export interface CookieEntry {
  id: string;
  domain: string;
  path: string;
  name: string;
  value: string;
  httpOnly: boolean;
  secure: boolean;
  expiresAt?: string | null;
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

export interface RedirectHopDto {
  fromUrl: string;
  toUrl: string;
  status: number;
  strippedHeaders: string[];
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
  sentHeaders?: Array<[string, string]>;
  redirectHops?: RedirectHopDto[];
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
  multipartFields?: Array<[string, string] | MultipartFieldDto>;
  binaryFilePath?: string;
  binaryDataBase64?: string;
  binaryFileName?: string;
  binaryContentType?: string;
  envName?: string;
  envOverrides?: Record<string, string>;
  useCookieJar?: boolean;
  relativePath?: string;
  folderPath?: string;
  followRedirects?: boolean;
  maxRedirects?: number;
  timeoutMs?: number;
}

export interface ResolvedPreviewArgs {
  url: string;
  headers: Array<[string, string]>;
  envName?: string;
  envOverrides?: Record<string, string>;
  folderPath?: string;
  relativePath?: string;
}

export type VariableLayerKind = "global" | "base" | "env" | "folder" | "runtime" | "vault";

export interface ResolvedVariableInfoDto {
  key: string;
  maskedValue: string;
  layer: VariableLayerKind;
  isSecret: boolean;
}

export interface ResolvedPreviewDto {
  resolvedUrl: string;
  maskedUrl: string;
  resolvedHeaders: Array<[string, string]>;
  unresolvedVars: string[];
  isProduction: boolean;
  variables?: ResolvedVariableInfoDto[];
}

export interface OAuth2FetchArgs {
  grantType: OAuth2GrantType;
  tokenUrl?: string;
  authUrl?: string;
  clientId: string;
  clientSecret?: string;
  scope?: string;
  audience?: string;
  refreshToken?: string;
  redirectUri?: string;
  code?: string;
  codeVerifier?: string;
  state?: string;
}

export interface OAuth2TokenDto {
  accessToken: string;
  tokenType: string;
  expiresIn?: number | null;
  refreshToken?: string | null;
  scope?: string | null;
  authorizeUrl?: string | null;
  codeVerifier?: string | null;
  state?: string | null;
}

export interface WorkspaceConfigDto {
  schema_version: number;
  id: string;
  name: string;
  ai_policy: WorkspaceAiPolicy;
  description?: string;
  path?: string;
}

export interface UpdateWorkspaceConfigArgs {
  name?: string;
  aiPolicy?: WorkspaceAiPolicy;
  description?: string;
}

export interface HeaderItemDto {
  name: string;
  value: string;
  enabled: boolean;
}

export interface FolderAuthConfigDto {
  scheme: string;
  params: Record<string, string>;
}

export interface PersistedMultipartFieldDto {
  name: string;
  value?: string;
  kind?: "text" | "file";
  filePath?: string;
  fileName?: string;
  contentType?: string;
  enabled: boolean;
}

export interface RequestSettingsDto {
  followRedirects?: boolean;
  maxRedirects?: number;
  timeoutMs?: number;
  useCookieJar?: boolean;
  tlsSkipVerifyHost?: string;
}

export interface SavedResponseExampleDto {
  id: string;
  name: string;
  status: number;
  headers: Array<[string, string]>;
  body: string;
  contentType?: string;
  createdAt: string;
}

export interface SaveResponseExampleInput {
  id?: string;
  name: string;
  status: number;
  headers?: Array<[string, string]>;
  body?: string;
  contentType?: string;
}

export interface FolderInheritanceDto {
  folderPath: string;
  folderChain: string[];
  headers: HeaderItemDto[];
  auth?: FolderAuthConfigDto;
  variables: Record<string, string>;
}

export interface GraphQlSavedConfigDto {
  endpoint?: string;
  query?: string;
  variablesJson?: string;
  operationName?: string;
  headers?: HeaderItemDto[];
}

export interface GrpcSavedConfigDto {
  endpoint?: string;
  protoPath?: string;
  service?: string;
  method?: string;
  streamMode?: "unary" | "server_streaming" | "client_streaming" | "bidi_streaming";
  metadata?: HeaderItemDto[];
  payloadJson?: string;
}

export interface WebSocketSavedConfigDto {
  url?: string;
  headers?: HeaderItemDto[];
  subprotocols?: string[];
  initialMessage?: string;
}

export interface SseSavedConfigDto {
  url?: string;
  headers?: HeaderItemDto[];
}

export interface McpSavedConfigDto {
  transport?: McpTransport;
  endpoint?: string;
  command?: string;
  args?: string[];
}

export interface WorkspaceEntryDto {
  path: string;
  name: string;
  available: boolean;
}

export interface WorkspaceListDto {
  activePath: string | null;
  current: WorkspaceConfigDto | null;
  workspaces: WorkspaceEntryDto[];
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
  relativePath?: string;
  description?: string;
  headerItems?: HeaderItemDto[];
  queryParams?: HeaderItemDto[];
  bodyMode?: BodyMode;
  formFields?: HeaderItemDto[];
  multipartFields?: PersistedMultipartFieldDto[];
  binaryFilePath?: string;
  binaryFileName?: string;
  binaryContentType?: string;
  auth?: AuthConfig;
  assertions?: AssertionRule[];
  preScript?: string;
  postScript?: string;
  chainRules?: ChainExtractionRule[];
  settings?: RequestSettingsDto;
  examples?: SavedResponseExampleDto[];
  graphql?: GraphQlSavedConfigDto;
  grpc?: GrpcSavedConfigDto;
  websocket?: WebSocketSavedConfigDto;
  sse?: SseSavedConfigDto;
  mcp?: McpSavedConfigDto;
  inheritedFromFolder?: FolderInheritanceDto;
}

export interface CollectionFolderItem {
  id: string;
  kind: "folder";
  name: string;
  children: CollectionNode[];
  relativePath?: string;
  headers?: HeaderItemDto[];
  auth?: FolderAuthConfigDto;
  variables?: Record<string, string>;
}

export interface SaveFolderMetaArgs {
  relativePath: string;
  name?: string;
  headers?: HeaderItemDto[];
  auth?: FolderAuthConfigDto;
  variables?: Record<string, string>;
}

export interface ExportWorkspaceDto {
  format: string;
  filename: string;
  content: string;
  requestCount: number;
  environmentCount: number;
  maskedSecretCount: number;
}

export interface OpenApiCollectionSyncDto {
  requestsCreated: number;
  writtenPaths: string[];
  warnings: string[];
}

export type CollectionNode = CollectionFolderItem | CollectionRequestItem;

export interface EnvironmentVariable {
  id: string;
  key: string;
  value: string;
  layer: EnvironmentLayerName;
  enabled: boolean;
}

export interface EnvironmentFileDto {
  name: string;
  isProduction: boolean;
  variables: Record<string, string>;
}

export interface VaultSecretEntry {
  name: string;
  maskedPreview: string;
  updatedAt: string;
}

export interface VaultStatusDto {
  exists: boolean;
  unlocked: boolean;
  secretCount: number;
  vaultPath: string | null;
  kdfSummary: string;
}

export interface TeamPolicyDto {
  teamName: string;
  organization: string;
  aiPolicy: WorkspaceAiPolicy;
  requireProdConfirmation: boolean;
  productionEnvNames: string[];
  defaultHeaders: Array<[string, string]>;
  sharedNotes: string;
}

export interface TeamBundleExportDto {
  bundleVersion: number;
  exportedAt: string;
  workspaceName: string;
  includesEncryptedVault: boolean;
  requestCount: number;
  environmentCount: number;
  specCount: number;
  redactedSecretCount: number;
  bundleJson: string;
}

export interface TeamBundleImportResult {
  workspaceName: string;
  requestsImported: number;
  environmentsImported: number;
  specsImported: number;
  teamPolicyImported: boolean;
  encryptedVaultImported: boolean;
  skippedExisting: number;
  warnings: string[];
}

export interface DetectedSecretPreview {
  key: string;
  source: string;
  maskedPreview: string;
}

export interface MigrationPreviewRequest {
  name: string;
  method: string;
  url: string;
  folderPath: string[];
  hasPreScript: boolean;
  hasPostScript: boolean;
  authSummary?: string | null;
}

export interface MigrationPreviewEnvironment {
  name: string;
  variableCount: number;
  secretRefCount: number;
  variableKeys: string[];
}

export interface MigrationPreviewDto {
  detectedFormat: string;
  sourceName?: string | null;
  folders: string[];
  requests: MigrationPreviewRequest[];
  environments: MigrationPreviewEnvironment[];
  detectedSecrets: DetectedSecretPreview[];
  warnings: string[];
}

export interface MigrationApplyResult {
  detectedFormat: string;
  requestsWritten: number;
  environmentsWritten: number;
  secretsStored: number;
  writtenPaths: string[];
  warnings: string[];
}

export interface SaveWorkspaceRequestSpec {
  id?: string;
  name: string;
  method: string;
  url: string;
  protocol?: ProtocolKind;
  headers?: Array<[string, string]>;
  body?: string | null;
  tags?: string[];
  sortOrder?: number;
  description?: string;
  headerItems?: HeaderItemDto[];
  queryParams?: HeaderItemDto[];
  bodyMode?: BodyMode;
  formFields?: HeaderItemDto[];
  multipartFields?: PersistedMultipartFieldDto[];
  binaryFilePath?: string;
  binaryFileName?: string;
  binaryContentType?: string;
  auth?: AuthConfig;
  assertions?: AssertionRule[];
  preScript?: string;
  postScript?: string;
  chainRules?: ChainExtractionRule[];
  settings?: RequestSettingsDto;
  examples?: SavedResponseExampleDto[];
  graphql?: GraphQlSavedConfigDto;
  grpc?: GrpcSavedConfigDto;
  websocket?: WebSocketSavedConfigDto;
  sse?: SseSavedConfigDto;
  mcp?: McpSavedConfigDto;
}

export interface RunCollectionOptions {
  iterations?: number;
  delayMs?: number;
  dataCsv?: string;
  dataJson?: string;
}

export interface CollectionRunCaseResult {
  id: string;
  name: string;
  relativePath: string;
  method: string;
  url: string;
  passed: boolean;
  status: number | null;
  durationMs: number;
  failures: string[];
  logs: string[];
  iteration?: number;
}

export interface CollectionRunReportDto {
  folderPath: string;
  envName: string | null;
  total: number;
  passed: number;
  failed: number;
  totalDurationMs: number;
  stoppedEarly: boolean;
  cases: CollectionRunCaseResult[];
  warnings?: string[];
  iterations?: number;
  junitXml?: string;
  reportJson?: string;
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

export type SnippetLanguage = "curl" | "rust" | "go" | "typescript" | "python" | "swift" | "kotlin";
export type ImportFormat =
  | "auto"
  | "postman"
  | "postman_environment"
  | "insomnia"
  | "bruno"
  | "openapi"
  | "har"
  | "curl";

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
