import { useMemo, useState } from "react";
import { VirtualizedResponseViewer } from "./VirtualizedResponseViewer";
import { SAFE_IMAGE_PREVIEW_MIME_TYPES, formatByteSize } from "../lib/mediaTypes";
import {
  buildPayloadProtocolUrl,
  computeStructuralDiff,
  computeWaterfallSegments,
  evaluateJsonPath,
  formatHexDump,
  getPayloadTransferBadgeLabel,
  getPayloadTransferMode,
  getResponseContentType,
  getResponseMimeType,
} from "../lib/responseUtils";
import { fetchPayloadLines } from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";

type ResponseTab = "body" | "waterfall" | "headers" | "tests" | "diff";
type BodyViewMode = "pretty" | "raw" | "hex" | "html" | "image";

export function ResponsePane() {
  const { response, assertionResults, scriptReports, history, diffBaselineId, setDiffBaselineId } =
    useRadomeStore();

  const [resTab, setResTab] = useState<ResponseTab>("body");
  const [bodyView, setBodyView] = useState<BodyViewMode>("pretty");
  const [searchQuery, setSearchQuery] = useState("");
  const [jsonPathExpr, setJsonPathExpr] = useState("");
  const [headerFilter, setHeaderFilter] = useState("");
  const [rangedPreviewSample, setRangedPreviewSample] = useState<{
    executionId: string;
    text: string;
  } | null>(null);
  const [imageDims, setImageDims] = useState<{
    executionId: string;
    width: number;
    height: number;
  } | null>(null);
  const [imageErrorId, setImageErrorId] = useState<string | null>(null);

  const activeBodyText = useMemo(() => {
    if (!response) return "";
    if (response.previewText !== null) return response.previewText;
    if (rangedPreviewSample && rangedPreviewSample.executionId === response.executionId) {
      return rangedPreviewSample.text;
    }
    return "";
  }, [response, rangedPreviewSample]);

  const jsonPathResult = useMemo(() => {
    if (!jsonPathExpr.trim() || !activeBodyText) {
      return null;
    }
    return evaluateJsonPath(activeBodyText, jsonPathExpr);
  }, [activeBodyText, jsonPathExpr]);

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
      // Errors are visible in the virtualized viewer; ignore silent preview errors.
    }
  };

  const transferMode = response ? getPayloadTransferMode(response) : "inline";
  const contentType = response ? getResponseContentType(response.headers) : "";
  const mimeType = response ? getResponseMimeType(response.headers) : "";
  const isImageResponse = mimeType.startsWith("image/");
  const isSvgResponse = mimeType === "image/svg+xml";
  const canPreviewImage = SAFE_IMAGE_PREVIEW_MIME_TYPES.has(mimeType);
  const payloadProtoUrl = response ? buildPayloadProtocolUrl(response.executionId) : null;
  const imageDimensions =
    response && imageDims?.executionId === response.executionId ? imageDims : null;
  const imageLoadFailed =
    response !== null && imageErrorId !== null && imageErrorId === response.executionId;

  const handleImageLoad = (executionId: string, img: HTMLImageElement) => {
    setImageDims({
      executionId,
      width: img.naturalWidth,
      height: img.naturalHeight,
    });
  };

  const htmlSrcDoc = useMemo(() => {
    if (!response) return "";
    if (activeBodyText) return activeBodyText;
    if (transferMode === "range") {
      return "<p>Buffered payload (&gt;64 KiB, &le;256 KiB) fetched via Range IPC. Click \"Load First 200 Lines\" to preview.</p>";
    }
    if (transferMode === "spilled") {
      return "<p>Preview unavailable for spilled payloads (&gt;256 KiB). Click \"Load First 200 Lines\" for a safe partial preview.</p>";
    }
    return "<p>Response body is empty.</p>";
  }, [response, activeBodyText, transferMode]);

  return (
    <section className="flex min-h-0 flex-col p-3">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2 border-b border-zinc-800 pb-2 text-xs">
        <div className="flex flex-wrap items-center gap-1">
          {(
            [
              ["body", "Body"],
              ["waterfall", "Waterfall"],
              ["headers", `Headers (${response?.headers.length ?? 0})`],
              [
                "tests",
                `Tests (${passedAssertions}/${assertionResults.length})`,
              ],
              ["diff", "Diff"],
            ] as Array<[ResponseTab, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              aria-pressed={resTab === id}
              onClick={() => setResTab(id)}
              className={`rounded px-2 py-1 ${
                resTab === id ? "bg-zinc-800 text-white" : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              {label}
            </button>
          ))}
        </div>

        {response && (
          <div className="flex flex-wrap items-center gap-2.5 font-mono text-[11px] text-zinc-400">
            <span
              className={
                response.status < 400
                  ? "font-semibold text-emerald-400"
                  : "font-semibold text-amber-400"
              }
            >
              {response.status}
            </span>
            <span>{response.timing.total_ms.toFixed(1)} ms</span>
            <span>{response.totalBytes.toLocaleString()} B</span>
            <span
              data-testid="payload-transfer-badge"
              title={`SHA-256: ${response.sha256Hex}`}
              className="rounded bg-zinc-800 px-1.5 py-0.5 text-zinc-200"
            >
              {getPayloadTransferBadgeLabel(response)}
            </span>
          </div>
        )}
      </div>

      <div className="flex min-h-0 flex-1 flex-col">
        {!response ? (
          <div className="flex h-full items-center justify-center text-sm text-zinc-400">
            Send a request to inspect streaming response, timing waterfall, assertions, and diff.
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
                        ? "bg-indigo-600/30 text-indigo-200"
                        : "bg-zinc-900 text-zinc-400 hover:text-zinc-200"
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
                className="w-32 rounded border border-zinc-800 bg-zinc-900 px-2 py-0.5 text-xs text-zinc-100 placeholder:text-zinc-500"
              />
              <input
                type="text"
                aria-label="JSONPath filter"
                value={jsonPathExpr}
                onChange={(e) => setJsonPathExpr(e.target.value)}
                placeholder="JSONPath (e.g. $.ok)"
                className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-0.5 font-mono text-xs text-zinc-100 placeholder:text-zinc-500"
              />
              {response.previewText === null && (bodyView === "hex" || bodyView === "html") && (
                <button
                  type="button"
                  onClick={() => void handleLoadPreviewSample()}
                  className="shrink-0 rounded border border-zinc-700 px-2 py-0.5 text-[11px] text-zinc-200 hover:bg-zinc-800"
                >
                  Load First 200 Lines
                </button>
              )}
            </div>

            {jsonPathResult && (
              <div className="rounded border border-zinc-800 bg-zinc-900/70 p-2 font-mono text-[11px]">
                {jsonPathResult.ok ? (
                  <div>
                    <span className="text-indigo-300">
                      JSONPath matches ({jsonPathResult.matches.length}):{" "}
                    </span>
                    <span className="break-all text-zinc-200">
                      {JSON.stringify(jsonPathResult.matches)}
                    </span>
                  </div>
                ) : (
                  <div className="text-amber-300">JSONPath error: {jsonPathResult.error}</div>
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
                <pre className="h-full overflow-auto rounded border border-zinc-800 bg-zinc-950 p-2.5 font-mono text-[11px] leading-5 text-zinc-200">
                  {hexDumpText}
                </pre>
              ) : bodyView === "html" ? (
                <iframe
                  sandbox=""
                  title="Secure HTML Preview"
                  srcDoc={htmlSrcDoc}
                  className="h-full w-full rounded border border-zinc-800 bg-white"
                />
              ) : (
                <div className="flex h-full flex-col items-center justify-center gap-3 rounded border border-zinc-800 bg-zinc-950 p-4 text-xs text-zinc-400">
                  {isImageResponse && isSvgResponse ? (
                    <div
                      data-testid="response-image-svg-notice"
                      role="note"
                      className="max-w-lg space-y-2 text-center"
                    >
                      <div className="font-semibold text-amber-300">SVG preview disabled</div>
                      <p>
                        SVG is not rendered inline for security reasons (XSS protection); inspect
                        via Hex/Body.
                      </p>
                      <div className="font-mono text-[11px] text-zinc-500">
                        Content-Type:{" "}
                        <span className="text-zinc-300">{contentType || mimeType || "unknown"}</span>{" "}
                        · {formatByteSize(response.totalBytes)}
                      </div>
                    </div>
                  ) : isImageResponse && canPreviewImage && payloadProtoUrl ? (
                    imageLoadFailed ? (
                      <div
                        data-testid="response-image-error"
                        role="alert"
                        className="max-w-lg space-y-2 text-center"
                      >
                        <div className="font-semibold text-rose-300">
                          Image preview failed to load
                        </div>
                        <p>
                          The WebView could not render this{" "}
                          <span className="font-mono text-zinc-300">{mimeType}</span> image. The
                          format may be unsupported or the payload may be corrupted; inspect the
                          payload via Hex or Body.
                        </p>
                        <div className="font-mono text-[11px] text-zinc-500">
                          Content-Type:{" "}
                          <span className="text-zinc-300">{contentType || mimeType}</span> ·{" "}
                          {formatByteSize(response.totalBytes)}
                        </div>
                      </div>
                    ) : (
                      <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2.5">
                        <img
                          key={response.executionId}
                          data-testid="response-image-preview"
                          src={payloadProtoUrl}
                          alt="Response image preview"
                          onLoad={(e) =>
                            handleImageLoad(response.executionId, e.currentTarget)
                          }
                          onError={() => setImageErrorId(response.executionId)}
                          className="max-h-full max-w-full rounded border border-zinc-800 object-contain"
                        />
                        <div
                          data-testid="response-image-meta"
                          className="flex flex-wrap items-center justify-center gap-x-3 gap-y-1 font-mono text-[11px] text-zinc-400"
                        >
                          <span>
                            Content-Type:{" "}
                            <span className="text-zinc-200">{contentType || mimeType}</span>
                          </span>
                          <span>
                            Size:{" "}
                            <span className="text-zinc-200">
                              {formatByteSize(response.totalBytes)}
                            </span>
                          </span>
                          <span data-testid="response-image-dimensions">
                            {imageDimensions
                              ? `Dimensions: ${imageDimensions.width}×${imageDimensions.height}`
                              : "Dimensions: pending…"}
                          </span>
                        </div>
                      </div>
                    )
                  ) : isImageResponse ? (
                    <div
                      data-testid="response-image-unsupported"
                      className="max-w-lg space-y-2 text-center"
                    >
                      <div className="font-semibold text-amber-300">
                        Image preview unavailable
                      </div>
                      <p>
                        Inline preview is not supported for{" "}
                        <span className="font-mono text-zinc-300">
                          {mimeType || "this image type"}
                        </span>
                        . Use Hex or Body to inspect the payload.
                      </p>
                      <div className="font-mono text-[11px] text-zinc-500">
                        Content-Type:{" "}
                        <span className="text-zinc-300">{contentType || "unknown"}</span> ·{" "}
                        {formatByteSize(response.totalBytes)}
                      </div>
                    </div>
                  ) : (
                    <div
                      data-testid="response-image-unsupported"
                      className="max-w-lg space-y-2 text-center"
                    >
                      <div className="font-semibold text-zinc-300">
                        No image preview available
                      </div>
                      <p>
                        This response is not an image (Content-Type:{" "}
                        <span className="font-mono text-zinc-300">
                          {contentType || "unknown"}
                        </span>
                        ). Switch to Body or Hex to inspect the payload.
                      </p>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        ) : resTab === "waterfall" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-3 text-xs">
            <div className="flex items-center justify-between font-mono text-[11px] text-zinc-400">
              <span>Total: {response.timing.total_ms.toFixed(1)} ms</span>
              <span>TTFB: {response.timing.ttfb_ms.toFixed(1)} ms</span>
              <span>Redirects: {response.timing.redirects_followed}</span>
            </div>
            <div className="space-y-2">
              {waterfallSegments.map((seg) => (
                <div key={seg.label} className="grid grid-cols-12 items-center gap-2">
                  <span className="col-span-3 text-zinc-300">{seg.label}</span>
                  <div className="relative col-span-7 h-4 overflow-hidden rounded bg-zinc-900">
                    <div
                      className={`absolute top-0 bottom-0 rounded ${seg.colorClass}`}
                      style={{
                        left: `${seg.offsetPct}%`,
                        width: `${seg.widthPct}%`,
                      }}
                    />
                  </div>
                  <span className="col-span-2 text-right font-mono text-[11px] text-zinc-400">
                    {seg.ms.toFixed(1)} ms
                  </span>
                </div>
              ))}
            </div>
            <div className="mt-2 rounded border border-zinc-800 bg-zinc-900/50 p-2 font-mono text-[11px] text-zinc-400">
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
              className="rounded border border-zinc-800 bg-zinc-900 px-2.5 py-1 text-xs text-zinc-100"
            />
            <div className="min-h-0 flex-1 overflow-auto rounded border border-zinc-800 p-2 font-mono text-xs">
              {response.headers
                .filter(([k, v]) =>
                  `${k} ${v}`.toLowerCase().includes(headerFilter.trim().toLowerCase()),
                )
                .map(([k, v], idx) => (
                  <div key={`${k}-${idx}`} className="flex gap-2 border-b border-zinc-900 py-1">
                    <span className="w-48 shrink-0 text-indigo-300">{k}</span>
                    <span className="break-all text-zinc-300">{v}</span>
                  </div>
                ))}
            </div>
          </div>
        ) : resTab === "tests" ? (
          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto text-xs">
            <div className="space-y-1.5">
              <div className="font-semibold text-zinc-200">
                Declarative Assertions ({passedAssertions}/{assertionResults.length} passed)
              </div>
              {assertionResults.length === 0 ? (
                <div className="text-zinc-500">No enabled assertions.</div>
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

            <div className="space-y-1.5 border-t border-zinc-800 pt-2">
              <div className="font-semibold text-zinc-200">QuickJS Sandbox Console</div>
              {scriptReports.length === 0 ? (
                <div className="text-zinc-500">
                  Run a Pre/Post script from the Scripts tab to inspect sandbox logs (32 MiB / 3,000 ms).
                </div>
              ) : (
                scriptReports.map((rep, idx) => (
                  <div
                    key={`${rep.phase}-${idx}`}
                    className="rounded border border-zinc-800 bg-zinc-900/60 p-2 font-mono text-[11px]"
                  >
                    <div className="flex justify-between text-zinc-400">
                      <span>
                        [{rep.phase}] {rep.durationMs.toFixed(1)} ms
                      </span>
                      <span>
                        Limit: {rep.memoryLimitMb} MiB / {rep.timeoutMs} ms
                      </span>
                    </div>
                    {rep.logs.map((line, i) => (
                      <div key={i} className="text-zinc-200">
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
              <span className="text-zinc-400">Compare against baseline:</span>
              <select
                aria-label="Diff baseline execution"
                value={baselineEntry?.executionId ?? ""}
                onChange={(e) => setDiffBaselineId(e.target.value || null)}
                className="min-w-0 flex-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 font-mono text-xs"
              >
                {history.map((h) => (
                  <option key={h.executionId} value={h.executionId}>
                    {h.executionId} ({h.method} {h.status} — {h.url})
                  </option>
                ))}
              </select>
            </div>
            <div className="min-h-0 flex-1 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-[11px]">
              {!baselineEntry ? (
                <div className="py-6 text-center text-zinc-500">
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
