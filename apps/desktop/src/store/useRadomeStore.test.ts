import { beforeEach, describe, expect, it, vi } from "vitest";

const executeMock = vi.hoisted(() => vi.fn());

vi.mock("../lib/tauri", () => ({
  executeHttpRequest: executeMock,
}));

import { useRadomeStore, type HeaderRow } from "./useRadomeStore";
import type { ExecutionSummary } from "../lib/tauri";

function initialHeaders(): HeaderRow[] {
  return [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }];
}

function resetStore(): void {
  useRadomeStore.setState({
    method: "GET",
    url: "",
    headers: initialHeaders(),
    body: '{\n  "hello": "radome"\n}',
    isSending: false,
    error: null,
    response: null,
  });
}

function summary(overrides: Partial<ExecutionSummary> = {}): ExecutionSummary {
  return {
    executionId: "exec-1",
    status: 200,
    finalUrl: "https://example.test/users",
    headers: [["content-type", "application/json"]],
    totalBytes: 11,
    totalLines: 1,
    sha256Hex: "a".repeat(64),
    timing: { ttfb_ms: 1, download_ms: 2, total_ms: 3, redirects_followed: 0 },
    isSpilled: false,
    previewText: '{"ok":true}',
    ...overrides,
  };
}

beforeEach(() => {
  executeMock.mockReset();
  resetStore();
});

