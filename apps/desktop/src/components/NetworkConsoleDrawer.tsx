import { useState } from "react";
import { useI18n } from "../lib/useI18n";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

export function NetworkConsoleDrawer() {
  const { networkConsoleOpen, setNetworkConsoleOpen } = useWorkspaceStore();
  const { response, scriptReports, method, url } = useRadomeStore();
  const { t } = useI18n();
  const [tab, setTab] = useState<"wire" | "scripts">("wire");

  const sentHeaders = response?.sentHeaders ?? [];
  const redirectHops = response?.redirectHops ?? [];
  const totalScriptLogs = scriptReports.reduce(
    (sum, rep) => sum + rep.logs.length + (rep.error ? 1 : 0),
    0,
  );

  return (
    <footer
      aria-label={t("console.aria")}
      data-testid="network-console-bar"
      className="radome-surface-panel shrink-0 border-t border-[#1F2B42] bg-[#0F1626] text-xs text-slate-300"
    >
      <div className="flex items-center justify-between gap-2 px-3 py-1">
        <button
          type="button"
          data-testid="network-console-toggle"
          aria-expanded={networkConsoleOpen}
          onClick={() => setNetworkConsoleOpen(!networkConsoleOpen)}
          className="flex items-center gap-2 rounded px-1.5 py-0.5 font-mono text-[12px] text-slate-200 hover:bg-[#141E33]"
        >
          <span>{networkConsoleOpen ? "▾" : "▸"}</span>
          <span className="font-semibold">{t("console.toggle")}</span>
          {redirectHops.length > 0 && (
            <span className="rounded bg-amber-950/70 px-1.5 py-0.2 text-[11px] text-amber-300">
              {redirectHops.length} hop
            </span>
          )}
          {totalScriptLogs > 0 && (
            <span className="rounded bg-[#141E33] px-1.5 py-0.2 text-[11px] text-[#22D3EE]">
              {totalScriptLogs} log
            </span>
          )}
        </button>

        <div className="flex min-w-0 items-center gap-3 truncate font-mono text-[12px] text-slate-400">
          {response ? (
            <>
              <span className={response.status < 400 ? "text-emerald-400" : "text-rose-400"}>
                {method} {response.status}
              </span>
              <span className="truncate">{response.finalUrl}</span>
              <span className="shrink-0">{response.timing.total_ms.toFixed(1)} ms</span>
            </>
          ) : (
            <span className="truncate">{url || "—"}</span>
          )}
        </div>
      </div>

      {networkConsoleOpen && (
        <div
          data-testid="network-console-panel"
          className="flex h-48 flex-col border-t border-[#1F2B42] bg-[#0B1120]"
        >
          <div className="flex items-center gap-1 border-b border-[#1F2B42] bg-[#0F1626] px-3 py-1">
            <button
              type="button"
              aria-pressed={tab === "wire"}
              onClick={() => setTab("wire")}
              className={`rounded px-2 py-0.5 text-[12px] font-medium ${
                tab === "wire"
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {t("console.tab.wire", { count: sentHeaders.length + redirectHops.length })}
            </button>
            <button
              type="button"
              aria-pressed={tab === "scripts"}
              onClick={() => setTab("scripts")}
              className={`rounded px-2 py-0.5 text-[12px] font-medium ${
                tab === "scripts"
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {t("console.tab.scripts", { count: totalScriptLogs })}
            </button>
          </div>

          <div className="min-h-0 flex-1 overflow-auto p-2.5 font-mono text-[12px]">
            {tab === "wire" ? (
              !response ? (
                <div className="text-slate-500">{t("console.noWire")}</div>
              ) : (
                <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                  <div>
                    <div className="mb-1 font-semibold text-slate-300">
                      {t("console.sentHeaders")}
                    </div>
                    {sentHeaders.length === 0 ? (
                      <div className="text-slate-500">—</div>
                    ) : (
                      <div className="space-y-0.5">
                        {sentHeaders.map(([k, v], i) => (
                          <div key={`${k}-${i}`} className="flex gap-2">
                            <span className="shrink-0 text-[#22D3EE]">{k}:</span>
                            <span className="break-all text-slate-300">{v}</span>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                  <div>
                    <div className="mb-1 font-semibold text-slate-300">
                      {t("console.redirectHops", { count: redirectHops.length })}
                    </div>
                    {redirectHops.length === 0 ? (
                      <div className="text-slate-500">{t("console.noHops")}</div>
                    ) : (
                      <div className="space-y-1.5">
                        {redirectHops.map((hop, idx) => (
                          <div
                            key={idx}
                            data-testid="console-redirect-hop"
                            className="rounded border border-[#1F2B42] bg-[#0F1626] p-1.5"
                          >
                            <div className="flex items-center gap-1.5">
                              <span className="rounded bg-amber-950/70 px-1.5 py-0.2 text-amber-300">
                                {hop.status}
                              </span>
                              <span className="break-all text-slate-200">
                                {hop.fromUrl} → {hop.toUrl}
                              </span>
                            </div>
                            {hop.strippedHeaders.length > 0 && (
                              <div className="mt-1 text-rose-300">
                                {t("console.strippedHeaders", {
                                  headers: hop.strippedHeaders.join(", "),
                                })}
                              </div>
                            )}
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              )
            ) : scriptReports.length === 0 ? (
              <div className="text-slate-500">{t("console.noLogs")}</div>
            ) : (
              <div className="space-y-1.5">
                {scriptReports.map((rep, idx) => (
                  <div
                    key={`${rep.phase}-${idx}`}
                    className="rounded border border-[#1F2B42] bg-[#0F1626] p-1.5"
                  >
                    <div className="text-slate-400">
                      [{rep.phase}] {rep.durationMs.toFixed(1)} ms
                    </div>
                    {rep.logs.map((line, li) => (
                      <div key={li} className="text-slate-200">
                        {line}
                      </div>
                    ))}
                    {rep.error && <div className="text-rose-300">{rep.error}</div>}
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      )}
    </footer>
  );
}
