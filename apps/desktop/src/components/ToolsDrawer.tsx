import { useEffect, useMemo, useState } from "react";
import { generateMaskedSnippet } from "../lib/responseUtils";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { ImportFormat, SnippetLanguage } from "../lib/types";

type ToolsTab = "snippets" | "openapi" | "git";

export function ToolsDrawer() {
  const {
    toolsDrawerOpen,
    setToolsDrawerOpen,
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
      className="fixed inset-0 z-40 flex justify-end bg-black/60"
      onClick={() => setToolsDrawerOpen(false)}
    >
      <div
        className="flex h-full w-full max-w-2xl flex-col border-l border-zinc-800 bg-zinc-950 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">Radome Developer Tools</h2>
            <p className="text-[11px] text-zinc-400">
              Import/Export, Masked Snippets, OpenAPI 3.1 Linter, Embedded Mock Server & Git Diff
            </p>
          </div>
          <button
            type="button"
            onClick={() => setToolsDrawerOpen(false)}
            className="rounded px-2 py-1 text-xs text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
          >
            Close
          </button>
        </div>

        <div className="flex gap-2 border-b border-zinc-800 px-4 py-2 text-xs">
          {(
            [
              ["snippets", "Import & Masked Snippets"],
              ["openapi", "OpenAPI & Mock Server"],
              ["git", "In-App Git Status"],
            ] as Array<[ToolsTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={tab === id}
              onClick={() => setTab(id)}
              className={`rounded px-2.5 py-1 ${
                tab === id ? "bg-zinc-800 text-white" : "text-zinc-400 hover:text-zinc-200"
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
                  <span className="font-semibold text-zinc-200">
                    Masked Code Snippet (Secrets Redacted)
                  </span>
                  <div className="flex items-center gap-1">
                    {(["curl", "rust", "go", "typescript", "python"] as SnippetLanguage[]).map(
                      (lang) => (
                        <button
                          key={lang}
                          type="button"
                          aria-pressed={snippetLang === lang}
                          onClick={() => setSnippetLang(lang)}
                          className={`rounded px-2 py-0.5 uppercase ${
                            snippetLang === lang
                              ? "bg-indigo-600 text-white"
                              : "bg-zinc-900 text-zinc-400 hover:text-zinc-200"
                          }`}
                        >
                          {lang}
                        </button>
                      ),
                    )}
                    <button
                      type="button"
                      onClick={() => void handleCopySnippet()}
                      className="ml-1 rounded border border-zinc-700 px-2 py-0.5 text-zinc-200 hover:bg-zinc-800"
                    >
                      {copied ? "Copied" : "Copy"}
                    </button>
                  </div>
                </div>
                <pre className="max-h-52 overflow-auto rounded border border-zinc-800 bg-zinc-900 p-3 font-mono text-[11px] text-zinc-200">
                  {snippet}
                </pre>
              </div>

              <div className="space-y-2 border-t border-zinc-800 pt-4">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-zinc-200">Import Collection / Spec</span>
                  <select
                    aria-label="Import format"
                    value={importFormat}
                    onChange={(e) => setImportFormat(e.target.value as ImportFormat)}
                    className="rounded border border-zinc-700 bg-zinc-900 px-2 py-1"
                  >
                    <option value="postman">Postman v2.1</option>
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
                  rows={5}
                  className="w-full rounded border border-zinc-800 bg-zinc-900 p-2 font-mono text-[11px]"
                />
                <div className="flex items-center justify-between">
                  <button
                    type="button"
                    onClick={() => void runImportCollection(importFormat, importText)}
                    className="rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500"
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
                <p
                  data-testid="third-party-trademark-disclaimer"
                  className="text-[11px] leading-relaxed text-zinc-400"
                >
                  Import formats are supported for factual interoperability only. Third-party names
                  are trademarks of their respective owners. Radome is not affiliated with or
                  endorsed by them.
                </p>
              </div>
            </div>
          )}

          {tab === "openapi" && (
            <div className="space-y-5">
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-zinc-200">OpenAPI 3.0/3.1 Linter</span>
                  <button
                    type="button"
                    onClick={() => void runOpenApiLint()}
                    className="rounded bg-indigo-600 px-3 py-1 font-medium text-white hover:bg-indigo-500"
                  >
                    Lint Spec
                  </button>
                </div>
                <textarea
                  aria-label="OpenAPI YAML specification"
                  value={openApiSpec}
                  onChange={(e) => setOpenApiSpec(e.target.value)}
                  rows={8}
                  className="w-full rounded border border-zinc-800 bg-zinc-900 p-2 font-mono text-[11px]"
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

              <div className="space-y-2 border-t border-zinc-800 pt-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="font-semibold text-zinc-200">
                      Embedded Axum Mock Server
                    </div>
                    <div className="font-mono text-[11px] text-zinc-400">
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
                      className="w-20 rounded border border-zinc-700 bg-zinc-900 px-2 py-1 font-mono"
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
                      className="flex items-center gap-2 rounded border border-zinc-800 bg-zinc-900/60 p-2 font-mono text-[11px]"
                    >
                      <span className="w-12 font-semibold text-indigo-300">{route.method}</span>
                      <span className="min-w-0 flex-1 truncate text-zinc-200">{route.path}</span>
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
                        className="w-16 rounded border border-zinc-800 bg-zinc-950 px-1.5 py-0.5 text-right"
                      />
                      <span className="text-zinc-500">ms</span>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          )}

          {tab === "git" && (
            <div className="space-y-3">
              <div className="flex items-center justify-between">
                <div className="font-mono text-zinc-200">
                  Branch: <span className="text-indigo-400">{gitStatus?.branch ?? "..."}</span>
                </div>
                <button
                  type="button"
                  onClick={() => void refreshGitStatus()}
                  className="rounded border border-zinc-700 px-2.5 py-1 text-zinc-200 hover:bg-zinc-800"
                >
                  Refresh Status
                </button>
              </div>
              {gitStatus?.files.map((f) => (
                <div
                  key={f.path}
                  className="rounded border border-zinc-800 bg-zinc-900/60 p-2.5 font-mono text-[11px]"
                >
                  <div className="mb-1 flex items-center gap-2">
                    <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-amber-300">
                      {f.status}
                    </span>
                    <span className="text-zinc-100">{f.path}</span>
                  </div>
                  <pre className="overflow-auto rounded bg-zinc-950 p-2 text-zinc-300">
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
