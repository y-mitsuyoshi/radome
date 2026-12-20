import { useMemo, useState } from "react";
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
import { runQuickJsScript } from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type {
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

type HttpTab = "params" | "headers" | "auth" | "body" | "cookies" | "chain" | "scripts";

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
  const { activeEnv, envVariables } = useWorkspaceStore();

  const pathParams = useMemo(() => extractPathParams(url), [url]);
  const activeHost = useMemo(() => extractHostFromUrl(url), [url]);
  const tlsBypassActive = isTlsBypassActiveForUrl(url, tls.dangerSkipVerifyForHost);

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
      : "Request body";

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
      const contextJson = buildQuickJsScriptContextJson({
        method,
        url,
        headers: activeHeaders,
        body: method === "GET" || method === "HEAD" ? null : body,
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
            className={`rounded px-2 py-1 font-medium ${
              protocol === p.id
                ? "bg-indigo-600/25 text-indigo-200 ring-1 ring-indigo-500/50"
                : "text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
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
              className="shrink-0 rounded bg-indigo-600 px-4 py-1.5 text-sm font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
            >
              {isSending ? "Sending..." : "Send"}
            </button>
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
                className={`rounded px-2 py-1 ${
                  reqTab === id
                    ? "bg-zinc-800 text-white"
                    : "text-zinc-400 hover:text-zinc-200"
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
                      className="rounded border border-zinc-700 bg-zinc-950 px-2.5 py-1 text-xs"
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
                      className="w-full rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                    />
                  )}
                  {(auth.type === "basic" || auth.type === "digest") && (
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        aria-label="Auth username"
                        value={auth.username ?? ""}
                        onChange={(e) => setAuth({ username: e.target.value })}
                        placeholder="Username"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5"
                      />
                      <input
                        type="password"
                        aria-label="Auth password"
                        value={auth.password ?? ""}
                        onChange={(e) => setAuth({ password: e.target.value })}
                        placeholder="{{ secret.PASSWORD }}"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5"
                      />
                    </div>
                  )}
                  {auth.type === "api_key" && (
                    <div className="grid grid-cols-3 gap-2">
                      <input
                        type="text"
                        aria-label="API Key Name"
                        value={auth.apiKeyName ?? "X-Api-Key"}
                        onChange={(e) => setAuth({ apiKeyName: e.target.value })}
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="API Key Value"
                        value={auth.apiKeyValue ?? ""}
                        onChange={(e) => setAuth({ apiKeyValue: e.target.value })}
                        placeholder="{{ secret.API_KEY }}"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                      <select
                        aria-label="API Key Location"
                        value={auth.apiKeyIn ?? "header"}
                        onChange={(e) =>
                          setAuth({ apiKeyIn: e.target.value as "header" | "query" })
                        }
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5"
                      >
                        <option value="header">Header</option>
                        <option value="query">Query</option>
                      </select>
                    </div>
                  )}
                  {auth.type === "oauth2_pkce" && (
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        aria-label="OAuth Authorize URL"
                        value={auth.oauthAuthUrl ?? ""}
                        onChange={(e) => setAuth({ oauthAuthUrl: e.target.value })}
                        placeholder="Authorize URL"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5"
                      />
                      <input
                        type="text"
                        aria-label="OAuth Token URL"
                        value={auth.oauthTokenUrl ?? ""}
                        onChange={(e) => setAuth({ oauthTokenUrl: e.target.value })}
                        placeholder="Token URL"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5"
                      />
                      <input
                        type="text"
                        aria-label="OAuth Client ID"
                        value={auth.oauthClientId ?? ""}
                        onChange={(e) => setAuth({ oauthClientId: e.target.value })}
                        placeholder="Client ID"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5"
                      />
                      <input
                        type="text"
                        aria-label="OAuth Scope"
                        value={auth.oauthScope ?? ""}
                        onChange={(e) => setAuth({ oauthScope: e.target.value })}
                        placeholder="openid profile"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5"
                      />
                    </div>
                  )}
                  {auth.type === "aws_sigv4" && (
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        aria-label="AWS Access Key ID"
                        value={auth.awsAccessKeyId ?? ""}
                        onChange={(e) => setAuth({ awsAccessKeyId: e.target.value })}
                        placeholder="Access Key ID"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Secret Key Vault Ref"
                        value={auth.awsSecretKeyRef ?? ""}
                        onChange={(e) => setAuth({ awsSecretKeyRef: e.target.value })}
                        placeholder="{{ secret.AWS_SECRET }}"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Region"
                        value={auth.awsRegion ?? "us-east-1"}
                        onChange={(e) => setAuth({ awsRegion: e.target.value })}
                        placeholder="us-east-1"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Service"
                        value={auth.awsService ?? "execute-api"}
                        onChange={(e) => setAuth({ awsService: e.target.value })}
                        placeholder="execute-api"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                    </div>
                  )}
                  {auth.type === "gcp_jwt" && (
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        aria-label="GCP Service Account Email"
                        value={auth.gcpServiceAccountEmail ?? ""}
                        onChange={(e) => setAuth({ gcpServiceAccountEmail: e.target.value })}
                        placeholder="svc@project.iam.gserviceaccount.com"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="GCP Audience"
                        value={auth.gcpAudience ?? ""}
                        onChange={(e) => setAuth({ gcpAudience: e.target.value })}
                        placeholder="https://service.run.app"
                        className="rounded border border-zinc-800 bg-zinc-950 px-2 py-1.5 font-mono"
                      />
                    </div>
                  )}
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
              <div className="mb-2 flex items-center gap-2 text-xs">
                <span className="text-zinc-400">Mode:</span>
                {(["json", "xml", "raw", "form", "multipart", "binary"] as BodyMode[]).map(
                  (mode) => (
                    <button
                      key={mode}
                      type="button"
                      aria-pressed={bodyMode === mode}
                      onClick={() => setBodyMode(mode)}
                      className={`rounded px-2 py-0.5 uppercase ${
                        bodyMode === mode
                          ? "bg-indigo-600/30 text-indigo-200"
                          : "bg-zinc-900 text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {mode}
                    </button>
                  ),
                )}
              </div>
            )}

            {reqTab === "body" && (bodyMode === "form" || bodyMode === "multipart") && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs">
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
                      placeholder="Field"
                      className="w-1/3 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Form field value"
                      value={row.value}
                      onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                      placeholder={bodyMode === "multipart" ? "Value or @/path/to/file" : "Value"}
                      className="flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => removeFormRow(row.id)}
                      className="rounded px-2 py-1 text-zinc-400 hover:bg-zinc-800"
                    >
                      Remove
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={addFormRow}
                    className="rounded border border-zinc-700 px-2.5 py-1 text-zinc-300 hover:bg-zinc-800"
                  >
                    + Add Field
                  </button>
                </div>
              </div>
            )}

            {reqTab === "body" && bodyMode === "binary" && (
              <div className="flex min-h-0 flex-1 flex-col justify-center gap-2 rounded border border-dashed border-zinc-800 p-4 text-center text-xs">
                <div className="text-zinc-300">Binary Streaming Upload (Rust Core)</div>
                <input
                  type="text"
                  aria-label="Binary upload file path"
                  value={binaryFileName}
                  onChange={(e) => setBinaryFileName(e.target.value)}
                  placeholder="/path/to/artifact.bin"
                  className="mx-auto w-full max-w-md rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 font-mono text-xs"
                />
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
            <div className={showPooledCodeMirror ? "min-h-0 flex-1" : "hidden"}>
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
