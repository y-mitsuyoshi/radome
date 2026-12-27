import { create } from "zustand";
import * as tauriApi from "../lib/tauri";
import {
  applyQueryParamsToUrl,
  buildQuickJsScriptContextJson,
  createQueryParamId,
  evaluateAssertions,
  evaluateJsonPath,
  folderPathFromRequestPath,
  parseCurlCommand,
  syncQueryParamsFromUrl,
} from "../lib/responseUtils";

function getOptionalTauriFn<K extends keyof typeof tauriApi>(key: K): (typeof tauriApi)[K] | null {
  try {
    const fn = tauriApi[key];
    return typeof fn === "function" ? fn : null;
  } catch {
    return null;
  }
}
import { useWorkspaceStore } from "./useWorkspaceStore";
import type {
  AssertionResult,
  AssertionRule,
  AuthConfig,
  BodyMode,
  ChainExtractionRule,
  CollectionRequestItem,
  CookieEntry,
  ExecuteHttpArgs,
  ExecutionHistoryEntry,
  ExecutionSummary,
  FolderInheritanceDto,
  GraphQlSavedConfigDto,
  GrpcSavedConfigDto,
  KeyValueRow,
  McpSavedConfigDto,
  MultipartFieldDto,
  ProtocolKind,
  ProxyConfig,
  RequestSettingsDto,
  SavedResponseExampleDto,
  ScriptExecutionReport,
  SseSavedConfigDto,
  TlsConfig,
  WebSocketSavedConfigDto,
} from "../lib/types";

export interface HeaderRow {
  id: string;
  name: string;
  value: string;
  enabled: boolean;
}

export interface RequestTab {
  id: string;
  title: string;
  relativePath: string | null;
  dirty: boolean;
  protocol: ProtocolKind;
  method: string;
  url: string;
  queryParams: KeyValueRow[];
  headers: HeaderRow[];
  body: string;
  bodyMode: BodyMode;
  formRows: KeyValueRow[];
  binaryFilePath?: string;
  binaryFileName: string;
  binaryDataBase64: string | null;
  binaryContentType: string;
  binaryPreviewDataUrl: string | null;
  auth: AuthConfig;
  tls: TlsConfig;
  proxy: ProxyConfig;
  settings?: RequestSettingsDto;
  examples?: SavedResponseExampleDto[];
  inheritedFromFolder?: FolderInheritanceDto | null;
  graphqlConfig?: GraphQlSavedConfigDto;
  grpcConfig?: GrpcSavedConfigDto;
  wsConfig?: WebSocketSavedConfigDto;
  sseConfig?: SseSavedConfigDto;
  mcpConfig?: McpSavedConfigDto;
  assertions: AssertionRule[];
  chainRules: ChainExtractionRule[];
  preScript: string;
  postScript: string;
  response: ExecutionSummary | null;
  assertionResults: AssertionResult[];
}

export interface PendingProdConfirmation {
  envName: string;
  method: string;
  url: string;
}

const DEFAULT_AUTH: AuthConfig = { type: "none" };
const DEFAULT_TLS: TlsConfig = {
  caCertPath: "",
  clientCertPath: "",
  clientKeyPath: "",
  dangerSkipVerifyForHost: null,
};
const DEFAULT_PROXY: ProxyConfig = {
  enabled: false,
  url: "",
  noProxy: "localhost,127.0.0.1",
};
const DEFAULT_SETTINGS: RequestSettingsDto = {
  followRedirects: true,
  maxRedirects: 10,
  timeoutMs: 30000,
  useCookieJar: true,
  tlsSkipVerifyHost: "",
};

const DEFAULT_PRE_SCRIPT =
  '// QuickJS sandbox (32 MiB / 3000 ms) — no fs/shell/env\n// radome.env.set("TRACE_ID", "trc_01");\n';
const DEFAULT_POST_SCRIPT =
  '// Post-response script runs after receiving response\n// radome.assert(response.status < 400, "Expected 2xx/3xx");\n';

const MUTATING_METHODS = new Set(["POST", "PUT", "PATCH", "DELETE"]);

function hasExecutableScriptCode(script: string): boolean {
  const stripped = script
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .split("\n")
    .map((line) => line.replace(/\/\/.*$/, "").trim())
    .filter((line) => line.length > 0);
  return stripped.length > 0;
}

interface RadomeState {
  // Multi-tab state
  tabs: RequestTab[];
  activeTabId: string;
  activeRequestTitle: string;
  activeRelativePath: string | null;
  activeTabDirty: boolean;

  // Active request state (mirrors active tab for seamless access)
  protocol: ProtocolKind;
  method: string;
  url: string;
  queryParams: KeyValueRow[];
  headers: HeaderRow[];
  body: string;
  bodyMode: BodyMode;
  formRows: KeyValueRow[];
  binaryFilePath: string;
  binaryFileName: string;
  binaryDataBase64: string | null;
  binaryContentType: string;
  binaryPreviewDataUrl: string | null;
  auth: AuthConfig;
  tls: TlsConfig;
  proxy: ProxyConfig;
  settings: RequestSettingsDto;
  examples: SavedResponseExampleDto[];
  inheritedFromFolder: FolderInheritanceDto | null;
  graphqlConfig: GraphQlSavedConfigDto;
  grpcConfig: GrpcSavedConfigDto;
  wsConfig: WebSocketSavedConfigDto;
  sseConfig: SseSavedConfigDto;
  mcpConfig: McpSavedConfigDto;
  cookies: CookieEntry[];
  useCookieJar: boolean;
  assertions: AssertionRule[];
  assertionResults: AssertionResult[];
  chainRules: ChainExtractionRule[];
  preScript: string;
  postScript: string;
  scriptReports: ScriptExecutionReport[];
  isSending: boolean;
  error: string | null;
  toastMessage: string | null;
  pendingProdConfirm: PendingProdConfirmation | null;
  response: ExecutionSummary | null;
  history: ExecutionHistoryEntry[];
  diffBaselineId: string | null;

  // Tab actions
  openNewTab: (initial?: Partial<RequestTab>) => string;
  switchTab: (tabId: string) => void;
  resetForWorkspaceChange: () => void;
  closeTab: (tabId: string) => void;
  markActiveTabClean: (relativePath?: string | null, title?: string) => void;
  renameActiveTab: (title: string) => void;

