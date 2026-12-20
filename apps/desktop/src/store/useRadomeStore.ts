import { create } from "zustand";
import { executeHttpRequest } from "../lib/tauri";
import {
  applyQueryParamsToUrl,
  evaluateAssertions,
  syncQueryParamsFromUrl,
} from "../lib/responseUtils";
import type {
  AssertionResult,
  AssertionRule,
  AuthConfig,
  BodyMode,
  ChainExtractionRule,
  CookieEntry,
  ExecuteHttpArgs,
  ExecutionHistoryEntry,
  ExecutionSummary,
  KeyValueRow,
  ProtocolKind,
  ProxyConfig,
  ScriptExecutionReport,
  TlsConfig,
} from "../lib/types";

export interface HeaderRow {
  id: string;
  name: string;
  value: string;
  enabled: boolean;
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

interface RadomeState {
  protocol: ProtocolKind;
  method: string;
  url: string;
  queryParams: KeyValueRow[];
  headers: HeaderRow[];
  body: string;
  bodyMode: BodyMode;
  formRows: KeyValueRow[];
  binaryFileName: string;
  auth: AuthConfig;
  tls: TlsConfig;
  proxy: ProxyConfig;
  cookies: CookieEntry[];
  assertions: AssertionRule[];
  assertionResults: AssertionResult[];
  chainRules: ChainExtractionRule[];
  preScript: string;
  postScript: string;
  scriptReports: ScriptExecutionReport[];
  isSending: boolean;
  error: string | null;
  response: ExecutionSummary | null;
  history: ExecutionHistoryEntry[];
  diffBaselineId: string | null;

