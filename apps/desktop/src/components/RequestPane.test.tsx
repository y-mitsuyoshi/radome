// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { RequestPane } from "./RequestPane";
import * as tauri from "../lib/tauri";
import { MAX_UPLOAD_BYTES } from "../lib/mediaTypes";
import { useRadomeStore, type FormRow } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const FILE_ACCEPT =
  "image/*,.png,.jpg,.jpeg,.gif,.webp,.svg,.bmp,.ico,.avif,.tiff,.tif,.apng,application/octet-stream,.bin,.pdf,.json,.xml,.txt,.csv,.zip,.yaml,.yml";

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function mountPane(): HTMLDivElement {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(<RequestPane />);
  });
  mounted.push({ root, container });
  return container;
}

async function flushAsync(ms = 10): Promise<void> {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

async function waitFor(predicate: () => boolean, timeoutMs = 2500): Promise<void> {
  const started = Date.now();
  while (!predicate()) {
    if (Date.now() - started > timeoutMs) {
      throw new Error("waitFor timed out");
    }
    await flushAsync(5);
  }
  await flushAsync(5);
}

function findButton(root: ParentNode, text: string, exact = false): HTMLButtonElement {
  const btn = Array.from(root.querySelectorAll("button")).find((el) => {
    const content = (el.textContent ?? "").trim();
    return exact ? content === text : content.includes(text);
  });
  if (!btn) {
    throw new Error(`Button "${text}" not found`);
  }
  return btn;
}

function setInputValue(input: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  const proto =
    input instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  setter?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.dispatchEvent(new Event("change", { bubbles: true }));
}

function setSelectValue(select: HTMLSelectElement, value: string): void {
  const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set;
  setter?.call(select, value);
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

function chooseFile(input: HTMLInputElement, file: File): void {
  Object.defineProperty(input, "files", { value: [file], configurable: true });
  act(() => {
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

function dispatchDrag(
  target: Element,
  type: "dragover" | "dragleave" | "drop",
  files: File[] = [],
): DataTransfer {
  const dataTransfer = {
    files,
    dropEffect: "none",
    effectAllowed: "uninitialized",
    types: ["Files"],
  } as unknown as DataTransfer;
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", { value: dataTransfer });
  act(() => {
    target.dispatchEvent(event);
  });
  return dataTransfer;
}

function multipartRowEls(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>('[data-testid^="multipart-row-"]'));
}

function clickButton(root: HTMLElement, text: string, exact = false): void {
  act(() => {
    findButton(root, text, exact).click();
  });
}

function openBodyMode(
  container: HTMLElement,
  mode: "json" | "xml" | "raw" | "form" | "multipart" | "binary",
): void {
  const tab = container.querySelector<HTMLButtonElement>(`[data-testid="body-mode-tab-${mode}"]`);
  if (!tab) {
    throw new Error(`Body mode tab "${mode}" not found`);
  }
  act(() => {
    tab.click();
  });
}

function fileRow(id: string, name: string): FormRow {
  return { id, kind: "file", name, value: "", enabled: true };
}

beforeEach(() => {
  useRadomeStore.setState({
    protocol: "http",
    method: "POST",
    url: "https://dev.local/v1/upload",
    queryParams: [],
    headers: [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }],
    body: '{\n  "hello": "radome"\n}',
    bodyMode: "json",
    formRows: [
      {
        id: "frm-1",
        kind: "text",
        name: "grant_type",
        value: "client_credentials",
        enabled: true,
      },
    ],
    multipartRows: [
      {
        id: "frm-1",
        kind: "text",
        name: "grant_type",
        value: "client_credentials",
        enabled: true,
      },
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
    cookies: [],
    assertions: [],
    chainRules: [],
    preScript: "",
    postScript: "",
    scriptReports: [],
    isSending: false,
    error: null,
    response: null,
    assertionResults: [],
    history: [],
    diffBaselineId: null,
  });
  useWorkspaceStore.setState({
    activeEnv: "staging",
    envVariables: [
      {
        id: "env-1",
        key: "BASE_URL",
        value: "https://staging.local",
        layer: "base",
        enabled: true,
      },
      {
        id: "env-2",
        key: "BASE_URL",
        value: "https://staging.override",
        layer: "staging",
        enabled: true,
      },
      { id: "env-3", key: "API_TOKEN", value: "token-value", layer: "base", enabled: true },
    ],
  });
});

afterEach(() => {
  for (const entry of mounted) {
    act(() => {
      entry.root.unmount();
    });
    entry.container.remove();
  }
  mounted = [];
  vi.restoreAllMocks();
});

describe("RequestPane body modes", () => {
  it("renders six segmented body-mode tabs with active state and auto Content-Type hints", async () => {
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);

    const group = container.querySelector('[role="group"][aria-labelledby="body-mode-label"]');
    expect(group).not.toBeNull();
    const tabs = Array.from(
      container.querySelectorAll<HTMLButtonElement>('[data-testid^="body-mode-tab-"]'),
    );
    expect(tabs.map((t) => (t.textContent ?? "").trim())).toEqual([
      "json",
      "xml",
      "raw",
      "form",
      "multipart",
      "binary",
    ]);

    const ctValue = () =>
      container.querySelector('[data-testid="auto-content-type-value"]')?.textContent?.trim() ?? "";
    const ctNote = () =>
      container.querySelector('[data-testid="auto-content-type-note"]')?.textContent ?? "";

    expect(
      container.querySelector('[data-testid="body-mode-tab-json"]')?.getAttribute("aria-pressed"),
    ).toBe("true");
    expect(ctValue()).toBe("application/json");
    expect(ctNote()).toContain("no Content-Type header is set");

    openBodyMode(container, "xml");
    expect(useRadomeStore.getState().bodyMode).toBe("xml");
    expect(
      container.querySelector('[data-testid="body-mode-tab-xml"]')?.getAttribute("aria-pressed"),
    ).toBe("true");
    expect(
      container.querySelector('[data-testid="body-mode-tab-json"]')?.getAttribute("aria-pressed"),
    ).toBe("false");
    expect(ctValue()).toBe("application/xml; charset=utf-8");
    expect(container.querySelector('[data-testid="body-mode-description"]')?.textContent).toContain(
      "XML",
    );

    openBodyMode(container, "raw");
    expect(ctValue()).toBe("none (raw body sent as-is)");
    expect(ctNote()).toContain("No Content-Type header is added automatically");

    openBodyMode(container, "form");
    expect(ctValue()).toBe("application/x-www-form-urlencoded");

    openBodyMode(container, "multipart");
    expect(ctValue()).toContain("multipart/form-data; boundary=");
    expect(ctNote()).toContain("Boundary is generated per request");

    openBodyMode(container, "binary");
    expect(useRadomeStore.getState().bodyMode).toBe("binary");
    expect(ctValue()).toContain("auto-detected from the selected file");
  });

  it("changes the Content-Type hint note when a custom Content-Type header is enabled", async () => {
    useRadomeStore.setState({
      headers: [
        { id: "hdr-1", name: "Content-Type", value: "application/vnd.acme+json", enabled: true },
      ],
    });
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);

    expect(container.querySelector('[data-testid="auto-content-type-note"]')?.textContent).toContain(
      "takes precedence",
    );

    openBodyMode(container, "xml");
    expect(container.querySelector('[data-testid="auto-content-type-note"]')?.textContent).toContain(
      "Content-Type header is set and takes precedence",
    );

    // Raw mode never auto-adds a Content-Type, even when a custom header is present.
    openBodyMode(container, "raw");
    expect(container.querySelector('[data-testid="auto-content-type-note"]')?.textContent).toContain(
      "No Content-Type header is added automatically",
    );

    act(() => {
      useRadomeStore.setState({
        headers: [
          {
            id: "hdr-1",
            name: "Content-Type",
            value: "application/json",
            enabled: false,
          },
        ],
        bodyMode: "json",
      });
    });
    expect(container.querySelector('[data-testid="auto-content-type-note"]')?.textContent).toContain(
      "Applied automatically only when no Content-Type header is set",
    );
  });

  it("renders the XML editor with an XML accessible label and keeps the pooled editor mounted", async () => {
    useRadomeStore.setState({ bodyMode: "xml", body: '<order id="1"/>' });
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);

    const editor = container.querySelector(".cm-editor");
    expect(editor).not.toBeNull();
    const content = container.querySelector('[data-cm-slot="body"] .cm-content');
    expect(content?.getAttribute("aria-label")).toBe("Request body (XML)");
    expect(container.querySelector('[data-cm-slot="body"]')?.getAttribute("data-cm-lang")).toBe(
      "plain",
    );
    expect(container.querySelector('[data-testid="body-mode-description"]')?.textContent).toContain(
      "XML body",
    );
    expect(
      container.querySelector('[data-testid="auto-content-type-value"]')?.textContent?.trim(),
    ).toBe("application/xml; charset=utf-8");

    openBodyMode(container, "json");
    expect(container.querySelector(".cm-editor")).toBe(editor);
    expect(container.querySelector('[data-cm-slot="body"]')?.getAttribute("data-cm-lang")).toBe(
      "json",
    );
    expect(
      container.querySelector('[data-cm-slot="body"] .cm-content')?.getAttribute("aria-label"),
    ).toBe("Request body");

    // Switching into XML updates the reused editor's accessible label too.
    openBodyMode(container, "xml");
    expect(
      container.querySelector('[data-cm-slot="body"] .cm-content')?.getAttribute("aria-label"),
    ).toBe("Request body (XML)");
  });

  it("renders dedicated form URL-encoded rows with add/edit/remove and no multipart path hint", async () => {
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);
    openBodyMode(container, "form");

    expect(container.querySelector('[data-testid="form-urlencoded-editor"]')).not.toBeNull();
    const nameInputs = () =>
      Array.from(container.querySelectorAll<HTMLInputElement>('[aria-label="Form field name"]'));
    const valueInputs = () =>
      Array.from(container.querySelectorAll<HTMLInputElement>('[aria-label="Form field value"]'));

    expect(nameInputs()).toHaveLength(1);
    expect(nameInputs()[0]?.value).toBe("grant_type");
    expect(valueInputs()[0]?.value).toBe("client_credentials");
    expect(nameInputs()[0]?.getAttribute("placeholder")).toBe("key");
    expect(valueInputs()[0]?.getAttribute("placeholder")).toBe("value");

    clickButton(container, "Add Field");
    expect(nameInputs()).toHaveLength(2);
    act(() => {
      setInputValue(nameInputs()[1]!, "scope");
      setInputValue(valueInputs()[1]!, "read write");
    });
    expect(useRadomeStore.getState().formRows[1]).toMatchObject({
      kind: "text",
      name: "scope",
      value: "read write",
      enabled: true,
    });

    const removeButtons = Array.from(container.querySelectorAll("button")).filter(
      (b) => (b.textContent ?? "").trim() === "Remove",
    );
    expect(removeButtons).toHaveLength(2);
    act(() => {
      removeButtons[1]!.click();
    });
    expect(nameInputs()).toHaveLength(1);
    expect(useRadomeStore.getState().formRows).toHaveLength(1);
  });
});