  // Request setters
  setProtocol: (protocol: ProtocolKind) => void;
  setMethod: (method: string) => void;
  setUrl: (url: string) => void;
  setBody: (body: string) => void;
  setBodyMode: (mode: BodyMode) => void;
  setBinaryFileName: (name: string) => void;
  setBinaryUpload: (payload: {
    fileName: string;
    dataBase64: string;
    contentType: string;
    previewDataUrl?: string | null;
  }) => void;
  clearBinaryUpload: () => void;
  setBinaryContentType: (contentType: string) => void;
  setAuth: (patch: Partial<AuthConfig>) => void;
  setTls: (patch: Partial<TlsConfig>) => void;
  setProxy: (patch: Partial<ProxyConfig>) => void;
  setRequestSettings: (patch: Partial<RequestSettingsDto>) => void;
  setExamples: (examples: SavedResponseExampleDto[]) => void;
  setGraphqlConfig: (patch: Partial<GraphQlSavedConfigDto>) => void;
  setGrpcConfig: (patch: Partial<GrpcSavedConfigDto>) => void;
  setWsConfig: (patch: Partial<WebSocketSavedConfigDto>) => void;
  setSseConfig: (patch: Partial<SseSavedConfigDto>) => void;
  setMcpConfig: (patch: Partial<McpSavedConfigDto>) => void;
  setUseCookieJar: (enabled: boolean) => void;
  setToastMessage: (msg: string | null) => void;

  // Presets & cURL paste
  applyHeaderPreset: (presetHeaders: Array<[string, string]>) => void;
  importFromCurlPaste: (rawText: string) => boolean;

  // Tables
  addQueryParam: () => void;
  updateQueryParam: (id: string, patch: Partial<Omit<KeyValueRow, "id">>) => void;
  removeQueryParam: (id: string) => void;
  addHeader: () => void;
  updateHeader: (id: string, patch: Partial<Omit<HeaderRow, "id">>) => void;
  removeHeader: (id: string) => void;
  addFormRow: (kind?: "text" | "file") => void;
  updateFormRow: (id: string, patch: Partial<Omit<KeyValueRow, "id">>) => void;
  removeFormRow: (id: string) => void;

  // Cookies
  refreshCookies: () => Promise<void>;
  addCookie: () => void;
  updateCookie: (id: string, patch: Partial<Omit<CookieEntry, "id">>) => void;
  removeCookie: (id: string) => void;
  persistCookie: (id: string) => Promise<void>;
  clearAllCookies: () => Promise<void>;

  // Assertions & chaining
  addAssertion: () => void;
  updateAssertion: (id: string, patch: Partial<Omit<AssertionRule, "id">>) => void;
  removeAssertion: (id: string) => void;
  addChainRule: () => void;
  updateChainRule: (id: string, patch: Partial<Omit<ChainExtractionRule, "id">>) => void;
  removeChainRule: (id: string) => void;
  setPreScript: (code: string) => void;
  setPostScript: (code: string) => void;
  addScriptReport: (report: ScriptExecutionReport) => void;

  // Execution & history
  setResponseFromProtocol: (
    summary: ExecutionSummary,
    protocol: ProtocolKind,
    methodLabel: string,
  ) => void;
  inspectHistoryEntry: (entry: ExecutionHistoryEntry) => void;
  setDiffBaselineId: (executionId: string | null) => void;
  loadFromCollectionRequest: (
    req: Partial<CollectionRequestItem> & {
      protocol: ProtocolKind;
      method: string;
      url: string;
    },
  ) => void;
  confirmProdSend: () => Promise<void>;
  cancelProdSend: () => void;
  sendRequest: (options?: { bypassProdConfirm?: boolean }) => Promise<void>;
}

let headerIdCounter = 1;
let rowIdCounter = 100;
let tabIdCounter = 1;

function nextHeaderId(existing: readonly HeaderRow[]): string {
  let candidate: string;
  do {
    headerIdCounter += 1;
    candidate = `hdr-${headerIdCounter}`;
  } while (existing.some((header) => header.id === candidate));
  return candidate;
}

function nextRowId(prefix: string): string {
  rowIdCounter += 1;
  return `${prefix}-${rowIdCounter}`;
}

function nextTabId(): string {
  tabIdCounter += 1;
  return `tab-${tabIdCounter}`;
}

function defaultHeaders(): HeaderRow[] {
  return [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }];
}

function defaultAssertions(): AssertionRule[] {
  return [
    {
      id: "asrt-1",
      target: "status",
      expression: "",
      operator: "eq",
      expected: "200",
      enabled: true,
    },
    {
      id: "asrt-2",
      target: "latency_ms",
      expression: "",
      operator: "lt",
      expected: "500",
      enabled: true,
    },
  ];
}

function createInitialTab(overrides: Partial<RequestTab> = {}): RequestTab {
  return {
    id: overrides.id ?? "tab-1",
    title: overrides.title ?? "Untitled Request",
    relativePath: overrides.relativePath ?? null,
    dirty: overrides.dirty ?? false,
    protocol: overrides.protocol ?? "http",
    method: overrides.method ?? "GET",
    url: overrides.url ?? "",
    queryParams: overrides.queryParams ?? [],
    headers: overrides.headers ?? defaultHeaders(),
    body: overrides.body ?? '{\n  "hello": "radome"\n}',
    bodyMode: overrides.bodyMode ?? "json",
    formRows: overrides.formRows ?? [
      { id: "frm-1", name: "grant_type", value: "client_credentials", enabled: true, kind: "text" },
    ],
    binaryFilePath: overrides.binaryFilePath ?? "",
    binaryFileName: overrides.binaryFileName ?? "",
    binaryDataBase64: overrides.binaryDataBase64 ?? null,
    binaryContentType: overrides.binaryContentType ?? "application/octet-stream",
    binaryPreviewDataUrl: overrides.binaryPreviewDataUrl ?? null,
    auth: overrides.auth ?? { ...DEFAULT_AUTH },
    tls: overrides.tls ?? { ...DEFAULT_TLS },
    proxy: overrides.proxy ?? { ...DEFAULT_PROXY },
    settings: overrides.settings ?? { ...DEFAULT_SETTINGS },
    examples: overrides.examples ?? [],
    inheritedFromFolder: overrides.inheritedFromFolder ?? null,
    graphqlConfig: overrides.graphqlConfig ?? {},
    grpcConfig: overrides.grpcConfig ?? {},
    wsConfig: overrides.wsConfig ?? {},
    sseConfig: overrides.sseConfig ?? {},
    mcpConfig: overrides.mcpConfig ?? {},
    assertions: overrides.assertions ?? defaultAssertions(),
    chainRules: overrides.chainRules ?? [
      {
        id: "chn-1",
        variableName: "AUTH_TOKEN",
        sourceRequestId: "req-create-session",
        jsonPath: "$.token",
        enabled: false,
      },
    ],
    preScript: overrides.preScript ?? DEFAULT_PRE_SCRIPT,
    postScript: overrides.postScript ?? DEFAULT_POST_SCRIPT,
    response: overrides.response ?? null,
    assertionResults: overrides.assertionResults ?? [],
  };
}

