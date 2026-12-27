import { create } from "zustand";
import { useRadomeStore } from "./useRadomeStore";
import {
  applyMigration,
  createWorkspaceFolder,
  deleteEnvironment,
  deleteResponseExample,
  deleteVaultSecret,
  deleteWorkspaceFolder,
  deleteWorkspaceRequest,
  duplicateWorkspaceRequest,
  exportTeamBundle,
  exportWorkspaceCollection,
  generateCollectionFromOpenApi,
  generateMockRoutesFromOpenApi,
  generateOpenApiFromWorkspace,
  getGlobalVariables,
  getTeamPolicy,
  getVaultStatus,
  gitWorkspaceStatus,
  importCollection,
  importTeamBundle,
  initRadomeWorkspace,
  lintOpenApiSpec,
  listEnvironments,
  listVaultSecrets,
  listWorkspaces,
  listWorkspaceTree,
  moveWorkspaceNode,
  openRadomeWorkspace,
  removeWorkspaceEntry,
  renameWorkspaceNode,
  previewAiScrub,
  previewMigration,
  revealVaultSecret,
  runCollection,
  saveEnvironment,
  saveFolderMeta,
  saveGlobalVariables,
  saveResponseExample,
  saveTeamPolicy,
  saveWorkspaceRequest,
  sendScrubbedAiPrompt,
  serveExamplesInMock,
  setVaultSecret,
  startMockServer,
  stopMockServer,
  updateWorkspaceConfig,
  vaultLock,
  vaultRotatePassphrase,
  vaultUnlockOrInit,
} from "../lib/tauri";
import { detectInitialLocale, type Locale } from "../lib/i18n";
import { isProductionEnvName } from "../lib/responseUtils";
import { initialTheme } from "../lib/themePreference";
import type {
  AiProviderKind,
  AiSendResult,
  AiWorkflowKind,
  CollectionFolderItem,
  CollectionNode,
  CollectionRequestItem,
  CollectionRunReportDto,
  EnvironmentFileDto,
  EnvironmentLayerName,
  EnvironmentVariable,
  ExportWorkspaceDto,
  GitWorkspaceStatus,
  ImportCollectionResult,
  ImportFormat,
  MigrationApplyResult,
  MigrationPreviewDto,
  MockRouteConfig,
  MockServerState,
  OpenApiCollectionSyncDto,
  OpenApiLintIssue,
  RunCollectionOptions,
  SaveFolderMetaArgs,
  SaveResponseExampleInput,
  SaveWorkspaceRequestSpec,
  ScrubPreviewDto,
  TeamBundleExportDto,
  TeamBundleImportResult,
  TeamPolicyDto,
  ThemeMode,
  UpdateWorkspaceConfigArgs,
  VaultSecretEntry,
  VaultStatusDto,
  WorkspaceAiPolicy,
  WorkspaceConfigDto,
  WorkspaceEntryDto,
  WorkspaceExportFormat,
  WorkspaceTemplateKind,
} from "../lib/types";

interface WorkspaceState {
  workspace: WorkspaceConfigDto;
  workspaceReady: boolean;
  startupStatus: string;
  workspaces: WorkspaceEntryDto[];
  workspaceListError: string | null;
  theme: ThemeMode;
  locale: Locale;
  tree: CollectionNode[];
  sidebarFilter: string;
  activeEnv: EnvironmentLayerName;
  environments: EnvironmentFileDto[];
  envVariables: EnvironmentVariable[];
  globalVariables: Record<string, string>;
  runtimeEnvOverrides: Record<string, string>;
  vaultSecrets: VaultSecretEntry[];
  vaultStatus: VaultStatusDto | null;
  revealedSecrets: Record<string, string>;
  vaultError: string | null;

  // Team Policy & Sharing
  teamPolicy: TeamPolicyDto;
  lastTeamBundleExport: TeamBundleExportDto | null;
  lastTeamBundleImport: TeamBundleImportResult | null;
  teamError: string | null;

  // Drawers & overlays
  commandPaletteOpen: boolean;
  envDrawerOpen: boolean;
  toolsDrawerOpen: boolean;
  aiDrawerOpen: boolean;
  migrationModalOpen: boolean;
  runnerDrawerOpen: boolean;
  settingsModalOpen: boolean;
  workspaceManagerOpen: boolean;
  folderSettingsTarget: CollectionFolderItem | null;
  networkConsoleOpen: boolean;
  layoutSplit: "horizontal" | "vertical";

  // Migration Wizard
  migrationPreview: MigrationPreviewDto | null;
  migrationApplyResult: MigrationApplyResult | null;
  migrationBusy: boolean;
  migrationError: string | null;

  // Collection Runner
  runnerFolderPath: string;
  runnerReport: CollectionRunReportDto | null;
  runnerBusy: boolean;
  runnerError: string | null;

  // Tools
  lastImportResult: ImportCollectionResult | null;
  lastWorkspaceExport: ExportWorkspaceDto | null;
  lastOpenApiSync: OpenApiCollectionSyncDto | null;
  openApiSpec: string;
  openApiIssues: OpenApiLintIssue[];
  mockServer: MockServerState;
  gitStatus: GitWorkspaceStatus | null;

  // BYOK AI Assistant
  aiProvider: AiProviderKind;
  aiEndpoint: string;
  aiModel: string;
  aiWorkflow: AiWorkflowKind;
  aiSchemaOnly: boolean;
  aiRawPrompt: string;
  aiScrubPreview: ScrubPreviewDto | null;
  aiScrubbedSourcePrompt: string | null;
  aiApprovedForPreview: boolean;
  aiError: string | null;
  aiBusy: boolean;
  aiResult: AiSendResult | null;