describe("RequestPane multipart mode", () => {
  it("adds text/file rows, switches row kind, and exposes the hidden file input accept filter", async () => {
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);
    openBodyMode(container, "multipart");

    expect(container.querySelector('[data-testid="multipart-drop-zone"]')).not.toBeNull();
    expect(multipartRowEls(container)).toHaveLength(1);
    expect(multipartRowEls(container)[0]?.getAttribute("data-kind")).toBe("text");

    clickButton(container, "Add Text");
    expect(multipartRowEls(container)).toHaveLength(2);
    expect(multipartRowEls(container)[1]?.getAttribute("data-kind")).toBe("text");

    clickButton(container, "Add File");
    expect(multipartRowEls(container)).toHaveLength(3);
    const addedFileRow = multipartRowEls(container)[2]!;
    expect(addedFileRow.getAttribute("data-kind")).toBe("file");

    const fileInput = addedFileRow.querySelector<HTMLInputElement>('input[type="file"]');
    expect(fileInput).not.toBeNull();
    expect(fileInput?.getAttribute("accept")).toBe(FILE_ACCEPT);
    expect(fileInput?.getAttribute("data-testid")).toBe("file-picker-input");
    expect(findButton(addedFileRow, "Choose file").getAttribute("aria-label")).toContain(
      "Choose file for multipart field",
    );

    // Text row keeps editable value.
    const textValue = multipartRowEls(container)[1]!.querySelector<HTMLInputElement>(
      '[aria-label^="Multipart field value"]',
    );
    expect(textValue).not.toBeNull();
    act(() => {
      setInputValue(textValue!, "hello multipart");
    });
    expect(useRadomeStore.getState().formRows[1]).toMatchObject({
      kind: "text",
      value: "hello multipart",
    });

    // File row supports name plus optional path fallback.
    const nameInput = addedFileRow.querySelector<HTMLInputElement>(
      '[aria-label^="Multipart field name"]',
    )!;
    const pathInput = addedFileRow.querySelector<HTMLInputElement>(
      '[aria-label^="Multipart file path fallback"]',
    )!;
    act(() => {
      setInputValue(nameInput, "artifact");
      setInputValue(pathInput, "/tmp/artifact.bin");
    });
    expect(useRadomeStore.getState().formRows[2]).toMatchObject({
      kind: "file",
      name: "artifact",
      value: "/tmp/artifact.bin",
    });

    // Per-row Text/File kind switch.
    const typeSelect = multipartRowEls(container)[0]!.querySelector<HTMLSelectElement>(
      '[aria-label^="Multipart field type"]',
    )!;
    expect(Array.from(typeSelect.options).map((o) => o.value)).toEqual(["text", "file"]);
    act(() => {
      setSelectValue(typeSelect, "file");
    });
    expect(multipartRowEls(container)[0]?.getAttribute("data-kind")).toBe("file");
    const typeSelectAfter = multipartRowEls(container)[0]!.querySelector<HTMLSelectElement>(
      '[aria-label^="Multipart field type"]',
    )!;
    act(() => {
      setSelectValue(typeSelectAfter, "text");
    });
    expect(multipartRowEls(container)[0]?.getAttribute("data-kind")).toBe("text");

    // Removing the added file row keeps the original rows.
    act(() => {
      findButton(multipartRowEls(container)[2]!, "Remove").click();
    });
    expect(multipartRowEls(container)).toHaveLength(2);
    expect(useRadomeStore.getState().formRows).toHaveLength(2);
  });

  it("reads picked files into multipart file rows, shows metadata, supports multiple file rows, and clears", async () => {
    useRadomeStore.setState({
      formRows: [fileRow("frm-file-1", "avatar")],
      multipartRows: [
        { id: "frm-file-1", kind: "file", name: "avatar", value: "", enabled: true },
      ],
    });
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);
    openBodyMode(container, "multipart");

    const firstRow = multipartRowEls(container)[0]!;
    const firstInput = firstRow.querySelector<HTMLInputElement>('input[type="file"]')!;
    chooseFile(
      firstInput,
      new File([new Uint8Array([1, 2, 3, 4])], "photo.png", { type: "image/png" }),
    );
    await waitFor(() => Boolean(useRadomeStore.getState().formRows[0]?.dataBase64));

    expect(useRadomeStore.getState().formRows[0]).toMatchObject({
      id: "frm-file-1",
      kind: "file",
      name: "avatar",
      fileName: "photo.png",
      contentType: "image/png",
      dataBase64: "AQIDBA==",
      fileSize: 4,
    });
    const info = multipartRowEls(container)[0]?.querySelector(
      '[data-testid="multipart-file-info"]',
    );
    expect(info?.textContent).toContain("photo.png");
    expect(info?.textContent).toContain("4 B");
    expect(info?.textContent).toContain("image/png");

    clickButton(container, "Add File");
    expect(multipartRowEls(container)).toHaveLength(2);
    const secondInput = multipartRowEls(container)[1]!.querySelector<HTMLInputElement>(
      'input[type="file"]',
    )!;
    chooseFile(secondInput, new File(['{"a":1}'], "payload.json", { type: "" }));
    await waitFor(() => Boolean(useRadomeStore.getState().formRows[1]?.dataBase64));

    expect(useRadomeStore.getState().formRows[1]).toMatchObject({
      fileName: "payload.json",
      contentType: "application/json",
      dataBase64: "eyJhIjoxfQ==",
      fileSize: 7,
    });
    expect(useRadomeStore.getState().formRows[0]?.fileName).toBe("photo.png");

    act(() => {
      findButton(multipartRowEls(container)[0]!, "Clear file").click();
    });
    expect(
      multipartRowEls(container)[0]?.querySelector('[data-testid="multipart-file-info"]'),
    ).toBeNull();
    expect(multipartRowEls(container)[0]?.textContent).toContain("No file selected");
    const cleared = useRadomeStore.getState().formRows[0];
    expect(cleared?.kind).toBe("file");
    expect(cleared?.fileName).toBeUndefined();
    expect(cleared?.dataBase64).toBeUndefined();
    expect(cleared?.fileSize).toBeUndefined();
    expect(useRadomeStore.getState().formRows[1]?.fileName).toBe("payload.json");
  });

  it("shows an inline error when a multipart file exceeds the 16 MiB upload limit", async () => {
    useRadomeStore.setState({
      formRows: [fileRow("frm-big", "huge")],
      multipartRows: [{ id: "frm-big", kind: "file", name: "huge", value: "", enabled: true }],
    });
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);
    openBodyMode(container, "multipart");

    const row = multipartRowEls(container)[0]!;
    const input = row.querySelector<HTMLInputElement>('input[type="file"]')!;
    const huge = new File(["x"], "huge.bin", { type: "application/octet-stream" });
    Object.defineProperty(huge, "size", { value: MAX_UPLOAD_BYTES + 1 });
    chooseFile(input, huge);
    await waitFor(() => Boolean(container.querySelector('[data-testid="multipart-row-error-0"]')));

    const errorEl = container.querySelector('[data-testid="multipart-row-error-0"]');
    expect(errorEl?.getAttribute("role")).toBe("alert");
    expect(errorEl?.textContent).toContain('File "huge.bin"');
    expect(errorEl?.textContent).toContain("maximum upload size is 16 MiB");
    expect(useRadomeStore.getState().formRows[0]?.dataBase64).toBeUndefined();
    expect(useRadomeStore.getState().formRows[0]?.fileName).toBeUndefined();

    // A valid follow-up selection clears the inline error and loads.
    chooseFile(input, new File([new Uint8Array([9])], "ok.txt", { type: "text/plain" }));
    await waitFor(() => Boolean(useRadomeStore.getState().formRows[0]?.dataBase64));
    expect(container.querySelector('[data-testid="multipart-row-error-0"]')).toBeNull();
    expect(useRadomeStore.getState().formRows[0]?.fileName).toBe("ok.txt");
    expect(useRadomeStore.getState().formRows[0]?.contentType).toBe("text/plain");
  });

  it("supports drag-and-drop on the multipart area and file rows with drag-over visual state", async () => {
    useRadomeStore.setState({ formRows: [], multipartRows: [] });
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);
    openBodyMode(container, "multipart");

    const zone = container.querySelector<HTMLElement>('[data-testid="multipart-drop-zone"]')!;
    const overDt = dispatchDrag(zone, "dragover");
    expect(overDt.dropEffect).toBe("copy");
    expect(zone.className).toContain("border-indigo-400");
    dispatchDrag(zone, "dragleave");
    expect(zone.className).not.toContain("border-indigo-400");

    dispatchDrag(zone, "drop", [
      new File([new Uint8Array([1, 2])], "one.png", { type: "image/png" }),
      new File(["hello"], "two.txt", { type: "text/plain" }),
    ]);
    await waitFor(() => {
      const rows = useRadomeStore.getState().formRows;
      return rows.length === 2 && rows.every((r) => Boolean(r.dataBase64));
    });
    expect(
      useRadomeStore.getState().formRows.map((r) => [r.kind, r.fileName, r.contentType]),
    ).toEqual([
      ["file", "one.png", "image/png"],
      ["file", "two.txt", "text/plain"],
    ]);

    // Row-level drop targets the hovered file row without creating a new row.
    clickButton(container, "Add File");
    expect(multipartRowEls(container)).toHaveLength(3);
    const targetRow = multipartRowEls(container)[2]!;
    const nameInput = targetRow.querySelector<HTMLInputElement>(
      '[aria-label^="Multipart field name"]',
    )!;
    act(() => {
      setInputValue(nameInput, "attachment");
    });

    const rowOverDt = dispatchDrag(targetRow, "dragover");
    expect(rowOverDt.dropEffect).toBe("copy");
    expect(targetRow.className).toContain("border-indigo-400");
    expect(zone.className).not.toContain("border-indigo-400");

    dispatchDrag(targetRow, "drop", [new File(["row data"], "row.csv", { type: "" })]);
    await waitFor(() => Boolean(useRadomeStore.getState().formRows[2]?.dataBase64));

    const rowsNow = useRadomeStore.getState().formRows;
    expect(rowsNow).toHaveLength(3);
    expect(rowsNow[2]).toMatchObject({
      name: "attachment",
      kind: "file",
      fileName: "row.csv",
      contentType: "text/csv",
      fileSize: 8,
    });
    expect(rowsNow[0]?.fileName).toBe("one.png");
    expect(rowsNow[1]?.fileName).toBe("two.txt");
    expect(targetRow.className).not.toContain("border-indigo-400");
  });
});

