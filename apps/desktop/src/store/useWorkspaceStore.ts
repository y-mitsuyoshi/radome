import { create } from "zustand";
import { flattenEnvironmentRows } from "../lib/environmentUtils";
import {
  deleteVaultSecret,
  exportTeamBundle,
  gitWorkspaceStatus,
  importCollection,
  importTeamBundle,
  initRadomeWorkspace,
  lintOpenApiSpec,
  listVaultSecrets,
  listWorkspaceTree,
  loadWorkspaceEnvironments,
  openRadomeWorkspace,
  previewAiScrub,
  revealVaultSecret,
  saveWorkspaceEnvironment,
  sendScrubbedAiPrompt,
  setActiveEnvironment,
  setVaultSecret,
  startMockServer,
  stopMockServer,
  teamVaultCreate,
  teamVaultDeleteSecret,
  teamVaultList,
  teamVaultLock,
  teamVaultSetSecret,
  teamVaultStatus,
  teamVaultUnlock,
} from "../lib/tauri";
import type {
  AiProviderKind,
  AiSendResult,
  AiWorkflowKind,
  CollectionNode,
  CollectionRequestItem,
  EnvironmentDto,
  EnvironmentLayerName,
  EnvironmentVariable,
  GitWorkspaceStatus,
  ImportCollectionResult,
  ImportFormat,
  MockRouteConfig,
  MockServerState,
  OpenApiLintIssue,
  ScrubPreviewDto,
  TeamVaultStatus,
  VaultSecretEntry,
  WorkspaceAiPolicy,
  WorkspaceConfigDto,
} from "../lib/types";

function toErrorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function isWorkspaceConfigDto(value: unknown): value is WorkspaceConfigDto {
  if (!value || typeof value !== "object") {
    return false;
  }
  const cfg = value as Partial<WorkspaceConfigDto>;
  return (
    typeof cfg.schema_version === "number" &&
    typeof cfg.id === "string" &&
    typeof cfg.name === "string" &&
    typeof cfg.ai_policy === "string"
  );
}

const DEFAULT_TEAM_VAULT_PATH = ".radome/secrets.vault.enc";

const INITIAL_TEAM_VAULT: TeamVaultStatus = {
  exists: false,
  unlocked: false,
  path: null,
  secretNames: [],
};

export interface WorkspaceState {
  workspace: WorkspaceConfigDto;
  tree: CollectionNode[];
  sidebarFilter: string;
  activeEnv: EnvironmentLayerName;
  environments: EnvironmentDto[];
  envVariables: EnvironmentVariable[];
  envDirty: boolean;
  envBusy: boolean;
  envError: string | null;
  vaultSecrets: VaultSecretEntry[];
  revealedSecrets: Record<string, string>;
  vaultError: string | null;
  teamVault: TeamVaultStatus;
  teamVaultSecrets: VaultSecretEntry[];
  teamVaultError: string | null;
  bundleBusy: boolean;
  bundleMessage: string | null;
  bundleError: string | null;

  // Drawers & overlays
  commandPaletteOpen: boolean;
  envDrawerOpen: boolean;
  toolsDrawerOpen: boolean;
  aiDrawerOpen: boolean;

  // Tools
  lastImportResult: ImportCollectionResult | null;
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
  initWorkspace: (path: string, name: string) => Promise<void>;
  openWorkspace: (path: string) => Promise<void>;
  setSidebarFilter: (filter: string) => void;
  setActiveEnv: (env: EnvironmentLayerName) => Promise<void>;
  loadEnvironments: () => Promise<void>;
  saveEnvLayer: (layer: string) => Promise<void>;
  addEnvironment: (name: string) => Promise<void>;
  addEnvVariable: (layer: EnvironmentLayerName) => void;
  updateEnvVariable: (id: string, patch: Partial<Omit<EnvironmentVariable, "id">>) => void;
  removeEnvVariable: (id: string) => void;
  addCollectionRequest: (req: CollectionRequestItem) => void;

  // Vault
  refreshVaultSecrets: () => Promise<void>;
  saveVaultSecret: (name: string, value: string) => Promise<void>;
  toggleRevealSecret: (name: string) => Promise<void>;
  removeVaultSecret: (name: string) => Promise<void>;

  // Team vault & team bundle sharing
  refreshTeamVault: () => Promise<void>;
  createTeamVault: (passphrase: string) => Promise<void>;
  unlockTeamVault: (passphrase: string) => Promise<void>;
  lockTeamVault: () => Promise<void>;
  saveTeamVaultSecret: (name: string, value: string) => Promise<void>;
  removeTeamVaultSecret: (name: string) => Promise<void>;
  exportBundle: (outputPath: string, includeVault: boolean) => Promise<void>;
  importBundle: (
    inputPath: string,
    includeVault: boolean,
    overwriteVault: boolean,
  ) => Promise<void>;