  // Actions
  loadInitialWorkspace: () => Promise<void>;
  setTheme: (theme: ThemeMode) => void;
  toggleTheme: () => void;
  setLocale: (locale: Locale) => void;
  initWorkspace: (
    path: string,
    name: string,
    template?: WorkspaceTemplateKind,
  ) => Promise<void>;
  updateActiveWorkspaceConfig: (args: UpdateWorkspaceConfigArgs) => Promise<WorkspaceConfigDto>;
  openWorkspace: (path: string) => Promise<void>;
  refreshWorkspaces: () => Promise<void>;
  switchWorkspace: (path: string) => Promise<void>;
  removeWorkspace: (path: string) => Promise<void>;
  setSidebarFilter: (filter: string) => void;
  setActiveEnv: (env: EnvironmentLayerName) => void;
  isActiveEnvProduction: () => boolean;
  getEffectiveEnvVars: (envName?: string) => Record<string, string>;
  applyRuntimeEnvMutations: (mutations: Record<string, string>) => void;
  refreshGlobalVariables: () => Promise<void>;
  persistGlobalVariables: (vars: Record<string, string>) => Promise<Record<string, string>>;
  addEnvVariable: (layer: EnvironmentLayerName) => void;
  updateEnvVariable: (id: string, patch: Partial<Omit<EnvironmentVariable, "id">>) => void;
  removeEnvVariable: (id: string) => void;
  refreshEnvironments: () => Promise<void>;
  createEnvironment: (name: string, isProduction: boolean) => Promise<void>;
  persistEnvironment: (name: string) => Promise<void>;
  toggleEnvironmentProduction: (name: string) => Promise<void>;
  removeEnvironment: (name: string) => Promise<void>;

  // Workspace Tree CRUD
  addCollectionRequest: (req: CollectionRequestItem, folderPath?: string) => void;
  saveRequestToWorkspace: (
    relativePath: string,
    spec: SaveWorkspaceRequestSpec,
  ) => Promise<CollectionNode>;
  deleteRequestFromWorkspace: (id: string, relativePath?: string) => Promise<void>;
  deleteFolderFromWorkspace: (id: string, relativePath?: string) => Promise<void>;
  renameCollectionNode: (id: string, nextName: string) => void;
  renameNodeInWorkspace: (id: string, relativePath: string | undefined, nextName: string) => Promise<void>;
  moveNodeInWorkspace: (sourcePath: string, targetFolderPath: string) => Promise<CollectionNode>;
  duplicateCollectionRequest: (req: CollectionRequestItem) => CollectionRequestItem;
  duplicateRequestInWorkspace: (req: CollectionRequestItem) => Promise<CollectionRequestItem>;
  createFolderInWorkspace: (name: string, parentPath?: string) => Promise<void>;
  saveFolderMetadata: (args: SaveFolderMetaArgs) => Promise<CollectionNode>;
  saveExampleToRequest: (
    relativePath: string,
    example: SaveResponseExampleInput,
  ) => Promise<CollectionNode>;
  deleteExampleFromRequest: (relativePath: string, exampleId: string) => Promise<void>;
  serveExamplesAsMock: (port?: number) => Promise<MockServerState>;

  // Encrypted Vault
  refreshVaultStatus: () => Promise<void>;
  refreshVaultSecrets: () => Promise<void>;
  unlockOrInitVault: (passphrase: string) => Promise<boolean>;
  lockVault: () => Promise<void>;
  rotateVaultPassphrase: (currentPassphrase: string, newPassphrase: string) => Promise<boolean>;
  saveVaultSecret: (name: string, value: string) => Promise<void>;
  toggleRevealSecret: (name: string) => Promise<void>;
  removeVaultSecret: (name: string) => Promise<void>;

  // Team Policy & Bundle
  refreshTeamPolicy: () => Promise<void>;
  updateTeamPolicy: (policy: TeamPolicyDto) => Promise<void>;
  runExportTeamBundle: (includeEncryptedVault: boolean) => Promise<TeamBundleExportDto | null>;
  runImportTeamBundle: (
    bundleJson: string,
    overwriteExisting: boolean,
  ) => Promise<TeamBundleImportResult | null>;

  // Migration Wizard
  runPreviewMigration: (format: ImportFormat, rawContent: string) => Promise<void>;
  runApplyMigration: (
    format: ImportFormat,
    rawContent: string,
    storeSecretsInVault: boolean,
    targetFolder?: string,
  ) => Promise<void>;
  clearMigrationState: () => void;

  // Collection Runner
  setRunnerFolderPath: (folderPath: string) => void;
  runCollectionSuite: (
    folderPath: string,
    envName: string,
    stopOnError?: boolean,
    options?: RunCollectionOptions,
  ) => Promise<void>;

  // Overlay toggles
  setCommandPaletteOpen: (open: boolean) => void;
  setEnvDrawerOpen: (open: boolean) => void;
  setToolsDrawerOpen: (open: boolean) => void;
  setAiDrawerOpen: (open: boolean) => void;
  setMigrationModalOpen: (open: boolean) => void;
  setRunnerDrawerOpen: (open: boolean) => void;
  setSettingsModalOpen: (open: boolean) => void;
  setWorkspaceManagerOpen: (open: boolean) => void;
  setFolderSettingsTarget: (folder: CollectionFolderItem | null) => void;
  setNetworkConsoleOpen: (open: boolean) => void;
  setLayoutSplit: (split: "horizontal" | "vertical") => void;
  toggleLayoutSplit: () => void;

  // Tools actions
  runImportCollection: (format: ImportFormat, rawContent: string) => Promise<void>;
  runExportWorkspace: (
    format: WorkspaceExportFormat,
    maskSecrets?: boolean,
  ) => Promise<ExportWorkspaceDto>;
  runGenerateCollectionFromOpenApi: (
    specYaml: string,
    targetFolder?: string,
  ) => Promise<OpenApiCollectionSyncDto>;
  runGenerateOpenApiFromWorkspace: (title?: string, version?: string) => Promise<string>;
  runGenerateMockRoutesFromOpenApi: (specYaml: string) => Promise<MockRouteConfig[]>;
  setOpenApiSpec: (yaml: string) => void;
  runOpenApiLint: () => Promise<void>;
  setMockRoutes: (routes: MockRouteConfig[]) => void;
  toggleMockServer: (port: number) => Promise<void>;
  refreshGitStatus: () => Promise<void>;

  // AI actions
  setWorkspaceAiPolicy: (policy: WorkspaceAiPolicy) => void;
  setAiProvider: (provider: AiProviderKind) => void;
  setAiEndpoint: (endpoint: string) => void;
  setAiModel: (model: string) => void;
  setAiWorkflow: (workflow: AiWorkflowKind) => void;
  setAiSchemaOnly: (schemaOnly: boolean) => void;
  setAiRawPrompt: (prompt: string) => void;
  setAiApprovedForPreview: (approved: boolean) => void;
  runAiScrubPreview: (effectivePrompt?: string) => Promise<void>;
  sendApprovedAiPrompt: (expectedSourcePrompt?: string) => Promise<void>;
}

let envIdSeq = 20;