describe("RequestPane binary mode", () => {
  it("handles binary file picker, metadata display, clear, and legacy path fallback", async () => {
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);
    openBodyMode(container, "binary");

    const zone = container.querySelector<HTMLElement>('[data-testid="binary-drop-zone"]');
    expect(zone).not.toBeNull();
    expect(container.querySelector('[data-testid="binary-missing-hint"]')).not.toBeNull();
    const initialPathInput = container.querySelector<HTMLInputElement>(
      '[aria-label="Binary upload file path"]',
    );
    expect(initialPathInput?.getAttribute("placeholder")).toBe("/path/to/artifact.bin");
    expect(container.querySelector('[data-testid="binary-file-info"]')).toBeNull();

    const input = zone!.querySelector<HTMLInputElement>('input[type="file"]')!;
    expect(input.getAttribute("accept")).toBe(FILE_ACCEPT);
    expect(findButton(zone!, "Choose file").getAttribute("aria-label")).toBe("Choose binary file");

    chooseFile(
      input,
      new File([new Uint8Array([1, 2, 3, 4, 5])], "report.pdf", { type: "application/pdf" }),
    );
    await waitFor(() => useRadomeStore.getState().binaryFile !== null);

    expect(useRadomeStore.getState().binaryFile).toMatchObject({
      fileName: "report.pdf",
      contentType: "application/pdf",
      dataBase64: "AQIDBAU=",
      sizeBytes: 5,
    });
    const info = container.querySelector('[data-testid="binary-file-info"]');
    expect(info?.textContent).toContain("report.pdf");
    expect(info?.textContent).toContain("5 B");
    expect(info?.textContent).toContain("application/pdf");
    expect(
      container.querySelector('[data-testid="auto-content-type-value"]')?.textContent?.trim(),
    ).toBe("application/pdf");
    expect(container.querySelector('[data-testid="binary-missing-hint"]')).toBeNull();

    act(() => {
      findButton(zone!, "Clear file").click();
    });
    expect(useRadomeStore.getState().binaryFile).toBeNull();
    expect(container.querySelector('[data-testid="binary-file-info"]')).toBeNull();
    expect(container.querySelector('[data-testid="binary-missing-hint"]')).not.toBeNull();
    expect(
      container.querySelector('[data-testid="auto-content-type-value"]')?.textContent?.trim(),
    ).toContain("auto-detected");

    const pathInput = container.querySelector<HTMLInputElement>(
      '[aria-label="Binary upload file path"]',
    )!;
    act(() => {
      setInputValue(pathInput, "/tmp/config.json");
    });
    expect(useRadomeStore.getState().binaryFileName).toBe("/tmp/config.json");
    expect(
      container.querySelector('[data-testid="auto-content-type-value"]')?.textContent?.trim(),
    ).toBe("application/json");
    expect(container.querySelector('[data-testid="binary-missing-hint"]')).toBeNull();
  });

  it("supports drag-and-drop with visual state and rejects oversized files inline", async () => {
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Body", true);
    openBodyMode(container, "binary");
    const zone = container.querySelector<HTMLElement>('[data-testid="binary-drop-zone"]')!;

    const dt = dispatchDrag(zone, "dragover");
    expect(dt.dropEffect).toBe("copy");
    expect(zone.className).toContain("border-indigo-400");
    dispatchDrag(zone, "dragleave");
    expect(zone.className).not.toContain("border-indigo-400");

    dispatchDrag(zone, "drop", [
      new File([new Uint8Array([7, 8, 9])], "photo.webp", { type: "" }),
    ]);
    await waitFor(() => useRadomeStore.getState().binaryFile !== null);
    expect(useRadomeStore.getState().binaryFile).toMatchObject({
      fileName: "photo.webp",
      contentType: "image/webp",
      dataBase64: "BwgJ",
      sizeBytes: 3,
    });

    act(() => {
      findButton(zone, "Clear file").click();
    });
    const input = zone.querySelector<HTMLInputElement>('input[type="file"]')!;
    const huge = new File(["x"], "huge.zip", { type: "application/zip" });
    Object.defineProperty(huge, "size", { value: MAX_UPLOAD_BYTES + 1 });
    chooseFile(input, huge);
    await waitFor(() => Boolean(container.querySelector('[data-testid="binary-file-error"]')));

    const errorEl = container.querySelector('[data-testid="binary-file-error"]');
    expect(errorEl?.getAttribute("role")).toBe("alert");
    expect(errorEl?.textContent).toContain('File "huge.zip"');
    expect(errorEl?.textContent).toContain("maximum upload size is 16 MiB");
    expect(useRadomeStore.getState().binaryFile).toBeNull();
    expect(container.querySelector('[data-testid="binary-missing-hint"]')).not.toBeNull();
  });
});

