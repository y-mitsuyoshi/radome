import { describe, expect, it } from "vitest";
import {
  MAX_CACHED_PAGES,
  computeRequiredPages,
  selectPagesToRetain,
  splitPayloadLines,
} from "./payloadRange";

describe("payloadRange", () => {
  it("computes exact page slices across page boundaries", () => {
    const pages = computeRequiredPages(195, 405, 1000, 200);
    expect(pages).toEqual([
      { pageIndex: 0, startLine: 0, count: 200 },
      { pageIndex: 1, startLine: 200, count: 200 },
      { pageIndex: 2, startLine: 400, count: 200 },
    ]);
  });

  it("clamps final page to totalLines", () => {
    const pages = computeRequiredPages(210, 250, 225, 200);
    expect(pages).toEqual([{ pageIndex: 1, startLine: 200, count: 25 }]);
  });

  it("splits trailing-newline payloads cleanly", () => {
    expect(splitPayloadLines("a\nb\nc\n")).toEqual(["a", "b", "c"]);
    expect(splitPayloadLines("")).toEqual([]);
  });

  it("returns no pages for zero or negative totals and inverted ranges", () => {
    expect(computeRequiredPages(0, 10, 0, 200)).toEqual([]);
    expect(computeRequiredPages(0, 10, -5, 200)).toEqual([]);
    expect(computeRequiredPages(10, 5, 100, 200)).toEqual([]);
  });

  it("clamps negative and beyond-end ranges into valid pages", () => {
    expect(computeRequiredPages(-50, -1, 300, 200)).toEqual([
      { pageIndex: 0, startLine: 0, count: 200 },
    ]);
    expect(computeRequiredPages(-50, 10, 300, 200)).toEqual([
      { pageIndex: 0, startLine: 0, count: 200 },
    ]);
    expect(computeRequiredPages(500, 999, 450, 200)).toEqual([
      { pageIndex: 2, startLine: 400, count: 50 },
    ]);
  });

  it("returns only the later page when the range starts exactly at a page boundary", () => {
    expect(computeRequiredPages(200, 200, 1000, 200)).toEqual([
      { pageIndex: 1, startLine: 200, count: 200 },
    ]);
    expect(computeRequiredPages(399, 400, 1000, 200)).toEqual([
      { pageIndex: 1, startLine: 200, count: 200 },
      { pageIndex: 2, startLine: 400, count: 200 },
    ]);
  });

  it("handles blank lines and payloads without a trailing newline", () => {
    expect(splitPayloadLines("a\n\n")).toEqual(["a", ""]);
    expect(splitPayloadLines("\n")).toEqual([""]);
    expect(splitPayloadLines("a")).toEqual(["a"]);
    expect(splitPayloadLines("a\nb")).toEqual(["a", "b"]);
  });

  it("computes the final partial page at the default page size", () => {
    expect(computeRequiredPages(400, 449, 450)).toEqual([
      { pageIndex: 2, startLine: 400, count: 50 },
    ]);
    expect(computeRequiredPages(0, 0, 1)).toEqual([
      { pageIndex: 0, startLine: 0, count: 1 },
    ]);
    expect(computeRequiredPages(199, 201, 5000)).toEqual([
      { pageIndex: 0, startLine: 0, count: 200 },
      { pageIndex: 1, startLine: 200, count: 200 },
    ]);
  });
});

describe("selectPagesToRetain", () => {
  it("leaves cached pages unchanged when the cache is within the cap", () => {
    expect(MAX_CACHED_PAGES).toBe(24);
    expect(selectPagesToRetain([0, 1, 2], [1])).toEqual(new Set([0, 1, 2]));
    expect(selectPagesToRetain(new Set([5, 7]), [], 2)).toEqual(new Set([5, 7]));
    expect(selectPagesToRetain([0, 1, 2], [1], 0)).toEqual(new Set([1]));
  });

  it("evicts pages farthest from the visible range when exceeding the cap", () => {
    const cached = Array.from({ length: 30 }, (_, index) => index);
    const retained = selectPagesToRetain(cached, [14, 15]);
    expect(retained.size).toBe(24);
    expect(retained.has(14)).toBe(true);
    expect(retained.has(15)).toBe(true);
    expect([...retained].sort((a, b) => a - b)).toEqual(
      Array.from({ length: 24 }, (_, index) => index + 3),
    );
    expect(retained.has(0)).toBe(false);
    expect(retained.has(29)).toBe(false);

    const small = selectPagesToRetain([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], [2], 3);
    expect(small).toEqual(new Set([1, 2, 3]));

    const frozen = selectPagesToRetain([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], [8], 3);
    expect(frozen).toEqual(new Set([7, 8, 9]));

    const farWindow = selectPagesToRetain(
      Array.from({ length: 40 }, (_, index) => index),
      [30],
    );
    expect(farWindow.size).toBe(24);
    expect(farWindow.has(30)).toBe(true);
    expect(farWindow.has(0)).toBe(false);
    expect([...farWindow].sort((a, b) => a - b)).toEqual(
      Array.from({ length: 24 }, (_, index) => index + 16),
    );
  });

  it("never evicts currently required pages even if required exceeds the cap", () => {
    const retained = selectPagesToRetain([0, 1, 2, 3, 4, 5, 6], [0, 1, 2, 3, 4], 2);
    expect(retained).toEqual(new Set([0, 1, 2, 3, 4]));
    expect(retained.has(5)).toBe(false);

    // Required pages not yet cached do not count against the retained cache.
    const pendingRequired = selectPagesToRetain([0, 1, 2, 3], [100], 2);
    expect(pendingRequired.size).toBe(2);
    expect(pendingRequired.has(3)).toBe(true);
    expect(pendingRequired.has(2)).toBe(true);
    expect(pendingRequired.has(100)).toBe(false);
  });

  it("handles empty caches and falls back deterministically when no pages are required", () => {
    expect(selectPagesToRetain([], [])).toEqual(new Set());
    expect(selectPagesToRetain([0, 1, 2], [])).toEqual(new Set([0, 1, 2]));
    const capped = selectPagesToRetain([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], [], 3);
    expect(capped).toEqual(new Set([3, 4, 5]));
    const cappedTwo = selectPagesToRetain([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], [], 2);
    expect(cappedTwo).toEqual(new Set([3, 4]));
  });
});