const DEFAULT_TEAM_POLICY: TeamPolicyDto = {
  teamName: "Platform API Engineering",
  organization: "Radome Labs",
  aiPolicy: "local_only",
  requireProdConfirmation: true,
  productionEnvNames: ["prod", "production"],
  defaultHeaders: [],
  sharedNotes: "",
};

const DEFAULT_ENVIRONMENTS: EnvironmentFileDto[] = [
  {
    name: "base",
    isProduction: false,
    variables: { BASE_URL: "https://api.example.invalid", API_VERSION: "v1" },
  },
  {
    name: "sandbox",
    isProduction: false,
    variables: { BASE_URL: "http://127.0.0.1:4100" },
  },
  {
    name: "dev",
    isProduction: false,
    variables: { BASE_URL: "http://mock.invalid" },
  },
  {
    name: "staging",
    isProduction: false,
    variables: { BASE_URL: "https://staging.example.invalid" },
  },
  {
    name: "prod",
    isProduction: true,
    variables: { BASE_URL: "https://prod.example.invalid" },
  },
];

function envsToVariables(envs: readonly EnvironmentFileDto[]): EnvironmentVariable[] {
  const rows: EnvironmentVariable[] = [];
  for (const env of envs) {
    for (const [key, value] of Object.entries(env.variables)) {
      rows.push({
        id: `ev-${env.name}-${key}-${++envIdSeq}`,
        key,
        value,
        layer: env.name,
        enabled: true,
      });
    }
  }
  return rows;
}

function removeNodeById(nodes: readonly CollectionNode[], id: string): CollectionNode[] {
  const out: CollectionNode[] = [];
  for (const node of nodes) {
    if (node.id === id) {
      continue;
    }
    if (node.kind === "folder") {
      out.push({ ...node, children: removeNodeById(node.children, id) });
    } else {
      out.push(node);
    }
  }
  return out;
}

function renameNodeById(
  nodes: readonly CollectionNode[],
  id: string,
  nextName: string,
): CollectionNode[] {
  return nodes.map((node) => {
    if (node.id === id) {
      return { ...node, name: nextName };
    }
    if (node.kind === "folder") {
      return { ...node, children: renameNodeById(node.children, id, nextName) };
    }
    return node;
  });
}

function insertRequestInFolder(
  nodes: readonly CollectionNode[],
  folderPath: string,
  req: CollectionRequestItem,
): { nodes: CollectionNode[]; inserted: boolean } {
  let inserted = false;
  const cleanTarget = folderPath.trim().replace(/^\/+|\/+$/g, "");
  const mapped = nodes.map((node) => {
    if (node.kind !== "folder") return node;
    const nodePath = (node.relativePath ?? node.name).trim().replace(/^\/+|\/+$/g, "");
    if (nodePath === cleanTarget) {
      inserted = true;
      return { ...node, children: [...node.children, req] };
    }
    const sub = insertRequestInFolder(node.children, cleanTarget, req);
    if (sub.inserted) {
      inserted = true;
      return { ...node, children: sub.nodes };
    }
    return node;
  });
  return { nodes: mapped, inserted };
}

function collectNodeIds(nodes: readonly CollectionNode[], out = new Set<string>()): Set<string> {
  for (const n of nodes) {
    out.add(n.id);
    if (n.kind === "folder") {
      collectNodeIds(n.children, out);
    }
  }
  return out;
}

function collectUnsavedDrafts(
  nodes: readonly CollectionNode[],
  parentFolderPath = "",
): Array<{ draft: CollectionRequestItem; folderPath: string }> {
  const out: Array<{ draft: CollectionRequestItem; folderPath: string }> = [];
  for (const node of nodes) {
    if (node.kind === "request" && !node.relativePath) {
      out.push({ draft: node, folderPath: parentFolderPath });
    } else if (node.kind === "folder") {
      const nextPath = (node.relativePath ?? node.name).trim().replace(/^\/+|\/+$/g, "");
      out.push(...collectUnsavedDrafts(node.children, nextPath));
    }
  }
  return out;
}

/**
 * Preserves any unsaved in-memory draft requests (no `relativePath`) when refreshing
 * the workspace tree from disk (fixes P0-2: creating a folder must never discard drafts).
 */
function mergeTreePreservingDrafts(
  diskTree: readonly CollectionNode[],
  currentTree: readonly CollectionNode[],
  savedDraftIdToDrop?: string,
): CollectionNode[] {
  const drafts = collectUnsavedDrafts(currentTree);
  if (drafts.length === 0) {
    return [...diskTree];
  }
  const diskIds = collectNodeIds(diskTree);
  let merged: CollectionNode[] = [...diskTree];
  for (const { draft, folderPath } of drafts) {
    if (savedDraftIdToDrop && draft.id === savedDraftIdToDrop) {
      continue;
    }
    if (diskIds.has(draft.id)) {
      continue;
    }
    if (folderPath) {
      const res = insertRequestInFolder(merged, folderPath, draft);
      merged = res.inserted ? res.nodes : [...merged, draft];
    } else {
      merged = [...merged, draft];
    }
  }
  return merged;
}

const PROVIDER_DEFAULTS: Record<
  AiProviderKind,
  { endpoint: string; model: string; schemaOnlyDefault: boolean }
> = {
  ollama: {
    endpoint: "http://127.0.0.1:11434/api/chat",
    model: "llama3.2",
    schemaOnlyDefault: false,
  },
  open_ai: {
    endpoint: "https://api.openai.com/v1/chat/completions",
    model: "gpt-4o-mini",
    schemaOnlyDefault: true,
  },
  anthropic: {
    endpoint: "https://api.anthropic.com/v1/messages",
    model: "claude-3-7-sonnet",
    schemaOnlyDefault: true,
  },
  gemini: {
    endpoint:
      "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent",
    model: "gemini-2.5-flash",
    schemaOnlyDefault: true,
  },
  open_ai_compatible: {
    endpoint: "http://127.0.0.1:8000/v1/chat/completions",
    model: "qwen2.5-coder",
    schemaOnlyDefault: true,
  },
};

const DEFAULT_OPENAPI_SPEC = `openapi: 3.1.0
info:
  title: Radome Sample API
  version: 1.0.0
paths:
  /v1/users:
    get:
      operationId: listUsers
      summary: List workspace users
      responses:
        "200":
          description: OK
`;