function snapshotActiveTab(state: RadomeState): RequestTab {
  return {
    id: state.activeTabId,
    title: state.activeRequestTitle,
    relativePath: state.activeRelativePath,
    dirty: state.activeTabDirty,
    protocol: state.protocol,
    method: state.method,
    url: state.url,
    queryParams: state.queryParams,
    headers: state.headers,
    body: state.body,
    bodyMode: state.bodyMode,
    formRows: state.formRows,
    binaryFilePath: state.binaryFilePath,
    binaryFileName: state.binaryFileName,
    binaryDataBase64: state.binaryDataBase64,
    binaryContentType: state.binaryContentType,
    binaryPreviewDataUrl: state.binaryPreviewDataUrl,
    auth: state.auth,
    tls: state.tls,
    proxy: state.proxy,
    settings: state.settings,
    examples: state.examples,
    inheritedFromFolder: state.inheritedFromFolder,
    graphqlConfig: state.graphqlConfig,
    grpcConfig: state.grpcConfig,
    wsConfig: state.wsConfig,
    sseConfig: state.sseConfig,
    mcpConfig: state.mcpConfig,
    assertions: state.assertions,
    chainRules: state.chainRules,
    preScript: state.preScript,
    postScript: state.postScript,
    response: state.response,
    assertionResults: state.assertionResults,
  };
}

function applyTabToState(tab: RequestTab): Partial<RadomeState> {
  return {
    activeTabId: tab.id,
    activeRequestTitle: tab.title,
    activeRelativePath: tab.relativePath,
    activeTabDirty: tab.dirty,
    protocol: tab.protocol,
    method: tab.method,
    url: tab.url,
    queryParams: tab.queryParams,
    headers: tab.headers,
    body: tab.body,
    bodyMode: tab.bodyMode,
    formRows: tab.formRows,
    binaryFilePath: tab.binaryFilePath ?? "",
    binaryFileName: tab.binaryFileName,
    binaryDataBase64: tab.binaryDataBase64,
    binaryContentType: tab.binaryContentType,
    binaryPreviewDataUrl: tab.binaryPreviewDataUrl,
    auth: tab.auth,
    tls: tab.tls,
    proxy: tab.proxy,
    settings: tab.settings ?? { ...DEFAULT_SETTINGS },
    examples: tab.examples ?? [],
    inheritedFromFolder: tab.inheritedFromFolder ?? null,
    graphqlConfig: tab.graphqlConfig ?? {},
    grpcConfig: tab.grpcConfig ?? {},
    wsConfig: tab.wsConfig ?? {},
    sseConfig: tab.sseConfig ?? {},
    mcpConfig: tab.mcpConfig ?? {},
    assertions: tab.assertions,
    chainRules: tab.chainRules,
    preScript: tab.preScript,
    postScript: tab.postScript,
    response: tab.response,
    assertionResults: tab.assertionResults,
    error: null,
  };
}

function syncTabsWithDirty(
  state: RadomeState,
  overrides: Partial<RequestTab> = {},
): RequestTab[] {
  return state.tabs.map((t) =>
    t.id === state.activeTabId
      ? {
          ...t,
          method: overrides.method ?? state.method,
          protocol: overrides.protocol ?? state.protocol,
          title: overrides.title ?? state.activeRequestTitle,
          dirty: overrides.dirty ?? true,
        }
      : t,
  );
}

function requestUsesTemplates(
  url: string,
  headers: ReadonlyArray<[string, string]>,
  body: string | null,
  auth: AuthConfig,
  multipartFields?: ReadonlyArray<[string, string] | MultipartFieldDto>,
): boolean {
  if (url.includes("{{")) return true;
  if (body && body.includes("{{")) return true;
  if (headers.some(([k, v]) => k.includes("{{") || v.includes("{{"))) return true;
  for (const val of Object.values(auth)) {
    if (typeof val === "string" && val.includes("{{")) return true;
  }
  if (multipartFields) {
    for (const field of multipartFields) {
      if (Array.isArray(field)) {
        if (field[0].includes("{{") || field[1].includes("{{")) return true;
      } else if (field.name.includes("{{") || (field.value && field.value.includes("{{"))) {
        return true;
      }
    }
  }
  return false;
}

const initialTab = createInitialTab();

