import { useEffect, useState } from "react";
import { triggerTextDownload } from "../lib/responseUtils";
import { pickWorkspaceDirectory } from "../lib/tauri";
import { useI18n } from "../lib/useI18n";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { TranslationKey } from "../lib/i18n";
import type {
  WorkspaceAiPolicy,
  WorkspaceExportFormat,
  WorkspaceTemplateKind,
} from "../lib/types";

type ModalTab = "config" | "create" | "open" | "list";

const TEMPLATES: Array<{
  id: WorkspaceTemplateKind;
  labelKey: TranslationKey;
  descKey: TranslationKey;
}> = [
  { id: "empty", labelKey: "wsModal.tpl.empty.label", descKey: "wsModal.tpl.empty.desc" },
  { id: "rest", labelKey: "wsModal.tpl.rest.label", descKey: "wsModal.tpl.rest.desc" },
  { id: "graphql", labelKey: "wsModal.tpl.graphql.label", descKey: "wsModal.tpl.graphql.desc" },
  { id: "sandbox", labelKey: "wsModal.tpl.sandbox.label", descKey: "wsModal.tpl.sandbox.desc" },
];

function normalizePath(path: string): string {
  const trimmed = path.trim();
  const stripped = trimmed.replace(/[\\/]+$/, "");
  return stripped === "" ? trimmed : stripped;
}