  // Overlay toggles
  setCommandPaletteOpen: (open: boolean) => void;
  setEnvDrawerOpen: (open: boolean) => void;
  setToolsDrawerOpen: (open: boolean) => void;
  setAiDrawerOpen: (open: boolean) => void;

  // Tools actions
  runImportCollection: (format: ImportFormat, rawContent: string) => Promise<void>;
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

let envIdSeq = 10;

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
    endpoint: "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent",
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
  tree: [],
  sidebarFilter: "",
  activeEnv: "dev",
  environments: [],
  envVariables: [
    { id: "ev-1", key: "BASE_URL", value: "https://api.example.invalid", layer: "base", enabled: true },
    { id: "ev-2", key: "BASE_URL", value: "http://mock.invalid", layer: "dev", enabled: true },
    { id: "ev-3", key: "BASE_URL", value: "https://staging.example.invalid", layer: "staging", enabled: true },
    { id: "ev-4", key: "BASE_URL", value: "https://prod.example.invalid", layer: "prod", enabled: true },
    { id: "ev-5", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
  ],
  envDirty: false,
  envBusy: false,
  envError: null,
  vaultSecrets: [],
  revealedSecrets: {},
  vaultError: null,
  teamVault: { ...INITIAL_TEAM_VAULT, secretNames: [] },
  teamVaultSecrets: [],
  teamVaultError: null,
  bundleBusy: false,
  bundleMessage: null,
  bundleError: null,

  commandPaletteOpen: false,
  envDrawerOpen: false,
  toolsDrawerOpen: false,
  aiDrawerOpen: false,

  lastImportResult: null,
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
    const [treeResult, vaultResult, envResult, teamResult] = await Promise.allSettled([
      listWorkspaceTree(),
      listVaultSecrets(),
      loadWorkspaceEnvironments(),
      teamVaultStatus(),
    ]);
    const patch: Partial<WorkspaceState> = {};
    if (treeResult.status === "fulfilled") {
      patch.tree = treeResult.value;
    }
    if (vaultResult.status === "fulfilled") {
      patch.vaultSecrets = vaultResult.value;
    }
    if (envResult.status === "fulfilled") {
      const dto = envResult.value;
      patch.environments = dto.environments;
      patch.activeEnv = dto.activeEnv;
      if (dto.environments.length > 0) {
        patch.envVariables = flattenEnvironmentRows(dto.environments);
      }
      patch.envDirty = false;
      patch.envError = null;
    } else {
      // Backend may not have the env commands yet: keep default env options/rows.
      patch.envError = toErrorMessage(envResult.reason);
    }
    if (teamResult.status === "fulfilled") {
      patch.teamVault = teamResult.value;
      patch.teamVaultError = null;
      if (teamResult.value.unlocked) {
        try {
          patch.teamVaultSecrets = await teamVaultList();
        } catch (err) {
          patch.teamVaultError = toErrorMessage(err);
        }
      } else {
        patch.teamVaultSecrets = [];
      }
    } else {
      patch.teamVaultError = toErrorMessage(teamResult.reason);
    }
    set(patch);
  },

  initWorkspace: async (path, name) => {
    const cfg = await initRadomeWorkspace(path, name);
    set({ workspace: { ...cfg, path } });
    await Promise.allSettled([get().loadEnvironments(), get().refreshTeamVault()]);
  },

  openWorkspace: async (path) => {
    const cfg = await openRadomeWorkspace(path);
    const tree = await listWorkspaceTree();
    set({ workspace: { ...cfg, path }, tree });
    await Promise.allSettled([get().loadEnvironments(), get().refreshTeamVault()]);
  },

  setSidebarFilter: (sidebarFilter) => set({ sidebarFilter }),

  setActiveEnv: async (env) => {
    const previous = get().activeEnv;
    set({ activeEnv: env, envError: null });
    try {
      const dto = await setActiveEnvironment(env);
      set((state) => ({
        activeEnv: dto.activeEnv,
        environments: dto.environments,
        envVariables:
          state.envDirty || dto.environments.length === 0
            ? state.envVariables
            : flattenEnvironmentRows(dto.environments),
        envError: null,
      }));
    } catch (err) {
      set({ activeEnv: previous, envError: toErrorMessage(err) });
    }
  },

  loadEnvironments: async () => {
    set({ envBusy: true, envError: null });
    try {
      const dto = await loadWorkspaceEnvironments();
      set((state) => ({
        environments: dto.environments,
        activeEnv: dto.activeEnv,
        envVariables:
          dto.environments.length > 0
            ? flattenEnvironmentRows(dto.environments)
            : state.envVariables,
        envDirty: false,
        envBusy: false,
        envError: null,
      }));
    } catch (err) {
      set({ envBusy: false, envError: toErrorMessage(err) });
    }
  },

