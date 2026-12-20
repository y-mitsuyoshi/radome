// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VirtualizedResponseViewer } from "./VirtualizedResponseViewer";
import type { ExecutionSummary } from "../lib/tauri";

const virtualMock = vi.hoisted(() => ({
  indices: [0, 1, 2] as number[],
}));

const fetchLinesMock = vi.hoisted(() => vi.fn());

vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: (options: { count: number }) => {
    const indices = virtualMock.indices.filter((index) => index < options.count);
    return {
      getVirtualItems: () =>
        indices.map((index) => ({ index, key: index, start: index * 20, size: 20 })),
      getTotalSize: () => options.count * 20,
    };
  },
}));

vi.mock("../lib/tauri", () => ({
  fetchPayloadLines: fetchLinesMock,
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function summary(overrides: Partial<ExecutionSummary> = {}): ExecutionSummary {
  return {
    executionId: "exec-1",
    status: 200,
    finalUrl: "http://mock.invalid/data",
    headers: [],
    totalBytes: 0,
    totalLines: 3,
    sha256Hex: "0".repeat(64),
    timing: { ttfb_ms: 1, download_ms: 2, total_ms: 3, redirects_followed: 0 },
    isSpilled: false,
    previewText: "alpha\nbeta\ngamma\n",
    ...overrides,
  };
}

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function renderViewer(nextSummary: ExecutionSummary) {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(<VirtualizedResponseViewer summary={nextSummary} />);
  });
  mounted.push({ root, container });
  return {
    container,
    rerender: (updated: ExecutionSummary) => {
      act(() => {
        root.render(<VirtualizedResponseViewer summary={updated} />);
      });
    },
  };
}

async function flushAsync(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });
}

beforeEach(() => {
  virtualMock.indices = [0, 1, 2];
  fetchLinesMock.mockReset();
});

afterEach(() => {
  for (const entry of mounted) {
    act(() => {
      entry.root.unmount();
    });
    entry.container.remove();
  }
  mounted = [];
});

