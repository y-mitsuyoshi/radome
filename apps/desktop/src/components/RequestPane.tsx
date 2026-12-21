import { useEffect, useMemo, useState } from "react";
import { CodeMirrorPool } from "./CodeMirrorPool";
import {
  GraphQlConsole,
  GrpcConsole,
  McpConsole,
  SseConsole,
  WebSocketConsole,
} from "./ProtocolConsoles";
import {
  NATIVE_APP_HEADER_PRESETS,
  buildQuickJsScriptContextJson,
  detectMimeFromFileName,
  extractHostFromUrl,
  extractPathParams,
  isTlsBypassActiveForUrl,
  previewResolvedUrlLocally,
  tryPrettyJson,
  tryPrettyXml,
} from "../lib/responseUtils";
import { oauth2FetchToken, resolveRequestPreview, runQuickJsScript } from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type {
  AssertionOperator,
  AssertionTarget,
  AuthType,
  BodyMode,
  OAuth2GrantType,
  ProtocolKind,
  ResolvedPreviewDto,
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

function readFileAsBase64(
  file: File,
  onDone: (result: { base64: string; dataUrl: string; mime: string }) => void,
): void {
  const reader = new FileReader();
  reader.onload = () => {
    const dataUrl = typeof reader.result === "string" ? reader.result : "";
    const commaIdx = dataUrl.indexOf(",");
    const base64 = commaIdx >= 0 ? dataUrl.slice(commaIdx + 1) : dataUrl;
    const mime = file.type || detectMimeFromFileName(file.name);
    onDone({ base64, dataUrl, mime });
  };
  reader.readAsDataURL(file);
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
    binaryDataBase64,
    binaryContentType,
    binaryPreviewDataUrl,
    auth,
    tls,
    proxy,
    cookies,
    useCookieJar,
    assertions,
    chainRules,
    preScript,
    postScript,
    response,
    isSending,
    toastMessage,
    setProtocol,
    setMethod,
    setUrl,
    setBody,
    setBodyMode,
    setBinaryFileName,
    setBinaryUpload,
    clearBinaryUpload,
    setBinaryContentType,
    setAuth,
    setTls,
    setProxy,
    setUseCookieJar,
    setToastMessage,
    applyHeaderPreset,
    importFromCurlPaste,
    addQueryParam,
    updateQueryParam,
    removeQueryParam,
    addHeader,
    updateHeader,
    removeHeader,
    addFormRow,
    updateFormRow,
    removeFormRow,
    refreshCookies,
    addCookie,
    updateCookie,
    persistCookie,
    removeCookie,
    clearAllCookies,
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

  const {
    activeEnv,
    envVariables,
    runtimeEnvOverrides,
    vaultSecrets,
    isActiveEnvProduction,
    getEffectiveEnvVars,
  } = useWorkspaceStore();

  const [reqTab, setReqTab] = useState<HttpTab>("headers");
  const [scriptPhase, setScriptPhase] = useState<"pre" | "post">("pre");
  const [scriptBusy, setScriptBusy] = useState(false);
  const [oauthBusy, setOauthBusy] = useState(false);
  const [oauthStatus, setOauthStatus] = useState<string | null>(null);
  const [binaryDragActive, setBinaryDragActive] = useState(false);
  const [backendPreview, setBackendPreview] = useState<ResolvedPreviewDto | null>(null);

  const pathParams = useMemo(() => extractPathParams(url), [url]);
  const activeHost = useMemo(() => extractHostFromUrl(url), [url]);
  const tlsBypassActive = isTlsBypassActiveForUrl(url, tls.dangerSkipVerifyForHost);
  const isProdEnv = isActiveEnvProduction();

  const effectiveEnvMap = useMemo(
    () => getEffectiveEnvVars(activeEnv),
    [activeEnv, envVariables, runtimeEnvOverrides, getEffectiveEnvVars],
  );

  const secretNameSet = useMemo(
    () => new Set(vaultSecrets.map((s) => s.name)),
    [vaultSecrets],
  );

  const localUrlPreview = useMemo(
    () => previewResolvedUrlLocally(url, effectiveEnvMap, secretNameSet),
    [url, effectiveEnvMap, secretNameSet],
  );

  useEffect(() => {
    if (!url.includes("{{")) {
      setBackendPreview(null);
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      if (typeof resolveRequestPreview !== "function") return;
      void resolveRequestPreview({
        url,
        headers: headers
          .filter((h) => h.enabled && h.name.trim())
          .map((h) => [h.name.trim(), h.value]),
        envName: activeEnv,
        envOverrides: effectiveEnvMap,
      })
        .then((res) => {
          if (!cancelled) setBackendPreview(res);
        })
        .catch(() => {
          if (!cancelled) setBackendPreview(null);
        });
    }, 180);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [url, headers, activeEnv, effectiveEnvMap]);

  useEffect(() => {
    if (!toastMessage) return;
    const timer = setTimeout(() => setToastMessage(null), 3200);
    return () => clearTimeout(timer);
  }, [toastMessage, setToastMessage]);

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

  const handleOAuthFetchToken = async () => {
    setOauthBusy(true);
    setOauthStatus(null);
    try {
      const grantType: OAuth2GrantType =
        auth.oauthGrantType ?? (auth.type === "oauth2_pkce" ? "authorization_code" : "client_credentials");
      const tokenDto = await oauth2FetchToken({
        grantType,
        tokenUrl: auth.oauthTokenUrl ?? "",
        authUrl: auth.oauthAuthUrl ?? undefined,
        clientId: auth.oauthClientId ?? "",
        clientSecret: auth.oauthClientSecret ?? undefined,
        scope: auth.oauthScope ?? undefined,
        refreshToken: auth.oauthRefreshToken ?? undefined,
        redirectUri: auth.oauthRedirectUri ?? undefined,
      });
      setAuth({
        oauthAccessToken: tokenDto.accessToken,
        token: tokenDto.accessToken,
        oauthRefreshToken: tokenDto.refreshToken ?? auth.oauthRefreshToken,
      });
      setOauthStatus(
        tokenDto.authorizeUrl
          ? `PKCE Authorize URL ready (${tokenDto.authorizeUrl.slice(0, 60)}...)`
          : `Fetched ${tokenDto.tokenType} token (expires in ${tokenDto.expiresIn ?? 3600}s)`,
      );
    } catch (err) {
      setOauthStatus(err instanceof Error ? err.message : String(err));
    } finally {
      setOauthBusy(false);
    }
  };

  const handleSetXmlContentType = (ct: string) => {
    applyHeaderPreset([["Content-Type", ct]]);
    setToastMessage(`Set Content-Type: ${ct}`);
  };

  const handleFormatBody = () => {
    if (bodyMode === "json") {
      setBody(tryPrettyJson(body));
    } else if (bodyMode === "xml") {
      setBody(tryPrettyXml(body));
    }
  };

  const resolvedPreviewUrl = backendPreview?.maskedUrl ?? localUrlPreview.maskedUrl;
  const unresolvedPreviewVars = backendPreview?.unresolvedVars ?? localUrlPreview.unresolvedVars;

  return (
    <section className="radome-surface-canvas flex min-h-0 flex-col bg-[#0B1120] p-3">
      <div
        role="tablist"
        aria-label="Protocol Switcher"
        className="mb-2 flex flex-wrap items-center gap-1 border-b border-[#24324E] pb-2 text-xs"
      >
        {PROTOCOLS.map((p) => (
          <button
            key={p.id}
            type="button"
            role="tab"
            aria-selected={protocol === p.id}
            onClick={() => setProtocol(p.id)}
            className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
              protocol === p.id
                ? "bg-[#6366F1]/25 text-indigo-200 ring-1 ring-[#6366F1]/60"
                : "text-slate-400 hover:bg-[#131D33] hover:text-slate-200"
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
          {/* Method + URL + Send Bar */}
          <div className="mb-1.5 flex items-center gap-2">
            <select
              aria-label="HTTP Method"
              value={method}
              onChange={(e) => setMethod(e.target.value)}
              className="radome-input shrink-0 rounded-md border border-[#24324E] bg-[#131D33] px-2.5 py-1.5 font-mono text-xs font-bold text-[#22D3EE] focus:border-[#22D3EE] focus:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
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
              onPaste={(e) => {
                const pasted = e.clipboardData?.getData("text") ?? "";
                if (/^\s*curl\s+/i.test(pasted)) {
                  const ok = importFromCurlPaste(pasted);
                  if (ok) {
                    e.preventDefault();
                  }
                }
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  void sendRequest();
                }
              }}
              placeholder="Enter URL or paste cURL (e.g. {{ env.BASE_URL }}/v1/users)"
              className="radome-input min-w-0 flex-1 rounded-md border border-[#24324E] bg-[#0F172A] px-3 py-1.5 font-mono text-xs text-slate-100 placeholder:text-slate-500 focus:border-[#22D3EE] focus:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
            />
            <button
              type="button"
              disabled={isSending}
              onClick={() => void sendRequest()}
              title="Send Request (Ctrl/Cmd+Enter)"
              className={`shrink-0 rounded-md px-4 py-1.5 text-xs font-semibold transition-colors disabled:opacity-50 ${
                isProdEnv
                  ? "bg-rose-600 text-white hover:bg-rose-500"
                  : "bg-[#22D3EE] text-[#0B1120] hover:bg-cyan-300"
              }`}
            >
              {isSending ? "Sending..." : "Send"}
            </button>
          </div>

          {/* Live Resolved URL Preview & Toast */}
          {localUrlPreview.hasTemplates && (
            <div
              data-testid="resolved-url-preview"
              className="mb-2 flex flex-wrap items-center gap-2 rounded border border-[#24324E] bg-[#0F172A] px-2.5 py-1 font-mono text-[11px]"
            >
              <span className="shrink-0 text-[10px] uppercase tracking-wide text-slate-400">
                Resolved ({activeEnv}):
              </span>
              <span className="min-w-0 flex-1 truncate text-[#22D3EE]" title={resolvedPreviewUrl}>
                {resolvedPreviewUrl}
              </span>
              {unresolvedPreviewVars.length > 0 && (
                <span
                  data-testid="unresolved-vars-badge"
                  className="shrink-0 rounded bg-amber-950/70 px-1.5 py-0.5 text-[10px] text-amber-300 ring-1 ring-amber-700/60"
                >
                  Unresolved: {unresolvedPreviewVars.join(", ")}
                </span>
              )}
            </div>
          )}

          {toastMessage && (
            <div
              role="status"
              data-testid="request-toast"
              className="mb-2 rounded border border-cyan-800/70 bg-cyan-950/40 px-2.5 py-1 text-[11px] text-cyan-200"
            >
              {toastMessage}
            </div>
          )}

          {/* Request Sub-Tabs */}
          <div className="mb-2 flex flex-wrap items-center gap-1 border-b border-[#24324E] pb-2 text-xs">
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
                onClick={() => {
                  setReqTab(id);
                  if (id === "cookies") {
                    void refreshCookies();
                  }
                }}
                className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                  reqTab === id
                    ? "border-b-2 border-[#22D3EE] bg-[#131D33] text-white"
                    : "text-slate-400 hover:bg-[#0F172A] hover:text-slate-200"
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
                    <span className="font-medium text-slate-300">Query Parameters (URL Synced)</span>
                    <button
                      type="button"
                      onClick={addQueryParam}
                      className="rounded border border-[#24324E] px-2 py-0.5 text-[11px] text-slate-300 hover:bg-[#131D33]"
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
                          className="accent-[#22D3EE]"
                        />
                        <input
                          type="text"
                          aria-label="Query param name"
                          value={p.name}
                          onChange={(e) => updateQueryParam(p.id, { name: e.target.value })}
                          placeholder="key"
                          className="radome-input w-1/3 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                        />
                        <input
                          type="text"
                          aria-label="Query param value"
                          value={p.value}
                          onChange={(e) => updateQueryParam(p.id, { value: e.target.value })}
                          placeholder="value"
                          className="radome-input flex-1 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                        />
                        <button
                          type="button"
                          onClick={() => removeQueryParam(p.id)}
                          className="rounded px-2 py-1 text-slate-400 hover:bg-[#131D33] hover:text-slate-200"
                        >
                          Remove
                        </button>
                      </div>
                    ))}
                  </div>
                </div>

                {pathParams.length > 0 && (
                  <div className="rounded border border-[#24324E] bg-[#0F172A] p-2">
                    <div className="mb-1 text-[11px] font-medium text-slate-400">
                      Detected Path Parameters (:segment)
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {pathParams.map((pp) => (
                        <span
                          key={pp}
                          className="rounded bg-[#6366F1]/20 px-2 py-0.5 font-mono text-[11px] text-indigo-300"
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
                <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-[#24324E] bg-[#0F172A] px-2.5 py-1.5 text-xs">
                  <span className="text-[11px] text-slate-400">Native App Header Presets:</span>
                  <select
                    aria-label="Native App Header Preset"
                    defaultValue=""
                    onChange={(e) => {
                      const preset = NATIVE_APP_HEADER_PRESETS.find((p) => p.id === e.target.value);
                      if (preset) {
                        applyHeaderPreset(preset.headers);
                      }
                      e.target.value = "";
                    }}
                    className="radome-input rounded border border-[#24324E] bg-[#131D33] px-2 py-1 text-xs text-slate-100"
                  >
                    <option value="" disabled>
                      Apply Preset (iOS / Android / Desktop / Web)...
                    </option>
                    {NATIVE_APP_HEADER_PRESETS.map((preset) => (
                      <option key={preset.id} value={preset.id}>
                        {preset.label}
                      </option>
                    ))}
                  </select>
                </div>

                {headers.map((h, index) => (
                  <div key={h.id} className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      aria-label={`Enable header ${index + 1}${h.name.trim() ? `: ${h.name.trim()}` : ""}`}
                      checked={h.enabled}
                      onChange={(e) => updateHeader(h.id, { enabled: e.target.checked })}
                      className="accent-[#22D3EE]"
                    />
                    <input
                      type="text"
                      aria-label="Header name"
                      value={h.name}
                      placeholder="Header name"
                      onChange={(e) => updateHeader(h.id, { name: e.target.value })}
                      className="radome-input w-1/3 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono text-xs"
                    />
                    <input
                      type="text"
                      aria-label="Header value"
                      value={h.value}
                      placeholder="Value (supports {{ env.* }} / {{ secret.* }})"
                      onChange={(e) => updateHeader(h.id, { value: e.target.value })}
                      className="radome-input flex-1 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono text-xs"
                    />
                    <button
                      type="button"
                      onClick={() => removeHeader(h.id)}
                      className="rounded px-2 py-1 text-xs text-slate-400 hover:bg-[#131D33] hover:text-slate-200"
                    >
                      Remove
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={addHeader}
                    className="rounded border border-[#24324E] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#131D33]"
                  >
                    + Add Header
                  </button>
                </div>
              </div>
            )}

            {reqTab === "auth" && (
              <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs">
                <div className="rounded-lg border border-[#24324E] bg-[#0F172A] p-3">
                  <div className="mb-2 flex items-center justify-between gap-2">
                    <label htmlFor="auth-type-select" className="font-semibold text-slate-200">
                      Authentication Scheme
                    </label>
                    <select
                      id="auth-type-select"
                      aria-label="Authentication Type"
                      value={auth.type}
                      onChange={(e) => setAuth({ type: e.target.value as AuthType })}
                      className="radome-input rounded border border-[#24324E] bg-[#131D33] px-2.5 py-1 text-xs"
                    >
                      <option value="none">None</option>
                      <option value="bearer">Bearer Token</option>
                      <option value="basic">Basic Auth</option>
                      <option value="api_key">API Key (Header / Query / Cookie)</option>
                      <option value="digest">HTTP Digest (RFC 7616)</option>
                      <option value="hawk">Hawk (HMAC-SHA256)</option>
                      <option value="oauth2">OAuth 2.0 (Client Creds / Refresh / PKCE)</option>
                      <option value="oauth2_pkce">OAuth 2.0 (PKCE Legacy)</option>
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
                      className="radome-input w-full rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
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
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5"
                      />
                      <input
                        type="password"
                        aria-label="Auth password"
                        value={auth.password ?? ""}
                        onChange={(e) => setAuth({ password: e.target.value })}
                        placeholder="{{ secret.PASSWORD }}"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5"
                      />
                      {auth.type === "digest" && (
                        <input
                          type="text"
                          aria-label="Digest realm"
                          value={auth.realm ?? ""}
                          onChange={(e) => setAuth({ realm: e.target.value })}
                          placeholder="Optional realm (auto-negotiated via 401 challenge)"
                          className="radome-input col-span-2 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                        />
                      )}
                    </div>
                  )}
                  {auth.type === "hawk" && (
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        aria-label="Hawk ID"
                        value={auth.hawkId ?? ""}
                        onChange={(e) => setAuth({ hawkId: e.target.value })}
                        placeholder="Hawk ID"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="password"
                        aria-label="Hawk Key"
                        value={auth.hawkKey ?? ""}
                        onChange={(e) => setAuth({ hawkKey: e.target.value })}
                        placeholder="{{ secret.HAWK_KEY }}"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <select
                        aria-label="Hawk Algorithm"
                        value={auth.hawkAlgorithm ?? "sha256"}
                        onChange={(e) =>
                          setAuth({ hawkAlgorithm: e.target.value as "sha256" | "sha1" })
                        }
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      >
                        <option value="sha256">SHA-256</option>
                        <option value="sha1">SHA-1</option>
                      </select>
                      <input
                        type="text"
                        aria-label="Hawk Ext"
                        value={auth.hawkExt ?? ""}
                        onChange={(e) => setAuth({ hawkExt: e.target.value })}
                        placeholder="Optional ext data"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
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
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="API Key Value"
                        value={auth.apiKeyValue ?? ""}
                        onChange={(e) => setAuth({ apiKeyValue: e.target.value })}
                        placeholder="{{ secret.API_KEY }}"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <select
                        aria-label="API Key Location"
                        value={auth.apiKeyIn ?? "header"}
                        onChange={(e) =>
                          setAuth({ apiKeyIn: e.target.value as "header" | "query" | "cookie" })
                        }
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5"
                      >
                        <option value="header">Header</option>
                        <option value="query">Query</option>
                        <option value="cookie">Cookie</option>
                      </select>
                    </div>
                  )}
                  {(auth.type === "oauth2" || auth.type === "oauth2_pkce") && (
                    <div className="space-y-2">
                      <div className="grid grid-cols-2 gap-2">
                        <select
                          aria-label="OAuth2 Grant Type"
                          value={
                            auth.oauthGrantType ??
                            (auth.type === "oauth2_pkce" ? "authorization_code" : "client_credentials")
                          }
                          onChange={(e) =>
                            setAuth({ oauthGrantType: e.target.value as OAuth2GrantType })
                          }
                          className="radome-input col-span-2 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                        >
                          <option value="client_credentials">Client Credentials</option>
                          <option value="authorization_code">Authorization Code (PKCE S256)</option>
                          <option value="refresh_token">Refresh Token</option>
                        </select>
                        <input
                          type="text"
                          aria-label="OAuth Authorize URL"
                          value={auth.oauthAuthUrl ?? ""}
                          onChange={(e) => setAuth({ oauthAuthUrl: e.target.value })}
                          placeholder="Authorize URL"
                          className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Token URL"
                          value={auth.oauthTokenUrl ?? ""}
                          onChange={(e) => setAuth({ oauthTokenUrl: e.target.value })}
                          placeholder="Token URL"
                          className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Client ID"
                          value={auth.oauthClientId ?? ""}
                          onChange={(e) => setAuth({ oauthClientId: e.target.value })}
                          placeholder="Client ID"
                          className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                        />
                        <input
                          type="password"
                          aria-label="OAuth Client Secret"
                          value={auth.oauthClientSecret ?? ""}
                          onChange={(e) => setAuth({ oauthClientSecret: e.target.value })}
                          placeholder="{{ secret.OAUTH_CLIENT_SECRET }}"
                          className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Scope"
                          value={auth.oauthScope ?? ""}
                          onChange={(e) => setAuth({ oauthScope: e.target.value })}
                          placeholder="openid profile"
                          className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Access Token"
                          value={auth.oauthAccessToken ?? auth.token ?? ""}
                          onChange={(e) =>
                            setAuth({ oauthAccessToken: e.target.value, token: e.target.value })
                          }
                          placeholder="Active Access Token"
                          className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                        />
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <button
                          type="button"
                          disabled={oauthBusy}
                          onClick={() => void handleOAuthFetchToken()}
                          className="rounded bg-[#22D3EE] px-3 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
                        >
                          {oauthBusy ? "Fetching..." : "Fetch Token"}
                        </button>
                        {oauthStatus && (
                          <span className="truncate font-mono text-[11px] text-cyan-300">
                            {oauthStatus}
                          </span>
                        )}
                      </div>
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
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Secret Key Vault Ref"
                        value={auth.awsSecretKeyRef ?? ""}
                        onChange={(e) => setAuth({ awsSecretKeyRef: e.target.value })}
                        placeholder="{{ secret.AWS_SECRET }}"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Region"
                        value={auth.awsRegion ?? "us-east-1"}
                        onChange={(e) => setAuth({ awsRegion: e.target.value })}
                        placeholder="us-east-1"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Service"
                        value={auth.awsService ?? "execute-api"}
                        onChange={(e) => setAuth({ awsService: e.target.value })}
                        placeholder="execute-api"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Session Token"
                        value={auth.awsSessionToken ?? ""}
                        onChange={(e) => setAuth({ awsSessionToken: e.target.value })}
                        placeholder="Optional Session Token ({{ secret.AWS_SESSION_TOKEN }})"
                        className="radome-input col-span-2 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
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
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="GCP Audience"
                        value={auth.gcpAudience ?? ""}
                        onChange={(e) => setAuth({ gcpAudience: e.target.value })}
                        placeholder="https://service.run.app"
                        className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="GCP Signing Key Ref"
                        value={auth.gcpSigningSecret ?? auth.gcpPrivateKeyRef ?? ""}
                        onChange={(e) =>
                          setAuth({
                            gcpSigningSecret: e.target.value,
                            gcpPrivateKeyRef: e.target.value,
                          })
                        }
                        placeholder="{{ secret.GCP_PRIVATE_KEY }}"
                        className="radome-input col-span-2 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                    </div>
                  )}
                </div>

                <div className="space-y-2 rounded-lg border border-[#24324E] bg-[#0F172A] p-3">
                  <div className="font-semibold text-slate-200">Per-Host TLS / mTLS &amp; Proxy</div>
                  <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                    <input
                      type="text"
                      aria-label="Custom CA Certificate Path"
                      value={tls.caCertPath}
                      onChange={(e) => setTls({ caCertPath: e.target.value })}
                      placeholder="Custom CA (.pem)"
                      className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Client mTLS Cert Path"
                      value={tls.clientCertPath}
                      onChange={(e) => setTls({ clientCertPath: e.target.value })}
                      placeholder="Client Cert (.pem)"
                      className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Client mTLS Key Path"
                      value={tls.clientKeyPath}
                      onChange={(e) => setTls({ clientKeyPath: e.target.value })}
                      placeholder="Client Key (.pem)"
                      className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono"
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
                        className="mt-1.5 w-full rounded border border-rose-800 bg-[#0B1120] px-2 py-1 font-mono text-rose-200"
                      />
                    )}
                  </div>

                  <div className="flex items-center gap-2 pt-1">
                    <label className="flex shrink-0 items-center gap-1.5 text-slate-300">
                      <input
                        type="checkbox"
                        checked={proxy.enabled}
                        onChange={(e) => setProxy({ enabled: e.target.checked })}
                        className="accent-[#22D3EE]"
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
                      className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono disabled:opacity-40"
                    />
                  </div>
                </div>
              </div>
            )}

            {reqTab === "body" && (
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-slate-400">Mode:</span>
                  {(["json", "xml", "raw", "form", "multipart", "binary"] as BodyMode[]).map(
                    (mode) => (
                      <button
                        key={mode}
                        type="button"
                        aria-pressed={bodyMode === mode}
                        onClick={() => setBodyMode(mode)}
                        className={`rounded px-2 py-0.5 uppercase ${
                          bodyMode === mode
                            ? "bg-[#22D3EE]/20 text-[#22D3EE] ring-1 ring-[#22D3EE]/50"
                            : "bg-[#131D33] text-slate-400 hover:text-slate-200"
                        }`}
                      >
                        {mode}
                      </button>
                    ),
                  )}
                </div>
                <div className="flex items-center gap-1.5">
                  {(bodyMode === "json" || bodyMode === "xml") && (
                    <button
                      type="button"
                      onClick={handleFormatBody}
                      className="rounded border border-[#24324E] bg-[#131D33] px-2 py-0.5 text-[11px] text-slate-200 hover:bg-[#1E293B]"
                    >
                      Format {bodyMode.toUpperCase()}
                    </button>
                  )}
                  {bodyMode === "xml" && (
                    <>
                      <button
                        type="button"
                        onClick={() => handleSetXmlContentType("application/xml")}
                        className="rounded border border-[#24324E] px-1.5 py-0.5 font-mono text-[10px] text-cyan-300 hover:bg-[#131D33]"
                      >
                        application/xml
                      </button>
                      <button
                        type="button"
                        onClick={() => handleSetXmlContentType("application/soap+xml")}
                        className="rounded border border-[#24324E] px-1.5 py-0.5 font-mono text-[10px] text-indigo-300 hover:bg-[#131D33]"
                      >
                        soap+xml
                      </button>
                    </>
                  )}
                  {bodyMode === "form" && (
                    <span className="rounded bg-[#131D33] px-2 py-0.5 font-mono text-[10px] text-cyan-300">
                      auto: application/x-www-form-urlencoded
                    </span>
                  )}
                </div>
              </div>
            )}

            {reqTab === "body" && bodyMode === "form" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs">
                {formRows.map((row, idx) => (
                  <div key={row.id} className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      aria-label={`Enable form field ${idx + 1}`}
                      checked={row.enabled}
                      onChange={(e) => updateFormRow(row.id, { enabled: e.target.checked })}
                      className="accent-[#22D3EE]"
                    />
                    <input
                      type="text"
                      aria-label="Form field name"
                      value={row.name}
                      onChange={(e) => updateFormRow(row.id, { name: e.target.value })}
                      placeholder="Field"
                      className="radome-input w-1/3 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Form field value"
                      value={row.value}
                      onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                      placeholder="Value"
                      className="radome-input flex-1 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => removeFormRow(row.id)}
                      className="rounded px-2 py-1 text-slate-400 hover:bg-[#131D33]"
                    >
                      Remove
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={() => addFormRow("text")}
                    className="rounded border border-[#24324E] px-2.5 py-1 text-slate-300 hover:bg-[#131D33]"
                  >
                    + Add Field
                  </button>
                </div>
              </div>
            )}

            {reqTab === "body" && bodyMode === "multipart" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs">
                {formRows.map((row, idx) => {
                  const isFile = row.kind === "file";
                  return (
                    <div
                      key={row.id}
                      onDragOver={(e) => {
                        if (isFile) e.preventDefault();
                      }}
                      onDrop={(e) => {
                        if (!isFile) return;
                        e.preventDefault();
                        const file = e.dataTransfer.files?.[0];
                        if (!file) return;
                        readFileAsBase64(file, ({ base64, dataUrl, mime }) => {
                          updateFormRow(row.id, {
                            kind: "file",
                            fileName: file.name,
                            dataBase64: base64,
                            contentType: mime,
                            previewDataUrl: mime.startsWith("image/") ? dataUrl : undefined,
                          });
                        });
                      }}
                      className="space-y-1.5 rounded-lg border border-[#24324E] bg-[#0F172A] p-2"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <input
                          type="checkbox"
                          aria-label={`Enable form field ${idx + 1}`}
                          checked={row.enabled}
                          onChange={(e) => updateFormRow(row.id, { enabled: e.target.checked })}
                          className="accent-[#22D3EE]"
                        />
                        <select
                          aria-label={`Multipart part type ${idx + 1}`}
                          value={row.kind ?? "text"}
                          onChange={(e) =>
                            updateFormRow(row.id, {
                              kind: e.target.value as "text" | "file",
                            })
                          }
                          className="radome-input rounded border border-[#24324E] bg-[#131D33] px-1.5 py-1 font-mono text-[11px]"
                        >
                          <option value="text">Text</option>
                          <option value="file">File</option>
                        </select>
                        <input
                          type="text"
                          aria-label="Form field name"
                          value={row.name}
                          onChange={(e) => updateFormRow(row.id, { name: e.target.value })}
                          placeholder="Field name"
                          className="radome-input w-28 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono"
                        />
                        {!isFile ? (
                          <input
                            type="text"
                            aria-label="Form field value"
                            value={row.value}
                            onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                            placeholder="Text value or @/path/to/file"
                            className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono"
                          />
                        ) : (
                          <>
                            <label className="cursor-pointer rounded bg-[#22D3EE]/15 px-2.5 py-1 font-medium text-[#22D3EE] ring-1 ring-[#22D3EE]/40 hover:bg-[#22D3EE]/25">
                              {row.fileName ? `File: ${row.fileName}` : "Pick File"}
                              <input
                                type="file"
                                aria-label={`Multipart file input ${idx + 1}`}
                                className="hidden"
                                onChange={(e) => {
                                  const file = e.target.files?.[0];
                                  if (!file) return;
                                  readFileAsBase64(file, ({ base64, dataUrl, mime }) => {
                                    updateFormRow(row.id, {
                                      kind: "file",
                                      fileName: file.name,
                                      dataBase64: base64,
                                      contentType: mime,
                                      previewDataUrl: mime.startsWith("image/") ? dataUrl : undefined,
                                    });
                                  });
                                }}
                              />
                            </label>
                            <input
                              type="text"
                              aria-label="Multipart file MIME"
                              value={row.contentType ?? ""}
                              onChange={(e) => updateFormRow(row.id, { contentType: e.target.value })}
                              placeholder="image/png"
                              className="radome-input w-32 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-[11px]"
                            />
                          </>
                        )}
                        <button
                          type="button"
                          onClick={() => removeFormRow(row.id)}
                          className="ml-auto rounded px-2 py-1 text-slate-400 hover:bg-[#131D33]"
                        >
                          Remove
                        </button>
                      </div>
                      {isFile && (
                        <div className="flex items-center gap-2 pl-6">
                          <input
                            type="text"
                            aria-label="Multipart optional file path"
                            value={row.filePath ?? ""}
                            onChange={(e) => {
                              const fp = e.target.value;
                              updateFormRow(row.id, {
                                filePath: fp,
                                fileName: row.fileName || fp.split(/[\\/]/).pop(),
                                contentType: row.contentType || detectMimeFromFileName(fp),
                              });
                            }}
                            placeholder="Optional local file path (/path/to/photo.webp) or drop file here"
                            className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono text-[11px]"
                          />
                          {row.previewDataUrl && (
                            <img
                              src={row.previewDataUrl}
                              alt={row.fileName ?? "Multipart preview"}
                              data-testid="multipart-image-thumbnail"
                              className="h-9 w-9 shrink-0 rounded border border-[#24324E] object-cover"
                            />
                          )}
                        </div>
                      )}
                    </div>
                  );
                })}
                <div className="flex gap-2">
                  <button
                    type="button"
                    onClick={() => addFormRow("text")}
                    className="rounded border border-[#24324E] px-2.5 py-1 text-slate-300 hover:bg-[#131D33]"
                  >
                    + Add Text Field
                  </button>
                  <button
                    type="button"
                    onClick={() => addFormRow("file")}
                    className="rounded border border-[#22D3EE]/50 bg-[#22D3EE]/10 px-2.5 py-1 text-[#22D3EE] hover:bg-[#22D3EE]/20"
                  >
                    + Add File Part
                  </button>
                </div>
              </div>
            )}

            {reqTab === "body" && bodyMode === "binary" && (
              <div
                onDragOver={(e) => {
                  e.preventDefault();
                  setBinaryDragActive(true);
                }}
                onDragLeave={() => setBinaryDragActive(false)}
                onDrop={(e) => {
                  e.preventDefault();
                  setBinaryDragActive(false);
                  const file = e.dataTransfer.files?.[0];
                  if (!file) return;
                  readFileAsBase64(file, ({ base64, dataUrl, mime }) => {
                    setBinaryUpload({
                      fileName: file.name,
                      dataBase64: base64,
                      contentType: mime,
                      previewDataUrl: mime.startsWith("image/") ? dataUrl : null,
                    });
                  });
                }}
                className={`flex min-h-0 flex-1 flex-col items-center justify-center gap-3 rounded-lg border-2 border-dashed p-4 text-center text-xs transition-colors ${
                  binaryDragActive
                    ? "border-[#22D3EE] bg-cyan-950/30"
                    : "border-[#24324E] bg-[#0F172A]/60"
                }`}
              >
                <div className="font-medium text-slate-200">
                  Binary File Upload (Rust Core Streaming &amp; Browser Base64)
                </div>
                <div className="flex flex-wrap items-center justify-center gap-2">
                  <label className="cursor-pointer rounded bg-[#22D3EE]/15 px-3 py-1.5 font-medium text-[#22D3EE] ring-1 ring-[#22D3EE]/40 hover:bg-[#22D3EE]/25">
                    Choose Binary / Image File
                    <input
                      type="file"
                      aria-label="Binary upload file picker"
                      className="hidden"
                      onChange={(e) => {
                        const file = e.target.files?.[0];
                        if (!file) return;
                        readFileAsBase64(file, ({ base64, dataUrl, mime }) => {
                          setBinaryUpload({
                            fileName: file.name,
                            dataBase64: base64,
                            contentType: mime,
                            previewDataUrl: mime.startsWith("image/") ? dataUrl : null,
                          });
                        });
                      }}
                    />
                  </label>
                  {binaryDataBase64 && (
                    <button
                      type="button"
                      onClick={clearBinaryUpload}
                      className="rounded border border-rose-800 px-2.5 py-1.5 text-rose-300 hover:bg-rose-950/50"
                    >
                      Clear File
                    </button>
                  )}
                </div>

                {binaryPreviewDataUrl && (
                  <img
                    src={binaryPreviewDataUrl}
                    alt={binaryFileName || "Binary image preview"}
                    data-testid="binary-image-preview"
                    className="max-h-28 rounded border border-[#24324E] object-contain"
                  />
                )}

                <div className="grid w-full max-w-md grid-cols-1 gap-2 sm:grid-cols-2">
                  <input
                    type="text"
                    aria-label="Binary upload file path"
                    value={binaryFileName}
                    onChange={(e) => {
                      const val = e.target.value;
                      setBinaryFileName(val);
                      if (!binaryDataBase64) {
                        setBinaryContentType(detectMimeFromFileName(val));
                      }
                    }}
                    placeholder="/path/to/artifact.bin"
                    className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs"
                  />
                  <input
                    type="text"
                    aria-label="Binary Content-Type"
                    value={binaryContentType}
                    onChange={(e) => setBinaryContentType(e.target.value)}
                    placeholder="application/octet-stream"
                    className="radome-input rounded border border-[#24324E] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs"
                  />
                </div>
              </div>
            )}

            {reqTab === "cookies" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs">
                <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-[#24324E] bg-[#0F172A] px-2.5 py-1.5">
                  <label className="flex items-center gap-2 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label="Enable automatic Cookie Jar"
                      checked={useCookieJar}
                      onChange={(e) => setUseCookieJar(e.target.checked)}
                      className="accent-[#22D3EE]"
                    />
                    <span>Auto-send &amp; capture `Set-Cookie` (Rust-scoped jar)</span>
                  </label>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void refreshCookies()}
                      className="rounded border border-[#24324E] px-2 py-0.5 text-[11px] text-slate-300 hover:bg-[#131D33]"
                    >
                      Sync Jar
                    </button>
                    <button
                      type="button"
                      onClick={() => void clearAllCookies()}
                      className="rounded px-2 py-0.5 text-[11px] text-rose-300 hover:bg-rose-950/50"
                    >
                      Clear All
                    </button>
                  </div>
                </div>
                {cookies.map((c) => (
                  <div key={c.id} className="grid grid-cols-12 items-center gap-1.5">
                    <input
                      type="text"
                      aria-label="Cookie domain"
                      value={c.domain}
                      onChange={(e) => updateCookie(c.id, { domain: e.target.value })}
                      onBlur={() => void persistCookie(c.id)}
                      className="radome-input col-span-3 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Cookie name"
                      value={c.name}
                      onChange={(e) => updateCookie(c.id, { name: e.target.value })}
                      onBlur={() => void persistCookie(c.id)}
                      placeholder="name"
                      className="radome-input col-span-3 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Cookie value"
                      value={c.value}
                      onChange={(e) => updateCookie(c.id, { value: e.target.value })}
                      onBlur={() => void persistCookie(c.id)}
                      placeholder="value"
                      className="radome-input col-span-4 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => removeCookie(c.id)}
                      className="col-span-2 rounded px-2 py-1 text-slate-400 hover:bg-[#131D33]"
                    >
                      Remove
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={addCookie}
                    className="rounded border border-[#24324E] px-2.5 py-1 text-slate-300 hover:bg-[#131D33]"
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
                    <span className="font-semibold text-slate-200">Declarative Assertions</span>
                    <button
                      type="button"
                      onClick={addAssertion}
                      className="rounded border border-[#24324E] px-2 py-0.5 text-[11px] text-slate-200 hover:bg-[#131D33]"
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
                        className="accent-[#22D3EE]"
                      />
                      <select
                        aria-label="Assertion target"
                        value={a.target}
                        onChange={(e) =>
                          updateAssertion(a.id, { target: e.target.value as AssertionTarget })
                        }
                        className="radome-input rounded border border-[#24324E] bg-[#0F172A] px-1.5 py-1"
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
                        className="radome-input w-28 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                      />
                      <select
                        aria-label="Assertion operator"
                        value={a.operator}
                        onChange={(e) =>
                          updateAssertion(a.id, { operator: e.target.value as AssertionOperator })
                        }
                        className="radome-input rounded border border-[#24324E] bg-[#0F172A] px-1.5 py-1 font-mono"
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
                        className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                      />
                      <button
                        type="button"
                        onClick={() => removeAssertion(a.id)}
                        className="rounded px-1.5 py-1 text-slate-400 hover:bg-[#131D33]"
                      >
                        ×
                      </button>
                    </div>
                  ))}
                </div>

                <div className="space-y-1.5 border-t border-[#24324E] pt-3">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-slate-200">
                      Request Chaining DAG (`{`{{ chain('req', '$.path') }}`}`)
                    </span>
                    <button
                      type="button"
                      onClick={addChainRule}
                      className="rounded border border-[#24324E] px-2 py-0.5 text-[11px] text-slate-200 hover:bg-[#131D33]"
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
                        className="accent-[#22D3EE]"
                      />
                      <input
                        type="text"
                        aria-label="Chain variable name"
                        value={c.variableName}
                        onChange={(e) => updateChainRule(c.id, { variableName: e.target.value })}
                        placeholder="VAR_NAME"
                        className="radome-input w-28 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="Chain source request id"
                        value={c.sourceRequestId}
                        onChange={(e) =>
                          updateChainRule(c.id, { sourceRequestId: e.target.value })
                        }
                        placeholder="source-request-id"
                        className="radome-input w-36 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="Chain JSONPath"
                        value={c.jsonPath}
                        onChange={(e) => updateChainRule(c.id, { jsonPath: e.target.value })}
                        placeholder="$.token"
                        className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono"
                      />
                      <button
                        type="button"
                        onClick={() => removeChainRule(c.id)}
                        className="rounded px-1.5 py-1 text-slate-400 hover:bg-[#131D33]"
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
                        ? "bg-[#22D3EE]/20 text-[#22D3EE]"
                        : "text-slate-400 hover:text-slate-200"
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
                        ? "bg-[#22D3EE]/20 text-[#22D3EE]"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    Post-Response
                  </button>
                </div>
                <div className="flex items-center gap-2">
                  <span className="rounded border border-emerald-900/70 bg-emerald-950/40 px-2 py-0.5 font-mono text-[10px] text-emerald-300">
                    QuickJS Sandbox: 32 MiB / 3,000 ms (Auto-runs on Send)
                  </span>
                  <button
                    type="button"
                    disabled={scriptBusy}
                    onClick={() => void handleTestScript()}
                    className="rounded border border-[#24324E] px-2 py-0.5 text-[11px] text-slate-200 hover:bg-[#131D33] disabled:opacity-50"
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