  saveEnvLayer: async (layer) => {
    const variables: Record<string, string> = {};
    for (const row of get().envVariables) {
      if (row.layer !== layer || !row.enabled) {
        continue;
      }
      const key = row.key.trim();
      if (!key) {
        continue;
      }
      // Duplicate keys within a layer: the later row wins.
      variables[key] = row.value;
    }
    set({ envBusy: true, envError: null });
    try {
      const dto = await saveWorkspaceEnvironment(layer, variables);
      set((state) => {
        const otherRows = state.envVariables.filter((v) => v.layer !== layer);
        const savedRows = flattenEnvironmentRows([dto]);
        const exists = state.environments.some((e) => e.name === dto.name);
        return {
          environments: exists
            ? state.environments.map((e) => (e.name === dto.name ? dto : e))
            : [...state.environments, dto],
          envVariables: [...otherRows, ...savedRows],
          envDirty: false,
          envBusy: false,
          envError: null,
        };
      });
    } catch (err) {
      set({ envBusy: false, envError: toErrorMessage(err) });
    }
  },

  addEnvironment: async (name) => {
    const cleanName = name.trim();
    if (!cleanName) {
      set({ envError: "Environment name is required." });
      return;
    }
    if (get().environments.some((e) => e.name === cleanName)) {
      set({ envError: `Environment "${cleanName}" already exists.` });
      return;
    }
    set({ envBusy: true, envError: null });
    try {
      const dto = await saveWorkspaceEnvironment(cleanName, {});
      set((state) => ({
        environments: state.environments.some((e) => e.name === dto.name)
          ? state.environments.map((e) => (e.name === dto.name ? dto : e))
          : [...state.environments, dto],
        envBusy: false,
        envError: null,
      }));
    } catch (err) {
      set({ envBusy: false, envError: toErrorMessage(err) });
    }
  },

  addEnvVariable: (layer) =>
    set((state) => ({
      envVariables: [
        ...state.envVariables,
        { id: `ev-${++envIdSeq}`, key: "", value: "", layer, enabled: true },
      ],
      envDirty: true,
    })),

  updateEnvVariable: (id, patch) =>
    set((state) => ({
      envVariables: state.envVariables.map((v) => (v.id === id ? { ...v, ...patch } : v)),
      envDirty: true,
    })),

  removeEnvVariable: (id) =>
    set((state) => ({
      envVariables: state.envVariables.filter((v) => v.id !== id),
      envDirty: true,
    })),

  addCollectionRequest: (req) =>
    set((state) => ({
      tree: [...state.tree, req],
    })),

