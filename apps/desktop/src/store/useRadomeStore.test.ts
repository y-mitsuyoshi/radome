import { beforeEach, describe, expect, it, vi } from "vitest";

const executeMock = vi.hoisted(() => vi.fn());

vi.mock("../lib/tauri", () => ({
  executeHttpRequest: executeMock,
}));

import { useRadomeStore, type HeaderRow } from "./useRadomeStore";
import { useWorkspaceStore } from "./useWorkspaceStore";
import { MAX_UPLOAD_BYTES } from "../lib/mediaTypes";
import type { ExecutionSummary } from "../lib/tauri";

function initialHeaders(): HeaderRow[] {
  return [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }];
}

function resetStore(): void {
  useRadomeStore.setState({
    protocol: "http",
    method: "GET",
    url: "",
    queryParams: [],
    headers: initialHeaders(),
    body: '{\n  "hello": "radome"\n}',
    bodyMode: "json",
    formRows: [{ id: "frm-1", name: "grant_type", value: "client_credentials", enabled: true }],
    multipartRows: [
      { id: "frm-1", kind: "text", name: "grant_type", value: "client_credentials", enabled: true },
    ],
    binaryFileName: "",
    binaryFile: null,
    auth: { type: "none" },
    tls: {
      caCertPath: "",
      clientCertPath: "",
      clientKeyPath: "",
      dangerSkipVerifyForHost: null,
    },
    proxy: { enabled: false, url: "", noProxy: "localhost,127.0.0.1" },
    isSending: false,
    error: null,
    response: null,
    history: [],
    assertionResults: [],
    diffBaselineId: null,
    scriptReports: [],
  });
  useWorkspaceStore.setState({ activeEnv: "dev" });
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
      bodyMode: "json",
      environment: "dev",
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

describe("useRadomeStore request body modes", () => {
  it("sends URL-encoded form fields as typed formFields without manual encoding", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/form",
      bodyMode: "form",
      body: '{"ignored":true}',
      formRows: [
        { id: "r1", name: " grant_type ", value: "client credentials", enabled: true },
        { id: "r2", name: "scope", value: "a&b=c", enabled: true },
        { id: "r3", name: "disabled", value: "no", enabled: false },
        { id: "r4", name: "   ", value: "blank-name", enabled: true },
      ],
    });

    await useRadomeStore.getState().sendRequest();

    const args = executeMock.mock.calls[0]?.[0];
    expect(args).toMatchObject({
      method: "POST",
      url: "https://example.test/form",
      body: null,
      bodyMode: "form",
      environment: "dev",
      formFields: [
        ["grant_type", "client credentials"],
        ["scope", "a&b=c"],
      ],
    });
    expect(args).not.toHaveProperty("multipartFields");
    expect(args).not.toHaveProperty("multipartParts");
    expect(args).not.toHaveProperty("binaryFilePath");
  });

  it("builds multipartParts from multipart row actions (text, base64 file with derived MIME, path fallback)", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/upload",
      bodyMode: "multipart",
      body: '{"ignored":true}',
      formRows: [],
      multipartRows: [],
    });

    const store = useRadomeStore.getState();
    store.addMultipartRow("text");
    let rows = useRadomeStore.getState().multipartRows;
    const textId = rows[0]?.id ?? "";
    store.updateMultipartRow(textId, { name: " note ", value: "hello world" });

    store.addMultipartRow("file");
    rows = useRadomeStore.getState().multipartRows;
    const imageId = rows[1]?.id ?? "";
    store.updateMultipartRow(imageId, { name: "avatar" });
    store.setMultipartRowFile(imageId, {
      fileName: "photo.PNG",
      contentType: "",
      dataBase64: "aGVsbG8=",
      sizeBytes: 5,
    });

    store.addMultipartRow("file");
    rows = useRadomeStore.getState().multipartRows;
    const pathId = rows[2]?.id ?? "";
    store.updateMultipartRow(pathId, {
      name: "doc",
      value: "  /tmp/notes.txt  ",
    });

    store.addMultipartRow("file");
    rows = useRadomeStore.getState().multipartRows;
    const iconId = rows[3]?.id ?? "";
    store.updateMultipartRow(iconId, {
      name: "icon",
      value: "/tmp/icon.svg",
      fileName: "icon.svg",
    });

    store.addMultipartRow("text");
    rows = useRadomeStore.getState().multipartRows;
    const disabledId = rows[4]?.id ?? "";
    store.updateMultipartRow(disabledId, {
      name: "skip",
      value: "no",
      enabled: false,
    });

    await useRadomeStore.getState().sendRequest();

    const args = executeMock.mock.calls[0]?.[0];
    expect(args).toMatchObject({
      method: "POST",
      url: "https://example.test/upload",
      body: null,
      bodyMode: "multipart",
      environment: "dev",
      multipartParts: [
        { name: "note", kind: "text", value: "hello world" },
        {
          name: "avatar",
          kind: "file",
          fileName: "photo.PNG",
          contentType: "image/png",
          dataBase64: "aGVsbG8=",
        },
        { name: "doc", kind: "file", filePath: "/tmp/notes.txt" },
        {
          name: "icon",
          kind: "file",
          filePath: "/tmp/icon.svg",
          fileName: "icon.svg",
          contentType: "image/svg+xml",
        },
      ],
    });
    expect(args).not.toHaveProperty("multipartFields");
  });

  it("supports file rows stored directly on formRows (legacy single-table shape)", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/upload",
      bodyMode: "multipart",
      formRows: [
        { id: "f1", kind: "text", name: "field", value: "value", enabled: true },
        {
          id: "f2",
          kind: "file",
          name: "upload",
          value: "",
          fileName: "doc.PDF",
          dataBase64: "JVBERi0=",
          enabled: true,
        },
      ],
    });

    await useRadomeStore.getState().sendRequest();

    expect(executeMock.mock.calls[0]?.[0]).toMatchObject({
      body: null,
      bodyMode: "multipart",
      multipartParts: [
        { name: "field", kind: "text", value: "value" },
        {
          name: "upload",
          kind: "file",
          fileName: "doc.PDF",
          contentType: "application/pdf",
          dataBase64: "JVBERi0=",
        },
      ],
    });
  });

  it("rejects multipart file rows with neither selected data nor a path", async () => {
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/upload",
      bodyMode: "multipart",
      formRows: [
        { id: "f1", kind: "text", name: "note", value: "ok", enabled: true },
        { id: "f2", kind: "file", name: "attachment", value: "   ", enabled: true },
      ],
    });

    await useRadomeStore.getState().sendRequest();
    const state = useRadomeStore.getState();
    expect(state.error).toBe("Multipart file field 'attachment' needs a selected file or path.");
    expect(state.isSending).toBe(false);
    expect(executeMock).not.toHaveBeenCalled();
  });

  it("sends selected binary files as base64 + metadata and falls back to legacy binaryFilePath", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/bin",
      bodyMode: "binary",
      binaryFileName: "",
      binaryFile: {
        fileName: "photo.JPG",
        contentType: "",
        dataBase64: "aGVsbG8=",
        sizeBytes: 5,
      },
    });

    await useRadomeStore.getState().sendRequest();
    let args = executeMock.mock.calls[0]?.[0];
    expect(args).toMatchObject({
      method: "POST",
      body: null,
      bodyMode: "binary",
      binaryDataBase64: "aGVsbG8=",
      binaryFileName: "photo.JPG",
      binaryContentType: "image/jpeg",
    });
    expect(args).not.toHaveProperty("binaryFilePath");

    // Explicit content type wins over extension detection.
    useRadomeStore.setState({
      binaryFile: {
        fileName: "blob.bin",
        contentType: "application/x-custom",
        dataBase64: "AP8Q",
        sizeBytes: 3,
      },
    });
    await useRadomeStore.getState().sendRequest();
    args = executeMock.mock.calls[1]?.[0];
    expect(args).toMatchObject({
      binaryDataBase64: "AP8Q",
      binaryFileName: "blob.bin",
      binaryContentType: "application/x-custom",
    });

    // Unknown extension and empty content type -> application/octet-stream.
    useRadomeStore.setState({
      binaryFile: {
        fileName: "blob.unknown",
        contentType: "",
        dataBase64: "AP8Q",
        size: 3,
      },
    });
    await useRadomeStore.getState().sendRequest();
    args = executeMock.mock.calls[2]?.[0];
    expect(args).toMatchObject({
      binaryFileName: "blob.unknown",
      binaryContentType: "application/octet-stream",
    });

    // Blank picked file name falls back to the legacy binaryFileName input.
    useRadomeStore.setState({
      binaryFile: {
        fileName: "   ",
        contentType: "",
        dataBase64: "AP8Q",
        sizeBytes: 3,
      },
      binaryFileName: "fallback.bin",
    });
    await useRadomeStore.getState().sendRequest();
    args = executeMock.mock.calls[3]?.[0];
    expect(args).toMatchObject({
      binaryFileName: "fallback.bin",
      binaryContentType: "application/octet-stream",
    });

    // No picked file -> legacy path fallback.
    useRadomeStore.setState({ binaryFile: null, binaryFileName: "  /tmp/artifact.bin  " });
    await useRadomeStore.getState().sendRequest();
    args = executeMock.mock.calls[4]?.[0];
    expect(args).toMatchObject({
      body: null,
      bodyMode: "binary",
      binaryFilePath: "/tmp/artifact.bin",
    });
    expect(args).not.toHaveProperty("binaryDataBase64");
    expect(args).not.toHaveProperty("binaryFileName");
    expect(args).not.toHaveProperty("binaryContentType");
  });

  it("requires a binary file or path for body-bearing methods only", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/bin",
      bodyMode: "binary",
      binaryFile: null,
      binaryFileName: "   ",
    });
    await useRadomeStore.getState().sendRequest();
    let state = useRadomeStore.getState();
    expect(state.error).toBe("Binary file path is required for binary body mode.");
    expect(executeMock).not.toHaveBeenCalled();

    useRadomeStore.setState({ method: "GET", binaryFileName: "   " });
    await useRadomeStore.getState().sendRequest();
    state = useRadomeStore.getState();
    expect(state.error).toBeNull();
    expect(executeMock).toHaveBeenCalledTimes(1);
    expect(executeMock.mock.calls[0]?.[0]).toEqual({
      method: "GET",
      url: "https://example.test/bin",
      headers: [["Accept", "application/json"]],
      body: null,
      bodyMode: "binary",
      environment: "dev",
    });
  });

  it("omits every body field for GET/HEAD even when upload state is populated", async () => {
    executeMock.mockResolvedValue(summary());
    useRadomeStore.setState({
      method: "GET",
      url: "https://example.test/no-body",
      bodyMode: "multipart",
      formRows: [{ id: "m1", kind: "file", name: "file", value: "", enabled: true }],
      binaryFile: {
        fileName: "big.png",
        contentType: "image/png",
        dataBase64: "aGVsbG8=",
        sizeBytes: 5,
      },
      binaryFileName: "",
    });

    await useRadomeStore.getState().sendRequest();
    expect(executeMock.mock.calls[0]?.[0]).toEqual({
      method: "GET",
      url: "https://example.test/no-body",
      headers: [["Accept", "application/json"]],
      body: null,
      bodyMode: "multipart",
      environment: "dev",
    });
    expect(useRadomeStore.getState().error).toBeNull();
  });

  it("always sends bodyMode for json, xml and raw bodies", async () => {
    executeMock.mockResolvedValue(summary());
    for (const mode of ["json", "xml", "raw"] as const) {
      useRadomeStore.setState({
        method: "POST",
        url: "https://example.test/body",
        bodyMode: mode,
        body: "<root/>",
      });
      await useRadomeStore.getState().sendRequest();
    }
    expect(executeMock.mock.calls[0]?.[0]).toMatchObject({
      bodyMode: "json",
      body: "<root/>",
      environment: "dev",
    });
    expect(executeMock.mock.calls[1]?.[0]).toMatchObject({ bodyMode: "xml", body: "<root/>" });
    expect(executeMock.mock.calls[2]?.[0]).toMatchObject({ bodyMode: "raw", body: "<root/>" });
  });

  it("passes the active workspace environment with every request", async () => {
    executeMock.mockResolvedValue(summary());
    useWorkspaceStore.setState({ activeEnv: "prod" });
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/env",
      bodyMode: "json",
      body: '{"a":1}',
    });

    await useRadomeStore.getState().sendRequest();
    expect(executeMock.mock.calls[0]?.[0]).toMatchObject({
      environment: "prod",
      bodyMode: "json",
      body: '{"a":1}',
    });
  });

  it("rejects multipart payloads above the 16 MiB upload limit before IPC", async () => {
    const oversizedBase64 = "A".repeat(Math.ceil((MAX_UPLOAD_BYTES * 4) / 3) + 64);
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/upload",
      bodyMode: "multipart",
      formRows: [
        {
          id: "big",
          kind: "file",
          name: "file",
          value: "",
          fileName: "huge.bin",
          contentType: "application/octet-stream",
          dataBase64: oversizedBase64,
          enabled: true,
        },
      ],
    });

    await useRadomeStore.getState().sendRequest();
    const state = useRadomeStore.getState();
    expect(state.error).toMatch(/^Request body exceeds the 16 MiB limit/);
    expect(state.isSending).toBe(false);
    expect(executeMock).not.toHaveBeenCalled();
  });

  it("rejects form payloads and raw bodies above the 16 MiB limit before IPC", async () => {
    const half = "x".repeat(Math.floor(MAX_UPLOAD_BYTES / 2) + 1);
    useRadomeStore.setState({
      method: "POST",
      url: "https://example.test/form-big",
      bodyMode: "form",
      formRows: [
        { id: "a", name: "a", value: half, enabled: true },
        { id: "b", name: "b", value: half, enabled: true },
      ],
    });
    await useRadomeStore.getState().sendRequest();
    expect(useRadomeStore.getState().error).toMatch(/^Request body exceeds the 16 MiB limit/);
    expect(executeMock).not.toHaveBeenCalled();

    useRadomeStore.setState({
      bodyMode: "raw",
      formRows: [],
      body: "y".repeat(MAX_UPLOAD_BYTES + 1),
    });
    await useRadomeStore.getState().sendRequest();
    expect(useRadomeStore.getState().error).toMatch(/^Request body exceeds the 16 MiB limit/);
    expect(executeMock).not.toHaveBeenCalled();
  });

  it("manages multipart rows through add/update/remove actions with synchronized views", () => {
    useRadomeStore.setState({ formRows: [], multipartRows: [] });
    const store = useRadomeStore.getState();
    store.addMultipartRow("text");
    let rows = useRadomeStore.getState().multipartRows;
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ kind: "text", name: "", value: "", enabled: true });
    const textId = rows[0]?.id ?? "";

    store.updateMultipartRow(textId, { name: "field", value: "value" });
    store.addMultipartRow("file");
    rows = useRadomeStore.getState().multipartRows;
    const fileId = rows[1]?.id ?? "";
    store.setMultipartRowFile(fileId, {
      fileName: "photo.webp",
      contentType: "image/webp",
      dataBase64: "UklGRg==",
      sizeBytes: 4,
    });
    store.updateMultipartRow(fileId, { name: "image", sizeBytes: 6 });

    rows = useRadomeStore.getState().multipartRows;
    expect(rows[0]).toMatchObject({ id: textId, kind: "text", name: "field", value: "value" });
    expect(rows[1]).toMatchObject({
      id: fileId,
      kind: "file",
      name: "image",
      fileName: "photo.webp",
      contentType: "image/webp",
      dataBase64: "UklGRg==",
      sizeBytes: 6,
    });
    expect(useRadomeStore.getState().formRows[1]).toMatchObject({
      id: fileId,
      kind: "file",
      fileSize: 6,
    });

    store.removeMultipartRow(textId);
    rows = useRadomeStore.getState().multipartRows;
    expect(rows).toHaveLength(1);
    expect(rows[0]?.id).toBe(fileId);
    expect(useRadomeStore.getState().formRows).toHaveLength(1);
  });

  it("updates file payloads through setFormRowFile and setBinaryFile", () => {
    useRadomeStore.setState({ formRows: [], multipartRows: [] });
    useRadomeStore.getState().addFormRow();
    const rowId = useRadomeStore.getState().formRows[0]?.id ?? "";
    useRadomeStore.getState().setFormRowFile(rowId, {
      fileName: "a.png",
      contentType: "image/png",
      dataBase64: "aGVsbG8=",
      sizeBytes: 5,
    });
    expect(useRadomeStore.getState().formRows[0]).toMatchObject({
      id: rowId,
      kind: "file",
      fileName: "a.png",
      contentType: "image/png",
      dataBase64: "aGVsbG8=",
      fileSize: 5,
    });
    expect(useRadomeStore.getState().multipartRows[0]).toMatchObject({
      id: rowId,
      kind: "file",
      fileName: "a.png",
      contentType: "image/png",
      dataBase64: "aGVsbG8=",
      sizeBytes: 5,
    });

    useRadomeStore.getState().setBinaryFile({
      fileName: "b.bin",
      contentType: "",
      dataBase64: "AP8Q",
      size: 3,
    });
    expect(useRadomeStore.getState().binaryFile).toEqual({
      fileName: "b.bin",
      contentType: "",
      dataBase64: "AP8Q",
      size: 3,
    });
    useRadomeStore.getState().setBinaryFile(null);
    expect(useRadomeStore.getState().binaryFile).toBeNull();
  });
});
