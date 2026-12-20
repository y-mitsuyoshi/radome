import { create } from "zustand";
import {
  deleteVaultSecret,
  gitWorkspaceStatus,
  importCollection,
  initRadomeWorkspace,
  lintOpenApiSpec,
  listVaultSecrets,
  listWorkspaceTree,
  openRadomeWorkspace,
  previewAiScrub,
  revealVaultSecret,
  sendScrubbedAiPrompt,
  setVaultSecret,
  startMockServer,
  stopMockServer,
} from "../lib/tauri";
import type {
  AiProviderKind,
  AiSendResult,
  AiWorkflowKind,
  CollectionNode,
  CollectionRequestItem,
  EnvironmentLayerName,
  EnvironmentVariable,
  GitWorkspaceStatus,
  ImportCollectionResult,
  ImportFormat,
  MockRouteConfig,
  MockServerState,
  OpenApiLintIssue,
  ScrubPreviewDto,
  VaultSecretEntry,
  WorkspaceAiPolicy,
  WorkspaceConfigDto,
} from "../lib/types";

interface WorkspaceState {
  workspace: WorkspaceConfigDto;
  tree: CollectionNode[];
  sidebarFilter: string;
  activeEnv: EnvironmentLayerName;
  envVariables: EnvironmentVariable[];
  vaultSecrets: VaultSecretEntry[];
  revealedSecrets: Record<string, string>;
  vaultError: string | null;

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
  setActiveEnv: (env: EnvironmentLayerName) => void;
  addEnvVariable: (layer: EnvironmentLayerName) => void;
  updateEnvVariable: (id: string, patch: Partial<Omit<EnvironmentVariable, "id">>) => void;
  removeEnvVariable: (id: string) => void;
  addCollectionRequest: (req: CollectionRequestItem) => void;

  // Vault
  refreshVaultSecrets: () => Promise<void>;
  saveVaultSecret: (name: string, value: string) => Promise<void>;
  toggleRevealSecret: (name: string) => Promise<void>;
  removeVaultSecret: (name: string) => Promise<void>;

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
  envVariables: [
    { id: "ev-1", key: "BASE_URL", value: "https://api.example.invalid", layer: "base", enabled: true },
    { id: "ev-2", key: "BASE_URL", value: "http://mock.invalid", layer: "dev", enabled: true },
    { id: "ev-3", key: "BASE_URL", value: "https://staging.example.invalid", layer: "staging", enabled: true },
    { id: "ev-4", key: "BASE_URL", value: "https://prod.example.invalid", layer: "prod", enabled: true },
    { id: "ev-5", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
  ],
  vaultSecrets: [],
  revealedSecrets: {},
  vaultError: null,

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
    try {
      const [tree, vaultSecrets] = await Promise.all([
        listWorkspaceTree(),
        listVaultSecrets(),
      ]);
      set({ tree, vaultSecrets });
    } catch {
      // Keep graceful defaults when backend commands are not yet wired.
    }
  },

  initWorkspace: async (path, name) => {
    const cfg = await initRadomeWorkspace(path, name);
    set({ workspace: { ...cfg, path } });
  },

  openWorkspace: async (path) => {
    const cfg = await openRadomeWorkspace(path);
    const tree = await listWorkspaceTree();
    set({ workspace: { ...cfg, path }, tree });
  },

  setSidebarFilter: (sidebarFilter) => set({ sidebarFilter }),
  setActiveEnv: (activeEnv) => set({ activeEnv }),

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
