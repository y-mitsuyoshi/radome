// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { formatShortcut } from "../lib/responseUtils";
import * as tauri from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type { CollectionNode } from "../lib/types";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function mountApp(): HTMLDivElement {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(<App />);
  });
  mounted.push({ root, container });
  return container;
}

async function flushAsync(): Promise<void> {
  await act(async () => {
    for (let i = 0; i < 6; i += 1) {
      await Promise.resolve();
    }
  });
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

function setInputValue(input: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  const proto =
    input instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  act(() => {
    setter?.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

function setSelectValue(select: HTMLSelectElement, value: string): void {
  const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set;
  act(() => {
    setter?.call(select, value);
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

const sampleTree: CollectionNode[] = [
  {
    id: "fld-users",
    kind: "folder",
    name: "Users",
    relativePath: "collections/users",
    headers: [{ name: "X-Scope", value: "users", enabled: true }],
    variables: { USER_ROLE: "admin" },
    children: [
      {
        id: "req-list-users",
        kind: "request",
        name: "List Users",
        protocol: "http",
        method: "GET",
        url: "{{ env.BASE_URL }}/v1/users",
        tags: ["users"],
        headers: [["Accept", "application/json"]],
        body: '{"filter":"active"}',
        relativePath: "collections/users/list_users.req.yaml",
        inheritedFromFolder: {
          folderPath: "collections/users",
          folderChain: ["collections/users"],
          headers: [{ name: "X-Scope", value: "users", enabled: true }],
          variables: { USER_ROLE: "admin" },
        },
      },
    ],
  },
  {
    id: "fld-billing",
    kind: "folder",
    name: "Billing",
    relativePath: "collections/billing",
    children: [],
  },
];

beforeEach(() => {
  useRadomeStore.setState({
    tabs: [
      {
        id: "tab-v3-1",
        title: "Untitled Request",
        relativePath: null,
        dirty: false,
        protocol: "http",
        method: "GET",
        url: "https://dev.local/v1/health",
        queryParams: [],
        headers: [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }],
        body: '{\n  "hello": "radome"\n}',
        bodyMode: "json",
        formRows: [{ id: "frm-1", name: "field1", value: "val1", enabled: true, kind: "text" }],
        binaryFilePath: "",
        binaryFileName: "",
        binaryDataBase64: null,
        binaryContentType: "application/octet-stream",
        binaryPreviewDataUrl: null,
        auth: { type: "none" },
        tls: { caCertPath: "", clientCertPath: "", clientKeyPath: "", dangerSkipVerifyForHost: null },
        proxy: { enabled: false, url: "", noProxy: "localhost,127.0.0.1" },
        settings: { followRedirects: true, maxRedirects: 10, timeoutMs: 30000, useCookieJar: true },
        examples: [],
        inheritedFromFolder: null,
        assertions: [],
        chainRules: [],
        preScript: "// pre\n",
        postScript: "// post\n",
        response: null,
        assertionResults: [],
      },
    ],
    activeTabId: "tab-v3-1",
    activeRequestTitle: "Untitled Request",
    activeRelativePath: null,
    activeTabDirty: false,
    protocol: "http",
    method: "GET",
    url: "https://dev.local/v1/health",
    headers: [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }],
    body: '{\n  "hello": "radome"\n}',
    bodyMode: "json",
    auth: { type: "none" },
    settings: { followRedirects: true, maxRedirects: 10, timeoutMs: 30000, useCookieJar: true },
    examples: [],
    inheritedFromFolder: null,
    isSending: false,
    error: null,
    toastMessage: null,
    response: null,
    assertionResults: [],
    scriptReports: [],
    history: [],
    diffBaselineId: null,
  });

  useWorkspaceStore.setState({
    workspace: {
      schema_version: 1,
      id: "ws_v3",
      name: "radome-v3",
      ai_policy: "local_only",
      path: "./workspace",
    },
    workspaces: [{ path: "./workspace", name: "radome-v3", available: true }],
    workspaceReady: true,
    locale: "en",
    theme: "dark",
    activeEnv: "dev",
    tree: sampleTree,
    globalVariables: { REGION: "ap-northeast-1" },
    commandPaletteOpen: false,
    envDrawerOpen: false,
    toolsDrawerOpen: false,
    aiDrawerOpen: false,
    migrationModalOpen: false,
    runnerDrawerOpen: false,
    settingsModalOpen: false,
    workspaceManagerOpen: false,
    folderSettingsTarget: null,
    networkConsoleOpen: false,
    layoutSplit: "horizontal",
    runnerFolderPath: "",
    runnerReport: null,
    lastWorkspaceExport: null,
    lastOpenApiSync: null,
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

describe("Radome V3 UX, Bugfixes & Full Parity", () => {
  it("creates a request directly inside a folder via folder '+' button and supports DnD move_workspace_node", async () => {
    const saveSpy = vi.spyOn(tauri, "saveWorkspaceRequest");
    const moveSpy = vi.spyOn(tauri, "moveWorkspaceNode");
    vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue(sampleTree);

    const container = mountApp();
    await flushAsync();

    // 1. Click explicit '+' on folder 'Users'
    const addBtn = container.querySelector(
      '[data-testid="folder-add-request-fld-users"]',
    ) as HTMLButtonElement | null;
    expect(addBtn).not.toBeNull();
    await act(async () => {
      addBtn?.click();
      await Promise.resolve();
    });
    await flushAsync();

    expect(saveSpy).toHaveBeenCalledTimes(1);
    expect(saveSpy.mock.calls[0]?.[0]).toMatch(/^collections\/users\/new_request_\d+\.req\.yaml$/);

    // 2. Drag request row onto 'Billing' folder row -> calls move_workspace_node
    const billingFolder = container.querySelector('[data-testid="folder-row-fld-billing"]') as HTMLElement;
    expect(billingFolder).not.toBeNull();
    const dropEvent = new Event("drop", { bubbles: true, cancelable: true }) as Event & {
      dataTransfer: { getData: (t: string) => string };
    };
    Object.defineProperty(dropEvent, "dataTransfer", {
      value: { getData: () => "collections/users/list_users.req.yaml" },
    });
    await act(async () => {
      billingFolder.dispatchEvent(dropEvent);
      await Promise.resolve();
    });
    await flushAsync();

    expect(moveSpy).toHaveBeenCalledWith(
      "collections/users/list_users.req.yaml",
      "collections/billing",
    );
  });

  it("preserves unsaved draft requests and open tabs when creating a new folder (P0-2)", async () => {
    vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue(sampleTree);
    vi.spyOn(tauri, "createWorkspaceFolder").mockResolvedValue({
      id: "fld-new-1",
      kind: "folder",
      name: "Auth",
      relativePath: "collections/auth",
      children: [],
    });

    const container = mountApp();
    await flushAsync();

    // Create unsaved draft request
    act(() => {
      findButton(container, "+ New Request").click();
    });
    await flushAsync();
    const draftCountBefore = useWorkspaceStore
      .getState()
      .tree.filter((n) => n.kind === "request" && !n.relativePath).length;
    expect(draftCountBefore).toBe(1);
    const tabsBefore = useRadomeStore.getState().tabs.length;

    // Create a new folder
    await act(async () => {
      await useWorkspaceStore.getState().createFolderInWorkspace("Auth");
    });

    const draftsAfter = useWorkspaceStore
      .getState()
      .tree.filter((n) => n.kind === "request" && !n.relativePath);
    expect(draftsAfter).toHaveLength(1);
    expect(useRadomeStore.getState().tabs).toHaveLength(tabsBefore);
  });

  it("keeps activeTabDirty=false (no false unsaved dot) when opening a saved request and syncing CodeMirror (P1-8)", async () => {
    vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue(sampleTree);
    const container = mountApp();
    await flushAsync();

    // Open Body tab so CodeMirrorPool is active and visible
    act(() => {
      findButton(container, "Body", true).click();
    });

    // Click saved request 'List Users'
    act(() => {
      findButton(container, "List Users").click();
    });
    await flushAsync();

    expect(useRadomeStore.getState().activeTabDirty).toBe(false);
    expect(container.querySelector('[data-testid="tab-dirty-dot"]')).toBeNull();
    // Folder inheritance badge is shown for inherited request
    expect(container.querySelector('[data-testid="folder-inheritance-badge"]')?.textContent).toContain(
      "collections/users",
    );
  });

  it("displays exact raw PNG bytes (89 50 4e 47) in HEX view via readPayloadRawSlice (P0-4) and formats platform shortcuts (P1-7)", async () => {
    const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    const rawSpy = vi.spyOn(tauri, "readPayloadRawSlice").mockResolvedValue(pngBytes);

    useRadomeStore.setState({
      response: {
        executionId: "exec_png_hex",
        status: 200,
        finalUrl: "http://mock.invalid/mock-png",
        headers: [["content-type", "image/png"]],
        totalBytes: pngBytes.byteLength,
        totalLines: 1,
        sha256Hex: "a".repeat(64),
        timing: { ttfb_ms: 4, download_ms: 2, total_ms: 6, redirects_followed: 0 },
        isSpilled: false,
        previewText: "\uFFFDPNG",
      },
    });

    const container = mountApp();
    await flushAsync();

    // Check platform-aware shortcut formatting (never overlapping ⌘ glyph)
    expect(formatShortcut("K", { platform: "Win32", userAgent: "Windows" })).toBe("Ctrl+K");
    expect(formatShortcut("S", { platform: "MacIntel", userAgent: "Macintosh" })).toBe("Cmd+S");
    expect(container.textContent).not.toContain("⌘");

    await act(async () => {
      findButton(container, "hex", true).click();
      await Promise.resolve();
    });
    await flushAsync();

    expect(rawSpy).toHaveBeenCalledWith("exec_png_hex", 0, 65536);
    const hexText = container.querySelector('[data-testid="response-hex-dump"]')?.textContent ?? "";
    expect(hexText).toContain("89 50 4e 47 0d 0a 1a 0a");
    expect(hexText).not.toContain("ef bf bd");
  });

  it("supports Workspace Manager templates/rename, Folder Settings modal, and Request Settings forwarding", async () => {
    const updateWsSpy = vi.spyOn(tauri, "updateWorkspaceConfig");
    const initWsSpy = vi.spyOn(tauri, "initRadomeWorkspace");
    const folderMetaSpy = vi.spyOn(tauri, "saveFolderMeta");
    const execSpy = vi.spyOn(tauri, "executeHttpRequest");
    vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue(sampleTree);

    const container = mountApp();
    await flushAsync();

    // 1. Open Workspace Manager from sidebar switcher
    act(() => {
      (container.querySelector('[data-testid="workspace-switcher-toggle"]') as HTMLButtonElement).click();
    });
    await flushAsync();
    act(() => {
      (container.querySelector('[data-testid="workspace-manage-btn"]') as HTMLButtonElement).click();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="workspace-manager-modal"]')).not.toBeNull();
    const wsNameInput = container.querySelector('[aria-label="Active workspace name"]') as HTMLInputElement;
    setInputValue(wsNameInput, "Renamed Workspace");
    await act(async () => {
      findButton(container, "Save Workspace Settings").click();
      await Promise.resolve();
    });
    await flushAsync();
    expect(updateWsSpy).toHaveBeenCalledWith(
      expect.objectContaining({ name: "Renamed Workspace" }),
    );

    // Switch to Create New tab and select graphql template
    act(() => {
      findButton(container, "Create New").click();
    });
    setInputValue(
      container.querySelector('[aria-label="New workspace path"]') as HTMLInputElement,
      "/tmp/gql-ws",
    );
    act(() => {
      (container.querySelector('[data-testid="ws-template-graphql"]') as HTMLButtonElement).click();
    });
    await act(async () => {
      findButton(container, "Initialize", true).click();
      await Promise.resolve();
    });
    await flushAsync();
    expect(initWsSpy).toHaveBeenCalledWith("/tmp/gql-ws", "", "graphql");

    // 2. Open Folder Settings modal via folder menu '⋯'
    act(() => {
      (container.querySelector('[data-testid="folder-menu-fld-users"]') as HTMLButtonElement).click();
    });
    await flushAsync();
    act(() => {
      findButton(container, "Folder Settings (_folder.yaml)").click();
    });
    await flushAsync();
    expect(container.querySelector('[data-testid="folder-settings-modal"]')).not.toBeNull();
    await act(async () => {
      findButton(container, "Save _folder.yaml").click();
      await Promise.resolve();
    });
    await flushAsync();
    expect(folderMetaSpy).toHaveBeenCalledWith(
      expect.objectContaining({ relativePath: "collections/users" }),
    );

    // Workspace creation resets draft tabs to a fresh blank tab (H1 fix); prepare a URL for this request.
    useRadomeStore.setState({ url: "https://dev.local/v1/health" });

    // 3. Configure Request Settings tab and verify executeHttpRequest receives overrides
    act(() => {
      findButton(container, "Settings", true).click();
    });
    expect(container.querySelector('[data-testid="request-settings-panel"]')).not.toBeNull();
    const followBox = container.querySelector(
      '[aria-label="Follow HTTP redirects"]',
    ) as HTMLInputElement;
    act(() => {
      followBox.click();
    });
    setInputValue(container.querySelector('[aria-label="Timeout (ms)"]') as HTMLInputElement, "5000");

    await act(async () => {
      await useRadomeStore.getState().sendRequest();
    });
    expect(execSpy).toHaveBeenCalledWith(
      expect.objectContaining({ followRedirects: false, timeoutMs: 5000 }),
    );
  });

  it("supports Global Variables, deduplicated base precedence, and inline Variables popover", async () => {
    const saveGlobalsSpy = vi.spyOn(tauri, "saveGlobalVariables");
    useRadomeStore.setState({ url: "{{ env.BASE_URL }}/v1/users" });
    useWorkspaceStore.setState({ activeEnv: "base" });

    const container = mountApp();
    await flushAsync();

    // Open Variables popover on Resolved URL bar
    const inspectBtn = container.querySelector('[data-testid="vars-inspect-toggle"]') as HTMLButtonElement;
    expect(inspectBtn).not.toBeNull();
    act(() => {
      inspectBtn.click();
    });
    const popover = container.querySelector('[data-testid="vars-inspect-popover"]');
    expect(popover).not.toBeNull();
    expect(popover?.textContent).toContain("BASE_URL");

    // Open Env & Vault drawer -> verify no 'base < base' duplication
    act(() => {
      findButton(container, "Vault & Env").click();
    });
    await flushAsync();
    const precText = container.querySelector('[data-testid="env-precedence-text"]')?.textContent ?? "";
    expect(precText).not.toContain("base < base");
    expect(precText).toContain("global < base");

    // Switch to Global tab, add a variable, and save
    act(() => {
      (container.querySelector('[data-testid="env-global-tab-btn"]') as HTMLButtonElement).click();
    });
    await flushAsync();
    act(() => {
      findButton(container, "+ Add Variable").click();
    });
    const keyInputs = container.querySelectorAll('[aria-label="Global variable key"]');
    const valInputs = container.querySelectorAll('[aria-label="Global variable value"]');
    setInputValue(keyInputs[keyInputs.length - 1] as HTMLInputElement, "REGION");
    setInputValue(valInputs[valInputs.length - 1] as HTMLInputElement, "ap-northeast-1");
    await act(async () => {
      (container.querySelector('[data-testid="save-globals-btn"]') as HTMLButtonElement).click();
      await Promise.resolve();
    });
    expect(saveGlobalsSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        ORG_REGION: "ap-northeast-1",
        CLIENT_APP: "radome-desktop",
        REGION: "ap-northeast-1",
      }),
    );
  });

  it("renders JSON Tree Viewer with JSONPath copy, Ctrl+F search, Saved Examples, and Network Console redirects", async () => {
    const saveExSpy = vi.spyOn(tauri, "saveResponseExample");
    const serveMockSpy = vi.spyOn(tauri, "serveExamplesInMock");

    useRadomeStore.setState({
      activeRelativePath: "collections/users/list_users.req.yaml",
      response: {
        executionId: "exec_json_tree",
        status: 200,
        finalUrl: "https://final.example.invalid/v1/users",
        headers: [["content-type", "application/json"]],
        totalBytes: 48,
        totalLines: 1,
        sha256Hex: "c".repeat(64),
        timing: { ttfb_ms: 5, download_ms: 2, total_ms: 7, redirects_followed: 1 },
        isSpilled: false,
        previewText: '{"data":{"id":"usr_42","ok":true}}',
        sentHeaders: [
          ["accept", "application/json"],
          ["authorization", "[REDACTED]"],
        ],
        redirectHops: [
          {
            fromUrl: "http://start.invalid/u",
            toUrl: "https://final.example.invalid/v1/users",
            status: 302,
            strippedHeaders: ["authorization", "cookie"],
          },
        ],
      },
    });

    const container = mountApp();
    await flushAsync();

    // 1. Ctrl+F focuses response search & shows match count
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "f", ctrlKey: true, bubbles: true }));
    });
    const searchInput = container.querySelector('[aria-label="Search response"]') as HTMLInputElement;
    setInputValue(searchInput, "usr_42");
    expect(container.querySelector('[data-testid="response-search-controls"]')?.textContent).toContain(
      "1 / 1",
    );

    // 2. JSON Tree view + JSONPath copy
    act(() => {
      findButton(container, "tree", true).click();
    });
    expect(container.querySelector('[data-testid="json-tree-viewer"]')).not.toBeNull();
    const copyPathBtn = container.querySelector(
      '[data-testid="copy-jsonpath-$.data.id"]',
    ) as HTMLButtonElement;
    expect(copyPathBtn).not.toBeNull();
    await act(async () => {
      copyPathBtn.click();
      await Promise.resolve();
    });
    expect(container.querySelector('[data-testid="jsonpath-copied-badge"]')?.textContent).toContain(
      "$.data.id",
    );

    // 3. Save Response Example & Serve in Mock
    act(() => {
      (container.querySelector('[data-testid="save-response-example-btn"]') as HTMLButtonElement).click();
    });
    await act(async () => {
      (container.querySelector('[data-testid="confirm-save-example-btn"]') as HTMLButtonElement).click();
      await Promise.resolve();
    });
    await flushAsync();
    expect(saveExSpy).toHaveBeenCalledWith(
      "collections/users/list_users.req.yaml",
      expect.objectContaining({ status: 200 }),
    );

    act(() => {
      findButton(container, "Examples (").click();
    });
    await act(async () => {
      (container.querySelector('[data-testid="serve-examples-mock-btn"]') as HTMLButtonElement).click();
      await Promise.resolve();
    });
    expect(serveMockSpy).toHaveBeenCalled();

    // 4. Expand Bottom Network Console & verify redirect hops + stripped headers
    act(() => {
      (container.querySelector('[data-testid="network-console-toggle"]') as HTMLButtonElement).click();
    });
    const hop = container.querySelector('[data-testid="console-redirect-hop"]');
    expect(hop?.textContent).toContain("302");
    expect(hop?.textContent).toContain("authorization, cookie");
  });

  it("supports Data-Driven Collection Runner, Workspace Export, OpenAPI Bidirectional Sync, and Split Toggle", async () => {
    const runSpy = vi.spyOn(tauri, "runCollection");
    const exportSpy = vi.spyOn(tauri, "exportWorkspaceCollection");
    const oasToColSpy = vi.spyOn(tauri, "generateCollectionFromOpenApi");
    const wsToOasSpy = vi.spyOn(tauri, "generateOpenApiFromWorkspace");
    const oasToMockSpy = vi.spyOn(tauri, "generateMockRoutesFromOpenApi");
    vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue(sampleTree);

    const container = mountApp();
    await flushAsync();

    // 1. Toggle Horizontal -> Vertical split
    const mainEl = container.querySelector("main");
    expect(mainEl?.getAttribute("data-layout-split")).toBe("horizontal");
    act(() => {
      (container.querySelector('[data-testid="layout-split-toggle"]') as HTMLButtonElement).click();
    });
    expect(mainEl?.getAttribute("data-layout-split")).toBe("vertical");

    // 2. Data-Driven Collection Runner
    act(() => {
      findButton(container, "Runner", true).click();
    });
    await flushAsync();
    const folderSelect = container.querySelector(
      '[data-testid="runner-folder-select"]',
    ) as HTMLSelectElement;
    expect(folderSelect.value).toBe("");
    setInputValue(container.querySelector('[aria-label="Iterations"]') as HTMLInputElement, "2");
    setSelectValue(container.querySelector('[aria-label="Data File"]') as HTMLSelectElement, "csv");
    setInputValue(
      container.querySelector('[aria-label="Runner data rows"]') as HTMLTextAreaElement,
      "id\n1\n2",
    );
    await act(async () => {
      findButton(container, "Run Collection", true).click();
      await Promise.resolve();
    });
    await flushAsync();

    expect(runSpy).toHaveBeenCalledWith(
      "",
      "dev",
      false,
      expect.objectContaining({ iterations: 2, dataCsv: "id\n1\n2" }),
    );
    expect(container.querySelector('[data-testid="runner-export-junit"]')).not.toBeNull();
    expect(container.querySelector('[data-testid="runner-export-json"]')).not.toBeNull();
    act(() => {
      findButton(container, "Close", true).click();
    });

    // 3. ToolsDrawer Export & OpenAPI Bidirectional Sync
    act(() => {
      findButton(container, "Tools", true).click();
    });
    await flushAsync();
    act(() => {
      findButton(container, "Export", true).click();
    });
    await act(async () => {
      (container.querySelector('[data-testid="run-export-btn"]') as HTMLButtonElement).click();
      await Promise.resolve();
    });
    await flushAsync();
    expect(exportSpy).toHaveBeenCalledWith("insomnia_v4", true);
    expect(container.querySelector('[data-testid="workspace-export-result"]')).not.toBeNull();

    act(() => {
      findButton(container, "OpenAPI & Mock").click();
    });
    await act(async () => {
      (container.querySelector('[data-testid="oas-to-collection-btn"]') as HTMLButtonElement).click();
      (container.querySelector('[data-testid="ws-to-oas-btn"]') as HTMLButtonElement).click();
      (container.querySelector('[data-testid="oas-to-mock-btn"]') as HTMLButtonElement).click();
      await Promise.resolve();
    });
    await flushAsync();
    expect(oasToColSpy).toHaveBeenCalled();
    expect(wsToOasSpy).toHaveBeenCalled();
    expect(oasToMockSpy).toHaveBeenCalled();
  });

  it("serializes non-HTTP protocol saves to exact Rust DTO schema and resets stale body/formRows on switch", async () => {
    const saveSpy = vi.spyOn(tauri, "saveWorkspaceRequest");
    const execSpy = vi.spyOn(tauri, "executeHttpRequest");

    const container = mountApp();
    await flushAsync();

    // 1. Switch to gRPC, configure metadata, save -> verify endpoint + HeaderItemDto[] metadata
    act(() => {
      useRadomeStore.setState({
        protocol: "grpc",
        url: "https://grpc.example.invalid:443",
        activeRequestTitle: "Health Check",
        grpcConfig: {
          protoPath: "specs/health.proto",
          service: "grpc.health.v1.Health",
          method: "Check",
          streamMode: "unary",
          metadata: [{ name: "x-trace", value: "abc", enabled: true }],
          payloadJson: "{}",
        },
      });
    });

    await act(async () => {
      (container.querySelector('[data-testid="save-request-btn"]') as HTMLButtonElement).click();
      await Promise.resolve();
    });
    expect(saveSpy).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({
        protocol: "grpc",
        graphql: undefined,
        websocket: undefined,
        sse: undefined,
        mcp: undefined,
        grpc: expect.objectContaining({
          endpoint: "https://grpc.example.invalid:443",
          metadata: [{ name: "x-trace", value: "abc", enabled: true }],
        }),
      }),
    );

    // 2. Loading a request without body or formFields resets stale body & formRows (no leak!)
    act(() => {
      useRadomeStore.setState({
        body: '{"stale":true}',
        formRows: [{ id: "f-stale", name: "secret_field", value: "leaked", enabled: true }],
      });
      useRadomeStore.getState().loadFromCollectionRequest({
        id: "req-clean",
        name: "Clean GET",
        protocol: "http",
        method: "GET",
        url: "https://api.example.invalid/v1/clean",
        relativePath: "collections/users/clean.req.yaml",
      });
    });
    expect(useRadomeStore.getState().body).toBe("");
    expect(useRadomeStore.getState().formRows).toEqual([]);

    // 3. Folder-scoped request without own templates sends envName WITHOUT shadowing folder vars in envOverrides
    act(() => {
      useWorkspaceStore.setState({ activeEnv: "staging", runtimeEnvOverrides: {} });
    });
    await act(async () => {
      await useRadomeStore.getState().sendRequest();
    });
    const lastExecArg = execSpy.mock.calls[execSpy.mock.calls.length - 1]?.[0];
    expect(lastExecArg?.envName).toBe("staging");
    expect(lastExecArg?.envOverrides).toBeUndefined();
    expect(lastExecArg?.folderPath).toBe("collections/users");
  });

  it("caps deeply nested (>32) and wide (>200) JSON safely in JsonTreeViewer without stack overflow", async () => {
    let deep: Record<string, unknown> = { leaf: "ok" };
    for (let i = 0; i < 40; i += 1) {
      deep = { child: deep };
    }
    const wide = Array.from({ length: 250 }, (_, idx) => idx);
    useRadomeStore.setState({
      response: {
        executionId: "exec_deep_wide",
        status: 200,
        finalUrl: "http://mock.invalid/deep",
        headers: [["content-type", "application/json"]],
        totalBytes: 4096,
        totalLines: 1,
        sha256Hex: "d".repeat(64),
        timing: { ttfb_ms: 2, download_ms: 1, total_ms: 3, redirects_followed: 0 },
        isSpilled: false,
        previewText: JSON.stringify({ deep, wide }),
      },
    });

    const container = mountApp();
    await flushAsync();
    act(() => {
      findButton(container, "tree", true).click();
    });
    act(() => {
      findButton(container, "Expand All", true).click();
    });
    expect(container.querySelector('[data-testid="json-tree-depth-capped"]')).not.toBeNull();
    expect(container.querySelector('[data-testid="json-tree-truncated"]')).not.toBeNull();
  });

  it("closes Save-to-Folder popover on Escape and triggers inline workspace export from WorkspaceManagerModal", async () => {
    const exportSpy = vi.spyOn(tauri, "exportWorkspaceCollection");
    const origCreateObjectUrl = URL.createObjectURL;
    const origRevokeObjectUrl = URL.revokeObjectURL;
    URL.createObjectURL = vi.fn(() => "blob:mock-export");
    URL.revokeObjectURL = vi.fn();
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    try {
      const container = mountApp();
      await flushAsync();

      // 1. Open Save-to-Folder popover and press Escape -> closes cleanly
      act(() => {
        (container.querySelector('[data-testid="save-folder-toggle"]') as HTMLButtonElement).click();
      });
      expect(container.querySelector('[data-testid="save-folder-popover"]')).not.toBeNull();
      act(() => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      });
      expect(container.querySelector('[data-testid="save-folder-popover"]')).toBeNull();

      // 2. Open WorkspaceManagerModal and trigger inline export
      act(() => {
        useWorkspaceStore.setState({ workspaceManagerOpen: true });
      });
      await flushAsync();
      const formatSel = container.querySelector(
        '[data-testid="ws-modal-export-format"]',
      ) as HTMLSelectElement;
      setSelectValue(formatSel, "postman_v21");
      await act(async () => {
        (container.querySelector('[data-testid="ws-modal-export-btn"]') as HTMLButtonElement).click();
        await Promise.resolve();
      });
      await flushAsync();

      expect(exportSpy).toHaveBeenCalledWith("postman_v21", true);
      expect(clickSpy).toHaveBeenCalled();
    } finally {
      URL.createObjectURL = origCreateObjectUrl;
      URL.revokeObjectURL = origRevokeObjectUrl;
      clickSpy.mockRestore();
    }
  });
});
