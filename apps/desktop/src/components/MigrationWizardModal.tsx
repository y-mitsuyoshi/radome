import { useEffect, useState } from "react";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { ImportFormat } from "../lib/types";

const FORMAT_OPTIONS: Array<{ value: ImportFormat; label: string }> = [
  { value: "auto", label: "Auto-Detect" },
  { value: "insomnia", label: "Insomnia v4 / v5" },
  { value: "postman", label: "Postman v2.1 Collection" },
  { value: "postman_environment", label: "Postman Environment" },
  { value: "bruno", label: "Bruno (.bru)" },
  { value: "openapi", label: "OpenAPI 3.0 / 3.1" },
  { value: "har", label: "HAR Archive" },
  { value: "curl", label: "cURL Command" },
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
      aria-label="Insomnia and Postman Migration Wizard"
      className="fixed inset-0 z-50 flex items-center justify-center bg-[#0B1120]/80 p-4 backdrop-blur-sm"
      onClick={handleClose}
    >
      <div
        className="flex max-h-[90vh] w-full max-w-3xl flex-col overflow-hidden rounded-xl border border-[#24324E] bg-[#0F172A] text-slate-100 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#24324E] bg-[#131D33] px-5 py-3.5">
          <div className="flex items-center gap-3">
            <img
              src="/radome-icon.png"
              alt="Radome"
              className="h-7 w-7 rounded-lg border border-[#24324E]"
            />
            <div>
              <h2 className="text-sm font-semibold text-slate-100">
                1-Click Insomnia &amp; Postman Migration Wizard
              </h2>
              <p className="text-[11px] text-slate-400">
                Preserves folders, requests, environments, scripts, and moves detected secrets into Encrypted Vault.
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={handleClose}
            className="rounded border border-[#24324E] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#1E293B]"
          >
            Close
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-auto p-5 text-xs">
          {/* Dropzone + File Picker */}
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
            className={`rounded-lg border-2 border-dashed p-4 text-center transition-colors ${
              dragActive
                ? "border-[#22D3EE] bg-cyan-950/30"
                : "border-[#24324E] bg-[#0B1120]/70 hover:border-cyan-500/50"
            }`}
          >
            <div className="mb-2 text-xs font-medium text-slate-200">
              Drop Insomnia (`.json`/`.yaml`), Postman v2.1 / Environment (`.json`), Bruno (`.bru`), OpenAPI, or HAR file
            </div>
            <div className="flex flex-wrap items-center justify-center gap-2">
              <label className="cursor-pointer rounded bg-[#22D3EE]/15 px-3 py-1.5 font-medium text-[#22D3EE] ring-1 ring-[#22D3EE]/40 hover:bg-[#22D3EE]/25">
                Choose Export File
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
                className="rounded border border-[#24324E] bg-[#131D33] px-2.5 py-1.5 text-xs text-slate-100"
              >
                {FORMAT_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
              {fileName && (
                <span className="rounded bg-[#131D33] px-2 py-1 font-mono text-[11px] text-cyan-300">
                  {fileName}
                </span>
              )}
            </div>
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <label htmlFor="migration-raw-input" className="font-medium text-slate-300">
                Or paste export JSON / YAML / cURL directly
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
                Clear
              </button>
            </div>
            <textarea
              id="migration-raw-input"
              aria-label="Migration raw payload"
              value={rawContent}
              onChange={(e) => setRawContent(e.target.value)}
              rows={5}
              placeholder='Paste Insomnia export JSON/YAML, Postman v2.1 collection, Postman environment, OpenAPI, HAR, or cURL...'
              className="w-full rounded border border-[#24324E] bg-[#0B1120] p-2.5 font-mono text-[11px] text-slate-100 placeholder:text-slate-500 focus:border-[#22D3EE] focus:outline-none"
            />
            <div className="flex items-center justify-between gap-2">
              <input
                type="text"
                aria-label="Migration target folder"
                value={targetFolder}
                onChange={(e) => setTargetFolder(e.target.value)}
                placeholder="Optional target folder (e.g. migrated/payments)"
                className="w-64 rounded border border-[#24324E] bg-[#0B1120] px-2.5 py-1.5 font-mono text-[11px] text-slate-100 placeholder:text-slate-500"
              />
              <button
                type="button"
                disabled={migrationBusy || !rawContent.trim()}
                onClick={() => void runPreviewMigration(format, rawContent)}
                className="rounded bg-[#6366F1] px-3.5 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
              >
                {migrationBusy ? "Analyzing..." : "Analyze & Preview Migration"}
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
              className="space-y-3 rounded-lg border border-[#24324E] bg-[#131D33]/80 p-4"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <span className="font-semibold text-slate-100">Migration Preview</span>
                  <span
                    data-testid="migration-detected-format"
                    className="rounded-full bg-[#6366F1]/25 px-2.5 py-0.5 font-mono text-[10px] font-semibold uppercase text-indigo-200 ring-1 ring-[#6366F1]/50"
                  >
                    Auto-Detected: {migrationPreview.detectedFormat}
                  </span>
                  {migrationPreview.sourceName && (
                    <span className="text-slate-400">{migrationPreview.sourceName}</span>
                  )}
                </div>
              </div>

              <div className="grid grid-cols-2 gap-2 sm:grid-cols-5">
                <div className="rounded border border-[#24324E] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-bold text-[#22D3EE]">
                    {migrationPreview.folders.length}
                  </div>
                  <div className="text-[10px] uppercase text-slate-400">Folders</div>
                </div>
                <div className="rounded border border-[#24324E] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-bold text-[#22D3EE]">
                    {migrationPreview.requests.length}
                  </div>
                  <div className="text-[10px] uppercase text-slate-400">Requests</div>
                </div>
                <div className="rounded border border-[#24324E] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-bold text-indigo-300">
                    {migrationPreview.environments.length}
                  </div>
                  <div className="text-[10px] uppercase text-slate-400">Environments</div>
                </div>
                <div className="rounded border border-[#24324E] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-bold text-emerald-300">
                    {scriptCount}
                  </div>
                  <div className="text-[10px] uppercase text-slate-400">Scripts</div>
                </div>
                <div className="rounded border border-[#24324E] bg-[#0B1120] p-2 text-center">
                  <div className="font-mono text-base font-bold text-amber-300">
                    {migrationPreview.detectedSecrets.length}
                  </div>
                  <div className="text-[10px] uppercase text-slate-400">Detected Secrets</div>
                </div>
              </div>

              {migrationPreview.detectedSecrets.length > 0 && (
                <div className="space-y-2 rounded border border-amber-700/60 bg-amber-950/25 p-3">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-amber-200">
                      Detected Secrets (Masked — Zero Plaintext Written to Git YAML)
                    </span>
                  </div>
                  <div className="space-y-1 font-mono text-[11px]">
                    {migrationPreview.detectedSecrets.map((sec) => (
                      <div
                        key={`${sec.key}-${sec.source}`}
                        className="flex items-center justify-between gap-2 rounded bg-[#0B1120]/70 px-2 py-1"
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
                    <span>
                      Store secrets in Encrypted Vault &amp; replace with{" "}
                      <code className="font-mono text-cyan-300">{`{{ secret.* }}`}</code>
                    </span>
                  </label>
                </div>
              )}

              {migrationPreview.requests.length > 0 && (
                <div className="max-h-36 space-y-1 overflow-auto rounded border border-[#24324E] bg-[#0B1120] p-2 font-mono text-[11px]">
                  {migrationPreview.requests.slice(0, 15).map((req, idx) => (
                    <div key={`${req.name}-${idx}`} className="flex items-center gap-2">
                      <span className="w-12 shrink-0 font-semibold text-cyan-300">
                        {req.method}
                      </span>
                      <span className="truncate text-slate-200">{req.name}</span>
                      <span className="ml-auto truncate text-slate-500">{req.url}</span>
                    </div>
                  ))}
                  {migrationPreview.requests.length > 15 && (
                    <div className="text-center text-slate-500">
                      + {migrationPreview.requests.length - 15} more request(s)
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
                  className="rounded bg-[#22D3EE] px-4 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
                >
                  {migrationBusy ? "Migrating..." : "Migrate into Workspace"}
                </button>
              </div>
            </div>
          )}

          {migrationApplyResult && (
            <div
              data-testid="migration-apply-result"
              className="rounded-lg border border-emerald-700/70 bg-emerald-950/35 p-3 text-emerald-200"
            >
              <div className="font-semibold">
                Migration Complete ({migrationApplyResult.detectedFormat.toUpperCase()})
              </div>
              <div className="mt-1 font-mono text-[11px]">
                Written {migrationApplyResult.requestsWritten} request(s),{" "}
                {migrationApplyResult.environmentsWritten} environment(s),{" "}
                {migrationApplyResult.secretsStored} encrypted vault secret(s).
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
