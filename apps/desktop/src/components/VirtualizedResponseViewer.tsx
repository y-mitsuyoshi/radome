import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  MAX_CACHED_PAGES,
  PAYLOAD_PAGE_SIZE,
  computeRequiredPages,
  selectPagesToRetain,
  splitPayloadLines,
} from "../lib/payloadRange";
import { getResponseContentType, tryPrettyResponseBody } from "../lib/responseUtils";
import { fetchPayloadLines, type ExecutionSummary } from "../lib/tauri";
import { useI18n } from "../lib/useI18n";

interface VirtualizedResponseViewerProps {
  summary: ExecutionSummary;
  searchQuery?: string;
  prettyPrint?: boolean;
  activeMatchLine?: number | null;
}

type PageState =
  | { status: "ready"; lines: string[] }
  | { status: "error"; message: string };

function describeError(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/**
 * Enforces a bounded page cache (<= MAX_CACHED_PAGES <= 48) combining
 * visible-window protection with LRU recency ordering so scrolling 100 MiB+
 * spilled payloads never grows WebView JS heap unbounded.
 */
function prunePageCache(
  pages: Map<number, PageState>,
  requiredPageIndices: readonly number[],
): Map<number, PageState> {
  if (pages.size <= MAX_CACHED_PAGES) {
    return pages;
  }
  const retained = selectPagesToRetain(pages.keys(), requiredPageIndices, MAX_CACHED_PAGES);
  if (retained.size === pages.size) {
    return pages;
  }
  const next = new Map<number, PageState>();
  for (const [pageIndex, state] of pages) {
    if (retained.has(pageIndex)) {
      next.set(pageIndex, state);
    }
  }
  return next;
}

/**
 * Virtualized line viewer backed by Rust raw-binary range IPC so 100MB+
 * spilled responses render smoothly without blocking the UI thread.
 */
export function VirtualizedResponseViewer({
  summary,
  searchQuery = "",
  prettyPrint = false,
  activeMatchLine = null,
}: VirtualizedResponseViewerProps) {
  const { t } = useI18n();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [pages, setPages] = useState<Map<number, PageState>>(() => new Map());
  const inFlightRef = useRef<Set<string>>(new Set());
  const activeExecutionRef = useRef(summary.executionId);
  activeExecutionRef.current = summary.executionId;

  const inlineLines = useMemo(() => {
    if (summary.isSpilled || summary.previewText === null) {
      return null;
    }
    const contentType = getResponseContentType(summary.headers);
    const text = prettyPrint
      ? tryPrettyResponseBody(summary.previewText, contentType)
      : summary.previewText;
    return splitPayloadLines(text);
  }, [summary.executionId, summary.isSpilled, summary.previewText, summary.headers, prettyPrint]);

  const effectiveTotalLines = inlineLines !== null ? inlineLines.length : summary.totalLines;

  useEffect(() => {
    setPages(new Map());
    inFlightRef.current.clear();
  }, [summary.executionId]);

  const rowVirtualizer = useVirtualizer({
    count: effectiveTotalLines,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 20,
    overscan: 25,
  });

  useEffect(() => {
    if (
      activeMatchLine !== null &&
      activeMatchLine >= 0 &&
      activeMatchLine < effectiveTotalLines
    ) {
      rowVirtualizer.scrollToIndex(activeMatchLine, { align: "center" });
    }
  }, [activeMatchLine, effectiveTotalLines, rowVirtualizer]);

  const virtualItems = rowVirtualizer.getVirtualItems();

  const requiredPages = useMemo(
    () =>
      virtualItems.length === 0
        ? []
        : computeRequiredPages(
            virtualItems[0]?.index ?? 0,
            virtualItems[virtualItems.length - 1]?.index ?? virtualItems[0]?.index ?? 0,
            effectiveTotalLines,
            PAYLOAD_PAGE_SIZE,
          ),
    [virtualItems, effectiveTotalLines],
  );
  const requiredPageIndicesRef = useRef<number[]>([]);
  requiredPageIndicesRef.current = requiredPages.map((req) => req.pageIndex);

  useEffect(() => {
    if (inlineLines !== null || requiredPages.length === 0) {
      return;
    }
    const execId = summary.executionId;

    for (const req of requiredPages) {
      const key = `${execId}:${req.pageIndex}`;
      if (pages.has(req.pageIndex) || inFlightRef.current.has(key)) {
        continue;
      }
      inFlightRef.current.add(key);
      void fetchPayloadLines(execId, req.startLine, req.count)
        .then((text) => {
          if (activeExecutionRef.current !== execId) {
            return;
          }
          const lines = splitPayloadLines(text);
          setPages((prev) => {
            const next = new Map(prev);
            next.delete(req.pageIndex);
            next.set(req.pageIndex, { status: "ready", lines });
            return prunePageCache(next, requiredPageIndicesRef.current);
          });
        })
        .catch((err: unknown) => {
          if (activeExecutionRef.current !== execId) {
            return;
          }
          const message = describeError(err);
          setPages((prev) => {
            const next = new Map(prev);
            next.delete(req.pageIndex);
            next.set(req.pageIndex, { status: "error", message });
            return prunePageCache(next, requiredPageIndicesRef.current);
          });
        })
        .finally(() => {
          inFlightRef.current.delete(key);
        });
    }
  }, [inlineLines, pages, requiredPages, summary.executionId]);

  const retryPage = (pageIndex: number) => {
    setPages((prev) => {
      if (!prev.has(pageIndex)) {
        return prev;
      }
      const next = new Map(prev);
      next.delete(pageIndex);
      return next;
    });
  };

  if (effectiveTotalLines === 0) {
    return (
      <div className="flex h-full items-center justify-center text-xs text-slate-400">
        {t("viewer.empty")}
      </div>
    );
  }

  const normalizedQuery = searchQuery.trim().toLowerCase();
  const alertPages = new Set<number>();

  return (
    <div className="radome-surface-canvas flex h-full w-full flex-col overflow-hidden rounded border border-[#1F2B42] bg-[#0B1120]">
      <div
        ref={scrollRef}
        className="min-h-0 flex-1 overflow-auto font-mono text-xs"
        data-cached-pages={pages.size}
      >
        <div
          style={{
            height: `${rowVirtualizer.getTotalSize()}px`,
            width: "100%",
            position: "relative",
          }}
        >
          {virtualItems.map((row) => {
            const pageIndex = Math.floor(row.index / PAYLOAD_PAGE_SIZE);
            const pageState = pages.get(pageIndex);
            const lineText =
              inlineLines !== null
                ? (inlineLines[row.index] ?? "")
                : pageState?.status === "ready"
                  ? (pageState.lines[row.index % PAYLOAD_PAGE_SIZE] ?? "")
                  : "...";
            const showErrorAlert =
              inlineLines === null && pageState?.status === "error" && !alertPages.has(pageIndex);
            if (showErrorAlert) {
              alertPages.add(pageIndex);
            }
            const isMatch =
              normalizedQuery.length > 0 && lineText.toLowerCase().includes(normalizedQuery);
            const isActiveMatch = isMatch && activeMatchLine === row.index;

            return (
              <div
                key={row.key}
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  height: `${row.size}px`,
                  transform: `translateY(${row.start}px)`,
                }}
                className={`flex items-center whitespace-pre px-2 leading-5 ${
                  isActiveMatch
                    ? "bg-[#22D3EE]/25"
                    : isMatch
                      ? "bg-amber-500/15"
                      : "hover:bg-[#141E33]/70"
                }`}
              >
                <span className="mr-3 inline-block w-14 shrink-0 select-none text-right text-slate-500">
                  {row.index + 1}
                </span>
                {showErrorAlert && pageState?.status === "error" ? (
                  <span
                    role="alert"
                    title={pageState.message}
                    className="flex min-w-0 items-center gap-2 text-rose-300"
                  >
                    <span className="truncate">
                      {t("viewer.loadError", { message: pageState.message })}
                    </span>
                    <button
                      type="button"
                      onClick={() => retryPage(pageIndex)}
                      className="shrink-0 rounded border border-rose-800 px-1.5 py-0.5 text-[13px] text-rose-200 hover:bg-rose-900/50"
                    >
                      {t("common.retry")}
                    </button>
                  </span>
                ) : (
                  <span className={isMatch ? "text-amber-200" : "text-slate-200"}>{lineText}</span>
                )}
              </div>
            );
          })}
        </div>
      </div>
      {inlineLines === null && (
        <div className="flex items-center justify-between border-t border-[#1F2B42] bg-[#0F1626] px-2.5 py-1 font-mono text-[12px] text-slate-400">
          <span>
            {t("viewer.rangeStatus", {
              lines: summary.totalLines.toLocaleString(),
              pageSize: PAYLOAD_PAGE_SIZE,
            })}
          </span>
          <span>
            {t("viewer.cacheStatus", { cached: pages.size, max: MAX_CACHED_PAGES })}
          </span>
        </div>
      )}
    </div>
  );
}
