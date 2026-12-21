import { create } from "zustand";
import {
  estimateBase64Bytes,
  formatByteSize,
  MAX_UPLOAD_BYTES,
  mimeForFileName,
} from "../lib/mediaTypes";
import { executeHttpRequest } from "../lib/tauri";
import {
  applyQueryParamsToUrl,
  createQueryParamId,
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
  MultipartPartInput,
  ProtocolKind,
  ProxyConfig,
  ScriptExecutionReport,
  TlsConfig,
} from "../lib/types";
import { useWorkspaceStore } from "./useWorkspaceStore";

export interface HeaderRow {
  id: string;
  name: string;
  value: string;
  enabled: boolean;
}

/** Selected file payload for multipart file rows and binary body mode. */
export interface PickedFilePayload {
  fileName: string;
  contentType: string;
  dataBase64: string;
  /** Preferred size field (decoded bytes). `size` is accepted as an alias. */
  sizeBytes?: number;
  size?: number;
}

/**
 * `formRows` is the canonical editable row table shared by the form and
 * multipart body modes. Multipart-capable rows may carry file metadata.
 */
export interface FormRow extends KeyValueRow {
  kind?: "text" | "file";
  fileName?: string;
  contentType?: string;
  dataBase64?: string;
  fileSize?: number;
}

