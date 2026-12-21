import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent as ReactDragEvent,
} from "react";
import { CodeMirrorPool } from "./CodeMirrorPool";
import {
  GraphQlConsole,
  GrpcConsole,
  McpConsole,
  SseConsole,
  WebSocketConsole,
} from "./ProtocolConsoles";
import {
  buildQuickJsScriptContextJson,
  extractHostFromUrl,
  extractPathParams,
  isTlsBypassActiveForUrl,
} from "../lib/responseUtils";
import {
  estimateBase64Bytes,
  formatByteSize,
  mimeForFileName,
  readFileAsBase64,
} from "../lib/mediaTypes";
import { runQuickJsScript } from "../lib/tauri";
import { useRadomeStore, type PickedFilePayload } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type {
  ApiKeyLocation,
  AssertionOperator,
  AssertionTarget,
  AuthType,
  BodyMode,
  ProtocolKind,
} from "../lib/types";

const HTTP_METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const PROTOCOLS: Array<{ id: ProtocolKind; label: string }> = [
  { id: "http", label: "HTTP/REST" },
  { id: "graphql", label: "GraphQL" },
  { id: "grpc", label: "gRPC" },
  { id: "websocket", label: "WebSocket" },
  { id: "sse", label: "SSE" },
  { id: "mcp", label: "MCP" },
];

const BODY_MODES: BodyMode[] = ["json", "xml", "raw", "form", "multipart", "binary"];
const BODY_MODE_LABELS: Record<BodyMode, string> = {
  json: "JSON",
  xml: "XML",
  raw: "Raw",
  form: "Form URL-Encoded",
  multipart: "Multipart Form-Data",
  binary: "Binary File",
};
const BODY_MODE_DESCRIPTIONS: Record<BodyMode, string> = {
  json: "JSON body — sent as application/json when no Content-Type header is set.",
  xml: "XML body — edit raw XML; sent as application/xml; charset=utf-8 when no Content-Type header is set.",
  raw: "Raw body — sent exactly as typed with no automatic Content-Type.",
  form: "Form URL-Encoded — key/value pairs sent as application/x-www-form-urlencoded.",
  multipart:
    "Multipart Form-Data — text fields and binary file parts sent with an auto-generated boundary.",
  binary:
    "Binary File — sends the selected file's raw bytes; Content-Type is detected from the file name/extension.",
};

/** Native file picker accept filter shared by multipart file parts and binary bodies. */
const FILE_ACCEPT =
  "image/*,.png,.jpg,.jpeg,.gif,.webp,.svg,.bmp,.ico,.avif,.tiff,.tif,.apng,application/octet-stream,.bin,.pdf,.json,.xml,.txt,.csv,.zip,.yaml,.yml";

const FOCUS_RING =
  "focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400/70 focus-visible:ring-offset-1 focus-visible:ring-offset-zinc-950";
const INPUT_CLASS = `rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-xs text-zinc-100 placeholder:text-zinc-500 focus:border-indigo-500 ${FOCUS_RING}`;
const BTN_SECONDARY_CLASS = `rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-xs font-medium text-zinc-200 hover:bg-zinc-800 ${FOCUS_RING}`;
const BTN_GHOST_CLASS = `rounded px-2 py-1 text-xs text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 ${FOCUS_RING}`;

type HttpTab = "params" | "headers" | "auth" | "body" | "cookies" | "chain" | "scripts";

function FilePickerButton({
  ariaLabel,
  onFile,
  buttonLabel = "Choose file",
  disabled = false,
}: {
  ariaLabel: string;
  onFile: (file: File) => void;
  buttonLabel?: string;
  disabled?: boolean;
}) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  return (
    <>
      <input
        ref={inputRef}
        type="file"
        accept={FILE_ACCEPT}
        aria-label={`${ariaLabel} input`}
        data-testid="file-picker-input"
        className="sr-only"
        tabIndex={-1}
        onChange={(e) => {
          const file = e.target.files?.[0];
          // Allow re-selecting the same file after clearing/replacing.
          e.target.value = "";
          if (file) {
            onFile(file);
          }
        }}
      />
      <button
        type="button"
        disabled={disabled}
        aria-label={ariaLabel}
        onClick={() => inputRef.current?.click()}
        className={`${BTN_SECONDARY_CLASS} disabled:cursor-not-allowed disabled:opacity-50`}
      >
        {buttonLabel}
      </button>
    </>
  );
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

function isDragLeavingElement(event: ReactDragEvent<HTMLElement>): boolean {
  const related = event.relatedTarget;
  return related instanceof Node && event.currentTarget.contains(related);
}