export function WorkspaceManagerModal() {
  const {
    workspace,
    workspaces,
    workspaceListError,
    workspaceManagerOpen,
    setWorkspaceManagerOpen,
    updateActiveWorkspaceConfig,
    initWorkspace,
    openWorkspace,
    switchWorkspace,
    removeWorkspace,
    refreshWorkspaces,
    runExportWorkspace,
  } = useWorkspaceStore();
  const { t } = useI18n();

  const [tab, setTab] = useState<ModalTab>("config");
  const [nameDraft, setNameDraft] = useState(workspace.name);
  const [descDraft, setDescDraft] = useState(workspace.description ?? "");
  const [policyDraft, setPolicyDraft] = useState<WorkspaceAiPolicy>(workspace.ai_policy);
  const [createPath, setCreatePath] = useState("");
  const [createName, setCreateName] = useState("");
  const [template, setTemplate] = useState<WorkspaceTemplateKind>("rest");
  const [openPath, setOpenPath] = useState("");
  const [exportFormat, setExportFormat] = useState<WorkspaceExportFormat>("insomnia_v4");
  const [busy, setBusy] = useState(false);
  const [statusMsg, setStatusMsg] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    if (!workspaceManagerOpen) return;
    setNameDraft(workspace.name);
    setDescDraft(workspace.description ?? "");
    setPolicyDraft(workspace.ai_policy);
    setStatusMsg(null);
    setErrorMsg(null);
    void refreshWorkspaces();
  }, [workspaceManagerOpen, workspace.id, workspace.path, refreshWorkspaces]);

  useEffect(() => {
    if (!workspaceManagerOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setWorkspaceManagerOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [workspaceManagerOpen, setWorkspaceManagerOpen]);

  if (!workspaceManagerOpen) {
    return null;
  }

  const handleSaveConfig = async () => {
    setBusy(true);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      await updateActiveWorkspaceConfig({
        name: nameDraft.trim() || workspace.name,
        description: descDraft,
        aiPolicy: policyDraft,
      });
      setStatusMsg(t("wsModal.savedConfig"));
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleCreate = async () => {
    const cleanPath = createPath.trim();
    if (!cleanPath) return;
    setBusy(true);
    setErrorMsg(null);
    try {
      await initWorkspace(cleanPath, createName.trim(), template);
      setCreatePath("");
      setCreateName("");
      setWorkspaceManagerOpen(false);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleOpen = async () => {
    const cleanPath = openPath.trim();
    if (!cleanPath) return;
    setBusy(true);
    setErrorMsg(null);
    try {
      await openWorkspace(cleanPath);
      setOpenPath("");
      setWorkspaceManagerOpen(false);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleExportInline = async () => {
    setBusy(true);
    setErrorMsg(null);
    setStatusMsg(null);
    try {
      const exported = await runExportWorkspace(exportFormat, true);
      triggerTextDownload(
        exported.filename,
        exported.content,
        exported.format === "openapi_31" ? "application/yaml" : "application/json",
      );
      setStatusMsg(
        `${exported.filename} — ${t("tools.exportSummary", {
          reqs: exported.requestCount,
          envs: exported.environmentCount,
          masked: exported.maskedSecretCount,
        })}`,
      );
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleBrowse = async (setter: (p: string) => void) => {
    const picked = await pickWorkspaceDirectory();
    if (picked) setter(picked);
  };

  const handleRemoveEntry = async (path: string) => {
    setBusy(true);
    setErrorMsg(null);
    try {
      await removeWorkspace(path);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("wsModal.aria")}
      data-testid="workspace-manager-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/75 p-4"
      onClick={() => setWorkspaceManagerOpen(false)}
    >
      <div
        className="radome-surface-panel flex w-full max-w-xl flex-col overflow-hidden rounded-lg border border-[#1F2B42] bg-[#0F1626] text-xs text-slate-100 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2B42] px-4 py-3">
          <h2 className="text-sm font-semibold text-slate-100">{t("wsModal.title")}</h2>
          <button
            type="button"
            onClick={() => setWorkspaceManagerOpen(false)}
            className="rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="flex flex-nowrap gap-1 overflow-x-auto border-b border-[#1F2B42] px-4 py-2">
          {(
            [
              ["config", t("wsModal.tab.config")],
              ["create", t("wsModal.tab.create")],
              ["open", t("wsModal.tab.open")],
              ["list", t("wsModal.tab.list", { count: workspaces.length })],
            ] as Array<[ModalTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={tab === id}
              onClick={() => {
                setTab(id);
                setErrorMsg(null);
                setStatusMsg(null);
              }}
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

        <div className="max-h-[70vh] space-y-3 overflow-auto p-4">
          {(errorMsg ?? workspaceListError) && (
            <div role="alert" className="rounded border border-rose-800 bg-rose-950/60 p-2 text-rose-200">
              {errorMsg ?? workspaceListError}
            </div>
          )}
          {statusMsg && (
            <div role="status" className="rounded border border-emerald-800 bg-emerald-950/40 p-2 font-mono text-emerald-300">
              {statusMsg}
            </div>
          )}

          {tab === "config" && (
            <div className="space-y-3">
              <div className="rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-[12px] text-slate-400">
                {workspace.path}
              </div>
              <label className="flex flex-col gap-1">
                <span className="text-slate-400">{t("sidebar.workspaceName")}</span>
                <input
                  type="text"
                  aria-label="Active workspace name"
                  value={nameDraft}
                  onChange={(e) => setNameDraft(e.target.value)}
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 text-slate-100"
                />
              </label>
              <label className="flex flex-col gap-1">
                <span className="text-slate-400">{t("wsModal.description")}</span>
                <textarea
                  aria-label="Workspace description"
                  rows={2}
                  value={descDraft}
                  onChange={(e) => setDescDraft(e.target.value)}
                  placeholder={t("wsModal.descriptionPlaceholder")}
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] p-2 text-slate-100"
                />
              </label>
              <label className="flex flex-col gap-1">
                <span className="text-slate-400">{t("wsModal.aiPolicy")}</span>
                <select
                  aria-label="Active workspace AI policy"
                  value={policyDraft}
                  onChange={(e) => setPolicyDraft(e.target.value as WorkspaceAiPolicy)}
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-slate-100"
                >
                  <option value="disabled">disabled</option>
                  <option value="local_only">local_only</option>
                  <option value="cloud_allowed">cloud_allowed</option>
                </select>
              </label>
              <div className="flex justify-end">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleSaveConfig()}
                  className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-50"
                >
                  {t("wsModal.saveConfig")}
                </button>
              </div>

              <div className="space-y-2 border-t border-[#1F2B42] pt-3">
                <div className="font-medium text-slate-300">{t("tools.exportHeading")}</div>
                <div className="flex flex-wrap items-center gap-2">
                  <select
                    aria-label={t("tools.exportFormat")}
                    data-testid="ws-modal-export-format"
                    value={exportFormat}
                    onChange={(e) => setExportFormat(e.target.value as WorkspaceExportFormat)}
                    className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 text-slate-100"
                  >
                    <option value="insomnia_v4">Insomnia v4 JSON</option>
                    <option value="postman_v21">Postman v2.1 JSON</option>
                    <option value="openapi_31">OpenAPI 3.1 YAML</option>
                    <option value="har_12">HAR 1.2 JSON</option>
                  </select>
                  <button
                    type="button"
                    data-testid="ws-modal-export-btn"
                    disabled={busy}
                    onClick={() => void handleExportInline()}
                    className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1.5 font-medium text-[#22D3EE] hover:border-[#22D3EE] disabled:opacity-50"
                  >
                    {t("tools.exportBtn")}
                  </button>
                </div>
              </div>
            </div>
          )}

          {tab === "create" && (
            <div className="space-y-3">
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  aria-label="New workspace path"
                  value={createPath}
                  onChange={(e) => setCreatePath(e.target.value)}
                  placeholder="/path/to/new-workspace"
                  className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-slate-100"
                />
                <button
                  type="button"
                  onClick={() => void handleBrowse(setCreatePath)}
                  className="shrink-0 rounded border border-[#1F2B42] px-2.5 py-1.5 text-slate-300 hover:bg-[#141E33]"
                >
                  {t("sidebar.browse")}
                </button>
              </div>
              <input
                type="text"
                aria-label="New workspace display name"
                value={createName}
                onChange={(e) => setCreateName(e.target.value)}
                placeholder={t("sidebar.workspaceNamePlaceholder")}
                className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 text-slate-100"
              />
              <div className="space-y-1.5">
                <div className="font-medium text-slate-300">{t("wsModal.templateHeading")}</div>
                <div className="grid grid-cols-2 gap-2">
                  {TEMPLATES.map((tpl) => (
                    <button
                      key={tpl.id}
                      type="button"
                      data-testid={`ws-template-${tpl.id}`}
                      aria-pressed={template === tpl.id}
                      onClick={() => setTemplate(tpl.id)}
                      className={`rounded border p-2 text-left transition-colors ${
                        template === tpl.id
                          ? "border-[#22D3EE] bg-[#141E33] text-white"
                          : "border-[#1F2B42] bg-[#0B1120] text-slate-300 hover:bg-[#141E33]"
                      }`}
                    >
                      <div className="font-semibold">{t(tpl.labelKey)}</div>
                      <div className="mt-0.5 text-[12px] text-slate-400">{t(tpl.descKey)}</div>
                    </button>
                  ))}
                </div>
              </div>
              <div className="flex justify-end">
                <button
                  type="button"
                  disabled={!createPath.trim() || busy}
                  onClick={() => void handleCreate()}
                  className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-50"
                >
                  {t("sidebar.initialize")}
                </button>
              </div>
            </div>
          )}

          {tab === "open" && (
            <div className="space-y-3">
              <div className="flex items-center gap-1.5">
                <input
                  type="text"
                  aria-label="Open workspace folder path"
                  value={openPath}
                  onChange={(e) => setOpenPath(e.target.value)}
                  placeholder="/path/to/existing-workspace"
                  className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-slate-100"
                />
                <button
                  type="button"
                  onClick={() => void handleBrowse(setOpenPath)}
                  className="shrink-0 rounded border border-[#1F2B42] px-2.5 py-1.5 text-slate-300 hover:bg-[#141E33]"
                >
                  {t("sidebar.browse")}
                </button>
              </div>
              <div className="flex justify-end">
                <button
                  type="button"
                  disabled={!openPath.trim() || busy}
                  onClick={() => void handleOpen()}
                  className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-50"
                >
                  {t("common.open")}
                </button>
              </div>
            </div>
          )}

          {tab === "list" && (
            <div className="space-y-1.5">
              {workspaces.length === 0 ? (
                <div className="py-4 text-center text-slate-500">{t("sidebar.workspaceEmpty")}</div>
              ) : (
                workspaces.map((entry) => {
                  const active = normalizePath(entry.path) === normalizePath(workspace.path ?? "");
                  return (
                    <div
                      key={entry.path}
                      className="flex items-center justify-between gap-2 rounded border border-[#1F2B42] bg-[#141E33]/50 px-3 py-2"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-1.5">
                          <span className="truncate font-medium text-slate-100">{entry.name}</span>
                          {active && (
                            <span className="rounded bg-emerald-950/70 px-1.5 py-0.5 text-[11px] font-semibold text-emerald-300">
                              {t("sidebar.workspaceActive")}
                            </span>
                          )}
                          {!entry.available && (
                            <span className="rounded bg-amber-950/70 px-1.5 py-0.5 text-[11px] font-semibold text-amber-300">
                              {t("sidebar.workspaceUnavailable")}
                            </span>
                          )}
                        </div>
                        <div className="truncate font-mono text-[12px] text-slate-400">
                          {entry.path}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1">
                        {!active && (
                          <button
                            type="button"
                            disabled={busy || !entry.available}
                            onClick={async () => {
                              setBusy(true);
                              setErrorMsg(null);
                              try {
                                await switchWorkspace(entry.path);
                                setWorkspaceManagerOpen(false);
                              } catch (err) {
                                setErrorMsg(err instanceof Error ? err.message : String(err));
                              } finally {
                                setBusy(false);
                              }
                            }}
                            className="rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-slate-200 hover:border-[#22D3EE]"
                          >
                            {t("common.open")}
                          </button>
                        )}
                        <button
                          type="button"
                          disabled={active || busy}
                          onClick={() => void handleRemoveEntry(entry.path)}
                          className="rounded px-2 py-1 text-rose-300 hover:bg-rose-950/60 disabled:opacity-40"
                        >
                          {t("common.remove")}
                        </button>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
