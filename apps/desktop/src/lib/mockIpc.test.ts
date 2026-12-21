import { describe, expect, it } from "vitest";
import { RADOME_MOCK_MARKER, createMockIpc } from "./mockIpc";
import { splitPayloadLines } from "./payloadRange";
import type { ExecuteHttpArgs } from "./tauri";

function args(url: string, overrides: Partial<ExecuteHttpArgs> = {}): ExecuteHttpArgs {
  return {
    method: "GET",
    url,
    headers: [["accept", "application/json"]],
    body: null,
    ...overrides,
  };
}

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

const expectedTiming = {
  ttfb_ms: 12.5,
  download_ms: 3.2,
  total_ms: 15.7,
  redirects_followed: 0,
};

describe("createMockIpc", () => {
  it("returns an inline 200 JSON summary for default URLs", async () => {
    const backend = createMockIpc();
    const summary = await backend.execute(args("http://mock.invalid/users"));
    expect(summary.status).toBe(200);
    expect(summary.finalUrl).toBe("http://mock.invalid/users");
    expect(summary.isSpilled).toBe(false);
    expect(summary.previewText).not.toBeNull();
    const preview = summary.previewText ?? "";
    expect(JSON.parse(preview)).toMatchObject({
      ok: true,
      status: 200,
      method: "GET",
      url: "http://mock.invalid/users",
      source: RADOME_MOCK_MARKER,
    });
    expect(summary.totalLines).toBe(splitPayloadLines(preview).length);
    expect(summary.totalBytes).toBe(utf8Length(preview));
    expect(summary.sha256Hex).toMatch(/^[0-9a-f]{64}$/);
    expect(summary.timing).toEqual(expectedTiming);
    expect(summary.headers).toContainEqual(["content-type", "application/json"]);
    expect(summary.headers).toContainEqual(["x-radome-mock", "radome-mock-fixture"]);
  });

  it("assigns unique execution ids and never echoes request header values", async () => {
    const backend = createMockIpc();
    const first = await backend.execute(
      args("http://mock.invalid/echo", {
        headers: [["x-client-secret", "s3cr3t-header-value"]],
      }),
    );
    const second = await backend.execute(args("http://mock.invalid/echo"));
    expect(first.executionId).not.toBe(second.executionId);
    const serialized = JSON.stringify(first);
    expect(serialized).not.toContain("s3cr3t-header-value");
    expect(serialized).not.toContain("x-client-secret");
  });

  it("returns an inline 404 summary for mock-404 URLs", async () => {
    const backend = createMockIpc();
    const summary = await backend.execute(args("http://mock.invalid/mock-404"));
    expect(summary.status).toBe(404);
    expect(summary.isSpilled).toBe(false);
    expect(summary.previewText).toContain('"status": 404');
    expect(summary.timing).toEqual(expectedTiming);
  });

  it("returns a deterministic spilled summary for mock-large URLs", async () => {
    const backend = createMockIpc();
    const first = await backend.execute(args("http://mock.invalid/mock-large"));
    const second = await backend.execute(args("http://mock.invalid/mock-large"));
    expect(first.status).toBe(200);
    expect(first.isSpilled).toBe(true);
    expect(first.previewText).toBeNull();
    expect(first.totalLines).toBe(5000);
    expect(first.headers).toContainEqual(["content-type", "application/x-ndjson"]);
    expect(first.headers).toContainEqual(["x-radome-mock", "radome-mock-fixture"]);
    expect(first.totalBytes).toBe(second.totalBytes);
    expect(first.sha256Hex).toBe(second.sha256Hex);
    expect(first.sha256Hex).toMatch(/^[0-9a-f]{64}$/);

    const chunks: string[] = [];
    for (let start = 0; start < 5000; start += 2000) {
      chunks.push(await backend.fetchLines(first.executionId, start, 2000));
    }
    const payload = chunks.join("");
    expect(payload.endsWith("\n")).toBe(true);
    expect(splitPayloadLines(payload)).toHaveLength(5000);
    expect(first.totalBytes).toBe(utf8Length(payload));
    const lines = splitPayloadLines(payload);
    expect(JSON.parse(lines[0] ?? "")).toEqual({ id: 0, label: "record-0", active: true });
    expect(JSON.parse(lines[4999] ?? "")).toEqual({
      id: 4999,
      label: "record-4999",
      active: false,
    });
  });

  it("fetches line slices with a trailing newline and clamps count to 2000", async () => {
    const backend = createMockIpc();
    const summary = await backend.execute(args("http://mock.invalid/mock-large"));
    const expectedSlice = [
      JSON.stringify({ id: 10, label: "record-10", active: true }),
      JSON.stringify({ id: 11, label: "record-11", active: false }),
      JSON.stringify({ id: 12, label: "record-12", active: true }),
    ].join("\n");
    await expect(backend.fetchLines(summary.executionId, 10, 3)).resolves.toBe(
      `${expectedSlice}\n`,
    );

    const clamped = await backend.fetchLines(summary.executionId, 0, 999999);
    expect(splitPayloadLines(clamped)).toHaveLength(2000);
    expect(clamped.endsWith("\n")).toBe(true);

    const tail = await backend.fetchLines(summary.executionId, 4998, 10);
    expect(splitPayloadLines(tail)).toHaveLength(2);
    await expect(backend.fetchLines(summary.executionId, 5000, 10)).resolves.toBe("");

    const negativeStart = await backend.fetchLines(summary.executionId, -5, 2);
    expect(splitPayloadLines(negativeStart)).toHaveLength(2);
    expect(JSON.parse(splitPayloadLines(negativeStart)[0] ?? "")).toMatchObject({ id: 0 });
    await expect(backend.fetchLines(summary.executionId, 0, 0)).resolves.toBe("");
  });

  it("rejects fetchLines for an unknown execution id", async () => {
    const backend = createMockIpc();
    await expect(backend.fetchLines("does-not-exist", 0, 10)).rejects.toThrow(
      "mock: unknown execution does-not-exist",
    );
  });

  it("rejects execute for mock-error URLs and mock://error", async () => {
    const backend = createMockIpc();
    await expect(backend.execute(args("http://mock.invalid/mock-error"))).rejects.toThrow(
      /simulated network failure/,
    );
    await expect(backend.execute(args("mock://error"))).rejects.toThrow(
      /simulated network failure/,
    );
    await expect(backend.execute(args("mock://error/anything"))).rejects.toThrow(
      /simulated network failure/,
    );
  });

  it("exports the bundle-inspection marker", () => {
    expect(RADOME_MOCK_MARKER).toBe("radome-mock-fixture");
  });
});