  setProtocol: (protocol: ProtocolKind) => void;
  setMethod: (method: string) => void;
  setUrl: (url: string) => void;
  setBody: (body: string) => void;
  setBodyMode: (mode: BodyMode) => void;
  setBinaryFileName: (name: string) => void;
  setAuth: (patch: Partial<AuthConfig>) => void;
  setTls: (patch: Partial<TlsConfig>) => void;
  setProxy: (patch: Partial<ProxyConfig>) => void;
  addQueryParam: () => void;
  updateQueryParam: (id: string, patch: Partial<Omit<KeyValueRow, "id">>) => void;
  removeQueryParam: (id: string) => void;
  addHeader: () => void;
  updateHeader: (id: string, patch: Partial<Omit<HeaderRow, "id">>) => void;
  removeHeader: (id: string) => void;
  addFormRow: () => void;
  updateFormRow: (id: string, patch: Partial<Omit<KeyValueRow, "id">>) => void;
  removeFormRow: (id: string) => void;
  addCookie: () => void;
  updateCookie: (id: string, patch: Partial<Omit<CookieEntry, "id">>) => void;
  removeCookie: (id: string) => void;
  addAssertion: () => void;
  updateAssertion: (id: string, patch: Partial<Omit<AssertionRule, "id">>) => void;
  removeAssertion: (id: string) => void;
  addChainRule: () => void;
  updateChainRule: (id: string, patch: Partial<Omit<ChainExtractionRule, "id">>) => void;
  removeChainRule: (id: string) => void;
  setPreScript: (code: string) => void;
  setPostScript: (code: string) => void;
  addScriptReport: (report: ScriptExecutionReport) => void;
  setResponseFromProtocol: (summary: ExecutionSummary, protocol: ProtocolKind, methodLabel: string) => void;
  inspectHistoryEntry: (entry: ExecutionHistoryEntry) => void;
  setDiffBaselineId: (executionId: string | null) => void;
  loadFromCollectionRequest: (req: {
    protocol: ProtocolKind;
    method: string;
    url: string;
    headers?: Array<[string, string]>;
    body?: string;
  }) => void;
  sendRequest: () => Promise<void>;
}

let headerIdCounter = 1;
let rowIdCounter = 100;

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

export const useRadomeStore = create<RadomeState>((set, get) => ({
  protocol: "http",
  method: "GET",
  url: "",
  queryParams: [],
  headers: [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }],
  body: '{\n  "hello": "radome"\n}',
  bodyMode: "json",
  formRows: [{ id: "frm-1", name: "grant_type", value: "client_credentials", enabled: true }],
  binaryFileName: "",
  auth: { ...DEFAULT_AUTH },
  tls: { ...DEFAULT_TLS },
  proxy: { ...DEFAULT_PROXY },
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
  assertions: [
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
  ],
  assertionResults: [],
  chainRules: [
    {
      id: "chn-1",
      variableName: "AUTH_TOKEN",
      sourceRequestId: "req-create-session",
      jsonPath: "$.token",
      enabled: false,
    },
  ],
  preScript: '// QuickJS sandbox (32 MiB / 3000 ms) — no fs/shell/env\n// radome.env.set("TRACE_ID", "trc_01");\n',
  postScript: '// Post-response script runs after receiving response\n// radome.assert(response.status < 400, "Expected 2xx/3xx");\n',
  scriptReports: [],
  isSending: false,
  error: null,
  response: null,
  history: [],
  diffBaselineId: null,

  setProtocol: (protocol) => set({ protocol, error: null }),
  setMethod: (method) => set({ method }),
  setUrl: (url) =>
    set((state) => {
      const parsedEnabled = syncQueryParamsFromUrl(url);
      const disabledRows = state.queryParams.filter((row) => !row.enabled);
      return { url, queryParams: [...parsedEnabled, ...disabledRows] };
    }),
  setBody: (body) => set({ body }),
  setBodyMode: (bodyMode) => set({ bodyMode }),
  setBinaryFileName: (binaryFileName) => set({ binaryFileName }),
  setAuth: (patch) => set((state) => ({ auth: { ...state.auth, ...patch } })),
  setTls: (patch) => set((state) => ({ tls: { ...state.tls, ...patch } })),
  setProxy: (patch) => set((state) => ({ proxy: { ...state.proxy, ...patch } })),

  addQueryParam: () =>
    set((state) => {
      const nextParams: KeyValueRow[] = [
        ...state.queryParams,
        { id: nextRowId("qp"), name: "param", value: "", enabled: true },
      ];
      return {
        queryParams: nextParams,
        url: applyQueryParamsToUrl(state.url, nextParams),
      };
    }),

  updateQueryParam: (id, patch) =>
    set((state) => {
      const nextParams = state.queryParams.map((p) => (p.id === id ? { ...p, ...patch } : p));
      return {
        queryParams: nextParams,
        url: applyQueryParamsToUrl(state.url, nextParams),
      };
    }),

  removeQueryParam: (id) =>
    set((state) => {
      const nextParams = state.queryParams.filter((p) => p.id !== id);
      return {
        queryParams: nextParams,
        url: applyQueryParamsToUrl(state.url, nextParams),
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
    })),

  updateHeader: (id, patch) =>
    set((state) => ({
      headers: state.headers.map((h) => (h.id === id ? { ...h, ...patch } : h)),
    })),

  removeHeader: (id) =>
    set((state) => ({
      headers: state.headers.filter((h) => h.id !== id),
    })),

  addFormRow: () =>
    set((state) => ({
      formRows: [
        ...state.formRows,
        { id: nextRowId("frm"), name: "", value: "", enabled: true },
      ],
    })),

  updateFormRow: (id, patch) =>
    set((state) => ({
      formRows: state.formRows.map((r) => (r.id === id ? { ...r, ...patch } : r)),
    })),

  removeFormRow: (id) =>
    set((state) => ({
      formRows: state.formRows.filter((r) => r.id !== id),
    })),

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

  removeCookie: (id) =>
    set((state) => ({
      cookies: state.cookies.filter((c) => c.id !== id),
    })),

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

  setPreScript: (preScript) => set({ preScript }),
  setPostScript: (postScript) => set({ postScript }),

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
      protocol: entry.protocol,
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
    set((state) => ({
      protocol: req.protocol,
      method: req.protocol === "http" ? req.method : state.method,
      url: req.url,
      queryParams: syncQueryParamsFromUrl(req.url),
      headers:
        req.headers && req.headers.length > 0
          ? req.headers.map(([name, value], idx) => ({
              id: `hdr-col-${idx + 1}`,
              name,
              value,
              enabled: true,
            }))
          : state.headers,
      body: req.body !== undefined ? req.body : state.body,
      error: null,
    })),

  sendRequest: async () => {
    if (get().isSending) {
      return;
    }
    const {
      method,
      url,
      headers,
      body,
      bodyMode,
      formRows,
      binaryFileName,
      auth,
      tls,
      proxy,
      assertions,
    } = get();
    if (!url.trim()) {
      set({ error: "URL is required." });
      return;
    }

    const sendsBody = method !== "GET" && method !== "HEAD";
    if (sendsBody && bodyMode === "binary" && !binaryFileName.trim()) {
      set({ error: "Binary file path is required for binary body mode." });
      return;
    }

    set({ isSending: true, error: null });
    try {
      const activeHeaders: Array<[string, string]> = headers
        .filter((h) => h.enabled && h.name.trim().length > 0)
        .map((h) => [h.name.trim(), h.value]);

      let sendBody: string | null = null;
      let multipartFields: Array<[string, string]> | undefined;
      let binaryFilePath: string | undefined;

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
            .map((r) => [r.name.trim(), r.value]);
        } else if (bodyMode === "binary") {
          sendBody = null;
          binaryFilePath = binaryFileName.trim();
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
      if (binaryFilePath !== undefined) {
        args.binaryFilePath = binaryFilePath;
      }
      if (auth.type !== "none") {
        args.auth = auth;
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

      const summary = await executeHttpRequest(args);
      const assertionResults = evaluateAssertions(assertions, summary, summary.previewText ?? "");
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
      set((state) => ({
        response: summary,
        assertionResults,
        isSending: false,
        history: [historyEntry, ...state.history].slice(0, 20),
        diffBaselineId: state.diffBaselineId ?? state.history[0]?.executionId ?? null,
      }));
    } catch (err) {
      set({
        response: null,
        assertionResults: [],
        error: err instanceof Error ? err.message : String(err),
        isSending: false,
      });
    }
  },
}));
