import { useEffect, useMemo } from "react";
import { isLoopbackEndpointUrl, toSchemaOnlyJsonText } from "../lib/responseUtils";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { AiProviderKind, AiWorkflowKind, WorkspaceAiPolicy } from "../lib/types";

const AI_WORKFLOWS: Array<{ id: AiWorkflowKind; label: string; description: string }> = [
  {
    id: "generate_request",
    label: "1. Generate Request",
    description: "Convert docs or snippet into structured Radome YAML request",
  },
  {
    id: "generate_tests_and_schema",
    label: "2. Generate Tests & JSON Schema",
    description: "Create declarative assertions and JSON Schema from response",
  },
  {
    id: "diagnose_error",
    label: "3. Diagnose API Error",
    description: "Analyze failed status/headers/payload for root cause & fix",
  },
  {
    id: "generate_mock_and_fuzz",
    label: "4. Generate Mock & Fuzz Cases",
    description: "Synthesize realistic mock payloads & boundary test inputs",
  },
  {
    id: "synthesize_open_api",
    label: "5. Synthesize OpenAPI 3.1",
    description: "Generate OpenAPI 3.1 path operation from observed exchange",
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
      aria-label="BYOK AI Assistant"
      className="fixed inset-0 z-40 flex justify-end bg-black/60"
      onClick={() => setAiDrawerOpen(false)}
    >
      <div
        className="flex h-full w-full max-w-2xl flex-col border-l border-zinc-800 bg-zinc-950 shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">
              BYOK AI Assistant (Rust-Core SecretScrubber Gate)
            </h2>
            <p className="text-[11px] text-zinc-400">
              Direct WebView AI calls are forbidden. Every prompt is scrubbed and dry-run approved first.
            </p>
          </div>
          <button
            type="button"
            onClick={() => setAiDrawerOpen(false)}
            className="rounded px-2 py-1 text-xs text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
          >
            Close
          </button>
        </div>

        <div className="min-h-0 flex-1 space-y-4 overflow-auto p-4 text-xs">
          <div className="rounded border border-zinc-800 bg-zinc-900/60 p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="font-semibold text-zinc-200">Workspace AI Policy:</span>
                <span
                  data-testid="ai-policy-badge"
                  className={`rounded px-2 py-0.5 font-mono text-[11px] font-semibold ${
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
                aria-label="Workspace AI Policy"
                value={policy}
                onChange={(e) => setWorkspaceAiPolicy(e.target.value as WorkspaceAiPolicy)}
                className="rounded border border-zinc-700 bg-zinc-950 px-2 py-1 font-mono text-xs"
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
                AI features are disabled by workspace policy (`ai_policy: disabled`). Switch policy to `local_only` or `cloud_allowed` to enable dry-run scrubbing.
              </div>
            )}
            {blockedByLocalOnly && (
              <div
                role="alert"
                className="mt-2 rounded border border-amber-900 bg-amber-950/50 p-2 text-amber-200"
              >
                Workspace policy `local_only` blocks non-loopback endpoint `{aiEndpoint}`. Use a local loopback provider (e.g. Ollama on `http://127.0.0.1:11434/api/chat`).
              </div>
            )}
          </div>

          <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-zinc-400">BYOK Provider</span>
              <select
                aria-label="AI Provider"
                value={aiProvider}
                onChange={(e) => setAiProvider(e.target.value as AiProviderKind)}
                className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5"
              >
                <option value="ollama">Ollama (Local)</option>
                <option value="open_ai">OpenAI (BYOK)</option>
                <option value="anthropic">Anthropic (BYOK)</option>
                <option value="gemini">Google Gemini (BYOK)</option>
                <option value="open_ai_compatible">OpenAI-Compatible (vLLM/LM Studio)</option>
              </select>
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-zinc-400">Model</span>
              <input
                type="text"
                aria-label="AI Model"
                value={aiModel}
                onChange={(e) => setAiModel(e.target.value)}
                className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono"
              />
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-zinc-400">Endpoint URL</span>
              <input
                type="text"
                aria-label="AI Endpoint URL"
                value={aiEndpoint}
                onChange={(e) => setAiEndpoint(e.target.value)}
                className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1.5 font-mono"
              />
            </label>
          </div>

          <p
            data-testid="third-party-trademark-disclaimer"
            className="text-[11px] leading-relaxed text-zinc-400"
          >
            Provider names identify compatible third-party services only. Third-party names are
            trademarks of their respective owners. Radome is not affiliated with or endorsed by
            them.
          </p>

          <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-zinc-800 bg-zinc-900/40 px-3 py-2">
            <label className="flex items-center gap-2 text-zinc-200">
              <input
                type="checkbox"
                aria-label="Schema-Only Mode"
                checked={aiSchemaOnly}
                onChange={(e) => setAiSchemaOnly(e.target.checked)}
                className="accent-indigo-500"
              />
              <span>Schema-Only Mode (strip raw PII values; default ON for cloud)</span>
            </label>
            <span className="font-mono text-[10px] text-zinc-400">
              {aiSchemaOnly ? "VALUES STRIPPED" : "RAW CONTEXT (SCRUBBED)"}
            </span>
          </div>

          <div className="space-y-1.5">
            <div className="font-semibold text-zinc-200">Select AI Workflow</div>
            <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
              {AI_WORKFLOWS.map((wf) => (
                <button
                  key={wf.id}
                  type="button"
                  aria-pressed={aiWorkflow === wf.id}
                  onClick={() => setAiWorkflow(wf.id)}
                  className={`rounded border p-2 text-left ${
                    aiWorkflow === wf.id
                      ? "border-indigo-500 bg-indigo-950/40 text-white"
                      : "border-zinc-800 bg-zinc-900/50 text-zinc-300 hover:bg-zinc-900"
                  }`}
                >
                  <div className="font-medium">{wf.label}</div>
                  <div className="text-[10px] text-zinc-400">{wf.description}</div>
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1.5">
            <label htmlFor="ai-raw-prompt" className="font-semibold text-zinc-200">
              Prompt Context (leave blank to auto-attach active exchange)
            </label>
            <textarea
              id="ai-raw-prompt"
              aria-label="AI Raw Prompt"
              value={aiRawPrompt}
              onChange={(e) => setAiRawPrompt(e.target.value)}
              rows={4}
              placeholder="Paste docs, headers, or error JSON here to test SecretScrubber dry-run..."
              className="w-full rounded border border-zinc-800 bg-zinc-900 p-2 font-mono text-[11px]"
            />
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={aiBusy || policyBlocked}
              onClick={() => void runAiScrubPreview(effectiveContextPrompt)}
              className="rounded bg-indigo-600 px-3 py-1.5 font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
            >
              {aiBusy ? "Scrubbing..." : "Step 1: Dry-Run SecretScrubber Preview"}
            </button>
          </div>

          {aiError && (
            <div role="alert" className="rounded border border-rose-900 bg-rose-950/60 p-2.5 text-rose-200">
              {aiError}
            </div>
          )}

          {previewIsStale && (
            <div
              role="alert"
              className="rounded border border-amber-900 bg-amber-950/50 p-2.5 text-amber-200"
            >
              Active request/response context changed since the last scrub preview. Re-run Step 1 before approving transmission.
            </div>
          )}

          {previewIsFresh && aiScrubPreview && (
            <div
              data-testid="ai-scrub-preview"
              className="space-y-2 rounded border border-emerald-800/70 bg-emerald-950/20 p-3"
            >
              <div className="flex items-center justify-between">
                <span className="font-semibold text-emerald-300">
                  Dry-Run Scrub Preview ({aiScrubPreview.redactionCount} redaction(s))
                </span>
                <span className="font-mono text-[10px] text-zinc-400">
                  model={aiScrubPreview.model}
                </span>
              </div>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div>
                  <div className="mb-1 text-[10px] uppercase text-zinc-500">Before Scrub</div>
                  <pre className="max-h-36 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-[10px] text-zinc-400">
                    {effectiveContextPrompt}
                  </pre>
                </div>
                <div>
                  <div className="mb-1 text-[10px] uppercase text-emerald-400">
                    Outbound Scrubbed Payload
                  </div>
                  <pre className="max-h-36 overflow-auto rounded border border-emerald-900/60 bg-zinc-950 p-2 font-mono text-[10px] text-emerald-200">
                    {aiScrubPreview.scrubbedPrompt}
                  </pre>
                </div>
              </div>
              <label className="flex items-center gap-2 pt-1 text-zinc-200">
                <input
                  type="checkbox"
                  aria-label="Approve scrubbed prompt transmission"
                  checked={aiApprovedForPreview}
                  onChange={(e) => setAiApprovedForPreview(e.target.checked)}
                  className="accent-emerald-500"
                />
                <span>
                  I verified the scrubbed payload above contains zero secrets and approve sending it.
                </span>
              </label>
              <button
                type="button"
                disabled={aiBusy || !aiApprovedForPreview || policyBlocked || !previewIsFresh}
                onClick={() => void sendApprovedAiPrompt(effectiveContextPrompt)}
                className="rounded bg-emerald-600 px-3 py-1.5 font-medium text-white hover:bg-emerald-500 disabled:opacity-40"
              >
                Step 2: Approve & Send Scrubbed Prompt
              </button>
            </div>
          )}

          {aiResult && (
            <div className="rounded border border-indigo-900/70 bg-indigo-950/20 p-3">
              <div className="mb-1 font-semibold text-indigo-300">AI Assistant Response</div>
              <pre className="whitespace-pre-wrap font-mono text-[11px] text-zinc-200">
                {aiResult.output}
              </pre>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
