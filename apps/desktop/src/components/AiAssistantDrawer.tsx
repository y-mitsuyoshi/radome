import { useEffect, useMemo } from "react";
import { isLoopbackEndpointUrl, toSchemaOnlyJsonText } from "../lib/responseUtils";
import { useI18n } from "../lib/useI18n";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { TranslationKey } from "../lib/i18n";
import type { AiProviderKind, AiWorkflowKind, WorkspaceAiPolicy } from "../lib/types";

const AI_WORKFLOWS: Array<{
  id: AiWorkflowKind;
  labelKey: TranslationKey;
  descKey: TranslationKey;
}> = [
  {
    id: "generate_request",
    labelKey: "ai.wf.generate_request.label",
    descKey: "ai.wf.generate_request.desc",
  },
  {
    id: "generate_tests_and_schema",
    labelKey: "ai.wf.generate_tests_and_schema.label",
    descKey: "ai.wf.generate_tests_and_schema.desc",
  },
  {
    id: "diagnose_error",
    labelKey: "ai.wf.diagnose_error.label",
    descKey: "ai.wf.diagnose_error.desc",
  },
  {
    id: "generate_mock_and_fuzz",
    labelKey: "ai.wf.generate_mock_and_fuzz.label",
    descKey: "ai.wf.generate_mock_and_fuzz.desc",
  },
  {
    id: "synthesize_open_api",
    labelKey: "ai.wf.synthesize_open_api.label",
    descKey: "ai.wf.synthesize_open_api.desc",
  },
];