describe("createMockIpc workspace registry", () => {
  it("starts with the default active workspace", async () => {
    const backend = createMockIpc();
    const list = await backend.listWorkspaces();
    expect(list.activePath).toBe("./workspace");
    expect(list.current).toEqual({
      schema_version: 1,
      id: "ws_local_default",
      name: "radome-workspace",
      ai_policy: "local_only",
      path: "./workspace",
    });
    expect(list.workspaces).toEqual([
      { path: "./workspace", name: "radome-workspace", available: true },
    ]);
  });

  it("upserts and activates workspaces on initWorkspace and openWorkspace", async () => {
    const backend = createMockIpc();

    const initialized = await backend.initWorkspace("/tmp/new-ws", "   ");
    expect(initialized.name).toBe("Radome Workspace");
    expect(initialized.path).toBe("/tmp/new-ws");
    let list = await backend.listWorkspaces();
    expect(list.activePath).toBe("/tmp/new-ws");
    expect(list.current).toEqual(initialized);
    expect(list.workspaces.map((entry) => entry.path)).toEqual(["/tmp/new-ws", "./workspace"]);
    expect(list.workspaces[0]).toEqual({
      path: "/tmp/new-ws",
      name: "Radome Workspace",
      available: true,
    });

    const opened = await backend.openWorkspace("/tmp/other/alpha");
    expect(opened.name).toBe("alpha");
    expect(opened.path).toBe("/tmp/other/alpha");
    list = await backend.listWorkspaces();
    expect(list.activePath).toBe("/tmp/other/alpha");
    expect(list.current).toEqual(opened);
    expect(list.workspaces).toHaveLength(3);
    expect(list.workspaces.map((entry) => entry.path)).toEqual([
      "/tmp/other/alpha",
      "/tmp/new-ws",
      "./workspace",
    ]);

    // Re-opening an existing path moves it to the front without duplicating it
    // and preserves its stored display name.
    const reopened = await backend.openWorkspace("/tmp/new-ws");
    expect(reopened.name).toBe("Radome Workspace");
    list = await backend.listWorkspaces();
    expect(list.workspaces).toHaveLength(3);
    expect(list.workspaces.map((entry) => entry.path)).toEqual([
      "/tmp/new-ws",
      "/tmp/other/alpha",
      "./workspace",
    ]);
    expect(list.workspaces[0]).toEqual({
      path: "/tmp/new-ws",
      name: "Radome Workspace",
      available: true,
    });

    await backend.openWorkspace("/tmp/other/alpha");
    list = await backend.listWorkspaces();
    expect(list.workspaces).toHaveLength(3);
    expect(list.workspaces.map((entry) => entry.path)).toEqual([
      "/tmp/other/alpha",
      "/tmp/new-ws",
      "./workspace",
    ]);

    const root = await backend.openWorkspace("/");
    expect(root.name).toBe("Radome Workspace");
  });

  it("removes non-active entries and rejects removing the active workspace", async () => {
    const backend = createMockIpc();
    await backend.openWorkspace("/tmp/second");
    const afterOpen = await backend.listWorkspaces();
    expect(afterOpen.workspaces.map((entry) => entry.path)).toEqual([
      "/tmp/second",
      "./workspace",
    ]);

    await expect(backend.removeWorkspaceEntry("/tmp/second")).rejects.toThrow(
      "cannot remove the active workspace from the list",
    );

    const afterRemove = await backend.removeWorkspaceEntry("./workspace");
    expect(afterRemove.activePath).toBe("/tmp/second");
    expect(afterRemove.workspaces).toEqual([
      { path: "/tmp/second", name: "second", available: true },
    ]);
    expect(afterRemove.current?.path).toBe("/tmp/second");
  });

  it("rejects blank workspace paths for init and open and trims valid paths", async () => {
    const backend = createMockIpc();
    await expect(backend.initWorkspace("", "Blank")).rejects.toThrow(
      "workspace path cannot be empty",
    );
    await expect(backend.initWorkspace("   ", "Blank")).rejects.toThrow(
      "workspace path cannot be empty",
    );
    await expect(backend.openWorkspace("  ")).rejects.toThrow("workspace path cannot be empty");

    const initialized = await backend.initWorkspace("  /tmp/spaced  ", "Spaced");
    expect(initialized.path).toBe("/tmp/spaced");
    let list = await backend.listWorkspaces();
    expect(list.activePath).toBe("/tmp/spaced");
    expect(list.workspaces.map((entry) => entry.path)).toEqual(["/tmp/spaced", "./workspace"]);

    const opened = await backend.openWorkspace("  /tmp/other/  ");
    expect(opened.path).toBe("/tmp/other/");
    expect(opened.name).toBe("other");
    list = await backend.listWorkspaces();
    expect(list.workspaces.map((entry) => entry.path)).toEqual([
      "/tmp/other/",
      "/tmp/spaced",
      "./workspace",
    ]);
  });

  it("rejects initWorkspace for an already-registered path and leaves the list unchanged", async () => {
    const backend = createMockIpc();
    const before = await backend.listWorkspaces();
    await expect(backend.initWorkspace("./workspace", "Dup")).rejects.toThrow(
      "a Radome workspace already exists at ./workspace; open it instead",
    );
    expect(await backend.listWorkspaces()).toEqual(before);

    await backend.initWorkspace("/tmp/x", "X");
    const afterInit = await backend.listWorkspaces();
    await expect(backend.initWorkspace("/tmp/x", "X2")).rejects.toThrow(/already exists/);
    await expect(backend.initWorkspace("  /tmp/x/  ", "X2")).rejects.toThrow(/already exists/);
    expect(await backend.listWorkspaces()).toEqual(afterInit);
  });

  it("removes entries by trimmed or trailing-separator-equivalent path", async () => {
    const backend = createMockIpc();
    await backend.initWorkspace("/tmp/keep", "Keep");
    await backend.openWorkspace("/tmp/current");

    await expect(backend.removeWorkspaceEntry("  /tmp/current/  ")).rejects.toThrow(
      "cannot remove the active workspace from the list",
    );

    const list = await backend.removeWorkspaceEntry("  /tmp/keep/  ");
    expect(list.activePath).toBe("/tmp/current");
    expect(list.workspaces.map((entry) => entry.path)).toEqual(["/tmp/current", "./workspace"]);
  });
});
