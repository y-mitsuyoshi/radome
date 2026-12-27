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
  folderPathFromRequestPath,
  isTlsBypassActiveForUrl,
  previewResolvedUrlLocally,
  tryPrettyJson,
  tryPrettyXml,
} from "../lib/responseUtils";
import { oauth2FetchToken, resolveRequestPreview, runQuickJsScript } from "../lib/tauri";
import { useI18n } from "../lib/useI18n";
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
  { id: "http", label: "HTTP" },
  { id: "graphql", label: "GraphQL" },
  { id: "grpc", label: "gRPC" },
  { id: "websocket", label: "WebSocket" },
  { id: "sse", label: "SSE" },
  { id: "mcp", label: "MCP" },
];

type HttpTab =
  | "params"
  | "headers"
  | "auth"
  | "body"
  | "cookies"
  | "chain"
  | "scripts"
  | "settings";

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
    settings,
    activeRelativePath,
    inheritedFromFolder,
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
    setRequestSettings,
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
  const { t } = useI18n();

  const [reqTab, setReqTab] = useState<HttpTab>("headers");
  const [scriptPhase, setScriptPhase] = useState<"pre" | "post">("pre");
  const [scriptBusy, setScriptBusy] = useState(false);
  const [oauthBusy, setOauthBusy] = useState(false);
  const [oauthStatus, setOauthStatus] = useState<string | null>(null);
  const [binaryDragActive, setBinaryDragActive] = useState(false);
  const [backendPreview, setBackendPreview] = useState<ResolvedPreviewDto | null>(null);
  const [varsPopoverOpen, setVarsPopoverOpen] = useState(false);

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
      const hasRuntimeOverrides = Object.keys(runtimeEnvOverrides).length > 0;
      void resolveRequestPreview({
        url,
        headers: headers
          .filter((h) => h.enabled && h.name.trim())
          .map((h) => [h.name.trim(), h.value]),
        envName: activeEnv,
        envOverrides: hasRuntimeOverrides ? runtimeEnvOverrides : undefined,
        relativePath: activeRelativePath ?? undefined,
        folderPath: folderPathFromRequestPath(activeRelativePath) || undefined,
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
  }, [url, headers, activeEnv, runtimeEnvOverrides, activeRelativePath]);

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
        ? t("req.scripts.preAria")
        : t("req.scripts.postAria")
      : t("req.editor.bodyAria");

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
        auth.oauthGrantType ??
        (auth.type === "oauth2_pkce" ? "authorization_code" : "client_credentials");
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
          ? t("req.auth.pkceReady", { url: tokenDto.authorizeUrl.slice(0, 60) })
          : t("req.auth.tokenFetched", {
              type: tokenDto.tokenType,
              seconds: tokenDto.expiresIn ?? 3600,
            }),
      );
    } catch (err) {
      setOauthStatus(err instanceof Error ? err.message : String(err));
    } finally {
      setOauthBusy(false);
    }
  };

  const handleSetXmlContentType = (ct: string) => {
    applyHeaderPreset([["Content-Type", ct]]);
    setToastMessage(t("req.body.setContentType", { ct }));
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
  const inspectedVariables = useMemo(() => {
    if (backendPreview?.variables && backendPreview.variables.length > 0) {
      return backendPreview.variables;
    }
    const list: Array<{
      key: string;
      maskedValue: string;
      layer: "global" | "base" | "env" | "folder" | "runtime" | "vault";
      isSecret: boolean;
    }> = Object.entries(effectiveEnvMap).map(([key, val]) => ({
      key,
      maskedValue: val,
      layer: "env",
      isSecret: false,
    }));
    for (const s of vaultSecrets) {
      list.push({
        key: `secret.${s.name}`,
        maskedValue: s.maskedPreview,
        layer: "vault",
        isSecret: true,
      });
    }
    return list;
  }, [backendPreview, effectiveEnvMap, vaultSecrets]);

  const hasFolderInheritance =
    inheritedFromFolder !== null &&
    (inheritedFromFolder.headers.length > 0 ||
      Boolean(inheritedFromFolder.auth && inheritedFromFolder.auth.scheme !== "none") ||
      Object.keys(inheritedFromFolder.variables).length > 0);

  return (
    <section className="radome-surface-canvas flex min-h-0 min-w-0 flex-col overflow-hidden bg-[#0B1120] p-3">
      <div
        role="tablist"
        aria-label={t("req.protocolSwitcher")}
        className="radome-tab-strip mb-2 flex shrink-0 flex-nowrap items-center gap-0.5 overflow-x-auto border-b border-[#1F2B42] pb-1.5 text-[12px]"
      >
        {PROTOCOLS.map((p) => (
          <button
            key={p.id}
            type="button"
            role="tab"
            aria-selected={protocol === p.id}
            onClick={() => setProtocol(p.id)}
            className={`shrink-0 whitespace-nowrap rounded px-2 py-1 font-medium transition-colors ${
              protocol === p.id
                ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                : "text-slate-400 hover:bg-[#141E33] hover:text-slate-200"
            }`}
          >
            {p.label}
          </button>
        ))}

        {hasFolderInheritance && inheritedFromFolder && (
          <span
            data-testid="folder-inheritance-badge"
            className="ml-auto shrink-0 whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 font-mono text-[11px] text-[#22D3EE]"
            title={[
              t("req.inheritedHeaders", { count: inheritedFromFolder.headers.length }),
              inheritedFromFolder.auth && inheritedFromFolder.auth.scheme !== "none"
                ? t("req.inheritedAuth", { scheme: inheritedFromFolder.auth.scheme })
                : null,
              t("req.inheritedVars", {
                count: Object.keys(inheritedFromFolder.variables).length,
              }),
            ]
              .filter(Boolean)
              .join(" | ")}
          >
            {t("req.inheritedBadge", { folder: inheritedFromFolder.folderPath })}
          </span>
        )}

        {tlsBypassActive && (
          <span
            role="status"
            data-testid="tls-warning-badge"
            className={`${hasFolderInheritance ? "" : "ml-auto"} shrink-0 whitespace-nowrap rounded border border-rose-700 bg-rose-950/80 px-2 py-0.5 font-mono text-[12px] font-semibold text-rose-200`}
          >
            ⚠ {t("req.tlsWarning", { host: tls.dangerSkipVerifyForHost ?? "" })}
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
              aria-label={t("req.methodAria")}
              value={method}
              onChange={(e) => setMethod(e.target.value)}
              className="radome-input shrink-0 rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1.5 font-mono text-xs font-bold text-[#22D3EE] focus:border-[#22D3EE] focus:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
            >
              {HTTP_METHODS.map((m) => (
                <option key={m} value={m}>
                  {m}
                </option>
              ))}
            </select>
            <input
              type="text"
              aria-label={t("req.urlAria")}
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
              placeholder={t("req.urlPlaceholder")}
              className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-3 py-1.5 font-mono text-xs text-slate-100 placeholder:text-slate-500 focus:border-[#22D3EE] focus:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50"
            />
            <button
              type="button"
              disabled={isSending}
              onClick={() => void sendRequest()}
              title={t("req.sendTitle")}
              className={`shrink-0 whitespace-nowrap rounded px-4 py-1.5 text-xs font-semibold transition-colors disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#22D3EE]/50 ${
                isProdEnv
                  ? "bg-rose-600 text-white hover:bg-rose-500"
                  : "bg-[#22D3EE] text-[#0B1120] hover:bg-cyan-300"
              }`}
            >
              {isSending ? t("common.sending") : t("common.send")}
            </button>
          </div>

          {localUrlPreview.hasTemplates && (
            <div className="relative mb-2">
              <div
                data-testid="resolved-url-preview"
                className="flex flex-wrap items-center gap-2 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1 font-mono text-[13px]"
              >
                <span className="shrink-0 text-[12px] text-slate-400">
                  {t("req.resolved", { env: activeEnv })}
                </span>
                <span className="min-w-0 flex-1 truncate text-[#22D3EE]" title={resolvedPreviewUrl}>
                  {resolvedPreviewUrl}
                </span>
                {unresolvedPreviewVars.length > 0 && (
                  <span
                    data-testid="unresolved-vars-badge"
                    className="shrink-0 rounded bg-amber-950/70 px-1.5 py-0.5 text-[12px] text-amber-300"
                  >
                    {t("req.unresolved", { vars: unresolvedPreviewVars.join(", ") })}
                  </span>
                )}
                <button
                  type="button"
                  data-testid="vars-inspect-toggle"
                  aria-expanded={varsPopoverOpen}
                  onClick={() => setVarsPopoverOpen((v) => !v)}
                  className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-1.5 py-0.5 text-[11px] text-slate-200 hover:border-[#22D3EE] hover:text-[#22D3EE]"
                >
                  {"{{ }}"} {t("req.varsInspect", { count: inspectedVariables.length })}
                </button>
              </div>
              {varsPopoverOpen && (
                <div
                  role="region"
                  aria-label={t("req.varsPopoverAria")}
                  data-testid="vars-inspect-popover"
                  className="radome-surface-panel absolute right-0 top-8 z-30 max-h-56 w-80 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2.5 font-mono text-[12px] shadow-xl"
                >
                  {inspectedVariables.length === 0 ? (
                    <div className="text-slate-500">{t("req.varsEmpty")}</div>
                  ) : (
                    <div className="space-y-1">
                      {inspectedVariables.map((v) => (
                        <div
                          key={`${v.layer}-${v.key}`}
                          className="flex items-center justify-between gap-2 border-b border-[#1F2B42] pb-1 last:border-b-0"
                        >
                          <span className="shrink-0 text-[#22D3EE]">{v.key}</span>
                          <span className="min-w-0 truncate text-slate-300">{v.maskedValue}</span>
                          <span className="shrink-0 rounded bg-[#141E33] px-1.5 py-0.2 text-[12px] uppercase text-slate-400">
                            {v.layer}
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}

          {toastMessage && (
            <div
              role="status"
              data-testid="request-toast"
              className="mb-2 rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-[13px] text-slate-200"
            >
              {toastMessage}
            </div>
          )}

          {/* Request Sub-Tabs: single-row scrollable, compact padding & hidden scrollbar */}
          <div className="radome-tab-strip mb-2 flex shrink-0 flex-nowrap items-center gap-0.5 overflow-x-auto border-b border-[#1F2B42] pb-1.5 text-[12px]">
            {(
              [
                ["params", t("req.tab.params", { count: queryParams.length + pathParams.length })],
                ["headers", t("req.tab.headers", { count: headers.length })],
                [
                  "auth",
                  auth.type !== "none" && auth.type !== "inherit"
                    ? t("req.tab.authWithType", { type: auth.type })
                    : auth.type === "inherit" && inheritedFromFolder?.auth?.scheme
                      ? t("req.tab.authWithType", { type: inheritedFromFolder.auth.scheme })
                      : t("req.tab.auth"),
                ],
                ["body", t("req.tab.body")],
                ["cookies", t("req.tab.cookies", { count: cookies.length })],
                ["chain", t("req.tab.chain", { count: assertions.length })],
                ["scripts", t("req.tab.scripts")],
                ["settings", t("req.tab.settings")],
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
                className={`shrink-0 whitespace-nowrap rounded px-1.5 py-1 font-medium transition-colors ${
                  reqTab === id
                    ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                    : "text-slate-400 hover:bg-[#0F1626] hover:text-slate-200"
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
                    <span className="font-medium text-slate-300">{t("req.params.heading")}</span>
                    <button
                      type="button"
                      onClick={addQueryParam}
                      className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[13px] text-slate-300 hover:bg-[#141E33]"
                    >
                      {t("req.params.add")}
                    </button>
                  </div>
                  <div className="space-y-1.5">
                    {queryParams.map((p, idx) => (
                      <div key={p.id} className="flex items-center gap-2">
                        <input
                          type="checkbox"
                          aria-label={t("req.params.enableAria", { index: idx + 1 })}
                          checked={p.enabled}
                          onChange={(e) => updateQueryParam(p.id, { enabled: e.target.checked })}
                          className="accent-[#22D3EE]"
                        />
                        <input
                          type="text"
                          aria-label={t("req.params.nameAria")}
                          value={p.name}
                          onChange={(e) => updateQueryParam(p.id, { name: e.target.value })}
                          placeholder={t("req.params.keyPlaceholder")}
                          className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                        />
                        <input
                          type="text"
                          aria-label={t("req.params.valueAria")}
                          value={p.value}
                          onChange={(e) => updateQueryParam(p.id, { value: e.target.value })}
                          placeholder={t("req.params.valuePlaceholder")}
                          className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                        />
                        <button
                          type="button"
                          onClick={() => removeQueryParam(p.id)}
                          className="whitespace-nowrap rounded px-2 py-1 text-slate-400 hover:bg-[#141E33] hover:text-slate-200"
                        >
                          {t("common.remove")}
                        </button>
                      </div>
                    ))}
                  </div>
                </div>

                {pathParams.length > 0 && (
                  <div className="rounded border border-[#1F2B42] bg-[#0F1626] p-2">
                    <div className="mb-1 text-[13px] font-medium text-slate-400">
                      {t("req.params.pathHeading")}
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {pathParams.map((pp) => (
                        <span
                          key={pp}
                          className="rounded bg-[#141E33] px-2 py-0.5 font-mono text-[13px] text-slate-200"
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
                <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5 text-xs">
                  <span className="text-[13px] text-slate-400">{t("req.headers.presets")}</span>
                  <select
                    aria-label={t("req.headers.presetAria")}
                    defaultValue=""
                    onChange={(e) => {
                      const preset = NATIVE_APP_HEADER_PRESETS.find((p) => p.id === e.target.value);
                      if (preset) {
                        applyHeaderPreset(preset.headers);
                      }
                      e.target.value = "";
                    }}
                    className="radome-input min-w-48 max-w-full rounded border border-[#1F2B42] bg-[#141E33] px-2 py-1 text-xs text-slate-100"
                  >
                    <option value="" disabled>
                      {t("req.headers.presetPlaceholder")}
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
                      aria-label={t("req.headers.enableAria", {
                        index: index + 1,
                        suffix: h.name.trim() ? `: ${h.name.trim()}` : "",
                      })}
                      checked={h.enabled}
                      onChange={(e) => updateHeader(h.id, { enabled: e.target.checked })}
                      className="accent-[#22D3EE]"
                    />
                    <input
                      type="text"
                      aria-label={t("req.headers.nameAria")}
                      value={h.name}
                      placeholder={t("req.headers.namePlaceholder")}
                      onChange={(e) => updateHeader(h.id, { name: e.target.value })}
                      className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
                    />
                    <input
                      type="text"
                      aria-label={t("req.headers.valueAria")}
                      value={h.value}
                      placeholder={t("req.headers.valuePlaceholder")}
                      onChange={(e) => updateHeader(h.id, { value: e.target.value })}
                      className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
                    />
                    <button
                      type="button"
                      onClick={() => removeHeader(h.id)}
                      className="whitespace-nowrap rounded px-2 py-1 text-xs text-slate-400 hover:bg-[#141E33] hover:text-slate-200"
                    >
                      {t("common.remove")}
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={addHeader}
                    className="whitespace-nowrap rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
                  >
                    {t("req.headers.add")}
                  </button>
                </div>
              </div>
            )}

            {reqTab === "auth" && (
              <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs">
                <div className="rounded border border-[#1F2B42] bg-[#0F1626] p-3">
                  <div className="mb-2 flex items-center justify-between gap-2">
                    <label htmlFor="auth-type-select" className="font-semibold text-slate-200">
                      {t("req.auth.heading")}
                    </label>
                    <select
                      id="auth-type-select"
                      aria-label={t("req.auth.typeAria")}
                      value={auth.type}
                      onChange={(e) => setAuth({ type: e.target.value as AuthType })}
                      className="radome-input rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-xs"
                    >
                      <option value="inherit">{t("req.auth.inherit")}</option>
                      <option value="none">{t("req.auth.none")}</option>
                      <option value="bearer">{t("req.auth.bearer")}</option>
                      <option value="basic">{t("req.auth.basic")}</option>
                      <option value="api_key">{t("req.auth.apiKey")}</option>
                      <option value="digest">{t("req.auth.digest")}</option>
                      <option value="hawk">{t("req.auth.hawk")}</option>
                      <option value="oauth2">{t("req.auth.oauth2")}</option>
                      <option value="oauth2_pkce">{t("req.auth.oauth2Pkce")}</option>
                      <option value="aws_sigv4">{t("req.auth.awsSigv4")}</option>
                      <option value="gcp_jwt">{t("req.auth.gcpJwt")}</option>
                    </select>
                  </div>

                  {auth.type === "inherit" && (
                    <p className="rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 text-[12px] text-slate-300">
                      {inheritedFromFolder?.auth?.scheme
                        ? t("req.auth.inheritedInfo", {
                            scheme: inheritedFromFolder.auth.scheme,
                            folder: inheritedFromFolder.folderPath,
                          })
                        : t("req.auth.inheritedNone")}
                    </p>
                  )}

                  {auth.type === "bearer" && (
                    <input
                      type="text"
                      aria-label="Bearer token"
                      value={auth.token ?? ""}
                      onChange={(e) => setAuth({ token: e.target.value })}
                      placeholder="{{ secret.API_TOKEN }}"
                      className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                    />
                  )}
                  {(auth.type === "basic" || auth.type === "digest") && (
                    <div className="grid grid-cols-2 gap-2">
                      <input
                        type="text"
                        aria-label="Auth username"
                        value={auth.username ?? ""}
                        onChange={(e) => setAuth({ username: e.target.value })}
                        placeholder={t("req.auth.usernamePlaceholder")}
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5"
                      />
                      <input
                        type="password"
                        aria-label="Auth password"
                        value={auth.password ?? ""}
                        onChange={(e) => setAuth({ password: e.target.value })}
                        placeholder="{{ secret.PASSWORD }}"
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5"
                      />
                      {auth.type === "digest" && (
                        <input
                          type="text"
                          aria-label="Digest realm"
                          value={auth.realm ?? ""}
                          onChange={(e) => setAuth({ realm: e.target.value })}
                          placeholder={t("req.auth.realmPlaceholder")}
                          className="radome-input col-span-2 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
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
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="password"
                        aria-label="Hawk Key"
                        value={auth.hawkKey ?? ""}
                        onChange={(e) => setAuth({ hawkKey: e.target.value })}
                        placeholder="{{ secret.HAWK_KEY }}"
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <select
                        aria-label="Hawk Algorithm"
                        value={auth.hawkAlgorithm ?? "sha256"}
                        onChange={(e) =>
                          setAuth({ hawkAlgorithm: e.target.value as "sha256" | "sha1" })
                        }
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      >
                        <option value="sha256">SHA-256</option>
                        <option value="sha1">SHA-1</option>
                      </select>
                      <input
                        type="text"
                        aria-label="Hawk Ext"
                        value={auth.hawkExt ?? ""}
                        onChange={(e) => setAuth({ hawkExt: e.target.value })}
                        placeholder={t("req.auth.hawkExtPlaceholder")}
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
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
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="API Key Value"
                        value={auth.apiKeyValue ?? ""}
                        onChange={(e) => setAuth({ apiKeyValue: e.target.value })}
                        placeholder="{{ secret.API_KEY }}"
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <select
                        aria-label="API Key Location"
                        value={auth.apiKeyIn ?? "header"}
                        onChange={(e) =>
                          setAuth({ apiKeyIn: e.target.value as "header" | "query" | "cookie" })
                        }
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5"
                      >
                        <option value="header">{t("req.auth.locHeader")}</option>
                        <option value="query">{t("req.auth.locQuery")}</option>
                        <option value="cookie">{t("req.auth.locCookie")}</option>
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
                          className="radome-input col-span-2 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                        >
                          <option value="client_credentials">{t("req.auth.grantClientCreds")}</option>
                          <option value="authorization_code">{t("req.auth.grantAuthCode")}</option>
                          <option value="refresh_token">{t("req.auth.grantRefresh")}</option>
                        </select>
                        <input
                          type="text"
                          aria-label="OAuth Authorize URL"
                          value={auth.oauthAuthUrl ?? ""}
                          onChange={(e) => setAuth({ oauthAuthUrl: e.target.value })}
                          placeholder={t("req.auth.authUrlPlaceholder")}
                          className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Token URL"
                          value={auth.oauthTokenUrl ?? ""}
                          onChange={(e) => setAuth({ oauthTokenUrl: e.target.value })}
                          placeholder={t("req.auth.tokenUrlPlaceholder")}
                          className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Client ID"
                          value={auth.oauthClientId ?? ""}
                          onChange={(e) => setAuth({ oauthClientId: e.target.value })}
                          placeholder={t("req.auth.clientIdPlaceholder")}
                          className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                        />
                        <input
                          type="password"
                          aria-label="OAuth Client Secret"
                          value={auth.oauthClientSecret ?? ""}
                          onChange={(e) => setAuth({ oauthClientSecret: e.target.value })}
                          placeholder="{{ secret.OAUTH_CLIENT_SECRET }}"
                          className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Scope"
                          value={auth.oauthScope ?? ""}
                          onChange={(e) => setAuth({ oauthScope: e.target.value })}
                          placeholder="openid profile"
                          className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5"
                        />
                        <input
                          type="text"
                          aria-label="OAuth Access Token"
                          value={auth.oauthAccessToken ?? auth.token ?? ""}
                          onChange={(e) =>
                            setAuth({ oauthAccessToken: e.target.value, token: e.target.value })
                          }
                          placeholder={t("req.auth.accessTokenPlaceholder")}
                          className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                        />
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <button
                          type="button"
                          disabled={oauthBusy}
                          onClick={() => void handleOAuthFetchToken()}
                          className="whitespace-nowrap rounded bg-[#22D3EE] px-3 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
                        >
                          {oauthBusy ? t("req.auth.fetchingToken") : t("req.auth.fetchToken")}
                        </button>
                        {oauthStatus && (
                          <span className="truncate font-mono text-[13px] text-cyan-300">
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
                        placeholder={t("req.auth.awsAccessKeyPlaceholder")}
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Secret Key Vault Ref"
                        value={auth.awsSecretKeyRef ?? ""}
                        onChange={(e) => setAuth({ awsSecretKeyRef: e.target.value })}
                        placeholder="{{ secret.AWS_SECRET }}"
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Region"
                        value={auth.awsRegion ?? "us-east-1"}
                        onChange={(e) => setAuth({ awsRegion: e.target.value })}
                        placeholder="us-east-1"
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Service"
                        value={auth.awsService ?? "execute-api"}
                        onChange={(e) => setAuth({ awsService: e.target.value })}
                        placeholder="execute-api"
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="AWS Session Token"
                        value={auth.awsSessionToken ?? ""}
                        onChange={(e) => setAuth({ awsSessionToken: e.target.value })}
                        placeholder={t("req.auth.awsSessionPlaceholder")}
                        className="radome-input col-span-2 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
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
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="GCP Audience"
                        value={auth.gcpAudience ?? ""}
                        onChange={(e) => setAuth({ gcpAudience: e.target.value })}
                        placeholder="https://service.run.app"
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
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
                        className="radome-input col-span-2 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                      />
                    </div>
                  )}
                </div>

                <div className="space-y-2 rounded border border-[#1F2B42] bg-[#0F1626] p-3">
                  <div className="font-semibold text-slate-200">{t("req.tls.heading")}</div>
                  <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                    <input
                      type="text"
                      aria-label="Custom CA Certificate Path"
                      value={tls.caCertPath}
                      onChange={(e) => setTls({ caCertPath: e.target.value })}
                      placeholder={t("req.tls.caPlaceholder")}
                      className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Client mTLS Cert Path"
                      value={tls.clientCertPath}
                      onChange={(e) => setTls({ clientCertPath: e.target.value })}
                      placeholder={t("req.tls.certPlaceholder")}
                      className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Client mTLS Key Path"
                      value={tls.clientKeyPath}
                      onChange={(e) => setTls({ clientKeyPath: e.target.value })}
                      placeholder={t("req.tls.keyPlaceholder")}
                      className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                    />
                  </div>

                  <div className="rounded border border-rose-900/50 bg-rose-950/20 p-2">
                    <label className="flex items-center gap-2 text-[13px] text-rose-200">
                      <input
                        type="checkbox"
                        aria-label={t("req.tls.bypassAria")}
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
                      <span>{t("req.tls.bypassLabel")}</span>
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
                      {t("req.tls.proxyLabel")}
                    </label>
                    <input
                      type="text"
                      aria-label="Proxy URL"
                      disabled={!proxy.enabled}
                      value={proxy.url}
                      onChange={(e) => setProxy({ url: e.target.value })}
                      placeholder={t("req.tls.proxyPlaceholder")}
                      className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono disabled:opacity-40"
                    />
                  </div>
                </div>
              </div>
            )}

            {reqTab === "body" && (
              <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-slate-400">{t("req.body.mode")}</span>
                  {(["json", "xml", "raw", "form", "multipart", "binary"] as BodyMode[]).map(
                    (mode) => (
                      <button
                        key={mode}
                        type="button"
                        aria-pressed={bodyMode === mode}
                        onClick={() => setBodyMode(mode)}
                        className={`rounded px-2 py-0.5 uppercase ${
                          bodyMode === mode
                            ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                            : "bg-[#0F1626] text-slate-400 hover:text-slate-200"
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
                      className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-[13px] text-slate-200 hover:bg-[#1B2840]"
                    >
                      {t("req.body.format", { mode: bodyMode.toUpperCase() })}
                    </button>
                  )}
                  {bodyMode === "xml" && (
                    <>
                      <button
                        type="button"
                        onClick={() => handleSetXmlContentType("application/xml")}
                        className="rounded border border-[#1F2B42] px-1.5 py-0.5 font-mono text-[12px] text-slate-300 hover:bg-[#141E33]"
                      >
                        application/xml
                      </button>
                      <button
                        type="button"
                        onClick={() => handleSetXmlContentType("application/soap+xml")}
                        className="rounded border border-[#1F2B42] px-1.5 py-0.5 font-mono text-[12px] text-slate-300 hover:bg-[#141E33]"
                      >
                        soap+xml
                      </button>
                    </>
                  )}
                  {bodyMode === "form" && (
                    <span className="rounded bg-[#141E33] px-2 py-0.5 font-mono text-[12px] text-slate-400">
                      {t("req.body.formAuto")}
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
                      placeholder={t("req.body.fieldPlaceholder")}
                      className="radome-input w-1/3 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Form field value"
                      value={row.value}
                      onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                      placeholder={t("req.body.valuePlaceholder")}
                      className="radome-input flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => removeFormRow(row.id)}
                      className="whitespace-nowrap rounded px-2 py-1 text-slate-400 hover:bg-[#141E33]"
                    >
                      {t("common.remove")}
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={() => addFormRow("text")}
                    className="whitespace-nowrap rounded border border-[#1F2B42] px-2.5 py-1 text-slate-300 hover:bg-[#141E33]"
                  >
                    {t("req.body.addField")}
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
                      className="space-y-1.5 rounded border border-[#1F2B42] bg-[#0F1626] p-2"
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
                          className="radome-input rounded border border-[#1F2B42] bg-[#141E33] px-1.5 py-1 font-mono text-[13px]"
                        >
                          <option value="text">{t("req.body.textOption")}</option>
                          <option value="file">{t("req.body.fileOption")}</option>
                        </select>
                        <input
                          type="text"
                          aria-label="Form field name"
                          value={row.name}
                          onChange={(e) => updateFormRow(row.id, { name: e.target.value })}
                          placeholder={t("req.body.fieldNamePlaceholder")}
                          className="radome-input w-28 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                        />
                        {!isFile ? (
                          <input
                            type="text"
                            aria-label="Form field value"
                            value={row.value}
                            onChange={(e) => updateFormRow(row.id, { value: e.target.value })}
                            placeholder={t("req.body.textOrFilePlaceholder")}
                            className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                          />
                        ) : (
                          <>
                            <label className="cursor-pointer whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 font-medium text-slate-200 hover:border-[#22D3EE]/60">
                              {row.fileName
                                ? t("req.body.pickedFile", { name: row.fileName })
                                : t("req.body.pickFile")}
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
                                      previewDataUrl: mime.startsWith("image/")
                                        ? dataUrl
                                        : undefined,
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
                              className="radome-input w-32 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-[13px]"
                            />
                          </>
                        )}
                        <button
                          type="button"
                          onClick={() => removeFormRow(row.id)}
                          className="ml-auto whitespace-nowrap rounded px-2 py-1 text-slate-400 hover:bg-[#141E33]"
                        >
                          {t("common.remove")}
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
                            placeholder={t("req.body.optionalFilePathPlaceholder")}
                            className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-[13px]"
                          />
                          {row.previewDataUrl && (
                            <img
                              src={row.previewDataUrl}
                              alt={row.fileName ?? "Multipart preview"}
                              data-testid="multipart-image-thumbnail"
                              className="h-9 w-9 shrink-0 rounded border border-[#1F2B42] object-cover"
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
                    className="whitespace-nowrap rounded border border-[#1F2B42] px-2.5 py-1 text-slate-300 hover:bg-[#141E33]"
                  >
                    {t("req.body.addTextField")}
                  </button>
                  <button
                    type="button"
                    onClick={() => addFormRow("file")}
                    className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:border-[#22D3EE]/60"
                  >
                    {t("req.body.addFilePart")}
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
                className={`flex min-h-0 flex-1 flex-col items-center justify-center gap-3 rounded border border-dashed p-4 text-center text-xs transition-colors ${
                  binaryDragActive
                    ? "border-[#22D3EE] bg-[#141E33]"
                    : "border-[#1F2B42] bg-[#0F1626]/60"
                }`}
              >
                <div className="font-medium text-slate-200">{t("req.body.binaryHeading")}</div>
                <div className="flex flex-wrap items-center justify-center gap-2">
                  <label className="cursor-pointer whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1.5 font-medium text-slate-100 hover:border-[#22D3EE]/60">
                    {t("req.body.chooseFile")}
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
                      className="whitespace-nowrap rounded border border-rose-800 px-2.5 py-1.5 text-rose-300 hover:bg-rose-950/50"
                    >
                      {t("req.body.clearFile")}
                    </button>
                  )}
                </div>

                {binaryPreviewDataUrl && (
                  <img
                    src={binaryPreviewDataUrl}
                    alt={binaryFileName || "Binary image preview"}
                    data-testid="binary-image-preview"
                    className="max-h-28 rounded border border-[#1F2B42] object-contain"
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
                    className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs"
                  />
                  <input
                    type="text"
                    aria-label="Binary Content-Type"
                    value={binaryContentType}
                    onChange={(e) => setBinaryContentType(e.target.value)}
                    placeholder="application/octet-stream"
                    className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs"
                  />
                </div>
              </div>
            )}

            {reqTab === "cookies" && (
              <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-auto text-xs">
                <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1.5">
                  <label className="flex items-center gap-2 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label={t("req.cookies.jarAria")}
                      checked={useCookieJar}
                      onChange={(e) => setUseCookieJar(e.target.checked)}
                      className="accent-[#22D3EE]"
                    />
                    <span>{t("req.cookies.jarLabel")}</span>
                  </label>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void refreshCookies()}
                      className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[13px] text-slate-300 hover:bg-[#141E33]"
                    >
                      {t("req.cookies.sync")}
                    </button>
                    <button
                      type="button"
                      onClick={() => void clearAllCookies()}
                      className="whitespace-nowrap rounded px-2 py-0.5 text-[13px] text-rose-300 hover:bg-rose-950/50"
                    >
                      {t("req.cookies.clearAll")}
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
                      className="radome-input col-span-3 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Cookie name"
                      value={c.name}
                      onChange={(e) => updateCookie(c.id, { name: e.target.value })}
                      onBlur={() => void persistCookie(c.id)}
                      placeholder={t("req.cookies.namePlaceholder")}
                      className="radome-input col-span-3 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                    />
                    <input
                      type="text"
                      aria-label="Cookie value"
                      value={c.value}
                      onChange={(e) => updateCookie(c.id, { value: e.target.value })}
                      onBlur={() => void persistCookie(c.id)}
                      placeholder={t("req.cookies.valuePlaceholder")}
                      className="radome-input col-span-4 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => removeCookie(c.id)}
                      className="col-span-2 whitespace-nowrap rounded px-2 py-1 text-slate-400 hover:bg-[#141E33]"
                    >
                      {t("common.remove")}
                    </button>
                  </div>
                ))}
                <div>
                  <button
                    type="button"
                    onClick={addCookie}
                    className="whitespace-nowrap rounded border border-[#1F2B42] px-2.5 py-1 text-slate-300 hover:bg-[#141E33]"
                  >
                    {t("req.cookies.add")}
                  </button>
                </div>
              </div>
            )}

            {reqTab === "chain" && (
              <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-auto text-xs">
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-slate-200">
                      {t("req.assertions.heading")}
                    </span>
                    <button
                      type="button"
                      onClick={addAssertion}
                      className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[13px] text-slate-200 hover:bg-[#141E33]"
                    >
                      {t("req.assertions.add")}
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
                        className="radome-input rounded border border-[#1F2B42] bg-[#0F1626] px-1.5 py-1"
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
                        className="radome-input w-28 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                      />
                      <select
                        aria-label="Assertion operator"
                        value={a.operator}
                        onChange={(e) =>
                          updateAssertion(a.id, { operator: e.target.value as AssertionOperator })
                        }
                        className="radome-input rounded border border-[#1F2B42] bg-[#0F1626] px-1.5 py-1 font-mono"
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
                        placeholder={t("req.assertions.expectedPlaceholder")}
                        className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                      />
                      <button
                        type="button"
                        onClick={() => removeAssertion(a.id)}
                        className="rounded px-1.5 py-1 text-slate-400 hover:bg-[#141E33]"
                      >
                        ×
                      </button>
                    </div>
                  ))}
                </div>

                <div className="space-y-1.5 border-t border-[#1F2B42] pt-3">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-slate-200">{t("req.chain.heading")}</span>
                    <button
                      type="button"
                      onClick={addChainRule}
                      className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[13px] text-slate-200 hover:bg-[#141E33]"
                    >
                      {t("req.chain.add")}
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
                        className="radome-input w-28 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="Chain source request id"
                        value={c.sourceRequestId}
                        onChange={(e) =>
                          updateChainRule(c.id, { sourceRequestId: e.target.value })
                        }
                        placeholder="source-request-id"
                        className="radome-input w-36 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                      />
                      <input
                        type="text"
                        aria-label="Chain JSONPath"
                        value={c.jsonPath}
                        onChange={(e) => updateChainRule(c.id, { jsonPath: e.target.value })}
                        placeholder="$.token"
                        className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono"
                      />
                      <button
                        type="button"
                        onClick={() => removeChainRule(c.id)}
                        className="rounded px-1.5 py-1 text-slate-400 hover:bg-[#141E33]"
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
                    className={`whitespace-nowrap rounded px-2 py-0.5 ${
                      scriptPhase === "pre"
                        ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {t("req.scripts.pre")}
                  </button>
                  <button
                    type="button"
                    aria-pressed={scriptPhase === "post"}
                    onClick={() => setScriptPhase("post")}
                    className={`whitespace-nowrap rounded px-2 py-0.5 ${
                      scriptPhase === "post"
                        ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {t("req.scripts.post")}
                  </button>
                </div>
                <div className="flex items-center gap-2">
                  <span className="font-mono text-[12px] text-slate-400">
                    {t("req.scripts.limits")}
                  </span>
                  <button
                    type="button"
                    disabled={scriptBusy}
                    onClick={() => void handleTestScript()}
                    className="whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[13px] text-slate-200 hover:bg-[#141E33] disabled:opacity-50"
                  >
                    {scriptBusy ? t("req.scripts.running") : t("req.scripts.testRun")}
                  </button>
                </div>
              </div>
            )}

            {reqTab === "settings" && (
              <div
                data-testid="request-settings-panel"
                className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs"
              >
                <div className="space-y-3 rounded border border-[#1F2B42] bg-[#0F1626] p-3">
                  <div className="font-semibold text-slate-200">{t("req.settings.heading")}</div>
                  <label className="flex items-center gap-2 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label={t("req.settings.followRedirects")}
                      checked={settings.followRedirects !== false}
                      onChange={(e) => setRequestSettings({ followRedirects: e.target.checked })}
                      className="accent-[#22D3EE]"
                    />
                    <span>{t("req.settings.followRedirects")}</span>
                  </label>

                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <label className="flex flex-col gap-1">
                      <span className="text-slate-400">{t("req.settings.maxRedirects")}</span>
                      <input
                        type="number"
                        min={0}
                        max={50}
                        aria-label={t("req.settings.maxRedirects")}
                        value={settings.maxRedirects ?? 10}
                        onChange={(e) =>
                          setRequestSettings({
                            maxRedirects: Math.max(0, Number(e.target.value) || 0),
                          })
                        }
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-slate-100"
                      />
                    </label>
                    <label className="flex flex-col gap-1">
                      <span className="text-slate-400">{t("req.settings.timeoutMs")}</span>
                      <input
                        type="number"
                        min={100}
                        max={300000}
                        step={500}
                        aria-label={t("req.settings.timeoutMs")}
                        value={settings.timeoutMs ?? 30000}
                        onChange={(e) =>
                          setRequestSettings({
                            timeoutMs: Math.max(100, Number(e.target.value) || 30000),
                          })
                        }
                        className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-slate-100"
                      />
                    </label>
                  </div>

                  <label className="flex items-center gap-2 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label={t("req.settings.useCookieJar")}
                      checked={useCookieJar}
                      onChange={(e) => setRequestSettings({ useCookieJar: e.target.checked })}
                      className="accent-[#22D3EE]"
                    />
                    <span>{t("req.settings.useCookieJar")}</span>
                  </label>

                  <label className="flex flex-col gap-1">
                    <span className="text-slate-400">{t("req.settings.tlsHost")}</span>
                    <input
                      type="text"
                      aria-label={t("req.settings.tlsHost")}
                      value={tls.dangerSkipVerifyForHost ?? ""}
                      onChange={(e) =>
                        setRequestSettings({ tlsSkipVerifyHost: e.target.value })
                      }
                      placeholder={t("req.settings.tlsHostPlaceholder")}
                      className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-slate-100"
                    />
                  </label>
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