/** Synchronized view of `formRows` for the multipart editor (architect §3.7). */
export interface MultipartRow {
  id: string;
  kind: "text" | "file";
  name: string;
  value: string;
  enabled: boolean;
  fileName?: string;
  contentType?: string;
  dataBase64?: string;
  sizeBytes?: number;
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

export interface RadomeState {
  protocol: ProtocolKind;
  method: string;
  url: string;
  queryParams: KeyValueRow[];
  headers: HeaderRow[];
  body: string;
  bodyMode: BodyMode;
  formRows: FormRow[];
  /** Synchronized view of `formRows` (same ids); mutate via the row actions. */
  multipartRows: MultipartRow[];
  binaryFileName: string;
  binaryFile: PickedFilePayload | null;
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
  setBinaryFile: (file: PickedFilePayload | null) => void;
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
  updateFormRow: (id: string, patch: Partial<Omit<FormRow, "id">>) => void;
  removeFormRow: (id: string) => void;
  setFormRowFile: (id: string, file: PickedFilePayload) => void;
  addMultipartRow: (kind: "text" | "file") => void;
  updateMultipartRow: (id: string, patch: Partial<Omit<MultipartRow, "id">>) => void;
  removeMultipartRow: (id: string) => void;
  setMultipartRowFile: (id: string, file: PickedFilePayload) => void;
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

function defaultHeaders(): HeaderRow[] {
  return [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }];
}

function defaultFormRows(): FormRow[] {
  return [{ id: "frm-1", name: "grant_type", value: "client_credentials", enabled: true }];
}

function toMultipartRows(rows: readonly FormRow[]): MultipartRow[] {
  return rows.map((row) => {
    const view: MultipartRow = {
      id: row.id,
      kind: row.kind === "file" ? "file" : "text",
      name: row.name,
      value: row.value,
      enabled: row.enabled,
    };
    if (row.fileName !== undefined) {
      view.fileName = row.fileName;
    }
    if (row.contentType !== undefined) {
      view.contentType = row.contentType;
    }
    if (row.dataBase64 !== undefined) {
      view.dataBase64 = row.dataBase64;
    }
    if (row.fileSize !== undefined) {
      view.sizeBytes = row.fileSize;
    }
    return view;
  });
}

function withSyncedRows(formRows: FormRow[]): {
  formRows: FormRow[];
  multipartRows: MultipartRow[];
} {
  return { formRows, multipartRows: toMultipartRows(formRows) };
}

function utf8ByteLength(text: string): number {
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
}

function pickedFileSize(file: PickedFilePayload): number {
  return file.sizeBytes ?? file.size ?? estimateBase64Bytes(file.dataBase64);
}

function pickedFileRowPatch(file: PickedFilePayload): Partial<FormRow> {
  return {
    kind: "file",
    fileName: file.fileName,
    contentType: file.contentType,
    dataBase64: file.dataBase64,
    fileSize: pickedFileSize(file),
  };
}

export const useRadomeStore = create<RadomeState>((set, get) => ({
  protocol: "http",
  method: "GET",
  url: "",
  queryParams: [],
  headers: defaultHeaders(),
  body: '{\n  "hello": "radome"\n}',
  bodyMode: "json",
  formRows: defaultFormRows(),
  multipartRows: toMultipartRows(defaultFormRows()),
  binaryFileName: "",
  binaryFile: null,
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
  setBinaryFile: (binaryFile) => set({ binaryFile }),
  setAuth: (patch) => set((state) => ({ auth: { ...state.auth, ...patch } })),
  setTls: (patch) => set((state) => ({ tls: { ...state.tls, ...patch } })),
  setProxy: (patch) => set((state) => ({ proxy: { ...state.proxy, ...patch } })),

  addQueryParam: () =>
    set((state) => {
      const nextParams: KeyValueRow[] = [
        ...state.queryParams,
        { id: createQueryParamId(), name: "param", value: "", enabled: true },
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
    set((state) =>
      withSyncedRows([
        ...state.formRows,
        { id: nextRowId("frm"), kind: "text", name: "", value: "", enabled: true },
      ]),
    ),

  updateFormRow: (id, patch) =>
    set((state) =>
      withSyncedRows(
        state.formRows.map((r) => (r.id === id ? { ...r, ...patch } : r)),
      ),
    ),

  removeFormRow: (id) =>
    set((state) => withSyncedRows(state.formRows.filter((r) => r.id !== id))),

  setFormRowFile: (id, file) =>
    set((state) => {
      const patch = pickedFileRowPatch(file);
      return withSyncedRows(
        state.formRows.map((r) => (r.id === id ? { ...r, ...patch } : r)),
      );
    }),

  addMultipartRow: (kind) =>
    set((state) =>
      withSyncedRows([
        ...state.formRows,
        {
          id: nextRowId(kind === "file" ? "mpf" : "mp"),
          kind,
          name: "",
          value: "",
          enabled: true,
        },
      ]),
    ),

  updateMultipartRow: (id, patch) =>
    set((state) => {
      const { sizeBytes, ...rest } = patch;
      const formRows = state.formRows.map((r) => {
        if (r.id !== id) {
          return r;
        }
        const next: FormRow = { ...r, ...rest };
        if (sizeBytes !== undefined) {
          next.fileSize = sizeBytes;
        }
        return next;
      });
      return withSyncedRows(formRows);
    }),

  removeMultipartRow: (id) =>
    set((state) => withSyncedRows(state.formRows.filter((r) => r.id !== id))),

  setMultipartRowFile: (id, file) =>
    set((state) => {
      const patch = pickedFileRowPatch(file);
      return withSyncedRows(
        state.formRows.map((r) => (r.id === id ? { ...r, ...patch } : r)),
      );
    }),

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
          : [{ id: nextHeaderId([]), name: "Accept", value: "application/json", enabled: true }],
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
      binaryFile,
      auth,
      tls,
      proxy,
      assertions,
    } = get();
    if (!url.trim()) {
      set({ error: "URL is required." });
      return;
    }

    const normalizedMethod = method.trim().toUpperCase();
    const sendsBody = normalizedMethod !== "GET" && normalizedMethod !== "HEAD";

    let sendBody: string | null = null;
    let formFields: Array<[string, string]> | undefined;
    let multipartParts: MultipartPartInput[] | undefined;
    let binaryFilePath: string | undefined;
    let binaryDataBase64: string | undefined;
    let binaryName: string | undefined;
    let binaryContentType: string | undefined;
    let totalBytes = 0;

    if (sendsBody) {
      if (bodyMode === "form") {
        sendBody = null;
        formFields = formRows
          .filter((r) => r.enabled && r.name.trim().length > 0)
          .map((r) => [r.name.trim(), r.value]);
        for (const [name, value] of formFields) {
          totalBytes += utf8ByteLength(name) + utf8ByteLength(value);
        }
      } else if (bodyMode === "multipart") {
        sendBody = null;
        const parts: MultipartPartInput[] = [];
        for (const row of formRows) {
          if (!row.enabled) {
            continue;
          }
          const name = row.name.trim();
          if (!name) {
            continue;
          }
          if (row.kind === "file") {
            const dataBase64 = (row.dataBase64 ?? "").trim();
            const fileName = (row.fileName ?? "").trim();
            const contentType =
              (row.contentType ?? "").trim() || (fileName ? mimeForFileName(fileName) : "");
            if (dataBase64.length > 0) {
              const part: MultipartPartInput = { name, kind: "file", dataBase64 };
              if (fileName) {
                part.fileName = fileName;
              }
              if (contentType) {
                part.contentType = contentType;
              }
              parts.push(part);
              totalBytes +=
                64 +
                utf8ByteLength(name) +
                utf8ByteLength(fileName) +
                estimateBase64Bytes(dataBase64);
              continue;
            }
            const filePath = row.value.trim();
            if (!filePath) {
              set({
                error: `Multipart file field '${name}' needs a selected file or path.`,
              });
              return;
            }
            const part: MultipartPartInput = { name, kind: "file", filePath };
            if (fileName) {
              part.fileName = fileName;
            }
            if (contentType) {
              part.contentType = contentType;
            }
            parts.push(part);
            totalBytes +=
              64 + utf8ByteLength(name) + utf8ByteLength(fileName) + utf8ByteLength(filePath);
          } else {
            const value = row.value;
            parts.push({ name, kind: "text", value });
            totalBytes += 64 + utf8ByteLength(name) + utf8ByteLength(value);
          }
        }
        multipartParts = parts;
      } else if (bodyMode === "binary") {
        sendBody = null;
        const hasPickedFile =
          binaryFile !== null &&
          typeof binaryFile.dataBase64 === "string" &&
          binaryFile.dataBase64.trim().length > 0;
        if (hasPickedFile && binaryFile !== null) {
          const fallbackName = binaryFileName.trim() || "file";
          const fileName = (binaryFile.fileName ?? "").trim() || fallbackName;
          const contentType =
            (binaryFile.contentType ?? "").trim() || mimeForFileName(fileName);
          binaryDataBase64 = binaryFile.dataBase64;
          binaryName = fileName;
          binaryContentType = contentType;
          totalBytes += estimateBase64Bytes(binaryDataBase64);
        } else {
          const path = binaryFileName.trim();
          if (!path) {
            set({ error: "Binary file path is required for binary body mode." });
            return;
          }
          binaryFilePath = path;
        }
      } else {
        sendBody = body;
        totalBytes += utf8ByteLength(body);
      }
    }

    if (sendsBody && totalBytes > MAX_UPLOAD_BYTES) {
      set({
        error: `Request body exceeds the 16 MiB limit (${formatByteSize(totalBytes)}; maximum ${formatByteSize(MAX_UPLOAD_BYTES)}).`,
      });
      return;
    }

    set({ isSending: true, error: null });
    try {
      const activeHeaders: Array<[string, string]> = headers
        .filter((h) => h.enabled && h.name.trim().length > 0)
        .map((h) => [h.name.trim(), h.value]);

      const args: ExecuteHttpArgs = {
        method,
        url: url.trim(),
        headers: activeHeaders,
        body: sendBody,
        bodyMode,
        environment: useWorkspaceStore.getState().activeEnv.trim() || "dev",
      };
      if (formFields !== undefined) {
        args.formFields = formFields;
      }
      if (multipartParts !== undefined) {
        args.multipartParts = multipartParts;
      }
      if (binaryFilePath !== undefined) {
        args.binaryFilePath = binaryFilePath;
      }
      if (binaryDataBase64 !== undefined) {
        args.binaryDataBase64 = binaryDataBase64;
      }
      if (binaryName !== undefined) {
        args.binaryFileName = binaryName;
      }
      if (binaryContentType !== undefined) {
        args.binaryContentType = binaryContentType;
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
