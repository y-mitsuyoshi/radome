// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { ResponsePane } from "./ResponsePane";
import { buildPayloadProtocolUrl } from "../lib/responseUtils";
import { useRadomeStore } from "../store/useRadomeStore";
import type { ExecutionSummary } from "../lib/types";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function makeResponse(overrides: Partial<ExecutionSummary> = {}): ExecutionSummary {
  return {
    executionId: "exec_img",
    status: 200,
    finalUrl: "https://dev.local/image.png",
    headers: [["Content-Type", "image/png"]],
    totalBytes: 1536,
    totalLines: 1,
    sha256Hex: "e".repeat(64),
    timing: { ttfb_ms: 8, download_ms: 2, total_ms: 10, redirects_followed: 0 },
    isSpilled: false,
    previewText: null,
    ...overrides,
  };
}

function mountPane(): HTMLDivElement {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(<ResponsePane />);
  });
  mounted.push({ root, container });
  return container;
}

function findButton(container: HTMLElement, text: string, exact = false): HTMLButtonElement {
  const btn = Array.from(container.querySelectorAll("button")).find((el) => {
    const content = (el.textContent ?? "").trim();
    return exact ? content === text : content.includes(text);
  });
  if (!btn) {
    throw new Error(`Button "${text}" not found`);
  }
  return btn;
}

function setServerBridgeMarker(value: boolean | undefined): void {
  const holder = window as unknown as { __RADOME_SERVER_BRIDGE__?: unknown };
  if (value === undefined) {
    delete holder.__RADOME_SERVER_BRIDGE__;
  } else {
    holder.__RADOME_SERVER_BRIDGE__ = value;
  }
}

beforeEach(() => {
  useRadomeStore.setState({
    response: null,
    assertionResults: [],
    scriptReports: [],
    history: [],
    diffBaselineId: null,
  });
  setServerBridgeMarker(undefined);
});

afterEach(() => {
  for (const entry of mounted) {
    act(() => {
      entry.root.unmount();
    });
    entry.container.remove();
  }
  mounted = [];
  setServerBridgeMarker(undefined);
});

