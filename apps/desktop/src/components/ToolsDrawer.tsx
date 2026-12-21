import { useEffect, useMemo, useState } from "react";
import { generateMaskedSnippet } from "../lib/responseUtils";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { ImportFormat, SnippetLanguage } from "../lib/types";

type ToolsTab = "snippets" | "openapi" | "git";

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
    setMigrationModalOpen,
    lastImportResult,
    runImportCollection,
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

  const [tab, setTab] = useState<ToolsTab>("snippets");
  const [snippetLang, setSnippetLang] = useState<SnippetLanguage>("curl");
  const [importFormat, setImportFormat] = useState<ImportFormat>("postman");
  const [importText, setImportText] = useState('{"info":{"name":"Imported Collection"}}');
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

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Developer Tools Drawer"
      className="fixed inset-0 z-40 flex justify-end bg-[#0B1120]/70 backdrop-blur-xs"
      onClick={() => setToolsDrawerOpen(false)}
    >
      <div
        className="flex h-full w-full max-w-2xl flex-col border-l border-[#24324E] bg-[#0F172A] text-slate-100 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#24324E] bg-[#131D33] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">Radome Developer Tools</h2>
            <p className="text-[11px] text-slate-400">
              Masked Snippets (incl. Swift/Kotlin), Insomnia/Postman Migration, OpenAPI 3.1 Linter, Mock Server &amp; Git
            </p>
          </div>
          <button
            type="button"
            onClick={() => setToolsDrawerOpen(false)}
            className="rounded border border-[#24324E] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#1E293B]"
          >
            Close
          </button>
        </div>

        <div className="flex gap-2 border-b border-[#24324E] px-4 py-2 text-xs">
          {(
            [
              ["snippets", "Snippets & Migration"],
              ["openapi", "OpenAPI & Mock Server"],
              ["git", "In-App Git Status"],
            ] as Array<[ToolsTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={tab === id}
              onClick={() => setTab(id)}
              className={`rounded px-2.5 py-1 font-medium ${
                tab === id
                  ? "bg-[#22D3EE]/20 text-[#22D3EE] ring-1 ring-[#22D3EE]/50"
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
                  <span className="font-semibold text-slate-200">
                    Masked Code Snippet (Secrets Redacted)
                  </span>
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
                            : "bg-[#131D33] text-slate-400 hover:text-slate-200"
                        }`}
                      >
                        {lang}
                      </button>
                    ))}
                    <button
                      type="button"
                      onClick={() => void handleCopySnippet()}
                      className="ml-1 rounded border border-[#24324E] px-2 py-0.5 text-slate-200 hover:bg-[#1E293B]"
                    >
                      {copied ? "Copied" : "Copy"}
                    </button>
                  </div>
                </div>
                <pre
                  data-testid="masked-snippet-output"
                  className="max-h-56 overflow-auto rounded border border-[#24324E] bg-[#0B1120] p-3 font-mono text-[11px] text-slate-200"
                >
                  {snippet}
                </pre>
              </div>

              <div className="rounded-lg border border-[#6366F1]/50 bg-[#6366F1]/10 p-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="font-semibold text-indigo-200">
                      1-Click Insomnia &amp; Postman Migration Wizard
                    </div>
                    <div className="text-[11px] text-slate-400">
                      Auto-detect format, translate templates, preserve environments, and vault secrets safely.
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      setToolsDrawerOpen(false);
                      setMigrationModalOpen(true);
                    }}
                    className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                  >
                    Launch Migration Wizard
                  </button>
                </div>
              </div>

              <div className="space-y-2 border-t border-[#24324E] pt-4">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-slate-200">Quick Collection / Spec Import</span>
                  <select
                    aria-label="Import format"
                    value={importFormat}
                    onChange={(e) => setImportFormat(e.target.value as ImportFormat)}
                    className="rounded border border-[#24324E] bg-[#0B1120] px-2 py-1"
                  >
                    <option value="auto">Auto-Detect</option>
                    <option value="postman">Postman v2.1</option>
                    <option value="postman_environment">Postman Environment</option>
                    <option value="insomnia">Insomnia</option>
                    <option value="bruno">Bruno</option>
                    <option value="openapi">OpenAPI 3.0/3.1</option>
                    <option value="har">HAR</option>
                    <option value="curl">cURL</option>
                  </select>
                </div>
                <textarea
                  aria-label="Import payload"
                  value={importText}
                  onChange={(e) => setImportText(e.target.value)}
                  rows={4}
                  className="w-full rounded border border-[#24324E] bg-[#0B1120] p-2 font-mono text-[11px]"
                />
                <div className="flex items-center justify-between">
                  <button
                    type="button"
                    onClick={() => void runImportCollection(importFormat, importText)}
                    className="rounded bg-[#6366F1] px-3 py-1.5 font-medium text-white hover:bg-indigo-500"
                  >
                    Import into Workspace
                  </button>
                  {lastImportResult && (
                    <span className="text-emerald-300">
                      Imported {lastImportResult.importedCount} request(s) from{" "}
                      {lastImportResult.format}
                    </span>
                  )}
                </div>
              </div>
            </div>
          )}

          {tab === "openapi" && (
            <div className="space-y-5">
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-slate-200">OpenAPI 3.0/3.1 Linter</span>
                  <button
                    type="button"
                    onClick={() => void runOpenApiLint()}
                    className="rounded bg-[#22D3EE] px-3 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300"
                  >
                    Lint Spec
                  </button>
                </div>
                <textarea
                  aria-label="OpenAPI YAML specification"
                  value={openApiSpec}
                  onChange={(e) => setOpenApiSpec(e.target.value)}
                  rows={8}
                  className="w-full rounded border border-[#24324E] bg-[#0B1120] p-2 font-mono text-[11px]"
                />
                {openApiIssues.length > 0 && (
                  <div className="space-y-1">
                    {openApiIssues.map((issue, idx) => (
                      <div
                        key={`${issue.rule}-${idx}`}
                        className={`rounded border px-2.5 py-1.5 font-mono text-[11px] ${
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

              <div className="space-y-2 border-t border-[#24324E] pt-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="font-semibold text-slate-200">Embedded Axum Mock Server</div>
                    <div className="font-mono text-[11px] text-slate-400">
                      Status: {mockServer.running ? `RUNNING at ${mockServer.listenAddr}` : "STOPPED"}{" "}
                      | Hits: {mockServer.hitCount}
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <input
                      type="number"
                      aria-label="Mock server port"
                      value={mockPort}
                      onChange={(e) => setMockPort(Number(e.target.value) || 4010)}
                      className="w-20 rounded border border-[#24324E] bg-[#0B1120] px-2 py-1 font-mono"
                    />
                    <button
                      type="button"
                      onClick={() => void toggleMockServer(mockPort)}
                      className={`rounded px-3 py-1.5 font-medium text-white ${
                        mockServer.running
                          ? "bg-rose-600 hover:bg-rose-500"
                          : "bg-emerald-600 hover:bg-emerald-500"
                      }`}
                    >
                      {mockServer.running ? "Stop Server" : "Start Mock Server"}
                    </button>
                  </div>
                </div>
                <div className="space-y-1.5">
                  {mockServer.routes.map((route) => (
                    <div
                      key={route.id}
                      className="flex items-center gap-2 rounded border border-[#24324E] bg-[#131D33]/60 p-2 font-mono text-[11px]"
                    >
                      <span className="w-12 font-semibold text-[#22D3EE]">{route.method}</span>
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
                        className="w-16 rounded border border-[#24324E] bg-[#0B1120] px-1.5 py-0.5 text-right"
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
                  Branch: <span className="text-[#22D3EE]">{gitStatus?.branch ?? "..."}</span>
                </div>
                <button
                  type="button"
                  onClick={() => void refreshGitStatus()}
                  className="rounded border border-[#24324E] px-2.5 py-1 text-slate-200 hover:bg-[#1E293B]"
                >
                  Refresh Status
                </button>
              </div>
              {gitStatus?.files.map((f) => (
                <div
                  key={f.path}
                  className="rounded border border-[#24324E] bg-[#131D33]/60 p-2.5 font-mono text-[11px]"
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
