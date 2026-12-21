import { useEffect, useMemo, useState } from "react";
import { VirtualizedResponseViewer } from "./VirtualizedResponseViewer";
import {
  buildPayloadProtocolUrl,
  classifyImageContentType,
  computeStructuralDiff,
  computeWaterfallSegments,
  evaluateJsonPath,
  evaluateXPath,
  formatHexDump,
  getPayloadTransferBadgeLabel,
  getPayloadTransferMode,
  getResponseContentType,
  shouldDownloadViaPayloadProtocol,
} from "../lib/responseUtils";
import { fetchPayloadLines } from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";

type ResponseTab = "body" | "waterfall" | "headers" | "tests" | "diff";
type BodyViewMode = "pretty" | "raw" | "hex" | "html" | "image";
type QueryMode = "jsonpath" | "xpath";

export function ResponsePane() {
  const { response, assertionResults, scriptReports, history, diffBaselineId, setDiffBaselineId } =
    useRadomeStore();

  const [resTab, setResTab] = useState<ResponseTab>("body");
  const [bodyView, setBodyView] = useState<BodyViewMode>("pretty");
  const [searchQuery, setSearchQuery] = useState("");
  const [queryMode, setQueryMode] = useState<QueryMode>("jsonpath");
  const [pathExpr, setPathExpr] = useState("");
  const [headerFilter, setHeaderFilter] = useState("");
  const [imageZoom, setImageZoom] = useState<50 | 100 | 200>(100);
  const [imageNaturalSize, setImageNaturalSize] = useState<{ w: number; h: number } | null>(null);
  const [copiedBody, setCopiedBody] = useState(false);

  useEffect(() => {
    setImageNaturalSize(null);
  }, [response?.executionId]);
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
    return formatHexDump(activeBodyText);
  }, [bodyView, activeBodyText]);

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

  const transferMode = response ? getPayloadTransferMode(response) : "inline";
  const contentType = response ? getResponseContentType(response.headers) : "";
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
      return '<p>Buffered payload (&gt;64 KiB, &le;256 KiB) fetched via Range IPC. Click "Load First 200 Lines" to preview.</p>';
    }
    if (transferMode === "spilled") {
      return '<p>Preview unavailable for spilled payloads (&gt;256 KiB). Click "Load First 200 Lines" for a safe partial preview.</p>';
    }
    return "<p>Response body is empty.</p>";
  }, [response, activeBodyText, transferMode]);

  return (
    <section className="radome-surface-canvas flex min-h-0 flex-col bg-[#0B1120] p-3">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2 border-b border-[#24324E] pb-2 text-xs">
        <div className="flex flex-wrap items-center gap-1">
          {(
            [
              ["body", "Body"],
              ["waterfall", "Waterfall"],
              ["headers", `Headers (${response?.headers.length ?? 0})`],
              ["tests", `Tests (${passedAssertions}/${assertionResults.length})`],
              ["diff", "Diff"],
            ] as Array<[ResponseTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={resTab === id}
              onClick={() => setResTab(id)}
              className={`rounded-md px-2.5 py-1 font-medium transition-colors ${
                resTab === id
                  ? "border-b-2 border-[#22D3EE] bg-[#131D33] text-white"
                  : "text-slate-400 hover:bg-[#0F172A] hover:text-slate-200"
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        {response && (
          <div className="flex flex-wrap items-center gap-2 font-mono text-[11px] text-slate-400">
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
              className="rounded border border-[#24324E] bg-[#131D33] px-1.5 py-0.5 text-slate-200"
            >
              {getPayloadTransferBadgeLabel(response)}
            </span>
          </div>
        )}
      </div>

      <div className="flex min-h-0 flex-1 flex-col">
        {!response ? (
          <div className="flex h-full flex-col items-center justify-center gap-2 text-center text-sm text-slate-400">
            <img
              src="/radome-icon.png"
              alt="Radome"
              className="h-12 w-12 rounded-2xl border border-[#24324E] opacity-70"
            />
            <div>
              Send a request to inspect streaming response, timing waterfall, assertions, images, and diff.
            </div>
          </div>
        ) : resTab === "body" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-2">
            <div className="flex flex-wrap items-center gap-1.5 text-xs">
              <div className="flex items-center gap-1">
                {(["pretty", "raw", "hex", "html", "image"] as BodyViewMode[]).map((mode) => (
                  <button
                    key={mode}
                    type="button"
                    aria-pressed={bodyView === mode}
                    onClick={() => setBodyView(mode)}
                    className={`rounded px-2 py-0.5 uppercase ${
                      bodyView === mode
                        ? "bg-[#22D3EE]/20 text-[#22D3EE] ring-1 ring-[#22D3EE]/50"
                        : "bg-[#131D33] text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {mode}
                  </button>
                ))}
              </div>
              <input
                type="text"
                aria-label="Search response"
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="Search lines..."
                className="radome-input w-28 rounded border border-[#24324E] bg-[#0F172A] px-2 py-0.5 text-xs text-slate-100 placeholder:text-slate-500"
              />
              <div className="flex min-w-0 flex-1 items-center gap-1">
                <select
                  aria-label="Query filter mode"
                  value={effectiveQueryMode}
                  onChange={(e) => setQueryMode(e.target.value as QueryMode)}
                  className="radome-input shrink-0 rounded border border-[#24324E] bg-[#131D33] px-1.5 py-0.5 font-mono text-[11px] text-slate-200"
                >
                  <option value="jsonpath">JSONPath</option>
                  <option value="xpath">XPath</option>
                </select>
                <input
                  type="text"
                  aria-label="JSONPath or XPath filter"
                  value={pathExpr}
                  onChange={(e) => setPathExpr(e.target.value)}
                  placeholder={effectiveQueryMode === "xpath" ? "XPath (e.g. //item/name)" : "JSONPath (e.g. $.ok)"}
                  className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0F172A] px-2 py-0.5 font-mono text-xs text-slate-100 placeholder:text-slate-500"
                />
              </div>
              <button
                type="button"
                disabled={!activeBodyText}
                onClick={() => void handleCopyBody()}
                className="shrink-0 rounded border border-[#24324E] bg-[#131D33] px-2 py-0.5 text-[11px] text-slate-200 hover:bg-[#1E293B] disabled:opacity-40"
              >
                {copiedBody ? "Copied" : "Copy Body"}
              </button>
              <button
                type="button"
                onClick={handleDownloadInline}
                className="shrink-0 rounded border border-[#24324E] bg-[#131D33] px-2 py-0.5 text-[11px] text-cyan-300 hover:bg-[#1E293B]"
              >
                Download
              </button>
              {response.previewText === null && (bodyView === "hex" || bodyView === "html") && (
                <button
                  type="button"
                  onClick={() => void handleLoadPreviewSample()}
                  className="shrink-0 rounded border border-[#24324E] px-2 py-0.5 text-[11px] text-slate-200 hover:bg-[#131D33]"
                >
                  Load First 200 Lines
                </button>
              )}
            </div>

            {filterResult && (
              <div
                data-testid="response-path-result"
                className="rounded border border-[#24324E] bg-[#0F172A] p-2 font-mono text-[11px]"
              >
                {filterResult.ok ? (
                  <div>
                    <span className="text-[#22D3EE]">
                      {filterResult.kind} matches ({filterResult.matches.length}):{" "}
                    </span>
                    <span className="break-all text-slate-200">
                      {JSON.stringify(filterResult.matches)}
                    </span>
                  </div>
                ) : (
                  <div className="text-amber-300">
                    {filterResult.kind} error: {filterResult.error}
                  </div>
                )}
              </div>
            )}

            <div className="min-h-0 flex-1">
              {bodyView === "pretty" || bodyView === "raw" ? (
                <VirtualizedResponseViewer
                  key={response.executionId}
                  summary={response}
                  searchQuery={searchQuery}
                  prettyPrint={bodyView === "pretty"}
                />
              ) : bodyView === "hex" ? (
                <pre className="h-full overflow-auto rounded border border-[#24324E] bg-[#0F172A] p-2.5 font-mono text-[11px] leading-5 text-slate-200">
                  {hexDumpText}
                </pre>
              ) : bodyView === "html" ? (
                <iframe
                  sandbox=""
                  title="Secure HTML Preview"
                  srcDoc={htmlSrcDoc}
                  className="h-full w-full rounded border border-[#24324E] bg-white"
                />
              ) : (
                <div
                  data-testid="response-image-viewer"
                  className="flex h-full flex-col gap-2 rounded border border-[#24324E] bg-[#0F172A] p-3 text-xs text-slate-300"
                >
                  {imageKind === "raster" && payloadProtoUrl ? (
                    <>
                      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#24324E] pb-2 font-mono text-[11px]">
                        <div className="flex items-center gap-2">
                          <span className="rounded bg-[#131D33] px-2 py-0.5 text-cyan-300">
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
                                  : "bg-[#131D33] text-slate-300 hover:bg-[#1E293B]"
                              }`}
                            >
                              {z}%
                            </button>
                          ))}
                          <a
                            href={payloadProtoUrl}
                            download={downloadFilename}
                            className="ml-1 rounded border border-[#24324E] bg-[#131D33] px-2 py-0.5 text-cyan-300 hover:bg-[#1E293B]"
                          >
                            Download
                          </a>
                        </div>
                      </div>
                      <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto rounded bg-[#0B1120] p-4">
                        <img
                          src={payloadProtoUrl}
                          alt="Response image preview"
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
                          className="max-h-full max-w-full rounded border border-[#24324E] object-contain transition-transform"
                        />
                      </div>
                    </>
                  ) : imageKind === "svg" ? (
                    <>
                      <div className="flex items-center justify-between border-b border-[#24324E] pb-2 font-mono text-[11px]">
                        <div className="flex items-center gap-2">
                          <span className="rounded bg-[#6366F1]/25 px-2 py-0.5 text-indigo-200">
                            image/svg+xml (Sandboxed)
                          </span>
                          <span>{response.totalBytes.toLocaleString()} B</span>
                        </div>
                        {payloadProtoUrl && (
                          <a
                            href={payloadProtoUrl}
                            download={downloadFilename}
                            className="rounded border border-[#24324E] bg-[#131D33] px-2 py-0.5 text-cyan-300 hover:bg-[#1E293B]"
                          >
                            Download SVG
                          </a>
                        )}
                      </div>
                      <iframe
                        sandbox=""
                        title="Secure SVG Preview"
                        src={activeBodyText ? undefined : (payloadProtoUrl ?? undefined)}
                        srcDoc={activeBodyText || undefined}
                        className="min-h-0 w-full flex-1 rounded border border-[#24324E] bg-white"
                      />
                    </>
                  ) : imageKind === "unsupported_raster" ? (
                    <div
                      data-testid="unsupported-image-card"
                      className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center"
                    >
                      <span className="rounded-full border border-amber-700/70 bg-amber-950/40 px-3 py-1 font-mono text-xs font-semibold text-amber-200">
                        {contentType.split(";")[0]}
                      </span>
                      <div className="max-w-md text-slate-300">
                        This image format (<code className="font-mono">{contentType.split(";")[0]}</code>) is not natively decoded by Chromium/WebKit engines. Payload integrity was verified by Rust core.
                      </div>
                      <div className="rounded border border-[#24324E] bg-[#0B1120] px-4 py-2 font-mono text-[11px] text-slate-400">
                        <div>Size: {response.totalBytes.toLocaleString()} bytes</div>
                        <div>SHA-256: {response.sha256Hex.slice(0, 24)}…</div>
                      </div>
                      {payloadProtoUrl && (
                        <a
                          href={payloadProtoUrl}
                          download={downloadFilename}
                          className="rounded bg-[#22D3EE] px-4 py-1.5 font-semibold text-[#0B1120] hover:bg-cyan-300"
                        >
                          Download {downloadFilename}
                        </a>
                      )}
                    </div>
                  ) : (
                    <div className="flex h-full flex-col items-center justify-center gap-2 text-center text-slate-400">
                      <div>
                        Content-Type:{" "}
                        <span className="font-mono text-slate-200">
                          {contentType || "unknown"}
                        </span>
                      </div>
                      <div className="text-[11px] text-slate-500">
                        Image viewer streams `image/*` binaries via `convertFileSrc` / `radome-payload://` without JSON serialization.
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        ) : resTab === "waterfall" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto rounded border border-[#24324E] bg-[#0F172A] p-3 text-xs">
            <div className="flex items-center justify-between font-mono text-[11px] text-slate-400">
              <span>Total: {response.timing.total_ms.toFixed(1)} ms</span>
              <span>TTFB: {response.timing.ttfb_ms.toFixed(1)} ms</span>
              <span>Redirects: {response.timing.redirects_followed}</span>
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
                  <span className="col-span-2 text-right font-mono text-[11px] text-slate-400">
                    {seg.ms.toFixed(1)} ms
                  </span>
                </div>
              ))}
            </div>
            <div className="mt-2 rounded border border-[#24324E] bg-[#0B1120] p-2 font-mono text-[11px] text-slate-400">
              <div>Final URL: {response.finalUrl}</div>
              <div>SHA-256: {response.sha256Hex}</div>
              <div>
                TLS: {response.timing.tls_version ?? "rustls (native roots)"}{" "}
                {response.timing.cert_subject ? `| Cert: ${response.timing.cert_subject}` : ""}
              </div>
            </div>
          </div>
        ) : resTab === "headers" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-2">
            <input
              type="text"
              aria-label="Filter response headers"
              value={headerFilter}
              onChange={(e) => setHeaderFilter(e.target.value)}
              placeholder="Filter headers..."
              className="radome-input rounded border border-[#24324E] bg-[#0F172A] px-2.5 py-1 text-xs text-slate-100"
            />
            <div className="min-h-0 flex-1 overflow-auto rounded border border-[#24324E] bg-[#0F172A] p-2 font-mono text-xs">
              {response.headers
                .filter(([k, v]) =>
                  `${k} ${v}`.toLowerCase().includes(headerFilter.trim().toLowerCase()),
                )
                .map(([k, v], idx) => (
                  <div key={`${k}-${idx}`} className="flex gap-2 border-b border-[#1E293B] py-1">
                    <span className="w-48 shrink-0 text-[#22D3EE]">{k}</span>
                    <span className="break-all text-slate-300">{v}</span>
                  </div>
                ))}
            </div>
          </div>
        ) : resTab === "tests" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs">
            <div className="space-y-1.5">
              <div className="font-semibold text-slate-200">
                Declarative Assertions ({passedAssertions}/{assertionResults.length} passed)
              </div>
              {assertionResults.length === 0 ? (
                <div className="text-slate-500">No enabled assertions.</div>
              ) : (
                assertionResults.map((res) => (
                  <div
                    key={res.ruleId}
                    className={`rounded border px-2.5 py-1.5 font-mono text-[11px] ${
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

            <div className="space-y-1.5 border-t border-[#24324E] pt-2">
              <div className="font-semibold text-slate-200">QuickJS Sandbox Console</div>
              {scriptReports.length === 0 ? (
                <div className="text-slate-500">
                  Run a Pre/Post script from the Scripts tab to inspect sandbox logs (32 MiB / 3,000 ms).
                </div>
              ) : (
                scriptReports.map((rep, idx) => (
                  <div
                    key={`${rep.phase}-${idx}`}
                    className="rounded border border-[#24324E] bg-[#0F172A] p-2 font-mono text-[11px]"
                  >
                    <div className="flex justify-between text-slate-400">
                      <span>
                        [{rep.phase}] {rep.durationMs.toFixed(1)} ms
                      </span>
                      <span>
                        Limit: {rep.memoryLimitMb} MiB / {rep.timeoutMs} ms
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
              <span className="text-slate-400">Compare against baseline:</span>
              <select
                aria-label="Diff baseline execution"
                value={baselineEntry?.executionId ?? ""}
                onChange={(e) => setDiffBaselineId(e.target.value || null)}
                className="radome-input min-w-0 flex-1 rounded border border-[#24324E] bg-[#0F172A] px-2 py-1 font-mono text-xs"
              >
                {history.map((h) => (
                  <option key={h.executionId} value={h.executionId}>
                    {h.executionId} ({h.method} {h.status} — {h.url})
                  </option>
                ))}
              </select>
            </div>
            <div className="min-h-0 flex-1 overflow-auto rounded border border-[#24324E] bg-[#0F172A] p-2 font-mono text-[11px]">
              {!baselineEntry ? (
                <div className="py-6 text-center text-slate-500">
                  Send at least two requests to compare structural JSON diffs.
                </div>
              ) : diffEntries.length === 0 ? (
                <div className="py-6 text-center text-emerald-400">
                  No structural differences detected.
                </div>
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