describe("RequestPane auth UX", () => {
  it("supports API key locations header/query/cookie with template placeholder hints", async () => {
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Auth", true);

    const authType = () =>
      container.querySelector<HTMLSelectElement>('[aria-label="Authentication Type"]')!;
    act(() => {
      setSelectValue(authType(), "api_key");
    });
    expect(useRadomeStore.getState().auth.type).toBe("api_key");
    expect(container.querySelector('[data-testid="auth-unsupported-note"]')).toBeNull();

    const locationSelect = container.querySelector<HTMLSelectElement>(
      '[aria-label="API Key Location"]',
    );
    expect(locationSelect).not.toBeNull();
    expect(Array.from(locationSelect!.options).map((o) => [o.value, o.textContent])).toEqual([
      ["header", "Header"],
      ["query", "Query"],
      ["cookie", "Cookie"],
    ]);
    expect(locationSelect!.value).toBe("header");

    act(() => {
      setSelectValue(locationSelect!, "cookie");
    });
    expect(useRadomeStore.getState().auth.apiKeyIn).toBe("cookie");
    const locationAfter = container.querySelector<HTMLSelectElement>(
      '[aria-label="API Key Location"]',
    )!;
    act(() => {
      setSelectValue(locationAfter, "query");
    });
    expect(useRadomeStore.getState().auth.apiKeyIn).toBe("query");

    const nameInput = container.querySelector<HTMLInputElement>('[aria-label="API Key Name"]')!;
    const valueInput = container.querySelector<HTMLInputElement>('[aria-label="API Key Value"]')!;
    expect(nameInput.getAttribute("placeholder")).toContain("{{ env.API_KEY_NAME }}");
    expect(valueInput.getAttribute("placeholder")).toBe("{{ secret.API_KEY }}");
    act(() => {
      setInputValue(nameInput, "X-Custom-Key");
      setInputValue(valueInput, "{{ secret.API_KEY }}");
    });
    expect(useRadomeStore.getState().auth).toMatchObject({
      type: "api_key",
      apiKeyName: "X-Custom-Key",
      apiKeyValue: "{{ secret.API_KEY }}",
      apiKeyIn: "query",
    });
    const hint = container.querySelector('[data-testid="auth-template-hint"]');
    expect(hint?.textContent).toContain("{{ env.NAME }}");
    expect(hint?.textContent).toContain("{{ secret.NAME }}");
  });

  it("keeps Basic/Bearer/AWS template fields and shows inline warnings for digest and gcp_jwt", async () => {
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Auth", true);
    const authType = () =>
      container.querySelector<HTMLSelectElement>('[aria-label="Authentication Type"]')!;
    const warning = () => container.querySelector('[data-testid="auth-unsupported-note"]');

    act(() => {
      setSelectValue(authType(), "bearer");
    });
    expect(
      container.querySelector('[aria-label="Bearer token"]')?.getAttribute("placeholder"),
    ).toBe("{{ secret.API_TOKEN }}");
    expect(warning()).toBeNull();

    act(() => {
      setSelectValue(authType(), "basic");
    });
    expect(
      container.querySelector('[aria-label="Auth username"]')?.getAttribute("placeholder"),
    ).toContain("{{ env.USERNAME }}");
    expect(
      container.querySelector('[aria-label="Auth password"]')?.getAttribute("placeholder"),
    ).toBe("{{ secret.PASSWORD }}");
    expect(warning()).toBeNull();

    act(() => {
      setSelectValue(authType(), "aws_sigv4");
    });
    expect(
      container.querySelector('[aria-label="AWS Access Key ID"]')?.getAttribute("placeholder"),
    ).toContain("{{ env.AWS_ACCESS_KEY_ID }}");
    expect(
      container
        .querySelector('[aria-label="AWS Secret Key Vault Ref"]')
        ?.getAttribute("placeholder"),
    ).toBe("{{ secret.AWS_SECRET }}");
    expect(
      container.querySelector('[aria-label="AWS Region"]')?.getAttribute("placeholder"),
    ).toContain("{{ env.AWS_REGION }}");
    expect(
      container.querySelector('[aria-label="AWS Service"]')?.getAttribute("placeholder"),
    ).toContain("{{ env.AWS_SERVICE }}");
    expect(warning()).toBeNull();

    act(() => {
      setSelectValue(authType(), "digest");
    });
    const digestWarning = warning();
    expect(digestWarning?.getAttribute("role")).toBe("alert");
    expect(digestWarning?.textContent).toContain(
      "HTTP Digest auth is not yet supported for desktop sends",
    );
    expect(digestWarning?.textContent).toContain("send will return an error");
    expect(container.querySelector('[aria-label="Auth username"]')).not.toBeNull();

    act(() => {
      setSelectValue(authType(), "gcp_jwt");
    });
    const gcpWarning = warning();
    expect(gcpWarning?.textContent).toContain(
      "GCP Service Account JWT auth is not yet supported for desktop sends",
    );
    expect(gcpWarning?.textContent).toContain("send will return an error");
    expect(container.querySelector('[aria-label="GCP Service Account Email"]')).not.toBeNull();
    expect(container.querySelector('[aria-label="GCP Audience"]')).not.toBeNull();

    act(() => {
      setSelectValue(authType(), "none");
    });
    expect(warning()).toBeNull();
  });
});

