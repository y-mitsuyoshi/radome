// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import {
  decodePayloadText,
  executeHttpRequest,
  fetchPayloadLines,
  isTauriRuntime,
  listWorkspaces,
  pickWorkspaceDirectory,
  removeWorkspaceEntry,
  shouldUseMockIpc,
  type ExecuteHttpArgs,
  type ExecutionSummary,
} from "./tauri";

type TauriWindow = Window & {
  __TAURI_INTERNALS__?: unknown;
  __TAURI__?: unknown;
};

function resetTauriGlobals(): void {
  const w = window as unknown as TauriWindow;
  delete w.__TAURI_INTERNALS__;
  delete w.__TAURI__;
}

function setTauriRuntime(): void {
  (window as unknown as TauriWindow).__TAURI_INTERNALS__ = {};
}

function sampleSummary(overrides: Partial<ExecutionSummary> = {}): ExecutionSummary {
  return {
    executionId: "exec-1",
    status: 200,
    finalUrl: "https://example.test/users",
    headers: [["content-type", "application/json"]],
    totalBytes: 11,
    totalLines: 1,
    sha256Hex: "0".repeat(64),
    timing: { ttfb_ms: 1, download_ms: 2, total_ms: 3, redirects_followed: 0 },
    isSpilled: false,
    previewText: '{"ok":true}',
    ...overrides,
  };
}

const sampleArgs: ExecuteHttpArgs = {
  method: "GET",
  url: "https://example.test/users",
  headers: [["accept", "application/json"]],
  body: null,
};

beforeEach(() => {
  invokeMock.mockReset();
  resetTauriGlobals();
});

afterEach(() => {
  vi.unstubAllEnvs();
  resetTauriGlobals();
});

describe("shouldUseMockIpc", () => {
  it("enables mock only in dev without a Tauri runtime", () => {
    expect(shouldUseMockIpc({ dev: true }, false)).toBe(true);
    expect(shouldUseMockIpc({ dev: true }, true)).toBe(false);
    expect(shouldUseMockIpc({ dev: false }, false)).toBe(false);
    expect(shouldUseMockIpc({ dev: false, mockFlag: "1" }, false)).toBe(false);
    expect(shouldUseMockIpc({ dev: false, mockFlag: "1" }, true)).toBe(false);
  });

  it("honors the mock flag case-insensitively in dev", () => {
    for (const truthy of ["1", "true", "TRUE", " yes ", "On"]) {
      expect(shouldUseMockIpc({ dev: true, mockFlag: truthy }, false)).toBe(true);
    }
    for (const falsy of ["0", "false", "FALSE", " no ", "Off"]) {
      expect(shouldUseMockIpc({ dev: true, mockFlag: falsy }, false)).toBe(false);
    }
    expect(shouldUseMockIpc({ dev: true, mockFlag: "" }, false)).toBe(true);
    expect(shouldUseMockIpc({ dev: true, mockFlag: "1" }, true)).toBe(false);
  });
});

describe("decodePayloadText", () => {
  it("decodes ArrayBuffer payloads", () => {
    const bytes = new Uint8Array([0x68, 0x69, 0x0a]);
    expect(decodePayloadText(bytes.buffer)).toBe("hi\n");
  });

  it("decodes Uint8Array views", () => {
    expect(decodePayloadText(new Uint8Array([0x61, 0x0a, 0x62]))).toBe("a\nb");
  });

  it("respects byteOffset and byteLength of TypedArray and DataView views", () => {
    const backing = new Uint8Array([0x00, 0x00, 0x68, 0x69, 0x21, 0x00]).buffer;
    const subarray = new Uint8Array(backing, 2, 3);
    expect(subarray.byteOffset).toBe(2);
    expect(decodePayloadText(subarray)).toBe("hi!");
    expect(decodePayloadText(new DataView(backing, 2, 2))).toBe("hi");
  });

  it("decodes number[] byte arrays", () => {
    expect(decodePayloadText([0x61, 0x0a, 0x62])).toBe("a\nb");
    expect(decodePayloadText([])).toBe("");
  });

  it("decodes UTF-8 multibyte text", () => {
    expect(decodePayloadText([0x68, 0xc3, 0xa9, 0x0a])).toBe("hé\n");
    expect(decodePayloadText(new Uint8Array([0xe6, 0x97, 0xa5, 0x00, 0xf0, 0x9f, 0x9a, 0x80]))).toBe(
      "日\u0000🚀",
    );
  });

  it("throws TypeError for unsupported payload representations", () => {
    expect(() => decodePayloadText(null)).toThrow(TypeError);
    expect(() => decodePayloadText(undefined)).toThrow(TypeError);
    expect(() => decodePayloadText("text")).toThrow(TypeError);
    expect(() => decodePayloadText({})).toThrow(TypeError);
    expect(() => decodePayloadText(42)).toThrow(TypeError);
    expect(() => decodePayloadText([1, "x"])).toThrow(TypeError);
  });
});

describe("isTauriRuntime", () => {
  it("detects Tauri runtime globals on window", () => {
    expect(isTauriRuntime()).toBe(false);
    (window as unknown as TauriWindow).__TAURI__ = {};
    expect(isTauriRuntime()).toBe(true);
    delete (window as unknown as TauriWindow).__TAURI__;
    setTauriRuntime();
    expect(isTauriRuntime()).toBe(true);
  });
});