describe("useRadomeStore.sendRequest", () => {
  it("stores the response and clears error/isSending after a successful send", async () => {
    const result = summary();
    executeMock.mockResolvedValue(result);
    useRadomeStore.setState({ url: "  https://example.test/users  ", error: "stale error" });

    await useRadomeStore.getState().sendRequest();

    const state = useRadomeStore.getState();
    expect(state.response).toEqual(result);
    expect(state.isSending).toBe(false);
    expect(state.error).toBeNull();
    expect(executeMock).toHaveBeenCalledTimes(1);
    expect(executeMock).toHaveBeenCalledWith({
      method: "GET",
      url: "https://example.test/users",
      headers: [["Accept", "application/json"]],
      body: null,
    });
  });

  it("reports an error for an empty URL without calling execute", async () => {
    useRadomeStore.setState({ url: "   " });
    await useRadomeStore.getState().sendRequest();
    expect(useRadomeStore.getState().error).toBe("URL is required.");
    expect(useRadomeStore.getState().isSending).toBe(false);
    expect(executeMock).not.toHaveBeenCalled();
  });

  it("omits the body for GET/HEAD and sends it for POST", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({ url: "https://example.test/items", body: '{"name":"x"}' });

    await useRadomeStore.getState().sendRequest();
    expect(executeMock.mock.calls[0]?.[0]).toMatchObject({ method: "GET", body: null });

    useRadomeStore.getState().setMethod("HEAD");
    await useRadomeStore.getState().sendRequest();
    expect(executeMock.mock.calls[1]?.[0]).toMatchObject({ method: "HEAD", body: null });

    useRadomeStore.getState().setMethod("POST");
    await useRadomeStore.getState().sendRequest();
    expect(executeMock.mock.calls[2]?.[0]).toMatchObject({
      method: "POST",
      body: '{"name":"x"}',
    });
    expect(executeMock).toHaveBeenCalledTimes(3);
  });

  it("sends only enabled headers with non-blank names and trims header names", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      url: "https://example.test/headers",
      headers: [
        { id: "a", name: "  X-Trace  ", value: "  keep-spacing  ", enabled: true },
        { id: "b", name: "X-Disabled", value: "nope", enabled: false },
        { id: "c", name: "   ", value: "blank-name", enabled: true },
        { id: "d", name: "Accept", value: "application/json", enabled: true },
      ],
    });

    await useRadomeStore.getState().sendRequest();

    expect(executeMock).toHaveBeenCalledWith(
      expect.objectContaining({
        headers: [
          ["X-Trace", "  keep-spacing  "],
          ["Accept", "application/json"],
        ],
      }),
    );
  });

  it("sets the error message and resets isSending when execute rejects", async () => {
    executeMock.mockRejectedValueOnce(new Error("mock: simulated network failure"));
    useRadomeStore.setState({ url: "https://example.test/fail" });

    await useRadomeStore.getState().sendRequest();
    let state = useRadomeStore.getState();
    expect(state.error).toBe("mock: simulated network failure");
    expect(state.isSending).toBe(false);
    expect(state.response).toBeNull();

    executeMock.mockRejectedValueOnce("plain failure");
    await useRadomeStore.getState().sendRequest();
    state = useRadomeStore.getState();
    expect(state.error).toBe("plain failure");
    expect(state.isSending).toBe(false);
  });

  it("clears a stale response on failure and shows the next successful response", async () => {
    useRadomeStore.setState({
      url: "https://example.test/flow",
      response: summary({ executionId: "exec-stale", status: 200 }),
    });
    executeMock.mockRejectedValueOnce(new Error("mock: simulated network failure"));

    await useRadomeStore.getState().sendRequest();
    let state = useRadomeStore.getState();
    expect(state.error).toBe("mock: simulated network failure");
    expect(state.response).toBeNull();
    expect(state.isSending).toBe(false);

    const recovered = summary({ executionId: "exec-recovered", status: 201 });
    executeMock.mockResolvedValueOnce(recovered);
    await useRadomeStore.getState().sendRequest();
    state = useRadomeStore.getState();
    expect(state.error).toBeNull();
    expect(state.response).toEqual(recovered);
    expect(state.isSending).toBe(false);
    expect(executeMock).toHaveBeenCalledTimes(2);
  });

  it("generates unique header ids across rapid add/remove/add sequences", () => {
    const nowSpy = vi.spyOn(Date, "now").mockReturnValue(1_700_000_000_000);
    try {
      expect(useRadomeStore.getState().headers.map((h) => h.id)).toEqual(["hdr-1"]);
      const seenIds = new Set<string>(["hdr-1"]);

      for (let cycle = 0; cycle < 5; cycle += 1) {
        useRadomeStore.getState().addHeader();
        let headers = useRadomeStore.getState().headers;
        expect(headers).toHaveLength(2);
        const newId = headers[1]?.id ?? "";
        expect(newId).not.toBe("");
        expect(seenIds.has(newId)).toBe(false);
        seenIds.add(newId);

        useRadomeStore.getState().updateHeader(newId, {
          name: `X-Cycle-${cycle}`,
          value: "v",
        });
        headers = useRadomeStore.getState().headers;
        expect(headers[0]).toMatchObject({ id: "hdr-1", name: "Accept" });
        expect(headers[1]).toMatchObject({ id: newId, name: `X-Cycle-${cycle}`, value: "v" });

        useRadomeStore.getState().removeHeader(newId);
        expect(useRadomeStore.getState().headers).toHaveLength(1);
      }

      expect(seenIds.size).toBe(6);

      useRadomeStore.getState().addHeader();
      useRadomeStore.getState().addHeader();
      useRadomeStore.getState().addHeader();
      const ids = useRadomeStore.getState().headers.map((h) => h.id);
      expect(ids).toHaveLength(4);
      expect(new Set(ids).size).toBe(4);
      for (const id of ids) {
        if (id !== "hdr-1") {
          expect(seenIds.has(id)).toBe(false);
        }
      }
    } finally {
      nowSpy.mockRestore();
    }
  });

  it("ignores a second send while a request is already in flight", async () => {
    let resolveFirst: (value: ExecutionSummary) => void = (_value: ExecutionSummary) => {};
    executeMock.mockImplementationOnce(
      () =>
        new Promise<ExecutionSummary>((resolve) => {
          resolveFirst = resolve;
        }),
    );
    useRadomeStore.setState({ url: "https://example.test/first" });

    const inFlight = useRadomeStore.getState().sendRequest();
    expect(useRadomeStore.getState().isSending).toBe(true);

    useRadomeStore.setState({ url: "https://example.test/second" });
    await useRadomeStore.getState().sendRequest();
    expect(executeMock).toHaveBeenCalledTimes(1);
    expect(executeMock.mock.calls[0]?.[0]).toMatchObject({
      url: "https://example.test/first",
    });

    const firstSummary = summary({ executionId: "exec-first" });
    resolveFirst(firstSummary);
    await inFlight;
    expect(useRadomeStore.getState().response).toEqual(firstSummary);
    expect(useRadomeStore.getState().isSending).toBe(false);
  });

  it("sends multipartFields in multipart mode and binaryFilePath in binary mode", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/upload",
      bodyMode: "multipart",
      body: '{"ignored":true}',
      formRows: [
        { id: "f1", name: "file", value: "@/tmp/a.txt", enabled: true },
        { id: "f2", name: "skip", value: "no", enabled: false },
      ],
      binaryFileName: "",
    });

    await useRadomeStore.getState().sendRequest();
    expect(executeMock).toHaveBeenLastCalledWith(
      expect.objectContaining({
        body: null,
        bodyMode: "multipart",
        multipartFields: [["file", "@/tmp/a.txt"]],
      }),
    );

    // Binary mode without a path errors cleanly instead of sending JSON body
    useRadomeStore.setState({ bodyMode: "binary", binaryFileName: "   " });
    await useRadomeStore.getState().sendRequest();
    expect(useRadomeStore.getState().error).toBe(
      "Binary file path is required for binary body mode.",
    );
    expect(executeMock).toHaveBeenCalledTimes(1);

    // Binary mode with a valid path forwards binaryFilePath with body: null
    useRadomeStore.setState({ bodyMode: "binary", binaryFileName: "/tmp/artifact.bin" });
    await useRadomeStore.getState().sendRequest();
    expect(executeMock).toHaveBeenLastCalledWith(
      expect.objectContaining({
        body: null,
        bodyMode: "binary",
        binaryFilePath: "/tmp/artifact.bin",
      }),
    );
    useRadomeStore.setState({ bodyMode: "json", binaryFileName: "" });
  });

  it("inspects a history entry without duplicating history items", async () => {
    const first = summary({ executionId: "exec-h1", status: 200 });
    const second = summary({ executionId: "exec-h2", status: 201 });
    executeMock.mockResolvedValueOnce(first).mockResolvedValueOnce(second);
    useRadomeStore.setState({ url: "https://example.test/h", history: [] });

    await useRadomeStore.getState().sendRequest();
    await useRadomeStore.getState().sendRequest();
    expect(useRadomeStore.getState().history).toHaveLength(2);

    const oldest = useRadomeStore.getState().history[1];
    expect(oldest?.executionId).toBe("exec-h1");
    if (oldest) {
      useRadomeStore.getState().inspectHistoryEntry(oldest);
    }
    expect(useRadomeStore.getState().response?.executionId).toBe("exec-h1");
    expect(useRadomeStore.getState().history).toHaveLength(2);
    expect(new Set(useRadomeStore.getState().history.map((h) => h.executionId)).size).toBe(2);
  });

  it("preserves disabled query params when toggled off instead of deleting the row", () => {
    useRadomeStore.setState({ queryParams: [] });
    useRadomeStore.getState().setUrl("https://example.test/items?page=1&sort=asc");
    const params = useRadomeStore.getState().queryParams;
    expect(params).toHaveLength(2);

    const firstId = params[0]?.id ?? "";
    useRadomeStore.getState().updateQueryParam(firstId, { enabled: false });
    expect(useRadomeStore.getState().url).toBe("https://example.test/items?sort=asc");
    expect(useRadomeStore.getState().queryParams).toHaveLength(2);
    expect(useRadomeStore.getState().queryParams.find((p) => p.id === firstId)?.enabled).toBe(
      false,
    );

    useRadomeStore.getState().updateQueryParam(firstId, { enabled: true });
    expect(useRadomeStore.getState().url).toBe("https://example.test/items?page=1&sort=asc");
  });

  it("keeps query param ids unique when regenerating URL params while disabled rows are kept", () => {
    useRadomeStore.setState({ queryParams: [], url: "" });
    useRadomeStore.getState().setUrl("https://example.test/items?page=1&sort=asc");
    const firstId = useRadomeStore.getState().queryParams[0]?.id ?? "";
    useRadomeStore.getState().updateQueryParam(firstId, { enabled: false });

    useRadomeStore.getState().setUrl("https://example.test/items?page=2&sort=desc");
    const params = useRadomeStore.getState().queryParams;
    expect(params).toHaveLength(3);
    const ids = params.map((p) => p.id);
    expect(new Set(ids).size).toBe(3);
    expect(params.find((p) => p.id === firstId)?.enabled).toBe(false);
    expect(params.filter((p) => p.enabled).map((p) => `${p.name}=${p.value}`)).toEqual([
      "page=2",
      "sort=desc",
    ]);

    useRadomeStore.getState().addQueryParam();
    const allIds = useRadomeStore.getState().queryParams.map((p) => p.id);
    expect(new Set(allIds).size).toBe(allIds.length);
  });

  it("resets stale headers to the default Accept header when a collection request has none", () => {
    useRadomeStore.setState({
      headers: [{ id: "hdr-stale", name: "Authorization", value: "Bearer stale", enabled: true }],
    });
    useRadomeStore.getState().loadFromCollectionRequest({
      protocol: "http",
      method: "GET",
      url: "https://example.test/no-headers",
    });
    let headers = useRadomeStore.getState().headers;
    expect(headers).toHaveLength(1);
    expect(headers[0]).toMatchObject({ name: "Accept", value: "application/json", enabled: true });
    expect(headers[0]?.id).not.toBe("hdr-stale");

    useRadomeStore.setState({
      headers: [{ id: "hdr-stale-2", name: "Authorization", value: "Bearer stale", enabled: true }],
    });
    useRadomeStore.getState().loadFromCollectionRequest({
      protocol: "http",
      method: "GET",
      url: "https://example.test/empty-headers",
      headers: [],
    });
    headers = useRadomeStore.getState().headers;
    expect(headers).toHaveLength(1);
    expect(headers[0]).toMatchObject({ name: "Accept", value: "application/json", enabled: true });

    useRadomeStore.getState().loadFromCollectionRequest({
      protocol: "http",
      method: "POST",
      url: "https://example.test/with-headers",
      headers: [["X-Custom", "1"]],
    });
    headers = useRadomeStore.getState().headers;
    expect(headers).toHaveLength(1);
    expect(headers[0]).toMatchObject({
      id: "hdr-col-1",
      name: "X-Custom",
      value: "1",
      enabled: true,
    });
  });

  it("treats lowercase method names case-insensitively when deciding whether to send a body", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "get",
      url: "https://example.test/lower",
      body: '{"name":"x"}',
      bodyMode: "json",
    });

    await useRadomeStore.getState().sendRequest();
    expect(executeMock.mock.calls[0]?.[0]).toMatchObject({ method: "get", body: null });

    useRadomeStore.getState().setMethod("post");
    await useRadomeStore.getState().sendRequest();
    expect(executeMock.mock.calls[1]?.[0]).toMatchObject({
      method: "post",
      body: '{"name":"x"}',
    });
  });
});
