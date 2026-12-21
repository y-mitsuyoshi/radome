import { useEffect, useState } from "react";
import { useI18n } from "../lib/useI18n";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

export function CollectionRunnerDrawer() {
  const {
    runnerDrawerOpen,
    setRunnerDrawerOpen,
    runnerFolderPath,
    setRunnerFolderPath,
    runnerReport,
    runnerBusy,
    runnerError,
    activeEnv,
    environments,
    runCollectionSuite,
  } = useWorkspaceStore();
  const { t } = useI18n();

  const [selectedEnv, setSelectedEnv] = useState(activeEnv);
  const [stopOnError, setStopOnError] = useState(false);

  useEffect(() => {
    setSelectedEnv(activeEnv);
  }, [activeEnv]);

  useEffect(() => {
    if (!runnerDrawerOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setRunnerDrawerOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [runnerDrawerOpen, setRunnerDrawerOpen]);

  if (!runnerDrawerOpen) {
    return null;
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("runner.aria")}
      className="fixed inset-0 z-40 flex justify-end bg-[#0B1120]/70"
      onClick={() => setRunnerDrawerOpen(false)}
    >
      <div
        className="radome-surface-panel flex h-full w-full max-w-2xl flex-col border-l border-[#1F2B42] bg-[#0F1626] text-slate-100 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2B42] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">{t("runner.title")}</h2>
            <p className="text-[13px] text-slate-400">{t("runner.subtitle")}</p>
          </div>
          <button
            type="button"
            onClick={() => setRunnerDrawerOpen(false)}
            className="rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-auto p-4 text-xs">
          <div className="grid grid-cols-1 gap-2 rounded border border-[#1F2B42] bg-[#141E33]/50 p-3 sm:grid-cols-3">
            <label className="flex flex-col gap-1 sm:col-span-2">
              <span className="text-[13px] text-slate-400">{t("runner.folderPath")}</span>
              <input
                type="text"
                aria-label="Runner folder path"
                value={runnerFolderPath}
                onChange={(e) => setRunnerFolderPath(e.target.value)}
                placeholder="collections/users"
                className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs text-slate-100"
              />
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[13px] text-slate-400">{t("runner.environment")}</span>
              <select
                aria-label="Runner environment"
                value={selectedEnv}
                onChange={(e) => setSelectedEnv(e.target.value)}
                className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-xs text-slate-100"
              >
                {environments.map((env) => (
                  <option key={env.name} value={env.name}>
                    {env.name}
                    {env.isProduction ? ` (${t("prod.badge")})` : ""}
                  </option>
                ))}
              </select>
            </label>
            <div className="flex items-center justify-between pt-1 sm:col-span-3">
              <label className="flex items-center gap-2 text-slate-300">
                <input
                  type="checkbox"
                  checked={stopOnError}
                  onChange={(e) => setStopOnError(e.target.checked)}
                  className="accent-[#22D3EE]"
                />
                <span>{t("runner.stopOnError")}</span>
              </label>
              <button
                type="button"
                disabled={runnerBusy}
                onClick={() => void runCollectionSuite(runnerFolderPath, selectedEnv, stopOnError)}
                className="whitespace-nowrap rounded bg-[#22D3EE] px-4 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
              >
                {runnerBusy ? t("runner.running") : t("runner.runBtn")}
              </button>
            </div>
          </div>

          {runnerError && (
            <div
              role="alert"
              className="rounded border border-rose-800 bg-rose-950/60 p-3 text-rose-200"
            >
              {runnerError}
            </div>
          )}

          {runnerReport && (
            <div data-testid="collection-run-report" className="space-y-3">
              <div className="grid grid-cols-4 gap-2">
                <div className="rounded border border-[#1F2B42] bg-[#0B1120] p-2.5 text-center">
                  <div className="font-mono text-base font-semibold text-slate-100">
                    {runnerReport.total}
                  </div>
                  <div className="text-[12px] text-slate-400">{t("runner.stat.total")}</div>
                </div>
                <div className="rounded border border-emerald-900/70 bg-emerald-950/30 p-2.5 text-center">
                  <div className="font-mono text-base font-semibold text-emerald-300">
                    {runnerReport.passed}
                  </div>
                  <div className="text-[12px] text-emerald-400/80">{t("runner.stat.passed")}</div>
                </div>
                <div className="rounded border border-rose-900/70 bg-rose-950/30 p-2.5 text-center">
                  <div className="font-mono text-base font-semibold text-rose-300">
                    {runnerReport.failed}
                  </div>
                  <div className="text-[12px] text-rose-400/80">{t("runner.stat.failed")}</div>
                </div>
                <div className="rounded border border-[#1F2B42] bg-[#0B1120] p-2.5 text-center">
                  <div className="font-mono text-base font-semibold text-slate-100">
                    {runnerReport.totalDurationMs.toFixed(0)}ms
                  </div>
                  <div className="text-[12px] text-slate-400">{t("runner.stat.duration")}</div>
                </div>
              </div>

              <div className="space-y-2">
                {runnerReport.cases.map((c) => (
                  <div
                    key={`${c.id}-${c.relativePath}`}
                    className={`rounded border p-3 font-mono text-[13px] ${
                      c.passed
                        ? "border-emerald-900/60 bg-emerald-950/20"
                        : "border-rose-900/70 bg-rose-950/25"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-2">
                        <span
                          className={`rounded px-1.5 py-0.5 text-[12px] font-bold ${
                            c.passed
                              ? "bg-emerald-900/70 text-emerald-200"
                              : "bg-rose-900/70 text-rose-200"
                          }`}
                        >
                          {c.passed ? t("runner.pass") : t("runner.fail")}
                        </span>
                        <span className="font-semibold text-[#22D3EE]">{c.method}</span>
                        <span className="text-slate-100">{c.name}</span>
                      </div>
                      <div className="flex items-center gap-2 text-slate-400">
                        {c.status !== null && <span>HTTP {c.status}</span>}
                        <span>{c.durationMs.toFixed(1)} ms</span>
                      </div>
                    </div>
                    <div className="mt-1 truncate text-slate-400">{c.url}</div>
                    {c.failures.length > 0 && (
                      <div className="mt-1.5 space-y-0.5 text-rose-300">
                        {c.failures.map((f, idx) => (
                          <div key={idx}>• {f}</div>
                        ))}
                      </div>
                    )}
                    {c.logs.length > 0 && (
                      <div className="mt-1.5 space-y-0.5 text-slate-300">
                        {c.logs.map((log, idx) => (
                          <div key={idx}>{log}</div>
                        ))}
                      </div>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