describe("VirtualizedResponseViewer", () => {
  it("renders inline preview lines without calling fetchPayloadLines", async () => {
    const { container } = renderViewer(
      summary({ isSpilled: false, previewText: "alpha\nbeta\ngamma\n", totalLines: 3 }),
    );
    await flushAsync();
    expect(fetchLinesMock).not.toHaveBeenCalled();
    expect(container.textContent).toContain("alpha");
    expect(container.textContent).toContain("beta");
    expect(container.textContent).toContain("gamma");
  });

  it("fetches required pages for spilled payloads and renders returned lines", async () => {
    virtualMock.indices = [0, 1, 200];
    let resolvePage0: (text: string) => void = (_text: string) => {};
    let resolvePage1: (text: string) => void = (_text: string) => {};
    fetchLinesMock.mockImplementation((_id: string, startLine: number) => {
      if (startLine === 0) {
        return new Promise<string>((resolve) => {
          resolvePage0 = resolve;
        });
      }
      return new Promise<string>((resolve) => {
        resolvePage1 = resolve;
      });
    });

    const { container } = renderViewer(
      summary({ isSpilled: true, previewText: null, totalLines: 5000 }),
    );
    await flushAsync();

    expect(fetchLinesMock).toHaveBeenCalledTimes(2);
    expect(fetchLinesMock).toHaveBeenCalledWith("exec-1", 0, 200);
    expect(fetchLinesMock).toHaveBeenCalledWith("exec-1", 200, 200);
    expect(container.textContent).toContain("...");

    resolvePage0("page0-line0\npage0-line1\n");
    resolvePage1("page1-line0\n");
    await flushAsync();

    expect(container.textContent).toContain("page0-line0");
    expect(container.textContent).toContain("page0-line1");
    expect(container.textContent).toContain("page1-line0");
    expect(fetchLinesMock).toHaveBeenCalledTimes(2);
  });

  it("ignores stale page responses after switching to another execution", async () => {
    virtualMock.indices = [0, 1];
    let resolveOld: (text: string) => void = (_text: string) => {};
    let resolveNew: (text: string) => void = (_text: string) => {};
    fetchLinesMock
      .mockImplementationOnce(
        () =>
          new Promise<string>((resolve) => {
            resolveOld = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<string>((resolve) => {
            resolveNew = resolve;
          }),
      );

    const { container, rerender } = renderViewer(
      summary({ executionId: "exec-old", isSpilled: true, previewText: null, totalLines: 5000 }),
    );
    await flushAsync();
    expect(fetchLinesMock).toHaveBeenCalledTimes(1);
    expect(fetchLinesMock).toHaveBeenLastCalledWith("exec-old", 0, 200);

    rerender(
      summary({ executionId: "exec-new", isSpilled: true, previewText: null, totalLines: 5000 }),
    );
    await flushAsync();
    expect(fetchLinesMock).toHaveBeenCalledTimes(2);
    expect(fetchLinesMock).toHaveBeenLastCalledWith("exec-new", 0, 200);

    resolveNew("fresh-line-0\nfresh-line-1\n");
    await flushAsync();
    expect(container.textContent).toContain("fresh-line-0");

    resolveOld("stale-line-0\nstale-line-1\n");
    await flushAsync();
    expect(container.textContent).toContain("fresh-line-0");
    expect(container.textContent).not.toContain("stale-line-0");
  });

  it("shows a per-page error alert for rejected fetches and retries on Retry", async () => {
    virtualMock.indices = [0, 1];
    const unhandled: unknown[] = [];
    type ProcessLike = {
      on?: (event: string, listener: (reason: unknown) => void) => void;
      off?: (event: string, listener: (reason: unknown) => void) => void;
    };
    const proc = (globalThis as unknown as { process?: ProcessLike }).process;
    const onUnhandled = (reason: unknown) => {
      unhandled.push(reason);
    };
    proc?.on?.("unhandledRejection", onUnhandled);

    try {
      fetchLinesMock.mockRejectedValueOnce(new Error("execution `exec-1` not found"));
      const { container } = renderViewer(
        summary({ executionId: "exec-1", isSpilled: true, previewText: null, totalLines: 5000 }),
      );
      await flushAsync();
      await Promise.resolve();

      expect(fetchLinesMock).toHaveBeenCalledTimes(1);
      expect(unhandled).toEqual([]);
      const alert = container.querySelector('[role="alert"]');
      expect(alert).not.toBeNull();
      expect(alert?.textContent).toContain("execution `exec-1` not found");
      const retryButton = Array.from(container.querySelectorAll("button")).find(
        (button) => button.textContent === "Retry",
      );
      expect(retryButton).toBeDefined();

      fetchLinesMock.mockResolvedValueOnce("recovered-line-0\nrecovered-line-1\n");
      await act(async () => {
        retryButton?.click();
        await Promise.resolve();
        await Promise.resolve();
        await Promise.resolve();
      });
      await flushAsync();

      expect(fetchLinesMock).toHaveBeenCalledTimes(2);
      expect(fetchLinesMock).toHaveBeenLastCalledWith("exec-1", 0, 200);
      expect(container.querySelector('[role="alert"]')).toBeNull();
      expect(container.textContent).toContain("recovered-line-0");
      expect(container.textContent).toContain("recovered-line-1");
      expect(unhandled).toEqual([]);
    } finally {
      proc?.off?.("unhandledRejection", onUnhandled);
    }
  });

  it("prunes pages beyond the cache cap without evicting visible pages or refetching in a loop", async () => {
    fetchLinesMock.mockImplementation((_id: string, startLine: number) =>
      Promise.resolve(`line-${startLine}\n`),
    );
    virtualMock.indices = [0];
    const spilled = summary({ isSpilled: true, previewText: null, totalLines: 6000 });
    const { container, rerender } = renderViewer(spilled);
    await flushAsync();
    expect(fetchLinesMock).toHaveBeenCalledTimes(1);
    expect(container.textContent).toContain("line-0");

    for (let page = 1; page < 26; page += 1) {
      virtualMock.indices = [page * 200];
      rerender(spilled);
      await flushAsync();
      expect(fetchLinesMock).toHaveBeenCalledTimes(page + 1);
      expect(fetchLinesMock).toHaveBeenLastCalledWith("exec-1", page * 200, 200);
    }
    expect(container.textContent).toContain("line-5000");

    // Re-rendering with the same visible page must not refetch (no eviction loop).
    rerender(spilled);
    await flushAsync();
    expect(fetchLinesMock).toHaveBeenCalledTimes(26);

    // Page 24 is inside the retained window near page 25 (pages 2..25) -> cached.
    virtualMock.indices = [24 * 200];
    rerender(spilled);
    await flushAsync();
    expect(fetchLinesMock).toHaveBeenCalledTimes(26);
    expect(container.textContent).toContain("line-4800");

    // Page 0 was evicted as farthest from page 25 -> refetched on demand.
    virtualMock.indices = [0];
    rerender(spilled);
    await flushAsync();
    expect(fetchLinesMock).toHaveBeenCalledTimes(27);
    expect(fetchLinesMock).toHaveBeenLastCalledWith("exec-1", 0, 200);
    expect(container.textContent).toContain("line-0");

    // Page 25 is now farthest from page 0 and was evicted; scrolling back refetches it.
    virtualMock.indices = [25 * 200];
    rerender(spilled);
    await flushAsync();
    expect(fetchLinesMock).toHaveBeenCalledTimes(28);
    expect(fetchLinesMock).toHaveBeenLastCalledWith("exec-1", 5000, 200);
    expect(container.textContent).toContain("line-5000");
  });

  it("shows the empty body state when totalLines is zero", async () => {
    fetchLinesMock.mockRejectedValue(new Error("should not be called"));
    const { container } = renderViewer(
      summary({ isSpilled: true, previewText: null, totalLines: 0 }),
    );
    await flushAsync();
    expect(fetchLinesMock).not.toHaveBeenCalled();
    expect(container.textContent).toContain("Empty response body (0 bytes)");
  });
});
