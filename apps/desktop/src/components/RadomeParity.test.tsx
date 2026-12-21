// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { SplashScreen } from "./SplashScreen";
import * as tauri from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function mountNode(node: React.ReactElement) {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(node);
  });
  mounted.push({ root, container });
  return container;
}

async function flushAsync(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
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
  setter?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.dispatchEvent(new Event("change", { bubbles: true }));
}

function setSelectValue(select: HTMLSelectElement, value: string): void {
  const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set;
  setter?.call(select, value);
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

type TauriTestWindow = Window & {
  __TAURI_INTERNALS__?: {
    convertFileSrc?: (filePath: string, protocol?: string) => string;
  };
};

beforeEach(() => {
  delete (window as unknown as TauriTestWindow).__TAURI_INTERNALS__;
  document.documentElement.classList.remove("radome-light");
  document.documentElement.classList.add("dark");

  useRadomeStore.setState({
    tabs: [
      {
        id: "tab-1",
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
        binaryFileName: "",
        binaryDataBase64: null,
        binaryContentType: "application/octet-stream",
        binaryPreviewDataUrl: null,
        auth: { type: "none" },
        tls: { caCertPath: "", clientCertPath: "", clientKeyPath: "", dangerSkipVerifyForHost: null },
        proxy: { enabled: false, url: "", noProxy: "localhost,127.0.0.1" },
        assertions: [],
        chainRules: [],
        preScript: "// pre\n",
        postScript: "// post\n",
        response: null,
        assertionResults: [],
      },
    ],
    activeTabId: "tab-1",
    activeRequestTitle: "Untitled Request",
    activeRelativePath: null,
    activeTabDirty: false,
    protocol: "http",
    method: "GET",
    url: "https://dev.local/v1/health",
    headers: [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }],
    body: '{\n  "hello": "radome"\n}',
    bodyMode: "json",
    formRows: [{ id: "frm-1", name: "field1", value: "val1", enabled: true, kind: "text" }],
    binaryFileName: "",
    binaryDataBase64: null,
    binaryContentType: "application/octet-stream",
    binaryPreviewDataUrl: null,
    auth: { type: "none" },
    isSending: false,
    error: null,
    toastMessage: null,
    pendingProdConfirm: null,
    response: null,
    assertionResults: [],
    history: [],
    diffBaselineId: null,
  });

  useWorkspaceStore.setState({
    activeEnv: "dev",
    theme: "dark",
    locale: "en",
    envDrawerOpen: false,
    toolsDrawerOpen: false,
    aiDrawerOpen: false,
    migrationModalOpen: false,
    runnerDrawerOpen: false,
    settingsModalOpen: false,
    commandPaletteOpen: false,
    migrationPreview: null,
    migrationApplyResult: null,
    runnerReport: null,
    lastTeamBundleExport: null,
    lastTeamBundleImport: null,
    teamPolicy: {
      teamName: "Platform API Engineering",
      organization: "Radome Labs",
      aiPolicy: "local_only",
      requireProdConfirmation: true,
      productionEnvNames: ["prod", "production"],
      defaultHeaders: [],
      sharedNotes: "",
    },
  });
});

afterEach(() => {
  vi.useRealTimers();
  delete (window as unknown as TauriTestWindow).__TAURI_INTERNALS__;
  for (const entry of mounted) {
    act(() => {
      entry.root.unmount();
    });
    entry.container.remove();
  }
  mounted = [];
});

