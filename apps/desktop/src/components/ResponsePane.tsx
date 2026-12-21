import { useEffect, useMemo, useRef, useState } from "react";
import { JsonTreeViewer } from "./JsonTreeViewer";
import { VirtualizedResponseViewer } from "./VirtualizedResponseViewer";
import { splitPayloadLines } from "../lib/payloadRange";
import {
  buildPayloadProtocolUrl,
  classifyImageContentType,
  computeStructuralDiff,
  computeWaterfallSegments,
  evaluateJsonPath,
  evaluateXPath,
  formatHexDump,
  formatHexDumpBytes,
  formatShortcut,
  getPayloadTransferMode,
  getResponseContentType,
  shouldDownloadViaPayloadProtocol,
  tryPrettyResponseBody,
} from "../lib/responseUtils";
import { fetchPayloadLines, readPayloadRawSlice } from "../lib/tauri";
import { useI18n } from "../lib/useI18n";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { SavedResponseExampleDto } from "../lib/types";

type ResponseTab = "body" | "waterfall" | "headers" | "tests" | "diff" | "examples";
type BodyViewMode = "pretty" | "tree" | "raw" | "hex" | "html" | "image";
type QueryMode = "jsonpath" | "xpath";

export function ResponsePane() {
  const {
    response,
    assertionResults,
    scriptReports,
    history,
    diffBaselineId,
    setDiffBaselineId,
    activeRelativePath,
    examples,
    setExamples,
    setToastMessage,
  } = useRadomeStore();
  const { saveExampleToRequest, deleteExampleFromRequest, serveExamplesAsMock } =
    useWorkspaceStore();
  const { t } = useI18n();

  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const [resTab, setResTab] = useState<ResponseTab>("body");
  const [bodyView, setBodyView] = useState<BodyViewMode>("pretty");
  const [searchQuery, setSearchQuery] = useState("");
  const [activeMatchIdx, setActiveMatchIdx] = useState(0);
  const [queryMode, setQueryMode] = useState<QueryMode>("jsonpath");
  const [pathExpr, setPathExpr] = useState("");
  const [headerFilter, setHeaderFilter] = useState("");
  const [imageZoom, setImageZoom] = useState<50 | 100 | 200>(100);
  const [imageNaturalSize, setImageNaturalSize] = useState<{ w: number; h: number } | null>(null);
  const [copiedBody, setCopiedBody] = useState(false);
  const [rawHexState, setRawHexState] = useState<{
    executionId: string;
    bytes: Uint8Array;
  } | null>(null);
  const [saveExampleOpen, setSaveExampleOpen] = useState(false);
  const [exampleNameDraft, setExampleNameDraft] = useState("");
  const [selectedExampleId, setSelectedExampleId] = useState<string | null>(null);
  const [mockServeMsg, setMockServeMsg] = useState<string | null>(null);

  const cmdFShortcut = formatShortcut("F");

  useEffect(() => {
    setImageNaturalSize(null);
    setRawHexState(null);
    setActiveMatchIdx(0);
  }, [response?.executionId]);

  useEffect(() => {
    if (!response) return;
    const onKeyDown = (event: KeyboardEvent) => {
      const mod = event.metaKey || event.ctrlKey;
      if (mod && event.key.toLowerCase() === "f") {
        event.preventDefault();
        setResTab("body");
        if (bodyView !== "pretty" && bodyView !== "raw") {
          setBodyView("pretty");
        }
        setTimeout(() => {
          searchInputRef.current?.focus();
          searchInputRef.current?.select();
        }, 0);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [response, bodyView]);

  // Fetch exact raw binary bytes for HEX view (P0-4: never UTF-8 lossy!)
  useEffect(() => {
    if (bodyView !== "hex" || !response) return;
    if (rawHexState && rawHexState.executionId === response.executionId) return;
    let cancelled = false;
    void readPayloadRawSlice(response.executionId, 0, 65536)
      .then((bytes) => {
        if (!cancelled) {
          setRawHexState({ executionId: response.executionId, bytes });
        }
      })
      .catch(() => {
        // Fallback to activeBodyText handled in hexDumpText memo
      });
    return () => {
      cancelled = true;
    };
  }, [bodyView, response, rawHexState]);

  const [rangedPreviewSample, setRangedPreviewSample] = useState<{
    executionId: string;
    text: string;
  } | null>(null);

  const activeBodyText = useMemo(() => {
    if (!response) return "";
    if (response.previewText !== null) return response.previewText;
    if (rangedPreviewSample && rangedPreviewSample.executionId === response.executionId) {
      return rangedPreviewSample.text;
    }
    return "";
  }, [response, rangedPreviewSample]);

  const contentType = response ? getResponseContentType(response.headers) : "";

  const searchableLines = useMemo(() => {
    if (!response || response.isSpilled || response.previewText === null) return [];
    const text =
      bodyView === "pretty"
        ? tryPrettyResponseBody(response.previewText, contentType)
        : response.previewText;
    return splitPayloadLines(text);
  }, [response, bodyView, contentType]);

  const matchingLineIndices = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q || searchableLines.length === 0) return [];
    const out: number[] = [];
    for (let i = 0; i < searchableLines.length; i += 1) {
      if ((searchableLines[i] ?? "").toLowerCase().includes(q)) {
        out.push(i);
      }
    }
    return out;
  }, [searchQuery, searchableLines]);

  const safeMatchIdx =
    matchingLineIndices.length > 0 ? activeMatchIdx % matchingLineIndices.length : 0;
  const activeMatchLine =
    matchingLineIndices.length > 0 ? (matchingLineIndices[safeMatchIdx] ?? null) : null;

  const effectiveQueryMode: QueryMode = pathExpr.trim().startsWith("/") ? "xpath" : queryMode;

  const filterResult = useMemo(() => {
    if (!pathExpr.trim() || !activeBodyText) {
      return null;
    }
    if (effectiveQueryMode === "xpath") {
      const res = evaluateXPath(activeBodyText, pathExpr);
      return { kind: "XPath" as const, ...res };
    }
    const res = evaluateJsonPath(activeBodyText, pathExpr);
    return { kind: "JSONPath" as const, ...res };
  }, [activeBodyText, pathExpr, effectiveQueryMode]);

  const hexDumpText = useMemo(() => {
    if (bodyView !== "hex") return "";
    if (response && rawHexState && rawHexState.executionId === response.executionId) {
      return formatHexDumpBytes(rawHexState.bytes, 65536);
    }
    return formatHexDump(activeBodyText);
  }, [bodyView, response, rawHexState, activeBodyText]);

  const waterfallSegments = useMemo(
    () => (response ? computeWaterfallSegments(response.timing) : []),
    [response],
  );

  const baselineEntry = useMemo(
    () => history.find((h) => h.executionId === diffBaselineId) ?? history[1] ?? null,
    [history, diffBaselineId],
  );

  const diffEntries = useMemo(() => {
    if (!response || !baselineEntry) return [];
    return computeStructuralDiff(
      baselineEntry.summary.previewText ?? "",
      response.previewText ?? "",
    );
  }, [response, baselineEntry]);

  const passedAssertions = assertionResults.filter((r) => r.passed).length;

  const handleLoadPreviewSample = async () => {
    if (!response) return;
    try {
      const text = await fetchPayloadLines(response.executionId, 0, 200);
      setRangedPreviewSample({ executionId: response.executionId, text });
    } catch {
      // Errors are visible in the virtualized viewer.
    }
  };

  const handleCopyBody = async () => {
    if (!activeBodyText) return;
    try {
      await navigator.clipboard?.writeText(activeBodyText);
      setCopiedBody(true);
      setTimeout(() => setCopiedBody(false), 1500);
    } catch {
      // Clipboard may be unavailable in headless jsdom.
    }
  };

  const handleSaveExample = async () => {
    if (!response) return;
    if (!activeRelativePath) {
      setToastMessage(t("res.examples.saveNeedFile"));
      return;
    }
    const name = exampleNameDraft.trim() || `${response.status} Response`;
    try {
      const updated = await saveExampleToRequest(activeRelativePath, {
        name,
        status: response.status,
        headers: response.headers,
        body: activeBodyText,
        contentType: contentType || undefined,
      });
      if (updated.kind === "request" && updated.examples) {
        setExamples(updated.examples);
      } else {
        const localEx: SavedResponseExampleDto = {
          id: `ex-${Date.now()}`,
          name,
          status: response.status,
          headers: response.headers,
          body: activeBodyText,
          contentType: contentType || undefined,
          createdAt: new Date().toISOString(),
        };
        setExamples([...examples, localEx]);
      }
      setSaveExampleOpen(false);
      setExampleNameDraft("");
      setToastMessage(t("res.examples.savedToast", { name }));
    } catch (err) {
      setToastMessage(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeleteExample = async (exampleId: string) => {
    if (!activeRelativePath) return;
    try {
      await deleteExampleFromRequest(activeRelativePath, exampleId);
      setExamples(examples.filter((e) => e.id !== exampleId));
      if (selectedExampleId === exampleId) {
        setSelectedExampleId(null);
      }
    } catch (err) {
      setToastMessage(err instanceof Error ? err.message : String(err));
    }
  };

  const handleServeExamplesInMock = async () => {
    try {
      const state = await serveExamplesAsMock();
      setMockServeMsg(t("res.examples.mockServed", { addr: state.listenAddr }));
      setTimeout(() => setMockServeMsg(null), 3000);
    } catch (err) {
      setToastMessage(err instanceof Error ? err.message : String(err));
    }
  };

  const transferMode = response ? getPayloadTransferMode(response) : "inline";
  const transferLabel =
    transferMode === "spilled"
      ? t("res.transfer.spilled")
      : transferMode === "range"
        ? t("res.transfer.range")
        : t("res.transfer.inline");

  const imageKind = classifyImageContentType(contentType);
  const payloadProtoUrl = response ? buildPayloadProtocolUrl(response.executionId) : null;

  const downloadFilename = useMemo(() => {
    const cleanMime = contentType.split(";")[0]?.trim().toLowerCase() ?? "";
    const extMap: Record<string, string> = {
      "application/json": "json",
      "application/xml": "xml",
      "text/xml": "xml",
      "text/html": "html",
      "image/png": "png",
      "image/jpeg": "jpg",
      "image/jpg": "jpg",
      "image/webp": "webp",
      "image/gif": "gif",
      "image/avif": "avif",
      "image/bmp": "bmp",
      "image/x-icon": "ico",
      "image/vnd.microsoft.icon": "ico",
      "image/svg+xml": "svg",
      "image/tiff": "tiff",
      "image/heic": "heic",
      "image/heif": "heif",
    };
    const ext = extMap[cleanMime] ?? "bin";
    return `radome-${response?.executionId ?? "response"}.${ext}`;
  }, [contentType, response?.executionId]);

  const handleDownloadInline = () => {
    if (!response) return;
    if (payloadProtoUrl && shouldDownloadViaPayloadProtocol(response, contentType)) {
      const a = document.createElement("a");
      a.href = payloadProtoUrl;
      a.download = downloadFilename;
      a.click();
      return;
    }
    const blob = new Blob([activeBodyText], { type: contentType || "application/octet-stream" });
    const objectUrl = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = objectUrl;
    a.download = downloadFilename;
    a.click();
    setTimeout(() => URL.revokeObjectURL(objectUrl), 1000);
  };

  const htmlSrcDoc = useMemo(() => {
    if (!response) return "";
    if (activeBodyText) return activeBodyText;
    if (transferMode === "range") {
      return `<p>${t("res.htmlBuffered")}</p>`;
    }
    if (transferMode === "spilled") {
      return `<p>${t("res.htmlSpilled")}</p>`;
    }
    return `<p>${t("res.htmlEmpty")}</p>`;
  }, [response, activeBodyText, transferMode, t]);

  const bodyViewLabels: Record<BodyViewMode, string> = {
    pretty: t("res.view.pretty"),
    tree: t("res.view.tree"),
    raw: t("res.view.raw"),
    hex: t("res.view.hex"),
    html: t("res.view.html"),
    image: t("res.view.image"),
  };

  const activeExample =
    examples.find((e) => e.id === selectedExampleId) ?? examples[0] ?? null;

  return (
    <section className="radome-surface-canvas flex min-h-0 min-w-0 flex-col overflow-hidden bg-[#0B1120] p-3">
      <div className="mb-2 flex shrink-0 flex-wrap items-center justify-between gap-1.5 border-b border-[#1F2B42] pb-1.5 text-[12px]">
        <div className="radome-tab-strip flex min-w-0 flex-nowrap items-center gap-0.5 overflow-x-auto">
          {(
            [
              ["body", t("res.tab.body")],
              ["waterfall", t("res.tab.waterfall")],
              ["headers", t("res.tab.headers", { count: response?.headers.length ?? 0 })],
              [
                "tests",
                t("res.tab.tests", { passed: passedAssertions, total: assertionResults.length }),
              ],
              ["diff", t("res.tab.diff")],
              ["examples", t("res.tab.examples", { count: examples.length })],
            ] as Array<[ResponseTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={resTab === id}
              onClick={() => setResTab(id)}
              className={`shrink-0 whitespace-nowrap rounded px-2 py-1 font-medium transition-colors ${
                resTab === id
                  ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                  : "text-slate-400 hover:bg-[#0F1626] hover:text-slate-200"
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        {response && (
          <div className="flex flex-wrap items-center gap-2 font-mono text-[12px] text-slate-400">
            <span
              className={`rounded px-1.5 py-0.5 font-semibold ${
                response.status < 300
                  ? "bg-emerald-950/60 text-emerald-300"
                  : response.status < 400
                    ? "bg-cyan-950/60 text-cyan-300"
                    : "bg-rose-950/60 text-rose-300"
              }`}
            >
              {response.status}
            </span>
            <span>{response.timing.total_ms.toFixed(1)} ms</span>
            <span>{response.totalBytes.toLocaleString()} B</span>
            <span
              data-testid="payload-transfer-badge"
              title={`SHA-256: ${response.sha256Hex}`}
              className="rounded border border-[#1F2B42] bg-[#141E33] px-1.5 py-0.5 text-slate-200"
            >
              {transferLabel}
            </span>
          </div>
        )}
      </div>

      <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
        {resTab === "examples" ? (
          <div
            data-testid="response-examples-panel"
            className="flex min-h-0 flex-1 flex-col gap-2 overflow-hidden text-xs"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                {response && (
                  <button
                    type="button"
                    data-testid="examples-tab-save-btn"
                    onClick={() => {
                      setExampleNameDraft(`${response.status} OK`);
                      setSaveExampleOpen((v) => !v);
                    }}
                    className="rounded border border-[#1F2B42] bg-[#141E33] px-2.5 py-1 text-slate-200 hover:border-[#22D3EE]"
                  >
                    + {t("res.examples.saveBtn")}
                  </button>
                )}
                {mockServeMsg && (
                  <span className="font-mono text-[12px] text-emerald-300">{mockServeMsg}</span>
                )}
              </div>
              <button
                type="button"
                data-testid="serve-examples-mock-btn"
                onClick={() => void handleServeExamplesInMock()}
                className="rounded bg-[#22D3EE] px-2.5 py-1 font-semibold text-[#0B1120] hover:bg-cyan-300"
              >
                {t("res.examples.serveMock")}
              </button>
            </div>

            {saveExampleOpen && response && (
              <div className="flex items-center gap-1.5 rounded border border-[#1F2B42] bg-[#0F1626] p-2">
                <input
                  type="text"
                  aria-label={t("res.examples.namePlaceholder")}
                  value={exampleNameDraft}
                  onChange={(e) => setExampleNameDraft(e.target.value)}
                  placeholder={t("res.examples.namePlaceholder")}
                  className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-1 text-xs"
                />
                <button
                  type="button"
                  data-testid="confirm-save-example-btn"
                  onClick={() => void handleSaveExample()}
                  className="rounded bg-[#22D3EE] px-2.5 py-1 font-semibold text-[#0B1120]"
                >
                  {t("common.save")}
                </button>
              </div>
            )}

            {examples.length === 0 ? (
              <div className="flex flex-1 items-center justify-center text-slate-500">
                {t("res.examples.empty")}
              </div>
            ) : (
              <div className="grid min-h-0 flex-1 grid-cols-1 gap-2 sm:grid-cols-3">
                <div className="space-y-1 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2">
                  {examples.map((ex) => (
                    <div
                      key={ex.id}
                      className={`flex items-center justify-between gap-1 rounded border px-2 py-1.5 ${
                        activeExample?.id === ex.id
                          ? "border-[#22D3EE] bg-[#141E33]"
                          : "border-[#1F2B42] bg-[#0B1120]/50 hover:bg-[#141E33]"
                      }`}
                    >
                      <button
                        type="button"
                        onClick={() => setSelectedExampleId(ex.id)}
                        className="flex min-w-0 flex-1 items-center gap-1.5 text-left"
                      >
                        <span className="font-mono text-[11px] font-semibold text-emerald-400">
                          {ex.status}
                        </span>
                        <span className="truncate text-slate-200">{ex.name}</span>
                      </button>
                      <button
                        type="button"
                        aria-label={t("common.delete")}
                        onClick={() => void handleDeleteExample(ex.id)}
                        className="rounded px-1 text-rose-400 hover:bg-rose-950/60"
                      >
                        ×
                      </button>
                    </div>
                  ))}
                </div>
                <div className="flex min-h-0 flex-col rounded border border-[#1F2B42] bg-[#0F1626] p-2.5 font-mono text-[12px] sm:col-span-2">
                  {activeExample && (
                    <>
                      <div className="mb-1.5 flex items-center justify-between border-b border-[#1F2B42] pb-1 text-slate-300">
                        <span>
                          {activeExample.name} ({activeExample.status})
                        </span>
                        <span className="text-slate-500">{activeExample.contentType ?? ""}</span>
                      </div>
                      <pre className="min-h-0 flex-1 overflow-auto whitespace-pre-wrap break-all text-slate-200">
                        {activeExample.body}
                      </pre>
                    </>
                  )}
                </div>
              </div>
            )}
          </div>
        ) : !response ? (
          <div className="flex h-full items-center justify-center text-xs text-slate-500">
            {t("res.empty")}
          </div>
        ) : resTab === "body" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden">
            {/* Row 1: View modes + Copy/Download/Save Example */}
            <div className="flex shrink-0 flex-wrap items-center justify-between gap-1.5 text-xs">
              <div className="radome-tab-strip flex flex-nowrap items-center gap-1 overflow-x-auto">
                {(["pretty", "tree", "raw", "hex", "html", "image"] as BodyViewMode[]).map(
                  (mode) => (
                    <button
                      key={mode}
                      type="button"
                      aria-pressed={bodyView === mode}
                      onClick={() => setBodyView(mode)}
                      className={`shrink-0 whitespace-nowrap rounded px-2 py-0.5 ${
                        bodyView === mode
                          ? "border-b-2 border-[#22D3EE] bg-[#141E33] text-white"
                          : "bg-[#0F1626] text-slate-400 hover:text-slate-200"
                      }`}
                    >
                      {bodyViewLabels[mode]}
                    </button>
                  ),
                )}
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <button
                  type="button"
                  disabled={!activeBodyText}
                  onClick={() => void handleCopyBody()}
                  className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-[12px] text-slate-200 hover:bg-[#1B2840] disabled:opacity-40"
                >
                  {copiedBody ? t("common.copied") : t("res.copyBody")}
                </button>
                <button
                  type="button"
                  onClick={handleDownloadInline}
                  className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-[12px] text-slate-200 hover:bg-[#1B2840]"
                >
                  {t("common.download")}
                </button>
                <button
                  type="button"
                  data-testid="save-response-example-btn"
                  onClick={() => {
                    setExampleNameDraft(`${response.status} OK`);
                    setSaveExampleOpen((v) => !v);
                  }}
                  className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-[12px] text-[#22D3EE] hover:border-[#22D3EE]/60"
                >
                  {t("res.examples.saveBtn")}
                </button>
                {response.previewText === null && (bodyView === "hex" || bodyView === "html") && (
                  <button
                    type="button"
                    onClick={() => void handleLoadPreviewSample()}
                    className="shrink-0 whitespace-nowrap rounded border border-[#1F2B42] px-2 py-0.5 text-[12px] text-slate-200 hover:bg-[#141E33]"
                  >
                    {t("res.loadPreview")}
                  </button>
                )}
              </div>
            </div>

            {saveExampleOpen && (
              <div className="flex shrink-0 items-center gap-1.5 rounded border border-[#1F2B42] bg-[#0F1626] p-1.5 text-xs">
                <input
                  type="text"
                  aria-label={t("res.examples.namePlaceholder")}
                  value={exampleNameDraft}
                  onChange={(e) => setExampleNameDraft(e.target.value)}
                  placeholder={t("res.examples.namePlaceholder")}
                  className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0B1120] px-2 py-0.5 text-xs"
                />
                <button
                  type="button"
                  data-testid="confirm-save-example-btn"
                  onClick={() => void handleSaveExample()}
                  className="rounded bg-[#22D3EE] px-2.5 py-0.5 font-semibold text-[#0B1120]"
                >
                  {t("common.save")}
                </button>
                <button
                  type="button"
                  onClick={() => setSaveExampleOpen(false)}
                  className="rounded px-1.5 py-0.5 text-slate-400 hover:text-slate-200"
                >
                  ×
                </button>
              </div>
            )}

            {/* Row 2: Search (Ctrl/Cmd+F + match count) + JSONPath/XPath filter (never clips!) */}
            <div className="flex shrink-0 flex-wrap items-center gap-1.5 text-xs">
              <div className="flex items-center gap-1">
                <input
                  ref={searchInputRef}
                  type="text"
                  aria-label={t("res.searchAria")}
                  value={searchQuery}
                  onChange={(e) => {
                    setSearchQuery(e.target.value);
                    setActiveMatchIdx(0);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && matchingLineIndices.length > 0) {
                      e.preventDefault();
                      setActiveMatchIdx((idx) =>
                        e.shiftKey
                          ? (idx - 1 + matchingLineIndices.length) % matchingLineIndices.length
                          : (idx + 1) % matchingLineIndices.length,
                      );
                    }
                  }}
                  placeholder={t("res.searchPlaceholder", { shortcut: cmdFShortcut })}
                  className="radome-input w-36 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-0.5 text-xs text-slate-100 placeholder:text-slate-500"
                />
                {searchQuery.trim() && (
                  <div
                    data-testid="response-search-controls"
                    className="flex items-center gap-0.5 font-mono text-[11px] text-slate-300"
                  >
                    <span className="px-1">
                      {matchingLineIndices.length > 0
                        ? `${safeMatchIdx + 1} / ${matchingLineIndices.length}`
                        : "0 / 0"}
                    </span>
                    <button
                      type="button"
                      aria-label={t("res.searchPrev")}
                      disabled={matchingLineIndices.length === 0}
                      onClick={() =>
                        setActiveMatchIdx(
                          (idx) =>
                            (idx - 1 + matchingLineIndices.length) % matchingLineIndices.length,
                        )
                      }
                      className="rounded border border-[#1F2B42] bg-[#141E33] px-1 py-0.2 hover:text-[#22D3EE] disabled:opacity-40"
                    >
                      ↑
                    </button>
                    <button
                      type="button"
                      aria-label={t("res.searchNext")}
                      disabled={matchingLineIndices.length === 0}
                      onClick={() =>
                        setActiveMatchIdx((idx) => (idx + 1) % matchingLineIndices.length)
                      }
                      className="rounded border border-[#1F2B42] bg-[#141E33] px-1 py-0.2 hover:text-[#22D3EE] disabled:opacity-40"
                    >
                      ↓
                    </button>
                  </div>
                )}
              </div>

              <div className="flex min-w-48 flex-1 items-center gap-1">
                <select
                  aria-label={t("res.queryModeAria")}
                  value={effectiveQueryMode}
                  onChange={(e) => setQueryMode(e.target.value as QueryMode)}
                  className="radome-input shrink-0 rounded border border-[#1F2B42] bg-[#141E33] px-1.5 py-0.5 font-mono text-[12px] text-slate-200"
                >
                  <option value="jsonpath">JSONPath</option>
                  <option value="xpath">XPath</option>
                </select>
                <input
                  type="text"
                  aria-label={t("res.filterAria")}
                  value={pathExpr}
                  onChange={(e) => setPathExpr(e.target.value)}
                  placeholder={
                    effectiveQueryMode === "xpath"
                      ? t("res.xpathPlaceholder")
                      : t("res.jsonpathPlaceholder")
                  }
                  className="radome-input min-w-0 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-0.5 font-mono text-xs text-slate-100 placeholder:text-slate-500"
                />
              </div>
            </div>

            {filterResult && (
              <div
                data-testid="response-path-result"
                className="shrink-0 rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[13px]"
              >
                {filterResult.ok ? (
                  <div>
                    <span className="text-[#22D3EE]">
                      {t("res.matches", {
                        kind: filterResult.kind,
                        count: filterResult.matches.length,
                      })}{" "}
                    </span>
                    <span className="break-all text-slate-200">
                      {JSON.stringify(filterResult.matches)}
                    </span>
                  </div>
                ) : (
                  <div className="text-amber-300">
                    {t("res.filterError", {
                      kind: filterResult.kind,
                      error: filterResult.error ?? "",
                    })}
                  </div>
                )}
              </div>
            )}

            <div className="min-h-0 flex-1 overflow-hidden">
              {bodyView === "pretty" || bodyView === "raw" ? (
                <VirtualizedResponseViewer
                  key={response.executionId}
                  summary={response}
                  searchQuery={searchQuery}
                  prettyPrint={bodyView === "pretty"}
                  activeMatchLine={activeMatchLine}
                />
              ) : bodyView === "tree" ? (
                <JsonTreeViewer
                  key={response.executionId}
                  jsonText={activeBodyText}
                  onSelectJsonPath={(p) => setPathExpr(p)}
                />
              ) : bodyView === "hex" ? (
                <pre
                  data-testid="response-hex-dump"
                  className="h-full overflow-auto whitespace-pre rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[10px] leading-4 tracking-[-0.015em] text-slate-200"
                >
                  {hexDumpText}
                </pre>
              ) : bodyView === "html" ? (
                <iframe
                  sandbox=""
                  title={t("res.htmlTitle")}
                  srcDoc={htmlSrcDoc}
                  className="h-full w-full rounded border border-[#1F2B42] bg-white"
                />
              ) : (
                <div
                  data-testid="response-image-viewer"
                  className="flex h-full flex-col gap-2 rounded border border-[#1F2B42] bg-[#0F1626] p-3 text-xs text-slate-300"
                >
                  {imageKind === "raster" && payloadProtoUrl ? (
                    <>
                      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#1F2B42] pb-2 font-mono text-[13px]">
                        <div className="flex items-center gap-2">
                          <span className="rounded bg-[#141E33] px-2 py-0.5 text-slate-200">
                            {contentType.split(";")[0]}
                          </span>
                          <span>{response.totalBytes.toLocaleString()} B</span>
                          {imageNaturalSize && (
                            <span data-testid="image-dimensions-badge">
                              {imageNaturalSize.w}×{imageNaturalSize.h}
                            </span>
                          )}
                        </div>
                        <div className="flex items-center gap-1">
                          {([50, 100, 200] as const).map((z) => (
                            <button
                              key={z}
                              type="button"
                              aria-pressed={imageZoom === z}
                              onClick={() => setImageZoom(z)}
                              className={`rounded px-2 py-0.5 ${
                                imageZoom === z
                                  ? "bg-[#22D3EE] font-semibold text-[#0B1120]"
                                  : "bg-[#141E33] text-slate-300 hover:bg-[#1B2840]"
                              }`}
                            >
                              {z}%
                            </button>
                          ))}
                        </div>
                      </div>
                      <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto rounded bg-[#0B1120] p-4">
                        <img
                          src={payloadProtoUrl}
                          alt={t("res.imageAlt")}
                          onLoad={(e) => {
                            const img = e.currentTarget;
                            if (img.naturalWidth && img.naturalHeight) {
                              setImageNaturalSize({
                                w: img.naturalWidth,
                                h: img.naturalHeight,
                              });
                            }
                          }}
                          style={{
                            transform: `scale(${imageZoom / 100})`,
                            transformOrigin: "center",
                          }}
                          className="max-h-full max-w-full rounded border border-[#1F2B42] object-contain transition-transform"
                        />
                      </div>
                    </>
                  ) : imageKind === "svg" ? (
                    <>
                      <div className="flex items-center justify-between border-b border-[#1F2B42] pb-2 font-mono text-[13px]">
                        <div className="flex items-center gap-2">
                          <span className="rounded bg-[#141E33] px-2 py-0.5 text-slate-200">
                            {t("res.svgSandboxed")}
                          </span>
                          <span>{response.totalBytes.toLocaleString()} B</span>
                        </div>
                        {payloadProtoUrl && (
                          <a
                            href={payloadProtoUrl}
                            download={downloadFilename}
                            className="rounded border border-[#1F2B42] bg-[#141E33] px-2 py-0.5 text-slate-200 hover:bg-[#1B2840]"
                          >
                            {t("res.downloadSvg")}
                          </a>
                        )}
                      </div>
                      <iframe
                        sandbox=""
                        title={t("res.svgTitle")}
                        src={activeBodyText ? undefined : (payloadProtoUrl ?? undefined)}
                        srcDoc={activeBodyText || undefined}
                        className="min-h-0 w-full flex-1 rounded border border-[#1F2B42] bg-white"
                      />
                    </>
                  ) : imageKind === "unsupported_raster" ? (
                    <div
                      data-testid="unsupported-image-card"
                      className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center"
                    >
                      <span className="rounded border border-amber-700/70 bg-amber-950/40 px-2.5 py-0.5 font-mono text-xs font-semibold text-amber-200">
                        {contentType.split(";")[0]}
                      </span>
                      <div className="max-w-md text-slate-300">
                        {t("res.unsupportedImage", { ct: contentType.split(";")[0] ?? "" })}
                      </div>
                      <div className="rounded border border-[#1F2B42] bg-[#0B1120] px-4 py-2 font-mono text-[13px] text-slate-400">
                        <div>{t("res.sizeBytes", { bytes: response.totalBytes.toLocaleString() })}</div>
                        <div>SHA-256: {response.sha256Hex.slice(0, 24)}…</div>
                      </div>
                      {payloadProtoUrl && (
                        <a
                          href={payloadProtoUrl}
                          download={downloadFilename}
                          className="rounded bg-[#22D3EE] px-4 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                        >
                          {t("res.downloadFile", { name: downloadFilename })}
                        </a>
                      )}
                    </div>
                  ) : (
                    <div className="flex h-full flex-col items-center justify-center gap-2 text-center text-slate-400">
                      <div>
                        {t("res.contentType")}{" "}
                        <span className="font-mono text-slate-200">
                          {contentType || t("res.unknown")}
                        </span>
                      </div>
                      <div className="text-[13px] text-slate-500">{t("res.imageHint")}</div>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        ) : resTab === "waterfall" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-3 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2 font-mono text-[13px] text-slate-400">
              <span>{t("res.waterfall.total", { ms: response.timing.total_ms.toFixed(1) })}</span>
              <span>{t("res.waterfall.ttfb", { ms: response.timing.ttfb_ms.toFixed(1) })}</span>
              <span>{t("res.waterfall.redirects", { count: response.timing.redirects_followed })}</span>
            </div>
            <div className="space-y-2">
              {waterfallSegments.map((seg) => (
                <div key={seg.label} className="grid grid-cols-12 items-center gap-2">
                  <span className="col-span-3 text-slate-300">{seg.label}</span>
                  <div className="relative col-span-7 h-4 overflow-hidden rounded bg-[#0B1120]">
                    <div
                      className={`absolute top-0 bottom-0 rounded ${seg.colorClass}`}
                      style={{
                        left: `${seg.offsetPct}%`,
                        width: `${seg.widthPct}%`,
                      }}
                    />
                  </div>
                  <span className="col-span-2 text-right font-mono text-[13px] text-slate-400">
                    {seg.ms.toFixed(1)} ms
                  </span>
                </div>
              ))}
            </div>
            <div className="mt-2 space-y-1 rounded border border-[#1F2B42] bg-[#0B1120] p-2 font-mono text-[13px] text-slate-400">
              <div className="break-all">
                {t("res.waterfall.finalUrl", { url: response.finalUrl })}
              </div>
              <div data-testid="waterfall-sha256" className="break-all">
                SHA-256: {response.sha256Hex}
              </div>
              <div className="break-all">
                TLS: {response.timing.tls_version ?? "rustls (native roots)"}{" "}
                {response.timing.cert_subject ? `| Cert: ${response.timing.cert_subject}` : ""}
              </div>
            </div>
          </div>
        ) : resTab === "headers" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-2">
            <input
              type="text"
              aria-label={t("res.headers.filterAria")}
              value={headerFilter}
              onChange={(e) => setHeaderFilter(e.target.value)}
              placeholder={t("res.headers.filterPlaceholder")}
              className="radome-input rounded border border-[#1F2B42] bg-[#0F1626] px-2.5 py-1 text-xs text-slate-100"
            />
            <div className="min-h-0 flex-1 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-xs">
              {response.headers
                .filter(([k, v]) =>
                  `${k} ${v}`.toLowerCase().includes(headerFilter.trim().toLowerCase()),
                )
                .map(([k, v], idx) => (
                  <div key={`${k}-${idx}`} className="flex gap-2 border-b border-[#1F2B42] py-1">
                    <span className="w-60 shrink-0 text-[#22D3EE]">{k}</span>
                    <span className="break-all text-slate-300">{v}</span>
                  </div>
                ))}
            </div>
          </div>
        ) : resTab === "tests" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs">
            <div className="space-y-1.5">
              <div className="font-semibold text-slate-200">
                {t("res.tests.heading", {
                  passed: passedAssertions,
                  total: assertionResults.length,
                })}
              </div>
              {assertionResults.length === 0 ? (
                <div className="text-slate-500">{t("res.tests.empty")}</div>
              ) : (
                assertionResults.map((res) => (
                  <div
                    key={res.ruleId}
                    className={`rounded border px-2.5 py-1.5 font-mono text-[13px] ${
                      res.passed
                        ? "border-emerald-900/70 bg-emerald-950/30 text-emerald-200"
                        : "border-rose-900/70 bg-rose-950/30 text-rose-200"
                    }`}
                  >
                    {res.message}
                  </div>
                ))
              )}
            </div>

            <div className="space-y-1.5 border-t border-[#1F2B42] pt-2">
              <div className="font-semibold text-slate-200">{t("res.tests.consoleHeading")}</div>
              {scriptReports.length === 0 ? (
                <div className="text-slate-500">{t("res.tests.consoleEmpty")}</div>
              ) : (
                scriptReports.map((rep, idx) => (
                  <div
                    key={`${rep.phase}-${idx}`}
                    className="rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[13px]"
                  >
                    <div className="flex justify-between text-slate-400">
                      <span>
                        [{rep.phase}] {rep.durationMs.toFixed(1)} ms
                      </span>
                      <span>
                        {t("res.tests.limit", { mb: rep.memoryLimitMb, ms: rep.timeoutMs })}
                      </span>
                    </div>
                    {rep.logs.map((line, i) => (
                      <div key={i} className="text-slate-200">
                        {line}
                      </div>
                    ))}
                    {rep.error && <div className="text-rose-300">{rep.error}</div>}
                  </div>
                ))
              )}
            </div>
          </div>
        ) : (
          <div className="flex min-h-0 flex-1 flex-col gap-2 text-xs">
            <div className="flex items-center gap-2">
              <span className="shrink-0 text-slate-400">{t("res.diff.baseline")}</span>
              <select
                aria-label={t("res.diff.baselineAria")}
                value={baselineEntry?.executionId ?? ""}
                onChange={(e) => setDiffBaselineId(e.target.value || null)}
                className="radome-input min-w-44 flex-1 rounded border border-[#1F2B42] bg-[#0F1626] px-2 py-1 font-mono text-xs"
              >
                {history.map((h) => (
                  <option key={h.executionId} value={h.executionId}>
                    {h.executionId} ({h.method} {h.status} — {h.url})
                  </option>
                ))}
              </select>
            </div>
            <div className="min-h-0 flex-1 overflow-auto rounded border border-[#1F2B42] bg-[#0F1626] p-2 font-mono text-[13px]">
              {!baselineEntry ? (
                <div className="py-6 text-center text-slate-500">{t("res.diff.needTwo")}</div>
              ) : diffEntries.length === 0 ? (
                <div className="py-6 text-center text-emerald-400">{t("res.diff.noDiff")}</div>
              ) : (
                diffEntries.map((d, idx) => (
                  <div
                    key={`${d.path}-${idx}`}
                    className={`mb-1 rounded px-2 py-1 ${
                      d.kind === "added"
                        ? "bg-emerald-950/40 text-emerald-200"
                        : d.kind === "removed"
                          ? "bg-rose-950/40 text-rose-200"
                          : "bg-amber-950/40 text-amber-200"
                    }`}
                  >
                    <span className="font-semibold">{d.path}</span> ({d.kind}):{" "}
                    {d.left && <span className="line-through opacity-75">{d.left}</span>}{" "}
                    {d.right && <span>→ {d.right}</span>}
                  </div>
                ))
              )}
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
