import { useEffect, useState } from "react";
import { useI18n } from "../lib/useI18n";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { ImportFormat } from "../lib/types";
import type { TranslationKey } from "../lib/i18n";

const FORMAT_OPTIONS: Array<{ value: ImportFormat; key: TranslationKey }> = [
  { value: "auto", key: "mig.format.auto" },
  { value: "insomnia", key: "mig.format.insomnia" },
  { value: "postman", key: "mig.format.postman" },
  { value: "postman_environment", key: "mig.format.postmanEnv" },
  { value: "bruno", key: "mig.format.bruno" },
  { value: "openapi", key: "mig.format.openapi" },
  { value: "har", key: "mig.format.har" },
  { value: "curl", key: "mig.format.curl" },
];

export function MigrationWizardModal() {
  const {
    migrationModalOpen,
    setMigrationModalOpen,
    migrationPreview,
    migrationApplyResult,
    migrationBusy,
    migrationError,
    runPreviewMigration,
    runApplyMigration,
    clearMigrationState,
  } = useWorkspaceStore();
  const { t } = useI18n();

  const [format, setFormat] = useState<ImportFormat>("auto");
  const [rawContent, setRawContent] = useState("");
  const [fileName, setFileName] = useState<string | null>(null);
  const [storeSecretsInVault, setStoreSecretsInVault] = useState(true);
  const [targetFolder, setTargetFolder] = useState("");
  const [dragActive, setDragActive] = useState(false);

  useEffect(() => {
    if (!migrationModalOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setMigrationModalOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [migrationModalOpen, setMigrationModalOpen]);

  if (!migrationModalOpen) {
    return null;
  }

  const handleReadFile = (file: File) => {
    setFileName(file.name);
    const reader = new FileReader();
    reader.onload = () => {
      const text = typeof reader.result === "string" ? reader.result : "";
      setRawContent(text);
      if (text.trim()) {
        void runPreviewMigration(format, text);
      }
    };
    reader.readAsText(file);
  };

  const handleClose = () => {
    setMigrationModalOpen(false);
  };

  const scriptCount = migrationPreview
    ? migrationPreview.requests.filter((r) => r.hasPreScript || r.hasPostScript).length
    : 0;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("mig.aria")}
      data-testid="migration-wizard-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/80 p-4"
      onClick={handleClose}
    >
      <div
        className="radome-surface-panel flex max-h-[90vh] w-full max-w-3xl flex-col overflow-hidden rounded-lg border border-[#1F2B42] bg-[#0F1626] text-slate-100 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2B42] px-5 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">{t("mig.title")}</h2>
            <p className="text-[11px] text-slate-400">{t("mig.subtitle")}</p>
          </div>
          <button
            type="button"
            onClick={handleClose}
            className="rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-auto p-5 text-xs">
          <div
            onDragOver={(e) => {
              e.preventDefault();
              setDragActive(true);
            }}
            onDragLeave={() => setDragActive(false)}
            onDrop={(e) => {
              e.preventDefault();
              setDragActive(false);
              const file = e.dataTransfer.files?.[0];
              if (file) {
                handleReadFile(file);
              }
            }}
            className={`rounded border border-dashed p-4 text-center transition-colors ${
              dragActive
                ? "border-[#22D3EE] bg-[#141E33]"
                : "border-[#1F2B42] bg-[#0B1120]/70 hover:border-[#22D3EE]/50"
            }`}
          >
            <div className="mb-2 text-xs text-slate-300">{t("mig.dropHint")}</div>
            <div className="flex flex-wrap items-center justify-center gap-2">
              <label className="cursor-pointer rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1.5 font-medium text-slate-100 hover:border-[#22D3EE]/60">
                {t("mig.chooseFile")}
                <input
                  type="file"
                  aria-label="Migration export file"
                  accept=".json,.yaml,.yml,.bru,.har,.txt"
                  className="hidden"
                  onChange={(e) => {
                    const file = e.target.files?.[0];
                    if (file) {
                      handleReadFile(file);
                    }
                  }}
                />
              </label>
              <select
                aria-label="Migration source format"
                value={format}
                onChange={(e) => setFormat(e.target.value as ImportFormat)}
                className="radome-input rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1.5 text-xs text-slate-100"
              >
                {FORMAT_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {t(opt.key)}
                  </option>
                ))}
              </select>
              {fileName && (
                <span className="rounded bg-[#141E33] px-2 py-1 font-mono text-[11px] text-slate-300">
                  {fileName}
                </span>
              )}
            </div>
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <label htmlFor="migration-raw-input" className="font-medium text-slate-300">
                {t("mig.pasteLabel")}
              </label>
              <button
                type="button"
                onClick={() => {
                  setRawContent("");
                  setFileName(null);
                  clearMigrationState();
                }}
                className="text-[11px] text-slate-400 hover:text-slate-200"
              >
                {t("common.clear")}
              </button>
            </div>
            <textarea
              id="migration-raw-input"
              aria-label="Migration raw payload"
              value={rawContent}
              onChange={(e) => setRawContent(e.target.value)}
              rows={5}
              placeholder={t("mig.pastePlaceholder")}
              className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] p-2.5 font-mono text-[11px] text-slate-100 placeholder:text-slate-500 focus:border-[#22D3EE] focus:outline-none"
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <input
                type="text"
                aria-label="Migration target folder"
                value={targetFolder}
                onChange={(e) => setTargetFolder(e.target.value)}
                placeholder={t("mig.targetFolderPlaceholder")}
                className="radome-input w-64 rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono text-[11px] text-slate-100 placeholder:text-slate-500"
              />
              <button
                type="button"
                disabled={migrationBusy || !rawContent.trim()}
                onClick={() => void runPreviewMigration(format, rawContent)}
                className="whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-3.5 py-1.5 font-medium text-slate-100 hover:border-[#22D3EE]/60 disabled:opacity-40"
              >
                {migrationBusy ? t("mig.analyzing") : t("mig.analyzeBtn")}
              </button>
            </div>
          </div>

          {migrationError && (
            <div
              role="alert"
              className="rounded border border-rose-800 bg-rose-950/60 p-3 text-rose-200"
            >
              {migrationError}
            </div>
          )}

          {migrationPreview && (
            <div
              data-testid="migration-preview-panel"
              className="space-y-3 rounded border border-[#1F2B42] bg-[#141E33]/50 p-4"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <span className="font-semibold text-slate-100">{t("mig.previewHeading")}</span>
                  <span
                    data-testid="migration-detected-format"
                    className="rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-0.5 font-mono text-[10px] uppercase text-slate-200"
                  >
                    {t("mig.detectedFormat", { format: migrationPreview.detectedFormat })}
                  </span>
                  {migrationPreview.sourceName && (
                    <span className="text-slate-400">{migrationPreview.sourceName}</span>
                  )}
                </div>
              </div>

              <div className="grid grid-cols-2 gap-2 sm:grid-cols-5">
                <div className="rounded border border-[#1F2B42] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-semibold text-slate-100">
                    {migrationPreview.folders.length}
                  </div>
                  <div className="text-[10px] text-slate-400">{t("mig.stat.folders")}</div>
                </div>
                <div className="rounded border border-[#1F2B42] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-semibold text-slate-100">
                    {migrationPreview.requests.length}
                  </div>
                  <div className="text-[10px] text-slate-400">{t("mig.stat.requests")}</div>
                </div>
                <div className="rounded border border-[#1F2B42] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-semibold text-slate-100">
                    {migrationPreview.environments.length}
                  </div>
                  <div className="text-[10px] text-slate-400">{t("mig.stat.environments")}</div>
                </div>
                <div className="rounded border border-[#1F2B42] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-semibold text-slate-100">
                    {scriptCount}
                  </div>
                  <div className="text-[10px] text-slate-400">{t("mig.stat.scripts")}</div>
                </div>
                <div className="rounded border border-[#1F2B42] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-semibold text-amber-300">
                    {migrationPreview.detectedSecrets.length}
                  </div>
                  <div className="text-[10px] text-slate-400">{t("mig.stat.secrets")}</div>
                </div>
              </div>

              {migrationPreview.detectedSecrets.length > 0 && (
                <div className="space-y-2 rounded border border-amber-800/60 bg-amber-950/20 p-3">
                  <div className="font-semibold text-amber-200">{t("mig.secretsHeading")}</div>
                  <div className="space-y-1 font-mono text-[11px]">
                    {migrationPreview.detectedSecrets.map((sec) => (
                      <div
                        key={`${sec.key}-${sec.source}`}
                        className="flex items-center justify-between gap-2 rounded bg-[#0B1120]/80 px-2 py-1"
                      >
                        <span className="text-amber-300">{`{{ secret.${sec.key} }}`}</span>
                        <span className="text-slate-400">{sec.source}</span>
                        <span className="text-slate-300">{sec.maskedPreview}</span>
                      </div>
                    ))}
                  </div>
                  <label className="flex items-center gap-2 pt-1 text-slate-200">
                    <input
                      type="checkbox"
                      aria-label="Store detected secrets in Encrypted Vault"
                      checked={storeSecretsInVault}
                      onChange={(e) => setStoreSecretsInVault(e.target.checked)}
                      className="accent-[#22D3EE]"
                    />
                    <span>{t("mig.storeInVault")}</span>
                  </label>
                </div>
              )}

              {migrationPreview.requests.length > 0 && (
                <div className="max-h-36 space-y-1 overflow-auto rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[11px]">
                  {migrationPreview.requests.slice(0, 15).map((req, idx) => (
                    <div key={`${req.name}-${idx}`} className="flex items-center gap-2">
                      <span className="w-12 shrink-0 font-semibold text-[#22D3EE]">
                        {req.method}
                      </span>
                      <span className="truncate text-slate-200">{req.name}</span>
                      <span className="ml-auto truncate text-slate-500">{req.url}</span>
                    </div>
                  ))}
                  {migrationPreview.requests.length > 15 && (
                    <div className="text-center text-slate-500">
                      {t("mig.moreRequests", { count: migrationPreview.requests.length - 15 })}
                    </div>
                  )}
                </div>
              )}

              {migrationPreview.warnings.length > 0 && (
                <div className="space-y-1 rounded border border-amber-900/60 bg-amber-950/30 p-2 text-[11px] text-amber-200">
                  {migrationPreview.warnings.map((w, i) => (
                    <div key={i}>⚠ {w}</div>
                  ))}
                </div>
              )}

              <div className="flex items-center justify-end gap-2 pt-1">
                <button
                  type="button"
                  disabled={migrationBusy}
                  onClick={() =>
                    void runApplyMigration(
                      format,
                      rawContent,
                      storeSecretsInVault,
                      targetFolder.trim() || undefined,
                    )
                  }
                  className="whitespace-nowrap rounded bg-[#22D3EE] px-4 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
                >
                  {migrationBusy ? t("mig.migrating") : t("mig.applyBtn")}
                </button>
              </div>
            </div>
          )}

          {migrationApplyResult && (
            <div
              data-testid="migration-apply-result"
              className="rounded border border-emerald-800/70 bg-emerald-950/30 p-3 text-emerald-200"
            >
              <div className="font-semibold">
                {t("mig.completeTitle", {
                  format: migrationApplyResult.detectedFormat.toUpperCase(),
                })}
              </div>
              <div className="mt-1 font-mono text-[11px]">
                {t("mig.completeSummary", {
                  reqs: migrationApplyResult.requestsWritten,
                  envs: migrationApplyResult.environmentsWritten,
                  secrets: migrationApplyResult.secretsStored,
                })}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