export function AiAssistantDrawer() {
  const {
    workspace,
    aiDrawerOpen,
    setAiDrawerOpen,
    aiProvider,
    aiEndpoint,
    aiModel,
    aiWorkflow,
    aiSchemaOnly,
    aiRawPrompt,
    aiScrubPreview,
    aiScrubbedSourcePrompt,
    aiApprovedForPreview,
    aiError,
    aiBusy,
    aiResult,
    setWorkspaceAiPolicy,
    setAiProvider,
    setAiEndpoint,
    setAiModel,
    setAiWorkflow,
    setAiSchemaOnly,
    setAiRawPrompt,
    setAiApprovedForPreview,
    runAiScrubPreview,
    sendApprovedAiPrompt,
  } = useWorkspaceStore();

  const { method, url, response } = useRadomeStore();
  const { t } = useI18n();

  const policy = workspace.ai_policy;
  const isLocalEndpoint = isLoopbackEndpointUrl(aiEndpoint);
  const blockedByDisabled = policy === "disabled";
  const blockedByLocalOnly = policy === "local_only" && !isLocalEndpoint;
  const policyBlocked = blockedByDisabled || blockedByLocalOnly;

  useEffect(() => {
    if (!aiDrawerOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setAiDrawerOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [aiDrawerOpen, setAiDrawerOpen]);

  const effectiveContextPrompt = useMemo(() => {
    if (aiRawPrompt.trim().length > 0) {
      return aiSchemaOnly ? toSchemaOnlyJsonText(aiRawPrompt) : aiRawPrompt;
    }
    const baseBody = response?.previewText ?? '{"status":"ready"}';
    const safeBody = aiSchemaOnly ? toSchemaOnlyJsonText(baseBody) : baseBody;
    return `Workflow: ${aiWorkflow}\nRequest: ${method} ${url || "https://api.example.invalid"}\nPayload:\n${safeBody}`;
  }, [aiRawPrompt, aiSchemaOnly, response, aiWorkflow, method, url]);

  const previewIsFresh =
    aiScrubPreview !== null && aiScrubbedSourcePrompt === effectiveContextPrompt;
  const previewIsStale =
    aiScrubPreview !== null && aiScrubbedSourcePrompt !== effectiveContextPrompt;

  if (!aiDrawerOpen) {
    return null;
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t("ai.aria")}
      className="fixed inset-0 z-40 flex justify-end bg-[#0B1120]/70"
      onClick={() => setAiDrawerOpen(false)}
    >
      <div
        className="radome-surface-panel flex h-full w-full max-w-2xl flex-col border-l border-[#1F2B42] bg-[#0F1626] text-slate-100 shadow-xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[#1F2B42] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">{t("ai.title")}</h2>
            <p className="text-[13px] text-slate-400">{t("ai.subtitle")}</p>
          </div>
          <button
            type="button"
            onClick={() => setAiDrawerOpen(false)}
            className="rounded border border-[#1F2B42] px-2.5 py-1 text-xs text-slate-300 hover:bg-[#141E33]"
          >
            {t("common.close")}
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-auto p-4 text-xs">
          <div className="rounded border border-[#1F2B42] bg-[#141E33]/50 p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="font-semibold text-slate-200">{t("ai.policyLabel")}</span>
                <span
                  data-testid="ai-policy-badge"
                  className={`rounded px-2 py-0.5 font-mono text-[13px] font-semibold ${
                    policy === "disabled"
                      ? "bg-rose-950 text-rose-200"
                      : policy === "local_only"
                        ? "bg-amber-950 text-amber-200"
                        : "bg-emerald-950 text-emerald-200"
                  }`}
                >
                  {policy}
                </span>
              </div>
              <select
                aria-label={t("ai.policyAria")}
                value={policy}
                onChange={(e) => setWorkspaceAiPolicy(e.target.value as WorkspaceAiPolicy)}
                className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 font-mono text-xs"
              >
                <option value="disabled">disabled</option>
                <option value="local_only">local_only</option>
                <option value="cloud_allowed">cloud_allowed</option>
              </select>
            </div>

            {blockedByDisabled && (
              <div
                role="alert"
                className="mt-2 rounded border border-rose-900 bg-rose-950/50 p-2 text-rose-200"
              >
                {t("ai.blockedDisabled")}
              </div>
            )}
            {blockedByLocalOnly && (
              <div
                role="alert"
                className="mt-2 rounded border border-amber-900 bg-amber-950/50 p-2 text-amber-200"
              >
                {t("ai.blockedLocalOnly", { endpoint: aiEndpoint })}
              </div>
            )}
          </div>

          <div className="space-y-2">
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              <label className="flex flex-col gap-1">
                <span className="text-[13px] text-slate-400">{t("ai.provider")}</span>
                <select
                  aria-label={t("ai.providerAria")}
                  value={aiProvider}
                  onChange={(e) => setAiProvider(e.target.value as AiProviderKind)}
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5"
                >
                  <option value="ollama">{t("ai.provider.ollama")}</option>
                  <option value="open_ai">{t("ai.provider.openai")}</option>
                  <option value="anthropic">{t("ai.provider.anthropic")}</option>
                  <option value="gemini">{t("ai.provider.gemini")}</option>
                  <option value="open_ai_compatible">{t("ai.provider.compat")}</option>
                </select>
              </label>
              <label className="flex flex-col gap-1">
                <span className="text-[13px] text-slate-400">{t("ai.model")}</span>
                <input
                  type="text"
                  aria-label="AI Model"
                  value={aiModel}
                  onChange={(e) => setAiModel(e.target.value)}
                  className="radome-input rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1.5 font-mono"
                />
              </label>
            </div>
            <label className="flex flex-col gap-1">
              <span className="text-[13px] text-slate-400">{t("ai.endpoint")}</span>
              <input
                type="text"
                aria-label="AI Endpoint URL"
                value={aiEndpoint}
                onChange={(e) => setAiEndpoint(e.target.value)}
                className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] px-2.5 py-1.5 font-mono"
              />
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-[#1F2B42] bg-[#141E33]/40 px-3 py-2">
            <label className="flex items-center gap-2 text-slate-200">
              <input
                type="checkbox"
                aria-label={t("ai.schemaOnlyAria")}
                checked={aiSchemaOnly}
                onChange={(e) => setAiSchemaOnly(e.target.checked)}
                className="accent-[#22D3EE]"
              />
              <span>{t("ai.schemaOnlyLabel")}</span>
            </label>
            <span className="font-mono text-[12px] text-slate-400">
              {aiSchemaOnly ? t("ai.schemaOnlyOn") : t("ai.schemaOnlyOff")}
            </span>
          </div>

          <div className="space-y-1.5">
            <div className="font-semibold text-slate-200">{t("ai.workflowHeading")}</div>
            <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
              {AI_WORKFLOWS.map((wf, idx) => (
                <button
                  key={wf.id}
                  type="button"
                  aria-pressed={aiWorkflow === wf.id}
                  onClick={() => setAiWorkflow(wf.id)}
                  className={`rounded border p-2 text-left ${
                    idx === AI_WORKFLOWS.length - 1 ? "sm:col-span-2" : ""
                  } ${
                    aiWorkflow === wf.id
                      ? "border-[#22D3EE] bg-[#141E33] text-white"
                      : "border-[#1F2B42] bg-[#0B1120]/50 text-slate-300 hover:bg-[#141E33]"
                  }`}
                >
                  <div className="font-medium">{t(wf.labelKey)}</div>
                  <div className="text-[12px] text-slate-400">{t(wf.descKey)}</div>
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1.5">
            <label htmlFor="ai-raw-prompt" className="font-semibold text-slate-200">
              {t("ai.promptLabel")}
            </label>
            <textarea
              id="ai-raw-prompt"
              aria-label={t("ai.promptAria")}
              value={aiRawPrompt}
              onChange={(e) => setAiRawPrompt(e.target.value)}
              rows={4}
              placeholder={t("ai.promptPlaceholder")}
              className="radome-input w-full rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[13px]"
            />
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={aiBusy || policyBlocked}
              onClick={() => void runAiScrubPreview(effectiveContextPrompt)}
              className="rounded border border-[#1F2B42] bg-[#141E33] px-3 py-1.5 font-medium text-slate-100 hover:border-[#22D3EE]/60 disabled:opacity-40"
            >
              {aiBusy ? t("ai.scrubbing") : t("ai.step1Btn")}
            </button>
          </div>

          {aiError && (
            <div
              role="alert"
              className="rounded border border-rose-900 bg-rose-950/60 p-2.5 text-rose-200"
            >
              {aiError}
            </div>
          )}

          {previewIsStale && (
            <div
              role="alert"
              className="rounded border border-amber-900 bg-amber-950/50 p-2.5 text-amber-200"
            >
              {t("ai.staleWarning")}
            </div>
          )}

          {previewIsFresh && aiScrubPreview && (
            <div
              data-testid="ai-scrub-preview"
              className="space-y-2 rounded border border-emerald-800/70 bg-emerald-950/20 p-3"
            >
              <div className="flex items-center justify-between">
                <span className="font-semibold text-emerald-300">
                  {t("ai.previewHeading", { count: aiScrubPreview.redactionCount })}
                </span>
                <span className="font-mono text-[12px] text-slate-400">
                  model={aiScrubPreview.model}
                </span>
              </div>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div>
                  <div className="mb-1 text-[12px] uppercase text-slate-500">
                    {t("ai.beforeScrub")}
                  </div>
                  <pre className="max-h-36 overflow-auto rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[12px] text-slate-400">
                    {effectiveContextPrompt}
                  </pre>
                </div>
                <div>
                  <div className="mb-1 text-[12px] uppercase text-emerald-400">
                    {t("ai.afterScrub")}
                  </div>
                  <pre className="max-h-36 overflow-auto rounded border border-emerald-900/60 bg-[#0B1120] p-2 font-mono text-[12px] text-emerald-200">
                    {aiScrubPreview.scrubbedPrompt}
                  </pre>
                </div>
              </div>
              <label className="flex items-center gap-2 pt-1 text-slate-200">
                <input
                  type="checkbox"
                  aria-label={t("ai.approveAria")}
                  checked={aiApprovedForPreview}
                  onChange={(e) => setAiApprovedForPreview(e.target.checked)}
                  className="accent-emerald-500"
                />
                <span>{t("ai.approveLabel")}</span>
              </label>
              <button
                type="button"
                disabled={aiBusy || !aiApprovedForPreview || policyBlocked || !previewIsFresh}
                onClick={() => void sendApprovedAiPrompt(effectiveContextPrompt)}
                className="rounded bg-[#22D3EE] px-3 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300 disabled:opacity-40"
              >
                {t("ai.step2Btn")}
              </button>
            </div>
          )}

          {aiResult && (
            <div className="rounded border border-[#1F2B42] bg-[#141E33]/50 p-3">
              <div className="mb-1 font-semibold text-slate-200">{t("ai.responseHeading")}</div>
              <pre className="whitespace-pre-wrap font-mono text-[13px] text-slate-200">
                {aiResult.output}
              </pre>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