export function RequestPane() {
  const {
    protocol,
    method,
    url,
    queryParams,
    headers,
    body,
    bodyMode,
    formRows,
    binaryFileName,
    binaryFile,
    auth,
    tls,
    proxy,
    cookies,
    assertions,
    chainRules,
    preScript,
    postScript,
    response,
    isSending,
    setProtocol,
    setMethod,
    setUrl,
    setBody,
    setBodyMode,
    setBinaryFileName,
    setBinaryFile,
    setAuth,
    setTls,
    setProxy,
    addQueryParam,
    updateQueryParam,
    removeQueryParam,
    addHeader,
    updateHeader,
    removeHeader,
    addFormRow,
    updateFormRow,
    removeFormRow,
    addMultipartRow,
    updateMultipartRow,
    removeMultipartRow,
    setMultipartRowFile,
    addCookie,
    updateCookie,
    removeCookie,
    addAssertion,
    updateAssertion,
    removeAssertion,
    addChainRule,
    updateChainRule,
    removeChainRule,
    setPreScript,
    setPostScript,
    addScriptReport,
    sendRequest,
  } = useRadomeStore();

  const [reqTab, setReqTab] = useState<HttpTab>("headers");
  const [scriptPhase, setScriptPhase] = useState<"pre" | "post">("pre");
  const [scriptBusy, setScriptBusy] = useState(false);
  const [fileErrors, setFileErrors] = useState<Record<string, string>>({});
  const [binaryError, setBinaryError] = useState<string | null>(null);
  const [dragOverRowId, setDragOverRowId] = useState<string | null>(null);
  const [multipartAreaDragOver, setMultipartAreaDragOver] = useState(false);
  const [binaryDragOver, setBinaryDragOver] = useState(false);
  const editorWrapperRef = useRef<HTMLDivElement | null>(null);
  const { activeEnv, envVariables } = useWorkspaceStore();

  const pathParams = useMemo(() => extractPathParams(url), [url]);
  const activeHost = useMemo(() => extractHostFromUrl(url), [url]);
  const tlsBypassActive = isTlsBypassActiveForUrl(url, tls.dangerSkipVerifyForHost);

  const clearFileError = (rowId: string) => {
    setFileErrors((prev) => {
      if (!(rowId in prev)) {
        return prev;
      }
      const next = { ...prev };
      delete next[rowId];
      return next;
    });
  };

  const loadFileIntoMultipartRow = async (rowId: string, file: File): Promise<void> => {
    clearFileError(rowId);
    try {
      const dataBase64 = await readFileAsBase64(file);
      const picked: PickedFilePayload = {
        fileName: file.name,
        contentType: mimeForFileName(file.name, file.type || undefined),
        dataBase64,
        sizeBytes: file.size,
      };
      setMultipartRowFile(rowId, picked);
    } catch (err) {
      setFileErrors((prev) => ({ ...prev, [rowId]: errorMessage(err) }));
    }
  };

  const addMultipartRowWithFile = async (file: File): Promise<void> => {
    addMultipartRow("file");
    const rows = useRadomeStore.getState().formRows;
    const created = rows[rows.length - 1];
    if (created) {
      await loadFileIntoMultipartRow(created.id, file);
    }
  };

  /** Assigns dropped files: first to `preferredRowId` if given, otherwise empty file rows/new rows. */
  const handleMultipartFiles = async (
    files: File[],
    preferredRowId?: string,
  ): Promise<void> => {
    for (let i = 0; i < files.length; i += 1) {
      const file = files[i];
      if (!file) {
        continue;
      }
      if (i === 0 && preferredRowId) {
        await loadFileIntoMultipartRow(preferredRowId, file);
        continue;
      }
      const emptyRow = useRadomeStore
        .getState()
        .formRows.find(
          (r) =>
            r.id !== preferredRowId &&
            r.kind === "file" &&
            !(r.dataBase64 ?? "").trim() &&
            !(r.fileName ?? "").trim(),
        );
      if (emptyRow) {
        await loadFileIntoMultipartRow(emptyRow.id, file);
      } else {
        await addMultipartRowWithFile(file);
      }
    }
  };

  const handleMultipartDrop = (event: ReactDragEvent<HTMLDivElement>, rowId?: string) => {
    event.preventDefault();
    event.stopPropagation();
    setDragOverRowId(null);
    setMultipartAreaDragOver(false);
    const files = Array.from(event.dataTransfer?.files ?? []);
    if (files.length === 0) {
      return;
    }
    void handleMultipartFiles(files, rowId);
  };

  const clearMultipartRowFile = (rowId: string) => {
    clearFileError(rowId);
    updateFormRow(rowId, {
      fileName: undefined,
      contentType: undefined,
      dataBase64: undefined,
      fileSize: undefined,
    });
  };

  const changeMultipartRowKind = (rowId: string, kind: "text" | "file") => {
    clearFileError(rowId);
    if (kind === "text") {
      updateFormRow(rowId, {
        kind: "text",
        fileName: undefined,
        contentType: undefined,
        dataBase64: undefined,
        fileSize: undefined,
      });
    } else {
      updateMultipartRow(rowId, { kind });
    }
  };

  const loadBinaryFile = async (file: File): Promise<void> => {
    setBinaryError(null);
    try {
      const dataBase64 = await readFileAsBase64(file);
      setBinaryFile({
        fileName: file.name,
        contentType: mimeForFileName(file.name, file.type || undefined),
        dataBase64,
        sizeBytes: file.size,
      });
    } catch (err) {
      setBinaryError(errorMessage(err));
    }
  };

  const customContentTypeHeader = headers.find(
    (h) =>
      h.enabled &&
      h.name.trim().toLowerCase() === "content-type" &&
      h.value.trim().length > 0,
  );
  const binaryDetectedContentType = binaryFile
    ? (binaryFile.contentType ?? "").trim() || mimeForFileName(binaryFile.fileName)
    : binaryFileName.trim()
      ? mimeForFileName(binaryFileName.trim())
      : "application/octet-stream";
  const autoContentTypeHint =
    bodyMode === "binary"
      ? binaryFile || binaryFileName.trim()
        ? binaryDetectedContentType
        : "auto-detected from the selected file (fallback application/octet-stream)"
      : bodyMode === "xml"
        ? "application/xml; charset=utf-8"
        : bodyMode === "json"
          ? "application/json"
          : bodyMode === "form"
            ? "application/x-www-form-urlencoded"
            : bodyMode === "multipart"
              ? "multipart/form-data; boundary=<auto-generated>"
              : "none (raw body sent as-is)";
  const autoContentTypeNote =
    bodyMode === "raw"
      ? "No Content-Type header is added automatically."
      : bodyMode === "multipart"
        ? "Boundary is generated per request; manual Content-Type/Content-Length headers are ignored for multipart bodies."
        : customContentTypeHeader
          ? `Your ${customContentTypeHeader.name.trim() || "Content-Type"} header is set and takes precedence for this send.`
          : "Applied automatically only when no Content-Type header is set.";

  const showPooledCodeMirror =
    protocol === "http" &&
    ((reqTab === "body" && (bodyMode === "json" || bodyMode === "xml" || bodyMode === "raw")) ||
      reqTab === "scripts");

  const activeSlotKey =
    reqTab === "scripts" ? (scriptPhase === "pre" ? "pre-script" : "post-script") : "body";
  const activeEditorValue =
    reqTab === "scripts" ? (scriptPhase === "pre" ? preScript : postScript) : body;
  const handleEditorChange = (nextVal: string) => {
    if (reqTab === "scripts") {
      if (scriptPhase === "pre") {
        setPreScript(nextVal);
      } else {
        setPostScript(nextVal);
      }
    } else {
      setBody(nextVal);
    }
  };
  const activeEditorLanguage: "json" | "plain" =
    reqTab === "body" && bodyMode === "json" ? "json" : "plain";
  const activeEditorLabel =
    reqTab === "scripts"
      ? scriptPhase === "pre"
        ? "Pre-request QuickJS script"
        : "Post-response QuickJS script"
      : bodyMode === "xml"
        ? "Request body (XML)"
        : bodyMode === "raw"
          ? "Request body (Raw)"
          : "Request body";

  // CodeMirrorPool keeps one EditorView alive across mode switches; sync the
  // accessible label on the reused content element for XML/Raw/script modes.
  useEffect(() => {
    const content = editorWrapperRef.current?.querySelector(".cm-content");
    if (content) {
      content.setAttribute("aria-label", activeEditorLabel);
    }
  }, [activeEditorLabel, activeSlotKey, protocol]);

  const handleTestScript = async () => {
    setScriptBusy(true);
    try {
      const activeHeaders: Array<[string, string]> = headers
        .filter((h) => h.enabled && h.name.trim().length > 0)
        .map((h) => [h.name.trim(), h.value]);
      const resolvedEnv: Record<string, string> = {};
      for (const layer of ["base", activeEnv] as const) {
        for (const v of envVariables) {
          if (v.enabled && v.layer === layer && v.key.trim()) {
            resolvedEnv[v.key.trim()] = v.value;
          }
        }
      }
      const normalizedMethod = method.trim().toUpperCase();
      const contextJson = buildQuickJsScriptContextJson({
        method,
        url,
        headers: activeHeaders,
        body: normalizedMethod === "GET" || normalizedMethod === "HEAD" ? null : body,
        response,
        env: resolvedEnv,
      });
      const report = await runQuickJsScript({
        phase: scriptPhase,
        code: scriptPhase === "pre" ? preScript : postScript,
        contextJson,
      });
      addScriptReport(report);
    } finally {
      setScriptBusy(false);
    }
  };

  return (
    <section className="flex min-h-0 flex-col p-3">
      <div
        role="tablist"
        aria-label="Protocol Switcher"
        className="mb-2 flex flex-wrap items-center gap-1 border-b border-zinc-800 pb-2 text-xs"
      >
        {PROTOCOLS.map((p) => (
          <button
            key={p.id}
            type="button"
            role="tab"
            aria-selected={protocol === p.id}
            onClick={() => setProtocol(p.id)}
            className={`rounded px-2 py-1 font-medium ${FOCUS_RING} ${
              protocol === p.id
                ? "bg-indigo-600/25 text-indigo-100 ring-1 ring-indigo-500/50"
                : "text-zinc-300 hover:bg-zinc-900 hover:text-zinc-100"
            }`}
          >
            {p.label}
          </button>
        ))}

        {tlsBypassActive && (
          <span
            role="status"
            data-testid="tls-warning-badge"
            className="ml-auto rounded border border-rose-700 bg-rose-950/80 px-2 py-0.5 font-mono text-[10px] font-semibold text-rose-200"
          >
            ⚠ TLS VERIFY DISABLED ({tls.dangerSkipVerifyForHost})
          </span>
        )}
      </div>

      {protocol === "graphql" ? (
        <GraphQlConsole />
      ) : protocol === "grpc" ? (
        <GrpcConsole />
      ) : protocol === "websocket" ? (
        <WebSocketConsole />
      ) : protocol === "sse" ? (
        <SseConsole />
      ) : protocol === "mcp" ? (
        <McpConsole />
      ) : (
        <div className="flex min-h-0 flex-1 flex-col">
          <div className="mb-2 flex items-center gap-2">
            <select
              aria-label="HTTP Method"
              value={method}
              onChange={(e) => setMethod(e.target.value)}
              className="shrink-0 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-xs font-semibold text-zinc-100 focus:border-indigo-500 focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500/60"
            >
              {HTTP_METHODS.map((m) => (
                <option key={m} value={m}>
                  {m}
                </option>
              ))}
            </select>
            <input
              type="text"
              aria-label="Request URL"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  void sendRequest();
                }
              }}
              placeholder="Enter request URL (e.g. http://mock.invalid/users or {{ env.BASE_URL }}/v1/users)"
              className="min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-3 py-1.5 text-sm text-zinc-100 placeholder:text-zinc-500 focus:border-indigo-500 focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-500/60"
            />
            <button
              type="button"
              disabled={isSending}
              onClick={() => void sendRequest()}
              title="Send Request (Ctrl/Cmd+Enter)"
              className={`shrink-0 rounded bg-indigo-600 px-4 py-1.5 text-sm font-medium text-white hover:bg-indigo-500 disabled:opacity-50 ${FOCUS_RING}`}
            >
              {isSending ? "Sending..." : "Send"}
            </button>
          </div>

          <div
            data-testid="env-template-hint"
            className="mb-2 flex flex-wrap items-center gap-x-1.5 gap-y-1 rounded border border-zinc-800/80 bg-zinc-900/40 px-2 py-1 text-[11px] text-zinc-400"
          >
            <span>
              Active env:{" "}
              <span className="font-mono font-semibold text-indigo-200">
                {activeEnv.trim() || "dev"}
              </span>
            </span>
            <span aria-hidden="true">·</span>
            <span>Use</span>
            <code className="rounded bg-zinc-950 px-1 py-0.5 font-mono text-zinc-200">
              {"{{ env.BASE_URL }}"}
            </code>
            <span>or</span>
            <code className="rounded bg-zinc-950 px-1 py-0.5 font-mono text-zinc-200">
              {"{{ secret.API_TOKEN }}"}
            </code>
            <span>in the URL, headers, body, or auth fields — resolved at send time.</span>
          </div>

          <div className="mb-2 flex flex-wrap items-center gap-1 border-b border-zinc-800 pb-2 text-xs">
            {(
              [
                ["params", `Params (${queryParams.length + pathParams.length})`],
                ["headers", `Headers (${headers.length})`],
                ["auth", `Auth${auth.type !== "none" ? ` (${auth.type})` : ""}`],
                ["body", "Body"],
                ["cookies", `Cookies (${cookies.length})`],
                ["chain", `Chain & Tests (${assertions.length})`],
                ["scripts", "Scripts"],
              ] as Array<[HttpTab, string]>
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                aria-pressed={reqTab === id}
                onClick={() => setReqTab(id)}
                className={`rounded px-2 py-1 ${FOCUS_RING} ${
                  reqTab === id
                    ? "bg-zinc-800 text-white"
                    : "text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="flex min-h-0 flex-1 flex-col">
            {reqTab === "params" && (
              <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs">
                <div>
                  <div className="mb-1.5 flex items-center justify-between">
                    <span className="font-medium text-zinc-300">Query Parameters (URL Synced)</span>
                    <button
                      type="button"
                      onClick={addQueryParam}
                      className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-300 hover:bg-zinc-800"
                    >
                      + Add Param
                    </button>
                  </div>
                  <div className="space-y-1.5">
                    {queryParams.map((p, idx) => (
                      <div key={p.id} className="flex items-center gap-2">
                        <input
                          type="checkbox"
                          aria-label={`Enable query param ${idx + 1}`}
                          checked={p.enabled}
                          onChange={(e) => updateQueryParam(p.id, { enabled: e.target.checked })}
                          className="accent-indigo-500"
                        />
                        <input
                          type="text"
                          aria-label="Query param name"
                          value={p.name}
                          onChange={(e) => updateQueryParam(p.id, { name: e.target.value })}
                          placeholder="key"
                          className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                        />
                        <input
                          type="text"
                          aria-label="Query param value"
                          value={p.value}
                          onChange={(e) => updateQueryParam(p.id, { value: e.target.value })}
                          placeholder="value"
                          className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                        />
                        <button
                          type="button"
                          onClick={() => removeQueryParam(p.id)}
                          className="rounded px-2 py-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
                        >
                          Remove
                        </button>
                      </div>
                    ))}
                  </div>
                </div>

                {pathParams.length > 0 && (
                  <div className="rounded border border-zinc-800 bg-zinc-900/50 p-2">
                    <div className="mb-1 text-[11px] font-medium text-zinc-400">
                      Detected Path Parameters (:segment)
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {pathParams.map((pp) => (
                        <span
                          key={pp}
                          className="rounded bg-indigo-950 px-2 py-0.5 font-mono text-[11px] text-indigo-300"
                        >
                          :{pp}
                        </span>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            )}

            {reqTab === "headers" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto">
                {headers.map((h, index) => (
                  <div key={h.id} className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      aria-label={`Enable header ${index + 1}${h.name.trim() ? `: ${h.name.trim()}` : ""}`}
                      checked={h.enabled}
                      onChange={(e) => updateHeader(h.id, { enabled: e.target.checked })}
                      className="accent-indigo-500"
                    />
                    <input
                      type="text"
                      aria-label="Header name"
                      value={h.name}
                      placeholder="Header name"
                      onChange={(e) => updateHeader(h.id, { name: e.target.value })}
                      className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-xs"
                    />
                    <input
                      type="text"
                      aria-label="Header value"
                      value={h.value}
                      placeholder="Value (supports {{ env.* }} / {{ secret.* }})"
                      onChange={(e) => updateHeader(h.id, { value: e.target.value })}
                      className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-xs"
                    />
                    <button
                      type="button"
                      onClick={() => removeHeader(h.id)}
                      className="rounded px-2 py-1 text-xs text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
                    >
                      Remove
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={addHeader}
                    className="rounded border border-zinc-700 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-800"
                  >
                    + Add Header
                  </button>
                </div>
              </div>
            )}

            {reqTab === "auth" && (
              <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs">
                <div className="rounded border border-zinc-800 bg-zinc-900/50 p-3">
                  <div className="mb-2 flex items-center justify-between gap-2">
                    <label htmlFor="auth-type-select" className="font-semibold text-zinc-200">
                      Authentication Scheme
                    </label>
                    <select
                      id="auth-type-select"
                      aria-label="Authentication Type"
                      value={auth.type}
                      onChange={(e) => setAuth({ type: e.target.value as AuthType })}
                      className={`rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1 text-xs text-zinc-100 ${FOCUS_RING}`}
                    >
                      <option value="none">None</option>
                      <option value="bearer">Bearer Token</option>
                      <option value="basic">Basic Auth</option>
                      <option value="digest">HTTP Digest</option>
                      <option value="api_key">API Key</option>
                      <option value="oauth2_pkce">OAuth 2.0 (PKCE)</option>
                      <option value="aws_sigv4">AWS SigV4</option>
                      <option value="gcp_jwt">GCP Service Account JWT</option>
                    </select>
                  </div>

                  {auth.type === "bearer" && (
                    <input
                      type="text"
                      aria-label="Bearer token"
                      value={auth.token ?? ""}
                      onChange={(e) => setAuth({ token: e.target.value })}
                      placeholder="{{ secret.API_TOKEN }}"
                      className={`${INPUT_CLASS} w-full bg-zinc-950 py-1.5 font-mono`}
                    />
                  )}
                  {(auth.type === "basic" || auth.type === "digest") && (
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        aria-label="Auth username"
                        value={auth.username ?? ""}
                        onChange={(e) => setAuth({ username: e.target.value })}
                        placeholder="Username or {{ env.USERNAME }}"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                      <input
                        type="password"
                        aria-label="Auth password"
                        value={auth.password ?? ""}
                        onChange={(e) => setAuth({ password: e.target.value })}
                        placeholder="{{ secret.PASSWORD }}"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                    </div>
                  )}
                  {auth.type === "api_key" && (
                    <div className="space-y-1.5">
                      <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                        <input
                          type="text"
                          aria-label="API Key Name"
                          value={auth.apiKeyName ?? "X-Api-Key"}
                          onChange={(e) => setAuth({ apiKeyName: e.target.value })}
                          placeholder="X-Api-Key or {{ env.API_KEY_NAME }}"
                          className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                        />
                        <input
                          type="text"
                          aria-label="API Key Value"
                          value={auth.apiKeyValue ?? ""}
                          onChange={(e) => setAuth({ apiKeyValue: e.target.value })}
                          placeholder="{{ secret.API_KEY }}"
                          className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                        />
                        <select
                          aria-label="API Key Location"
                          value={auth.apiKeyIn ?? "header"}
                          onChange={(e) =>
                            setAuth({ apiKeyIn: e.target.value as ApiKeyLocation })
                          }
                          className={`rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 text-xs text-zinc-100 ${FOCUS_RING}`}
                        >
                          <option value="header">Header</option>
                          <option value="query">Query</option>
                          <option value="cookie">Cookie</option>
                        </select>
                      </div>
                      <p className="text-[11px] text-zinc-400">
                        The API key is added to the selected header, query parameter, or Cookie
                        header. Values support{" "}
                        <code className="font-mono text-zinc-300">{"{{ env.NAME }}"}</code> and{" "}
                        <code className="font-mono text-zinc-300">{"{{ secret.NAME }}"}</code>.
                      </p>
                    </div>
                  )}
                  {auth.type === "oauth2_pkce" && (
                    <div className="space-y-2">
                      <input
                        type="text"
                        aria-label="OAuth access token"
                        value={auth.token ?? ""}
                        onChange={(e) => setAuth({ token: e.target.value })}
                        placeholder="{{ secret.OAUTH_TOKEN }}"
                        className={`${INPUT_CLASS} w-full bg-zinc-950 py-1.5 font-mono`}
                      />
                      <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                        <input
                          type="text"
                          aria-label="OAuth Authorize URL"
                          value={auth.oauthAuthUrl ?? ""}
                          onChange={(e) => setAuth({ oauthAuthUrl: e.target.value })}
                          placeholder="Authorize URL"
                          className={`${INPUT_CLASS} bg-zinc-950 py-1.5`}
                        />
                        <input
                          type="text"
                          aria-label="OAuth Token URL"
                          value={auth.oauthTokenUrl ?? ""}
                          onChange={(e) => setAuth({ oauthTokenUrl: e.target.value })}
                          placeholder="Token URL"
                          className={`${INPUT_CLASS} bg-zinc-950 py-1.5`}
                        />
                        <input
                          type="text"
                          aria-label="OAuth Client ID"
                          value={auth.oauthClientId ?? ""}
                          onChange={(e) => setAuth({ oauthClientId: e.target.value })}
                          placeholder="Client ID"
                          className={`${INPUT_CLASS} bg-zinc-950 py-1.5`}
                        />
                        <input
                          type="text"
                          aria-label="OAuth Scope"
                          value={auth.oauthScope ?? ""}
                          onChange={(e) => setAuth({ oauthScope: e.target.value })}
                          placeholder="openid profile"
                          className={`${INPUT_CLASS} bg-zinc-950 py-1.5`}
                        />
                      </div>
                      <p
                        data-testid="oauth-pkce-note"
                        className="rounded border border-amber-800/70 bg-amber-950/40 px-2 py-1.5 text-[11px] text-amber-100"
                      >
                        Desktop sends use the access token above as a Bearer token. The
                        interactive PKCE browser flow is not wired yet — without a token, send
                        returns an error.
                      </p>
                    </div>
                  )}
                  {auth.type === "aws_sigv4" && (
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                      <input
                        type="text"
                        aria-label="AWS Access Key ID"
                        value={auth.awsAccessKeyId ?? ""}
                        onChange={(e) => setAuth({ awsAccessKeyId: e.target.value })}
                        placeholder="Access Key ID or {{ env.AWS_ACCESS_KEY_ID }}"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                      <input
                        type="text"
                        aria-label="AWS Secret Key Vault Ref"
                        value={auth.awsSecretKeyRef ?? ""}
                        onChange={(e) => setAuth({ awsSecretKeyRef: e.target.value })}
                        placeholder="{{ secret.AWS_SECRET }}"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                      <input
                        type="text"
                        aria-label="AWS Region"
                        value={auth.awsRegion ?? "us-east-1"}
                        onChange={(e) => setAuth({ awsRegion: e.target.value })}
                        placeholder="us-east-1 or {{ env.AWS_REGION }}"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                      <input
                        type="text"
                        aria-label="AWS Service"
                        value={auth.awsService ?? "execute-api"}
                        onChange={(e) => setAuth({ awsService: e.target.value })}
                        placeholder="execute-api or {{ env.AWS_SERVICE }}"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                    </div>
                  )}
                  {auth.type === "gcp_jwt" && (
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                      <input
                        type="text"
                        aria-label="GCP Service Account Email"
                        value={auth.gcpServiceAccountEmail ?? ""}
                        onChange={(e) => setAuth({ gcpServiceAccountEmail: e.target.value })}
                        placeholder="svc@project.iam.gserviceaccount.com"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                      <input
                        type="text"
                        aria-label="GCP Audience"
                        value={auth.gcpAudience ?? ""}
                        onChange={(e) => setAuth({ gcpAudience: e.target.value })}
                        placeholder="https://service.run.app"
                        className={`${INPUT_CLASS} bg-zinc-950 py-1.5 font-mono`}
                      />
                    </div>
                  )}
                  {(auth.type === "digest" || auth.type === "gcp_jwt") && (
                    <div
                      role="alert"
                      data-testid="auth-unsupported-note"
                      className="mt-2 rounded border border-amber-700/80 bg-amber-950/50 px-2.5 py-2 text-[11px] text-amber-100"
                    >
                      {auth.type === "digest"
                        ? "HTTP Digest auth is not yet supported for desktop sends — send will return an error."
                        : "GCP Service Account JWT auth is not yet supported for desktop sends — send will return an error."}
                    </div>
                  )}
                  <p data-testid="auth-template-hint" className="mt-2 text-[11px] text-zinc-400">
                    Auth fields accept templates such as{" "}
                    <code className="font-mono text-zinc-300">{"{{ env.NAME }}"}</code> and{" "}
                    <code className="font-mono text-zinc-300">{"{{ secret.NAME }}"}</code>; the
                    desktop backend resolves them before the request is sent.
                  </p>
                </div>

                <div className="rounded border border-zinc-800 bg-zinc-900/50 p-3 space-y-2">
                  <div className="font-semibold text-zinc-200">Per-Host TLS / mTLS & Proxy</div>
                  <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                    <input
                      type="text"
                      aria-label="Custom CA Certificate Path"
                      value={tls.caCertPath}
                      onChange={(e) => setTls({ caCertPath: e.target.value })}
                      placeholder="Custom CA (.pem)"
                      className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Client mTLS Cert Path"
                      value={tls.clientCertPath}
                      onChange={(e) => setTls({ clientCertPath: e.target.value })}
                      placeholder="Client Cert (.pem)"
                      className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Client mTLS Key Path"
                      value={tls.clientKeyPath}
                      onChange={(e) => setTls({ clientKeyPath: e.target.value })}
                      placeholder="Client Key (.pem)"
                      className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono"
                    />
                  </div>

                  <div className="rounded border border-rose-900/50 bg-rose-950/20 p-2">
                    <label className="flex items-center gap-2 text-[11px] text-rose-200">
                      <input
                        type="checkbox"
                        aria-label="Allow insecure TLS verification bypass for host"
                        checked={Boolean(tls.dangerSkipVerifyForHost)}
                        onChange={(e) =>
                          setTls({
                            dangerSkipVerifyForHost: e.target.checked
                              ? activeHost ?? "localhost"
                              : null,
                          })
                        }
                        className="accent-rose-500"
                      />
                      <span>
                        Opt-in `danger_skip_verify_for_host` (per-host only; never global)
                      </span>
                    </label>
                    {tls.dangerSkipVerifyForHost !== null && (
                      <input
                        type="text"
                        aria-label="Insecure TLS bypass host"
                        value={tls.dangerSkipVerifyForHost}
                        onChange={(e) => setTls({ dangerSkipVerifyForHost: e.target.value })}
                        placeholder="dev.internal.local"
                        className="mt-1.5 w-full rounded border border-rose-800 bg-zinc-950 px-2 py-1 font-mono text-rose-200"
                      />
                    )}
                  </div>

                  <div className="flex items-center gap-2 pt-1">
                    <label className="flex shrink-0 items-center gap-1.5 text-zinc-300">
                      <input
                        type="checkbox"
                        checked={proxy.enabled}
                        onChange={(e) => setProxy({ enabled: e.target.checked })}
                        className="accent-indigo-500"
                      />
                      Proxy
                    </label>
                    <input
                      type="text"
                      aria-label="Proxy URL"
                      disabled={!proxy.enabled}
                      value={proxy.url}
                      onChange={(e) => setProxy({ url: e.target.value })}
                      placeholder="http://127.0.0.1:8080 or socks5://..."
                      className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono disabled:opacity-40"
                    />
                  </div>
                </div>
              </div>
            )}

            {reqTab === "body" && (
              <div className="mb-2 flex flex-col gap-1.5 text-xs">
                <div className="flex flex-wrap items-center gap-2">
                  <span id="body-mode-label" className="font-medium text-zinc-300">
                    Body Type
                  </span>
                  <div
                    role="group"
                    aria-labelledby="body-mode-label"
                    data-testid="body-mode-tabs"
                    className="inline-flex flex-wrap gap-1 rounded-lg border border-zinc-800 bg-zinc-950/70 p-1"
                  >
                    {BODY_MODES.map((mode) => (
                      <button
                        key={mode}
                        type="button"
                        aria-pressed={bodyMode === mode}
                        aria-label={`Body mode ${BODY_MODE_LABELS[mode]}`}
                        title={BODY_MODE_LABELS[mode]}
                        data-testid={`body-mode-tab-${mode}`}
                        onClick={() => setBodyMode(mode)}
                        className={`rounded px-2.5 py-1 text-[11px] font-semibold uppercase tracking-wide ${FOCUS_RING} ${
                          bodyMode === mode
                            ? "bg-indigo-600/40 text-indigo-50 ring-1 ring-inset ring-indigo-400/60"
                            : "text-zinc-400 hover:bg-zinc-800/80 hover:text-zinc-100"
                        }`}
                      >
                        {mode}
                      </button>
                    ))}
                  </div>
                </div>
                <p data-testid="body-mode-description" className="text-[11px] text-zinc-400">
                  {BODY_MODE_DESCRIPTIONS[bodyMode]}
                </p>
                <div
                  data-testid="auto-content-type-hint"
                  className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 rounded border border-zinc-800/80 bg-zinc-900/40 px-2 py-1 text-[11px] text-zinc-400"
                >
                  <span className="font-medium text-zinc-300">Auto Content-Type:</span>
                  <code
                    data-testid="auto-content-type-value"
                    className="rounded bg-zinc-950 px-1 py-0.5 font-mono text-indigo-200"
                  >
                    {autoContentTypeHint}
                  </code>
                  <span data-testid="auto-content-type-note">· {autoContentTypeNote}</span>
                </div>
              </div>
            )}

            {reqTab === "body" && bodyMode === "form" && (
              <div
                data-testid="form-urlencoded-editor"
                className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs"
              >
                <p className="text-[11px] text-zinc-400">
                  Key/value pairs are URL-encoded into the request body. Values support{" "}
                  <code className="font-mono text-zinc-300">{"{{ env.NAME }}"}</code> and{" "}
                  <code className="font-mono text-zinc-300">{"{{ secret.NAME }}"}</code>.
                </p>
                <div className="space-y-1.5">
                  {formRows.map((row, idx) => (
                    <div key={row.id} className="flex items-center gap-2">
                      <input
                        type="checkbox"
                        aria-label={`Enable form field ${idx + 1}`}
                        checked={row.enabled}
                        onChange={(e) => updateFormRow(row.id, { enabled: e.target.checked })}
                        className="accent-indigo-500"
                      />
                      <input
                        type="text"
                        aria-label="Form field name"
                        value={row.name}
                        onChange={(e) => updateFormRow(row.id, { name: e.target.value })}
                        placeholder="key"
                        className={`${INPUT_CLASS} w-1/3 font-mono`}
                      />
                      <input
                        type="text"
                        aria-label="Form field value"
                        value={row.value}
                        onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                        placeholder="value"
                        className={`${INPUT_CLASS} min-w-0 flex-1 font-mono`}
                      />
                      <button
                        type="button"
                        onClick={() => removeFormRow(row.id)}
                        className={`${BTN_GHOST_CLASS} hover:text-rose-200`}
                      >
                        Remove
                      </button>
                    </div>
                  ))}
                </div>
                <div>
                  <button type="button" onClick={addFormRow} className={BTN_SECONDARY_CLASS}>
                    + Add Field
                  </button>
                </div>
              </div>
            )}

            {reqTab === "body" && bodyMode === "multipart" && (
              <div
                data-testid="multipart-drop-zone"
                onDragOver={(e) => {
                  e.preventDefault();
                  if (e.dataTransfer) {
                    e.dataTransfer.dropEffect = "copy";
                  }
                  setMultipartAreaDragOver(true);
                }}
                onDragLeave={(e) => {
                  if (!isDragLeavingElement(e)) {
                    setMultipartAreaDragOver(false);
                  }
                }}
                onDrop={(e) => handleMultipartDrop(e)}
                className={`flex min-h-0 flex-1 flex-col gap-2 overflow-auto rounded-lg border border-dashed p-2 text-xs transition-colors ${
                  multipartAreaDragOver
                    ? "border-indigo-400 bg-indigo-950/20 ring-2 ring-indigo-400/50"
                    : "border-zinc-800"
                }`}
              >
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    aria-label="Add Text"
                    onClick={() => addMultipartRow("text")}
                    className={BTN_SECONDARY_CLASS}
                  >
                    + Add Text
                  </button>
                  <button
                    type="button"
                    aria-label="Add File"
                    onClick={() => addMultipartRow("file")}
                    className={BTN_SECONDARY_CLASS}
                  >
                    + Add File
                  </button>
                  <span className="ml-auto text-[11px] text-zinc-500">
                    Drag &amp; drop files here or per file row (max 16 MiB per request).
                  </span>
                </div>

                {formRows.map((row, idx) => {
                  const kind = row.kind === "file" ? "file" : "text";
                  const rowError = fileErrors[row.id];
                  const rowDragging = dragOverRowId === row.id;
                  return (
                    <div
                      key={row.id}
                      data-testid={`multipart-row-${idx}`}
                      data-kind={kind}
                      onDragOver={
                        kind === "file"
                          ? (e) => {
                              e.preventDefault();
                              e.stopPropagation();
                              if (e.dataTransfer) {
                                e.dataTransfer.dropEffect = "copy";
                              }
                              setDragOverRowId(row.id);
                            }
                          : undefined
                      }
                      onDragLeave={
                        kind === "file"
                          ? (e) => {
                              if (!isDragLeavingElement(e)) {
                                setDragOverRowId((cur) => (cur === row.id ? null : cur));
                              }
                            }
                          : undefined
                      }
                      onDrop={kind === "file" ? (e) => handleMultipartDrop(e, row.id) : undefined}
                      className={`rounded-lg border p-2 transition-colors ${
                        rowDragging
                          ? "border-indigo-400 bg-indigo-950/30 ring-2 ring-indigo-400/60"
                          : "border-zinc-800 bg-zinc-900/30"
                      }`}
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <input
                          type="checkbox"
                          aria-label={`Enable multipart field ${idx + 1}`}
                          checked={row.enabled}
                          onChange={(e) => updateFormRow(row.id, { enabled: e.target.checked })}
                          className="accent-indigo-500"
                        />
                        <input
                          type="text"
                          aria-label={`Multipart field name ${idx + 1}`}
                          value={row.name}
                          onChange={(e) => updateFormRow(row.id, { name: e.target.value })}
                          placeholder="Field name"
                          className={`${INPUT_CLASS} w-40 font-mono`}
                        />
                        <select
                          aria-label={`Multipart field type ${idx + 1}`}
                          value={kind}
                          onChange={(e) =>
                            changeMultipartRowKind(row.id, e.target.value as "text" | "file")
                          }
                          className={`rounded border border-zinc-800 bg-zinc-950 px-2 py-1 text-xs text-zinc-100 ${FOCUS_RING}`}
                        >
                          <option value="text">Text</option>
                          <option value="file">File</option>
                        </select>
                        {kind === "text" ? (
                          <input
                            type="text"
                            aria-label={`Multipart field value ${idx + 1}`}
                            value={row.value}
                            onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                            placeholder="Value (supports {{ env.* }} / {{ secret.* }})"
                            className={`${INPUT_CLASS} min-w-0 flex-1 font-mono`}
                          />
                        ) : (
                          <>
                            <FilePickerButton
                              ariaLabel={`Choose file for multipart field ${idx + 1}`}
                              onFile={(file) => void loadFileIntoMultipartRow(row.id, file)}
                            />
                            <input
                              type="text"
                              aria-label={`Multipart file path fallback ${idx + 1}`}
                              value={row.value}
                              onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                              placeholder="or path fallback (/path/to/file)"
                              className={`${INPUT_CLASS} min-w-0 flex-1 font-mono`}
                            />
                          </>
                        )}
                        <button
                          type="button"
                          onClick={() => {
                            clearFileError(row.id);
                            removeMultipartRow(row.id);
                          }}
                          className={`${BTN_GHOST_CLASS} hover:text-rose-200`}
                        >
                          Remove
                        </button>
                      </div>

                      {kind === "file" && (
                        <div className="mt-2 space-y-1.5">
                          {row.fileName || row.dataBase64 ? (
                            <div
                              data-testid="multipart-file-info"
                              className="flex flex-wrap items-center gap-2 rounded border border-indigo-900/60 bg-indigo-950/20 px-2 py-1 text-[11px]"
                            >
                              <span className="font-mono font-medium text-zinc-100">
                                {row.fileName || "(unnamed file)"}
                              </span>
                              <span className="text-zinc-400">
                                {formatByteSize(
                                  row.fileSize ?? estimateBase64Bytes(row.dataBase64 ?? ""),
                                )}
                              </span>
                              <span className="font-mono text-indigo-200">
                                {row.contentType || mimeForFileName(row.fileName ?? "")}
                              </span>
                              <button
                                type="button"
                                aria-label={`Clear selected file for multipart field ${idx + 1}`}
                                onClick={() => clearMultipartRowFile(row.id)}
                                className={`ml-auto ${BTN_GHOST_CLASS} text-rose-200 hover:bg-rose-950/40 hover:text-rose-100`}
                              >
                                Clear file
                              </button>
                            </div>
                          ) : (
                            <p className="text-[11px] text-zinc-500">
                              No file selected — choose a file or drop one onto this row.
                            </p>
                          )}
                          {rowError && (
                            <p
                              role="alert"
                              data-testid={`multipart-row-error-${idx}`}
                              className="rounded border border-rose-800/70 bg-rose-950/40 px-2 py-1 text-[11px] text-rose-200"
                            >
                              {rowError}
                            </p>
                          )}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}

            {reqTab === "body" && bodyMode === "binary" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs">
                <div
                  data-testid="binary-drop-zone"
                  onDragOver={(e) => {
                    e.preventDefault();
                    if (e.dataTransfer) {
                      e.dataTransfer.dropEffect = "copy";
                    }
                    setBinaryDragOver(true);
                  }}
                  onDragLeave={(e) => {
                    if (!isDragLeavingElement(e)) {
                      setBinaryDragOver(false);
                    }
                  }}
                  onDrop={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setBinaryDragOver(false);
                    const file = Array.from(e.dataTransfer?.files ?? [])[0];
                    if (file) {
                      void loadBinaryFile(file);
                    }
                  }}
                  className={`flex flex-col items-center justify-center gap-2 rounded-lg border border-dashed p-4 text-center transition-colors ${
                    binaryDragOver
                      ? "border-indigo-400 bg-indigo-950/30 ring-2 ring-indigo-400/60"
                      : "border-zinc-700 bg-zinc-900/40"
                  }`}
                >
                  <div className="text-sm font-medium text-zinc-200">Binary File Body</div>
                  <p className="max-w-lg text-[11px] text-zinc-400">
                    Choose or drop a file to send its raw bytes (max 16 MiB per request). The
                    Content-Type is detected from the file extension unless a Content-Type header
                    is set manually.
                  </p>
                  <div className="flex flex-wrap items-center justify-center gap-2">
                    <FilePickerButton
                      ariaLabel="Choose binary file"
                      onFile={(file) => void loadBinaryFile(file)}
                    />
                    {binaryFile && (
                      <button
                        type="button"
                        onClick={() => {
                          setBinaryFile(null);
                          setBinaryError(null);
                        }}
                        className={`${BTN_SECONDARY_CLASS} text-rose-200 hover:bg-rose-950/40`}
                      >
                        Clear file
                      </button>
                    )}
                  </div>
                  {binaryFile && (
                    <div
                      data-testid="binary-file-info"
                      className="flex flex-wrap items-center justify-center gap-2 rounded border border-indigo-900/60 bg-indigo-950/20 px-2 py-1 text-[11px]"
                    >
                      <span className="font-mono font-medium text-zinc-100">
                        {binaryFile.fileName}
                      </span>
                      <span className="text-zinc-400">
                        {formatByteSize(
                          binaryFile.sizeBytes ?? estimateBase64Bytes(binaryFile.dataBase64),
                        )}
                      </span>
                      <span className="font-mono text-indigo-200">
                        {binaryFile.contentType}
                      </span>
                    </div>
                  )}
                  {binaryError && (
                    <p
                      role="alert"
                      data-testid="binary-file-error"
                      className="rounded border border-rose-800/70 bg-rose-950/40 px-2 py-1 text-[11px] text-rose-200"
                    >
                      {binaryError}
                    </p>
                  )}
                  {!binaryFile && !binaryFileName.trim() && (
                    <p data-testid="binary-missing-hint" className="text-[11px] text-amber-300/90">
                      No binary file selected or path provided — send will return an error.
                    </p>
                  )}
                </div>

                <div className="rounded border border-zinc-800 bg-zinc-900/30 p-2">
                  <label
                    htmlFor="binary-path-fallback"
                    className="mb-1 block text-[11px] font-medium text-zinc-300"
                  >
                    Local file path fallback (legacy)
                  </label>
                  <input
                    id="binary-path-fallback"
                    type="text"
                    aria-label="Binary upload file path"
                    value={binaryFileName}
                    onChange={(e) => setBinaryFileName(e.target.value)}
                    placeholder="/path/to/artifact.bin"
                    className={`${INPUT_CLASS} w-full font-mono`}
                  />
                  <p className="mt-1 text-[11px] text-zinc-400">
                    Used only when no file is picked above; the desktop backend reads the path
                    directly.
                  </p>
                </div>
              </div>
            )}

            {reqTab === "cookies" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs">
                <div className="text-[11px] text-zinc-400">
                  Cookie Jar (in-memory / Rust-scoped; never persisted to browser storage or Git).
                </div>
                {cookies.map((c) => (
                  <div key={c.id} className="grid grid-cols-12 items-center gap-1.5">
                    <input
                      type="text"
                      aria-label="Cookie domain"
                      value={c.domain}
                      onChange={(e) => updateCookie(c.id, { domain: e.target.value })}
                      className="col-span-3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Cookie name"
                      value={c.name}
                      onChange={(e) => updateCookie(c.id, { name: e.target.value })}
                      placeholder="name"
                      className="col-span-3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Cookie value"
                      value={c.value}
                      onChange={(e) => updateCookie(c.id, { value: e.target.value })}
                      placeholder="value"
                      className="col-span-4 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => removeCookie(c.id)}
                      className="col-span-2 rounded px-2 py-1 text-zinc-400 hover:bg-zinc-800"
                    >
                      Remove
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={addCookie}
                    className="rounded border border-zinc-700 px-2.5 py-1 text-zinc-300 hover:bg-zinc-800"
                  >
                    + Add Cookie
                  </button>
                </div>
              </div>
            )}

            {reqTab === "chain" && (
              <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-auto text-xs">
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-zinc-200">Declarative Assertions</span>
                    <button
                      type="button"
                      onClick={addAssertion}
                      className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-200 hover:bg-zinc-800"
                    >
                      + Add Assertion
                    </button>
                  </div>
                  {assertions.map((a, idx) => (
                    <div key={a.id} className="flex flex-wrap items-center gap-1.5">
                      <input
                        type="checkbox"
                        aria-label={`Enable assertion ${idx + 1}`}
                        checked={a.enabled}
                        onChange={(e) => updateAssertion(a.id, { enabled: e.target.checked })}
                        className="accent-indigo-500"
                      />
                      <select
                        aria-label="Assertion target"
                        value={a.target}
                        onChange={(e) =>
                          updateAssertion(a.id, { target: e.target.value as AssertionTarget })
                        }
                        className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-1"
                      >
                        <option value="status">status</option>
                        <option value="latency_ms">latency_ms</option>
                        <option value="header">header</option>
                        <option value="jsonpath">jsonpath</option>
                        <option value="body_contains">body_contains</option>
                      </select>
                      <input
                        type="text"
                        aria-label="Assertion expression"
                        value={a.expression}
                        onChange={(e) => updateAssertion(a.id, { expression: e.target.value })}
                        placeholder="$.ok / content-type"
                        className="w-28 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                      />
                      <select
                        aria-label="Assertion operator"
                        value={a.operator}
                        onChange={(e) =>
                          updateAssertion(a.id, { operator: e.target.value as AssertionOperator })
                        }
                        className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-1 font-mono"
                      >
                        <option value="eq">==</option>
                        <option value="neq">!=</option>
                        <option value="contains">contains</option>
                        <option value="lt">&lt;</option>
                        <option value="gt">&gt;</option>
                        <option value="exists">exists</option>
                      </select>
                      <input
                        type="text"
                        aria-label="Assertion expected value"
                        value={a.expected}
                        onChange={(e) => updateAssertion(a.id, { expected: e.target.value })}
                        placeholder="expected"
                        className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                      />
                      <button
                        type="button"
                        onClick={() => removeAssertion(a.id)}
                        className="rounded px-1.5 py-1 text-zinc-400 hover:bg-zinc-800"
                      >
                        ×
                      </button>
                    </div>
                  ))}
                </div>

                <div className="space-y-1.5 border-t border-zinc-800 pt-3">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-zinc-200">
                      Request Chaining DAG (`{`{{ chain('req', '$.path') }}`}`)
                    </span>
                    <button
                      type="button"
                      onClick={addChainRule}
                      className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-200 hover:bg-zinc-800"
                    >
                      + Add Chain Rule
                    </button>
                  </div>
                  {chainRules.map((c, idx) => (
                    <div key={c.id} className="flex items-center gap-1.5">
                      <input
                        type="checkbox"
                        aria-label={`Enable chain rule ${idx + 1}`}
                        checked={c.enabled}
                        onChange={(e) => updateChainRule(c.id, { enabled: e.target.checked })}
                        className="accent-indigo-500"
                      />
                      <input
                        type="text"
                        aria-label="Chain variable name"
                        value={c.variableName}
                        onChange={(e) => updateChainRule(c.id, { variableName: e.target.value })}
                        placeholder="VAR_NAME"
                        className="w-28 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="Chain source request id"
                        value={c.sourceRequestId}
                        onChange={(e) =>
                          updateChainRule(c.id, { sourceRequestId: e.target.value })
                        }
                        placeholder="source-request-id"
                        className="w-36 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="Chain JSONPath"
                        value={c.jsonPath}
                        onChange={(e) => updateChainRule(c.id, { jsonPath: e.target.value })}
                        placeholder="$.token"
                        className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                      />
                      <button
                        type="button"
                        onClick={() => removeChainRule(c.id)}
                        className="rounded px-1.5 py-1 text-zinc-400 hover:bg-zinc-800"
                      >
                        ×
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {reqTab === "scripts" && (
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    aria-pressed={scriptPhase === "pre"}
                    onClick={() => setScriptPhase("pre")}
                    className={`rounded px-2 py-0.5 ${
                      scriptPhase === "pre"
                        ? "bg-zinc-800 text-white"
                        : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    Pre-Request
                  </button>
                  <button
                    type="button"
                    aria-pressed={scriptPhase === "post"}
                    onClick={() => setScriptPhase("post")}
                    className={`rounded px-2 py-0.5 ${
                      scriptPhase === "post"
                        ? "bg-zinc-800 text-white"
                        : "text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    Post-Response
                  </button>
                </div>
                <div className="flex items-center gap-2">
                  <span className="rounded border border-emerald-900/70 bg-emerald-950/40 px-2 py-0.5 font-mono text-[10px] text-emerald-300">
                    QuickJS Sandbox: 32 MiB / 3,000 ms (No FS/Shell)
                  </span>
                  <button
                    type="button"
                    disabled={scriptBusy}
                    onClick={() => void handleTestScript()}
                    className="rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
                  >
                    {scriptBusy ? "Running..." : "Test Run"}
                  </button>
                </div>
              </div>
            )}

            {/* Single persistent pooled CodeMirror 6 instance kept alive via CSS across tab switches */}
            <div
              ref={editorWrapperRef}
              className={showPooledCodeMirror ? "min-h-0 flex-1" : "hidden"}
            >
              <CodeMirrorPool
                value={activeEditorValue}
                onChange={handleEditorChange}
                visible={showPooledCodeMirror}
                slotKey={activeSlotKey}
                language={activeEditorLanguage}
                ariaLabel={activeEditorLabel}
              />
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