export const useWorkspaceStore = create<WorkspaceState>((set, get) => ({
  workspace: {
    schema_version: 1,
    id: "ws_local_default",
    name: "radome-workspace",
    ai_policy: "local_only",
    path: "./workspace",
  },
  workspaceReady: false,
  startupStatus: "",
  workspaces: [],
  workspaceListError: null,
  theme: initialTheme(),
  locale: detectInitialLocale(),
  tree: [],
  sidebarFilter: "",
  activeEnv: "dev",
  environments: DEFAULT_ENVIRONMENTS,
  envVariables: [
    {
      id: "ev-1",
      key: "BASE_URL",
      value: "https://api.example.invalid",
      layer: "base",
      enabled: true,
    },
    { id: "ev-2", key: "BASE_URL", value: "http://mock.invalid", layer: "dev", enabled: true },
    { id: "ev-2b", key: "BASE_URL", value: "http://127.0.0.1:4100", layer: "sandbox", enabled: true },
    {
      id: "ev-3",
      key: "BASE_URL",
      value: "https://staging.example.invalid",
      layer: "staging",
      enabled: true,
    },
    {
      id: "ev-4",
      key: "BASE_URL",
      value: "https://prod.example.invalid",
      layer: "prod",
      enabled: true,
    },
    { id: "ev-5", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
  ],
  globalVariables: {},
  runtimeEnvOverrides: {},
  vaultSecrets: [],
  vaultStatus: null,
  revealedSecrets: {},
  vaultError: null,

  teamPolicy: { ...DEFAULT_TEAM_POLICY },
  lastTeamBundleExport: null,
  lastTeamBundleImport: null,
  teamError: null,

  commandPaletteOpen: false,
  envDrawerOpen: false,
  toolsDrawerOpen: false,
  aiDrawerOpen: false,
  migrationModalOpen: false,
  runnerDrawerOpen: false,
  settingsModalOpen: false,
  workspaceManagerOpen: false,
  folderSettingsTarget: null,
  networkConsoleOpen: false,
  layoutSplit: "horizontal",

  migrationPreview: null,
  migrationApplyResult: null,
  migrationBusy: false,
  migrationError: null,

  runnerFolderPath: "",
  runnerReport: null,
  runnerBusy: false,
  runnerError: null,

  lastImportResult: null,
  lastWorkspaceExport: null,
  lastOpenApiSync: null,
  openApiSpec: DEFAULT_OPENAPI_SPEC,
  openApiIssues: [],
  mockServer: {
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
        body: '{"status":"ok"}',
        enabled: true,
      },
      {
        id: "mr-2",
        method: "POST",
        path: "/v1/orders",
        status: 201,
        latencyMs: 35,
        errorRate: 0,
        body: '{"id":"ord_01","status":"created"}',
        enabled: true,
      },
    ],
    hitCount: 0,
  },
  gitStatus: null,

  aiProvider: "ollama",
  aiEndpoint: PROVIDER_DEFAULTS.ollama.endpoint,
  aiModel: PROVIDER_DEFAULTS.ollama.model,
  aiWorkflow: "generate_tests_and_schema",
  aiSchemaOnly: true,
  aiRawPrompt: "",
  aiScrubPreview: null,
  aiScrubbedSourcePrompt: null,
  aiApprovedForPreview: false,
  aiError: null,
  aiBusy: false,
  aiResult: null,

  loadInitialWorkspace: async () => {
    set({ startupStatus: "" });
    try {
      const [treeRes, secretsRes, vaultStatusRes, policyRes, envsRes, workspacesRes, globalsRes] =
        await Promise.allSettled([
          typeof listWorkspaceTree === "function" ? listWorkspaceTree() : Promise.resolve([]),
          typeof listVaultSecrets === "function" ? listVaultSecrets() : Promise.resolve([]),
          typeof getVaultStatus === "function" ? getVaultStatus() : Promise.resolve(null),
          typeof getTeamPolicy === "function" ? getTeamPolicy() : Promise.resolve(null),
          typeof listEnvironments === "function" ? listEnvironments() : Promise.resolve([]),
          typeof listWorkspaces === "function" ? listWorkspaces() : Promise.resolve(null),
          typeof getGlobalVariables === "function" ? getGlobalVariables() : Promise.resolve({}),
        ]);

      const patch: Partial<WorkspaceState> = {
        workspaceReady: true,
        startupStatus: "Workspace ready",
      };
      if (workspacesRes.status === "fulfilled" && workspacesRes.value) {
        patch.workspaces = workspacesRes.value.workspaces;
        patch.workspaceListError = null;
        if (workspacesRes.value.current) {
          const current = workspacesRes.value.current;
          patch.workspace = {
            ...current,
            path: current.path ?? workspacesRes.value.activePath ?? get().workspace.path,
          };
        }
      }
      if (treeRes.status === "fulfilled") {
        patch.tree = mergeTreePreservingDrafts(treeRes.value, get().tree);
      }
      if (secretsRes.status === "fulfilled") {
        patch.vaultSecrets = secretsRes.value;
      }
      if (vaultStatusRes.status === "fulfilled" && vaultStatusRes.value) {
        patch.vaultStatus = vaultStatusRes.value;
      }
      if (policyRes.status === "fulfilled" && policyRes.value) {
        patch.teamPolicy = policyRes.value;
      }
      if (globalsRes.status === "fulfilled" && globalsRes.value) {
        patch.globalVariables = globalsRes.value;
      }
      if (envsRes.status === "fulfilled" && envsRes.value.length > 0) {
        patch.environments = envsRes.value;
        patch.envVariables = envsToVariables(envsRes.value);
        const currentActive = get().activeEnv;
        if (!envsRes.value.some((e) => e.name === currentActive)) {
          patch.activeEnv =
            envsRes.value.find((e) => e.name === "sandbox")?.name ??
            envsRes.value.find((e) => !e.isProduction)?.name ??
            envsRes.value[0]?.name ??
            currentActive;
        }
      }
      set(patch);
    } catch {
      set({ workspaceReady: true, startupStatus: "Workspace ready" });
    }
  },

  setTheme: (theme) => set({ theme }),
  toggleTheme: () => set((state) => ({ theme: state.theme === "dark" ? "light" : "dark" })),
  setLocale: (locale) => set({ locale }),

  initWorkspace: async (path, name, template) => {
    const cfg =
      template !== undefined
        ? await initRadomeWorkspace(path, name, template)
        : await initRadomeWorkspace(path, name);
    useRadomeStore.getState().resetForWorkspaceChange();
    set({
      workspace: { ...cfg, path: cfg.path ?? path },
      runtimeEnvOverrides: {},
      revealedSecrets: {},
    });
    await Promise.allSettled([
      (async () => {
        const tree = await listWorkspaceTree();
        set({ tree });
      })(),
      get().refreshEnvironments(),
      get().refreshVaultStatus(),
      get().refreshTeamPolicy(),
      get().refreshWorkspaces(),
      get().refreshGlobalVariables(),
    ]);
    const envs = get().environments;
    if (envs.length > 0 && !envs.some((e) => e.name === get().activeEnv)) {
      set({
        activeEnv:
          envs.find((e) => e.name === "sandbox")?.name ??
          envs.find((e) => !e.isProduction)?.name ??
          envs[0]?.name ??
          "base",
      });
    }
  },

  updateActiveWorkspaceConfig: async (args) => {
    const updated = await updateWorkspaceConfig(args);
    set((state) => ({
      workspace: { ...state.workspace, ...updated, path: updated.path ?? state.workspace.path },
    }));
    await get().refreshWorkspaces();
    return updated;
  },

  openWorkspace: async (path) => {
    const cfg = await openRadomeWorkspace(path);
    useRadomeStore.getState().resetForWorkspaceChange();
    const tree = await listWorkspaceTree();
    set({
      workspace: { ...cfg, path: cfg.path ?? path },
      tree,
      runtimeEnvOverrides: {},
      revealedSecrets: {},
    });
    await Promise.allSettled([
      get().refreshEnvironments(),
      get().refreshVaultStatus(),
      get().refreshTeamPolicy(),
      get().refreshWorkspaces(),
      get().refreshGlobalVariables(),
    ]);
    const envs = get().environments;
    if (envs.length > 0 && !envs.some((e) => e.name === get().activeEnv)) {
      set({
        activeEnv:
          envs.find((e) => e.name === "sandbox")?.name ??
          envs.find((e) => !e.isProduction)?.name ??
          envs[0]?.name ??
          "base",
      });
    }
  },

  refreshWorkspaces: async () => {
    try {
      const list = await listWorkspaces();
      set({ workspaces: list.workspaces, workspaceListError: null });
    } catch (err) {
      set({ workspaceListError: err instanceof Error ? err.message : String(err) });
    }
  },

  switchWorkspace: async (path) => {
    try {
      await get().openWorkspace(path);
    } catch (err) {
      set({ workspaceListError: err instanceof Error ? err.message : String(err) });
      throw err;
    }
  },

  removeWorkspace: async (path) => {
    try {
      const list = await removeWorkspaceEntry(path);
      set({ workspaces: list.workspaces, workspaceListError: null });
    } catch (err) {
      set({ workspaceListError: err instanceof Error ? err.message : String(err) });
      throw err;
    }
  },

  setSidebarFilter: (sidebarFilter) => set({ sidebarFilter }),
  setActiveEnv: (activeEnv) => set({ activeEnv }),

  isActiveEnvProduction: () => {
    const { activeEnv, environments, teamPolicy } = get();
    const envMeta = environments.find((e) => e.name === activeEnv);
    if (envMeta) {
      return envMeta.isProduction || isProductionEnvName(activeEnv, teamPolicy.productionEnvNames);
    }
    return isProductionEnvName(activeEnv, teamPolicy.productionEnvNames);
  },

  getEffectiveEnvVars: (envName) => {
    const { activeEnv, envVariables, globalVariables, runtimeEnvOverrides } = get();
    const target = envName ?? activeEnv;
    const resolved: Record<string, string> = { ...globalVariables };
    for (const layer of ["base", target]) {
      for (const v of envVariables) {
        if (v.enabled && v.layer === layer && v.key.trim()) {
          resolved[v.key.trim()] = v.value;
        }
      }
    }
    return { ...resolved, ...runtimeEnvOverrides };
  },

  applyRuntimeEnvMutations: (mutations) => {
    if (!mutations || Object.keys(mutations).length === 0) return;
    set((state) => ({
      runtimeEnvOverrides: { ...state.runtimeEnvOverrides, ...mutations },
    }));
  },

  refreshGlobalVariables: async () => {
    try {
      const vars = await getGlobalVariables();
      set({ globalVariables: vars });
    } catch {
      // Preserve in-memory globals
    }
  },

  persistGlobalVariables: async (vars) => {
    const saved = await saveGlobalVariables(vars);
    set({ globalVariables: saved });
    return saved;
  },

  addEnvVariable: (layer) =>
    set((state) => ({
      envVariables: [
        ...state.envVariables,
        { id: `ev-${++envIdSeq}`, key: "", value: "", layer, enabled: true },
      ],
    })),

  updateEnvVariable: (id, patch) =>
    set((state) => ({
      envVariables: state.envVariables.map((v) => (v.id === id ? { ...v, ...patch } : v)),
    })),

  removeEnvVariable: (id) =>
    set((state) => ({
      envVariables: state.envVariables.filter((v) => v.id !== id),
    })),

  refreshEnvironments: async () => {
    try {
      const envs = await listEnvironments();
      if (envs.length > 0) {
        set({ environments: envs, envVariables: envsToVariables(envs) });
      }
    } catch {
      // Preserve in-memory defaults
    }
  },

  createEnvironment: async (name, isProduction) => {
    const clean = name.trim().toLowerCase().replace(/[^a-z0-9_-]/g, "-");
    if (!clean) return;
    const env: EnvironmentFileDto = {
      name: clean,
      isProduction,
      variables: { BASE_URL: isProduction ? "https://prod.example.invalid" : "http://127.0.0.1:4100" },
    };
    const saved = await saveEnvironment(env);
    set((state) => {
      const exists = state.environments.some((e) => e.name === saved.name);
      const nextEnvs = exists
        ? state.environments.map((e) => (e.name === saved.name ? saved : e))
        : [...state.environments, saved];
      const nextVars = [
        ...state.envVariables.filter((v) => v.layer !== saved.name),
        ...envsToVariables([saved]),
      ];
      return {
        environments: nextEnvs,
        envVariables: nextVars,
        activeEnv: saved.name,
      };
    });
  },

  persistEnvironment: async (name) => {
    const { environments, envVariables } = get();
    const existing = environments.find((e) => e.name === name);
    const variables: Record<string, string> = {};
    for (const v of envVariables) {
      if (v.enabled && v.layer === name && v.key.trim()) {
        variables[v.key.trim()] = v.value;
      }
    }
    const dto: EnvironmentFileDto = {
      name,
      isProduction: existing?.isProduction ?? isProductionEnvName(name),
      variables,
    };
    const saved = await saveEnvironment(dto);
    set((state) => ({
      environments: state.environments.some((e) => e.name === saved.name)
        ? state.environments.map((e) => (e.name === saved.name ? saved : e))
        : [...state.environments, saved],
    }));
  },

  toggleEnvironmentProduction: async (name) => {
    const { environments, envVariables } = get();
    const existing = environments.find((e) => e.name === name);
    const nextIsProd = !(existing?.isProduction ?? isProductionEnvName(name));
    const variables: Record<string, string> = {};
    for (const v of envVariables) {
      if (v.enabled && v.layer === name && v.key.trim()) {
        variables[v.key.trim()] = v.value;
      }
    }
    const saved = await saveEnvironment({ name, isProduction: nextIsProd, variables });
    set((state) => ({
      environments: state.environments.some((e) => e.name === saved.name)
        ? state.environments.map((e) => (e.name === saved.name ? saved : e))
        : [...state.environments, saved],
    }));
  },

  removeEnvironment: async (name) => {
    if (name === "base") return;
    await deleteEnvironment(name);
    set((state) => ({
      environments: state.environments.filter((e) => e.name !== name),
      envVariables: state.envVariables.filter((v) => v.layer !== name),
      activeEnv: state.activeEnv === name ? "base" : state.activeEnv,
    }));
  },

  addCollectionRequest: (req, folderPath) =>
    set((state) => {
      if (folderPath) {
        const res = insertRequestInFolder(state.tree, folderPath, req);
        if (res.inserted) {
          return { tree: res.nodes };
        }
      }
      return { tree: [...state.tree, req] };
    }),

  saveRequestToWorkspace: async (relativePath, spec) => {
    const savedNode = await saveWorkspaceRequest(relativePath, spec);
    try {
      const tree = await listWorkspaceTree();
      set({ tree: mergeTreePreservingDrafts(tree, get().tree, spec.id) });
    } catch {
      set((state) => ({ tree: [...state.tree, savedNode] }));
    }
    return savedNode;
  },

  deleteRequestFromWorkspace: async (id, relativePath) => {
    if (relativePath) {
      try {
        await deleteWorkspaceRequest(relativePath);
      } catch {
        // Still remove optimistically from local tree if draft
      }
    }
    set((state) => ({ tree: removeNodeById(state.tree, id) }));
  },

  deleteFolderFromWorkspace: async (id, relativePath) => {
    if (relativePath) {
      try {
        await deleteWorkspaceFolder(relativePath);
        const tree = await listWorkspaceTree();
        set({ tree: mergeTreePreservingDrafts(tree, get().tree) });
        return;
      } catch {
        // Fallback to local removal
      }
    }
    set((state) => ({ tree: removeNodeById(state.tree, id) }));
  },

  renameCollectionNode: (id, nextName) => {
    const clean = nextName.trim();
    if (!clean) return;
    set((state) => ({ tree: renameNodeById(state.tree, id, clean) }));
  },

  renameNodeInWorkspace: async (id, relativePath, nextName) => {
    const clean = nextName.trim();
    if (!clean) return;
    if (relativePath) {
      await renameWorkspaceNode(relativePath, clean);
      try {
        const tree = await listWorkspaceTree();
        set({ tree: mergeTreePreservingDrafts(tree, get().tree) });
        return;
      } catch {
        // fallback below
      }
    }
    set((state) => ({ tree: renameNodeById(state.tree, id, clean) }));
  },

  moveNodeInWorkspace: async (sourcePath, targetFolderPath) => {
    const moved = await moveWorkspaceNode(sourcePath, targetFolderPath);
    try {
      const tree = await listWorkspaceTree();
      set({ tree: mergeTreePreservingDrafts(tree, get().tree) });
    } catch {
      // keep existing tree on fallback
    }
    return moved;
  },

  duplicateCollectionRequest: (req) => {
    const copy: CollectionRequestItem = {
      ...req,
      id: `req-dup-${Date.now()}`,
      name: `${req.name} (Copy)`,
      relativePath: undefined,
    };
    set((state) => ({ tree: [...state.tree, copy] }));
    return copy;
  },

  duplicateRequestInWorkspace: async (req) => {
    if (req.relativePath) {
      const dupNode = await duplicateWorkspaceRequest(req.relativePath);
      try {
        const tree = await listWorkspaceTree();
        set({ tree: mergeTreePreservingDrafts(tree, get().tree) });
      } catch {
        set((state) => ({ tree: [...state.tree, dupNode] }));
      }
      if (dupNode.kind === "request") {
        return dupNode;
      }
    }
    return get().duplicateCollectionRequest(req);
  },

  createFolderInWorkspace: async (name, parentPath = "") => {
    const clean = name.trim();
    if (!clean) return;
    const cleanParent = parentPath.trim().replace(/^\/+|\/+$/g, "");
    const slug =
      clean
        .toLowerCase()
        .replace(/[^a-z0-9_-]+/g, "-")
        .replace(/^-+|-+$/g, "") || "folder";
    const fallbackPath = cleanParent ? `${cleanParent}/${slug}` : slug;
    try {
      const folder = await createWorkspaceFolder(cleanParent, clean);
      const tree = await listWorkspaceTree();
      const baseTree = tree.length > 0 ? tree : [...get().tree, folder];
      set({ tree: mergeTreePreservingDrafts(baseTree, get().tree) });
    } catch {
      set((state) => ({
        tree: [
          ...state.tree,
          {
            id: `fld-local-${Date.now()}`,
            kind: "folder",
            name: clean,
            children: [],
            relativePath: fallbackPath,
          },
        ],
      }));
    }
  },

  saveFolderMetadata: async (args) => {
    const updated = await saveFolderMeta(args);
    try {
      const tree = await listWorkspaceTree();
      set({ tree: mergeTreePreservingDrafts(tree, get().tree) });
    } catch {
      // ignore
    }
    return updated;
  },

  saveExampleToRequest: async (relativePath, example) => {
    const updated = await saveResponseExample(relativePath, example);
    try {
      const tree = await listWorkspaceTree();
      set({ tree: mergeTreePreservingDrafts(tree, get().tree) });
    } catch {
      // ignore
    }
    return updated;
  },

  deleteExampleFromRequest: async (relativePath, exampleId) => {
    await deleteResponseExample(relativePath, exampleId);
    try {
      const tree = await listWorkspaceTree();
      set({ tree: mergeTreePreservingDrafts(tree, get().tree) });
    } catch {
      // ignore
    }
  },

  serveExamplesAsMock: async (port) => {
    const next = await serveExamplesInMock(port);
    set({ mockServer: next });
    return next;
  },

  refreshVaultStatus: async () => {
    try {
      const vaultStatus = await getVaultStatus();
      set({ vaultStatus, vaultError: null });
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  refreshVaultSecrets: async () => {
    try {
      const [vaultSecrets, vaultStatus] = await Promise.all([
        listVaultSecrets(),
        typeof getVaultStatus === "function" ? getVaultStatus().catch(() => null) : Promise.resolve(null),
      ]);
      set((state) => ({
        vaultSecrets,
        vaultStatus: vaultStatus ?? state.vaultStatus,
        vaultError: null,
      }));
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  unlockOrInitVault: async (passphrase) => {
    try {
      const vaultStatus = await vaultUnlockOrInit(passphrase);
      const vaultSecrets = await listVaultSecrets();
      set({ vaultStatus, vaultSecrets, vaultError: null });
      return true;
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
      return false;
    }
  },

  lockVault: async () => {
    try {
      const vaultStatus = await vaultLock();
      set({ vaultStatus, vaultSecrets: [], revealedSecrets: {}, vaultError: null });
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  rotateVaultPassphrase: async (currentPassphrase, newPassphrase) => {
    try {
      const vaultStatus = await vaultRotatePassphrase(currentPassphrase, newPassphrase);
      set({ vaultStatus, vaultError: null });
      return true;
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
      return false;
    }
  },

  saveVaultSecret: async (name, value) => {
    try {
      await setVaultSecret(name, value);
      const [vaultSecrets, vaultStatus] = await Promise.all([
        listVaultSecrets(),
        typeof getVaultStatus === "function" ? getVaultStatus().catch(() => null) : Promise.resolve(null),
      ]);
      set((state) => ({
        vaultSecrets,
        vaultStatus: vaultStatus ?? state.vaultStatus,
        vaultError: null,
      }));
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  toggleRevealSecret: async (name) => {
    const current = get().revealedSecrets;
    if (name in current) {
      const next = { ...current };
      delete next[name];
      set({ revealedSecrets: next });
      return;
    }
    try {
      const val = await revealVaultSecret(name);
      set((state) => ({
        revealedSecrets: { ...state.revealedSecrets, [name]: val },
        vaultError: null,
      }));
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  removeVaultSecret: async (name) => {
    try {
      await deleteVaultSecret(name);
      const [vaultSecrets, vaultStatus] = await Promise.all([
        listVaultSecrets(),
        typeof getVaultStatus === "function" ? getVaultStatus().catch(() => null) : Promise.resolve(null),
      ]);
      set((state) => {
        const nextRevealed = { ...state.revealedSecrets };
        delete nextRevealed[name];
        return {
          vaultSecrets,
          vaultStatus: vaultStatus ?? state.vaultStatus,
          revealedSecrets: nextRevealed,
          vaultError: null,
        };
      });
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  refreshTeamPolicy: async () => {
    try {
      const teamPolicy = await getTeamPolicy();
      set({ teamPolicy, teamError: null });
    } catch (err) {
      set({ teamError: err instanceof Error ? err.message : String(err) });
    }
  },

  updateTeamPolicy: async (policy) => {
    try {
      const saved = await saveTeamPolicy(policy);
      set((state) => ({
        teamPolicy: saved,
        workspace: { ...state.workspace, ai_policy: saved.aiPolicy },
        teamError: null,
      }));
    } catch (err) {
      set({ teamError: err instanceof Error ? err.message : String(err) });
    }
  },

  runExportTeamBundle: async (includeEncryptedVault) => {
    try {
      const exported = await exportTeamBundle(includeEncryptedVault);
      set({ lastTeamBundleExport: exported, teamError: null });
      return exported;
    } catch (err) {
      set({ teamError: err instanceof Error ? err.message : String(err) });
      return null;
    }
  },

  runImportTeamBundle: async (bundleJson, overwriteExisting) => {
    try {
      const imported = await importTeamBundle(bundleJson, overwriteExisting);
      set({ lastTeamBundleImport: imported, teamError: null });
      await Promise.allSettled([
        get().refreshTeamPolicy(),
        get().refreshEnvironments(),
        get().refreshVaultStatus(),
      ]);
      const tree = await listWorkspaceTree();
      set({ tree });
      return imported;
    } catch (err) {
      set({ teamError: err instanceof Error ? err.message : String(err) });
      return null;
    }
  },

  runPreviewMigration: async (format, rawContent) => {
    set({ migrationBusy: true, migrationError: null, migrationApplyResult: null });
    try {
      const preview = await previewMigration(format, rawContent);
      set({ migrationPreview: preview, migrationBusy: false });
    } catch (err) {
      set({
        migrationPreview: null,
        migrationError: err instanceof Error ? err.message : String(err),
        migrationBusy: false,
      });
    }
  },

  runApplyMigration: async (format, rawContent, storeSecretsInVault, targetFolder) => {
    set({ migrationBusy: true, migrationError: null });
    try {
      const result = await applyMigration(format, rawContent, storeSecretsInVault, targetFolder);
      const [tree] = await Promise.all([
        listWorkspaceTree(),
        get().refreshEnvironments(),
        get().refreshVaultSecrets(),
      ]);
      set({
        migrationApplyResult: result,
        tree,
        migrationBusy: false,
      });
    } catch (err) {
      set({
        migrationError: err instanceof Error ? err.message : String(err),
        migrationBusy: false,
      });
    }
  },

  clearMigrationState: () =>
    set({
      migrationPreview: null,
      migrationApplyResult: null,
      migrationError: null,
      migrationBusy: false,
    }),

  setRunnerFolderPath: (runnerFolderPath) => set({ runnerFolderPath }),

  runCollectionSuite: async (folderPath, envName, stopOnError = false, options) => {
    set({ runnerBusy: true, runnerError: null, runnerFolderPath: folderPath });
    try {
      const report = await runCollection(folderPath, envName, stopOnError, options);
      set({ runnerReport: report, runnerBusy: false });
    } catch (err) {
      set({
        runnerError: err instanceof Error ? err.message : String(err),
        runnerBusy: false,
      });
    }
  },

  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),
  setEnvDrawerOpen: (envDrawerOpen) => set({ envDrawerOpen }),
  setToolsDrawerOpen: (toolsDrawerOpen) => set({ toolsDrawerOpen }),
  setAiDrawerOpen: (aiDrawerOpen) => set({ aiDrawerOpen }),
  setMigrationModalOpen: (migrationModalOpen) => set({ migrationModalOpen }),
  setRunnerDrawerOpen: (runnerDrawerOpen) => set({ runnerDrawerOpen }),
  setSettingsModalOpen: (settingsModalOpen) => set({ settingsModalOpen }),
  setWorkspaceManagerOpen: (workspaceManagerOpen) => set({ workspaceManagerOpen }),
  setFolderSettingsTarget: (folderSettingsTarget) => set({ folderSettingsTarget }),
  setNetworkConsoleOpen: (networkConsoleOpen) => set({ networkConsoleOpen }),
  setLayoutSplit: (layoutSplit) => set({ layoutSplit }),
  toggleLayoutSplit: () =>
    set((state) => ({ layoutSplit: state.layoutSplit === "horizontal" ? "vertical" : "horizontal" })),

  runImportCollection: async (format, rawContent) => {
    const result = await importCollection(format, rawContent);
    set((state) => ({
      lastImportResult: result,
      tree: [...state.tree, ...result.requests],
    }));
  },

  runExportWorkspace: async (format, maskSecrets = true) => {
    const exported = await exportWorkspaceCollection(format, maskSecrets);
    set({ lastWorkspaceExport: exported });
    return exported;
  },

  runGenerateCollectionFromOpenApi: async (specYaml, targetFolder) => {
    const result = await generateCollectionFromOpenApi(specYaml, targetFolder);
    try {
      const tree = await listWorkspaceTree();
      set({ lastOpenApiSync: result, tree: mergeTreePreservingDrafts(tree, get().tree) });
    } catch {
      set({ lastOpenApiSync: result });
    }
    return result;
  },

  runGenerateOpenApiFromWorkspace: async (title, version) => {
    const yaml = await generateOpenApiFromWorkspace(title, version);
    set({ openApiSpec: yaml });
    return yaml;
  },

  runGenerateMockRoutesFromOpenApi: async (specYaml) => {
    const routes = await generateMockRoutesFromOpenApi(specYaml);
    set((state) => ({
      mockServer: { ...state.mockServer, routes },
    }));
    return routes;
  },

  setOpenApiSpec: (openApiSpec) => set({ openApiSpec }),

  runOpenApiLint: async () => {
    const issues = await lintOpenApiSpec(get().openApiSpec);
    set({ openApiIssues: issues });
  },

  setMockRoutes: (routes) =>
    set((state) => ({
      mockServer: { ...state.mockServer, routes },
    })),

  toggleMockServer: async (port) => {
    const { mockServer } = get();
    const next = mockServer.running
      ? await stopMockServer()
      : await startMockServer(port, mockServer.routes);
    set({ mockServer: next });
  },

  refreshGitStatus: async () => {
    const gitStatus = await gitWorkspaceStatus();
    set({ gitStatus });
  },

  setWorkspaceAiPolicy: (ai_policy) =>
    set((state) => ({
      workspace: { ...state.workspace, ai_policy },
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
      aiError: null,
    })),

  setAiProvider: (aiProvider) => {
    const defaults = PROVIDER_DEFAULTS[aiProvider];
    set({
      aiProvider,
      aiEndpoint: defaults.endpoint,
      aiModel: defaults.model,
      aiSchemaOnly: defaults.schemaOnlyDefault,
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
      aiError: null,
    });
  },

  setAiEndpoint: (aiEndpoint) =>
    set({
      aiEndpoint,
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
      aiError: null,
    }),

  setAiModel: (aiModel) =>
    set({
      aiModel,
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
    }),

  setAiWorkflow: (aiWorkflow) =>
    set({
      aiWorkflow,
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
    }),

  setAiSchemaOnly: (aiSchemaOnly) =>
    set({
      aiSchemaOnly,
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
    }),

  setAiRawPrompt: (aiRawPrompt) =>
    set({
      aiRawPrompt,
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
    }),

  setAiApprovedForPreview: (aiApprovedForPreview) => set({ aiApprovedForPreview }),

  runAiScrubPreview: async (effectivePrompt) => {
    const { workspace, aiEndpoint, aiModel, aiRawPrompt } = get();
    const prompt = effectivePrompt ?? aiRawPrompt;
    set({
      aiBusy: true,
      aiError: null,
      aiScrubPreview: null,
      aiScrubbedSourcePrompt: null,
      aiApprovedForPreview: false,
    });
    try {
      const preview = await previewAiScrub({
        policy: workspace.ai_policy,
        endpoint: aiEndpoint,
        model: aiModel,
        rawPrompt: prompt,
      });
      set({
        aiScrubPreview: preview,
        aiScrubbedSourcePrompt: prompt,
        aiBusy: false,
      });
    } catch (err) {
      set({
        aiScrubPreview: null,
        aiScrubbedSourcePrompt: null,
        aiApprovedForPreview: false,
        aiError: err instanceof Error ? err.message : String(err),
        aiBusy: false,
      });
    }
  },

  sendApprovedAiPrompt: async (expectedSourcePrompt) => {
    const {
      workspace,
      aiProvider,
      aiEndpoint,
      aiModel,
      aiWorkflow,
      aiSchemaOnly,
      aiScrubPreview,
      aiScrubbedSourcePrompt,
      aiApprovedForPreview,
    } = get();
    if (
      !aiScrubPreview ||
      !aiApprovedForPreview ||
      (expectedSourcePrompt !== undefined && aiScrubbedSourcePrompt !== expectedSourcePrompt)
    ) {
      set({
        aiError:
          "Dry-run scrub preview is missing or stale. Re-run Step 1 and approve before sending.",
      });
      return;
    }
    set({ aiBusy: true, aiError: null });
    try {
      const result = await sendScrubbedAiPrompt({
        policy: workspace.ai_policy,
        provider: aiProvider,
        endpoint: aiEndpoint,
        model: aiModel,
        workflow: aiWorkflow,
        schemaOnly: aiSchemaOnly,
        approvedScrubbedPrompt: aiScrubPreview.scrubbedPrompt,
        redactionCount: aiScrubPreview.redactionCount,
      });
      set({ aiResult: result, aiBusy: false });
    } catch (err) {
      set({
        aiError: err instanceof Error ? err.message : String(err),
        aiBusy: false,
      });
    }
  },
}));