describe("Radome Brand, Parity & Security UI", () => {
  it("renders minimal SplashScreen with unified radome-icon-512.png and fades out once ready", () => {
    vi.useFakeTimers();
    const container = document.createElement("div");
    document.body.appendChild(container);
    const root = createRoot(container);
    mounted.push({ root, container });

    act(() => {
      root.render(<SplashScreen ready={false} skip={false} />);
    });

    const splash = container.querySelector('[data-testid="radome-splash-screen"]');
    expect(splash).not.toBeNull();
    const img = splash?.querySelector("img");
    expect(img?.getAttribute("src")).toBe("/radome-icon-512.png");
    expect(splash?.textContent).toContain("Radome");
    expect(splash?.textContent).not.toContain("Geodesic");
    expect(splash?.textContent).not.toContain("Initializing");

    act(() => {
      root.render(<SplashScreen ready={true} skip={false} />);
    });
    act(() => {
      vi.advanceTimersByTime(250);
    });
    expect(
      container.querySelector('[data-testid="radome-splash-screen"]')?.getAttribute("data-fading"),
    ).toBe("true");

    act(() => {
      vi.advanceTimersByTime(400);
    });
    expect(container.querySelector('[data-testid="radome-splash-screen"]')).toBeNull();
  });

  it("displays Production warning banner and blocks mutating requests until ProductionConfirmModal is confirmed", async () => {
    const spy = vi.spyOn(tauri, "executeHttpRequest");
    try {
      const container = mountNode(<App />);
      await flushAsync();

      const envSelect = container.querySelector(
        '[aria-label="Active Environment"]',
      ) as HTMLSelectElement;
      act(() => {
        setSelectValue(envSelect, "prod");
      });
      expect(container.querySelector('[data-testid="production-env-banner"]')).not.toBeNull();

      const methodSelect = container.querySelector('[aria-label="HTTP Method"]') as HTMLSelectElement;
      act(() => {
        setSelectValue(methodSelect, "DELETE");
      });

      await act(async () => {
        findButton(container, "Send", true).click();
        await Promise.resolve();
      });

      expect(spy).not.toHaveBeenCalled();
      expect(container.querySelector('[data-testid="production-confirm-modal"]')).not.toBeNull();

      await act(async () => {
        findButton(container, "Confirm & Send to Production").click();
        await Promise.resolve();
        await Promise.resolve();
      });
      await flushAsync();

      expect(spy).toHaveBeenCalledTimes(1);
      expect(container.querySelector('[data-testid="production-confirm-modal"]')).toBeNull();
    } finally {
      spy.mockRestore();
    }
  });

  it("supports multi-request tab creation, dirty indicator, switching, and closing", async () => {
    const container = mountNode(<App />);
    await flushAsync();

    const urlInput = container.querySelector('[aria-label="Request URL"]') as HTMLInputElement;
    act(() => {
      setInputValue(urlInput, "https://api.example.invalid/v1/first");
    });
    expect(container.querySelector('[data-testid="tab-dirty-dot"]')).not.toBeNull();

    act(() => {
      const newTabBtn = container.querySelector(
        '[aria-label="New Request Tab"]',
      ) as HTMLButtonElement;
      newTabBtn.click();
    });
    expect(useRadomeStore.getState().tabs).toHaveLength(2);
    expect((container.querySelector('[aria-label="Request URL"]') as HTMLInputElement).value).toBe(
      "",
    );

    act(() => {
      setInputValue(
        container.querySelector('[aria-label="Request URL"]') as HTMLInputElement,
        "https://api.example.invalid/v1/second",
      );
    });

    // Switch back to first tab and verify URL was preserved
    act(() => {
      findButton(container, "Untitled Request").click();
    });
    expect((container.querySelector('[aria-label="Request URL"]') as HTMLInputElement).value).toBe(
      "https://api.example.invalid/v1/first",
    );

    // Close second tab
    act(() => {
      const closeBtn = container.querySelector(
        '[aria-label="Close tab Request 2"]',
      ) as HTMLButtonElement;
      closeBtn.click();
    });
    expect(useRadomeStore.getState().tabs).toHaveLength(1);
  });

  it("sends structured multipart file part and binary base64 upload with MIME and inline preview", async () => {
    const spy = vi.spyOn(tauri, "executeHttpRequest");
    try {
      const container = mountNode(<App />);
      await flushAsync();

      act(() => {
        useRadomeStore.setState({
          method: "POST",
          url: "http://mock.invalid/upload",
          bodyMode: "multipart",
          formRows: [
            {
              id: "mf-1",
              name: "avatar",
              value: "",
              enabled: true,
              kind: "file",
              fileName: "badge.png",
              dataBase64: "iVBORw0KGgo=",
              contentType: "image/png",
              previewDataUrl: "data:image/png;base64,iVBORw0KGgo=",
            },
          ],
        });
      });

      act(() => {
        findButton(container, "Body", true).click();
      });
      expect(container.querySelector('[data-testid="multipart-image-thumbnail"]')).not.toBeNull();

      await act(async () => {
        await useRadomeStore.getState().sendRequest();
      });
      expect(spy).toHaveBeenCalledWith(
        expect.objectContaining({
          bodyMode: "multipart",
          multipartFields: [
            expect.objectContaining({
              name: "avatar",
              kind: "file",
              fileName: "badge.png",
              dataBase64: "iVBORw0KGgo=",
              contentType: "image/png",
            }),
          ],
        }),
      );

      // Binary base64 upload
      act(() => {
        useRadomeStore.getState().setBodyMode("binary");
        useRadomeStore.getState().setBinaryUpload({
          fileName: "photo.webp",
          dataBase64: "UklGRg==",
          contentType: "image/webp",
          previewDataUrl: "data:image/webp;base64,UklGRg==",
        });
      });
      expect(container.querySelector('[data-testid="binary-image-preview"]')).not.toBeNull();

      await act(async () => {
        await useRadomeStore.getState().sendRequest();
      });
      expect(spy).toHaveBeenLastCalledWith(
        expect.objectContaining({
          bodyMode: "binary",
          binaryDataBase64: "UklGRg==",
          binaryFileName: "photo.webp",
          binaryContentType: "image/webp",
        }),
      );
    } finally {
      spy.mockRestore();
    }
  });

  it("renders raster images via convertFileSrc, SVGs strictly in sandboxed iframe, and HEIC/TIFF fallback card", async () => {
    (window as unknown as TauriTestWindow).__TAURI_INTERNALS__ = {
      convertFileSrc: (filePath: string, protocol?: string) =>
        protocol === "radome-payload" ? `/__radome_payload/${filePath}?raw=1` : filePath,
    };

    const makeImgSummary = (id: string, ct: string, previewText: string | null = null) => ({
      executionId: id,
      status: 200,
      finalUrl: "http://sandbox.local/image",
      headers: [["content-type", ct]] as Array<[string, string]>,
      totalBytes: 1024,
      totalLines: 1,
      sha256Hex: "f".repeat(64),
      timing: { ttfb_ms: 5, download_ms: 2, total_ms: 7, redirects_followed: 0 },
      isSpilled: false,
      previewText,
    });

    // 1. Raster WebP
    useRadomeStore.setState({ response: makeImgSummary("exec_webp", "image/webp") });
    const container = mountNode(<App />);
    await flushAsync();

    act(() => {
      findButton(container, "image", true).click();
    });
    const img = container.querySelector('img[alt="Response image preview"]');
    expect(img?.getAttribute("src")).toBe("/__radome_payload/exec_webp?raw=1");

    // 2. Sandboxed SVG
    act(() => {
      useRadomeStore.setState({
        response: makeImgSummary("exec_svg", "image/svg+xml", "<svg><circle r='5'/></svg>"),
      });
    });
    const svgFrame = container.querySelector('iframe[title="Secure SVG Preview"]');
    expect(svgFrame).not.toBeNull();
    expect(svgFrame?.getAttribute("sandbox")).toBe("");

    // 3. HEIC/TIFF fallback metadata + download card
    act(() => {
      useRadomeStore.setState({ response: makeImgSummary("exec_heic", "image/heic") });
    });
    const fallback = container.querySelector('[data-testid="unsupported-image-card"]');
    expect(fallback).not.toBeNull();
    expect(fallback?.textContent).toContain("image/heic");
    expect(fallback?.querySelector("a")?.getAttribute("href")).toBe(
      "/__radome_payload/exec_heic?raw=1",
    );
  });

  it("evaluates XPath queries in ResponsePane for XML responses", async () => {
    useRadomeStore.setState({
      response: {
        executionId: "exec_xml",
        status: 200,
        finalUrl: "http://sandbox.local/xml",
        headers: [["content-type", "application/xml"]],
        totalBytes: 64,
        totalLines: 1,
        sha256Hex: "e".repeat(64),
        timing: { ttfb_ms: 3, download_ms: 1, total_ms: 4, redirects_followed: 0 },
        isSpilled: false,
        previewText: "<catalog><book id='b1'><title>Radome Guide</title></book></catalog>",
      },
    });
    const container = mountNode(<App />);
    await flushAsync();

    const filterInput = container.querySelector(
      '[aria-label="JSONPath or XPath filter"]',
    ) as HTMLInputElement;
    act(() => {
      setInputValue(filterInput, "//book/title");
    });

    const resultEl = container.querySelector('[data-testid="response-path-result"]');
    expect(resultEl?.textContent).toContain("XPath matches (1)");
    expect(resultEl?.textContent).toContain("Radome Guide");
  });

  it("supports Encrypted Vault lock/unlock and Team Bundle export/import in EnvironmentVaultDrawer", async () => {
    const container = mountNode(<App />);
    await flushAsync();

    act(() => {
      findButton(container, "Vault & Env").click();
    });
    await flushAsync();

    // Vault tab: lock and unlock
    act(() => {
      findButton(container, "Vault Secrets").click();
    });
    await flushAsync();
    expect(container.querySelector('[data-testid="vault-lock-state"]')?.textContent).toBe(
      "Unlocked",
    );

    await act(async () => {
      findButton(container, "Lock Vault").click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();
    expect(container.querySelector('[data-testid="vault-lock-state"]')?.textContent).toBe("Locked");
    expect(useWorkspaceStore.getState().vaultSecrets).toEqual([]);
    expect(container.textContent).not.toContain("API_TOKEN");

    const passInput = container.querySelector(
      '[aria-label="Vault passphrase"]',
    ) as HTMLInputElement;
    act(() => {
      setInputValue(passInput, "radome-dev-passphrase");
    });
    await act(async () => {
      findButton(container, "Unlock Vault").click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();
    expect(container.querySelector('[data-testid="vault-lock-state"]')?.textContent).toBe(
      "Unlocked",
    );
    expect(useWorkspaceStore.getState().vaultSecrets.length).toBeGreaterThan(0);
    expect(container.textContent).toContain("API_TOKEN");

    // Team & Sharing tab: export bundle
    act(() => {
      findButton(container, "Team & Sharing").click();
    });
    await flushAsync();

    await act(async () => {
      findButton(container, "Export Team Bundle", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();
    const exportBox = container.querySelector('[data-testid="team-bundle-export-result"]');
    expect(exportBox).not.toBeNull();
    expect(exportBox?.textContent).toContain("Encrypted Vault: INCLUDED");
  });

  it("hides Migrate from header/sidebar and launches Migration Wizard from Settings modal", async () => {
    const container = mountNode(<App />);
    await flushAsync();

    // Migrate button must NOT clutter header or sidebar by default
    const header = container.querySelector("header");
    const sidebar = container.querySelector("aside");
    expect(header?.textContent).not.toContain("Migrate");
    expect(sidebar?.textContent).not.toContain("Migrate");

    // Open Settings modal and launch Migration Wizard from Data Migration section
    act(() => {
      (container.querySelector('[data-testid="open-settings-btn"]') as HTMLButtonElement).click();
    });
    await flushAsync();
    expect(container.querySelector('[data-testid="settings-modal"]')).not.toBeNull();

    act(() => {
      (
        container.querySelector('[data-testid="settings-open-migration-btn"]') as HTMLButtonElement
      ).click();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="settings-modal"]')).toBeNull();
    const modal = container.querySelector('[aria-label="Insomnia and Postman Migration Wizard"]');
    expect(modal).not.toBeNull();

    const textarea = container.querySelector(
      '[aria-label="Migration raw payload"]',
    ) as HTMLTextAreaElement;
    act(() => {
      setInputValue(
        textarea,
        '{"_type":"export","__export_format":4,"resources":[{"_type":"request","headers":[{"name":"Authorization","value":"Bearer top_secret_99"}]}]}',
      );
    });

    await act(async () => {
      findButton(container, "Analyze & Preview Migration").click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="migration-detected-format"]')?.textContent).toContain(
      "insomnia",
    );
    expect(container.textContent).toContain("MIGRATED_API_TOKEN");

    await act(async () => {
      findButton(container, "Migrate into Workspace", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    const applyResult = container.querySelector('[data-testid="migration-apply-result"]');
    expect(applyResult?.textContent).toContain("Migration Complete (INSOMNIA)");
    expect(applyResult?.textContent).toContain("1 encrypted vault secret(s)");
  });

  it("toggles JA <-> EN live in SettingsModal across Header, Sidebar, RequestPane, ResponsePane, and Production banner", async () => {
    const container = mountNode(<App />);
    await flushAsync();

    // Activate production env so the Production banner is visible
    const envSelect = container.querySelector(
      '[aria-label="Active Environment"]',
    ) as HTMLSelectElement;
    act(() => {
      setSelectValue(envSelect, "prod");
    });
    expect(container.querySelector('[data-testid="production-env-banner"]')?.textContent).toContain(
      "targets production",
    );

    // Open Settings modal and switch to Japanese
    act(() => {
      (container.querySelector('[data-testid="open-settings-btn"]') as HTMLButtonElement).click();
    });
    await flushAsync();

    act(() => {
      (container.querySelector('[data-testid="locale-btn-ja"]') as HTMLButtonElement).click();
    });
    await flushAsync();

    // Verify Settings modal, Header, Sidebar, Tab bar, RequestPane, ResponsePane, Production banner all switched to Japanese
    expect(document.documentElement.lang).toBe("ja");
    expect(container.querySelector('[data-testid="settings-modal"]')?.textContent).toContain("設定");
    expect(container.querySelector('[data-testid="settings-modal"]')?.textContent).toContain(
      "データ移行",
    );
    expect(container.querySelector('[data-testid="settings-modal"]')?.textContent).toContain(
      "バージョン",
    );
    expect(container.querySelector('[data-testid="request-tab-bar"]')?.textContent).toContain(
      "無題のリクエスト",
    );
    expect(container.querySelector("header")?.textContent).toContain("ランナー");
    expect(container.querySelector("header")?.textContent).toContain("ツール");
    expect(container.querySelector("aside")?.textContent).toContain("コレクション");
    expect(container.querySelector('[data-testid="production-env-banner"]')?.textContent).toContain(
      "本番対象です",
    );
    expect(container.textContent).toContain("送信");
    expect(container.textContent).toContain("レスポンスはまだありません");

    // Verify Escape closes CommandPalette even without input focus & closes ProductionConfirmModal
    act(() => {
      useWorkspaceStore.setState({ settingsModalOpen: false, commandPaletteOpen: true });
    });
    expect(container.querySelector('[aria-label="コマンドパレット"]')).not.toBeNull();
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(container.querySelector('[aria-label="コマンドパレット"]')).toBeNull();

    act(() => {
      useRadomeStore.setState({
        pendingProdConfirm: { envName: "prod", method: "DELETE", url: "https://prod.invalid/x" },
      });
    });
    expect(container.querySelector('[data-testid="production-confirm-modal"]')).not.toBeNull();
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(container.querySelector('[data-testid="production-confirm-modal"]')).toBeNull();

    // Switch back to English via Settings modal and close with Escape
    act(() => {
      (container.querySelector('[data-testid="open-settings-btn"]') as HTMLButtonElement).click();
    });
    await flushAsync();
    act(() => {
      (container.querySelector('[data-testid="locale-btn-en"]') as HTMLButtonElement).click();
    });
    await flushAsync();
    expect(document.documentElement.lang).toBe("en");
    expect(container.querySelector("header")?.textContent).toContain("Runner");
    expect(container.querySelector("aside")?.textContent).toContain("Collections");
    expect(container.querySelector('[data-testid="request-tab-bar"]')?.textContent).toContain(
      "Untitled Request",
    );
    expect(container.textContent).toContain("No response yet");

    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(container.querySelector('[data-testid="settings-modal"]')).toBeNull();
  });

  it("generates Swift and Kotlin masked snippets in ToolsDrawer, runs Collection Runner, and toggles Light Mode", async () => {
    useRadomeStore.setState({
      method: "POST",
      url: "https://api.example.invalid/v1/orders?token=secret123",
      headers: [
        { id: "h1", name: "Authorization", value: "Bearer topsecret", enabled: true },
        { id: "h2", name: "Accept", value: "application/json", enabled: true },
      ],
      body: '{"qty":1}',
    });

    const container = mountNode(<App />);
    await flushAsync();

    // Theme toggle via SettingsModal (in-memory Zustand, zero localStorage)
    act(() => {
      (container.querySelector('[data-testid="open-settings-btn"]') as HTMLButtonElement).click();
    });
    await flushAsync();
    act(() => {
      (container.querySelector('[data-testid="theme-btn-light"]') as HTMLButtonElement).click();
    });
    expect(document.documentElement.classList.contains("radome-light")).toBe(true);
    act(() => {
      findButton(container, "Close", true).click();
    });

    // ToolsDrawer Swift & Kotlin snippets
    act(() => {
      findButton(container, "Tools", true).click();
    });
    await flushAsync();

    act(() => {
      findButton(container, "swift", true).click();
    });
    const swiftOut = container.querySelector('[data-testid="masked-snippet-output"]')?.textContent ?? "";
    expect(swiftOut).toContain("URLSession.shared.data(for: request)");
    expect(swiftOut).not.toContain("topsecret");
    expect(swiftOut).not.toContain("secret123");
    expect(swiftOut).toContain("{{ secret.REDACTED }}");

    act(() => {
      findButton(container, "kotlin", true).click();
    });
    const kotlinOut =
      container.querySelector('[data-testid="masked-snippet-output"]')?.textContent ?? "";
    expect(kotlinOut).toContain("OkHttpClient()");
    expect(kotlinOut).not.toContain("topsecret");
    expect(kotlinOut).toContain("{{ secret.REDACTED }}");

    act(() => {
      findButton(container, "Close", true).click();
    });

    // Collection Runner
    act(() => {
      findButton(container, "Runner", true).click();
    });
    await flushAsync();

    await act(async () => {
      findButton(container, "Run Collection", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();
    expect(container.querySelector('[data-testid="collection-run-report"]')?.textContent).toContain(
      "List Users",
    );
  });

  it("passes parentPath without double-nesting to createWorkspaceFolder and syncs activeEnv on workspace load", async () => {
    const createSpy = vi.spyOn(tauri, "createWorkspaceFolder");
    const listEnvSpy = vi.spyOn(tauri, "listEnvironments").mockResolvedValue([
      { name: "base", isProduction: false, variables: {} },
      { name: "sandbox", isProduction: false, variables: { BASE_URL: "http://sandbox:4020" } },
      { name: "production", isProduction: true, variables: { BASE_URL: "https://prod.invalid" } },
    ]);
    try {
      await useWorkspaceStore.getState().createFolderInWorkspace("Payments");
      expect(createSpy).toHaveBeenCalledWith("", "Payments");

      await useWorkspaceStore.getState().createFolderInWorkspace("Billing", "payments");
      expect(createSpy).toHaveBeenLastCalledWith("payments", "Billing");

      useWorkspaceStore.setState({ activeEnv: "dev" });
      await useWorkspaceStore.getState().loadInitialWorkspace();
      expect(useWorkspaceStore.getState().activeEnv).toBe("sandbox");
    } finally {
      createSpy.mockRestore();
      listEnvSpy.mockRestore();
    }
  });

  it("downloads small binary/image responses via payload protocol URL instead of lossy UTF-8 Blob", async () => {
    (window as unknown as TauriTestWindow).__TAURI_INTERNALS__ = {
      convertFileSrc: (filePath: string, protocol?: string) =>
        protocol === "radome-payload" ? `/__radome_payload/${filePath}?raw=1` : filePath,
    };
    const origCreateObjectUrl = URL.createObjectURL;
    const createObjectUrlMock = vi.fn(() => "blob:mock");
    URL.createObjectURL = createObjectUrlMock;
    const anchorClickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    const createdLinks: HTMLAnchorElement[] = [];
    const origCreateElement = document.createElement.bind(document);
    const createElSpy = vi.spyOn(document, "createElement").mockImplementation(((tag: string) => {
      const el = origCreateElement(tag);
      if (tag.toLowerCase() === "a") {
        createdLinks.push(el as HTMLAnchorElement);
      }
      return el;
    }) as typeof document.createElement);

    try {
      useRadomeStore.setState({
        response: {
          executionId: "exec_small_png",
          status: 200,
          finalUrl: "http://sandbox.local/image/png",
          headers: [["content-type", "image/png"]],
          totalBytes: 256,
          totalLines: 1,
          sha256Hex: "1".repeat(64),
          timing: { ttfb_ms: 2, download_ms: 1, total_ms: 3, redirects_followed: 0 },
          isSpilled: false,
          previewText: "\uFFFDPNG\r\n",
        },
      });
      const container = mountNode(<App />);
      await flushAsync();

      act(() => {
        findButton(container, "Download", true).click();
      });

      expect(createObjectUrlMock).not.toHaveBeenCalled();
      expect(anchorClickSpy).toHaveBeenCalledTimes(1);
      expect(createdLinks.at(-1)?.getAttribute("href")).toBe(
        "/__radome_payload/exec_small_png?raw=1",
      );
      expect(createdLinks.at(-1)?.getAttribute("download")).toBe("radome-exec_small_png.png");
    } finally {
      createElSpy.mockRestore();
      anchorClickSpy.mockRestore();
      URL.createObjectURL = origCreateObjectUrl;
    }
  });
});
