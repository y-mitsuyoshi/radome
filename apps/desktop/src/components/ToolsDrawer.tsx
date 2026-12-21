import { useEffect, useMemo, useState } from "react";
import { generateMaskedSnippet, triggerTextDownload } from "../lib/responseUtils";
import { useI18n } from "../lib/useI18n";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { ImportFormat, SnippetLanguage, WorkspaceExportFormat } from "../lib/types";

type ToolsTab = "snippets" | "export" | "openapi" | "git";

const SNIPPET_LANGUAGES: SnippetLanguage[] = [
  "curl",
  "swift",
  "kotlin",
  "typescript",
  "python",
  "rust",
  "go",
];

export function ToolsDrawer() {
  const {
    toolsDrawerOpen,
    setToolsDrawerOpen,
    lastImportResult,
    lastWorkspaceExport,
    runImportCollection,
    runExportWorkspace,
    runGenerateCollectionFromOpenApi,
    runGenerateOpenApiFromWorkspace,
    runGenerateMockRoutesFromOpenApi,
    openApiSpec,
    setOpenApiSpec,
    openApiIssues,
    runOpenApiLint,
    mockServer,
    setMockRoutes,
    toggleMockServer,
    gitStatus,
    refreshGitStatus,
  } = useWorkspaceStore();

  const { method, url, headers, body } = useRadomeStore();
  const { t } = useI18n();

  const [tab, setTab] = useState<ToolsTab>("snippets");
  const [snippetLang, setSnippetLang] = useState<SnippetLanguage>("curl");
  const [importFormat, setImportFormat] = useState<ImportFormat>("postman");
  const [importText, setImportText] = useState('{"info":{"name":"Imported Collection"}}');
  const [exportFormat, setExportFormat] = useState<WorkspaceExportFormat>("insomnia_v4");
  const [exportMaskSecrets, setExportMaskSecrets] = useState(true);
  const [exportBusy, setExportBusy] = useState(false);
  const [exportCopied, setExportCopied] = useState(false);
  const [oasStatusMsg, setOasStatusMsg] = useState<string | null>(null);
  const [mockPort, setMockPort] = useState(4010);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    if (toolsDrawerOpen && tab === "git" && !gitStatus) {
      void refreshGitStatus();
    }
  }, [toolsDrawerOpen, tab, gitStatus, refreshGitStatus]);

  useEffect(() => {
    if (!toolsDrawerOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setToolsDrawerOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [toolsDrawerOpen, setToolsDrawerOpen]);

  const snippet = useMemo(
    () =>
      generateMaskedSnippet(snippetLang, {
        method,
        url,
        headers: headers
          .filter((h) => h.enabled && h.name.trim())
          .map((h) => [h.name.trim(), h.value]),
        body: ["GET", "HEAD"].includes(method.trim().toUpperCase()) ? null : body,
      }),
    [snippetLang, method, url, headers, body],
  );

  if (!toolsDrawerOpen) {
    return null;
  }

  const handleCopySnippet = async () => {
    try {
      await navigator.clipboard?.writeText(snippet);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable in headless jsdom.
    }
  };

  const handleGenerateExport = async () => {
    setExportBusy(true);
    try {
      await runExportWorkspace(exportFormat, exportMaskSecrets);
    } finally {
      setExportBusy(false);
    }
  };

  const handleCopyExport = async () => {
    if (!lastWorkspaceExport) return;
    try {
      await navigator.clipboard?.writeText(lastWorkspaceExport.content);
      setExportCopied(true);
      setTimeout(() => setExportCopied(false), 1500);
    } catch {
      // ignore
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("tools.aria")}
      className="fixed inset-0 z-40 flex justify-end bg-[#0B1120]/70"
      onClick={() => setToolsDrawerOpen(false)}
    >
      <div
        className="radome-surface-panel flex h-full w-full max-w-2xl flex-col border-l border-[#1F2B42] bg-[#0F1626] text-slate-100 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2B42] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">{t("tools.title")}</h2>
            <p className="text-[13px] text-slate-400">{t("tools.subtitle")}</p>
          </div>
          <button
            type="button"
            onClick={() => setToolsDrawerOpen(false)}
            className="rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="flex flex-nowrap gap-1.5 overflow-x-auto border-b border-[#1F2B42] px-4 py-2 text-xs">
          {(
            [
              ["snippets", t("tools.tab.snippets")],
              ["export", t("tools.tab.export")],
              ["openapi", t("tools.tab.openapi")],
              ["git", t("tools.tab.git")],
            ] as Array<[ToolsTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={tab === id}
              onClick={() => setTab(id)}
              className={`shrink-0 whitespace-nowrap rounded px-2.5 py-1 font-medium ${
                tab === id
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="min-h-0 flex-1 overflow-auto p-4 text-xs">
          {tab === "snippets" && (
            <div className="space-y-5">
              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-semibold text-slate-200">{t("tools.snippetsHeading")}</span>
                  <div className="flex flex-wrap items-center gap-1">
                    {SNIPPET_LANGUAGES.map((lang) => (
                      <button
                        key={lang}
                        type="button"
                        aria-pressed={snippetLang === lang}
                        onClick={() => setSnippetLang(lang)}
                        className={`rounded px-2 py-0.5 uppercase ${
                          snippetLang === lang
                            ? "bg-[#22D3EE] font-semibold text-[#0B1120]"
                            : "bg-[#141E33] text-slate-400 hover:text-slate-200"
                        }`}
                      >
                        {lang}
                      </button>
                    ))}
                    <button
                      type="button"
                      onClick={() => void handleCopySnippet()}
                      className="ml-1 whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-slate-200 hover:bg-[#141E33]"
                    >
                      {copied ? t("common.copied") : t("common.copy")}
                    </button>
                  </div>
                </div>
                <pre
                  data-testid="masked-snippet-output"
                  className="max-h-56 overflow-auto rounded border border-[#1F2B42] bg-[#0B1120] p-3 font-mono text-[13px] text-slate-200"
                >
                  {snippet}
                </pre>
              </div>

              <div className="space-y-2 border-t border-[#1F2B42] pt-4">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-slate-200">
                    {t("tools.quickImportHeading")}
                  </span>
                  <select
                    aria-label="Import format"
                    value={importFormat}
                    onChange={(e) => setImportFormat(e.target.value as ImportFormat)}
                    className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1"
                  >
                    <option value="auto">{t("mig.format.auto")}</option>
                    <option value="postman">{t("mig.format.postman")}</option>
                    <option value="postman_environment">{t("mig.format.postmanEnv")}</option>
                    <option value="insomnia">{t("mig.format.insomnia")}</option>
                    <option value="bruno">{t("mig.format.bruno")}</option>
                    <option value="openapi">{t("mig.format.openapi")}</option>
                    <option value="har">{t("mig.format.har")}</option>
                    <option value="curl">{t("mig.format.curl")}</option>
                  </select>
                </div>
                <textarea
                  aria-label="Import payload"
                  value={importText}
                  onChange={(e) => setImportText(e.target.value)}
                  rows={4}
                  className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[13px]"
                />
                <div className="flex items-center justify-between">
                  <button
                    type="button"
                    onClick={() => void runImportCollection(importFormat, importText)}
                    className="rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1.5 font-medium text-slate-100 hover:border-[#22D3EE]/60"
                  >
                    {t("tools.importBtn")}
                  </button>
                  {lastImportResult && (
                    <span className="text-emerald-300">
                      {t("tools.importedCount", {
                        count: lastImportResult.importedCount,
                        format: lastImportResult.format,
                      })}
                    </span>
                  )}
                </div>
              </div>
            </div>
          )}

          {tab === "export" && (
            <div data-testid="tools-export-panel" className="space-y-4">
              <div className="font-semibold text-slate-200">{t("tools.exportHeading")}</div>
              <div className="space-y-3 rounded border border-[#1F2B42] bg-[#141E33]/40 p-3">
                <label className="flex flex-col gap-1">
                  <span className="text-slate-400">{t("tools.exportFormat")}</span>
                  <select
                    aria-label={t("tools.exportFormat")}
                    data-testid="export-format-select"
                    value={exportFormat}
                    onChange={(e) => setExportFormat(e.target.value as WorkspaceExportFormat)}
                    className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 text-slate-100"
                  >
                    <option value="insomnia_v4">Insomnia v4 JSON</option>
                    <option value="postman_v21">Postman v2.1 JSON</option>
                    <option value="openapi_31">OpenAPI 3.1 YAML</option>
                    <option value="har_12">HAR 1.2 JSON</option>
                  </select>
                </label>

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <label className="flex items-center gap-2 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label={t("tools.exportMaskSecrets")}
                      checked={exportMaskSecrets}
                      onChange={(e) => setExportMaskSecrets(e.target.checked)}
                      className="accent-[#22D3EE]"
                    />
                    <span>{t("tools.exportMaskSecrets")}</span>
                  </label>
                  <button
                    type="button"
                    data-testid="run-export-btn"
                    disabled={exportBusy}
                    onClick={() => void handleGenerateExport()}
                    className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-50"
                  >
                    {t("tools.exportBtn")}
                  </button>
                </div>
              </div>

              {lastWorkspaceExport && (
                <div
                  data-testid="workspace-export-result"
                  className="space-y-2 rounded border border-[#1F2B42] bg-[#0B1120] p-3"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-mono text-[12px] text-emerald-300">
                      {lastWorkspaceExport.filename} —{" "}
                      {t("tools.exportSummary", {
                        reqs: lastWorkspaceExport.requestCount,
                        envs: lastWorkspaceExport.environmentCount,
                        masked: lastWorkspaceExport.maskedSecretCount,
                      })}
                    </span>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => void handleCopyExport()}
                        className="rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-slate-200 hover:border-[#22D3EE]"
                      >
                        {exportCopied ? t("common.copied") : t("common.copy")}
                      </button>
                      <button
                        type="button"
                        data-testid="download-export-btn"
                        onClick={() =>
                          triggerTextDownload(
                            lastWorkspaceExport.filename,
                            lastWorkspaceExport.content,
                            lastWorkspaceExport.format === "openapi_31"
                              ? "application/yaml"
                              : "application/json",
                          )
                        }
                        className="rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-slate-200 hover:border-[#22D3EE]"
                      >
                        {t("common.download")}
                      </button>
                    </div>
                  </div>
                  <pre className="max-h-72 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2.5 font-mono text-[12px] text-slate-200">
                    {lastWorkspaceExport.content}
                  </pre>
                </div>
              )}
            </div>
          )}

          {tab === "openapi" && (
            <div className="space-y-5">
              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-semibold text-slate-200">{t("tools.openApiHeading")}</span>
                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void runOpenApiLint()}
                      className="rounded bg-[#22D3EE] px-3 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300"
                    >
                      {t("tools.lintBtn")}
                    </button>
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  <button
                    type="button"
                    data-testid="oas-to-collection-btn"
                    onClick={async () => {
                      const res = await runGenerateCollectionFromOpenApi(openApiSpec);
                      setOasStatusMsg(t("tools.oasSyncDone", { count: res.requestsCreated }));
                    }}
                    className="rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:border-[#22D3EE]"
                  >
                    {t("tools.oasToCollection")}
                  </button>
                  <button
                    type="button"
                    data-testid="ws-to-oas-btn"
                    onClick={async () => {
                      await runGenerateOpenApiFromWorkspace();
                      setOasStatusMsg(t("tools.wsToOasDone"));
                    }}
                    className="rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:border-[#22D3EE]"
                  >
                    {t("tools.wsToOas")}
                  </button>
                  <button
                    type="button"
                    data-testid="oas-to-mock-btn"
                    onClick={async () => {
                      const routes = await runGenerateMockRoutesFromOpenApi(openApiSpec);
                      setOasStatusMsg(t("tools.oasMockDone", { count: routes.length }));
                    }}
                    className="rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:border-[#22D3EE]"
                  >
                    {t("tools.oasToMock")}
                  </button>
                </div>
                {oasStatusMsg && (
                  <div
                    data-testid="openapi-sync-status"
                    className="font-mono text-[12px] text-emerald-300"
                  >
                    {oasStatusMsg}
                  </div>
                )}
                <textarea
                  aria-label="OpenAPI YAML specification"
                  value={openApiSpec}
                  onChange={(e) => setOpenApiSpec(e.target.value)}
                  rows={8}
                  className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[13px]"
                />
                {openApiIssues.length > 0 && (
                  <div className="space-y-1">
                    {openApiIssues.map((issue, idx) => (
                      <div
                        key={`${issue.rule}-${idx}`}
                        className={`rounded border px-2.5 py-1.5 font-mono text-[13px] ${
                          issue.severity === "error"
                            ? "border-rose-900 bg-rose-950/40 text-rose-200"
                            : issue.severity === "warning"
                              ? "border-amber-900 bg-amber-950/40 text-amber-200"
                              : "border-emerald-900 bg-emerald-950/40 text-emerald-200"
                        }`}
                      >
                        [{issue.severity.toUpperCase()}] {issue.path} ({issue.rule}):{" "}
                        {issue.message}
                      </div>
                    ))}
                  </div>
                )}
              </div>

              <div className="space-y-2 border-t border-[#1F2B42] pt-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="font-semibold text-slate-200">{t("tools.mockHeading")}</div>
                    <div className="font-mono text-[13px] text-slate-400">
                      {mockServer.running
                        ? t("tools.mockRunning", {
                            addr: mockServer.listenAddr,
                            hits: mockServer.hitCount,
                          })
                        : t("tools.mockStopped", { hits: mockServer.hitCount })}
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <input
                      type="number"
                      aria-label="Mock server port"
                      value={mockPort}
                      onChange={(e) => setMockPort(Number(e.target.value) || 4010)}
                      className="radome-input w-20 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => void toggleMockServer(mockPort)}
                      className={`whitespace-nowrap rounded px-3 py-1.5 font-medium text-white ${
                        mockServer.running
                          ? "bg-rose-600 hover:bg-rose-500"
                          : "bg-emerald-600 hover:bg-emerald-500"
                      }`}
                    >
                      {mockServer.running ? t("tools.mockStop") : t("tools.mockStart")}
                    </button>
                  </div>
                </div>
                <div className="space-y-1.5">
                  {mockServer.routes.map((route) => (
                    <div
                      key={route.id}
                      className="flex items-center gap-2 rounded border border-[#1F2B42] bg-[#141E33]/50 p-2 font-mono text-[13px]"
                    >
                      <span className="w-16 font-semibold text-[#22D3EE]">{route.method}</span>
                      <span className="min-w-0 flex-1 truncate text-slate-200">{route.path}</span>
                      <span className="text-emerald-400">{route.status}</span>
                      <input
                        type="number"
                        aria-label={`Latency ms for ${route.path}`}
                        value={route.latencyMs}
                        onChange={(e) =>
                          setMockRoutes(
                            mockServer.routes.map((r) =>
                              r.id === route.id
                                ? { ...r, latencyMs: Number(e.target.value) || 0 }
                                : r,
                            ),
                          )
                        }
                        className="radome-input w-16 rounded border border-[#1F2B42] bg-[#0B1120] px-1.5 py-0.5 text-right"
                      />
                      <span className="text-slate-500">ms</span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}

          {tab === "git" && (
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <div className="font-mono text-slate-200">
                  {t("tools.gitBranch")}{" "}
                  <span className="text-[#22D3EE]">{gitStatus?.branch ?? "..."}</span>
                </div>
                <button
                  type="button"
                  onClick={() => void refreshGitStatus()}
                  className="rounded border border-[#1F2B42] px-2.5 py-1 text-slate-200 hover:bg-[#141E33]"
                >
                  {t("tools.gitRefresh")}
                </button>
              </div>
              {gitStatus?.files.map((f) => (
                <div
                  key={f.path}
                  className="rounded border border-[#1F2B42] bg-[#141E33]/50 p-2.5 font-mono text-[13px]"
                >
                  <div className="mb-1 flex items-center gap-2">
                    <span className="rounded bg-[#0B1120] px-1.5 py-0.5 text-amber-300">
                      {f.status}
                    </span>
                    <span className="text-slate-100">{f.path}</span>
                  </div>
                  <pre className="overflow-auto rounded bg-[#0B1120] p-2 text-slate-300">
                    {f.diffPreview}
                  </pre>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