export const useRadomeStore = create<RadomeState>((set, get) => ({
  tabs: [initialTab],
  activeTabId: initialTab.id,
  activeRequestTitle: initialTab.title,
  activeRelativePath: initialTab.relativePath,
  activeTabDirty: false,

  protocol: initialTab.protocol,
  method: initialTab.method,
  url: initialTab.url,
  queryParams: initialTab.queryParams,
  headers: initialTab.headers,
  body: initialTab.body,
  bodyMode: initialTab.bodyMode,
  formRows: initialTab.formRows,
  binaryFilePath: initialTab.binaryFilePath ?? "",
  binaryFileName: initialTab.binaryFileName,
  binaryDataBase64: initialTab.binaryDataBase64,
  binaryContentType: initialTab.binaryContentType,
  binaryPreviewDataUrl: initialTab.binaryPreviewDataUrl,
  auth: initialTab.auth,
  tls: initialTab.tls,
  proxy: initialTab.proxy,
  settings: initialTab.settings ?? { ...DEFAULT_SETTINGS },
  examples: initialTab.examples ?? [],
  inheritedFromFolder: initialTab.inheritedFromFolder ?? null,
  graphqlConfig: initialTab.graphqlConfig ?? {},
  grpcConfig: initialTab.grpcConfig ?? {},
  wsConfig: initialTab.wsConfig ?? {},
  sseConfig: initialTab.sseConfig ?? {},
  mcpConfig: initialTab.mcpConfig ?? {},
  cookies: [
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
  useCookieJar: true,
  assertions: initialTab.assertions,
  assertionResults: [],
  chainRules: initialTab.chainRules,
  preScript: initialTab.preScript,
  postScript: initialTab.postScript,
  scriptReports: [],
  isSending: false,
  error: null,
  toastMessage: null,
  pendingProdConfirm: null,
  response: null,
  history: [],
  diffBaselineId: null,

  openNewTab: (initial = {}) => {
    const state = get();
    const savedCurrent = snapshotActiveTab(state);
    const id = initial.id ?? nextTabId();
    const newTab = createInitialTab({
      ...initial,
      id,
      headers: initial.headers ?? [{ id: nextHeaderId([]), name: "Accept", value: "application/json", enabled: true }],
    });
    const nextTabs = state.tabs.map((t) => (t.id === state.activeTabId ? savedCurrent : t));
    nextTabs.push(newTab);
    set({
      tabs: nextTabs,
      ...applyTabToState(newTab),
    });
    return id;
  },

  switchTab: (tabId) => {
    const state = get();
    if (tabId === state.activeTabId) return;
    const target = state.tabs.find((t) => t.id === tabId);
    if (!target) return;
    const savedCurrent = snapshotActiveTab(state);
    const nextTabs = state.tabs.map((t) => (t.id === state.activeTabId ? savedCurrent : t));
    set({
      tabs: nextTabs,
      ...applyTabToState(target),
    });
  },

  resetForWorkspaceChange: () => {
    const fresh = createInitialTab({ id: nextTabId() });
    set({
      tabs: [fresh],
      ...applyTabToState(fresh),
      cookies: [],
      history: [],
      scriptReports: [],
      isSending: false,
      pendingProdConfirm: null,
      diffBaselineId: null,
      toastMessage: null,
    });
  },

  closeTab: (tabId) => {
    const state = get();
    if (state.tabs.length <= 1) {
      const fresh = createInitialTab({ id: nextTabId() });
      set({
        tabs: [fresh],
        ...applyTabToState(fresh),
      });
      return;
    }
    const idx = state.tabs.findIndex((t) => t.id === tabId);
    if (idx === -1) return;
    const savedCurrent = snapshotActiveTab(state);
    const updated = state.tabs
      .map((t) => (t.id === state.activeTabId ? savedCurrent : t))
      .filter((t) => t.id !== tabId);
    if (tabId === state.activeTabId) {
      const nextActive = updated[Math.max(0, idx - 1)] ?? updated[0];
      if (nextActive) {
        set({ tabs: updated, ...applyTabToState(nextActive) });
      }
    } else {
      set({ tabs: updated });
    }
  },

  markActiveTabClean: (relativePath, title) =>
    set((state) => {
      const nextTitle = title ?? state.activeRequestTitle;
      const nextRel = relativePath !== undefined ? relativePath : state.activeRelativePath;
      return {
        activeTabDirty: false,
        activeRequestTitle: nextTitle,
        activeRelativePath: nextRel,
        tabs: state.tabs.map((t) =>
          t.id === state.activeTabId
            ? { ...t, dirty: false, title: nextTitle, relativePath: nextRel }
            : t,
        ),
      };
    }),

  renameActiveTab: (title) =>
    set((state) => ({
      activeRequestTitle: title,
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state, { title, dirty: true }),
    })),

  setProtocol: (protocol) =>
    set((state) => ({
      protocol,
      error: null,
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state, { protocol }),
    })),

  setMethod: (method) =>
    set((state) => ({
      method,
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state, { method }),
    })),

  setUrl: (url) =>
    set((state) => {
      const parsedEnabled = syncQueryParamsFromUrl(url);
      const disabledRows = state.queryParams.filter((row) => !row.enabled);
      return {
        url,
        queryParams: [...parsedEnabled, ...disabledRows],
        activeTabDirty: true,
        tabs: syncTabsWithDirty(state),
      };
    }),

  setBody: (body) =>
    set((state) => ({ body, activeTabDirty: true, tabs: syncTabsWithDirty(state) })),

  setBodyMode: (bodyMode) =>
    set((state) => ({ bodyMode, activeTabDirty: true, tabs: syncTabsWithDirty(state) })),

  setBinaryFileName: (binaryFileName) =>
    set((state) => ({ binaryFileName, activeTabDirty: true, tabs: syncTabsWithDirty(state) })),

  setBinaryUpload: ({ fileName, dataBase64, contentType, previewDataUrl }) =>
    set((state) => ({
      binaryFileName: fileName,
      binaryDataBase64: dataBase64,
      binaryContentType: contentType || "application/octet-stream",
      binaryPreviewDataUrl: previewDataUrl ?? null,
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),

  clearBinaryUpload: () =>
    set((state) => ({
      binaryFilePath: "",
      binaryFileName: "",
      binaryDataBase64: null,
      binaryContentType: "application/octet-stream",
      binaryPreviewDataUrl: null,
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),

  setBinaryContentType: (binaryContentType) =>
    set((state) => ({ binaryContentType, activeTabDirty: true, tabs: syncTabsWithDirty(state) })),

  setAuth: (patch) =>
    set((state) => ({
      auth: { ...state.auth, ...patch },
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),

  setTls: (patch) =>
    set((state) => ({
      tls: { ...state.tls, ...patch },
      settings:
        patch.dangerSkipVerifyForHost !== undefined
          ? { ...state.settings, tlsSkipVerifyHost: patch.dangerSkipVerifyForHost ?? "" }
          : state.settings,
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),
  setProxy: (patch) => set((state) => ({ proxy: { ...state.proxy, ...patch } })),
  setRequestSettings: (patch) =>
    set((state) => {
      const nextSettings: RequestSettingsDto = { ...state.settings, ...patch };
      const nextUseCookieJar =
        patch.useCookieJar !== undefined ? patch.useCookieJar : state.useCookieJar;
      const nextTls =
        patch.tlsSkipVerifyHost !== undefined
          ? {
              ...state.tls,
              dangerSkipVerifyForHost: patch.tlsSkipVerifyHost.trim() || null,
            }
          : state.tls;
      return {
        settings: nextSettings,
        useCookieJar: nextUseCookieJar,
        tls: nextTls,
        activeTabDirty: true,
        tabs: syncTabsWithDirty(state),
      };
    }),
  setExamples: (examples) =>
    set((state) => ({
      examples,
      tabs: state.tabs.map((t) => (t.id === state.activeTabId ? { ...t, examples } : t)),
    })),
  setGraphqlConfig: (patch) =>
    set((state) => ({
      graphqlConfig: { ...state.graphqlConfig, ...patch },
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),
  setGrpcConfig: (patch) =>
    set((state) => ({
      grpcConfig: { ...state.grpcConfig, ...patch },
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),
  setWsConfig: (patch) =>
    set((state) => ({
      wsConfig: { ...state.wsConfig, ...patch },
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),
  setSseConfig: (patch) =>
    set((state) => ({
      sseConfig: { ...state.sseConfig, ...patch },
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),
  setMcpConfig: (patch) =>
    set((state) => ({
      mcpConfig: { ...state.mcpConfig, ...patch },
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state),
    })),
  setUseCookieJar: (useCookieJar) =>
    set((state) => ({
      useCookieJar,
      settings: { ...state.settings, useCookieJar },
    })),
  setToastMessage: (toastMessage) => set({ toastMessage }),

  applyHeaderPreset: (presetHeaders) =>
    set((state) => {
      const next = [...state.headers];
      for (const [name, value] of presetHeaders) {
        const lower = name.toLowerCase();
        const existingIdx = next.findIndex((h) => h.name.trim().toLowerCase() === lower);
        if (existingIdx >= 0) {
          const existing = next[existingIdx];
          if (existing) {
            next[existingIdx] = { ...existing, name, value, enabled: true };
          }
        } else {
          next.push({ id: nextHeaderId(next), name, value, enabled: true });
        }
      }
      return {
        headers: next,
        activeTabDirty: true,
        tabs: syncTabsWithDirty(state),
        toastMessage: "Applied native app header preset.",
      };
    }),

  importFromCurlPaste: (rawText) => {
    const parsed = parseCurlCommand(rawText);
    if (!parsed) {
      return false;
    }
    set((state) => ({
      protocol: "http",
      method: parsed.method,
      url: parsed.url,
      queryParams: syncQueryParamsFromUrl(parsed.url),
      headers:
        parsed.headers.length > 0
          ? parsed.headers.map(([name, value], idx) => ({
              id: `hdr-curl-${Date.now()}-${idx}`,
              name,
              value,
              enabled: true,
            }))
          : state.headers,
      body: parsed.body !== null ? parsed.body : state.body,
      bodyMode: parsed.bodyMode ?? state.bodyMode,
      activeTabDirty: true,
      tabs: syncTabsWithDirty(state, { method: parsed.method }),
      toastMessage: `Imported cURL (${parsed.method} ${parsed.url})`,
    }));
    return true;
  },

  addQueryParam: () =>
    set((state) => {
      const nextParams: KeyValueRow[] = [
        ...state.queryParams,
        { id: createQueryParamId(), name: "param", value: "", enabled: true },
      ];
      return {
        queryParams: nextParams,
        url: applyQueryParamsToUrl(state.url, nextParams),
        activeTabDirty: true,
      };
    }),

  updateQueryParam: (id, patch) =>
    set((state) => {
      const nextParams = state.queryParams.map((p) => (p.id === id ? { ...p, ...patch } : p));
      return {
        queryParams: nextParams,
        url: applyQueryParamsToUrl(state.url, nextParams),
        activeTabDirty: true,
      };
    }),

  removeQueryParam: (id) =>
    set((state) => {
      const nextParams = state.queryParams.filter((p) => p.id !== id);
      return {
        queryParams: nextParams,
        url: applyQueryParamsToUrl(state.url, nextParams),
        activeTabDirty: true,
      };
    }),

  addHeader: () =>
    set((state) => ({
      headers: [
        ...state.headers,
        {
          id: nextHeaderId(state.headers),
          name: "",
          value: "",
          enabled: true,
        },
      ],
      activeTabDirty: true,
    })),

  updateHeader: (id, patch) =>
    set((state) => ({
      headers: state.headers.map((h) => (h.id === id ? { ...h, ...patch } : h)),
      activeTabDirty: true,
    })),

  removeHeader: (id) =>
    set((state) => ({
      headers: state.headers.filter((h) => h.id !== id),
      activeTabDirty: true,
    })),

  addFormRow: (kind = "text") =>
    set((state) => ({
      formRows: [
        ...state.formRows,
        {
          id: nextRowId("frm"),
          name: kind === "file" ? "file" : "",
          value: "",
          enabled: true,
          kind,
          contentType: kind === "file" ? "application/octet-stream" : undefined,
        },
      ],
      activeTabDirty: true,
    })),

  updateFormRow: (id, patch) =>
    set((state) => ({
      formRows: state.formRows.map((r) => (r.id === id ? { ...r, ...patch } : r)),
      activeTabDirty: true,
    })),

  removeFormRow: (id) =>
    set((state) => ({
      formRows: state.formRows.filter((r) => r.id !== id),
      activeTabDirty: true,
    })),

  refreshCookies: async () => {
    const fn = getOptionalTauriFn("listCookies");
    if (!fn) return;
    try {
      const cookies = await fn();
      set({ cookies });
    } catch {
      // Keep local cookie state if IPC unavailable
    }
  },

  addCookie: () =>
    set((state) => ({
      cookies: [
        ...state.cookies,
        {
          id: nextRowId("ck"),
          domain: "api.example.invalid",
          path: "/",
          name: "",
          value: "",
          httpOnly: false,
          secure: true,
        },
      ],
    })),

  updateCookie: (id, patch) =>
    set((state) => ({
      cookies: state.cookies.map((c) => (c.id === id ? { ...c, ...patch } : c)),
    })),

  persistCookie: async (id) => {
    const cookie = get().cookies.find((c) => c.id === id);
    const fn = getOptionalTauriFn("upsertCookie");
    if (!cookie || !cookie.name.trim() || !fn) return;
    try {
      const saved = await fn(cookie);
      set((state) => ({
        cookies: state.cookies.map((c) => (c.id === id ? saved : c)),
      }));
    } catch {
      // ignore
    }
  },

  removeCookie: (id) => {
    const target = get().cookies.find((c) => c.id === id);
    set((state) => ({
      cookies: state.cookies.filter((c) => c.id !== id),
    }));
    const fn = getOptionalTauriFn("deleteCookie");
    if (target && fn) {
      void fn(target).catch(() => {});
    }
  },

  clearAllCookies: async () => {
    set({ cookies: [] });
    const fn = getOptionalTauriFn("clearCookies");
    if (fn) {
      try {
        await fn();
      } catch {
        // ignore
      }
    }
  },

  addAssertion: () =>
    set((state) => ({
      assertions: [
        ...state.assertions,
        {
          id: nextRowId("asrt"),
          target: "jsonpath",
          expression: "$.ok",
          operator: "eq",
          expected: "true",
          enabled: true,
        },
      ],
    })),

  updateAssertion: (id, patch) =>
    set((state) => ({
      assertions: state.assertions.map((a) => (a.id === id ? { ...a, ...patch } : a)),
    })),

  removeAssertion: (id) =>
    set((state) => ({
      assertions: state.assertions.filter((a) => a.id !== id),
    })),

  addChainRule: () =>
    set((state) => ({
      chainRules: [
        ...state.chainRules,
        {
          id: nextRowId("chn"),
          variableName: "NEXT_VAR",
          sourceRequestId: "req-get-users",
          jsonPath: "$.id",
          enabled: true,
        },
      ],
    })),

  updateChainRule: (id, patch) =>
    set((state) => ({
      chainRules: state.chainRules.map((c) => (c.id === id ? { ...c, ...patch } : c)),
    })),

  removeChainRule: (id) =>
    set((state) => ({
      chainRules: state.chainRules.filter((c) => c.id !== id),
    })),

  setPreScript: (preScript) =>
    set((state) => ({ preScript, activeTabDirty: true, tabs: syncTabsWithDirty(state) })),
  setPostScript: (postScript) =>
    set((state) => ({ postScript, activeTabDirty: true, tabs: syncTabsWithDirty(state) })),

  addScriptReport: (report) =>
    set((state) => ({
      scriptReports: [report, ...state.scriptReports].slice(0, 12),
    })),

  setResponseFromProtocol: (summary, protocol, methodLabel) =>
    set((state) => {
      const results = evaluateAssertions(state.assertions, summary, summary.previewText ?? "");
      const entry: ExecutionHistoryEntry = {
        executionId: summary.executionId,
        timestamp: new Date().toISOString(),
        protocol,
        method: methodLabel,
        url: summary.finalUrl,
        status: summary.status,
        totalMs: summary.timing.total_ms,
        totalBytes: summary.totalBytes,
        summary,
      };
      return {
        response: summary,
        assertionResults: results,
        error: null,
        history: [entry, ...state.history].slice(0, 20),
        diffBaselineId: state.diffBaselineId ?? state.history[0]?.executionId ?? null,
      };
    }),

  inspectHistoryEntry: (entry) =>
    set((state) => ({
      response: entry.summary,
      assertionResults: evaluateAssertions(
        state.assertions,
        entry.summary,
        entry.summary.previewText ?? "",
      ),
      error: null,
    })),

  setDiffBaselineId: (diffBaselineId) => set({ diffBaselineId }),

  loadFromCollectionRequest: (req) =>
    set((state) => {
      const nextHeaders: HeaderRow[] =
        req.headerItems && req.headerItems.length > 0
          ? req.headerItems.map((h, idx) => ({
              id: `hdr-col-${idx + 1}`,
              name: h.name,
              value: h.value,
              enabled: h.enabled,
            }))
          : req.headers && req.headers.length > 0
            ? req.headers.map(([name, value], idx) => ({
                id: `hdr-col-${idx + 1}`,
                name,
                value,
                enabled: true,
              }))
            : [{ id: nextHeaderId([]), name: "Accept", value: "application/json", enabled: true }];

      const nextQueryParams: KeyValueRow[] =
        req.queryParams && req.queryParams.length > 0
          ? req.queryParams.map((q) => ({
              id: createQueryParamId(),
              name: q.name,
              value: q.value,
              enabled: q.enabled,
            }))
          : syncQueryParamsFromUrl(req.url);

      const nextBodyMode: BodyMode = req.bodyMode ?? "json";
      let nextFormRows: KeyValueRow[] = [];
      if (nextBodyMode === "multipart" && req.multipartFields && req.multipartFields.length > 0) {
        nextFormRows = req.multipartFields.map((mf) => ({
          id: nextRowId("frm"),
          name: mf.name,
          value: mf.value ?? "",
          enabled: mf.enabled,
          kind: mf.kind ?? "text",
          filePath: mf.filePath,
          fileName: mf.fileName,
          contentType: mf.contentType,
        }));
      } else if (req.formFields && req.formFields.length > 0) {
        nextFormRows = req.formFields.map((ff) => ({
          id: nextRowId("frm"),
          name: ff.name,
          value: ff.value,
          enabled: ff.enabled,
          kind: "text",
        }));
      }

      const nextMethod = req.protocol === "http" ? req.method : state.method;
      const nextTitle = req.name ?? state.activeRequestTitle;
      const nextRel = req.relativePath ?? null;
      const nextAuth: AuthConfig = req.auth
        ? { ...req.auth }
        : req.inheritedFromFolder?.auth?.scheme
          ? { type: "inherit" }
          : { ...DEFAULT_AUTH };
      const nextSettings: RequestSettingsDto = {
        ...DEFAULT_SETTINGS,
        ...(req.settings ?? {}),
      };
      const nextTls: TlsConfig = {
        ...DEFAULT_TLS,
        dangerSkipVerifyForHost: nextSettings.tlsSkipVerifyHost?.trim() || null,
      };
      const nextUseCookieJar = nextSettings.useCookieJar ?? true;
      const nextAssertions = req.assertions ? [...req.assertions] : defaultAssertions();
      const nextChainRules = req.chainRules ? [...req.chainRules] : [];
      const nextPreScript = req.preScript ?? DEFAULT_PRE_SCRIPT;
      const nextPostScript = req.postScript ?? DEFAULT_POST_SCRIPT;
      const nextExamples = req.examples ? [...req.examples] : [];
      const nextInherited = req.inheritedFromFolder ?? null;
      const nextBody = req.body ?? "";
      const nextUrl =
        req.url ||
        (req.protocol === "graphql"
          ? (req.graphql?.endpoint ?? "")
          : req.protocol === "grpc"
            ? (req.grpc?.endpoint ?? "")
            : req.protocol === "websocket"
              ? (req.websocket?.url ?? "")
              : req.protocol === "sse"
                ? (req.sse?.url ?? "")
                : req.protocol === "mcp"
                  ? (req.mcp?.endpoint ?? "")
                  : "");
      const nextBinaryFilePath = req.binaryFilePath ?? "";
      const nextBinaryFileName = req.binaryFileName ?? req.binaryFilePath ?? "";
      const nextBinaryContentType = req.binaryContentType ?? "application/octet-stream";

      return {
        activeRequestTitle: nextTitle,
        activeRelativePath: nextRel,
        activeTabDirty: false,
        protocol: req.protocol,
        method: nextMethod,
        url: nextUrl,
        queryParams: nextQueryParams,
        headers: nextHeaders,
        body: nextBody,
        bodyMode: nextBodyMode,
        formRows: nextFormRows,
        binaryFilePath: nextBinaryFilePath,
        binaryFileName: nextBinaryFileName,
        binaryDataBase64: null,
        binaryContentType: nextBinaryContentType,
        binaryPreviewDataUrl: null,
        auth: nextAuth,
        tls: nextTls,
        settings: nextSettings,
        useCookieJar: nextUseCookieJar,
        assertions: nextAssertions,
        chainRules: nextChainRules,
        preScript: nextPreScript,
        postScript: nextPostScript,
        examples: nextExamples,
        inheritedFromFolder: nextInherited,
        graphqlConfig: req.graphql ? { ...req.graphql } : {},
        grpcConfig: req.grpc ? { ...req.grpc } : {},
        wsConfig: req.websocket ? { ...req.websocket } : {},
        sseConfig: req.sse ? { ...req.sse } : {},
        mcpConfig: req.mcp ? { ...req.mcp } : {},
        response: null,
        assertionResults: [],
        scriptReports: [],
        error: null,
        tabs: state.tabs.map((t) =>
          t.id === state.activeTabId
            ? {
                ...t,
                title: nextTitle,
                relativePath: nextRel,
                dirty: false,
                protocol: req.protocol,
                method: nextMethod,
                url: nextUrl,
                queryParams: nextQueryParams,
                headers: nextHeaders,
                body: nextBody,
                bodyMode: nextBodyMode,
                formRows: nextFormRows,
                binaryFilePath: nextBinaryFilePath,
                binaryFileName: nextBinaryFileName,
                binaryContentType: nextBinaryContentType,
                auth: nextAuth,
                tls: nextTls,
                settings: nextSettings,
                assertions: nextAssertions,
                chainRules: nextChainRules,
                preScript: nextPreScript,
                postScript: nextPostScript,
                examples: nextExamples,
                inheritedFromFolder: nextInherited,
                graphqlConfig: req.graphql ? { ...req.graphql } : {},
                grpcConfig: req.grpc ? { ...req.grpc } : {},
                wsConfig: req.websocket ? { ...req.websocket } : {},
                sseConfig: req.sse ? { ...req.sse } : {},
                mcpConfig: req.mcp ? { ...req.mcp } : {},
                response: null,
                assertionResults: [],
                scriptReports: [],
                error: null,
              }
            : t,
        ),
      };
    }),

  confirmProdSend: async () => {
    set({ pendingProdConfirm: null });
    await get().sendRequest({ bypassProdConfirm: true });
  },

  cancelProdSend: () => set({ pendingProdConfirm: null }),

  sendRequest: async (options = {}) => {
    if (get().isSending) {
      return;
    }
    const originTabId = get().activeTabId;
    const {
      method,
      url,
      headers,
      body,
      bodyMode,
      formRows,
      binaryFileName,
      binaryDataBase64,
      binaryContentType,
      auth,
      tls,
      proxy,
      settings,
      activeRelativePath,
      useCookieJar,
      assertions,
      chainRules,
      preScript,
      postScript,
    } = get();
    let binaryFilePath = get().binaryFilePath;

    if (!url.trim()) {
      set({ error: "URL is required." });
      return;
    }

    const normalizedMethod = method.trim().toUpperCase();
    const sendsBody = normalizedMethod !== "GET" && normalizedMethod !== "HEAD";
    if (
      sendsBody &&
      bodyMode === "binary" &&
      !binaryFilePath.trim() &&
      !binaryFileName.trim() &&
      !binaryDataBase64
    ) {
      set({ error: "Binary file path is required for binary body mode." });
      return;
    }

    // Production Safety Confirmation Guard for mutating methods
    const wsState = useWorkspaceStore.getState();
    if (
      !options.bypassProdConfirm &&
      wsState.teamPolicy.requireProdConfirmation &&
      wsState.isActiveEnvProduction() &&
      MUTATING_METHODS.has(normalizedMethod)
    ) {
      set({
        pendingProdConfirm: {
          envName: wsState.activeEnv,
          method: normalizedMethod,
          url: url.trim(),
        },
      });
      return;
    }

    set({ isSending: true, error: null, pendingProdConfirm: null });
    try {
      const activeHeaders: Array<[string, string]> = headers
        .filter((h) => h.enabled && h.name.trim().length > 0)
        .map((h) => [h.name.trim(), h.value]);

      // 1. Auto-run Pre-Request QuickJS script if user wrote executable code
      const runScriptFn = getOptionalTauriFn("runQuickJsScript");
      if (hasExecutableScriptCode(preScript) && runScriptFn) {
        const preContextJson = buildQuickJsScriptContextJson({
          method,
          url: url.trim(),
          headers: activeHeaders,
          body: sendsBody ? body : null,
          response: null,
          env: wsState.getEffectiveEnvVars(),
        });
        const preReport = await runScriptFn({
          phase: "pre",
          code: preScript,
          contextJson: preContextJson,
        });
        get().addScriptReport(preReport);
        if (preReport.mutatedVars && Object.keys(preReport.mutatedVars).length > 0) {
          wsState.applyRuntimeEnvMutations(preReport.mutatedVars);
        }
      }

      let sendBody: string | null = null;
      let multipartFields: Array<[string, string] | MultipartFieldDto> | undefined;

      if (sendsBody) {
        if (bodyMode === "form") {
          sendBody = formRows
            .filter((r) => r.enabled && r.name.trim().length > 0)
            .map((r) => `${encodeURIComponent(r.name.trim())}=${encodeURIComponent(r.value)}`)
            .join("&");
        } else if (bodyMode === "multipart") {
          sendBody = null;
          multipartFields = formRows
            .filter((r) => r.enabled && r.name.trim().length > 0)
            .map((r) => {
              const isStructured =
                r.kind === "file" ||
                Boolean(r.dataBase64) ||
                Boolean(r.filePath) ||
                Boolean(r.fileName) ||
                Boolean(r.contentType);
              if (!isStructured) {
                return [r.name.trim(), r.value] as [string, string];
              }
              const part: MultipartFieldDto = {
                name: r.name.trim(),
                kind: r.kind ?? "file",
                value: r.kind === "text" ? r.value : undefined,
                filePath: r.filePath || undefined,
                fileName: r.fileName || undefined,
                dataBase64: r.dataBase64 || undefined,
                contentType: r.contentType || undefined,
              };
              return part;
            });
        } else if (bodyMode === "binary") {
          sendBody = null;
          if (!binaryDataBase64) {
            const p = binaryFilePath.trim() || binaryFileName.trim();
            if (p) binaryFilePath = p;
          }
        } else {
          sendBody = body;
        }
      }

      const args: ExecuteHttpArgs = {
        method,
        url: url.trim(),
        headers: activeHeaders,
        body: sendBody,
      };
      if (multipartFields !== undefined) {
        args.multipartFields = multipartFields;
      }
      if (!binaryDataBase64 && binaryFilePath.trim()) {
        args.binaryFilePath = binaryFilePath.trim();
      }
      if (sendsBody && bodyMode === "binary" && binaryDataBase64) {
        args.binaryDataBase64 = binaryDataBase64;
        if (binaryFileName.trim()) {
          args.binaryFileName = binaryFileName.trim();
        }
        if (binaryContentType.trim()) {
          args.binaryContentType = binaryContentType.trim();
        }
      }
      const hasInheritedFolderAuth = Boolean(get().inheritedFromFolder?.auth?.scheme);
      if (auth.type !== "none" && auth.type !== "inherit") {
        args.auth = auth;
      } else if (auth.type === "none" && hasInheritedFolderAuth) {
        args.auth = { type: "none" };
      }
      if (
        tls.caCertPath.trim() ||
        tls.clientCertPath.trim() ||
        tls.clientKeyPath.trim() ||
        (tls.dangerSkipVerifyForHost && tls.dangerSkipVerifyForHost.trim())
      ) {
        args.tls = tls;
      }
      if (proxy.enabled) {
        args.proxy = proxy;
      }
      if (bodyMode !== "json") {
        args.bodyMode = bodyMode;
      }

      const latestWs = useWorkspaceStore.getState();
      const hasRuntimeOverrides = Object.keys(latestWs.runtimeEnvOverrides).length > 0;
      const hasTemplates = requestUsesTemplates(
        args.url,
        args.headers,
        args.body,
        auth,
        args.multipartFields,
      );
      if (hasTemplates || hasRuntimeOverrides || Boolean(activeRelativePath)) {
        args.envName = latestWs.activeEnv;
      }
      if (hasRuntimeOverrides) {
        args.envOverrides = latestWs.runtimeEnvOverrides;
      }
      if (!useCookieJar) {
        args.useCookieJar = false;
      }
      if (activeRelativePath) {
        args.relativePath = activeRelativePath;
        const folderPath = folderPathFromRequestPath(activeRelativePath);
        if (folderPath) {
          args.folderPath = folderPath;
        }
      }
      if (settings.followRedirects === false) {
        args.followRedirects = false;
      }
      if (settings.maxRedirects !== undefined && settings.maxRedirects !== 10) {
        args.maxRedirects = settings.maxRedirects;
      }
      if (settings.timeoutMs !== undefined && settings.timeoutMs !== 30000) {
        args.timeoutMs = settings.timeoutMs;
      }

      const summary = await tauriApi.executeHttpRequest(args);
      const bodyPreview = summary.previewText ?? "";

      // 2. Refresh backend Cookie Jar if active
      if (useCookieJar && getOptionalTauriFn("listCookies")) {
        void get().refreshCookies();
      }

      // 3. Apply enabled chain extraction rules into runtime env overrides
      const chainedMutations: Record<string, string> = {};
      if (bodyPreview) {
        for (const rule of chainRules) {
          if (!rule.enabled || !rule.variableName.trim() || !rule.jsonPath.trim()) continue;
          const res = evaluateJsonPath(bodyPreview, rule.jsonPath);
          if (res.ok && res.matches.length > 0) {
            const first = res.matches[0];
            chainedMutations[rule.variableName.trim()] =
              typeof first === "string" ? first : JSON.stringify(first);
          }
        }
      }
      if (Object.keys(chainedMutations).length > 0) {
        latestWs.applyRuntimeEnvMutations(chainedMutations);
      }

      // 4. Auto-run Post-Response QuickJS script if user wrote executable code
      if (hasExecutableScriptCode(postScript) && runScriptFn) {
        const postContextJson = buildQuickJsScriptContextJson({
          method,
          url: args.url,
          headers: activeHeaders,
          body: sendBody,
          response: summary,
          env: useWorkspaceStore.getState().getEffectiveEnvVars(),
        });
        const postReport = await runScriptFn({
          phase: "post",
          code: postScript,
          contextJson: postContextJson,
        });
        get().addScriptReport(postReport);
        if (postReport.mutatedVars && Object.keys(postReport.mutatedVars).length > 0) {
          useWorkspaceStore.getState().applyRuntimeEnvMutations(postReport.mutatedVars);
        }
      }

      const assertionResults = evaluateAssertions(assertions, summary, bodyPreview);
      const historyEntry: ExecutionHistoryEntry = {
        executionId: summary.executionId,
        timestamp: new Date().toISOString(),
        protocol: "http",
        method,
        url: summary.finalUrl,
        status: summary.status,
        totalMs: summary.timing.total_ms,
        totalBytes: summary.totalBytes,
        summary,
      };
      set((state) => {
        const isActiveOrigin = state.activeTabId === originTabId;
        return {
          tabs: state.tabs.map((t) =>
            t.id === originTabId ? { ...t, response: summary, assertionResults } : t,
          ),
          ...(isActiveOrigin ? { response: summary, assertionResults } : {}),
          isSending: false,
          history: [historyEntry, ...state.history].slice(0, 20),
          diffBaselineId: state.diffBaselineId ?? state.history[0]?.executionId ?? null,
        };
      });
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      set((state) => {
        const isActiveOrigin = state.activeTabId === originTabId;
        return {
          ...(isActiveOrigin ? { response: null, assertionResults: [], error: message } : {}),
          tabs: state.tabs.map((t) =>
            t.id === originTabId ? { ...t, response: null, assertionResults: [] } : t,
          ),
          isSending: false,
        };
      });
    }
  },
}));