describe("executeHttpRequest", () => {
  it("forwards args to Tauri invoke when running inside Tauri", async () => {
    setTauriRuntime();
    const result = sampleSummary();
    invokeMock.mockResolvedValue(result);
    await expect(executeHttpRequest(sampleArgs)).resolves.toEqual(result);
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith("execute_http_request", { args: sampleArgs });
  });

  it("uses the dev mock backend in a browser without Tauri", async () => {
    const result = await executeHttpRequest({
      method: "GET",
      url: "http://mock.invalid/users",
      headers: [],
      body: null,
    });
    expect(result.status).toBe(200);
    expect(result.headers).toContainEqual(["x-radome-mock", "radome-mock-fixture"]);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("falls back to Tauri invoke when the dev mock flag is disabled", async () => {
    vi.stubEnv("VITE_RADOME_MOCK", "0");
    const result = sampleSummary();
    invokeMock.mockResolvedValue(result);
    await expect(executeHttpRequest(sampleArgs)).resolves.toEqual(result);
    expect(invokeMock).toHaveBeenCalledWith("execute_http_request", { args: sampleArgs });
  });
});

describe("fetchPayloadLines", () => {
  it("forwards range args to Tauri invoke and decodes raw ArrayBuffer bytes", async () => {
    setTauriRuntime();
    const bytes = new Uint8Array([
      0x6c, 0x69, 0x6e, 0x65, 0x2d, 0x31, 0x0a, 0x6c, 0x69, 0x6e, 0x65, 0x2d, 0x32, 0x0a,
    ]);
    invokeMock.mockResolvedValue(bytes.buffer);
    await expect(fetchPayloadLines("exec-1", 0, 200)).resolves.toBe("line-1\nline-2\n");
    expect(invokeMock).toHaveBeenCalledWith("read_payload_lines", {
      executionId: "exec-1",
      startLine: 0,
      count: 200,
    });
  });

  it("decodes Uint8Array and number[] results from invoke", async () => {
    setTauriRuntime();
    invokeMock.mockResolvedValueOnce(new Uint8Array([0x68, 0x69, 0x0a]));
    await expect(fetchPayloadLines("exec-1", 200, 200)).resolves.toBe("hi\n");
    invokeMock.mockResolvedValueOnce([0x6f, 0x6b, 0x0a]);
    await expect(fetchPayloadLines("exec-1", 400, 200)).resolves.toBe("ok\n");
  });

  it("uses the dev mock backend for unknown executions in a browser without Tauri", async () => {
    await expect(fetchPayloadLines("missing-exec", 0, 10)).rejects.toThrow(
      "mock: unknown execution missing-exec",
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("workspace list IPC", () => {
  const sampleList = {
    activePath: "/ws/a",
    current: {
      schema_version: 1,
      id: "ws_a",
      name: "Alpha",
      ai_policy: "local_only" as const,
      path: "/ws/a",
    },
    workspaces: [
      { path: "/ws/a", name: "Alpha", available: true },
      { path: "/ws/b", name: "Beta", available: false },
    ],
  };

  it("forwards list_workspaces and remove_workspace_entry to Tauri invoke", async () => {
    setTauriRuntime();
    invokeMock.mockResolvedValueOnce(sampleList);
    await expect(listWorkspaces()).resolves.toEqual(sampleList);
    expect(invokeMock).toHaveBeenCalledWith("list_workspaces");

    const updated = { ...sampleList, workspaces: [sampleList.workspaces[0]] };
    invokeMock.mockResolvedValueOnce(updated);
    await expect(removeWorkspaceEntry("/ws/b")).resolves.toEqual(updated);
    expect(invokeMock).toHaveBeenCalledWith("remove_workspace_entry", { path: "/ws/b" });
  });

  it("uses the dev mock backend for workspace list in a browser without Tauri", async () => {
    const list = await listWorkspaces();
    expect(list.activePath).toBe("./workspace");
    expect(list.current?.name).toBe("radome-workspace");
    expect(list.workspaces).toContainEqual({
      path: "./workspace",
      name: "radome-workspace",
      available: true,
    });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("pickWorkspaceDirectory", () => {
  it("returns null in dev mock mode without invoking", async () => {
    await expect(pickWorkspaceDirectory()).resolves.toBeNull();
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("opens the dialog plugin and normalizes string, array, null, and error results", async () => {
    setTauriRuntime();
    invokeMock.mockResolvedValueOnce("/home/user/workspace");
    await expect(pickWorkspaceDirectory()).resolves.toBe("/home/user/workspace");
    expect(invokeMock).toHaveBeenCalledWith("plugin:dialog|open", {
      options: {
        directory: true,
        multiple: false,
        title: "Select workspace folder",
      },
    });

    invokeMock.mockResolvedValueOnce(["/first", "/second"]);
    await expect(pickWorkspaceDirectory()).resolves.toBe("/first");

    invokeMock.mockResolvedValueOnce([]);
    await expect(pickWorkspaceDirectory()).resolves.toBeNull();

    invokeMock.mockResolvedValueOnce(null);
    await expect(pickWorkspaceDirectory()).resolves.toBeNull();

    invokeMock.mockRejectedValueOnce(new Error("dialog denied"));
    await expect(pickWorkspaceDirectory()).resolves.toBeNull();
  });
});