  refreshVaultSecrets: async () => {
    try {
      const vaultSecrets = await listVaultSecrets();
      set({ vaultSecrets, vaultError: null });
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  saveVaultSecret: async (name, value) => {
    try {
      await setVaultSecret(name, value);
      const vaultSecrets = await listVaultSecrets();
      set({ vaultSecrets, vaultError: null });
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
      const vaultSecrets = await listVaultSecrets();
      set((state) => {
        const nextRevealed = { ...state.revealedSecrets };
        delete nextRevealed[name];
        return { vaultSecrets, revealedSecrets: nextRevealed, vaultError: null };
      });
    } catch (err) {
      set({ vaultError: err instanceof Error ? err.message : String(err) });
    }
  },

  refreshTeamVault: async () => {
    try {
      const status = await teamVaultStatus();
      let teamVaultSecrets: VaultSecretEntry[] = [];
      if (status.unlocked) {
        teamVaultSecrets = await teamVaultList();
      }
      set({ teamVault: status, teamVaultSecrets, teamVaultError: null });
    } catch (err) {
      set({ teamVaultError: toErrorMessage(err) });
    }
  },

  createTeamVault: async (passphrase) => {
    set({ teamVaultError: null });
    try {
      const status = await teamVaultCreate(passphrase);
      const teamVaultSecrets = status.unlocked ? await teamVaultList() : [];
      set({ teamVault: status, teamVaultSecrets, teamVaultError: null });
    } catch (err) {
      set({ teamVaultError: toErrorMessage(err) });
    }
  },

  unlockTeamVault: async (passphrase) => {
    set({ teamVaultError: null });
    try {
      const status = await teamVaultUnlock(passphrase);
      const teamVaultSecrets = status.unlocked ? await teamVaultList() : [];
      set({ teamVault: status, teamVaultSecrets, teamVaultError: null });
    } catch (err) {
      set({ teamVaultError: toErrorMessage(err) });
    }
  },

  lockTeamVault: async () => {
    set({ teamVaultError: null });
    try {
      const status = await teamVaultLock();
      set({ teamVault: status, teamVaultSecrets: [], teamVaultError: null });
    } catch (err) {
      set({ teamVaultError: toErrorMessage(err) });
    }
  },

  saveTeamVaultSecret: async (name, value) => {
    set({ teamVaultError: null });
    try {
      const entry = await teamVaultSetSecret(name, value);
      set((state) => {
        const next = [
          ...state.teamVaultSecrets.filter((s) => s.name !== entry.name),
          entry,
        ].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
        return {
          teamVaultSecrets: next,
          teamVault: {
            ...state.teamVault,
            exists: true,
            unlocked: true,
            secretNames: next.map((s) => s.name),
          },
          teamVaultError: null,
        };
      });
    } catch (err) {
      set({ teamVaultError: toErrorMessage(err) });
    }
  },

  removeTeamVaultSecret: async (name) => {
    set({ teamVaultError: null });
    try {
      await teamVaultDeleteSecret(name);
      set((state) => {
        const next = state.teamVaultSecrets.filter((s) => s.name !== name);
        return {
          teamVaultSecrets: next,
          teamVault: {
            ...state.teamVault,
            secretNames: next.map((s) => s.name),
          },
          teamVaultError: null,
        };
      });
    } catch (err) {
      set({ teamVaultError: toErrorMessage(err) });
    }
  },

  exportBundle: async (outputPath, includeVault) => {
    set({ bundleBusy: true, bundleMessage: null, bundleError: null });
    try {
      const summary = await exportTeamBundle({ outputPath, includeVault });
      set({
        bundleBusy: false,
        bundleError: null,
        bundleMessage: `Exported ${summary.fileCount} files (vault: ${summary.includedVault ? "included" : "excluded"}) -> ${summary.path} (${summary.bytes} bytes)`,
      });
    } catch (err) {
      set({ bundleBusy: false, bundleMessage: null, bundleError: toErrorMessage(err) });
    }
  },

  importBundle: async (inputPath, includeVault, overwriteVault) => {
    set({ bundleBusy: true, bundleMessage: null, bundleError: null });
    try {
      const summary = await importTeamBundle({ inputPath, includeVault, overwriteVault });
      const vaultNote = summary.vaultImported
        ? "; vault imported"
        : summary.vaultSkippedExisting
          ? "; vault skipped (already exists)"
          : "; vault not imported";
      set((state) => ({
        bundleBusy: false,
        bundleError: null,
        bundleMessage: `Imported ${summary.fileCount} files -> ${summary.path} (${summary.bytes} bytes)${vaultNote}`,
        ...(summary.vaultImported
          ? {
              teamVault: {
                exists: true,
                unlocked: false,
                path: state.teamVault.path ?? DEFAULT_TEAM_VAULT_PATH,
                secretNames: [],
              },
              teamVaultSecrets: [],
            }
          : {}),
      }));

      // The import may have replaced workspace files (environments, collections,
      // workspace.yaml / ai_policy): refresh frontend state from the backend.
      // Refresh failures are isolated so the import success result is preserved.
      const workspacePath = get().workspace.path;
      const refreshes: Array<Promise<unknown>> = [
        Promise.resolve().then(() => get().loadEnvironments()),
        Promise.resolve().then(() => get().refreshTeamVault()),
        Promise.resolve()
          .then(() => listWorkspaceTree())
          .then((tree) => {
            if (Array.isArray(tree)) {
              set({ tree });
            }
          }),
      ];
      if (workspacePath) {
        refreshes.push(
          Promise.resolve()
            .then(() => openRadomeWorkspace(workspacePath))
            .then((cfg) => {
              if (isWorkspaceConfigDto(cfg)) {
                set({ workspace: { ...cfg, path: workspacePath } });
              }
            }),
        );
      }
      await Promise.allSettled(refreshes);
    } catch (err) {
      set({ bundleBusy: false, bundleMessage: null, bundleError: toErrorMessage(err) });
    }
  },

  setCommandPaletteOpen: (commandPaletteOpen) => set({ commandPaletteOpen }),
  setEnvDrawerOpen: (envDrawerOpen) => set({ envDrawerOpen }),
  setToolsDrawerOpen: (toolsDrawerOpen) => set({ toolsDrawerOpen }),
  setAiDrawerOpen: (aiDrawerOpen) => set({ aiDrawerOpen }),

  runImportCollection: async (format, rawContent) => {
    const result = await importCollection(format, rawContent);
    set((state) => ({
      lastImportResult: result,
      tree: [...state.tree, ...result.requests],
    }));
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