describe("ResponsePane image preview", () => {
  it("renders a safe image preview and reports dimensions, byte size, and content type after load", () => {
    useRadomeStore.setState({
      response: makeResponse({
        headers: [["Content-Type", "image/png; charset=binary"]],
        totalBytes: 1536,
      }),
    });
    const container = mountPane();

    act(() => {
      findButton(container, "image", true).click();
    });

    const img = container.querySelector(
      '[data-testid="response-image-preview"]',
    ) as HTMLImageElement | null;
    expect(img).not.toBeNull();
    expect(img?.tagName).toBe("IMG");
    expect(img?.getAttribute("alt")).toBe("Response image preview");
    expect(buildPayloadProtocolUrl("exec_img")).toBe(
      "radome-payload://localhost/exec_img?raw=1",
    );
    expect(img?.getAttribute("src")).toBe("radome-payload://localhost/exec_img?raw=1");

    const meta = container.querySelector('[data-testid="response-image-meta"]');
    expect(meta?.textContent).toContain("image/png; charset=binary");
    expect(meta?.textContent).toContain("1.5 KiB");
    expect(
      container.querySelector('[data-testid="response-image-dimensions"]')?.textContent,
    ).not.toContain("640×480");

    const imageEl = img as HTMLImageElement;
    Object.defineProperty(imageEl, "naturalWidth", { configurable: true, value: 640 });
    Object.defineProperty(imageEl, "naturalHeight", { configurable: true, value: 480 });
    act(() => {
      imageEl.dispatchEvent(new Event("load"));
    });
    expect(
      container.querySelector('[data-testid="response-image-dimensions"]')?.textContent,
    ).toContain("640×480");

    // Switching to another execution remounts the <img> (key=executionId) and resets dimensions.
    act(() => {
      useRadomeStore.setState({
        response: makeResponse({
          executionId: "exec_img2",
          headers: [["content-type", "image/png"]],
          totalBytes: 2048,
        }),
      });
    });
    const nextImg = container.querySelector(
      '[data-testid="response-image-preview"]',
    ) as HTMLImageElement | null;
    expect(nextImg).not.toBeNull();
    expect(nextImg).not.toBe(imageEl);
    expect(nextImg?.getAttribute("src")).toBe(
      "radome-payload://localhost/exec_img2?raw=1",
    );
    expect(
      container.querySelector('[data-testid="response-image-dimensions"]')?.textContent,
    ).not.toContain("640×480");
  });

  it("does not render SVG inline and shows the explicit XSS security notice", () => {
    useRadomeStore.setState({
      response: makeResponse({
        executionId: "exec_svg",
        headers: [["content-type", "image/svg+xml; charset=utf-8"]],
        previewText: "<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>",
        totalBytes: 512,
      }),
    });
    const container = mountPane();

    act(() => {
      findButton(container, "image", true).click();
    });

    expect(container.querySelector('[data-testid="response-image-preview"]')).toBeNull();
    const notice = container.querySelector('[data-testid="response-image-svg-notice"]');
    expect(notice?.textContent).toContain(
      "SVG is not rendered inline for security reasons (XSS protection); inspect via Hex/Body.",
    );
    expect(notice?.textContent).toContain("image/svg+xml; charset=utf-8");
    expect(container.innerHTML).not.toContain("<svg");
    expect(container.innerHTML).not.toContain("<script");
  });

  it("shows a Hex/Body fallback hint when image loading fails", () => {
    useRadomeStore.setState({
      response: makeResponse({
        executionId: "exec_tiff",
        headers: [["content-type", "image/tiff"]],
        totalBytes: 4096,
      }),
    });
    const container = mountPane();

    act(() => {
      findButton(container, "image", true).click();
    });
    const img = container.querySelector('[data-testid="response-image-preview"]');
    expect(img).not.toBeNull();

    act(() => {
      img?.dispatchEvent(new Event("error"));
    });

    expect(container.querySelector('[data-testid="response-image-preview"]')).toBeNull();
    const error = container.querySelector('[data-testid="response-image-error"]');
    expect(error?.getAttribute("role")).toBe("alert");
    expect(error?.textContent).toContain("image/tiff");
    expect(error?.textContent).toContain("Hex");
  });

  it("explains unsupported image MIME types and non-image responses", () => {
    useRadomeStore.setState({
      response: makeResponse({
        executionId: "exec_heic",
        headers: [["content-type", "image/heic"]],
        totalBytes: 2048,
      }),
    });
    const container = mountPane();

    act(() => {
      findButton(container, "image", true).click();
    });
    expect(container.querySelector('[data-testid="response-image-preview"]')).toBeNull();
    let unsupported = container.querySelector('[data-testid="response-image-unsupported"]');
    expect(unsupported?.textContent).toContain("image/heic");
    expect(unsupported?.textContent).toContain("Hex");

    act(() => {
      useRadomeStore.setState({
        response: makeResponse({
          executionId: "exec_json",
          headers: [["content-type", "application/json"]],
          previewText: '{"ok":true}',
          totalBytes: 11,
        }),
      });
    });
    unsupported = container.querySelector('[data-testid="response-image-unsupported"]');
    expect(unsupported?.textContent).toContain("application/json");
    expect(container.querySelector('[data-testid="response-image-preview"]')).toBeNull();
  });

  it("uses the same-origin server bridge payload URL when __RADOME_SERVER_BRIDGE__ is set", () => {
    setServerBridgeMarker(true);
    useRadomeStore.setState({
      response: makeResponse({ executionId: "exec_bridge" }),
    });
    const container = mountPane();

    act(() => {
      findButton(container, "image", true).click();
    });

    const img = container.querySelector('[data-testid="response-image-preview"]');
    expect(img?.getAttribute("src")).toBe("/__radome_payload/exec_bridge?raw=1");
  });

  it("keeps hex, headers, and body tabs working alongside the image viewer", () => {
    useRadomeStore.setState({
      response: makeResponse({
        executionId: "exec_hex",
        headers: [
          ["content-type", "text/plain"],
          ["x-trace", "abc"],
        ],
        previewText: "Hi",
        totalBytes: 2,
        totalLines: 1,
      }),
    });
    const container = mountPane();

    act(() => {
      findButton(container, "hex", true).click();
    });
    expect(container.textContent).toContain("48 69");

    act(() => {
      findButton(container, "Headers (2)", true).click();
    });
    expect(container.textContent).toContain("x-trace");
    expect(container.textContent).toContain("abc");

    act(() => {
      findButton(container, "Body", true).click();
    });
    expect(container.querySelector('[data-testid="response-image-preview"]')).toBeNull();
    expect(container.textContent).toContain("48 69");
  });
});