describe("RequestPane env hint and existing tabs", () => {
  it("shows env hints and keeps params, headers, cookies, chain/tests, TLS/proxy, and scripts working", async () => {
    const container = mountPane();
    await flushAsync();

    const envHint = container.querySelector('[data-testid="env-template-hint"]');
    expect(envHint?.textContent).toContain("staging");
    expect(envHint?.textContent).toContain("{{ env.BASE_URL }}");
    expect(envHint?.textContent).toContain("{{ secret.API_TOKEN }}");
    expect(
      container.querySelector('[aria-label="Request URL"]')?.getAttribute("placeholder"),
    ).toContain("{{ env.BASE_URL }}");

    // Params
    clickButton(container, "Params (");
    clickButton(container, "Add Param");
    expect(useRadomeStore.getState().queryParams).toHaveLength(1);
    expect(useRadomeStore.getState().url).toContain("param=");

    // Headers
    clickButton(container, "Headers (");
    clickButton(container, "Add Header");
    expect(useRadomeStore.getState().headers).toHaveLength(2);

    // Cookies
    clickButton(container, "Cookies (");
    clickButton(container, "Add Cookie");
    expect(useRadomeStore.getState().cookies).toHaveLength(1);

    // Chain & Tests (assertions + chain DAG)
    clickButton(container, "Chain & Tests (");
    clickButton(container, "Add Assertion");
    clickButton(container, "Add Chain Rule");
    expect(useRadomeStore.getState().assertions).toHaveLength(1);
    expect(useRadomeStore.getState().chainRules).toHaveLength(1);

    // Auth tab also hosts TLS/mTLS & Proxy sections.
    clickButton(container, "Auth", true);
    expect(container.querySelector('[aria-label="Custom CA Certificate Path"]')).not.toBeNull();
    expect(container.querySelector('[aria-label="Client mTLS Cert Path"]')).not.toBeNull();
    expect(container.querySelector('[aria-label="Client mTLS Key Path"]')).not.toBeNull();
    const proxyLabel = Array.from(container.querySelectorAll("label")).find((label) =>
      (label.textContent ?? "").includes("Proxy"),
    );
    const proxyCheckbox = proxyLabel?.querySelector<HTMLInputElement>('input[type="checkbox"]');
    expect(proxyCheckbox).not.toBeNull();
    const proxyUrl = container.querySelector<HTMLInputElement>('[aria-label="Proxy URL"]')!;
    expect(proxyUrl.disabled).toBe(true);
    act(() => {
      proxyCheckbox!.click();
    });
    expect(useRadomeStore.getState().proxy.enabled).toBe(true);
    expect(proxyUrl.disabled).toBe(false);

    // Scripts tab
    clickButton(container, "Scripts", true);
    expect(findButton(container, "Pre-Request", true)).toBeTruthy();
    expect(findButton(container, "Post-Response", true)).toBeTruthy();
    expect(findButton(container, "Test Run", true)).toBeTruthy();
    clickButton(container, "Post-Response", true);
    expect(container.querySelector("[data-cm-slot='post-script']")).not.toBeNull();
  });

  it("sends merged base+active env and null GET body when Test Run executes QuickJS scripts", async () => {
    useRadomeStore.setState({
      method: "get",
      url: "https://staging.override/v1/items",
      body: '{"should":"be-null"}',
      headers: [
        { id: "hdr-1", name: "Accept", value: "application/json", enabled: true },
        { id: "hdr-2", name: "X-Disabled", value: "no", enabled: false },
      ],
    });
    const spy = vi.spyOn(tauri, "runQuickJsScript").mockResolvedValue({
      phase: "pre",
      durationMs: 2,
      memoryLimitMb: 32,
      timeoutMs: 3000,
      logs: [],
      error: null,
      mutatedVars: {},
    });
    const container = mountPane();
    await flushAsync();
    clickButton(container, "Scripts", true);

    await act(async () => {
      findButton(container, "Test Run", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await waitFor(
      () => spy.mock.calls.length === 1 && useRadomeStore.getState().scriptReports.length === 1,
    );

    const args = spy.mock.calls[0]?.[0];
    expect(args?.phase).toBe("pre");
    const context = JSON.parse(args?.contextJson ?? "{}") as {
      request: {
        method: string;
        url: string;
        headers: Array<[string, string]>;
        body: string | null;
      };
      env: Record<string, string>;
    };
    expect(context.request.method).toBe("get");
    expect(context.request.body).toBeNull();
    expect(context.request.headers).toEqual([["Accept", "application/json"]]);
    expect(context.env.BASE_URL).toBe("https://staging.override");
    expect(context.env.API_TOKEN).toBe("token-value");
  });
});
